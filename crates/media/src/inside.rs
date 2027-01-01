//! Pictures that other programs put into their own files, for others to show.
use crate::tex::Decoded;
use crate::{iff, sgi};
use anyhow::{Result, anyhow, bail};
use image::{DynamicImage, ImageFormat};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Illustrator writes its notes within the first few kilobytes, however large the file is.
const NOTES: u64 = 1 << 20;
const PUR_HEAD: usize = 4096;
const LARGEST: usize = 32 << 20;

pub fn is_ai(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ai"))
}

pub fn is_pur(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pur"))
}

pub fn is_scene(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ma") || e.eq_ignore_ascii_case("mb"))
}

/// Whether there is no more to see of it than what `picture` finds, or a page.
pub fn is_inside(p: &Path) -> bool {
    is_ai(p) || is_pur(p) || is_scene(p)
}

/// The small picture of an Illustrator or PureRef file, or of a Maya scene, which has it beside itself.
pub fn picture(path: &Path) -> Result<Decoded> {
    if is_scene(path) {
        return swatch(path);
    }
    let jpeg = if is_pur(path) { pur(path)? } else { ai(path)? };
    Ok(decoded(image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg)?))
}

pub fn decoded(img: DynamicImage) -> Decoded {
    let c = img.color();
    Decoded { img, channels: c.channel_count(), bits: 8, float: false }
}

/// Maya writes one when it is told to, in different formats under the same name.
fn swatch(scene: &Path) -> Result<Decoded> {
    let name = format!("{}.swatch", scene.file_name().unwrap_or_default().to_string_lossy());
    let places = [".mayaSwatches", "mayaSwatches"].map(|d| scene.with_file_name(d).join(&name));
    let p = places.iter().find(|p| p.is_file()).ok_or_else(|| anyhow!("Maya が保存したサムネイルがありません"))?;
    let b = start(p, LARGEST as u64)?;
    let img = match &b[..] {
        [b'F', b'O', b'R', b'4' | b'8', ..] => iff::read(&b)?,
        [1, 0xda, ..] => sgi::read(&b)?,
        _ => image::load_from_memory(&b)?,
    };
    Ok(decoded(img))
}

fn start(path: &Path, n: u64) -> Result<Vec<u8>> {
    let mut b = vec![];
    File::open(path)?.take(n).read_to_end(&mut b)?;
    Ok(b)
}

fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    b.windows(what.len()).position(|w| w == what)
}

/// From the XMP note: `<xmpGImg:image>` and then base64, or the same as an attribute.
fn ai(path: &Path) -> Result<Vec<u8>> {
    const NAME: &[u8] = b"xmpGImg:image";
    let b = start(path, NOTES)?;
    let mut rest = &b[..];
    while let Some(i) = find(rest, NAME) {
        rest = &rest[i + NAME.len()..];
        let (from, end) = match rest {
            [b'>', ..] => (1, b'<'),
            [b'=', b'"', ..] => (2, b'"'),
            _ => continue,
        };
        let text = &rest[from..];
        // Some have nothing but zeros there.
        let jpeg = text.iter().position(|c| *c == end).map(|n| base64(&text[..n])).filter(|j| j.starts_with(&[0xff, 0xd8, 0xff]));
        if let Some(j) = jpeg {
            return Ok(j);
        }
    }
    bail!("ファイルの中にサムネイルがありません")
}

/// How many points of the drawing one of the file stands for: the largest artboards do not fit into a PDF as they are.
pub fn scale(path: &Path) -> f32 {
    const NAME: &[u8] = b"LargeCanvasScale:";
    let read = || {
        let b = start(path, NOTES).ok()?;
        let rest = b[find(&b, NAME)? + NAME.len()..].trim_ascii_start();
        let number = rest.split(|c| !matches!(c, b'0'..=b'9' | b'.')).next()?;
        std::str::from_utf8(number).ok()?.parse().ok()
    };
    read().filter(|s: &f32| s.is_finite() && *s >= 1.0).unwrap_or(1.0)
}

/// Lines end with `&#xA;`, which is no part of it.
fn base64(text: &[u8]) -> Vec<u8> {
    let (mut out, mut bits, mut n, mut entity) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0, false);
    for c in text {
        let v = match c {
            b'&' => {
                entity = true;
                continue;
            }
            b';' => {
                entity = false;
                continue;
            }
            _ if entity => continue,
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}

/// PureRef 2 begins with its version and a few other texts, and then a JPEG with its length before it.
fn pur(path: &Path) -> Result<Vec<u8>> {
    let b = start(path, PUR_HEAD as u64)?;
    // The length of the version in bytes, and its first letter in UTF-16.
    if b.get(4..6) == Some(&[0, b'1']) && b.get(6..8) == Some(&[0, b'.']) {
        bail!("PureRef 1 で保存されたファイルには、サムネイルが入っていません");
    }
    let none = || anyhow!("ファイルの中にサムネイルがありません");
    let at = find(&b, &[0xff, 0xd8, 0xff]).filter(|i| *i >= 4).ok_or_else(none)?;
    let len = u32::from_be_bytes(b[at - 4..at].try_into().unwrap()) as usize;
    if len > LARGEST {
        return Err(none());
    }
    let b = start(path, (at + len) as u64)?;
    Ok(b.get(at..at + len).ok_or_else(none)?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut v = std::io::Cursor::new(vec![]);
        DynamicImage::ImageRgb8(image::RgbImage::from_pixel(w, h, image::Rgb([200, 40, 40]))).write_to(&mut v, ImageFormat::Jpeg).unwrap();
        v.into_inner()
    }

    fn text64(b: &[u8]) -> String {
        const ALL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for (i, c) in b.chunks(3).enumerate() {
            let v = c.iter().fold(0u32, |v, b| v << 8 | *b as u32) << (8 * (3 - c.len()));
            (0..4).for_each(|k| s.push(if k > c.len() { '=' } else { ALL[(v >> (18 - 6 * k) & 63) as usize] as char }));
            if i % 19 == 18 {
                s.push_str("&#xA;");
            }
        }
        s
    }

    fn utf16(s: &str) -> Vec<u8> {
        let t: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
        [(t.len() as u32).to_be_bytes().to_vec(), t].concat()
    }

    fn look(name: &str, b: &[u8]) -> Result<(u32, u32)> {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(name);
        std::fs::write(&p, b).unwrap();
        picture(&p).map(|d| (d.img.width(), d.img.height()))
    }

    #[test]
    fn finds_what_illustrator_saved() {
        let j = text64(&jpeg(64, 40));
        let file = |image: &str| format!("%PDF-1.5\r1 0 obj\n<xmpGImg:format>JPEG</xmpGImg:format>{image} and the rest");
        assert_eq!(look("a.ai", file(&format!("<xmpGImg:image>{j}</xmpGImg:image>")).as_bytes()).unwrap(), (64, 40));
        assert_eq!(look("a.AI", file(&format!("<rdf:li xmpGImg:image=\"{j}\"/>")).as_bytes()).unwrap(), (64, 40));
        let zeros = format!("<xmpGImg:image>{}</xmpGImg:image>", "A".repeat(400));
        assert!(look("a.ai", file(&zeros).as_bytes()).unwrap_err().to_string().contains("ありません"));
        assert_eq!(look("a.ai", file(&format!("{zeros}<xmpGImg:image>{j}</xmpGImg:image>")).as_bytes()).unwrap(), (64, 40));
        for broken in ["", "%PDF", "<xmpGImg:image>", "xmpGImg:image", "<xmpGImg:image>/9j/"] {
            assert!(look("a.ai", broken.as_bytes()).is_err());
        }
    }

    #[test]
    fn knows_large_artboards() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.ai");
        for (b, n) in [(&b"%PDF\r%%LargeCanvasScale: 239.129032258058\r\xff\xfe"[..], 239.12903), (b"%PDF LargeCanvasScale: 1.0\n", 1.0), (b"LargeCanvasScale: x", 1.0), (b"LargeCanvasScale:", 1.0), (b"", 1.0)] {
            std::fs::write(&p, b).unwrap();
            assert_eq!(scale(&p), n);
        }
    }

    #[test]
    fn finds_what_pureref_saved() {
        let j = jpeg(256, 256);
        let file = |v: &str, len: usize| [utf16(v), vec![0, 0, 0, 1, 0, 0, 0, 7], utf16("2.0.3"), utf16(&"0f".repeat(16)), (len as u32).to_be_bytes().to_vec(), j.clone(), vec![9; 50]].concat();
        assert_eq!(look("a.pur", &file("2.1", j.len())).unwrap(), (256, 256));
        assert_eq!(look("a.PUR", &file("2.0.10", j.len())).unwrap(), (256, 256));
        assert!(look("a.pur", &file("1.10", j.len())).unwrap_err().to_string().contains("PureRef 1"));
        // Cut off, or a length that cannot be.
        assert!(look("a.pur", &file("2.1", u32::MAX as usize)).is_err());
        assert!(look("a.pur", &file("2.1", j.len())[..300]).is_err());
        assert!(look("a.pur", &[]).is_err());
    }
}

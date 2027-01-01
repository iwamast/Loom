//! Which pictures can be a light from all around. Nothing here reads more than the first bytes of a file, and nothing at
//! all of one that would have to be downloaded.
pub use clio_media::places::{Found, inside};
pub use clio_media::places::online;
use clio_media::{model::Named, places};
use clio_viewer::Texture;
use std::io::{BufRead, Read};
use std::path::Path;

fn named(t: &Texture) -> Named {
    Named { rel: t.rel.clone(), abs: t.abs.clone() }
}

/// The last part of a path that was written on any system.
pub fn last(t: &Texture) -> &str {
    let p = if t.rel.is_empty() { &t.abs } else { &t.rel };
    p.rsplit(['/', '\\']).next().unwrap_or("")
}

pub fn find(root: &Path, model: &Path, dir: &str, t: &Texture, same: &[String]) -> Found {
    places::find(root, model, dir, &named(t), same)
}

/// Width and height, from the head of the file. By what is in it, as when it is read later: the name may be wrong.
fn size_of(p: &Path) -> Option<(u32, u32)> {
    let mut r = std::io::BufReader::new(std::fs::File::open(p).ok()?.take(1 << 20));
    let mut magic = [0; 8];
    r.read_exact(&mut magic).ok()?;
    let four = |r: &mut dyn Read| {
        let mut b = [0; 4];
        r.read_exact(&mut b).ok().map(|_| b)
    };
    if magic == *b"\x89PNG\r\n\x1a\n" {
        four(&mut r)?;
        four(&mut r)?;
        return Some((u32::from_be_bytes(four(&mut r)?), u32::from_be_bytes(four(&mut r)?)));
    }
    if magic.starts_with(b"#?") {
        let mut line = vec![];
        for _ in 0..200 {
            line.clear();
            r.read_until(b'\n', &mut line).ok()?;
            let w: Vec<&str> = std::str::from_utf8(&line).unwrap_or("").split_whitespace().collect();
            if let [a, h, b, w] = w[..] {
                if a.ends_with('Y') && b.ends_with('X') && a.len() == 2 {
                    return Some((w.parse().ok()?, h.parse().ok()?));
                }
            }
        }
    }
    if magic.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        for _ in 0..200 {
            let (mut name, mut kind) = (vec![], vec![]);
            r.read_until(0, &mut name).ok()?;
            if name.len() <= 1 {
                break;
            }
            r.read_until(0, &mut kind).ok()?;
            let n = u32::from_le_bytes(four(&mut r)?);
            if name == b"dataWindow\0" && n == 16 {
                let v = [four(&mut r)?, four(&mut r)?, four(&mut r)?, four(&mut r)?].map(|b| i32::from_le_bytes(b) as i64);
                return Some((u32::try_from(v[2] - v[0] + 1).ok()?, u32::try_from(v[3] - v[1] + 1).ok()?));
            }
            std::io::copy(&mut r.by_ref().take(n as u64), &mut std::io::sink()).ok()?;
        }
    }
    None
}

/// Files that may be a light from all around, by their names.
pub fn may_light(rel: &str) -> bool {
    rel.rsplit_once('.').is_some_and(|(_, e)| ["hdr", "exr"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Why this cannot be the light, if so.
pub fn lights(p: &Path, root: &Path) -> Result<(), String> {
    use crate::ui::words;
    match online(p) {
        None => return Err(words::IMAGE_MISSING.into()),
        Some(o) if o || inside(p, root).is_none() && crate::outside::mute(p) => return Err(words::IMAGE_ONLINE.into()),
        _ => {}
    }
    match size_of(p) {
        Some((w, h)) if h > 0 && w.abs_diff(h.saturating_mul(2)) <= 2 + h / 100 => Ok(()),
        Some((w, h)) => Err(crate::listing::fill(words::IMAGE_SHAPE, &[&w, &h])),
        None => Err(words::IMAGE_UNREADABLE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn heads_of_panoramas() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, b: &[u8]| {
            fs::write(d.path().join(n), b).unwrap();
            lights(&d.path().join(n), d.path())
        };
        assert_eq!(w("a.hdr", b"#?RADIANCE\n# made by x\nFORMAT=32-bit_rle_rgbe\n\n-Y 1024 +X 2048\n..."), Ok(()));
        assert!(w("b.hdr", b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n-Y 512 +X 512\n").unwrap_err().contains("512 × 512"));
        let exr = |x: i32, y: i32| {
            let mut b = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
            b.extend(b"compression\0compression\0\x01\0\0\0\x03dataWindow\0box2i\0\x10\0\0\0");
            [-5, 10, x - 6, y + 9].iter().for_each(|v: &i32| b.extend(v.to_le_bytes()));
            b.push(0);
            b
        };
        assert_eq!((w("a.exr", &exr(400, 200)), w("b.exr", &exr(400, 300)).is_err()), (Ok(()), true));
        // A picture of another kind under this name is read by what is in it.
        assert_eq!(w("c.hdr", b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x08\0\0\0\x04\0"), Ok(()));
        for b in [&b""[..], b"nothing", b"#?RADIANCE\n\n", &exr(400, 200)[..40]] {
            assert!(w("d.hdr", b).unwrap_err().contains("読めません"));
        }
        assert!(lights(&d.path().join("none.hdr"), d.path()).unwrap_err().contains("見つかりません"));
        assert!(may_light("a/B.HDR") && may_light("x.exr") && !may_light("hdr") && !may_light("a.hdr.png"));
    }
}

//! Photoshop files: the picture of all layers together that is saved in them. Layers are not put together here.
use crate::tex::Decoded;
use anyhow::{Context, Result, bail};
use image::{DynamicImage, ImageBuffer};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Larger than anything Photoshop makes, for lengths that a broken file claims.
const LARGEST: u32 = 300_000;
const MAX_NOTE: u64 = 16 << 20;
const THUMBNAIL: u16 = 1036;
const VERSION: u16 = 1057;
const PROFILE: u16 = 1039;

pub fn is_psd(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("psd") || e.eq_ignore_ascii_case("psb"))
}

struct Head {
    /// PSB: some lengths have eight bytes.
    large: bool,
    channels: u16,
    width: u32,
    height: u32,
    bits: u16,
    mode: u16,
}

fn bytes<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn u16_of(r: &mut impl Read) -> Result<u16> {
    Ok(u16::from_be_bytes(bytes(r)?))
}

fn u32_of(r: &mut impl Read) -> Result<u32> {
    Ok(u32::from_be_bytes(bytes(r)?))
}

fn head(r: &mut impl Read) -> Result<Head> {
    let b: [u8; 26] = bytes(r)?;
    let (two, four) = (|i: usize| u16::from_be_bytes([b[i], b[i + 1]]), |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]));
    if &b[..4] != b"8BPS" || !matches!(two(4), 1 | 2) {
        bail!("not a Photoshop file");
    }
    let h = Head { large: two(4) == 2, channels: two(12), height: four(14), width: four(18), bits: two(22), mode: two(24) };
    if h.width == 0 || h.height == 0 || h.width > LARGEST || h.height > LARGEST || !(1..=56).contains(&h.channels) {
        bail!("bad header");
    }
    Ok(h)
}

/// Of the whole picture, also if only a small one can be shown.
pub fn size(path: &Path) -> Option<(u32, u32)> {
    let h = head(&mut File::open(path).ok()?).ok()?;
    Some((h.width, h.height))
}

/// Rough peak memory needed to decode a file.
pub fn decoded_size(path: &Path) -> Option<u64> {
    let h = head(&mut File::open(path).ok()?).ok()?;
    Some(h.width as u64 * h.height as u64 * (h.bits as u64).div_ceil(8) * h.channels.min(5) as u64 * 2)
}

/// What is said about the picture as a whole.
#[derive(Default)]
struct Notes {
    /// The saved picture is an empty one: "maximize compatibility" was off.
    hollow: bool,
    /// A small JPEG.
    small: Option<Vec<u8>>,
    /// The colours that are meant.
    profile: Option<Vec<u8>>,
}

fn notes(r: &mut (impl Read + Seek), end: u64) -> Result<Notes> {
    let mut n = Notes::default();
    while r.stream_position()? + 12 <= end {
        if !matches!(&bytes::<4>(r)?, b"8BIM" | b"MeSa" | b"AgHg" | b"PHUT" | b"DCSR") {
            break;
        }
        let id = u16_of(r)?;
        // Together with its length the name takes an even number of bytes, and so does what follows.
        let name = bytes::<1>(r)?[0] as i64;
        r.seek_relative(name + (name + 1) % 2)?;
        let len = u32_of(r)? as u64;
        let next = r.stream_position()? + len.next_multiple_of(2);
        if next > end {
            break;
        }
        match id {
            VERSION if len >= 5 => n.hollow = bytes::<5>(r)?[4] == 0,
            PROFILE if len < MAX_NOTE => {
                let mut v = vec![0; len as usize];
                r.read_exact(&mut v)?;
                n.profile = Some(v);
            }
            THUMBNAIL if (28..MAX_NOTE).contains(&len) => {
                // 1: JPEG. Its measures are in it, too.
                let format = u32_of(r)?;
                r.seek_relative(24)?;
                let mut v = vec![0; len as usize - 28];
                r.read_exact(&mut v)?;
                n.small = (format == 1).then_some(v);
            }
            _ => {}
        }
        r.seek(SeekFrom::Start(next))?;
    }
    Ok(n)
}

/// Runs of the same byte, and others as they are.
fn unpack(from: &[u8], to: &mut [u8]) -> Result<()> {
    let (mut i, mut o) = (0, 0);
    while o < to.len() {
        let n = *from.get(i).context("cut off")? as i8;
        i += 1;
        match n {
            0.. => {
                let n = n as usize + 1;
                to.get_mut(o..o + n).context("too long")?.copy_from_slice(from.get(i..i + n).context("cut off")?);
                (i, o) = (i + n, o + n);
            }
            -128 => {}
            _ => {
                let n = 1 - n as isize;
                to.get_mut(o..o + n as usize).context("too long")?.fill(*from.get(i).context("cut off")?);
                (i, o) = (i + 1, o + n as usize);
            }
        }
    }
    Ok(())
}

/// The first `take` channels, one after the other.
fn planes(r: &mut impl Read, h: &Head, take: usize) -> Result<Vec<u8>> {
    let row = (h.width as usize * h.bits as usize).div_ceil(8);
    let (rows, all) = (h.height as usize * take, h.height as usize * h.channels as usize);
    let how = u16_of(r)?;
    match how {
        0 => {
            let mut v = vec![0; row * rows];
            r.read_exact(&mut v)?;
            Ok(v)
        }
        1 => {
            let sizes: Vec<usize> = (0..all).map(|_| if h.large { u32_of(r).map(|n| n as usize) } else { u16_of(r).map(Into::into) }).collect::<Result<_>>()?;
            let (mut v, mut packed) = (vec![0; row * rows], vec![]);
            for (to, n) in v.chunks_exact_mut(row).zip(sizes) {
                // At worst one more byte for each 128, and not even that from Photoshop.
                if n > row * 2 + 16 {
                    bail!("bad length");
                }
                packed.resize(n, 0);
                r.read_exact(&mut packed)?;
                unpack(&packed, to)?;
            }
            Ok(v)
        }
        _ => bail!("compression {how} is not supported"),
    }
}

/// Of what is in all channels as shares of `full`, the colour of one pixel. `cut`: what is transparent was laid on white,
/// and is taken off it.
fn pixel(mode: u16, c: &[f32], alpha: bool, cut: bool) -> [f32; 4] {
    let a = if alpha { c[c.len() - 1] } else { 1.0 };
    let rgb = match mode {
        3 => [c[0], c[1], c[2]],
        // Stored the other way round. Without the profile of the press the colours are only near.
        4 => [c[0] * c[3], c[1] * c[3], c[2] * c[3]],
        _ => [c[0]; 3],
    };
    let off = |v: f32| if !cut { v } else if a > 0.0 { ((v - (1.0 - a)) / a).clamp(0.0, 1.0) } else { 0.0 };
    [off(rgb[0]), off(rgb[1]), off(rgb[2]), a]
}

fn merged(r: &mut (impl Read + Seek), h: &Head, palette: &[u8], alpha: bool, cut: bool) -> Result<DynamicImage> {
    let colors = match h.mode {
        1 | 2 | 8 => 1,
        3 => 3,
        4 => 4,
        m => bail!("colour mode {m} is not supported"),
    };
    let alpha = alpha && h.channels as usize > colors && h.mode != 2;
    let take = colors + usize::from(alpha);
    if (h.channels as usize) < colors || !matches!(h.bits, 8 | 16) || h.mode == 2 && (h.bits != 8 || palette.len() < 768) {
        bail!("{} bits in colour mode {} are not supported", h.bits, h.mode);
    }
    let v = planes(r, h, take)?;
    let n = h.width as usize * h.height as usize;
    if h.mode == 2 {
        let rgb = v.iter().flat_map(|i| [0, 256, 512].map(|c| palette[c + *i as usize])).collect();
        return Ok(ImageBuffer::from_raw(h.width, h.height, rgb).map(DynamicImage::ImageRgb8).context("bad size")?);
    }
    // Grey stays one channel, and what has no alpha gets none.
    let put = match (colors, alpha) {
        (1, false) => 1,
        (1, true) => 2,
        (_, false) => 3,
        (_, true) => 4,
    };
    macro_rules! build {
        ($t:ty, $full:expr, $at:expr, $($kind:ident),*) => {{
            let at = $at;
            let mut c = [0f32; 5];
            let mut all: Vec<$t> = Vec::with_capacity(n * put);
            // Most often nothing has to be worked out.
            let plain = h.mode != 4 && !(cut && alpha);
            for i in 0..n {
                if plain {
                    all.extend((0..take).map(|k| at(k * n + i)));
                    continue;
                }
                (0..take).for_each(|k| c[k] = at(k * n + i) as f32 / $full);
                let p = pixel(h.mode, &c[..take], alpha, cut && alpha).map(|v| (v * $full + 0.5) as $t);
                match put {
                    1 | 3 => all.extend(&p[..put]),
                    2 => all.extend([p[0], p[3]]),
                    _ => all.extend(p),
                }
            }
            let (w, h) = (h.width, h.height);
            let mut n = 0;
            let mut all = Some(all);
            $(n += 1; if n == put { return ImageBuffer::from_raw(w, h, all.take().unwrap()).map(DynamicImage::$kind).context("bad size"); })*
            unreachable!()
        }};
    }
    match h.bits {
        8 => build!(u8, 255.0, |i: usize| v[i], ImageLuma8, ImageLumaA8, ImageRgb8, ImageRgba8),
        _ => build!(u16, 65535.0, |i: usize| u16::from_be_bytes([v[i * 2], v[i * 2 + 1]]), ImageLuma16, ImageLumaA16, ImageRgb16, ImageRgba16),
    }
}

/// The picture of all layers, or the small one for lists if there is no such picture. With the size of the file's own.
/// `cut`: colours without the white that is behind them, and alpha is nothing but what can be seen. Else all is as it is
/// stored, with the first channel after the colours as alpha.
pub fn decode(path: &Path, cut: bool) -> Result<(Decoded, (u32, u32))> {
    let mut r = BufReader::new(File::open(path)?);
    let h = head(&mut r)?;
    let n = u32_of(&mut r)? as u64;
    let after = r.stream_position()? + n;
    let mut palette = vec![];
    if h.mode == 2 && n == 768 {
        palette = bytes::<768>(&mut r)?.to_vec();
    }
    r.seek(SeekFrom::Start(after))?;
    let n = u32_of(&mut r)? as u64;
    let after = r.stream_position()? + n;
    let notes = notes(&mut r, after)?;
    r.seek(SeekFrom::Start(after))?;
    let long = |r: &mut BufReader<File>| -> Result<u64> { Ok(if h.large { u64::from_be_bytes(bytes(r)?) } else { u32_of(r)? as u64 }) };
    let n = long(&mut r)?;
    let after = r.stream_position()?.checked_add(n).context("bad length")?;
    // Fewer than no layers: the first channel after the colours is what can be seen of all of them.
    let seen = n > 0 && long(&mut r)? > 1 && (u16_of(&mut r)? as i16) < 0;
    r.seek(SeekFrom::Start(after))?;
    let full = if notes.hollow { Err(anyhow::anyhow!("「互換性を優先」なしで保存されています")) } else { merged(&mut r, &h, &palette, seen || !cut, cut) };
    let img = match (full, notes.small) {
        (Ok(i), _) => i,
        (Err(e), Some(small)) => image::load_from_memory_with_format(&small, image::ImageFormat::Jpeg).map_err(|_| e)?,
        (Err(e), None) => return Err(e),
    };
    Ok((Decoded { img, channels: h.channels as u8, bits: h.bits as u8, float: h.bits == 32 }, (h.width, h.height)))
}

/// The ICC profile.
pub fn profile(path: &Path) -> Option<Vec<u8>> {
    let mut r = BufReader::new(File::open(path).ok()?);
    head(&mut r).ok()?;
    let n = u32_of(&mut r).ok()?;
    r.seek_relative(n as i64).ok()?;
    let n = u32_of(&mut r).ok()? as u64;
    let end = r.stream_position().ok()? + n;
    notes(&mut r, end).ok()?.profile
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two by two pixels, as Photoshop writes them.
    struct Made {
        mode: u16,
        bits: u16,
        large: bool,
        packed: bool,
        layers: Option<i16>,
        hollow: bool,
        small: bool,
    }

    const PLAIN: Made = Made { mode: 3, bits: 8, large: false, packed: false, layers: None, hollow: false, small: false };

    fn write(m: Made, planes: &[[u16; 4]]) -> (tempfile::TempDir, std::path::PathBuf) {
        let mut v = b"8BPS".to_vec();
        v.extend([0, 1 + m.large as u8, 0, 0, 0, 0, 0, 0, 0, planes.len() as u8, 0, 0, 0, 2, 0, 0, 0, 2]);
        v.extend(m.bits.to_be_bytes());
        v.extend(m.mode.to_be_bytes());
        v.extend(0u32.to_be_bytes());
        let mut notes = vec![];
        let mut note = |id: u16, name: &[u8], data: &[u8]| {
            notes.extend(b"8BIM");
            notes.extend(id.to_be_bytes());
            notes.push(name.len() as u8);
            notes.extend(name);
            if name.len() % 2 == 0 { notes.push(0) }
            notes.extend((data.len() as u32).to_be_bytes());
            notes.extend(data);
            if data.len() % 2 == 1 { notes.push(0) }
        };
        note(1005, b"abc", &[7; 5]);
        note(PROFILE, b"", b"icc");
        note(VERSION, b"", &[0, 0, 0, 1, !m.hollow as u8]);
        if m.small {
            let mut d = vec![0; 28];
            d[3] = 1;
            image::codecs::jpeg::JpegEncoder::new(&mut d).encode(&[200; 8 * 8 * 3], 8, 8, image::ExtendedColorType::Rgb8).unwrap();
            note(THUMBNAIL, b"", &d);
        }
        v.extend((notes.len() as u32).to_be_bytes());
        v.extend(notes);
        let long = |n: u64| if m.large { n.to_be_bytes().to_vec() } else { (n as u32).to_be_bytes().to_vec() };
        let layers = m.layers.map_or(vec![], |n| [long(6), n.to_be_bytes().to_vec(), vec![9; 4]].concat());
        v.extend(long(layers.len() as u64));
        v.extend(layers);
        v.extend((m.packed as u16).to_be_bytes());
        let rows: Vec<Vec<u8>> = planes.iter().flat_map(|p| p.chunks(2)).map(|r| r.iter().flat_map(|x| if m.bits == 8 { vec![*x as u8] } else { x.to_be_bytes().to_vec() }).collect()).collect();
        if m.packed {
            // One as a run and one as it is.
            let rows: Vec<Vec<u8>> = rows.into_iter().map(|r| if r.iter().all(|x| *x == r[0]) { vec![(1 - r.len() as i32) as i8 as u8, r[0]] } else { [vec![r.len() as u8 - 1], r].concat() }).collect();
            rows.iter().for_each(|r| if m.large { v.extend((r.len() as u32).to_be_bytes()) } else { v.extend((r.len() as u16).to_be_bytes()) });
            v.extend(rows.concat());
        } else {
            v.extend(rows.concat());
        }
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.psd");
        std::fs::write(&p, v).unwrap();
        (d, p)
    }

    const RGB: [[u16; 4]; 3] = [[10, 10, 30, 40], [50, 60, 70, 80], [90, 100, 110, 120]];

    #[test]
    fn colours() {
        for (large, packed) in [(false, false), (false, true), (true, true), (true, false)] {
            let (_d, p) = write(Made { large, packed, layers: Some(3), ..PLAIN }, &RGB);
            let (x, size) = decode(&p, true).unwrap();
            assert_eq!((x.img.color(), x.channels, x.bits, size), (image::ColorType::Rgb8, 3, 8, (2, 2)));
            assert_eq!(x.img.as_bytes(), [10, 50, 90, 10, 60, 100, 30, 70, 110, 40, 80, 120]);
        }
        let (_d, p) = write(Made { bits: 16, packed: true, ..PLAIN }, &[[1000, 1000, 2, 3], [4; 4], [5; 4]]);
        assert_eq!(decode(&p, true).unwrap().0.img.to_rgb16().get_pixel(0, 0).0, [1000, 4, 5]);
        let (_d, p) = write(Made { mode: 1, ..PLAIN }, &[[9, 20, 30, 40]]);
        assert_eq!(decode(&p, true).unwrap().0.img.to_rgb8().get_pixel(0, 0).0, [9; 3]);
        assert_eq!(decode(&p, false).unwrap().0.img.color(), image::ColorType::L8);
        // No ink at all, and only black.
        let (_d, p) = write(Made { mode: 4, ..PLAIN }, &[[255; 4], [255; 4], [255; 4], [255, 0, 0, 0]]);
        let i = decode(&p, true).unwrap().0.img.to_rgb8();
        assert_eq!((i.get_pixel(0, 0).0, i.get_pixel(1, 0).0), ([255; 3], [0; 3]));
    }

    #[test]
    fn what_can_be_seen() {
        // Half of a red on white, and nothing.
        let all = [[255, 255, 255, 255], [127, 255, 0, 0], [127, 255, 0, 0], [128, 0, 255, 255]];
        let (_d, p) = write(Made { layers: Some(-1), ..PLAIN }, &all);
        let i = decode(&p, true).unwrap().0.img.to_rgba8();
        assert_eq!((i.get_pixel(0, 0).0, i.get_pixel(1, 0).0[3]), ([255, 0, 0, 128], 0));
        // As it is stored.
        let i = decode(&p, false).unwrap().0.img.to_rgba8();
        assert_eq!((i.get_pixel(0, 0).0, i.get_pixel(1, 0).0), ([255, 127, 127, 128], [255, 255, 255, 0]));
        // A selection that somebody has kept.
        let (_d, p) = write(Made { layers: Some(1), ..PLAIN }, &all);
        assert_eq!(decode(&p, true).unwrap().0.img.color(), image::ColorType::Rgb8);
        assert_eq!(decode(&p, false).unwrap().0.img.to_rgba8().get_pixel(0, 0).0, [255, 127, 127, 128]);
        assert_eq!(profile(&p).unwrap(), b"icc");
    }

    #[test]
    fn without_the_picture_of_all() {
        let (_d, p) = write(Made { hollow: true, small: true, ..PLAIN }, &RGB);
        let (x, size) = decode(&p, true).unwrap();
        assert_eq!((x.img.width(), size), (8, (2, 2)));
        let (_d, p) = write(Made { hollow: true, ..PLAIN }, &RGB);
        assert!(decode(&p, true).is_err());
        let (_d, p) = write(Made { mode: 9, small: true, ..PLAIN }, &RGB);
        assert_eq!(decode(&p, true).unwrap().0.img.width(), 8);
    }

    #[test]
    fn broken() {
        let (_d, p) = write(Made { packed: true, layers: Some(-2), small: true, ..PLAIN }, &RGB);
        let all = std::fs::read(&p).unwrap();
        for n in 0..all.len() {
            std::fs::write(&p, &all[..n]).unwrap();
            let _ = decode(&p, true);
        }
        for n in 0..all.len() {
            let mut v = all.clone();
            v[n] ^= 0xff;
            std::fs::write(&p, v).unwrap();
            let _ = decode(&p, true);
        }
    }
}

//! What is in a picture: how often each brightness comes, and what the file says about its colours.
use crate::tex::{self, Decoded};
use anyhow::Result;
use image::{DynamicImage, ImageDecoder, ImageFormat};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::{BufReader, Read};
use std::path::Path;

/// What the file itself says; nothing is guessed from its name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Space {
    #[default]
    Unsaid,
    Named(String),
    /// Of the screen it is meant for, like 2.2.
    Gamma(f32),
    /// Light, as it always is in EXR and HDR, and the colours it is made of if they are told.
    Linear(Option<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tones {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub bits: u8,
    pub float: bool,
    pub space: Space,
    /// 256 numbers for each of grey, grey and alpha, RGB, or RGBA. Light is counted as bright as it is on a screen.
    pub bins: Vec<Vec<u32>>,
    /// Numbers as in the file, without alpha.
    pub min: f32,
    pub max: f32,
    /// Share of the pixels that are brighter than white.
    pub over: f32,
}

struct Sum {
    bins: Vec<Vec<u32>>,
    min: f32,
    max: f32,
    over: u64,
}

fn tally<T: Copy + Sync>(v: &[T], n: usize, white: f32, of: impl Fn(T) -> f32 + Sync, bin: impl Fn(T) -> usize + Sync) -> Sum {
    let none = || Sum { bins: vec![vec![0; 256]; n], min: f32::INFINITY, max: f32::NEG_INFINITY, over: 0 };
    let color = if n % 2 == 0 { n - 1 } else { n };
    v.par_chunks(n << 16).fold(none, |mut s, part| {
        for p in part.chunks_exact(n) {
            let mut over = false;
            for (c, x) in p.iter().enumerate() {
                let f = of(*x);
                if f.is_nan() {
                    continue;
                }
                s.bins[c][bin(*x).min(255)] += 1;
                if c < color {
                    (s.min, s.max) = (s.min.min(f), s.max.max(f));
                    over |= f > white;
                }
            }
            s.over += over as u64;
        }
        s
    }).reduce(none, |mut a, b| {
        a.bins.iter_mut().zip(b.bins).for_each(|(a, b)| a.iter_mut().zip(b).for_each(|(a, b)| *a += b));
        Sum { bins: a.bins, min: a.min.min(b.min), max: a.max.max(b.max), over: a.over + b.over }
    })
}

/// `data`: numbers that are no colours stay as they are.
pub fn count(d: &Decoded, data: bool, space: Space) -> Tones {
    let light = |v: f32| (if data { v } else { tex::screen(v) }.clamp(0.0, 1.0) * 255.0 + 0.5) as usize;
    let eight = |v: &[u8], n| tally(v, n, 255.0, |x| x as f32, |x| x as usize);
    let sixteen = |v: &[u16], n| tally(v, n, 65535.0, |x| x as f32, |x| x as usize >> 8);
    let float = |v: &[f32], n| tally(v, n, 1.0, |x| x, light);
    use DynamicImage as D;
    let mut s = match &d.img {
        D::ImageLuma8(i) => eight(i, 1),
        D::ImageLumaA8(i) => eight(i, 2),
        D::ImageRgb8(i) => eight(i, 3),
        D::ImageRgba8(i) => eight(i, 4),
        D::ImageLuma16(i) => sixteen(i, 1),
        D::ImageLumaA16(i) => sixteen(i, 2),
        D::ImageRgb16(i) => sixteen(i, 3),
        D::ImageRgba16(i) => sixteen(i, 4),
        D::ImageRgb32F(i) => float(i, 3),
        i => float(&i.to_rgba32f(), 4),
    };
    // One channel was read three times, and the last of four is alpha that is not there.
    if d.float {
        match d.channels {
            1 => s.bins.truncate(1),
            3 => s.bins.truncate(3),
            _ => {}
        }
    }
    let (width, height) = (d.img.width(), d.img.height());
    let fine = |v: f32| if v.is_finite() { v } else { v.signum() * f32::MAX };
    let (min, max) = if s.min > s.max { (0.0, 0.0) } else { (fine(s.min), fine(s.max)) };
    Tones { width, height, channels: d.channels, bits: d.bits, float: d.float, space, bins: s.bins, min, max, over: s.over as f32 / (width as f32 * height as f32).max(1.0) }
}

pub fn read(path: &Path) -> Result<Tones> {
    let d = tex::decode(path, true)?;
    Ok(count(&d, tex::is_data(path), space(path)))
}

/// From the head of the file.
pub fn space(path: &Path) -> Space {
    said(path).unwrap_or_default()
}

fn said(path: &Path) -> Option<Space> {
    if crate::psd::is_psd(path) {
        return Some(Space::Named(title(&crate::psd::profile(path)?).unwrap_or_else(|| "ICC".into())));
    }
    let r = tex::reader(path).ok()?;
    match r.format()? {
        ImageFormat::OpenExr => {
            let m = exr::meta::MetaData::read_from_file(path, false).ok()?;
            let c = m.headers.first()?.shared_attributes.chromaticities;
            return Some(Space::Linear(c.map(|c| primaries(c.red.0, c.red.1))));
        }
        ImageFormat::Hdr => return Some(Space::Linear(None)),
        ImageFormat::Png => match png(path) {
            Some(Png::Profile) => {}
            Some(Png::Said(s)) => return Some(s),
            None => return None,
        },
        _ => {}
    }
    let mut dec = r.into_decoder().ok()?;
    let float = matches!(dec.color_type(), image::ColorType::Rgb32F | image::ColorType::Rgba32F);
    match dec.icc_profile().ok().flatten() {
        Some(p) => Some(Space::Named(title(&p).unwrap_or_else(|| "ICC".into()))),
        None => float.then_some(Space::Linear(None)),
    }
}

/// By where red lies, which differs in all that are in use.
fn primaries(x: f32, y: f32) -> String {
    const KNOWN: [(&str, f32, f32); 5] = [("Rec.709", 0.64, 0.33), ("P3", 0.68, 0.32), ("Rec.2020", 0.708, 0.292), ("ACEScg", 0.713, 0.293), ("ACES2065-1", 0.7347, 0.2653)];
    KNOWN.iter().find(|k| (k.1 - x).abs() < 0.002 && (k.2 - y).abs() < 0.002).map_or_else(|| format!("R {x:.3}, {y:.3}"), |k| k.0.into())
}

enum Png {
    Said(Space),
    Profile,
}

/// The newer ways to say it count for more than the older ones.
fn png(path: &Path) -> Option<Png> {
    let mut r = BufReader::new(std::fs::File::open(path).ok()?);
    r.read_exact(&mut [0; 8]).ok()?;
    let (mut profile, mut srgb, mut gamma, mut cicp) = (false, false, None, None);
    loop {
        let mut head = [0; 8];
        if r.read_exact(&mut head).is_err() {
            break;
        }
        let n = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
        let mut body = vec![];
        match &head[4..] {
            b"IDAT" | b"IEND" => break,
            b"iCCP" => profile = true,
            b"sRGB" => srgb = true,
            k @ (b"gAMA" | b"cICP") => {
                r.by_ref().take(n.min(16)).read_to_end(&mut body).ok()?;
                if k == b"gAMA" {
                    gamma = body.get(..4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).filter(|g| *g > 0);
                } else {
                    cicp = body.get(..2).map(|b| (b[0], b[1]));
                }
            }
            _ => {}
        }
        std::io::copy(&mut r.by_ref().take(n - body.len() as u64 + 4), &mut std::io::sink()).ok()?;
    }
    let coded = cicp.map(|c| match c {
        (_, 8) => Space::Linear(None),
        (1, 13) => Space::Named("sRGB".into()),
        (12, 13) => Space::Named("Display P3".into()),
        (9, 16) => Space::Named("Rec.2020 PQ".into()),
        (9, 18) => Space::Named("Rec.2020 HLG".into()),
        (p, t) => Space::Named(format!("cICP {p}/{t}")),
    });
    let gamma = gamma.map(|g| match g as f32 / 1e5 {
        g if (g - 1.0).abs() < 0.001 => Space::Linear(None),
        g => Space::Gamma((100.0 / g).round() / 100.0),
    });
    Some(match coded {
        Some(s) => Png::Said(s),
        None if profile => Png::Profile,
        None if srgb => Png::Said(Space::Named("sRGB".into())),
        None => Png::Said(gamma.unwrap_or_default()),
    })
}

/// What an ICC profile calls itself.
fn title(p: &[u8]) -> Option<String> {
    let four = |at: usize| Some(u32::from_be_bytes(p.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let tag = (0..four(128)?.min(200)).map(|i| 132 + i * 12).find(|&at| p.get(at..at + 4) == Some(b"desc"))?;
    let d = p.get(four(tag + 4)?..)?;
    let of = |at: usize| Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize);
    let name = match d.get(..4)? {
        b"desc" => String::from_utf8_lossy(d.get(12..12usize.checked_add(of(8)?)?)?).into_owned(),
        b"mluc" => {
            let (n, at) = (of(20)?, of(24)?);
            let v: Vec<u16> = d.get(at..at.checked_add(n)?)?.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
            String::from_utf16_lossy(&v)
        }
        _ => return None,
    };
    let name = name.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Luma, Rgba};

    /// Puts chunks after the head of a PNG. Nobody here looks at their sums.
    fn with(path: &Path, chunks: &[(&[u8; 4], &[u8])]) {
        let mut b = std::fs::read(path).unwrap();
        let mut new = vec![];
        for (k, v) in chunks {
            new.extend((v.len() as u32).to_be_bytes());
            new.extend(*k);
            new.extend(*v);
            new.extend([0; 4]);
        }
        b.splice(33..33, new);
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn counted() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        ImageBuffer::from_fn(200, 100, |x, _| if x < 50 { Rgba([255u8, 0, 10, 128]) } else { Rgba([20, 0, 10, 255]) }).save(&p).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.width, t.height, t.channels, t.bits, t.bins.len(), &t.space), (200, 100, 4, 8, 4, &Space::Unsaid));
        assert_eq!((t.bins[0][255], t.bins[0][20], t.bins[1][0], t.bins[3][128], t.min, t.max, t.over), (5000, 15000, 20000, 5000, 0.0, 255.0, 0.0));
        ImageBuffer::from_pixel(70, 70, Luma([51400u16])).save(&p).unwrap();
        let t = read(&p).unwrap();
        assert_eq!((t.bins.len(), t.bins[0][200], t.min), (1, 4900, 51400.0));
        // Light: half of it is as bright as white, or more.
        let img = image::Rgb32FImage::from_fn(10, 10, |x, _| image::Rgb(if x < 5 { [3.0; 3] } else { [0.5, 0.5, f32::NAN] }));
        let d = Decoded { img: DynamicImage::ImageRgb32F(img), channels: 3, bits: 16, float: true };
        let (a, b) = (count(&d, false, Space::Linear(None)), count(&d, true, Space::Unsaid));
        assert_eq!((a.bins[0][188], a.bins[2][188], a.bins[0][255], b.bins[0][128], a.min, a.max, a.over), (50, 0, 50, 50, 0.5, 3.0, 0.5));
    }

    #[test]
    fn what_files_say() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        let of = |c: &[(&[u8; 4], &[u8])]| {
            ImageBuffer::from_pixel(4, 4, Rgba([1u8; 4])).save(&p).unwrap();
            with(&p, c);
            space(&p)
        };
        let gamma = 45455u32.to_be_bytes();
        assert_eq!(of(&[(b"gAMA", &gamma)]), Space::Gamma(2.2));
        assert_eq!(of(&[(b"gAMA", &100000u32.to_be_bytes())]), Space::Linear(None));
        assert_eq!(of(&[(b"gAMA", &gamma), (b"sRGB", &[0])]), Space::Named("sRGB".into()));
        assert_eq!(of(&[(b"sRGB", &[0]), (b"cICP", &[12, 13, 0, 1])]), Space::Named("Display P3".into()));

        let profile = |body: &[u8]| {
            let mut v = vec![0; 128];
            v.extend(1u32.to_be_bytes());
            v.extend(b"desc");
            v.extend(144u32.to_be_bytes());
            v.extend((body.len() as u32).to_be_bytes());
            v.extend(body);
            v
        };
        let old = [&b"desc\0\0\0\0\0\0\0\x05"[..], b"Adobe"].concat();
        assert_eq!(title(&profile(&old)).as_deref(), Some("Adobe"));
        let new = [&b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0cenUS\0\0\0\x04\0\0\0\x1c"[..], b"\0P\03"].concat();
        assert_eq!(title(&profile(&new)).as_deref(), Some("P3"));
        assert_eq!((title(&profile(b"desc")), title(&[0; 10]), title(&profile(&[255; 40]))), (None, None, None));

        use exr::prelude::*;
        let f = d.path().join("a.exr");
        let mut i = Image::from_channels((4, 4), SpecificChannels::rgb(|_: Vec2<usize>| (1.0f32, 0.5f32, 0.0f32)));
        i.write().to_file(&f).unwrap();
        assert_eq!(space(&f), Space::Linear(None));
        i.attributes.chromaticities = Some(attribute::Chromaticities { red: Vec2(0.713, 0.293), green: Vec2(0.165, 0.83), blue: Vec2(0.128, 0.044), white: Vec2(0.32168, 0.33767) });
        i.write().to_file(&f).unwrap();
        assert_eq!(space(&f), Space::Linear(Some("ACEScg".into())));
        assert_eq!(super::read(&f).unwrap().bins.len(), 3);
    }
}

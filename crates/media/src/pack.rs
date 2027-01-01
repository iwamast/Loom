//! One picture made of channels of others. The numbers go over as they are: no colour is managed here, and what is stored
//! as 0.5 stays 0.5.
use crate::tex::{decode, decoded_size};
use anyhow::{Result, anyhow};
use fast_image_resize::images::{Image as FirImage, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ExtendedColorType, ImageEncoder};
use rayon::prelude::*;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Files are read side by side as long as they need no more than this together.
const ROOM: u64 = 1 << 30;
const CHUNK: usize = 1 << 16;

/// Which channel of a picture is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Take {
    R,
    G,
    B,
    A,
    /// The colour made grey.
    Bright,
}

impl Take {
    pub const ALL: [Self; 5] = [Self::R, Self::G, Self::B, Self::A, Self::Bright];
}

enum Px {
    U8(Vec<u8>),
    U16(Vec<u16>),
    F32(Vec<f32>),
}

struct Raw {
    size: (u32, u32),
    /// How many numbers each pixel has.
    n: usize,
    px: Px,
}

fn read(path: &Path) -> Result<(Raw, u8, bool)> {
    use DynamicImage::*;
    let d = decode(path, true)?;
    let size = (d.img.width(), d.img.height());
    if size.0 == 0 || size.1 == 0 {
        return Err(anyhow!("empty image"));
    }
    let (n, px) = match d.img {
        ImageLuma8(i) => (1, Px::U8(i.into_raw())),
        ImageLumaA8(i) => (2, Px::U8(i.into_raw())),
        ImageRgb8(i) => (3, Px::U8(i.into_raw())),
        ImageRgba8(i) => (4, Px::U8(i.into_raw())),
        ImageLuma16(i) => (1, Px::U16(i.into_raw())),
        ImageLumaA16(i) => (2, Px::U16(i.into_raw())),
        ImageRgb16(i) => (3, Px::U16(i.into_raw())),
        ImageRgba16(i) => (4, Px::U16(i.into_raw())),
        ImageRgb32F(i) => (3, Px::F32(i.into_raw())),
        other => (4, Px::F32(other.into_rgba32f().into_raw())),
    };
    Ok((Raw { size, n, px }, d.bits, d.float))
}

/// One channel, in as many bits as are needed for what it is going to be.
enum Plane {
    U8(Vec<u8>),
    U16(Vec<u16>),
    F32(Vec<f32>),
}

fn unit(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

fn to8(v: f32) -> u8 {
    (unit(v) * 255.0 + 0.5) as u8
}

fn to16(v: f32) -> u16 {
    (unit(v) * 65535.0 + 0.5) as u16
}

fn narrow(v: u16) -> u8 {
    ((v as u32 * 255 + 32767) / 65535) as u8
}

fn wide(v: u8) -> u16 {
    v as u16 * 257
}

/// How bright a colour is, of the numbers as they are stored.
fn bright(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn pick<T: Copy + Sync, U: Copy + Default + Send>(v: &[T], n: usize, take: Take, one: impl Fn(T) -> U + Sync, grey: impl Fn([T; 3]) -> U + Sync) -> Option<Vec<U>> {
    let at = match take {
        Take::A if n == 2 || n == 4 => n - 1,
        Take::A => return None,
        _ if n < 3 => 0,
        Take::R => 0,
        Take::G => 1,
        Take::B => 2,
        Take::Bright => 3,
    };
    let mut out = vec![U::default(); v.len() / n];
    out.par_chunks_mut(CHUNK).zip(v.par_chunks(CHUNK * n)).for_each(|(o, v)| {
        for (o, p) in o.iter_mut().zip(v.chunks_exact(n)) {
            *o = if take == Take::Bright && n >= 3 { grey([p[0], p[1], p[2]]) } else { one(p[at]) };
        }
    });
    Some(out)
}

impl Raw {
    fn has_alpha(&self) -> bool {
        self.n == 2 || self.n == 4
    }

    fn plane(&self, take: Take, invert: bool, deep: bool) -> Option<Plane> {
        let mut p = match &self.px {
            Px::U8(v) if deep => Plane::U16(pick(v, self.n, take, wide, |[r, g, b]| to16(bright(r as f32, g as f32, b as f32) / 255.0))?),
            Px::U8(v) => Plane::U8(pick(v, self.n, take, |v| v, |[r, g, b]| to8(bright(r as f32, g as f32, b as f32) / 255.0))?),
            Px::U16(v) => Plane::U16(pick(v, self.n, take, |v| v, |[r, g, b]| to16(bright(r as f32, g as f32, b as f32) / 65535.0))?),
            Px::F32(v) => Plane::F32(pick(v, self.n, take, unit, |[r, g, b]| unit(bright(unit(r), unit(g), unit(b))))?),
        };
        if invert {
            match &mut p {
                Plane::U8(v) => v.par_iter_mut().for_each(|v| *v = 255 - *v),
                Plane::U16(v) => v.par_iter_mut().for_each(|v| *v = 65535 - *v),
                Plane::F32(v) => v.par_iter_mut().for_each(|v| *v = 1.0 - *v),
            }
        }
        Some(p)
    }

    /// Red, green and blue say the same everywhere.
    fn is_grey(&self) -> bool {
        fn all<T: PartialEq + Sync>(v: &[T], n: usize) -> bool {
            v.par_chunks(CHUNK * n).all(|c| c.chunks_exact(n).all(|p| p[0] == p[1] && p[1] == p[2]))
        }
        self.n < 3 || match &self.px {
            Px::U8(v) => all(v, self.n),
            Px::U16(v) => all(v, self.n),
            Px::F32(v) => all(v, self.n),
        }
    }

    /// Some of it is darker than black or brighter than white, which is lost.
    fn is_cut(&self) -> bool {
        matches!(&self.px, Px::F32(v) if v.par_iter().any(|v| !(0.0..=1.0).contains(v)))
    }
}

fn scale(bytes: &[u8], from: (u32, u32), pt: PixelType, to: (u32, u32)) -> Result<Vec<u8>> {
    let src = ImageRef::new(from.0, from.1, bytes, pt)?;
    let mut dst = FirImage::new(to.0, to.1, pt);
    // Made larger, nothing may get brighter or darker than it was, as it would with sharper ways.
    let filter = if to.0 > from.0 || to.1 > from.1 { FilterType::Bilinear } else { FilterType::Box };
    Resizer::new().resize(&src, &mut dst, &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter)).use_alpha(false))?;
    Ok(dst.into_vec())
}

impl Plane {
    fn sized(self, from: (u32, u32), to: (u32, u32)) -> Result<Self> {
        if from == to {
            return Ok(self);
        }
        Ok(match self {
            Self::U8(v) => Self::U8(scale(&v, from, PixelType::U8, to)?),
            Self::U16(v) => Self::U16(bytemuck::pod_collect_to_vec(&scale(bytemuck::cast_slice(&v), from, PixelType::U16, to)?)),
            Self::F32(v) => Self::F32(bytemuck::pod_collect_to_vec(&scale(bytemuck::cast_slice(&v), from, PixelType::F32, to)?)),
        })
    }

    fn in8(self) -> Vec<u8> {
        match self {
            Self::U8(v) => v,
            Self::U16(v) => v.into_par_iter().map(narrow).collect(),
            Self::F32(v) => v.into_par_iter().map(to8).collect(),
        }
    }

    fn in16(self) -> Vec<u16> {
        match self {
            Self::U8(v) => v.into_par_iter().map(wide).collect(),
            Self::U16(v) => v,
            Self::F32(v) => v.into_par_iter().map(to16).collect(),
        }
    }
}

/// What has to be known about a picture, and enough of it to see what will come out.
pub struct Small {
    pub size: (u32, u32),
    pub bits: u8,
    pub float: bool,
    pub alpha: bool,
    pub grey: bool,
    pub cut: bool,
    small: (u32, u32),
    /// Red or grey, then green, blue and the brightness of colours.
    planes: Vec<Vec<u8>>,
    a: Option<Vec<u8>>,
}

impl Small {
    /// `max`: the longer side of what is kept of it.
    pub fn read(path: &Path, max: u32) -> Result<Self> {
        let (raw, bits, float) = read(path)?;
        let (grey, size) = (raw.is_grey(), raw.size);
        let small = long(size, max.min(size.0.max(size.1)));
        let get = |t: Take| raw.plane(t, false, false).map(|p| p.sized(size, small).map(Plane::in8)).transpose();
        let of: &[Take] = if grey { &[Take::R] } else { &[Take::R, Take::G, Take::B, Take::Bright] };
        let planes = of.iter().filter_map(|t| get(*t).transpose()).collect::<Result<_>>()?;
        Ok(Self { size, bits, float, alpha: raw.has_alpha(), grey, cut: raw.is_cut(), small, planes, a: get(Take::A)? })
    }

    fn plane(&self, t: Take) -> Option<&Vec<u8>> {
        match t {
            Take::A => self.a.as_ref(),
            _ if self.grey => self.planes.first(),
            Take::R => self.planes.first(),
            Take::G => self.planes.get(1),
            Take::B => self.planes.get(2),
            Take::Bright => self.planes.get(3),
        }
    }
}

/// Where a channel of the new picture comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Slot<T> {
    From { of: T, take: Take, invert: bool },
    Value(f32),
}

/// Sides with that length of the longer one.
pub fn long((w, h): (u32, u32), to: u32) -> (u32, u32) {
    let side = |v: u32| ((v as u64 * to as u64 + w.max(h) as u64 / 2) / w.max(h).max(1) as u64).max(1) as u32;
    (side(w), side(h))
}

/// The one that the others are made as large as.
pub fn largest(sizes: impl Iterator<Item = (u32, u32)>) -> Option<(u32, u32)> {
    sizes.reduce(|a, b| if b.0.max(b.1) > a.0.max(a.1) { b } else { a })
}

/// The same picture in another size, give or take what is lost when sides are rounded.
pub fn same_shape(a: (u32, u32), b: (u32, u32)) -> bool {
    let (a, b) = if a.0.max(a.1) < b.0.max(b.1) { (a, b) } else { (b, a) };
    let k = a.0.max(a.1) as f64 / b.0.max(b.1).max(1) as f64;
    (b.0 as f64 * k - a.0 as f64).abs() < 1.0 && (b.1 as f64 * k - a.1 as f64).abs() < 1.0
}

/// Red, green, blue and alpha of what will come out, no larger than `max`. What is not known yet is black.
pub fn preview(slots: &[Slot<&Small>], to: (u32, u32), max: u32) -> Result<((u32, u32), Vec<[u8; 4]>)> {
    let to = long(to, max.min(to.0.max(to.1)));
    let mut out = vec![[0, 0, 0, 255]; to.0 as usize * to.1 as usize];
    for (n, s) in slots.iter().enumerate() {
        match s {
            Slot::Value(v) => out.iter_mut().for_each(|o| o[n] = to8(*v)),
            Slot::From { of, take, invert } => {
                let Some(p) = of.plane(*take) else { continue };
                let other;
                let p = if of.small == to { p } else {
                    other = scale(p, of.small, PixelType::U8, to)?;
                    &other
                };
                out.iter_mut().zip(p).for_each(|(o, v)| o[n] = if *invert { 255 - v } else { *v });
            }
        }
    }
    Ok((to, out))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// Three of them, or four.
    pub slots: Vec<Slot<PathBuf>>,
    /// Length of the longer side, or as large as the largest of the pictures.
    pub long: Option<u32>,
    pub deep: bool,
    pub tga: bool,
}

/// Why nothing came out. The number is that of the slot.
#[derive(Debug)]
pub enum Why {
    Stopped,
    Unread(usize, anyhow::Error),
    Shape(usize, (u32, u32)),
    NoAlpha(usize),
    Unwritten(anyhow::Error),
}

enum Out {
    U8(Vec<u8>),
    U16(Vec<u16>),
}

fn weave<T: Copy + Default + Send + Sync>(planes: &[Result<Vec<T>, T>], len: usize) -> Vec<T> {
    let n = planes.len();
    let mut out = vec![T::default(); len * n];
    out.par_chunks_mut(CHUNK * n).enumerate().for_each(|(i, o)| {
        for (k, p) in planes.iter().enumerate() {
            match p {
                Ok(v) => o[k..].iter_mut().step_by(n).zip(&v[i * CHUNK..]).for_each(|(o, v)| *o = *v),
                Err(v) => o[k..].iter_mut().step_by(n).for_each(|o| *o = *v),
            }
        }
    });
    out
}

/// Fails as soon as it is stopped.
struct Stop<'a, W>(W, &'a AtomicBool);

impl<W: Write> Write for Stop<'_, W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.1.load(Ordering::Relaxed) { Err(std::io::Error::other("stopped")) } else { self.0.write(b) }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Makes the picture and writes it to `to`, a new file. What is there of it after a failure is for the caller to remove.
pub fn make(r: &Recipe, to: &Path, stop: &AtomicBool) -> Result<(u32, u32), Why> {
    let halt = || if stop.load(Ordering::Relaxed) { Err(Why::Stopped) } else { Ok(()) };
    halt()?;
    // A file may be in more than one slot, and is read once.
    let mut files: Vec<(&Path, Vec<usize>)> = vec![];
    for (n, s) in r.slots.iter().enumerate() {
        if let Slot::From { of, .. } = s {
            match files.iter_mut().find(|f| f.0 == of) {
                Some(f) => f.1.push(n),
                None => files.push((of, vec![n])),
            }
        }
    }
    type Got = ((u32, u32), Vec<(usize, Plane)>);
    let get = |(path, slots): &(&Path, Vec<usize>)| -> Result<Got, Why> {
        halt()?;
        let raw = read(path).map_err(|e| Why::Unread(slots[0], e))?.0;
        halt()?;
        let planes = slots.iter().map(|n| match &r.slots[*n] {
            Slot::From { take, invert, .. } => raw.plane(*take, *invert, r.deep).map(|p| (*n, p)).ok_or(Why::NoAlpha(*n)),
            Slot::Value(_) => unreachable!(),
        }).collect::<Result<_, _>>()?;
        Ok((raw.size, planes))
    };
    let needed: u64 = files.iter().map(|f| decoded_size(f.0).unwrap_or(0)).sum();
    let got: Vec<Got> = if needed <= ROOM { files.par_iter().map(get).collect::<Result<_, _>>()? } else { files.iter().map(get).collect::<Result<_, _>>()? };
    let whole = largest(got.iter().map(|g| g.0)).ok_or_else(|| Why::Unwritten(anyhow!("no picture")))?;
    if let Some(g) = got.iter().find(|g| !same_shape(g.0, whole)) {
        return Err(Why::Shape(g.1[0].0, g.0));
    }
    let size = r.long.map_or(whole, |n| long(whole, n));
    let len = size.0 as usize * size.1 as usize;
    let deep = r.deep && !r.tga;
    let mut planes: Vec<(usize, Plane)> = got.into_iter().flat_map(|(from, v)| v.into_iter().map(move |p| (from, p)))
        .collect::<Vec<_>>().into_par_iter().map(|(from, (n, p))| { halt()?; p.sized(from, size).map(|p| (n, p)).map_err(|e| Why::Unread(n, e)) }).collect::<Result<_, _>>()?;
    let mut at = |n: usize| planes.iter().position(|p| p.0 == n).map(|i| planes.swap_remove(i).1);
    let value = |s: &Slot<PathBuf>| if let Slot::Value(v) = s { *v } else { 0.0 };
    let out = if deep {
        Out::U16(weave(&r.slots.iter().enumerate().map(|(n, s)| at(n).map(Plane::in16).ok_or(to16(value(s)))).collect::<Vec<_>>(), len))
    } else {
        Out::U8(weave(&r.slots.iter().enumerate().map(|(n, s)| at(n).map(Plane::in8).ok_or(to8(value(s)))).collect::<Vec<_>>(), len))
    };
    halt()?;
    write(&out, size, r.slots.len() == 4, r.tga, to, stop).map_err(|e| if stop.load(Ordering::Relaxed) { Why::Stopped } else { Why::Unwritten(e) })?;
    Ok(size)
}

fn write(out: &Out, (w, h): (u32, u32), alpha: bool, tga: bool, to: &Path, stop: &AtomicBool) -> Result<()> {
    use image::codecs::{png, tga::TgaEncoder};
    let mut f = Stop(BufWriter::with_capacity(1 << 20, std::fs::File::create_new(to)?), stop);
    let (bytes, color): (&[u8], _) = match (out, alpha) {
        (Out::U8(v), false) => (v, ExtendedColorType::Rgb8),
        (Out::U8(v), true) => (v, ExtendedColorType::Rgba8),
        (Out::U16(v), false) => (bytemuck::cast_slice(v), ExtendedColorType::Rgb16),
        (Out::U16(v), true) => (bytemuck::cast_slice(v), ExtendedColorType::Rgba16),
    };
    if tga {
        // Every program can read one that is not compressed.
        TgaEncoder::new(&mut f).disable_rle().write_image(bytes, w, h, color)?;
    } else {
        png::PngEncoder::new_with_quality(&mut f, png::CompressionType::Fast, png::FilterType::Adaptive).write_image(bytes, w, h, color)?;
    }
    f.flush()?;
    f.0.get_ref().sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Luma, LumaA, Rgb, Rgba};
    use std::sync::atomic::AtomicBool;

    const GO: AtomicBool = AtomicBool::new(false);

    struct Dir(tempfile::TempDir);

    impl Dir {
        fn at(&self, n: &str) -> PathBuf {
            self.0.path().join(n)
        }

        fn from(&self, n: &str, take: Take) -> Slot<PathBuf> {
            Slot::From { of: self.at(n), take, invert: false }
        }

        fn inverted(&self, n: &str, take: Take) -> Slot<PathBuf> {
            Slot::From { of: self.at(n), take, invert: true }
        }

        fn make(&self, slots: Vec<Slot<PathBuf>>, deep: bool, tga: bool, long: Option<u32>) -> Result<DynamicImage, Why> {
            let to = self.at(if tga { "out.tga" } else { "out.png" });
            let _ = std::fs::remove_file(&to);
            make(&Recipe { slots, long, deep, tga }, &to, &GO)?;
            Ok(decode(&to, true).unwrap().img)
        }
    }

    fn dir() -> Dir {
        let d = Dir(tempfile::tempdir().unwrap());
        // No two pixels are the same in what they say about where they are.
        ImageBuffer::from_fn(16, 8, |x, y| Rgb([(x * 10) as u8, (y * 20) as u8, (x + y) as u8 * 3])).save(d.at("rgb.png")).unwrap();
        ImageBuffer::from_fn(16, 8, |x, y| Rgba([1u8, 2, 3, (x * 16 + y) as u8])).save(d.at("rgba.png")).unwrap();
        ImageBuffer::from_fn(16, 8, |x, y| Luma([(x * 16 + y) as u8])).save(d.at("grey.png")).unwrap();
        ImageBuffer::from_fn(16, 8, |x, y| Luma([(x * 4000 + y * 77) as u16])).save(d.at("grey16.png")).unwrap();
        ImageBuffer::from_fn(16, 8, |x, y| LumaA([7u8, (x + y) as u8])).save(d.at("la.png")).unwrap();
        d
    }

    #[test]
    fn every_channel_goes_where_it_belongs() {
        let d = dir();
        use Take::*;
        for tga in [false, true] {
            let i = d.make(vec![d.from("rgb.png", B), d.from("rgb.png", R), d.from("rgb.png", G)], false, tga, None).unwrap();
            assert_eq!(i.color(), image::ColorType::Rgb8);
            let i = i.into_rgb8();
            assert!((0..8).all(|y| (0..16).all(|x| i.get_pixel(x, y).0 == [(x + y) as u8 * 3, (x * 10) as u8, (y * 20) as u8])));
            let i = d.make(vec![d.from("rgba.png", A), d.from("grey.png", R), Slot::Value(0.5), d.inverted("grey.png", G)], false, tga, None).unwrap();
            assert_eq!(i.color(), image::ColorType::Rgba8);
            let i = i.into_rgba8();
            assert!((0..8).all(|y| (0..16).all(|x| { let v = (x * 16 + y) as u8; i.get_pixel(x, y).0 == [v, v, 128, 255 - v] })));
        }
        // Brightness, and the alpha of grey pictures.
        let i = d.make(vec![d.from("rgb.png", Bright), d.from("grey.png", Bright), d.from("la.png", A)], false, false, None).unwrap().into_rgb8();
        let p = i.get_pixel(9, 5).0;
        assert_eq!(p, [(0.2126f32 * 90.0 + 0.7152 * 100.0 + 0.0722 * 42.0).round() as u8, 149, 14]);
        // Values at the ends.
        let i = d.make(vec![d.from("grey.png", R), Slot::Value(1.0), Slot::Value(0.0)], false, false, None).unwrap().into_rgb8();
        assert_eq!(i.get_pixel(3, 3).0[1..], [255, 0]);
    }

    #[test]
    fn eight_and_sixteen_bits() {
        let d = dir();
        use Take::*;
        let slots = || vec![d.from("grey16.png", R), d.from("grey.png", R), Slot::Value(0.5)];
        let i = d.make(slots(), true, false, None).unwrap();
        assert_eq!(i.color(), image::ColorType::Rgb16);
        let i = i.into_rgb16();
        assert!((0..8).all(|y| (0..16).all(|x| i.get_pixel(x, y).0 == [(x * 4000 + y * 77) as u16, (x * 16 + y) as u16 * 257, 32768])));
        let i = d.make(slots(), false, false, None).unwrap().into_rgb8();
        assert!((0..8).all(|y| (0..16).all(|x| i.get_pixel(x, y).0[0] == ((x * 4000 + y * 77) as f64 / 257.0).round() as u8)));
        // There and back again, nothing is lost.
        assert!((0..=255u8).all(|v| narrow(wide(v)) == v && to8(v as f32 / 255.0) == v));
        assert!((0..=65535u16).all(|v| to16(v as f32 / 65535.0) == v));
        // This kind of file has no more than eight.
        assert_eq!(d.make(slots(), true, true, None).unwrap().color(), image::ColorType::Rgb8);
        let i = d.make(vec![d.inverted("grey16.png", R), Slot::Value(0.0), Slot::Value(0.0), Slot::Value(1.0)], true, false, None).unwrap().into_rgba16();
        assert_eq!(i.get_pixel(2, 1).0, [65535 - 8077, 0, 0, 65535]);
    }

    #[test]
    fn sizes() {
        let d = dir();
        ImageBuffer::from_pixel(32, 16, Luma([200u8])).save(d.at("large.png")).unwrap();
        ImageBuffer::from_pixel(8, 8, Luma([9u8])).save(d.at("square.png")).unwrap();
        ImageBuffer::from_fn(2, 1, |x, _| Luma([if x == 0 { 0u8 } else { 255 }])).save(d.at("edge.png")).unwrap();
        let three = |a: &str| vec![d.from(a, Take::R), d.from("grey.png", Take::R), Slot::Value(1.0)];
        let i = d.make(three("large.png"), false, false, None).unwrap().into_rgb8();
        assert_eq!((i.dimensions(), i.get_pixel(20, 9).0[0]), ((32, 16), 200));
        let i = d.make(three("large.png"), false, false, Some(8)).unwrap().into_rgb8();
        // What is made smaller is the mean of what was there.
        assert_eq!((i.dimensions(), i.get_pixel(0, 0).0), ((8, 4), [200, 9, 255]));
        assert_eq!(d.make(three("large.png"), false, false, Some(64)).unwrap().into_rgb8().dimensions(), (64, 32));
        assert!(matches!(d.make(three("square.png"), false, false, None), Err(Why::Shape(0, (8, 8)))));
        // No overshoot, and steps in between.
        let i = d.make(vec![d.from("edge.png", Take::R), d.from("large.png", Take::R), Slot::Value(0.0)], false, false, None).unwrap().into_rgb8();
        let row: Vec<u8> = (0..32).map(|x| i.get_pixel(x, 3).0[0]).collect();
        assert!(row.is_sorted() && row[0] == 0 && row[31] == 255 && row.iter().filter(|v| (1..255).contains(*v)).count() > 8, "{row:?}");
        assert!(same_shape((2048, 1024), (512, 256)) && same_shape((1000, 333), (500, 167)) && !same_shape((2048, 1024), (1024, 1024)) && !same_shape((1024, 2048), (2048, 1024)));
        assert_eq!((long((4096, 2048), 1024), long((3, 3000), 512)), ((1024, 512), (1, 512)));
    }

    #[test]
    fn kinds_of_files() {
        let d = dir();
        let all = ImageBuffer::from_fn(16, 8, |x, y| Rgb([(x * 10) as u8, (y * 20) as u8, 30]));
        for n in ["a.tga", "a.tif"] {
            all.save(d.at(n)).unwrap();
            let i = d.make(vec![d.from(n, Take::G), d.from(n, Take::B), d.from(n, Take::R)], false, false, None).unwrap().into_rgb8();
            assert_eq!(i.get_pixel(5, 3).0, [60, 30, 50], "{n}");
        }
        ImageBuffer::from_pixel(16, 8, Luma([77u8])).save(d.at("a.jpg")).unwrap();
        assert_eq!(d.make(vec![d.from("a.jpg", Take::R), Slot::Value(0.0), Slot::Value(0.0)], false, false, None).unwrap().into_rgb8().get_pixel(3, 3).0[0], 77);
        // Few colours with a list of them, one bit for each pixel, and a colour that stands for nothing.
        let mut b = vec![];
        {
            let e = png_writer(&mut b, 2, 1, 3, 1);
            e.0.extend(chunk(b"PLTE", &[10, 20, 30, 200, 100, 50]));
            e.0.extend(chunk(b"tRNS", &[128]));
            e.0.extend(chunk(b"IDAT", &stored(&[0, 0b0100_0000])));
            e.0.extend(chunk(b"IEND", &[]));
        }
        std::fs::write(d.at("few.png"), &b).unwrap();
        let i = d.make(vec![d.from("few.png", Take::R), d.from("few.png", Take::B), d.from("few.png", Take::A)], false, false, None).unwrap().into_rgb8();
        assert_eq!((i.get_pixel(0, 0).0, i.get_pixel(1, 0).0), ([10, 30, 128], [200, 50, 255]));
        let mut b = vec![];
        {
            let e = png_writer(&mut b, 2, 1, 0, 1);
            e.0.extend(chunk(b"IDAT", &stored(&[0, 0b0100_0000])));
            e.0.extend(chunk(b"IEND", &[]));
        }
        std::fs::write(d.at("bw.png"), &b).unwrap();
        let s = Small::read(&d.at("bw.png"), 64).unwrap();
        assert_eq!((s.grey, s.alpha, &s.planes[0][..]), (true, false, &[0u8, 255][..]));
        // Light: what is out of range is cut off, and that is known.
        ImageBuffer::from_fn(4, 4, |x, _| Rgb([x as f32, 0.5, -1.0])).save(d.at("a.exr")).unwrap();
        let i = d.make(vec![d.from("a.exr", Take::R), d.from("a.exr", Take::G), d.from("a.exr", Take::B)], true, false, None).unwrap().into_rgb16();
        assert_eq!((i.get_pixel(0, 0).0, i.get_pixel(3, 0).0), ([0, 32768, 0], [65535, 32768, 0]));
        assert!(Small::read(&d.at("a.exr"), 64).unwrap().cut && !Small::read(&d.at("rgb.png"), 64).unwrap().cut);
        // What is no picture that can be read.
        std::fs::write(d.at("a.psd"), b"8BPS\0\x01").unwrap();
        std::fs::write(d.at("broken.png"), &std::fs::read(d.at("rgb.png")).unwrap()[..60]).unwrap();
        for n in ["a.psd", "broken.png", "none.png"] {
            assert!(Small::read(&d.at(n), 64).is_err(), "{n}");
            assert!(matches!(d.make(vec![Slot::Value(0.0), d.from(n, Take::R), Slot::Value(0.0)], false, false, None), Err(Why::Unread(1, _))), "{n}");
        }
        assert!(matches!(d.make(vec![d.from("grey.png", Take::R), Slot::Value(0.0), d.from("rgb.png", Take::A)], false, false, None), Err(Why::NoAlpha(2))));
    }

    struct Png<'a>(&'a mut Vec<u8>);

    fn png_writer(b: &mut Vec<u8>, w: u8, h: u8, color: u8, bits: u8) -> Png<'_> {
        b.extend(b"\x89PNG\r\n\x1a\n");
        b.extend(chunk(b"IHDR", &[0, 0, 0, w, 0, 0, 0, h, bits, color, 0, 0, 0]));
        Png(b)
    }

    fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = (data.len() as u32).to_be_bytes().to_vec();
        v.extend(name);
        v.extend(data);
        let crc = !v[4..].iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
        v.extend(crc.to_be_bytes());
        v
    }

    fn stored(d: &[u8]) -> Vec<u8> {
        let (a, b) = d.iter().fold((1u32, 0u32), |(a, b), v| ((a + *v as u32) % 65521, (a + *v as u32 + b) % 65521));
        let n = d.len() as u16;
        [&[0x78, 1, 1][..], &n.to_le_bytes(), &(!n).to_le_bytes(), d, &(b << 16 | a).to_be_bytes()].concat()
    }

    #[test]
    fn another_way_to_pack() {
        let d = dir();
        d.make(vec![d.from("grey.png", Take::R), d.inverted("grey.png", Take::R), Slot::Value(0.25)], false, false, None).unwrap().save(d.at("orm.png")).unwrap();
        ImageBuffer::from_pixel(16, 8, Luma([33u8])).save(d.at("h.png")).unwrap();
        let i = d.make(vec![d.from("orm.png", Take::R), d.from("orm.png", Take::G), d.from("h.png", Take::R)], false, false, None).unwrap().into_rgb8();
        assert!((0..8).all(|y| (0..16).all(|x| { let v = (x * 16 + y) as u8; i.get_pixel(x, y).0 == [v, 255 - v, 33] })));
    }

    #[test]
    fn what_will_come_out() {
        let d = dir();
        let (a, b) = (Small::read(&d.at("rgb.png"), 8).unwrap(), Small::read(&d.at("grey.png"), 512).unwrap());
        assert_eq!((a.grey, a.alpha, a.bits, a.size, a.small, b.grey, b.small), (false, false, 8, (16, 8), (8, 4), true, (16, 8)));
        assert_eq!((Small::read(&d.at("grey16.png"), 8).unwrap().bits, Small::read(&d.at("la.png"), 8).unwrap().alpha), (16, true));
        let (size, px) = preview(&[Slot::From { of: &b, take: Take::G, invert: true }, Slot::Value(0.5), Slot::From { of: &a, take: Take::R, invert: false }], (16, 8), 512).unwrap();
        assert_eq!((size, px.len(), px[17][0], px[17][1], px[17][3]), ((16, 8), 128, 255 - 17, 128, 255));
        // The same numbers as in the file, when nothing is made smaller.
        let (_, px) = preview(&[Slot::From { of: &b, take: Take::R, invert: false }, Slot::Value(0.3), Slot::Value(0.7)], (16, 8), 512).unwrap();
        let i = d.make(vec![d.from("grey.png", Take::R), Slot::Value(0.3), Slot::Value(0.7)], false, false, None).unwrap().into_rgb8();
        assert!(i.pixels().zip(&px).all(|(a, b)| a.0[..] == b[..3]));
    }

    #[test]
    fn stopped() {
        let d = dir();
        let r = Recipe { slots: vec![d.from("grey.png", Take::R), Slot::Value(0.0), Slot::Value(0.0)], long: None, deep: false, tga: false };
        assert!(matches!(make(&r, &d.at("x.png"), &AtomicBool::new(true)), Err(Why::Stopped)));
        assert!(!d.at("x.png").exists());
        // While it is written.
        let mut w = Stop(vec![], &AtomicBool::new(true));
        assert!(w.write(&[1]).is_err());
        // Nothing that is there is written over.
        std::fs::write(d.at("x.png"), "mine").unwrap();
        assert!(matches!(make(&r, &d.at("x.png"), &GO), Err(Why::Unwritten(_))));
        assert_eq!(std::fs::read(d.at("x.png")).unwrap(), b"mine");
    }

    /// `LOOM_SPEED`: a folder to work in. Three pictures of 4096 pixels into one.
    #[test]
    #[ignore]
    fn speed() {
        let d = PathBuf::from(std::env::var_os("LOOM_SPEED").unwrap());
        let noise = |x: u32, y: u32, k: u32| ((((x * 7 + y * 13 + k) as f32 * 0.01).sin() * 60.0 + 128.0) as u32 + (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503) >> 3) % 17) as u8;
        for (k, n) in ["S_AO.png", "S_Roughness.png", "S_Metallic.png"].into_iter().enumerate() {
            if !d.join(n).exists() {
                ImageBuffer::from_fn(4096, 4096, |x, y| Luma([noise(x, y, k as u32 * 99)])).save(d.join(n)).unwrap();
            }
        }
        let f = |n: &str| Slot::From { of: d.join(n), take: Take::R, invert: false };
        let t = std::time::Instant::now();
        let s: Vec<Small> = ["S_AO.png", "S_Roughness.png", "S_Metallic.png"].par_iter().map(|n| Small::read(&d.join(n), 1024).unwrap()).collect();
        let v: Vec<_> = s.iter().map(|of| Slot::From { of, take: Take::R, invert: false }).collect();
        preview(&v, (4096, 4096), 1024).unwrap();
        println!("preview {} ms", t.elapsed().as_millis());
        for (deep, tga) in [(false, false), (true, false), (false, true)] {
            let to = d.join("S_ORM.tmp");
            let _ = std::fs::remove_file(&to);
            let t = std::time::Instant::now();
            make(&Recipe { slots: vec![f("S_AO.png"), f("S_Roughness.png"), f("S_Metallic.png")], long: None, deep, tga }, &to, &GO).unwrap();
            println!("deep {deep} tga {tga}: {} ms, {} MB", t.elapsed().as_millis(), std::fs::metadata(&to).unwrap().len() >> 20);
        }
    }
}

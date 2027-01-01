use crate::{inside, pdf, psd};
use anyhow::{Result, anyhow};
use fast_image_resize::images::{Image as FirImage, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader};
use std::io::BufReader;
use std::path::Path;

pub struct Thumb {
    pub rgb: Vec<u8>,
    /// One for each pixel. Empty if all of it can be seen.
    pub alpha: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub channels: u8,
    pub bits: u8,
    pub float: bool,
}

pub(crate) fn reader(path: &Path) -> Result<ImageReader<BufReader<std::fs::File>>> {
    let mut r = ImageReader::open(path)?.with_guessed_format()?;
    // The default 512 MiB limit rejects 8K float images; the worker's budget guards memory instead.
    r.no_limits();
    Ok(r)
}

/// Rough peak memory needed to decode a file, read from its header.
pub fn decoded_size(path: &Path) -> Option<u64> {
    if psd::is_psd(path) {
        return psd::decoded_size(path);
    }
    if inside::is_ai(path) || inside::is_pur(path) {
        return Some(32 << 20);
    }
    let r = reader(path).ok()?;
    if r.format() == Some(ImageFormat::OpenExr) {
        let m = exr::meta::MetaData::read_from_file(path, false).ok()?;
        // Everything becomes 3 x f32, next to the decompressed source.
        return Some(m.headers.first()?.layer_size.area() as u64 * 24);
    }
    Some(r.into_decoder().ok()?.total_bytes().saturating_mul(2))
}

pub struct Decoded {
    pub img: DynamicImage,
    pub channels: u8,
    pub bits: u8,
    pub float: bool,
}

/// Full-size pixels. `alpha` keeps the alpha channel of EXR files, which costs a third more memory.
pub fn decode(path: &Path, alpha: bool) -> Result<Decoded> {
    if psd::is_psd(path) {
        return Ok(psd::decode(path, false)?.0);
    }
    let r = reader(path)?;
    if r.format() == Some(ImageFormat::OpenExr) {
        return decode_exr(path, alpha);
    }
    let dec = r.into_decoder()?;
    let c = dec.original_color_type();
    let float = matches!(dec.color_type(), image::ColorType::Rgb32F | image::ColorType::Rgba32F);
    let channels = c.channel_count();
    Ok(Decoded { img: DynamicImage::from_decoder(dec)?, channels, bits: (c.bits_per_pixel() / channels as u16) as u8, float })
}

/// Reads any flat EXR: RGB, or single-channel files (displacement, depth, masks) as grey.
fn decode_exr(path: &Path, alpha: bool) -> Result<Decoded> {
    use exr::prelude::*;
    let img = read()
        .no_deep_data()
        .largest_resolution_level()
        .all_channels()
        .first_valid_layer()
        .all_attributes()
        .from_file(path)?;
    let layer = &img.layer_data;
    let (w, h) = (layer.size.width(), layer.size.height());
    let ch = &layer.channel_data.list;
    // Channel names may carry a layer prefix ("diffuse.R").
    let find = |n: &str| {
        ch.iter().find(|c| c.name.to_string().rsplit('.').next().is_some_and(|s| s.eq_ignore_ascii_case(n)))
    };
    let first = ch.first().ok_or_else(|| anyhow!("no channels"))?;
    let pick = match (find("R"), find("G"), find("B")) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        _ => [find("Y").unwrap_or(first); 3],
    };
    let pick: Vec<_> = pick.into_iter().chain(find("A").filter(|_| alpha)).collect();
    let n = pick.len();
    let mut out = vec![0f32; w * h * n];
    for (i, c) in pick.iter().enumerate() {
        if c.sample_data.len() != w * h {
            return Err(anyhow!("subsampled channels are not supported"));
        }
        for (o, v) in out[i..].iter_mut().step_by(n).zip(c.sample_data.values_as_f32()) {
            *o = v;
        }
    }
    let half = matches!(first.sample_data, FlatSamples::F16(_));
    let int = matches!(first.sample_data, FlatSamples::U32(_));
    let (w, h) = (w as u32, h as u32);
    let img = match n {
        4 => ImageBuffer::from_raw(w, h, out).map(DynamicImage::ImageRgba32F),
        _ => ImageBuffer::from_raw(w, h, out).map(DynamicImage::ImageRgb32F),
    };
    Ok(Decoded {
        img: img.ok_or_else(|| anyhow!("bad size"))?,
        channels: ch.len().min(255) as u8,
        bits: if half { 16 } else { 32 },
        float: !int,
    })
}

fn resize(bytes: &[u8], from: (u32, u32), pt: PixelType, to: (u32, u32)) -> Result<Vec<u8>> {
    // Alpha holds data (masks, roughness) in game textures: never premultiply by it.
    scale(bytes, from, pt, to, false)
}

/// `cut`: alpha says what can be seen, so that the colour of what cannot does not leak into the edges.
fn scale(bytes: &[u8], (w, h): (u32, u32), pt: PixelType, (tw, th): (u32, u32), cut: bool) -> Result<Vec<u8>> {
    let src = ImageRef::new(w, h, bytes, pt)?;
    let mut dst = FirImage::new(tw, th, pt);
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Box)).use_alpha(cut);
    Resizer::new().resize(&src, &mut dst, &opts)?;
    Ok(dst.into_vec())
}

/// Linear light to sRGB with a Reinhard curve, for colour images.
fn tonemap(v: f32) -> u8 {
    let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
    let v = v / (1.0 + v);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Light as it is written for screens. What is brighter than white is white.
pub fn screen(v: f32) -> f32 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Eight bits for each channel, with the longer side no longer than `max`. Light in floats is written as on screen.
pub fn rgba(path: &Path, max: u32) -> Result<image::RgbaImage> {
    Ok(surface(path, max, true, false)?.0.unwrap())
}

/// The same picture as a colour, and as plain numbers with sides that can be divided by four, whichever is wanted.
pub fn surface(path: &Path, max: u32, color: bool, data: bool) -> Result<(Option<image::RgbaImage>, Option<image::RgbaImage>)> {
    let img = decode(path, true)?.img;
    let (color, data) = match img {
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            let i = img.into_rgba32f();
            let of = |f: &dyn Fn(f32) -> u8| ImageBuffer::from_fn(i.width(), i.height(), |x, y| { let p = i.get_pixel(x, y).0; image::Rgba([f(p[0]), f(p[1]), f(p[2]), raw(p[3])]) });
            (color.then(|| of(&|v| raw(screen(v)))), data.then(|| of(&raw)))
        }
        i => {
            let i = i.into_rgba8();
            let other = (color && data).then(|| i.clone());
            if color { (Some(i), other) } else { (None, Some(i)) }
        }
    };
    Ok((color.map(|i| fit(i, max, 1)).transpose()?, data.map(|i| fit(i, max, 4)).transpose()?))
}

fn fit(img: image::RgbaImage, max: u32, step: u32) -> Result<image::RgbaImage> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err(anyhow!("empty image"));
    }
    let s = (max as f64 / w.max(h) as f64).min(1.0);
    let side = |v: u32| ((v as f64 * s).round() as u32).max(1).next_multiple_of(step);
    let to = (side(w), side(h));
    if to == (w, h) {
        return Ok(img);
    }
    let v = resize(&img, (w, h), PixelType::U8x4, to)?;
    ImageBuffer::from_raw(to.0, to.1, v).ok_or_else(|| anyhow!("bad size"))
}

/// Light from all around, in a picture twice as wide as high. Each of the sizes is made from the one before.
pub fn panorama(path: &Path, widths: &[u32]) -> Result<Vec<image::Rgb32FImage>> {
    use rayon::prelude::*;
    let img = decode(path, false)?.img;
    let (w, h) = (img.width(), img.height());
    if !is_panorama(w, h) {
        return Err(anyhow!("横と縦が 2:1 の画像ではありません（{w} × {h}）"));
    }
    let mut img = img.into_rgb32f();
    // One broken pixel would spread into all of the light.
    img.par_chunks_mut(1 << 16).for_each(|c| c.iter_mut().for_each(|v| *v = if v.is_finite() { v.clamp(0.0, 65000.0) } else { 0.0 }));
    let mut out: Vec<image::Rgb32FImage> = vec![];
    for &n in widths {
        let from = out.last().unwrap_or(&img);
        let (w, h) = from.dimensions();
        let to = (n.min(w), (n / 2).min(h));
        let v = if to == (w, h) { from.to_vec() } else { bytemuck::pod_collect_to_vec(&resize(bytemuck::cast_slice(from), (w, h), PixelType::F32x3, to)?) };
        out.push(ImageBuffer::from_raw(to.0, to.1, v).ok_or_else(|| anyhow!("bad size"))?);
        if out.len() == 1 {
            img = Default::default();
        }
    }
    Ok(out)
}

/// Twice as wide as high, give or take a pixel.
pub fn is_panorama(w: u32, h: u32) -> bool {
    h > 0 && w.abs_diff(h * 2) <= 2 + h / 100
}

/// Data textures (normals, displacement, masks) are shown as stored.
fn raw(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

pub fn is_data(path: &Path) -> bool {
    const WORDS: &[&str] = &[
        "normal", "normaldx", "normalgl", "nrm", "nor", "displacement", "disp", "height", "bump", "roughness", "rough",
        "metallic", "metalness", "ao", "orm", "arm", "mask", "opacity", "depth", "vector", "flow",
    ];
    let name = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    name.split(|c: char| !c.is_alphanumeric()).any(|t| WORDS.contains(&t))
}

/// Some of it is transparent, but not all: then there would be nothing to see.
fn has_holes<T: Copy + Into<u32>>(pixels: &[T], n: usize, full: u32) -> bool {
    let (mut low, mut high) = (full, 0);
    for p in pixels.chunks_exact(n) {
        let a = p[n - 1].into();
        (low, high) = (low.min(a), high.max(a));
    }
    low * 255 < full * 250 && high * 255 > full * 10
}

/// The picture that is saved in the file. Without one, the page of an Illustrator file is drawn, unless that takes too long.
fn small(path: &Path, max: u32) -> Result<Decoded> {
    let none = match inside::picture(path) {
        Err(e) if inside::is_ai(path) && !crate::is_busy(&e) => e,
        r => return r,
    };
    let start = std::time::Instant::now();
    let page = pdf::page_apart(path, 0, max, &|| start.elapsed().as_secs() >= 60);
    page.map(|p| inside::decoded(p.img)).map_err(|e| anyhow!("{none}（{e:#}）"))
}

/// `cut`: an alpha channel says what can be seen, and is no other data. Not in floats, where it means different things
/// to different programs.
pub fn thumbnail(path: &Path, max: u32, cut: bool) -> Result<Thumb> {
    let (Decoded { img, channels, bits, float }, size) = if psd::is_psd(path) {
        let (d, size) = psd::decode(path, true)?;
        (d, Some(size))
    } else if inside::is_ai(path) || inside::is_pur(path) {
        // How many pixels this one has says nothing about the file.
        (small(path, max)?, Some((0, 0)))
    } else {
        (decode(path, false)?, None)
    };
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err(anyhow!("empty image"));
    }
    let s = (max as f64 / w.max(h) as f64).min(1.0);
    let to = (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1));
    let from = (w, h);
    let cut = cut && !is_data(path) && match &img {
        DynamicImage::ImageLumaA8(i) => has_holes(i, 2, 255),
        DynamicImage::ImageRgba8(i) => has_holes(i, 4, 255),
        DynamicImage::ImageLumaA16(i) => has_holes(i, 2, 65535),
        DynamicImage::ImageRgba16(i) => has_holes(i, 4, 65535),
        _ => false,
    };
    let mut rgb = Vec::with_capacity((to.0 * to.1 * 3) as usize);
    let mut alpha = vec![];
    macro_rules! put {
        ($buf:expr, $n:expr, $conv:expr) => {
            for p in $buf.chunks_exact($n) {
                let c = if $n < 3 { [p[0]; 3] } else { [p[0], p[1], p[2]] };
                rgb.extend(c.map($conv));
                if cut {
                    alpha.push($conv(p[$n - 1]));
                }
            }
        };
    }
    let id = |v: u8| v;
    let hi = |v: u16| (v >> 8) as u8;
    let fl = if is_data(path) { raw } else { tonemap };
    let u16s = |b: Vec<u8>| bytemuck::pod_collect_to_vec::<u8, u16>(&b);
    let f32s = |b: Vec<u8>| bytemuck::pod_collect_to_vec::<u8, f32>(&b);
    use PixelType as P;
    match img {
        DynamicImage::ImageLuma8(i) => put!(resize(&i, from, P::U8, to)?, 1usize, id),
        DynamicImage::ImageLumaA8(i) => put!(scale(&i, from, P::U8x2, to, cut)?, 2usize, id),
        DynamicImage::ImageRgb8(i) => put!(resize(&i, from, P::U8x3, to)?, 3usize, id),
        DynamicImage::ImageRgba8(i) => put!(scale(&i, from, P::U8x4, to, cut)?, 4usize, id),
        DynamicImage::ImageLuma16(i) => put!(u16s(resize(bytemuck::cast_slice(&i), from, P::U16, to)?), 1usize, hi),
        DynamicImage::ImageLumaA16(i) => put!(u16s(scale(bytemuck::cast_slice(&i), from, P::U16x2, to, cut)?), 2usize, hi),
        DynamicImage::ImageRgb16(i) => put!(u16s(resize(bytemuck::cast_slice(&i), from, P::U16x3, to)?), 3usize, hi),
        DynamicImage::ImageRgba16(i) => put!(u16s(scale(bytemuck::cast_slice(&i), from, P::U16x4, to, cut)?), 4usize, hi),
        DynamicImage::ImageRgb32F(i) => put!(f32s(resize(bytemuck::cast_slice(&i), from, P::F32x3, to)?), 3usize, fl),
        other => put!(f32s(resize(bytemuck::cast_slice(&other.to_rgba32f()), from, P::F32x4, to)?), 4usize, fl),
    }
    let (src_w, src_h) = size.unwrap_or(from);
    Ok(Thumb { rgb, alpha, w: to.0, h: to.1, src_w, src_h, channels, bits, float })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Luma, Rgb, Rgba};

    fn px(t: &Thumb) -> [u8; 3] {
        let i = ((t.h / 2 * t.w + t.w / 2) * 3) as usize;
        [t.rgb[i], t.rgb[i + 1], t.rgb[i + 2]]
    }

    #[test]
    fn formats_and_depths() {
        let d = tempfile::tempdir().unwrap();
        let f = |n: &str| d.path().join(n);
        ImageBuffer::from_pixel(1000, 500, Rgba([200u8, 100, 50, 0])).save(f("a.png")).unwrap();
        ImageBuffer::from_pixel(64, 64, Rgb([40000u16, 20000, 10000])).save(f("b.tif")).unwrap();
        ImageBuffer::from_pixel(64, 64, Luma([51400u16])).save(f("c.png")).unwrap();
        ImageBuffer::from_pixel(64, 64, Rgb([200u8, 100, 50])).save(f("d.tga")).unwrap();
        let t = thumbnail(&f("a.png"), 256, true).unwrap();
        // Fully transparent pixels must still show their colour.
        assert_eq!((t.w, t.h, t.src_w, t.channels, t.bits, px(&t)), (256, 128, 1000, 4, 8, [200, 100, 50]));
        let t = thumbnail(&f("b.tif"), 256, true).unwrap();
        assert_eq!((t.channels, t.bits, t.float, px(&t)), (3, 16, false, [156, 78, 39]));
        let t = thumbnail(&f("c.png"), 256, true).unwrap();
        assert_eq!((t.channels, t.bits, px(&t)), (1, 16, [200; 3]));
        assert_eq!(px(&thumbnail(&f("d.tga"), 256, true).unwrap()), [200, 100, 50]);
        assert_eq!(decoded_size(&f("a.png")), Some(1000 * 500 * 4 * 2));
    }

    #[test]
    fn what_is_transparent() {
        let d = tempfile::tempdir().unwrap();
        let f = |n: &str| d.path().join(n);
        // Half of it is seen; green is only where nothing is.
        let leaf = ImageBuffer::from_fn(64, 64, |x, _| if x < 31 { Rgba([200u8, 0, 0, 255]) } else { Rgba([0, 255, 0, 0]) });
        let deep = ImageBuffer::from_fn(64, 64, |x, _| if x < 31 { Rgba([51400u16, 0, 0, 65535]) } else { Rgba([0, 65535, 0, 0]) });
        for n in ["leaf.png", "leaf_ORM.png"] {
            leaf.save(f(n)).unwrap();
        }
        deep.save(f("deep.png")).unwrap();
        for n in ["leaf.png", "deep.png"] {
            let t = thumbnail(&f(n), 32, true).unwrap();
            assert_eq!((t.alpha.len(), t.alpha[0], t.alpha[31]), (32 * 32, 255, 0));
            // The edge is half as strong, and still red.
            assert!(t.alpha[15].abs_diff(128) < 2 && t.rgb[45].abs_diff(200) < 2 && t.rgb[46] == 0, "{n} {} {:?}", t.alpha[15], &t.rgb[45..48]);
        }
        assert!(thumbnail(&f("leaf_ORM.png"), 32, true).unwrap().alpha.is_empty());
        let t = thumbnail(&f("leaf.png"), 32, false).unwrap();
        assert!(t.alpha.is_empty() && t.rgb[31 * 3 + 1] == 255);
        for (n, a) in [("full.png", 255), ("none.png", 0)] {
            ImageBuffer::from_pixel(8, 8, Rgba([200u8, 100, 50, a])).save(f(n)).unwrap();
            let t = thumbnail(&f(n), 32, true).unwrap();
            assert!(t.alpha.is_empty() && px(&t) == [200, 100, 50], "{n}");
        }
    }

    #[test]
    fn exr_colour_and_data() {
        use exr::prelude::*;
        let d = tempfile::tempdir().unwrap();
        let v = |_: Vec2<usize>| (f16::from_f32(1.0), f16::from_f32(0.5), f16::from_f32(0.0));
        for n in ["sky.exr", "Rock_Normal.exr"] {
            Image::from_channels((32, 32), SpecificChannels::rgb(v)).write().to_file(d.path().join(n)).unwrap();
        }
        let t = thumbnail(&d.path().join("sky.exr"), 256, true).unwrap();
        assert_eq!((t.channels, t.bits, t.float), (3, 16, true));
        assert_eq!(px(&t), [188, 156, 0]);
        assert_eq!(px(&thumbnail(&d.path().join("Rock_Normal.exr"), 256, true).unwrap()), [255, 128, 0]);
    }
}

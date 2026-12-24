use anyhow::{Result, anyhow};
use fast_image_resize::{PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image as FirImage};
use fast_image_resize::{FilterType, images::ImageRef};
use image::{DynamicImage, ImageReader, RgbaImage};
use std::path::Path;
use std::time::Instant;

pub struct Thumb {
    pub image: RgbaImage,
    pub src_w: u32,
    pub src_h: u32,
    pub color: String,
    pub decode_ms: f64,
    pub resize_ms: f64,
}

pub fn decode(path: &Path) -> Result<DynamicImage> {
    let mut r = ImageReader::open(path)?.with_guessed_format()?;
    // Default limit is 512 MiB, which rejects 8K float images.
    r.no_limits();
    let is_exr = r.format() == Some(image::ImageFormat::OpenExr);
    match r.decode() {
        Err(_) if is_exr => decode_exr_any(path),
        r => Ok(r?),
    }
}

fn fit(w: u32, h: u32, max: u32) -> (u32, u32) {
    let s = (max as f64 / w.max(h) as f64).min(1.0);
    (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
}

fn resize(bytes: &[u8], w: u32, h: u32, pt: PixelType, tw: u32, th: u32) -> Result<Vec<u8>> {
    let src = ImageRef::new(w, h, bytes, pt)?;
    let mut dst = FirImage::new(tw, th, pt);
    // Alpha is data (masks, roughness) in textures: never premultiply.
    let opts = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Box))
        .use_alpha(false);
    Resizer::new().resize(&src, &mut dst, &opts)?;
    Ok(dst.into_vec())
}

/// Linear float -> display sRGB, Reinhard on luminance-free per-channel basis.
pub fn tonemap(v: f32) -> u8 {
    let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
    let v = v / (1.0 + v);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

pub fn thumbnail(path: &Path, max: u32) -> Result<Thumb> {
    let t = Instant::now();
    let img = decode(path)?;
    let decode_ms = t.elapsed().as_secs_f64() * 1e3;
    let color = format!("{:?}", img.color());
    let t = Instant::now();
    let (w, h) = (img.width(), img.height());
    let (tw, th) = fit(w, h, max);
    let mut out = vec![255u8; (tw * th * 4) as usize];
    macro_rules! put {
        ($buf:expr, $n:expr, $gray:expr, $conv:expr) => {{
            for (o, p) in out.chunks_exact_mut(4).zip($buf.chunks_exact($n)) {
                for c in 0..3 {
                    o[c] = $conv(p[if $gray { 0 } else { c }]);
                }
            }
        }};
    }
    let id = |v: u8| v;
    let hi = |v: u16| (v >> 8) as u8;
    match img {
        DynamicImage::ImageLuma8(i) => put!(resize(&i, w, h, PixelType::U8, tw, th)?, 1, true, id),
        DynamicImage::ImageLumaA8(i) => put!(resize(&i, w, h, PixelType::U8x2, tw, th)?, 2, true, id),
        DynamicImage::ImageRgb8(i) => put!(resize(&i, w, h, PixelType::U8x3, tw, th)?, 3, false, id),
        DynamicImage::ImageRgba8(i) => put!(resize(&i, w, h, PixelType::U8x4, tw, th)?, 4, false, id),
        DynamicImage::ImageLuma16(i) => {
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::U16, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, u16>(&b), 1, true, hi)
        }
        DynamicImage::ImageLumaA16(i) => {
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::U16x2, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, u16>(&b), 2, true, hi)
        }
        DynamicImage::ImageRgb16(i) => {
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::U16x3, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, u16>(&b), 3, false, hi)
        }
        DynamicImage::ImageRgba16(i) => {
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::U16x4, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, u16>(&b), 4, false, hi)
        }
        DynamicImage::ImageRgb32F(i) => {
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::F32x3, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, f32>(&b), 3, false, tonemap)
        }
        DynamicImage::ImageRgba32F(i) => {
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::F32x4, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, f32>(&b), 4, false, tonemap)
        }
        other => {
            // Any colour type added to `image` later.
            let i = other.to_rgba32f();
            let b = resize(bytemuck::cast_slice(&i), w, h, PixelType::F32x4, tw, th)?;
            put!(bytemuck::pod_collect_to_vec::<u8, f32>(&b), 4, false, tonemap)
        }
    }
    let image = RgbaImage::from_raw(tw, th, out).ok_or_else(|| anyhow!("bad buffer"))?;
    Ok(Thumb { image, src_w: w, src_h: h, color, decode_ms, resize_ms: t.elapsed().as_secs_f64() * 1e3 })
}

/// EXR without R/G/B (single-channel displacement, depth, masks, AOVs), which `image` rejects.
fn decode_exr_any(path: &Path) -> Result<DynamicImage> {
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
    let find = |n: &str| ch.iter().find(|c| {
        let name = c.name.to_string();
        name.rsplit('.').next().is_some_and(|s| s.eq_ignore_ascii_case(n))
    });
    let first = ch.iter().find(|c| c.sampling == Vec2(1, 1)).ok_or_else(|| anyhow!("no usable channel"))?;
    let pick = match (find("R"), find("G"), find("B")) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        _ => [find("Y").unwrap_or(first); 3],
    };
    let cols: Vec<Vec<f32>> = pick.iter().map(|c| c.sample_data.values_as_f32().collect()).collect();
    if cols.iter().any(|c| c.len() != w * h) {
        return Err(anyhow!("subsampled channels"));
    }
    let buf = (0..w * h).flat_map(|i| [cols[0][i], cols[1][i], cols[2][i]]).collect();
    Ok(DynamicImage::ImageRgb32F(
        image::ImageBuffer::from_raw(w as u32, h as u32, buf).ok_or_else(|| anyhow!("bad buffer"))?,
    ))
}

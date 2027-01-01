//! Pictures with one number for each pixel, or two, packed for the GPU in blocks of 4 x 4 (BC4 and BC5): an eighth of what
//! they take as colours. The smaller levels are made here, too, as the GPU cannot draw into blocks.
use crate::gpu::Gpu;
use rayon::prelude::*;

/// One number for each pixel, out of pictures with four.
type Plane = Vec<u8>;

fn block(v: [u8; 16]) -> [u8; 8] {
    let (low, high) = v.iter().fold((255, 0), |(a, b), x| (x.min(&a).to_owned(), x.max(&b).to_owned()));
    let mut bits = 0u64;
    if high > low {
        let room = (high - low) as u32;
        for (i, x) in v.iter().enumerate() {
            // Seven steps down from the highest; the last of them has the number 1.
            let step = ((high - x) as u32 * 14 + room) / (room * 2);
            bits |= (match step { 0 => 0, 7 => 1, n => n as u64 + 1 }) << (3 * i);
        }
    }
    let b = bits.to_le_bytes();
    [high, low, b[0], b[1], b[2], b[3], b[4], b[5]]
}

/// Beyond the edge the last pixel goes on.
fn blocks(planes: &[Plane], (w, h): (usize, usize)) -> Vec<u8> {
    let (across, each) = (w.div_ceil(4), planes.len() * 8);
    let mut out = vec![0; across * each * h.div_ceil(4)];
    out.par_chunks_mut(across * each).enumerate().for_each(|(y, row)| {
        for (x, to) in row.chunks_exact_mut(each).enumerate() {
            for (p, to) in planes.iter().zip(to.chunks_exact_mut(8)) {
                to.copy_from_slice(&block(std::array::from_fn(|i| p[(y * 4 + i / 4).min(h - 1) * w + (x * 4 + i % 4).min(w - 1)])));
            }
        }
    });
    out
}

fn half(p: &Plane, (w, h): (usize, usize), (tw, th): (usize, usize)) -> Plane {
    let mut out = vec![0; tw * th];
    out.par_chunks_mut(tw).enumerate().for_each(|(y, row)| {
        let (a, b) = (y * 2 * w, (y * 2 + 1).min(h - 1) * w);
        for (x, to) in row.iter_mut().enumerate() {
            let (l, r) = (x * 2, (x * 2 + 1).min(w - 1));
            *to = ((p[a + l] as u32 + p[a + r] as u32 + p[b + l] as u32 + p[b + r] as u32 + 2) / 4) as u8;
        }
    });
    out
}

/// `channels`: one of the four, or two. The sides of the picture can be divided by four.
pub fn upload(g: &Gpu, img: &image::RgbaImage, channels: &[usize]) -> wgpu::TextureView {
    use wgpu::{TextureFormat::{Bc4RUnorm, Bc5RgUnorm}, TextureUsages as U};
    let (w, h) = img.dimensions();
    let mut planes: Vec<Plane> = channels.iter().map(|c| img.as_raw().par_chunks_exact(4).map(|p| p[*c]).collect()).collect();
    let levels = 32 - w.max(h).leading_zeros();
    let t = g.texture((w, h), if channels.len() == 1 { Bc4RUnorm } else { Bc5RgUnorm }, levels, 1, U::TEXTURE_BINDING | U::COPY_DST);
    let mut size = (w as usize, h as usize);
    for l in 0..levels {
        let b = blocks(&planes, size);
        let (across, down) = (size.0.div_ceil(4) as u32, size.1.div_ceil(4) as u32);
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(across * channels.len() as u32 * 8), rows_per_image: None };
        g.queue.write_texture(wgpu::TexelCopyTextureInfo { mip_level: l, ..t.as_image_copy() }, &b, layout, wgpu::Extent3d { width: across * 4, height: down * 4, depth_or_array_layers: 1 });
        let next = ((size.0 / 2).max(1), (size.1 / 2).max(1));
        planes = planes.iter().map(|p| half(p, size, next)).collect();
        size = next;
    }
    t.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(b: [u8; 8]) -> [u8; 16] {
        let bits = u64::from_le_bytes([b[2], b[3], b[4], b[5], b[6], b[7], 0, 0]);
        let (a, z) = (b[0] as u32, b[1] as u32);
        std::array::from_fn(|i| match bits >> (3 * i) & 7 {
            0 => a as u8,
            1 => z as u8,
            n => (((8 - n as u32) * a + (n as u32 - 1) * z) as f32 / 7.0).round() as u8,
        })
    }

    #[test]
    fn packed_and_back() {
        for seed in 0..200u32 {
            let v: [u8; 16] = std::array::from_fn(|i| (seed.wrapping_mul(2654435761).rotate_left(i as u32 * 7) >> 9) as u8 >> (seed % 5));
            let (got, room) = (read(block(v)), *v.iter().max().unwrap() - *v.iter().min().unwrap());
            assert!(v.iter().zip(got).all(|(a, b)| a.abs_diff(b) <= room.div_ceil(14) + 1), "{v:?} {got:?}");
        }
        assert_eq!(read(block([77; 16])), [77; 16]);
        assert_eq!(half(&vec![0, 100, 10, 20, 100, 200, 30, 40], (4, 2), (2, 1)), [100, 25]);
        assert_eq!(blocks(&[vec![9; 2], vec![8; 2]], (2, 1)).len(), 16);
    }
}

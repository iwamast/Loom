//! What makes a model look like more than clay: pictures on its surface, and light from a panorama. All of this is
//! made when it is first asked for, so that a window without it costs nothing more.
use crate::gpu::{DEPTH, Gpu, SAMPLES};
use anyhow::{Result, bail};
use loom_media::model::Material;
use loom_viewer::{Channel, Cover, Fabric, Paint, STRIP};
use glam::Vec3;
use rayon::prelude::*;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Longer sides of pictures on a surface are made this long.
const LONGEST: u32 = 2048;
/// Widths of a panorama: as it is seen behind the model, for the strip, and to add up its light from.
const WIDTHS: [u32; 3] = [4096, STRIP.0, 192];
/// Sizes of what it lights with, on surfaces that shine and that do not.
const SHINE: (u32, u32) = (64, 32);
const FALL: (u32, u32) = (32, 16);
const ROUGH: f32 = 0.6;
/// The same for surfaces of any roughness: the first is the panorama itself, the others half as wide each time.
const GLOSS: (u32, u32) = (256, 128);
const ROUGHS: [f32; 4] = [0.3, 0.5, 0.7, 1.0];

/// What is needed of a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    pub color: bool,
    pub normal: bool,
    pub planes: [bool; 4],
}

impl Want {
    pub fn with(self, o: Self) -> Self {
        Self { color: self.color || o.color, normal: self.normal || o.normal, planes: std::array::from_fn(|i| self.planes[i] || o.planes[i]) }
    }
}

/// For each of so many pictures what these surfaces need of it. Those of the file, and covers, are colours.
pub fn wants(count: usize, own: usize, covers: &[Option<Cover>], fabrics: &[Fabric]) -> Vec<Want> {
    let mut v = vec![Want::default(); count];
    v.iter_mut().take(own).for_each(|w| w.color = true);
    let colors = covers.iter().filter_map(|c| if let Some(Cover::Picture(n)) = c { Some(*n) } else { None }).chain(fabrics.iter().filter_map(|f| f.glow));
    colors.for_each(|n| v.get_mut(n).into_iter().for_each(|w| w.color = true));
    for f in fabrics {
        f.normal.and_then(|n| v.get_mut(n.0)).into_iter().for_each(|w| w.normal = true);
        for c in f.channels().into_iter().flatten() {
            v.get_mut(c.file).and_then(|w| w.planes.get_mut(c.channel as usize)).into_iter().for_each(|p| *p = true);
        }
    }
    v
}

/// A picture on a surface.
pub struct Skin {
    pub has: Want,
    /// As a colour, and as plain numbers.
    color: Option<(wgpu::TextureView, wgpu::TextureView)>,
    /// Red and green alone, and single channels.
    normal: Option<wgpu::TextureView>,
    planes: [Option<wgpu::TextureView>; 4],
    /// Something of it can be seen through.
    holes: bool,
}

pub struct Panorama {
    all: wgpu::TextureView,
    shine: wgpu::TextureView,
    fall: wgpu::TextureView,
    /// What the last is made from when a surface first asks for it.
    small: Vec<Vec3>,
    gloss: OnceLock<wgpu::TextureView>,
}

/// How it is drawn.
pub struct Extra {
    pub mat: wgpu::RenderPipeline,
    pub sky: wgpu::RenderPipeline,
    /// For surfaces with more than a colour. Made with the first of them.
    full: OnceLock<wgpu::RenderPipeline>,
    around: wgpu::Sampler,
    white: wgpu::TextureView,
}

/// Every material of a model, ready to be drawn.
pub struct Dress {
    /// The grey that everything has without one.
    pub plain: (wgpu::BindGroup, bool),
    /// And whether each has more than a colour.
    all: Vec<(wgpu::BindGroup, bool)>,
    /// There are no materials: the only one of `all` stands for them.
    one: bool,
}

impl Dress {
    pub fn is_full(&self) -> bool {
        self.all.iter().any(|a| a.1)
    }

    pub fn of(&self, material: Option<u32>) -> &(wgpu::BindGroup, bool) {
        material.or(self.one.then_some(0)).and_then(|i| self.all.get(i as usize)).unwrap_or(&self.plain)
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct EnvU {
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub back: [f32; 4],
    pub more: [f32; 4],
}

fn tex(g: &Gpu, (width, height): (u32, u32), format: wgpu::TextureFormat, views: &[wgpu::TextureFormat], mips: u32, bytes: &[u8]) -> wgpu::Texture {
    use wgpu::TextureUsages as U;
    let t = g.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: U::TEXTURE_BINDING | U::COPY_DST | if mips > 1 { U::RENDER_ATTACHMENT } else { U::empty() },
        view_formats: views,
        texture_binding_view_dimension: None,
    });
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some((bytes.len() / height as usize) as u32), rows_per_image: None };
    g.queue.write_texture(t.as_image_copy(), bytes, layout, wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
    t
}

pub fn load(g: &Gpu, path: &Path, want: Want) -> Result<Skin> {
    let (color, data) = loom_media::tex::surface(path, LONGEST, want.color, want.normal || want.planes.contains(&true))?;
    let (color, holes) = color.map(|i| color_of(g, i)).transpose()?.map_or((None, false), |c| (Some(c.0), c.1));
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let of = |on: bool, channels: &[usize]| data.as_ref().filter(|_| on).map(|i| crate::blocks::upload(g, i, channels));
    let s = Skin { has: want, color, holes, normal: of(want.normal, &[0, 1]), planes: std::array::from_fn(|i| of(want.planes[i], &[i])) };
    g.settle();
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("GPU のメモリが足りません: {e}");
    }
    Ok(s)
}

/// Also whether something of it can be seen through.
fn color_of(g: &Gpu, mut img: image::RgbaImage) -> Result<((wgpu::TextureView, wgpu::TextureView), bool)> {
    use wgpu::TextureFormat::{Rgba8Unorm, Rgba8UnormSrgb};
    let (w, h) = img.dimensions();
    let holes = img.as_raw().chunks_exact(4).any(|p| p[3] < 250);
    if holes {
        bleed(&mut img);
    }
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let t = tex(g, (w, h), Rgba8Unorm, &[Rgba8UnormSrgb], 32 - w.max(h).leading_zeros(), &img);
    drop(img);
    g.mips(&t, true);
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("GPU のメモリが足りません: {e}");
    }
    let view = |format| t.create_view(&wgpu::TextureViewDescriptor { format: Some(format), usage: Some(wgpu::TextureUsages::TEXTURE_BINDING), ..Default::default() });
    Ok(((view(Rgba8UnormSrgb), view(Rgba8Unorm)), holes))
}

/// What cannot be seen gets the colour of what is seen next to it. It is often black, and would make dark rims.
fn bleed(img: &mut image::RgbaImage) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    // Averages of ever larger squares, weighed by how much of them is seen.
    let half = |(w, h): (usize, usize), at: &(dyn Fn(usize, usize) -> [f32; 4] + Sync)| {
        let to = (w.div_ceil(2), h.div_ceil(2));
        let v: Vec<[f32; 4]> = (0..to.0 * to.1).into_par_iter().map(|i| {
            let mut sum = [0.0; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (i % to.0 * 2 + dx, i / to.0 * 2 + dy);
                if x < w && y < h {
                    let p = at(x, y);
                    (0..4).for_each(|c| sum[c] += p[c]);
                }
            }
            sum
        }).collect();
        (to, v)
    };
    let from = &*img;
    let mut levels = vec![half((w, h), &|x, y| {
        let p = from.get_pixel(x as u32, y as u32).0.map(|v| v as f32);
        [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]]
    })];
    while let Some((size, v)) = levels.last().filter(|l| l.0 != (1, 1)) {
        let next = half(*size, &|x, y| v[y * size.0 + x]);
        levels.push(next);
    }
    img.par_chunks_exact_mut(4).enumerate().filter(|(_, p)| p[3] < 8).for_each(|(i, p)| {
        let near = levels.iter().enumerate().map(|(l, (size, v))| v[((i / w) >> (l + 1)) * size.0 + ((i % w) >> (l + 1))]).find(|s| s[3] > 0.0);
        if let Some(s) = near {
            (0..3).for_each(|c| p[c] = (s[c] / s[3] + 0.5) as u8);
        }
    });
}

/// Where a pixel of a panorama lies, and how much of everything around it takes.
fn spot(x: u32, y: u32, (w, h): (u32, u32)) -> (Vec3, f32) {
    use std::f32::consts::PI;
    let (a, b) = (((x as f32 + 0.5) / w as f32 - 0.5) * 2.0 * PI, (y as f32 + 0.5) / h as f32 * PI);
    (Vec3::new(a.sin() * b.sin(), b.cos(), -a.cos() * b.sin()), b.sin())
}

/// For each direction the light from around it, weighed by the cosine of how far off it is.
fn gather(from: &[(Vec3, Vec3)], size: (u32, u32), weight: impl Fn(f32) -> f32 + Sync) -> Vec<Vec3> {
    (0..size.0 * size.1).into_par_iter().map(|i| {
        let n = spot(i % size.0, i / size.0, size).0;
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        for (d, c) in from {
            let cos = n.dot(*d);
            if cos > 0.0 {
                // The share of the sky is in the length of the direction.
                let w = weight(cos / d.length()) * d.length();
                sum += *c * w;
                all += w;
            }
        }
        sum / all.max(1e-9)
    }).collect()
}

/// Three numbers of nine bits with one exponent for all.
fn share(c: [f32; 3]) -> u32 {
    let most = c[0].max(c[1]).max(c[2]);
    if most < 1e-7 {
        return 0;
    }
    let mut e = (most.log2().floor() as i32 + 16).max(0);
    if (most / f32::powi(2.0, e - 24)).round() >= 512.0 {
        e += 1;
    }
    let s = f32::powi(2.0, e - 24);
    let [r, g, b] = c.map(|v| ((v / s).round() as u32).min(511));
    r | g << 9 | b << 18 | (e as u32) << 27
}

/// Also what the strip shows of it.
pub fn panorama(g: &Gpu, path: &Path) -> Result<(Panorama, Vec<u8>)> {
    let v = loom_media::tex::panorama(path, &WIDTHS)?;
    let all: Vec<u32> = v[0].as_raw().par_chunks_exact(3).map(|c| share([c[0], c[1], c[2]])).collect();
    // As the shader does it.
    let film = |c: f32| {
        let c = if c > 0.8 { 1.0 - 0.2 * (-(c - 0.8) / 0.2).exp() } else { c };
        let c = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (c * 255.0 + 0.5) as u8
    };
    // Small panoramas are not made larger before.
    let small = &v[1];
    let strip = (0..STRIP.0 * STRIP.1).flat_map(|i| small.get_pixel(i % STRIP.0 * small.width() / STRIP.0, i / STRIP.0 * small.height() / STRIP.1).0.map(film)).collect();
    let size = v[2].dimensions();
    let from: Vec<(Vec3, Vec3)> = v[2].enumerate_pixels().map(|(x, y, p)| { let (d, w) = spot(x, y, size); (d * w, Vec3::from(p.0)) }).collect();
    let (shine, fall) = rayon::join(
        // The usual shape (GGX) of a highlight, seen from right above.
        || gather(&from, SHINE, |cos| highlight(cos, ROUGH)),
        || gather(&from, FALL, |cos| cos),
    );
    // Averages, or the nearest pixel if the panorama has fewer.
    let more = if small.width() >= 2 * GLOSS.0 && small.height() >= 2 * GLOSS.1 { 2 } else { 1 };
    let less = (0..GLOSS.0 * GLOSS.1).map(|i| {
        let at = |x: u32, y: u32| Vec3::from(small.get_pixel((i % GLOSS.0 * more + x) * small.width() / (GLOSS.0 * more), (i / GLOSS.0 * more + y) * small.height() / (GLOSS.1 * more)).0);
        (0..more * more).map(|k| at(k % more, k / more)).sum::<Vec3>() / (more * more) as f32
    }).collect();
    use wgpu::TextureFormat::{Rgb9e5Ufloat, Rgba16Float};
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let make = |size, format, bytes: &[u8]| tex(g, size, format, &[], 1, bytes).create_view(&Default::default());
    let p = Panorama { all: make(v[0].dimensions(), Rgb9e5Ufloat, bytemuck::cast_slice(&all)), shine: make(SHINE, Rgba16Float, bytemuck::cast_slice(&half(shine))), fall: make(FALL, Rgba16Float, bytemuck::cast_slice(&half(fall))), small: less, gloss: OnceLock::new() };
    g.settle();
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("GPU のメモリが足りません: {e}");
    }
    Ok((p, strip))
}

fn half(v: Vec<Vec3>) -> Vec<half::f16> {
    v.into_iter().flat_map(|c| [c.x, c.y, c.z, 1.0].map(half::f16::from_f32)).collect()
}

/// How much light from so far off goes into what one sees on a surface.
fn highlight(cos: f32, rough: f32) -> f32 {
    let (h2, a2) = ((1.0 + cos) * 0.5, rough.powi(4));
    cos * a2 / (h2 * (a2 - 1.0) + 1.0).powi(2)
}

impl Panorama {
    /// What smooth surfaces show of it, and rougher ones in its smaller levels.
    fn gloss(&self, g: &Gpu) -> &wgpu::TextureView {
        self.gloss.get_or_init(|| {
            use wgpu::TextureUsages as U;
            let levels = ROUGHS.len() as u32 + 1;
            let t = g.texture(GLOSS, wgpu::TextureFormat::Rgba16Float, levels, 1, U::TEXTURE_BINDING | U::COPY_DST);
            let (mut from, mut size) = (self.small.clone(), GLOSS);
            for l in 0..levels {
                let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 8), rows_per_image: None };
                g.queue.write_texture(wgpu::TexelCopyTextureInfo { mip_level: l, ..t.as_image_copy() }, bytemuck::cast_slice(&half(from.clone())), layout, wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 });
                let Some(rough) = ROUGHS.get(l as usize) else { break };
                // From the panorama as it is, made only as small as the spot of light allows.
                let (mut base, mut b) = (self.small.clone(), GLOSS);
                while b.0 > size.0 {
                    base = (0..b.0 * b.1 / 4).map(|i| { let (x, y) = (i % (b.0 / 2) * 2, i / (b.0 / 2) * 2); [(0, 0), (1, 0), (0, 1), (1, 1)].map(|d| base[((y + d.1) * b.0 + x + d.0) as usize]).into_iter().sum::<Vec3>() / 4.0 }).collect();
                    b = (b.0 / 2, b.1 / 2);
                }
                let light: Vec<(Vec3, Vec3)> = base.iter().enumerate().map(|(i, c)| { let (d, w) = spot(i as u32 % b.0, i as u32 / b.0, b); (d * w, *c) }).collect();
                size = (size.0 / 2, size.1 / 2);
                from = gather(&light, size, |cos| highlight(cos, *rough));
            }
            t.create_view(&Default::default())
        })
    }
}

/// Colours that are easy to tell apart, then ones that go around the circle in steps that never meet.
fn sign(i: usize) -> [f32; 3] {
    const FIRST: [u32; 12] = [0x4e8fe0, 0xe8923a, 0x5cb85c, 0xd9578f, 0xe3cf4a, 0x45b8b0, 0x9a6fd8, 0xd9503f, 0xa8d65c, 0x86c5f0, 0xa07050, 0xe0a8d0];
    if let Some(c) = FIRST.get(i) {
        return [c >> 16, c >> 8, *c].map(|v| light((v & 255) as f32 / 255.0));
    }
    let hue = (i as f32 * 0.618_034).fract() * 6.0;
    let (sat, top) = ([0.75, 0.45, 0.65][i % 3], [0.9, 0.8, 0.6][i / 3 % 3]);
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + hue) % 6.0;
        light(top - top * sat * k.min(4.0 - k).clamp(0.0, 1.0))
    })
}

fn light(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

impl Extra {
    pub fn new(g: &Gpu) -> Self {
        let d = &g.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../../media/src/lines.wgsl"), include_str!("stage.wgsl"), include_str!("paint.wgsl")).into()) });
        #[cfg(test)]
        if let Some(m) = pollster::block_on(shader.get_compilation_info()).messages.first() {
            panic!("{m:?}");
        }
        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
        let place = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
        let uv = wgpu::vertex_attr_array![6 => Float32x2];
        let slot = |array_stride, step_mode, attributes| Some(wgpu::VertexBufferLayout { array_stride, step_mode, attributes });
        use wgpu::VertexStepMode::{Instance, Vertex};
        let mesh = [slot(16, Vertex, &corner[..]), slot(64, Instance, &place[..]), slot(8, Vertex, &uv[..])];
        let pipe = &|vs, fs, buffers: &[_], solid| d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(solid),
                depth_compare: Some(if solid { wgpu::CompareFunction::Greater } else { wgpu::CompareFunction::Always }),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            // Holes get smooth edges from the samples that a pixel has anyway.
            multisample: wgpu::MultisampleState { count: SAMPLES, alpha_to_coverage_enabled: solid, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: g.format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let (mat, sky) = std::thread::scope(|s| {
            let a = s.spawn(move || pipe("mat_vs", "mat_fs", &mesh, true));
            let sky = pipe("sky_vs", "sky_fs", &[], false);
            (a.join().unwrap(), sky)
        });
        Self {
            mat,
            sky,
            full: OnceLock::new(),
            around: d.create_sampler(&wgpu::SamplerDescriptor { address_mode_u: wgpu::AddressMode::Repeat, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() }),
            white: tex(g, (1, 1), wgpu::TextureFormat::Rgba8Unorm, &[], 1, &[255; 4]).create_view(&Default::default()),
        }
    }

    pub fn full(&self, g: &Gpu) -> &wgpu::RenderPipeline {
        self.full.get_or_init(|| {
            let d = &g.device;
            let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../../media/src/lines.wgsl"), include_str!("stage.wgsl"), include_str!("paint.wgsl"), include_str!("full.wgsl")).into()) });
            #[cfg(test)]
            if let Some(m) = pollster::block_on(shader.get_compilation_info()).messages.first() {
                panic!("{m:?}");
            }
            let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
            let place = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
            let (uv, right) = (wgpu::vertex_attr_array![6 => Float32x2], wgpu::vertex_attr_array![7 => Uint32]);
            let slot = |array_stride, step_mode, attributes| Some(wgpu::VertexBufferLayout { array_stride, step_mode, attributes });
            use wgpu::VertexStepMode::{Instance, Vertex};
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("full_vs"), compilation_options: Default::default(), buffers: &[slot(16, Vertex, &corner[..]), slot(64, Instance, &place[..]), slot(8, Vertex, &uv[..]), slot(4, Vertex, &right[..])] },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Greater), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: SAMPLES, alpha_to_coverage_enabled: true, ..Default::default() },
                fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("full_fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: g.format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// `skins` as in `Model::textures` and then for `covers` and `fabrics`, those that are there. `rights`: whether it is
    /// known where pictures run to the right, without which normal maps say nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn dress(&self, g: &Gpu, materials: &[Material], uvs: bool, skins: &[Option<Arc<Skin>>], covers: &[Option<Cover>], fabrics: &[Fabric], rights: bool, paint: Paint) -> Dress {
        let bare = [Material::default()];
        let one = materials.is_empty() && paint == Paint::Materials;
        let materials = if one { &bare[..] } else { materials };
        let sampler = g.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let get = |n: usize| skins.get(n).filter(|_| uvs)?.as_deref();
        let plane = |c: Option<Channel>| c.and_then(|c| Some((get(c.file)?.planes.get(c.channel as usize)?.as_ref()?, c.inverted)));
        let make = |color: [f32; 3], base: Option<&Skin>, cut: Option<(&Skin, f32)>, painted: bool, more: Option<&Fabric>| {
            let base = base.and_then(|s| s.color.as_ref());
            let cut = cut.and_then(|c| Some((&c.0.color.as_ref()?.1, c.1)));
            let more = more.map(|f| (f.normal.filter(|_| rights).and_then(|n| Some((get(n.0)?.normal.as_ref()?, n.1))), f.channels().map(plane), f.glow.and_then(|n| Some(&get(n)?.color.as_ref()?.0))));
            // As long as nothing of it is there, it is a surface like any other.
            if let Some((normal, planes, glow)) = more.filter(|m| m.0.is_some() || m.1.iter().any(Option::is_some) || m.2.is_some()) {
                let yes = |b: bool| b as u32 as f32;
                let cut = planes[3].map(|p| (p.0, 3.0)).or(cut);
                let [on, flip] = [planes.map(|p| yes(p.is_some())), planes.map(|p| yes(p.is_some_and(|p| p.1)))];
                let u = [[color[0], color[1], color[2], 1.0], [yes(base.is_some()), cut.map_or(0.0, |c| c.1), yes(painted), yes(normal.is_some())], on, flip, [yes(glow.is_some()), if normal.is_some_and(|n| n.1) { 1.0 } else { -1.0 }, 0.0, 0.0]];
                let u = g.uniform(bytemuck::cast_slice(&u));
                let pictures = [base.map(|b| &b.0), cut.map(|c| c.0), normal.map(|n| n.0), planes[0].map(|p| p.0), planes[1].map(|p| p.0), planes[2].map(|p| p.0), glow];
                let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }];
                entries.extend(pictures.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry { binding: i as u32 + 2, resource: wgpu::BindingResource::TextureView(v.unwrap_or(&self.white)) }));
                return (g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.full(g).get_bind_group_layout(1), entries: &entries }), true);
            }
            let u = [color[0], color[1], color[2], 1.0, base.is_some() as u32 as f32, cut.map_or(0.0, |c| c.1), painted as u32 as f32, 0.0];
            let u = g.uniform(bytemuck::cast_slice(&u));
            let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
            (g.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.mat.get_bind_group_layout(1),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                    view(2, base.map_or(&self.white, |s| &s.0)),
                    view(3, cut.map_or(&self.white, |s| s.0)),
                ],
            }), false)
        };
        let all = materials.iter().enumerate().filter(|_| paint != Paint::Clay).map(|(i, m)| {
            if paint == Paint::Slots {
                return make(sign(i), None, None, true, None);
            }
            let more = fabrics.get(i);
            let skin = |t: Option<u32>| t.and_then(|t| get(t as usize)).filter(|s| s.color.is_some());
            let cut = skin(m.cut).and_then(|s| match s.holes {
                true => Some((s, 1.0)),
                // The same picture without an alpha channel says nothing about holes.
                false => (m.cut != m.base).then_some((s, 2.0)),
            });
            let cover = covers.get(i).copied().flatten();
            if let Some(Cover::Color(c)) = cover {
                return make(c.map(|v| light(v as f32 / 255.0)), None, cut, true, more);
            }
            let over = if let Some(Cover::Picture(n)) = cover { skin(Some(n as u32)) } else { None };
            match (over.or_else(|| skin(m.base)), m.color) {
                (Some(s), _) => make([1.0; 3], Some(s), cut, true, more),
                // Next to a picture the colour is often black, and means nothing.
                (None, Some(c)) if m.base.is_none() => make(c, None, cut, true, more),
                _ => make([0.0; 3], None, cut, false, more),
            }
        }).collect();
        Dress { plain: make([0.0; 3], None, None, false, None), all, one }
    }

    /// For one of the pipelines; `full`: for that of the same name. Without a panorama there is still something in its place.
    pub fn around(&self, g: &Gpu, pipe: &wgpu::RenderPipeline, look: Option<&wgpu::Buffer>, env: &EnvU, p: Option<&Panorama>, full: bool) -> wgpu::BindGroup {
        let u = g.uniform(bytemuck::bytes_of(env));
        let view = |binding, v| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) };
        let of = |f: fn(&Panorama) -> &wgpu::TextureView| p.map_or(&self.white, f);
        let mut entries = vec![wgpu::BindGroupEntry { binding: 4, resource: u.as_entire_binding() }, wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&self.around) }];
        match look {
            Some(l) if full => entries.extend([wgpu::BindGroupEntry { binding: 0, resource: l.as_entire_binding() }, view(8, of(|p| &p.fall)), view(9, p.map_or(&self.white, |p| p.gloss(g)))]),
            Some(l) => entries.extend([wgpu::BindGroupEntry { binding: 0, resource: l.as_entire_binding() }, view(7, of(|p| &p.shine)), view(8, of(|p| &p.fall))]),
            None => entries.push(view(6, of(|p| &p.all))),
        }
        g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipe.get_bind_group_layout(0), entries: &entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_colours_and_packing() {
        let mut i = image::RgbaImage::new(21, 13);
        i.put_pixel(3, 4, image::Rgba([200, 100, 50, 255]));
        i.put_pixel(20, 12, image::Rgba([0, 0, 90, 128]));
        bleed(&mut i);
        assert_eq!([i.get_pixel(2, 5).0, i.get_pixel(3, 4).0, i.get_pixel(19, 11).0], [[200, 100, 50, 0], [200, 100, 50, 255], [0, 0, 90, 0]]);
        for c in [[1.0, 0.5, 0.25], [0.999, 0.0, 3.0], [64000.0, 1.0, 0.0], [0.001, 0.002, 0.0]] {
            let v = share(c);
            let s = f32::powi(2.0, (v >> 27) as i32 - 24);
            (0..3).for_each(|i| assert!(((v >> (9 * i) & 511) as f32 * s - c[i]).abs() <= s * 0.5 + 1e-9, "{c:?}"));
        }
        // Colours of slots that are next to each other are never alike.
        let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>();
        (0..40).for_each(|i| assert!(far(sign(i), sign(i + 1)) > 0.2, "{i}"));
        assert!((0..12).all(|i| (0..i).all(|j| far(sign(i), sign(j)) > 0.15)));
    }
}

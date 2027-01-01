//! Drawing textures and meshes with wgpu.
use crate::camera::{Camera, Flat};
use anyhow::{Result, bail};
use loom_media::geo::Dot;
use loom_media::mesh::{MeshData, Vertex};
use loom_media::tex::Decoded;
use loom_viewer::{Look, Opts};
use glam::{Vec2, Vec3};
use half::f16;
use image::DynamicImage;
use rayon::prelude::*;
use wgpu::util::DeviceExt;

pub const SAMPLES: u32 = 4;
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Upload step, so that the copy in transit stays small next to the content itself.
const STEP: usize = 64 << 20;
/// Behind everything.
const GROUND: [f32; 3] = [0.075; 3];
/// Size of the unit square of UVs in the coordinates of `Flat`, and with some room around it.
const UV_UNIT: f32 = 2048.0;
pub const UV_ROOM: f32 = UV_UNIT * 1.08;

pub struct Gpu {
    bend: [std::sync::OnceLock<wgpu::ComputePipeline>; 2],
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
    mesh: wgpu::RenderPipeline,
    curve: wgpu::RenderPipeline,
    dot: wgpu::RenderPipeline,
    flat: wgpu::RenderPipeline,
    uv: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    mip8: wgpu::RenderPipeline,
    mip16: wgpu::RenderPipeline,
    smooth: wgpu::Sampler,
    sharp: wgpu::Sampler,
}

pub struct GpuTex {
    view: wgpu::TextureView,
    /// Size of the image; the stored texture is smaller if the GPU cannot hold it.
    pub size: Vec2,
    texel: f32,
    mode: u32,
}

pub struct GpuMesh {
    vbuf: wgpu::Buffer,
    /// Curves, in straight pieces: both ends of each, and how many there are.
    lines: Option<(wgpu::Buffer, u32)>,
    dots: Option<(wgpu::Buffer, u32)>,
    /// From `Dots::look`.
    speck: [f32; 2],
    uvs: Option<wgpu::Buffer>,
    count: u32,
    center: Vec3,
    radius: f32,
}

pub enum Content {
    Tex(GpuTex),
    Mesh(GpuMesh),
    /// For the window of its own, which `stage` draws.
    Model(crate::stage::GpuModel),
}

/// Multisampled buffers, only needed for meshes.
pub struct Targets {
    size: (u32, u32),
    pub msaa: wgpu::TextureView,
    pub depth: wgpu::TextureView,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FlatU {
    at: [f32; 2],
    view: [f32; 2],
    size: [f32; 2],
    zoom: f32,
    gain: f32,
    channel: u32,
    tiles: f32,
    mode: u32,
    texel: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct UvU {
    at: [f32; 2],
    view: [f32; 2],
    zoom: f32,
    unit: f32,
    _pad: [f32; 2],
}

/// What a pipeline draws.
#[derive(Clone, Copy, PartialEq)]
enum Draws {
    /// One triangle over everything.
    Full,
    /// The same, together with `Uv`.
    Grid,
    Mesh,
    /// On the mesh.
    Curve,
    Dot,
    Uv,
}

/// Rows `ys` as RGBA8 or RGBA16F, taking every `k`th pixel both ways.
fn rows(img: &DynamicImage, ys: std::ops::Range<usize>, k: usize) -> Vec<u8> {
    let width = img.width() as usize;
    let out = width.div_ceil(k);
    fn grey<T: Copy>(p: &[T], one: T) -> [T; 4] {
        match *p {
            [l] => [l, l, l, one],
            [l, a] => [l, l, l, a],
            [r, g, b] => [r, g, b, one],
            _ => [p[0], p[1], p[2], p[3]],
        }
    }
    macro_rules! go {
        ($buf:expr, $n:expr, $one:expr, $conv:expr) => {{
            let src = $buf.as_raw();
            let bpp = size_of_val(&[$one; 4].map($conv));
            let mut v = vec![0u8; ys.len() * out * bpp];
            v.par_chunks_mut(out * bpp).zip(ys.into_par_iter()).for_each(|(o, y)| {
                let row = &src[y * k * width * $n..][..width * $n];
                for (o, p) in o.chunks_exact_mut(bpp).zip(row.chunks_exact($n).step_by(k)) {
                    o.copy_from_slice(bytemuck::cast_slice(&grey(p, $one).map($conv)));
                }
            });
            v
        }};
    }
    let id = |v: u8| v;
    let hi = |v: u16| f16::from_f32(v as f32 / 65535.0);
    // Infinities and NaN would spread through the smaller mip levels.
    let fl = |v: f32| if v.is_nan() { f16::ZERO } else { f16::from_f32(v.clamp(-65504.0, 65504.0)) };
    match img {
        DynamicImage::ImageLuma8(i) => go!(i, 1, 255, id),
        DynamicImage::ImageLumaA8(i) => go!(i, 2, 255, id),
        DynamicImage::ImageRgb8(i) => go!(i, 3, 255, id),
        DynamicImage::ImageRgba8(i) => go!(i, 4, 255, id),
        DynamicImage::ImageLuma16(i) => go!(i, 1, 65535, hi),
        DynamicImage::ImageLumaA16(i) => go!(i, 2, 65535, hi),
        DynamicImage::ImageRgb16(i) => go!(i, 3, 65535, hi),
        DynamicImage::ImageRgba16(i) => go!(i, 4, 65535, hi),
        DynamicImage::ImageRgb32F(i) => go!(i, 3, 1.0, fl),
        DynamicImage::ImageRgba32F(i) => go!(i, 4, 1.0, fl),
        _ => unreachable!("converted by the caller"),
    }
}

impl Gpu {
    pub fn new() -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let has = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            // Every GPU that DirectX 12 runs on has it.
            required_features: wgpu::Features::TEXTURE_COMPRESSION_BC,
            required_limits: wgpu::Limits {
                max_buffer_size: has.max_buffer_size,
                max_storage_buffer_binding_size: has.max_storage_buffer_binding_size,
                max_texture_dimension_2d: has.max_texture_dimension_2d,
                ..Default::default()
            },
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        // Running out of video memory must end up as a message, not as a crash.
        device.on_uncaptured_error(std::sync::Arc::new(|e| eprintln!("wgpu: {e}")));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../../media/src/lines.wgsl"), include_str!("shader.wgsl")).into()),
        });
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let pipe = &|vs, fs, format: wgpu::TextureFormat, draws: Draws| {
            let mesh = draws == Draws::Mesh;
            let line_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
            let dot_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
            let dots = [Some(wgpu::VertexBufferLayout { array_stride: size_of::<Dot>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &dot_attrs[..] })];
            let lines = [Some(wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Instance, attributes: &line_attrs[..] })];
            let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Uint32];
            let slot = |size: usize, attributes| Some(wgpu::VertexBufferLayout { array_stride: size as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes });
            let layout = [slot(size_of::<Vertex>(), &attrs[..])];
            let uv_attrs = wgpu::vertex_attr_array![0 => Float32x2];
            let uv_layout = [slot(size_of::<Vertex>(), &attrs[2..]), slot(8, &uv_attrs[..])];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: match draws {
                        Draws::Mesh => &layout,
                        Draws::Curve => &lines,
                        Draws::Dot => &dots,
                        Draws::Uv => &uv_layout,
                        _ => &[],
                    },
                },
                primitive: Default::default(),
                depth_stencil: (mesh || matches!(draws, Draws::Curve | Draws::Dot)).then(|| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(draws != Draws::Curve),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: if draws == Draws::Full { 1 } else { SAMPLES }, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: matches!(draws, Draws::Uv | Draws::Curve | Draws::Dot).then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = |f, m| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: f,
                min_filter: f,
                mipmap_filter: m,
                ..Default::default()
            })
        };
        // Most of the time to start goes into these: side by side.
        let [mesh, curve, dot, uv, grid, flat, mip8, mip16] = std::thread::scope(|s| {
            [
                ("mesh_vs", "mesh_fs", format, Draws::Mesh),
                ("curve_vs", "stick_fs", format, Draws::Curve),
                ("dot_vs", "stick_fs", format, Draws::Dot),
                ("uv_vs", "uv_fs", format, Draws::Uv),
                ("full_vs", "grid_fs", format, Draws::Grid),
                ("full_vs", "flat_fs", format, Draws::Full),
                ("full_vs", "mip_fs", wgpu::TextureFormat::Rgba8Unorm, Draws::Full),
                ("full_vs", "mip_fs", wgpu::TextureFormat::Rgba16Float, Draws::Full),
            ].map(|(vs, fs, f, d)| s.spawn(move || pipe(vs, fs, f, d))).map(|t| t.join().unwrap())
        });
        Ok(Self {
            mesh,
            curve,
            dot,
            uv,
            grid,
            flat,
            mip8,
            mip16,
            smooth: sampler(wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear),
            sharp: sampler(wgpu::FilterMode::Nearest, wgpu::MipmapFilterMode::Nearest),
            bend: Default::default(),
            instance,
            adapter,
            device,
            queue,
            format,
        })
    }

    pub fn texture(&self, (width, height): (u32, u32), format: wgpu::TextureFormat, mips: u32, samples: u32, usage: wgpu::TextureUsages) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    /// Waits until uploads are done so their temporary memory is released.
    pub fn settle(&self) {
        self.queue.submit([]);
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    pub fn upload_texture(&self, d: Decoded, data: bool) -> Result<GpuTex> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let img = match d.img {
            i @ (DynamicImage::ImageLuma8(_) | DynamicImage::ImageLumaA8(_) | DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_)
            | DynamicImage::ImageLuma16(_) | DynamicImage::ImageLumaA16(_) | DynamicImage::ImageRgb16(_) | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)) => i,
            other => DynamicImage::ImageRgba32F(other.to_rgba32f()),
        };
        let (sw, sh) = (img.width(), img.height());
        if sw == 0 || sh == 0 {
            bail!("empty image");
        }
        let k = sw.max(sh).div_ceil(self.device.limits().max_texture_dimension_2d);
        let (w, h) = (sw.div_ceil(k), sh.div_ceil(k));
        let eight = img.color().bytes_per_pixel() == img.color().channel_count();
        let (format, bpp) = if eight { (wgpu::TextureFormat::Rgba8Unorm, 4) } else { (wgpu::TextureFormat::Rgba16Float, 8) };
        let mips = 32 - w.max(h).leading_zeros();
        use wgpu::TextureUsages as U;
        let tex = self.texture((w, h), format, mips, 1, U::TEXTURE_BINDING | U::COPY_DST | U::RENDER_ATTACHMENT);
        let row = w as usize * bpp;
        let step = (STEP / row).max(1);
        for y in (0..h as usize).step_by(step) {
            let end = (y + step).min(h as usize);
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x: 0, y: y as u32, z: 0 }, ..tex.as_image_copy() },
                &rows(&img, y..end, k as usize),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: None },
                wgpu::Extent3d { width: w, height: (end - y) as u32, depth_or_array_layers: 1 },
            );
            self.settle();
        }
        let mode = if data { 2 } else { d.float as u32 };
        drop(img);
        self.mips(&tex, eight);
        if let Some(e) = pollster::block_on(scope.pop()) {
            bail!("GPU のメモリが足りません: {e}");
        }
        let size = Vec2::new(sw as f32, sh as f32);
        Ok(GpuTex { view: tex.create_view(&Default::default()), size, texel: sw as f32 / w as f32, mode })
    }

    /// Fills the smaller levels from the first.
    pub fn mips(&self, tex: &wgpu::Texture, eight: bool) {
        let pipe = if eight { &self.mip8 } else { &self.mip16 };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let level = |l| tex.create_view(&wgpu::TextureViewDescriptor { base_mip_level: l, mip_level_count: Some(1), ..Default::default() });
        for l in 1..tex.mip_level_count() {
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipe.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&level(l - 1)) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.smooth) },
                ],
            });
            let mut pass = begin(&mut enc, &level(l), None, None, GROUND);
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.settle();
    }

    /// In steps, so that no second copy of everything is needed on the way.
    pub fn vertices(&self, bytes: &[u8]) -> wgpu::Buffer {
        self.keep(bytes, wgpu::BufferUsages::VERTEX)
    }

    pub fn keep(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        #[cfg(test)]
        let usage = usage | wgpu::BufferUsages::COPY_SRC;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes.len() as u64, usage, mapped_at_creation: false });
        for (i, c) in bytes.chunks(STEP).enumerate() {
            self.queue.write_buffer(&buf, (i * STEP) as u64, c);
            self.settle();
        }
        buf
    }

    /// Made with the first model that needs it.
    pub fn bend(&self) -> &wgpu::ComputePipeline {
        self.bends(0, "bend")
    }

    /// The same for where pictures run to the right.
    pub fn lean(&self) -> &wgpu::ComputePipeline {
        self.bends(1, "lean")
    }

    fn bends(&self, n: usize, entry: &str) -> &wgpu::ComputePipeline {
        self.bend[n].get_or_init(|| {
            let module = &self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(include_str!("bend.wgsl").into()) });
            #[cfg(test)]
            if let Some(m) = pollster::block_on(module.get_compilation_info()).messages.first() {
                panic!("{m:?}");
            }
            self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module, entry_point: Some(entry), compilation_options: Default::default(), cache: None })
        })
    }

    pub fn targets<'a>(&self, size: (u32, u32), targets: &'a mut Option<Targets>) -> &'a Targets {
        if targets.as_ref().is_none_or(|t| t.size != size) {
            // The old ones first, or their memory would stay beside that of the new ones.
            if targets.take().is_some() {
                self.settle();
            }
            let att = wgpu::TextureUsages::RENDER_ATTACHMENT;
            let make = |f| self.texture(size, f, 1, SAMPLES, att).create_view(&Default::default());
            *targets = Some(Targets { size, msaa: make(self.format), depth: make(DEPTH) });
        }
        targets.as_ref().unwrap()
    }

    /// Triangles laid out by their UVs in the unit square: what tells the edges, the UVs, and the ranges to draw.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_uv(&self, enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, size: (u32, u32), t: &Targets, uv: Flat, bg: [f32; 3], pipe: &wgpu::RenderPipeline, what: Option<(&wgpu::Buffer, &wgpu::Buffer)>, ranges: impl Iterator<Item = std::ops::Range<u32>>) {
        let screen = Vec2::new(size.0 as f32, size.1 as f32);
        let u = UvU { at: uv.at.into(), view: screen.into(), zoom: uv.scale(Vec2::splat(UV_ROOM), screen), unit: UV_UNIT, _pad: [0.0; 2] };
        let ubuf = self.uniform(bytemuck::bytes_of(&u));
        let bind = |p: &wgpu::RenderPipeline| self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &p.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let (grid, lines) = (bind(&self.grid), bind(pipe));
        let mut pass = begin(enc, &t.msaa, Some(view), None, bg);
        pass.set_pipeline(&self.grid);
        pass.set_bind_group(0, &grid, &[]);
        pass.draw(0..3, 0..1);
        if let Some((edges, uvs)) = what {
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &lines, &[]);
            pass.set_vertex_buffer(0, edges.slice(..));
            pass.set_vertex_buffer(1, uvs.slice(..));
            for r in ranges {
                pass.draw(r, 0..1);
            }
        }
    }

    pub fn upload_mesh(&self, m: &MeshData) -> Result<GpuMesh> {
        let bytes: &[u8] = bytemuck::cast_slice(&m.verts);
        let uvs: &[u8] = bytemuck::cast_slice(&m.uvs);
        if bytes.len() as u64 > self.device.limits().max_buffer_size {
            bail!("三角形が多すぎます ({})", m.verts.len() / 3);
        }
        if size_of_val(&m.lines[..]) as u64 > self.device.limits().max_buffer_size {
            bail!("線が多すぎます ({})", m.lines.len());
        }
        if size_of_val(&m.dots.all[..]) as u64 > self.device.limits().max_buffer_size {
            bail!("点が多すぎます ({})", m.dots.all.len());
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let vbuf = self.vertices(if bytes.is_empty() { &[0; 28] } else { bytes });
        let lines = (!m.lines.is_empty()).then(|| (self.vertices(bytemuck::cast_slice(&m.lines)), m.lines.len() as u32));
        let dots = (!m.dots.all.is_empty()).then(|| (self.vertices(bytemuck::cast_slice(&m.dots.all)), m.dots.all.len() as u32));
        let uvs = (!uvs.is_empty()).then(|| self.vertices(uvs));
        if let Some(e) = pollster::block_on(scope.pop()) {
            bail!("GPU のメモリが足りません: {e}");
        }
        // A single point far from the origin needs room as well.
        let radius = ((m.max - m.min).length() * 0.5).max((m.max + m.min).length() * 1e-5).max(1e-6);
        Ok(GpuMesh { vbuf, uvs, lines, dots, speck: m.dots.look(), count: m.verts.len() as u32, center: (m.min + m.max) * 0.5, radius })
    }

    pub fn uniform(&self, bytes: &[u8]) -> wgpu::Buffer {
        self.buffer(bytes, wgpu::BufferUsages::UNIFORM)
    }

    pub fn buffer(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytes, usage })
    }

    /// `view` must have the format `self.format`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, view: &wgpu::TextureView, size: (u32, u32), targets: &mut Option<Targets>, content: Option<&Content>, cam: Camera, flat: Flat, uv: Flat, o: Opts) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        match content {
            None | Some(Content::Model(_)) => drop(begin(&mut enc, view, None, None, GROUND)),
            Some(Content::Tex(t)) => {
                let screen = Vec2::new(size.0 as f32, size.1 as f32);
                let u = FlatU {
                    at: flat.at.into(),
                    view: screen.into(),
                    size: t.size.into(),
                    zoom: flat.scale(t.size * o.tiles as f32, screen),
                    gain: o.ev.exp2(),
                    channel: o.channel.min(4) as u32,
                    tiles: o.tiles as f32,
                    mode: t.mode,
                    texel: t.texel,
                };
                let ubuf = self.uniform(bytemuck::bytes_of(&u));
                let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.flat.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&t.view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.smooth) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sharp) },
                    ],
                });
                let mut pass = begin(&mut enc, view, None, None, GROUND);
                pass.set_pipeline(&self.flat);
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..3, 0..1);
            }
            Some(Content::Mesh(m)) => {
                let t = self.targets(size, targets);
                if o.look == Look::Uv {
                    self.draw_uv(&mut enc, view, size, t, uv, GROUND, &self.uv, m.uvs.as_ref().map(|b| (&m.vbuf, b)), std::iter::once(0..m.count));
                    self.queue.submit([enc.finish()]);
                    return;
                }
                let (mvp, eye) = cam.matrix(m.center, m.radius, size);
                let mut u = [0f32; 28];
                u[..16].copy_from_slice(&mvp.to_cols_array());
                u[16..19].copy_from_slice(&eye.to_array());
                u[20..23].copy_from_slice(&[(o.look == Look::Wire) as u32 as f32, size.0 as f32, size.1 as f32]);
                u[24..].copy_from_slice(&[m.speck[0], m.speck[1], eye.distance(m.center), m.radius]);
                let ubuf = self.uniform(bytemuck::cast_slice(&u));
                let bind = |p: &wgpu::RenderPipeline| self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &p.get_bind_group_layout(0),
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
                });
                let mut pass = begin(&mut enc, &t.msaa, Some(view), Some((&t.depth, 1.0)), GROUND);
                pass.set_pipeline(&self.mesh);
                pass.set_bind_group(0, &bind(&self.mesh), &[]);
                pass.set_vertex_buffer(0, m.vbuf.slice(..));
                pass.draw(0..m.count, 0..1);
                for (pipe, (b, n)) in [(&self.dot, &m.dots), (&self.curve, &m.lines)].into_iter().filter_map(|(p, l)| Some((p, l.as_ref()?))) {
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(0, &bind(pipe), &[]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, 0..*n);
                }
            }
        }
        self.queue.submit([enc.finish()]);
    }
}

/// `depth` with what it is at first.
pub fn begin<'a>(enc: &'a mut wgpu::CommandEncoder, view: &wgpu::TextureView, resolve: Option<&wgpu::TextureView>, depth: Option<(&wgpu::TextureView, f32)>, bg: [f32; 3]) -> wgpu::RenderPass<'a> {
    let [r, g, b] = bg.map(|v| v as f64);
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: resolve,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
            },
        })],
        depth_stencil_attachment: depth.map(|(view, far)| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(far), store: wgpu::StoreOp::Discard }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb, Rgba};

    fn shot(g: &Gpu, c: &Content, flat: Flat, o: Opts) -> Vec<[u8; 4]> {
        let (w, h) = (64u32, 64u32); // 64 * 4 = 256: no row padding
        let t = g.texture((w, h), g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        g.draw(&t.create_view(&Default::default()), (w, h), &mut None, Some(c), Camera::default(), flat, Flat::default(), o);
        read(g, &t)
    }

    /// Needs a width that is a multiple of 64.
    pub fn read(g: &Gpu, t: &wgpu::Texture) -> Vec<[u8; 4]> {
        let (w, h) = (t.width(), t.height());
        let buf = g.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (w * h * 4) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = g.device.create_command_encoder(&Default::default());
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None };
        enc.copy_texture_to_buffer(t.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout }, t.size());
        g.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let d = buf.get_mapped_range(..).unwrap();
        d.chunks_exact(4).map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }

    /// Far from the origin.
    pub const POINT: &str = r#"["pointcount",1,"vertexcount",0,"primitivecount",0,"topology",["pointref",["indices",[]]],"attributes",["pointattributes",[[["name","P"],["size",3,"values",["size",3,"tuples",[[100,7,-3000]]]]]]],"primitives",[]]"#;

    /// A line from corner to corner, at that place, and a wall if there should be one.
    pub fn curve(z: f32, wall: bool) -> String {
        let (n, wall) = if wall { (2, r#",[["type","Poly"],["vertex",[2,3,4,5],"closed",true]]"#) } else { (1, "") };
        format!(r#"["pointcount",6,"vertexcount",6,"primitivecount",{n},"topology",["pointref",["indices",[0,1,2,3,4,5]]],"attributes",["pointattributes",[[["name","P"],["size",3,"values",["size",3,"tuples",[[-1,-1,{z}],[1,1,{z}],[-1,-1,0],[1,-1,0],[1,1,0],[-1,1,0]]]]]]],"primitives",[[["type","PolygonCurve_run"],["startvertex",0,"nprimitives",1,"nvertices",[2]]]{wall}]]"#)
    }

    fn near(a: [u8; 4], b: [u8; 3]) {
        assert!((0..3).all(|i| a[i].abs_diff(b[i]) <= 1), "{a:?} {b:?}");
    }

    #[test]
    fn textures_are_shown_as_stored() {
        let g = Gpu::new().unwrap();
        let up = |img, float, data| Content::Tex(g.upload_texture(Decoded { img, channels: 4, bits: 8, float }, data).unwrap());
        let mid = 32 * 64 + 32;
        let o = Opts::default();
        let c = up(DynamicImage::ImageRgba8(ImageBuffer::from_pixel(256, 256, Rgba([200, 100, 50, 30]))), false, false);
        near(shot(&g, &c, Flat::default(), o)[mid], [200, 100, 50]);
        for (ch, v) in [(1, 200), (2, 100), (3, 50), (4, 30)] {
            near(shot(&g, &c, Flat::default(), Opts { channel: ch, ..o })[mid], [v; 3]);
        }
        // One stop up doubles the light, not the stored number.
        near(shot(&g, &c, Flat::default(), Opts { ev: 1.0, ..o })[mid], [255, 138, 71]);
        let c = up(DynamicImage::ImageRgb16(ImageBuffer::from_pixel(100, 60, Rgb([40000, 20000, 10000]))), false, true);
        near(shot(&g, &c, Flat::default(), o)[mid], [156, 78, 39]);
        near(shot(&g, &c, Flat::default(), o)[0], [19; 3]); // outside the image
        let c = up(DynamicImage::ImageRgb32F(ImageBuffer::from_pixel(64, 64, Rgb([0.5, 0.18, f32::NAN]))), true, false);
        near(shot(&g, &c, Flat::default(), o)[mid], [188, 118, 0]);
    }

    #[test]
    fn tiling_and_zoom() {
        let g = Gpu::new().unwrap();
        // Left half red, right half blue.
        let img = ImageBuffer::from_fn(32, 32, |x, _| if x < 16 { Rgb([255u8, 0, 0]) } else { Rgb([0, 0, 255]) });
        let c = Content::Tex(g.upload_texture(Decoded { img: DynamicImage::ImageRgb8(img), channels: 3, bits: 8, float: false }, false).unwrap());
        let s = shot(&g, &c, Flat::default(), Opts { tiles: 2, ..Default::default() });
        for (x, col) in [(6, [255, 0, 0]), (24, [0, 0, 255]), (40, [255, 0, 0]), (58, [0, 0, 255])] {
            near(s[10 * 64 + x], col);
        }
        // Magnified pixels keep hard edges.
        let s = shot(&g, &c, Flat { zoom: Some(8.0), ..Default::default() }, Opts::default());
        near(s[32 * 64 + 31], [255, 0, 0]);
        near(s[32 * 64 + 32], [0, 0, 255]);
    }

    #[test]
    fn wireframe_draws_polygon_edges_only() {
        let g = Gpu::new().unwrap();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        std::fs::write(&p, "v -1 0 -1\nv -1 0 1\nv 1 0 1\nv 1 0 -1\nf 1 2 3 4\n").unwrap();
        let c = Content::Mesh(g.upload_mesh(&loom_media::mesh::load(&p, true).unwrap()).unwrap());
        let plain = shot(&g, &c, Flat::default(), Opts::default());
        let wire = shot(&g, &c, Flat::default(), Opts { look: Look::Wire, ..Default::default() });
        let changed = plain.iter().zip(&wire).filter(|(a, b)| a[0].abs_diff(b[0]) > 20).count();
        assert!(changed > 40, "{changed}");
        // The centre lies on the hidden diagonal.
        near(wire[32 * 64 + 32], [plain[32 * 64 + 32][0], plain[32 * 64 + 32][1], plain[32 * 64 + 32][2]]);
    }

    #[test]
    fn curves() {
        let g = Gpu::new().unwrap();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        let blue = |z, wall, look| {
            std::fs::write(&p, curve(z, wall)).unwrap();
            let c = Content::Mesh(g.upload_mesh(&loom_media::mesh::load(&p, true).unwrap()).unwrap());
            shot(&g, &c, Flat::default(), Opts { look, ..Default::default() }).iter().filter(|p| p[2] > 120 && p[2] as i32 > p[0] as i32 + 40).count()
        };
        for look in [Look::Lit, Look::Wire] {
            let (alone, on, behind) = (blue(0.0, false, look), blue(0.0, true, look), blue(-0.5, true, look));
            assert!(alone > 20 && on * 10 > alone * 7 && behind * 2 < alone, "{alone} {on} {behind}");
        }
        assert_eq!(blue(0.0, false, Look::Uv), 0);
    }

    #[test]
    fn a_single_point() {
        let g = Gpu::new().unwrap();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        std::fs::write(&p, POINT).unwrap();
        let c = Content::Mesh(g.upload_mesh(&loom_media::mesh::load(&p, true).unwrap()).unwrap());
        let s = shot(&g, &c, Flat::default(), Opts::default());
        let n = s.iter().filter(|p| p[2] > 120 && p[2] as i32 > p[0] as i32 + 40).count();
        assert!((10..60).contains(&n) && s[32 * 64 + 32][2] > 120, "{n}");
    }

    #[test]
    fn uvs_are_laid_out_flat() {
        let g = Gpu::new().unwrap();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        // The left half of the square, and its upper right quarter mirrored.
        let v = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n";
        std::fs::write(&p, format!("{v}vt 0 0\nvt .5 0\nvt .5 1\nvt 0 1\nvt .5 .5\nvt 1 .5\nvt 1 1\nf 1/1 2/2 3/3 4/4\nf 1/5 4/3 3/7 2/6\n")).unwrap();
        let c = Content::Mesh(g.upload_mesh(&loom_media::mesh::load(&p, true).unwrap()).unwrap());
        let o = Opts { look: Look::Uv, ..Default::default() };
        let s = shot(&g, &c, Flat::default(), o);
        let at = |x: usize, y: usize| s[y * 64 + x];
        let (left, mirrored, empty) = (at(14, 40), at(50, 14), at(50, 50));
        assert!(left[2] > empty[2] + 15 && left[2] > left[0] + 10, "{left:?} {empty:?}"); // blue
        assert!(mirrored[0] > empty[0] + 15 && mirrored[0] > mirrored[2] + 10, "{mirrored:?}"); // orange
        assert!(at(0, 0)[0] < empty[0]); // outside of the square
        // Without UVs there is only the grid.
        std::fs::write(&p, format!("{v}f 1 2 3 4\n")).unwrap();
        let c = Content::Mesh(g.upload_mesh(&loom_media::mesh::load(&p, true).unwrap()).unwrap());
        assert_eq!(shot(&g, &c, Flat::default(), o)[40 * 64 + 14], empty);
    }
}

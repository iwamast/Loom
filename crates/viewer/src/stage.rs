//! What the viewer window shows: a model on an endless grid, with a person beside it.
use crate::camera::Flat;
use crate::gpu::{self, DEPTH, Gpu, SAMPLES, Targets};
use crate::grid;
use crate::man;
use crate::checks::{self, Checks};
use crate::motion::{self, Motion, Rights, Stick};
use crate::orbit::{FOV, Orbit, Sight};
use crate::skin::{Dress, EnvU, Extra, Panorama};
use anyhow::{Result, bail};
use loom_media::anim::{Pose, Rig, wider};
use loom_media::model::{Corner, Material, Model};
use loom_viewer::{Look, Paint, Stage, View};
use glam::{Mat4, Vec2, Vec3};
use std::ops::Range;
use std::sync::{Mutex, OnceLock};
use wgpu::util::DeviceExt;

const CLAY: [f32; 3] = [0.62, 0.60, 0.57];
const PERSON: [f32; 3] = [0.30, 0.31, 0.32];
/// X, Y and Z.
const AXES: [[f32; 3]; 3] = [[0.78, 0.27, 0.29], [0.42, 0.68, 0.27], [0.27, 0.47, 0.86]];
const LETTERS: &str = "0123456789.-";
/// Size of the picture with the letters, and of a line of them.
const ATLAS: (u32, u32) = (1024, 128);
const EM: i32 = 104;

pub struct Pipes {
    mesh: wgpu::RenderPipeline,
    pick: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    text: wgpu::RenderPipeline,
    stick: wgpu::RenderPipeline,
    curve: wgpu::RenderPipeline,
    dot: wgpu::RenderPipeline,
    uv: wgpu::RenderPipeline,
    /// With mip levels, and blurred less where text lies flat.
    smooth: wgpu::Sampler,
    person: (wgpu::Buffer, u32),
    /// Made when it is needed.
    extra: OnceLock<Extra>,
    checks: OnceLock<Checks>,
}

/// The letters in the font of the app.
pub struct Letters {
    pub font: String,
    view: wgpu::TextureView,
    /// From left to right in the picture, in pixels.
    at: Vec<(f32, f32)>,
    /// Height of a line in pixels, and of a digit in it.
    line: f32,
}

pub struct GpuModel {
    pub corners: wgpu::Buffer,
    uvs: Option<wgpu::Buffer>,
    places: wgpu::Buffer,
    /// Curves, in straight pieces: both ends of each, and how many there are.
    lines: Option<(wgpu::Buffer, u32)>,
    dots: Option<(wgpu::Buffer, u32)>,
    /// From `Dots::look`.
    speck: [f32; 2],
    /// Corners and places of each mesh, and the levels of detail with which it is seen.
    pub draws: Vec<(Range<u32>, Range<u32>, Range<u32>)>,
    /// The same for each material, which comes first.
    by_material: Vec<(Option<u32>, Range<u32>, Range<u32>, Range<u32>)>,
    /// As in the model.
    pub parts: Vec<Piece>,
    /// Vertex colours, once somebody has asked for them.
    pub colors: OnceLock<wgpu::Buffer>,
    /// Held while they are read. Whether that was tried already.
    pub reading: Mutex<bool>,
    /// Where pictures run to the right, once there is a normal map. The same lock as above for it.
    pub rights: OnceLock<Rights>,
    pub turning: Mutex<bool>,
    /// Which of the parts that only stop things have something wrong with them.
    pub marks: Mutex<Vec<bool>>,
    pub materials: Vec<Material>,
    pub min: Vec3,
    pub max: Vec3,
    /// If it has bones, or anything that moves. `min` and `max` are around its first frame then.
    pub motion: Option<Motion>,
}

/// A part of the model, for what is not drawn all the time.
pub struct Piece {
    pub world: Mat4,
    pub corners: Range<u32>,
    pub levels: Range<u32>,
    pub solid: bool,
    /// Around it, and the point around which it turns, at rest.
    room: (Vec3, Vec3),
    pub pivot: Option<Vec3>,
}

impl Piece {
    pub fn seen(&self, level: u32) -> bool {
        !self.solid && self.levels.contains(&level)
    }

    /// About how far its vertices are apart: as if it were a box with the same number of triangles.
    pub fn spacing(&self) -> f32 {
        let d = (self.room.1 - self.room.0).max(Vec3::ZERO);
        (2.0 * (d.x * d.y + d.y * d.z + d.z * d.x) / (self.corners.len() / 3).max(1) as f32).sqrt()
    }
}

impl GpuModel {
    /// Around what is seen of it.
    pub fn room(&self, level: u32, pose: Option<&Pose>) -> (Vec3, Vec3) {
        let of = |(i, p): (usize, &Piece)| pose.map_or(Some(p.room), |a| a.rooms.get(i).copied().flatten()).filter(|r| r.0.is_finite() && r.1.is_finite());
        let r = self.parts.iter().enumerate().filter(|p| p.1.seen(level)).map(of).fold(None, wider);
        r.unwrap_or(pose.map_or((self.min, self.max), |p| (p.min, p.max)))
    }

    /// Where a part is now.
    pub fn place(&self, part: usize, pose: Option<&Pose>) -> Mat4 {
        pose.map_or(self.parts[part].world, |p| p.parts[part])
    }

    /// The point around which it turns.
    pub fn pivot(&self, part: usize, pose: Option<&Pose>) -> Option<Vec3> {
        let p = &self.parts[part];
        let rest = p.pivot?;
        match pose.filter(|_| self.motion.as_ref().is_some_and(|m| !m.rig.skinned(part))) {
            Some(now) => Some((now.parts[part] * p.world.inverse()).transform_point3(rest)).filter(|p| p.is_finite()),
            None => Some(rest),
        }
    }

    /// Everything goes to where it is at that moment.
    pub fn put(&self, g: &Gpu, p: &Pose) {
        let Some(m) = &self.motion else { return };
        if !m.order.is_empty() {
            let all: Vec<_> = m.order.iter().map(|&i| place(p.parts[i as usize], CLAY, true)).collect();
            g.queue.write_buffer(&self.places, 0, bytemuck::cast_slice(&all));
        }
        m.put(g, p, self.rights.get());
    }

    /// Takes where pictures run to the right at each corner at rest.
    pub fn lean(&self, g: &Gpu, rights: &[u32]) {
        if self.rights.set(Rights::new(g, rights, self.motion.as_ref())).is_ok() && let Some(m) = &self.motion {
            m.follow(g, self.rights.get().unwrap());
        }
    }

    pub fn has_uvs(&self) -> bool {
        self.uvs.is_some()
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn radius(&self) -> f32 {
        // A single point far from the origin needs room as well.
        ((self.max - self.min).length() * 0.5).max((self.max + self.min).length() * 1e-5).max(1e-5)
    }

    /// Where the person stands: beside the model, on the height of its lowest point.
    pub fn person(&self, view: View) -> Vec3 {
        let (c, gap) = (self.center(), self.radius().clamp(0.4, 4.0) * 0.25 + *man::HALF);
        // Seen from the side, beside it is somewhere else.
        if view == View::Side { Vec3::new(c.x, self.min.y, self.max.z + gap) } else { Vec3::new(self.max.x + gap, self.min.y, c.z) }
    }

    /// How far from here anything is that is drawn.
    fn reach(&self, from: Vec3, view: View, pose: Option<&Pose>) -> f32 {
        let p = self.person(view);
        // Also around what only stops things, and all levels of detail.
        let (min, max) = self.parts.iter().enumerate().filter_map(|(i, p)| pose.map_or(Some(p.room), |a| a.rooms.get(i).copied().flatten())).filter(|r| r.0.is_finite() && r.1.is_finite())
            .fold(pose.map_or((self.min, self.max), |p| (p.min, p.max)), |a, b| (a.0.min(b.0), a.1.max(b.1)));
        (((min + max) * 0.5 - from).length() + ((max - min).length() * 0.5).max(1e-5)).max((p - from).length() + man::HEIGHT) * 1.02
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LookU {
    clip: [[f32; 4]; 4],
    origin: [f32; 4],
    back: [f32; 4],
    ink: [f32; 4],
    wire: [f32; 4],
    light: [f32; 4],
    more: [f32; 4],
    dots: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GridU {
    u: [f32; 4],
    v: [f32; 4],
    u_ink: [f32; 4],
    v_ink: [f32; 4],
    mid: [f32; 4],
    lines: [[f32; 4]; grid::LINES],
    off: [[f32; 4]; grid::LINES],
    more: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Letter {
    at: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    uv: [f32; 4],
    a: f32,
}

/// `model`: and not the person, which has no lines and no wrong side.
pub fn place(m: Mat4, tint: [f32; 3], model: bool) -> [[f32; 4]; 4] {
    let r = m.transpose();
    let side = if !model { 0.0 } else if m.determinant() < 0.0 { -1.0 } else { 1.0 };
    [r.x_axis.into(), r.y_axis.into(), r.z_axis.into(), [tint[0], tint[1], tint[2], side]]
}

fn color(c: u32) -> [f32; 3] {
    [c >> 16, c >> 8, c].map(|v| (v & 255) as f32 / 255.0)
}

impl Pipes {
    pub fn new(g: &Gpu) -> Self {
        let d = &g.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../../media/src/lines.wgsl"), include_str!("stage.wgsl")).into()) });
        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
        let place = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
        let letter = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32];
        let uv = wgpu::vertex_attr_array![0 => Float32x2];
        let slot = |size: usize, step_mode, attributes| Some(wgpu::VertexBufferLayout { array_stride: size as u64, step_mode, attributes });
        use wgpu::VertexStepMode::{Instance, Vertex};
        let mesh = [slot(size_of::<Corner>(), Vertex, &corner[..]), slot(64, Instance, &place[..])];
        let text = [slot(size_of::<Letter>(), Instance, &letter[..])];
        let end = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32, 3 => Unorm8x4];
        let stick = [slot(size_of::<Stick>(), Instance, &end[..])];
        let curve = [slot(24, Instance, &end[..2])];
        let spot = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let dot = [slot(size_of::<loom_media::geo::Dot>(), Instance, &spot[..])];
        let flat = [slot(size_of::<Corner>(), Vertex, &corner[1..]), slot(8, Vertex, &uv[..])];
        // `depth`: whether it hides what is behind, or only is hidden itself.
        let pipe = &|vs, fs, buffers: &[_], format, blend, depth: Option<bool>, count| d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
            primitive: Default::default(),
            depth_stencil: depth.map(|solid| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(solid),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let over = Some(wgpu::BlendState::ALPHA_BLENDING);
        let v = man::build();
        let [mesh, pick, grid, text, stick, curve, dot, uv] = std::thread::scope(|s| {
            [
                ("mesh_vs", "mesh_fs", &mesh[..], g.format, None, Some(true), SAMPLES),
                ("mesh_vs", "pick_fs", &mesh[..], wgpu::TextureFormat::R32Float, None, Some(true), 1),
                ("grid_vs", "grid_fs", &[], g.format, over, Some(false), SAMPLES),
                ("text_vs", "text_fs", &text[..], g.format, over, Some(false), SAMPLES),
                ("stick_vs", "stick_fs", &stick[..], g.format, over, Some(false), SAMPLES),
                ("curve_vs", "stick_fs", &curve[..], g.format, over, Some(false), SAMPLES),
                ("dot_vs", "stick_fs", &dot[..], g.format, over, Some(true), SAMPLES),
                ("uv_vs", "uv_fs", &flat[..], g.format, over, None, SAMPLES),
            ].map(|(vs, fs, b, f, over, depth, n)| s.spawn(move || pipe(vs, fs, b, f, over, depth, n))).map(|t| t.join().unwrap())
        });
        Self {
            mesh,
            pick,
            grid,
            text,
            stick,
            curve,
            dot,
            uv,
            smooth: d.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            extra: OnceLock::new(),
            checks: OnceLock::new(),
            person: (d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&v), usage: wgpu::BufferUsages::VERTEX }), v.len() as u32),
        }
    }
}

/// `rig`: that of the model.
pub fn upload(g: &Gpu, m: &Model, rig: Option<Rig>) -> Result<GpuModel> {
    let bytes = size_of_val(&m.corners[..]) as u64;
    let limits = g.device.limits();
    if bytes > limits.max_buffer_size || m.deform.is_some() && bytes > limits.max_storage_buffer_binding_size {
        bail!("三角形が多すぎます ({})", m.triangles);
    }
    if size_of_val(&m.lines[..]) as u64 > limits.max_buffer_size {
        bail!("線が多すぎます ({})", m.lines.len());
    }
    if size_of_val(&m.dots.all[..]) as u64 > limits.max_buffer_size {
        bail!("点が多すぎます ({})", m.dots.all.len());
    }
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let raw: &[u8] = bytemuck::cast_slice(&m.corners);
    use wgpu::BufferUsages as U;
    // Bent corners get a place of their own; the others are there from the start.
    let rest = m.deform.is_some().then(|| g.keep(raw, U::STORAGE));
    let corners = match raw {
        [] => g.keep(&[0; 16], U::VERTEX),
        _ => g.keep(raw, if rest.is_some() { U::VERTEX | U::STORAGE } else { U::VERTEX }),
    };
    let uvs = (!m.uvs.is_empty()).then(|| g.vertices(bytemuck::cast_slice(&m.uvs)));
    let lines = (!m.lines.is_empty()).then(|| (g.vertices(bytemuck::cast_slice(&m.lines)), m.lines.len() as u32));
    let dots = (!m.dots.all.is_empty()).then(|| (g.vertices(bytemuck::cast_slice(&m.dots.all)), m.dots.all.len() as u32));
    let (mut all, mut order, mut draws, mut by_material) = (vec![], vec![], vec![], vec![]);
    for (i, mesh) in m.meshes.iter().enumerate().filter(|(_, m)| m.count > 0) {
        let first = all.len() as u32;
        let parts = || m.parts.iter().filter(|p| p.mesh as usize == i && !p.job.solid);
        all.extend(parts().map(|p| place(p.world, CLAY, true)));
        order.extend(m.parts.iter().enumerate().filter(|p| p.1.mesh as usize == i && !p.1.job.solid).map(|p| p.0 as u32));
        let mut at = first;
        for same in parts().collect::<Vec<_>>().chunk_by(|a, b| a.job.levels == b.job.levels) {
            let to = at + same.len() as u32;
            draws.push((mesh.first..mesh.first + mesh.count, at..to, same[0].job.levels.clone()));
            at = to;
        }
        for g in &mesh.groups {
            let mut at = first;
            // Neighbours with the same material are drawn together.
            let ids: Vec<_> = parts().map(|p| (p.materials.get(g.slot as usize).copied(), p.job.levels.clone())).collect();
            for same in ids.chunk_by(|a, b| a == b) {
                let to = at + same.len() as u32;
                by_material.push((same[0].0, mesh.first + g.first..mesh.first + g.first + g.count, at..to, same[0].1.clone()));
                at = to;
            }
        }
    }
    by_material.sort_by_key(|d: &(Option<u32>, _, _, _)| d.0);
    let places = if all.is_empty() { g.vertices(&[0; 64]) } else { g.vertices(bytemuck::cast_slice(&all)) };
    let parts: Vec<Piece> = m.parts.iter().map(|p| {
        let s = &m.meshes[p.mesh as usize];
        Piece { world: p.world, corners: s.first..s.first + s.count, levels: p.job.levels.clone(), solid: p.job.solid, room: (p.min, p.max), pivot: p.pivot }
    }).collect();
    let mut first = None;
    let motion = match rig {
        Some(r) => {
            let f = r.frame((!r.takes.is_empty()).then_some(0), r.takes.first().map_or(0, |t| t.start))?;
            let p = r.pose(&f, &f, 0.0);
            first = (p.min.is_finite() && p.max.is_finite()).then_some(p);
            Some(Motion::new(g, r, m.deform.as_ref(), rest.as_ref().unwrap_or(&corners), &corners, order)?)
        }
        None => None,
    };
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("GPU のメモリが足りません: {e}");
    }
    let colors = OnceLock::new();
    if !m.colors.is_empty() {
        let _ = colors.set(g.vertices(bytemuck::cast_slice(&m.colors)));
    }
    let mut on = GpuModel { corners, uvs, places, lines, dots, speck: m.dots.look(), draws, by_material, parts, colors, reading: Default::default(), rights: OnceLock::new(), turning: Default::default(), marks: Default::default(), materials: m.materials.clone(), min: m.min, max: m.max, motion };
    if let Some(p) = first {
        (on.min, on.max) = on.room(0, Some(&p));
    }
    Ok(on)
}

impl Letters {
    pub fn new(g: &Gpu, font: &str) -> Self {
        let (mut pixels, at, line) = write(font);
        let (mut w, mut h) = ATLAS;
        let mips = 6;
        let tex = g.texture(ATLAS, wgpu::TextureFormat::R8Unorm, mips, 1, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        for l in 0..mips {
            g.queue.write_texture(
                wgpu::TexelCopyTextureInfo { mip_level: l, ..tex.as_image_copy() }, &pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w), rows_per_image: None },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            let at = |x: u32, y: u32| pixels[(y * w + x) as usize] as u32;
            let half: Vec<u8> = (0..h / 2).flat_map(|y| (0..w / 2).map(move |x| (x * 2, y * 2))).map(|(x, y)| ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8).collect();
            (pixels, w, h) = (half, w / 2, h / 2);
        }
        Self { font: font.into(), view: tex.create_view(&Default::default()), at, line }
    }

    /// In heights of a digit.
    fn width(&self, t: &str) -> f32 {
        t.chars().filter_map(|c| self.at.get(LETTERS.find(c)?)).map(|(a, b)| b - a).sum::<f32>() / (EM as f32 * 0.73)
    }
}

/// White on black, one after the other with room between them.
fn write(font: &str) -> (Vec<u8>, Vec<(f32, f32)>, f32) {
    use windows::Win32::Foundation::{COLORREF, SIZE};
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::HSTRING;
    let (w, h) = (ATLAS.0 as i32, ATLAS.1 as i32);
    let (mut out, mut at, mut line) = (vec![0u8; (w * h) as usize], vec![], h as f32);
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let f = CreateFontW(-EM, 0, 0, 0, FW_SEMIBOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, &HSTRING::from(font));
            let old = (SelectObject(dc, bmp.into()), SelectObject(dc, f.into()));
            SetTextColor(dc, COLORREF(0xffffff));
            SetBkMode(dc, TRANSPARENT);
            let mut x = 8;
            for c in LETTERS.encode_utf16() {
                let mut s = SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &[c], &mut s);
                let _ = TextOutW(dc, x, 0, &[c]);
                at.push((x as f32, (x + s.cx) as f32));
                line = (s.cy as f32).min(h as f32);
                x += s.cx + 12;
            }
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize);
            for (o, p) in out.iter_mut().zip(px) {
                *o = (p >> 8 & 255) as u8;
            }
            SelectObject(dc, old.0);
            SelectObject(dc, old.1);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteObject(f.into());
        }
        let _ = DeleteDC(dc);
    }
    (out, at, line)
}

pub struct Scene<'a> {
    pub model: &'a GpuModel,
    pub letters: &'a Letters,
    pub cam: Orbit,
    pub uv: Flat,
    pub stage: &'a Stage,
    /// If the paint needs it.
    pub dress: Option<&'a Dress>,
    /// If it is there already.
    pub sky: Option<&'a Panorama>,
    /// Of a model that moves. It has been put there already.
    pub pose: Option<&'a Pose>,
}

fn look_u(s: &Sight, cam: &Orbit, st: &Stage, size: (u32, u32), m: &GpuModel) -> LookU {
    let ink = color(st.ink);
    LookU {
        clip: s.clip.to_cols_array_2d(),
        origin: s.origin.extend(0.0).into(),
        back: cam.axes()[2].extend(cam.flat() as u32 as f32).into(),
        ink: [ink[0], ink[1], ink[2], 1.0],
        wire: [st.wire as u32 as f32, size.0 as f32, size.1 as f32, 0.0],
        light: plain_light(st),
        more: [st.backs as u32 as f32, st.channel as f32, 0.0, 0.0],
        dots: [m.speck[0], m.speck[1], (s.origin - m.center()).dot(cam.axes()[2]), m.radius()],
    }
}

/// What belongs to a panorama does not count for the plain light, which then only helps to see edges or colours.
fn plain_light(st: &Stage) -> [f32; 4] {
    let l = &st.light;
    let (turn, ev) = if l.image.is_none() { (l.turn.to_radians(), l.ev) } else { (0.0, 0.0) };
    [0.4 * turn.cos(), 0.7, 0.4 * turn.sin(), ev.exp2()]
}

/// The middle of what is drawn of the grid, how far it goes, and how far a flat view puts it back.
fn grid_u(c: &Orbit, size: (u32, u32), radius: f32, reach: f32) -> (GridU, Vec3) {
    let [u, v] = grid::plane(c.view);
    let dist = grid::distance(c);
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    // Behind everything, so that no line runs over the model.
    let push = if c.flat() { c.axes()[2] * (c.target.dot(c.axes()[2]) - reach * 0.97) } else { Vec3::ZERO };
    let (at, half) = if c.flat() { (c.target, c.dist * aspect.max(1.0)) } else { (c.eye(), (dist * 80.0).max(radius * 12.0)) };
    let (x, y) = (at.dot(u), at.dot(v));
    let lines = grid::at(dist);
    let ink = |a: Vec3| AXES[if a.x > 0.5 { 0 } else if a.y > 0.5 { 1 } else { 2 }];
    let (ui, vi) = (ink(u), ink(v));
    let mut g = GridU {
        u: u.extend(0.0).into(),
        v: v.extend(0.0).into(),
        u_ink: [ui[0], ui[1], ui[2], 1.0],
        v_ink: [vi[0], vi[1], vi[2], 1.0],
        mid: (u * x + v * y + push).extend(half).into(),
        lines: [[0.0; 4]; grid::LINES],
        off: [[0.0; 4]; grid::LINES],
        more: [x, y, lines.iter().map(|l| l.0).fold(0.0, f32::max), half],
    };
    for (i, l) in lines.iter().enumerate().take(grid::LINES) {
        g.lines[i] = [l.0, l.1, l.2, lines.len() as f32];
        // Small numbers here, so that thin lines stay exact far from the origin.
        let rest = |v: f32| (v as f64).rem_euclid(l.0 as f64) as f32;
        g.off[i] = [rest(x), rest(y), 0.0, 0.0];
    }
    (g, push)
}

fn letters(f: &Letters, labels: &[grid::Label], h: f32, push: Vec3) -> Vec<Letter> {
    // A digit is 0.73 of the em high.
    let px = h / (EM as f32 * 0.73);
    let (line, mut out) = (f.line * px, vec![]);
    for l in labels {
        let mut at = l.at + push - l.right * (f.width(&l.text) * h * 0.5) - l.up * (line * 0.5);
        for (a, b) in l.text.chars().filter_map(|c| f.at.get(LETTERS.find(c)?)) {
            let right = l.right * ((b - a) * px);
            let uv = [a / ATLAS.0 as f32, 0.0, b / ATLAS.0 as f32, f.line / ATLAS.1 as f32];
            out.push(Letter { at: at.into(), right: right.into(), up: (l.up * line).into(), uv, a: l.strength });
            at += right;
        }
    }
    out
}

impl Pipes {
    pub fn extra(&self, g: &Gpu) -> &Extra {
        self.extra.get_or_init(|| Extra::new(g))
    }

    fn checks(&self, g: &Gpu) -> &Checks {
        self.checks.get_or_init(|| Checks::new(g))
    }

    fn model(&self, pass: &mut wgpu::RenderPass, m: &GpuModel, level: u32) {
        pass.set_vertex_buffer(0, m.corners.slice(..));
        pass.set_vertex_buffer(1, m.places.slice(..));
        for (c, p, _) in m.draws.iter().filter(|d| d.2.contains(&level)) {
            pass.draw(c.clone(), p.clone());
        }
    }

    pub fn draw(&self, g: &Gpu, view: &wgpu::TextureView, size: (u32, u32), targets: &mut Option<Targets>, s: &Scene) {
        let t = g.targets(size, targets);
        let mut enc = g.device.create_command_encoder(&Default::default());
        let bg = color(s.stage.ground);
        if s.stage.look == Look::Uv {
            g.draw_uv(&mut enc, view, size, t, s.uv, bg, &self.uv, s.model.uvs.as_ref().map(|b| (&s.model.corners, b)), s.model.draws.iter().filter(|d| d.2.contains(&s.stage.lod)).map(|d| d.0.clone()));
            g.queue.submit([enc.finish()]);
            return;
        }
        let (m, lod) = (s.model, s.stage.lod);
        let reach = m.reach(s.cam.target, s.cam.view, s.pose);
        let sight = s.cam.sight(size, reach);
        let bind = |p: &wgpu::RenderPipeline, entries: &[wgpu::BindGroupEntry]| g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries });
        let look = g.uniform(bytemuck::bytes_of(&look_u(&sight, &s.cam, s.stage, size, s.model)));
        let whole = |binding, b| wgpu::BindGroupEntry { binding, resource: wgpu::Buffer::as_entire_binding(b) };
        let mesh = bind(&self.mesh, &[whole(0, &look)]);
        let (gu, push) = grid_u(&s.cam, size, m.radius(), reach);
        // A panorama lights where that helps to see the shape: not between lines, or colours that are only signs.
        let lit = s.sky.is_some() && !matches!(s.stage.paint, Paint::Slots | Paint::Colors);
        let colors = m.colors.get().filter(|_| s.stage.paint == Paint::Colors).map(|c| (c, self.checks(g)));
        let rich = s.dress.filter(|_| lit || matches!(s.stage.paint, Paint::Materials | Paint::Slots));
        let around = (rich.is_some() || s.sky.is_some()).then(|| {
            let [r, u, b] = s.cam.axes();
            let half = (FOV * 0.5).tan();
            // Behind a flat view, too, it is seen as by an eye: one direction alone would be one colour.
            let env = EnvU { right: (r * half * size.0 as f32 / size.1.max(1) as f32).extend(0.0).into(), up: (u * half).extend(0.0).into(), back: b.extend(0.0).into(), more: [s.stage.light.turn / 360.0, s.stage.light.ev.exp2(), lit as u32 as f32, 0.0] };
            let x = self.extra(g);
            let full = |d: &Dress| d.is_full().then(|| (x.full(g), x.around(g, x.full(g), Some(&look), &env, s.sky, true)));
            (x, rich.map(|d| (d, x.around(g, &x.mat, Some(&look), &env, s.sky, false), full(d))), s.sky.filter(|_| s.stage.light.back).map(|p| x.around(g, &x.sky, None, &env, Some(p), false)))
        });
        let grid_b = g.uniform(bytemuck::bytes_of(&gu));
        let grid = bind(&self.grid, &[whole(0, &look), whole(1, &grid_b)]);
        let numbers = if s.stage.grid && s.stage.numbers { grid::labels(&s.cam, &Sight { origin: sight.origin - push, ..sight }, size, |t| s.letters.width(t)) } else { vec![] };
        let numbers = letters(s.letters, &numbers, grid::height(grid::distance(&s.cam)), push);
        let text = bind(&self.text, &[
            whole(0, &look),
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&s.letters.view) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.smooth) },
        ]);
        let person = s.stage.person.then(|| g.buffer(bytemuck::cast_slice(&place(Mat4::from_translation(m.person(s.cam.view)), PERSON, false)), wgpu::BufferUsages::VERTEX));
        // Bones alone would be nothing to look at without them.
        let sticks = m.motion.as_ref().zip(s.pose).filter(|_| s.stage.bones || m.draws.is_empty()).map_or(vec![], |(r, p)| motion::sticks(&r.rig, p));
        let mut sticks = sticks;
        if s.stage.pivots {
            sticks.extend(motion::pivots((0..m.parts.len()).filter(|&i| m.parts[i].seen(lod)).filter_map(|i| m.pivot(i, s.pose)), s.cam.per_px(size) * 44.0));
        }
        let looked = (s.stage.normals || s.stage.solids).then(|| checks::Looked::new(self.checks(g), g, m, s.pose, s.stage, &look));
        let sticks_b = (!sticks.is_empty()).then(|| (g.buffer(bytemuck::cast_slice(&sticks), wgpu::BufferUsages::VERTEX), bind(&self.stick, &[whole(0, &look)])));
        let own: Vec<_> = [(&self.dot, &m.dots), (&self.curve, &m.lines)].into_iter().filter_map(|(p, l)| Some((p, l.as_ref()?, bind(p, &[whole(0, &look)])))).collect();
        let numbers_b = (!numbers.is_empty()).then(|| g.buffer(bytemuck::cast_slice(&numbers), wgpu::BufferUsages::VERTEX));
        {
            let mut pass = gpu::begin(&mut enc, &t.msaa, Some(view), Some((&t.depth, 0.0)), bg);
            if let Some((x, _, Some(sky))) = &around {
                pass.set_pipeline(&x.sky);
                pass.set_bind_group(0, sky, &[]);
                pass.draw(0..3, 0..1);
            }
            if let Some((x, Some((dress, env, full)), _)) = &around {
                pass.set_pipeline(&x.mat);
                pass.set_bind_group(0, env, &[]);
                // Without UVs there are no pictures either, and it does not matter what is read there.
                pass.set_vertex_buffer(2, m.uvs.as_ref().unwrap_or(&m.corners).slice(..));
                if s.stage.paint == Paint::Clay {
                    pass.set_bind_group(1, &dress.plain.0, &[]);
                    self.model(&mut pass, m, lod);
                } else {
                    pass.set_vertex_buffer(0, m.corners.slice(..));
                    pass.set_vertex_buffer(1, m.places.slice(..));
                    if full.is_some() {
                        pass.set_vertex_buffer(3, m.rights.get().map_or(&m.corners, |r| &r.now).slice(..));
                    }
                    let mut rich = false;
                    for same in m.by_material.chunk_by(|a, b| a.0 == b.0) {
                        let (what, more) = dress.of(same[0].0);
                        if let Some((pipe, around)) = full.as_ref().filter(|_| *more != rich) {
                            pass.set_pipeline(if *more { pipe } else { &x.mat });
                            pass.set_bind_group(0, if *more { around } else { env }, &[]);
                            rich = *more;
                        }
                        pass.set_bind_group(1, what, &[]);
                        for d in same.iter().filter(|d| d.3.contains(&lod)) {
                            pass.draw(d.1.clone(), d.2.clone());
                        }
                    }
                }
                if full.is_some() {
                    pass.set_pipeline(&x.mat);
                    pass.set_bind_group(0, env, &[]);
                }
                pass.set_bind_group(1, &dress.plain.0, &[]);
                pass.set_vertex_buffer(2, self.person.0.slice(..));
            } else {
                if let Some((b, x)) = &colors {
                    pass.set_pipeline(&x.color);
                    pass.set_bind_group(0, &bind(&x.color, &[whole(0, &look)]), &[]);
                    pass.set_vertex_buffer(2, b.slice(..));
                    self.model(&mut pass, m, lod);
                }
                pass.set_pipeline(&self.mesh);
                pass.set_bind_group(0, &mesh, &[]);
                if colors.is_none() {
                    self.model(&mut pass, m, lod);
                }
            }
            if let Some(p) = &person {
                pass.set_vertex_buffer(0, self.person.0.slice(..));
                pass.set_vertex_buffer(1, p.slice(..));
                pass.draw(0..self.person.1, 0..1);
            }
            if let Some(l) = &looked {
                l.normals(&mut pass, m);
            }
            if s.stage.grid {
                pass.set_pipeline(&self.grid);
                pass.set_bind_group(0, &grid, &[]);
                pass.draw(0..6, 0..1);
            }
            if let Some(b) = &numbers_b {
                pass.set_pipeline(&self.text);
                pass.set_bind_group(0, &text, &[]);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..6, 0..numbers.len() as u32);
            }
            for (pipe, (b, n), look) in &own {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, look, &[]);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..6, 0..*n);
            }
            if let Some(l) = &looked {
                l.solids(&mut pass, m);
            }
            if let Some((b, look)) = &sticks_b {
                pass.set_pipeline(&self.stick);
                pass.set_bind_group(0, look, &[]);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..6, 0..sticks.len() as u32);
            }
        }
        g.queue.submit([enc.finish()]);
    }

    /// The place on the model under a pixel.
    pub fn pick(&self, g: &Gpu, size: (u32, u32), s: &Scene, at: Vec2) -> Option<Vec3> {
        let mut sight = s.cam.sight(size, s.model.reach(s.cam.target, s.cam.view, s.pose));
        let real = sight;
        // That pixel alone fills the picture.
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (x, y) = (at.x / w * 2.0 - 1.0, 1.0 - at.y / h * 2.0);
        let one = Mat4::from_cols(glam::vec4(w, 0., 0., 0.), glam::vec4(0., h, 0., 0.), glam::vec4(0., 0., 1., 0.), glam::vec4(-x * w, -y * h, 0., 1.));
        sight.clip = one * sight.clip;
        let look = g.uniform(bytemuck::bytes_of(&look_u(&sight, &s.cam, s.stage, size, s.model)));
        let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &self.pick.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: look.as_entire_binding() }] });
        use wgpu::TextureUsages as U;
        let to = g.texture((1, 1), wgpu::TextureFormat::R32Float, 1, 1, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let depth = g.texture((1, 1), DEPTH, 1, 1, U::RENDER_ATTACHMENT);
        let buf = g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 256, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = gpu::begin(&mut enc, &to.create_view(&Default::default()), None, Some((&depth.create_view(&Default::default()), 0.0)), [0.0; 3]);
            pass.set_pipeline(&self.pick);
            pass.set_bind_group(0, &bind, &[]);
            self.model(&mut pass, s.model, s.stage.lod);
        }
        enc.copy_texture_to_buffer(to.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: None } }, to.size());
        g.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        g.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let z: f32 = bytemuck::pod_read_unaligned(&buf.get_mapped_range(..).ok()?[..4]);
        (z > 0.0).then(|| s.cam.at_depth(at, size, &real, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loom_viewer::Cover;
    use crate::gpu::tests::{POINT, curve, read};

    const SIZE: (u32, u32) = (640, 400);
    const COLOR: crate::skin::Want = crate::skin::Want { color: true, normal: false, planes: [false; 4] };

    fn cube(dir: &std::path::Path, at: Vec3, half: f32) -> Model {
        let mut s = String::new();
        for i in 0..8 {
            let p = at + Vec3::new((i & 1) as f32 * 2.0 - 1.0, (i >> 1 & 1) as f32 * 2.0 - 1.0, (i >> 2) as f32 * 2.0 - 1.0) * half;
            s += &format!("v {} {} {}\n", p.x, p.y, p.z);
        }
        s += "f 1 3 4 2\nf 5 6 8 7\nf 1 2 6 5\nf 3 7 8 4\nf 1 5 7 3\nf 2 4 8 6\n";
        let p = dir.join("c.obj");
        std::fs::write(&p, s).unwrap();
        loom_media::model::load(&p).unwrap()
    }

    #[test]
    fn grid_person_and_picking() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        assert!(letters.width("25") > letters.width("1") && letters.width("0") > 0.4 && letters.width("0") < 1.2);
        let d = tempfile::tempdir().unwrap();
        let m = upload(&g, &cube(d.path(), Vec3::new(0.0, 0.5, 0.0), 0.5), None).unwrap();
        let shot = |cam: Orbit, stage: &Stage| {
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage, dress: None, sky: None, pose: None });
            read(&g, &t)
        };
        let bare = Stage { grid: false, person: false, ..Default::default() };
        for view in [View::Persp, View::Top, View::Front, View::Side] {
            let mut cam = Orbit { view, ..Default::default() };
            cam.frame(m.center(), m.radius(), SIZE);
            let plain = shot(cam, &bare);
            let changed = |s: &Stage| shot(cam, s).iter().zip(&plain).filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 12)).count();
            // Farther away, so that the person is in the picture.
            assert!(changed(&Stage { person: false, numbers: false, ..Default::default() }) > 2000, "{view:?}");
            assert!(changed(&Stage { person: false, ..Default::default() }) > changed(&Stage { person: false, numbers: false, ..Default::default() }) + 20, "{view:?}");
            assert!(changed(&Stage { grid: false, ..Default::default() }) > 500, "{view:?}");
            // The middle is on the cube; a corner of the picture is not.
            let scene = |cam| Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &bare, dress: None, sky: None, pose: None };
            let p = pipes.pick(&g, SIZE, &scene(cam), Vec2::new(320.0, 200.0)).unwrap();
            let q = p - m.center();
            assert!((q.abs().max_element() - 0.5).abs() < 2e-3, "{view:?} {p}");
            assert!(pipes.pick(&g, SIZE, &scene(cam), Vec2::new(4.0, 4.0)).is_none());
            // As near as one likes: the face still fills the picture.
            cam.zoom(400.0, p);
            let near = shot(cam, &bare);
            assert!(near.iter().all(|c| c[0] > 60), "{view:?}");
        }
    }

    /// From every side, with the grid and everything else that can be switched on.
    #[test]
    fn curves() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        let of = |z, wall| {
            std::fs::write(&p, curve(z, wall)).unwrap();
            upload(&g, &loom_media::model::load(&p).unwrap(), None).unwrap()
        };
        // The wall is there with each of them, but the first.
        let all = [of(0.0, false), of(0.0, true), of(-0.5, true)];
        let bare = Stage { grid: false, person: false, ..Default::default() };
        for (view, stage) in [(View::Persp, bare.clone()), (View::Front, bare.clone()), (View::Top, bare), (View::Persp, Stage { wire: true, normals: true, solids: true, pivots: true, backs: true, ..Default::default() })] {
            let blue = all.each_ref().map(|m| {
                let mut cam = Orbit { view, ..Default::default() };
                cam.frame(all[1].center(), all[1].radius(), SIZE);
                let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
                pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: None, sky: None, pose: None });
                read(&g, &t).iter().filter(|p| p[2] > 200 && (90..130).contains(&p[0])).count()
            });
            // From above nothing hides it, and with everything on there are other lines too.
            let [alone, on, behind] = blue;
            assert!(alone > 100 && (view == View::Top || stage.grid || on * 10 > alone * 8 && behind * 2 < alone), "{view:?} {blue:?}");
        }
    }

    #[test]
    fn a_single_point() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        std::fs::write(&p, POINT).unwrap();
        let m = upload(&g, &loom_media::model::load(&p).unwrap(), None).unwrap();
        for view in [View::Persp, View::Top] {
            let mut cam = Orbit { view, ..Default::default() };
            cam.frame(m.center(), m.radius(), SIZE);
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let stage = Stage { grid: false, person: false, ..Default::default() };
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: None, sky: None, pose: None });
            let n = read(&g, &t).iter().filter(|p| p[2] > 120 && p[2] as i32 > p[0] as i32 + 40).count();
            assert!((10..60).contains(&n), "{view:?} {n}");
        }
    }

    /// The ground goes on behind a model as large as a quarter of a town.
    #[test]
    fn ground_to_the_horizon() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        for half in [0.003, 0.3, 30.0, 300.0, 3000.0] {
            let m = upload(&g, &cube(d.path(), Vec3::new(0.0, half, 0.0), half), None).unwrap();
            let mut cam = Orbit::default();
            cam.frame(m.center(), m.radius(), SIZE);
            let shot = |stage: &Stage| {
                let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
                pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage, dress: None, sky: None, pose: None });
                read(&g, &t)
            };
            let bare = Stage { grid: false, person: false, ..Default::default() };
            let (a, b) = (shot(&bare), shot(&Stage { grid: true, numbers: false, ..bare.clone() }));
            // The left edge of the picture is beside the model: lines from its lower end up to near the horizon.
            let rows: Vec<usize> = (0..SIZE.1 as usize).filter(|y| (0..60).any(|x| { let i = y * SIZE.0 as usize + x; a[i][0].abs_diff(b[i][0]) > 8 })).collect();
            // Between the finest lines there may be none in front of a pebble.
            assert!(rows[0] < 130 && (half < 0.1 || *rows.last().unwrap() > 380), "{half}: {} to {}", rows[0], rows.last().unwrap());
        }
    }

    /// The picture just before a level of the grid begins is that of just after.
    #[test]
    fn levels_of_the_grid_meet() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        let m = upload(&g, &cube(d.path(), Vec3::ZERO, 0.001), None).unwrap();
        let shot = |view, dist| {
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let cam = Orbit { view, dist, yaw: 0.6, pitch: 0.35, ..Default::default() };
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Stage { person: false, ..Default::default() }, dress: None, sky: None, pose: None });
            read(&g, &t)
        };
        for view in [View::Persp, View::Top, View::Front, View::Side] {
            for dist in [0.4f32, 2.0, 10.0, 50.0, 250.0] {
                let (a, b) = (shot(view, dist * 0.99999), shot(view, dist * 1.00001));
                let other = a.iter().zip(&b).filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 12)).count();
                assert!(other < 20, "{view:?} {dist}: {other} pixels");
            }
        }
    }

    /// Black, with a bright spot at a share of the width and height.
    fn spot(to: &std::path::Path, u: f32, v: f32, c: [f32; 3]) {
        let img = image::Rgb32FImage::from_fn(512, 256, |x, y| {
            let (dx, dy) = (x as f32 / 512.0 - u, (y as f32 / 256.0 - v) * 0.5);
            image::Rgb(if dx * dx + dy * dy < 0.0016 { c } else { [0.02; 3] })
        });
        let mut f = std::io::BufWriter::new(std::fs::File::create(to).unwrap());
        image::codecs::hdr::HdrEncoder::new(&mut f).encode(img.pixels().copied().collect::<Vec<_>>().as_slice(), 512, 256).unwrap();
    }

    /// Where the light is: behind the model, on it, and in it, turned or not, all in the same direction.
    #[test]
    fn panorama_from_one_side() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        let m = upload(&g, &cube(d.path(), Vec3::ZERO, 0.5), None).unwrap();
        let f = d.path().join("s.hdr");
        // To the right of what is behind the model from the front, that is at +X.
        spot(&f, 0.75, 0.5, [60.0, 30.0, 0.0]);
        let (sky, strip) = crate::skin::panorama(&g, &f).unwrap();
        let px = |x: usize| strip[(128 * 512 + x) * 3];
        assert!(px(384) > 200 && px(128) < 60 && px(256) < 60, "{} {} {}", px(384), px(128), px(256));
        let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), &[], &[], &[], false, Paint::Clay);
        let shot = |yaw: f32, turn: f32, ev: f32, back: bool| {
            let stage = Stage { grid: false, person: false, light: loom_viewer::Light { image: Some(f.clone()), turn, ev, back }, ..Default::default() };
            let mut cam = Orbit { yaw, pitch: 0.0, ..Default::default() };
            cam.frame(Vec3::ZERO, 1.2, SIZE);
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky: Some(&sky), pose: None });
            read(&g, &t)
        };
        let at = |p: &[[u8; 4]], x: usize, y: usize| p[y * 640 + x][0] as i32;
        // Seen from +X the lit side is in the middle, and the far side of the sky is dark.
        use std::f32::consts::FRAC_PI_2 as Q;
        let (lit, dark) = (shot(Q, 0.0, 0.0, true), shot(-Q, 0.0, 0.0, true));
        assert!(at(&lit, 320, 200) > at(&dark, 320, 200) + 60, "{} {}", at(&lit, 320, 200), at(&dark, 320, 200));
        // From -X one looks at the spot, which the cube hides in the middle, but not once it is turned a little.
        assert!((0..640).all(|x| at(&lit, x, 60) < 60));
        let seen = |p: &[[u8; 4]]| { let v: Vec<usize> = (0..640).filter(|&x| at(p, x, 200) > 240).collect(); (v.first().copied(), v.last().copied()) };
        let (l, r) = (seen(&shot(-Q, -25.0, 0.0, true)), seen(&shot(-Q, 25.0, 0.0, true)));
        assert!(l.1.unwrap() < 320 && r.0.unwrap() > 320, "{l:?} {r:?}"); // more degrees: to the right
        // A quarter turn to the right, from the right side: that is behind the eye that looks from the front.
        let (a, b) = (shot(0.0, 90.0, 0.0, false), shot(Q, 0.0, 0.0, false));
        assert!(at(&a, 320, 200).abs_diff(at(&b, 320, 200)) < 3 && at(&a, 320, 200) > at(&shot(0.0, 0.0, 0.0, false), 320, 200) + 60);
        // Not seen behind it if not wanted, and brighter by stops.
        assert_eq!(at(&a, 5, 5), 0x13);
        assert!(at(&shot(0.0, 90.0, -2.0, false), 320, 200) + 40 < at(&a, 320, 200));
        // Not a panorama, broken, and not there.
        std::fs::write(d.path().join("b.hdr"), b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 9").unwrap();
        image::RgbImage::new(64, 64).save(d.path().join("c.png")).unwrap_or(());
        assert!(["b.hdr", "none.hdr"].iter().all(|n| crate::skin::panorama(&g, &d.path().join(n)).is_err()));
    }

    /// Two quads side by side: one with a picture whose left half can be seen through, one with a colour.
    #[test]
    fn materials_and_slots() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m.obj");
        std::fs::write(&p, "mtllib m.mtl\nv -1 0 0\nv 0 0 0\nv 0 1 0\nv -1 1 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl a\nf 1/1 2/2 3/3 4/4\nusemtl b\nf 2/1 5/2 6/3 3/4\n").unwrap();
        std::fs::write(d.path().join("m.mtl"), "newmtl a\nmap_Kd a.png\nmap_d a.png\nnewmtl b\nKd 0 0 1\n").unwrap();
        // Red above, green below.
        let img = image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([if y < 32 { 255 } else { 0 }, if y < 32 { 0 } else { 255 }, 0, if x < 32 { 0 } else { 255 }]));
        let mut f = std::io::BufWriter::new(std::fs::File::create(d.path().join("a.png")).unwrap());
        image::ImageEncoder::write_image(image::codecs::png::PngEncoder::new(&mut f), &img, 64, 64, image::ExtendedColorType::Rgba8).unwrap();
        drop(f);
        let model = loom_media::model::load(&p).unwrap();
        let m = upload(&g, &model, None).unwrap();
        let skin = || vec![Some(std::sync::Arc::new(crate::skin::load(&g, &d.path().join("a.png"), COLOR).unwrap()))];
        let shot = |paint: Paint, skins: &[Option<std::sync::Arc<crate::skin::Skin>>], covers: &[Option<Cover>]| {
            let stage = Stage { grid: false, person: false, paint, view: View::Front, ..Default::default() };
            let mut cam = Orbit { view: View::Front, ..Default::default() };
            cam.frame(m.center(), m.radius(), SIZE);
            let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), skins, covers, &[], false, paint);
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky: None, pose: None });
            let p = read(&g, &t);
            // Left and right half of the first quad above, its right half below, and the second.
            [(180, 150), (290, 150), (290, 250), (420, 200)].map(|(x, y)| { let c = p[y * 640 + x]; [c[0], c[1], c[2]] })
        };
        let v = shot(Paint::Materials, &skin(), &[]);
        assert!(v[0] == [0x13; 3] && v[1][0] > 150 && v[1][1] < 10 && v[2][1] > 150 && v[2][0] < 10 && v[3][2] > 150 && v[3][0] < 10, "{v:?}");
        // Until the picture is there, or if it never comes: grey, and nothing is cut.
        let v = shot(Paint::Materials, &[None], &[]);
        assert!(v[0] == v[1] && v[0][0].abs_diff(v[0][2]) < 16 && v[0][0] > 100 && v[3][2] > 150, "{v:?}");
        let v = shot(Paint::Slots, &[], &[]);
        assert!(v[0] == v[1] && v[1] == v[2] && (0..3).any(|i| v[2][i].abs_diff(v[3][i]) > 60), "{v:?}");
        assert_eq!(v, shot(Paint::Slots, &skin(), &[]));
        // What Unreal has on them comes first; holes stay, and a picture that is not there changes nothing.
        let v = shot(Paint::Materials, &skin(), &[Some(Cover::Color([0, 0, 255])), Some(Cover::Picture(0))]);
        assert!(v[0] == [0x13; 3] && v[1][2] > 150 && v[1][0] < 10 && v[3][2] < 10, "{v:?}");
        assert_eq!(shot(Paint::Materials, &skin(), &[Some(Cover::Picture(9)), None]), shot(Paint::Materials, &skin(), &[]));
        // Without a paint it is what it always was.
        let c = shot(Paint::Clay, &skin(), &[]);
        assert!(c[0] == c[3] && c[0][0] > 100);
    }

    /// A round bump on four squares: as it is, with its picture mirrored both ways, and turned. Light from above makes it
    /// brighter above, and light from the right on the right, whichever way green points in the picture.
    #[test]
    fn bumps_are_lit_from_the_right_side() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("m.obj");
        let uvs = [[1, 2, 3, 4], [2, 1, 4, 3], [4, 3, 2, 1], [2, 3, 4, 1]];
        let mut s = "vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\n".to_string();
        for (i, u) in uvs.iter().enumerate() {
            let x = i as f32;
            s += &format!("v {x} 0 0\nv {} 0 0\nv {} 1 0\nv {x} 1 0\nf {}/{}/1 {}/{}/1 {}/{}/1 {}/{}/1\n", x + 1.0, x + 1.0, i * 4 + 1, u[0], i * 4 + 2, u[1], i * 4 + 3, u[2], i * 4 + 4, u[3]);
        }
        std::fs::write(&p, s).unwrap();
        let picture = |name: &str, gl: bool| {
            let img = image::RgbImage::from_fn(128, 128, |x, y| {
                let (r, up) = ((x as f32 - 63.5) / 50.0, (63.5 - y as f32) / 50.0);
                let n = if r * r + up * up < 0.9 { Vec3::new(r, up, (1.0 - r * r - up * up).sqrt()) } else { Vec3::Z };
                image::Rgb([n.x, if gl { n.y } else { -n.y }, n.z].map(|v| ((v * 0.5 + 0.5) * 255.0).round() as u8))
            });
            let mut f = std::io::BufWriter::new(std::fs::File::create(d.path().join(name)).unwrap());
            image::ImageEncoder::write_image(image::codecs::png::PngEncoder::new(&mut f), &img, 128, 128, image::ExtendedColorType::Rgb8).unwrap();
        };
        picture("dx.png", false);
        picture("gl.png", true);
        let want = crate::skin::Want { normal: true, ..Default::default() };
        let skins: Vec<_> = ["dx.png", "gl.png"].iter().map(|n| Some(std::sync::Arc::new(crate::skin::load(&g, &d.path().join(n), want).unwrap()))).collect();
        let m = upload(&g, &loom_media::model::load(&p).unwrap(), None).unwrap();
        m.lean(&g, &loom_media::tangent::read(&p).unwrap());
        let f = d.path().join("s.hdr");
        spot(&f, 0.75, 0.5, [60.0, 60.0, 60.0]);
        let sky = crate::skin::panorama(&g, &f).unwrap().0;
        // How much brighter each bump is above than below, and right than left.
        let shot = |file: usize, gl: bool, sky: Option<&crate::skin::Panorama>| {
            let stage = Stage { grid: false, person: false, paint: Paint::Materials, view: View::Front, light: loom_viewer::Light { image: sky.map(|_| f.clone()), ..Default::default() }, ..Default::default() };
            let mut cam = Orbit { view: View::Front, ..Default::default() };
            cam.frame(m.center(), m.radius(), SIZE);
            let fabric = loom_viewer::Fabric { normal: Some((file, gl)), ..Default::default() };
            let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), &skins, &[], &[fabric], true, Paint::Materials);
            assert!(dress.is_full());
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky, pose: None });
            let p = read(&g, &t);
            if let Ok(to) = std::env::var("LOOM_BUMPS") {
                save(&g, &t, format!("{to}/bump-{file}-{gl}-{}.bmp", sky.is_some()));
            }
            // One metre is so many pixels wide.
            let one = (0..640).filter(|x| p[200 * 640 + x][0] != p[0][0]).count() as f32 / 4.0;
            let at = |i: usize, x: f32, y: f32| p[(200.0 - y * one) as usize * 640 + (320.0 + (i as f32 - 1.5 + x) * one) as usize][0] as i32;
            [0, 1, 2, 3].map(|i| (at(i, 0.0, 0.25) - at(i, 0.0, -0.25), at(i, 0.25, 0.0) - at(i, -0.25, 0.0)))
        };
        for sky in [None, Some(&sky)] {
            let (right, wrong) = ([shot(0, false, sky), shot(1, true, sky)], [shot(0, true, sky), shot(1, false, sky)]);
            println!("{right:?} {wrong:?}");
            if sky.is_none() {
                assert!(right.iter().flatten().all(|v| v.0 > 25), "{right:?}");
                // Turned by a quarter, up is where right is.
                assert!(wrong.iter().all(|w| w[..3].iter().all(|v| v.0 < -25)), "{wrong:?}");
            } else {
                assert!(right.iter().flatten().all(|v| v.1 > 25), "{right:?}");
                assert!(wrong.iter().all(|w| w[3].1 < -25), "{wrong:?}");
            }
            for (a, b) in right[0].iter().zip(right[1]) {
                assert!(a.0.abs_diff(b.0) < 6 && a.1.abs_diff(b.1) < 6);
            }
        }
    }

    fn moving(g: &Gpu, p: &std::path::Path) -> (Model, GpuModel) {
        let mut m = loom_media::model::load(p).unwrap();
        let rig = m.rig.take();
        let on = upload(g, &m, rig).unwrap();
        (m, on)
    }

    #[test]
    fn bones_are_drawn() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/anim");
        let shot = |m: &GpuModel, frame: f64, stage: &Stage| {
            let mut reel = motion::Reel::default();
            reel.turn(1, &m.motion.as_ref().unwrap().rig, 0, frame).unwrap();
            m.put(&g, &reel.pose);
            let mut cam = Orbit::default();
            cam.frame(m.center(), m.radius(), SIZE);
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: m, letters: &letters, cam, uv: Default::default(), stage, dress: None, sky: None, pose: Some(&reel.pose) });
            read(&g, &t).into_iter().filter(|c| c[0].abs_diff(240) < 12 && c[1].abs_diff(200) < 12 && c[2].abs_diff(96) < 12).count()
        };
        let bare = Stage { grid: false, person: false, ..Default::default() };
        // Alone they are always there; with a mesh only on request, and then also those inside of it.
        let (_, m) = moving(&g, &dir.join("bones.fbx"));
        assert!(shot(&m, 0.0, &bare) > 100);
        let (_, m) = moving(&g, &dir.join("many.fbx"));
        assert_eq!(shot(&m, 9.0, &bare), 0);
        assert!(shot(&m, 9.0, &Stage { bones: true, ..bare.clone() }) > 200);
    }

    /// `LOOM_MOVES`: a model, frames with commas between them, and a folder for pictures of it, with | between them.
    #[test]
    #[ignore]
    fn moved() {
        let v = std::env::var("LOOM_MOVES").unwrap();
        let [file, frames, out] = v.split('|').collect::<Vec<_>>()[..] else { panic!() };
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Inter"));
        g.bend();
        let t = std::time::Instant::now();
        let (model, m) = moving(&g, file.as_ref());
        let read_parts: Vec<_> = model.parts.iter().map(|p| { let s = &model.meshes[p.mesh as usize]; s.first as usize..(s.first + s.count) as usize }).collect();
        let rig = &m.motion.as_ref().unwrap().rig;
        println!("open {:.1} ms; {:?}", t.elapsed().as_secs_f32() * 1000.0, rig.takes);
        let (size, name) = ((1920, 1080), std::path::Path::new(file).file_stem().unwrap().to_string_lossy().into_owned());
        let (mut targets, mut reel) = (None, motion::Reel::default());
        for (i, f) in frames.split(',').enumerate() {
            let (take, f) = f.split_once(':').map_or((0, f), |(t, f)| (t.parse().unwrap(), f));
            let f: f64 = f.parse().unwrap();
            let stage = Stage { bones: i % 2 == 1, wire: i % 3 == 2, ..Default::default() };
            let mut cam = Orbit { view: if i % 4 == 3 { View::Front } else { View::Persp }, ..Default::default() };
            cam.frame(m.center(), m.radius(), size);
            let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let (mut cpu, mut all) = (vec![], vec![]);
            for k in (0..30).rev() {
                let at = std::time::Instant::now();
                reel.turn(1, rig, take, (f - k as f64 * 0.4).max(rig.takes.get(take).map_or(0.0, |t| t.start as f64))).unwrap();
                cpu.push(at.elapsed().as_secs_f32() * 1000.0);
                m.put(&g, &reel.pose);
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: None, sky: None, pose: Some(&reel.pose) });
                g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                all.push(at.elapsed().as_secs_f32() * 1000.0);
            }
            for v in [&mut cpu, &mut all] {
                v.sort_by(f32::total_cmp);
            }
            println!("{name} {take}:{f}: pose {:.2} ms (most {:.2}), all {:.2} ms", cpu[15], cpu[29], all[15]);
            let mut b = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            let all = crate::motion::tests::corners(&g, &m);
            for (p, w) in read_parts.iter().zip(&reel.pose.parts).filter(|p| p.1.x_axis != glam::Vec4::ZERO) {
                for c in &all[p.clone()] {
                    let at = w.transform_point3(c.pos.into());
                    b = (b.0.min(at), b.1.max(at));
                }
            }
            println!("  on the GPU from {} to {}", b.0, b.1);
            save(&g, &t, format!("{out}/{name}_{take}_{f}.bmp"));
        }
    }

    fn check(n: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/check").join(n)
    }

    /// What each check does to the picture, by counting colours that are nowhere else.
    #[test]
    fn checks_are_drawn() {
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Segoe UI"));
        let bare = Stage { grid: false, person: false, view: View::Front, ..Default::default() };
        let shot = |m: &GpuModel, stage: &Stage| {
            let mut cam = Orbit { view: stage.view, ..Default::default() };
            let (min, max) = m.room(stage.lod, None);
            cam.frame((min + max) * 0.5, (max - min).length() * 0.5, SIZE);
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: m, letters: &letters, cam, uv: Default::default(), stage, dress: None, sky: None, pose: None });
            read(&g, &t)
        };
        let red = |c: &[u8; 4]| c[0] > 100 && c[0] as u32 > c[1] as u32 * 2 && c[0] as u32 > c[2] as u32 * 2;
        // Six boxes from left to right: only the reversed ones are wrong, whether mirrored or not, and whatever normals say.
        let (_, m) = moving(&g, &check("sides.fbx"));
        let p = shot(&m, &Stage { backs: true, ..bare.clone() });
        let columns: Vec<usize> = (0..SIZE.0 as usize).filter(|&x| (0..SIZE.1 as usize).any(|y| p[y * SIZE.0 as usize + x][0] > 40)).collect();
        let boxes: Vec<bool> = columns.chunk_by(|a, b| b - a == 1).map(|c| { let x = c[c.len() / 2]; red(&p[SIZE.1 as usize / 2 * SIZE.0 as usize + x]) }).collect();
        assert_eq!(boxes, [false, true, false, true, false, false]);
        assert!(!shot(&m, &bare).iter().any(red));
        let blue = |p: Vec<[u8; 4]>| p.iter().filter(|c| c[2] > 180 && c[1] > 150 && c[0] < 140).count();
        assert!(blue(shot(&m, &bare)) == 0 && blue(shot(&m, &Stage { normals: true, ..bare.clone() })) > 30);

        // Colours as they are, then one channel.
        let m = upload(&g, &loom_media::model::load_with(&check("painted.fbx"), true).unwrap(), None).unwrap();
        let shot_of = |channel| shot(&m, &Stage { paint: Paint::Colors, channel, ..bare.clone() });
        let (all, green, alpha) = (shot_of(0), shot_of(2), shot_of(4));
        // Of the first box: how high one is, is in the second and (turned around) in the fourth.
        let rows: Vec<usize> = (0..SIZE.0 as usize * SIZE.1 as usize).filter(|&i| all[i][2] == 255 && green[i][0] == all[i][1] && green[i][0] == green[i][2] && alpha[i][0].abs_diff(255 - green[i][0]) < 3).collect();
        assert!(rows.len() > 5000, "{}", rows.len());
        // Without any they are those of clay.
        let none = upload(&g, &loom_media::model::load(&check("sides.fbx")).unwrap(), None).unwrap();
        assert!(none.colors.get().is_none() && shot(&none, &Stage { paint: Paint::Colors, ..bare.clone() }) == shot(&none, &bare));

        // Levels take each other's place, and what only stops things is there on request.
        let (_, m) = moving(&g, &check("grouped.fbx"));
        let high = |lod| { let p = shot(&m, &Stage { lod, ..bare.clone() }); m.room(lod, None).1.y * p.iter().filter(|c| c[0] > 60).count() as f32 };
        assert!(high(0) > 1000.0 && (m.room(1, None).1.y - 1.4).abs() < 1e-4 && (m.room(2, None).1.y - 1.5).abs() < 1e-4 && high(2) > 1000.0);
        let (_, m) = moving(&g, &check("solids.fbx"));
        let count = |p: &[[u8; 4]], f: &dyn Fn(&[u8; 4]) -> bool| p.iter().filter(|c| f(c)).count();
        let (is_green, is_yellow) = (|c: &[u8; 4]| c[1] as i32 > c[0] as i32 + 30 && c[1] as i32 > c[2] as i32 + 30, |c: &[u8; 4]| c[0] > 120 && c[0] as i32 > c[2] as i32 + 60);
        let p = shot(&m, &bare);
        assert_eq!((count(&p, &is_green), count(&p, &is_yellow)), (0, 0));
        let on = Stage { solids: true, ..bare.clone() };
        let p = shot(&m, &on);
        assert!(count(&p, &is_green) > 2000 && count(&p, &is_yellow) == 0);
        *m.marks.lock().unwrap() = (0..9).map(|i| i == 3).collect();
        assert!(count(&shot(&m, &on), &is_yellow) > 500);

        // The origin and the points of Maya.
        let (_, m) = moving(&g, &check("pivots.fbx"));
        let pink = |c: &[u8; 4]| c[0] > 200 && c[1] < 100 && (140..220).contains(&c[2]);
        let (a, b) = (shot(&m, &bare), shot(&m, &Stage { pivots: true, ..bare.clone() }));
        assert!(count(&a, &pink) == 0 && count(&b, &pink) > 150 && count(&b, &|c| c == &[255; 4]) > 10);
        // Only the lines are new.
        let (a, b) = (shot(&m, &bare), shot(&m, &Stage { wire: true, ..bare }));
        assert!((50..20000).contains(&a.iter().zip(&b).filter(|(a, b)| a != b).count()));
    }

    /// `LOOM_CHECKS`: a model and a folder for pictures of it, with | between them, and maybe an angle and how much nearer.
    #[test]
    #[ignore]
    fn checked() {
        let v = std::env::var("LOOM_CHECKS").unwrap();
        let v: Vec<&str> = v.split('|').collect();
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Inter"));
        let model = loom_media::model::load_with(v[0].as_ref(), true).unwrap();
        let mut model = model;
        let rig = model.rig.take();
        let levels = model.levels.clone();
        let m = upload(&g, &model, rig).unwrap();
        let mut marks = vec![];
        for p in model.parts.iter().filter(|p| p.job.solid) {
            let s = &model.meshes[p.mesh as usize];
            let c: Vec<Vec3> = model.corners[s.first as usize..(s.first + s.count) as usize].iter().map(|c| c.pos.into()).collect();
            let t = std::time::Instant::now();
            let f = loom_media::roles::flaws(&c);
            println!("{} {} triangles: open {} dented {} in {:.1} ms", model.nodes[p.node as usize].name, s.count / 3, f.0, f.1, t.elapsed().as_secs_f32() * 1000.0);
            marks.push(f.0 || f.1);
        }
        *m.marks.lock().unwrap() = marks;
        println!("levels {levels:?} {:?} colours {} blunt {}", model.count(0), !model.colors.is_empty(), model.count(0).blunt);
        let size = (1280, 800);
        let mut reel = motion::Reel::default();
        if let Some(r) = &m.motion {
            reel.turn(1, &r.rig, 0, r.rig.takes.first().map_or(0.0, |t| t.start as f64)).unwrap();
            m.put(&g, &reel.pose);
        }
        let d = Stage::default;
        let mut all = vec![("lit", d()), ("wire", Stage { wire: true, ..d() }), ("normals", Stage { normals: true, ..d() }), ("backs", Stage { backs: true, ..d() }), ("pivots", Stage { pivots: true, ..d() }), ("solids", Stage { solids: true, ..d() }),
            ("rgb", Stage { paint: Paint::Colors, ..d() }), ("r", Stage { paint: Paint::Colors, channel: 1, ..d() }), ("a", Stage { paint: Paint::Colors, channel: 4, wire: true, ..d() }), ("all", Stage { normals: true, backs: true, pivots: true, solids: true, wire: true, bones: true, ..d() })];
        all.extend(levels.iter().map(|&lod| (["l0", "l1", "l2", "l3"][lod as usize % 4], Stage { lod, solids: true, ..d() })));
        let (mut targets, name) = (None, std::path::Path::new(v[0]).file_stem().unwrap().to_string_lossy().into_owned());
        for (what, stage) in all {
            let mut cam = Orbit { yaw: v.get(2).map_or(0.6, |a| a.parse().unwrap()), ..Default::default() };
            let pose = m.motion.is_some().then_some(&reel.pose);
            let (min, max) = m.room(stage.lod, pose);
            cam.frame((min + max) * 0.5, (max - min).length() * 0.5, size);
            cam.zoom(v.get(3).map_or(1.3, |a| a.parse().unwrap()), (min + max) * 0.5);
            let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let mut ms = vec![];
            for _ in 0..20 {
                let at = std::time::Instant::now();
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: None, sky: None, pose });
                g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                ms.push(at.elapsed().as_secs_f32() * 1000.0);
            }
            ms.sort_by(f32::total_cmp);
            println!("{what}: {:.2} ms", ms[10]);
            save(&g, &t, format!("{}/{name}_{what}.bmp", v[1]));
        }
    }

    /// `LOOM_SKINS`: a model, a folder in which to look for its pictures by name, a panorama, and a folder for pictures of it, with | between them.
    #[test]
    #[ignore]
    fn painted() {
        let v = std::env::var("LOOM_SKINS").unwrap();
        let [file, root, pano, out] = v.split('|').collect::<Vec<_>>()[..] else { panic!() };
        fn walk(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else { out.push(p) }
            }
        }
        let mut all = vec![];
        walk(root.as_ref(), &mut all);
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Inter"));
        let model = loom_media::model::load(file.as_ref()).unwrap();
        let t = std::time::Instant::now();
        let skins: Vec<_> = model.textures.iter().map(|n| {
            let name = n.abs.rsplit(['/', '\\']).next().unwrap().to_lowercase();
            let p = all.iter().find(|p| p.file_name().unwrap().to_string_lossy().to_lowercase() == name)?;
            Some(std::sync::Arc::new(crate::skin::load(&g, p, COLOR).unwrap()))
        }).collect();
        println!("{} of {} pictures in {} ms", skins.iter().flatten().count(), skins.len(), t.elapsed().as_millis());
        let m = upload(&g, &model, None).unwrap();
        let t = std::time::Instant::now();
        let sky = crate::skin::panorama(&g, pano.as_ref()).unwrap().0;
        println!("panorama in {} ms", t.elapsed().as_millis());
        let t = std::time::Instant::now();
        pipes.extra(&g);
        println!("pipelines in {} ms", t.elapsed().as_millis());
        let size = (1280, 800);
        for (i, (paint, wire, light, turn)) in [(Paint::Clay, false, false, 0.0), (Paint::Materials, false, false, 0.0), (Paint::Slots, false, false, 0.0), (Paint::Materials, true, false, 0.0), (Paint::Clay, false, true, 0.0), (Paint::Materials, false, true, 0.0), (Paint::Materials, false, true, 120.0), (Paint::Slots, false, true, 0.0)].into_iter().enumerate() {
            let mut cam = Orbit::default();
            cam.frame(m.center(), m.radius(), size);
            cam.zoom(1.3, m.center());
            let stage = Stage { paint, wire, light: loom_viewer::Light { image: light.then(|| pano.into()), turn, ev: 0.0, back: true }, ..Default::default() };
            let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), &skins, &[], &[], false, paint);
            let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let (mut targets, mut v) = (None, vec![]);
            for _ in 0..40 {
                let at = std::time::Instant::now();
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky: light.then_some(&sky), pose: None });
                g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                v.push(at.elapsed().as_secs_f32() * 1000.0);
            }
            v.sort_by(f32::total_cmp);
            println!("{paint:?} lines {wire} panorama {light}: {:.2} ms", v[20]);
            save(&g, &t, format!("{out}/{i}.bmp"));
        }
    }

    /// `LOOM_FULL`: a model, and a base color, a normal map and an ORM for all of it, with | between them. Times of one
    /// picture with the base color alone and with everything, without a panorama and with one.
    #[test]
    #[ignore]
    fn times_of_surfaces() {
        let v = std::env::var("LOOM_FULL").unwrap();
        let v: Vec<&std::path::Path> = v.split('|').map(AsRef::as_ref).collect();
        let g = Gpu::new().unwrap();
        let (pipes, letters, size) = (Pipes::new(&g), Letters::new(&g, "Inter"), (1920, 1080));
        let m = upload(&g, &loom_media::model::load(v[0]).unwrap(), None).unwrap();
        m.lean(&g, &loom_media::tangent::read(v[0]).unwrap());
        let wants = [crate::skin::Want { color: true, ..Default::default() }, crate::skin::Want { normal: true, ..Default::default() }, crate::skin::Want { planes: [true, true, true, false], ..Default::default() }];
        let skins: Vec<_> = v[1..4].iter().zip(wants).map(|(p, w)| {
            let t = std::time::Instant::now();
            let s = crate::skin::load(&g, p, w).unwrap();
            println!("{} ms {}", t.elapsed().as_millis(), p.display());
            Some(std::sync::Arc::new(s))
        }).collect();
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.hdr");
        spot(&f, 0.75, 0.5, [60.0, 60.0, 60.0]);
        let sky = crate::skin::panorama(&g, &f).unwrap().0;
        let n = m.materials.len();
        let ch = |channel| Some(loom_viewer::Channel { file: 2, channel, inverted: false });
        let full = loom_viewer::Fabric { normal: Some((1, false)), ao: ch(0), rough: ch(1), metal: ch(2), ..Default::default() };
        let to = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        for sky in [None, Some(&sky)] {
            for fabric in [Default::default(), full.clone()] {
                let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), &skins, &vec![Some(loom_viewer::Cover::Picture(0)); n], &vec![fabric; n], true, Paint::Materials);
                let stage = Stage { paint: Paint::Materials, light: loom_viewer::Light { image: sky.map(|_| f.clone()), ..Default::default() }, ..Default::default() };
                let (mut targets, mut cam, mut v) = (None, Orbit::default(), vec![]);
                cam.frame(m.center(), m.radius() * 0.6, size);
                for _ in 0..200 {
                    let t = std::time::Instant::now();
                    cam.rotate(Vec2::new(8.0, 0.0));
                    pipes.draw(&g, &to.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky, pose: None });
                    g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    v.push(t.elapsed().as_secs_f32() * 1000.0);
                }
                v.sort_by(f32::total_cmp);
                println!("panorama {} everything {}: {:.2} ms (95 of 100 under {:.2})", sky.is_some(), dress.is_full(), v[100], v[190]);
            }
        }
    }

    /// `LOOM_TIMES`: models, with | between them. Times to read, to hand over and to draw one picture.
    #[test]
    #[ignore]
    fn times() {
        let t = std::time::Instant::now();
        let g = Gpu::new().unwrap();
        let a = t.elapsed().as_millis();
        let pipes = Pipes::new(&g);
        let b = t.elapsed().as_millis();
        let letters = Letters::new(&g, "Inter");
        // The grid alone.
        let dir = tempfile::tempdir().unwrap();
        let m = upload(&g, &cube(dir.path(), Vec3::ZERO, 0.001), None).unwrap();
        let to = g.texture((1920, 1080), g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        for dist in [0.3, 1.5, 7.0, 90.0] {
            let (mut v, mut targets, mut cam) = (vec![], None, Orbit { dist, ..Default::default() });
            for _ in 0..300 {
                let t = std::time::Instant::now();
                cam.rotate(Vec2::new(3.0, 0.0));
                let stage = Stage { person: false, ..Default::default() };
                pipes.draw(&g, &to.create_view(&Default::default()), (1920, 1080), &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: None, sky: None, pose: None });
                g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                v.push(t.elapsed().as_secs_f32() * 1000.0);
            }
            v.sort_by(f32::total_cmp);
            println!("grid from {dist} m: {:.2} ms (95 of 100 under {:.2})", v[150], v[285]);
        }
        println!("GPU ready after {a} ms, pipelines after {b} ms, letters after {} ms", t.elapsed().as_millis());
        for file in std::env::var("LOOM_TIMES").unwrap().split('|') {
            let t = std::time::Instant::now();
            let m = loom_media::model::load(file.as_ref()).unwrap();
            let (n, read_ms) = (m.triangles, t.elapsed().as_millis());
            let m = upload(&g, &m, None).unwrap();
            let all_ms = t.elapsed().as_millis();
            let size = (1920, 1080);
            let to = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
            let mut line = format!("{} {n} triangles: read {read_ms} ms, on the GPU after {all_ms} ms; one picture", file.rsplit(['/', '\\']).next().unwrap());
            let mut targets = None;
            for (look, wire, normals, backs) in [(Look::Lit, false, false, false), (Look::Lit, true, false, false), (Look::Uv, false, false, false), (Look::Lit, false, true, false), (Look::Lit, false, false, true)] {
                let stage = Stage { look, wire, normals, backs, ..Default::default() };
                let mut cam = Orbit::default();
                cam.frame(m.center(), m.radius(), size);
                let mut v = vec![];
                for _ in 0..30 {
                    let t = std::time::Instant::now();
                    cam.rotate(Vec2::new(8.0, 0.0));
                    pipes.draw(&g, &to.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: None, sky: None, pose: None });
                    g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                    v.push(t.elapsed().as_secs_f32() * 1000.0);
                }
                v.sort_by(f32::total_cmp);
                line += &format!(" {look:?}{}{}{} {:.2} (worst {:.1})", if wire { "+lines" } else { "" }, if normals { "+normals" } else { "" }, if backs { "+backs" } else { "" }, v[15], v[29]);
            }
            println!("{line}");
        }
    }

    /// `LOOM_SHOTS`: a model, and the folder for pictures of it. `LOOM_DISTANCES`: 0.5,2 for the grid from there in each view instead.
    #[test]
    #[ignore]
    fn pictures() {
        let v = std::env::var("LOOM_SHOTS").unwrap();
        let (file, out) = v.split_once('|').unwrap();
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Inter"));
        let m = upload(&g, &loom_media::model::load(file.as_ref()).unwrap(), None).unwrap();
        let size = (1280, 800);
        for (i, dist) in std::env::var("LOOM_DISTANCES").iter().flat_map(|v| v.split(',')).enumerate() {
            for (j, view) in [View::Persp, View::Top, View::Front, View::Side].into_iter().enumerate() {
                let cam = Orbit { view, dist: dist.parse().unwrap(), ..Default::default() };
                let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Default::default(), dress: None, sky: None, pose: None });
                save(&g, &t, format!("{out}/{}.bmp", i * 4 + j));
            }
        }
        if std::env::var("LOOM_DISTANCES").is_ok() {
            return;
        }
        for (i, (view, zoom, look, pitch)) in [(View::Persp, 0.8, Look::Lit, 0.32), (View::Persp, 4.0, Look::Lit, 0.32), (View::Persp, 0.05, Look::Lit, 0.5), (View::Persp, 30.0, Look::Lit, 0.6), (View::Front, 0.7, Look::Lit, 0.0), (View::Side, 0.7, Look::Lit, 0.0), (View::Top, 0.7, Look::Lit, 0.0), (View::Persp, 1.0, Look::Uv, 0.0)].into_iter().enumerate() {
            let mut cam = Orbit { view, pitch, ..Default::default() };
            cam.frame(m.center(), m.radius(), size);
            cam.zoom(zoom, m.center().with_y(m.min.y));
            let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), size, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Stage { look, ..Default::default() }, dress: None, sky: None, pose: None });
            save(&g, &t, format!("{out}/{i}.bmp"));
        }
    }

    fn save(g: &Gpu, t: &wgpu::Texture, to: String) {
        let size = (t.width(), t.height());
        // A bitmap from the top down.
        let n = size.0 * size.1 * 4;
        let mut f = b"BM".to_vec();
        for v in [n + 54, 0, 54, 40, size.0, size.1.wrapping_neg(), 1 | 32 << 16, 0, n, 0, 0, 0, 0] {
            f.extend(v.to_le_bytes());
        }
        f.extend(read(g, t).into_iter().flat_map(|p| [p[2], p[1], p[0], 255]));
        std::fs::write(to, f).unwrap();
    }
}

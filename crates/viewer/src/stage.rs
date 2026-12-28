//! What the viewer window shows: a model on an endless grid, with a person beside it.
use crate::camera::Flat;
use crate::gpu::{self, DEPTH, Gpu, SAMPLES, Targets};
use crate::grid;
use crate::man;
use crate::motion::{self, Motion, Stick};
use crate::orbit::{FOV, Orbit, Sight};
use crate::skin::{Dress, EnvU, Extra, Panorama};
use anyhow::{Result, bail};
use clio_media::anim::{Pose, Rig};
use clio_media::model::{Corner, Material, Model};
use clio_viewer::{Look, Paint, Stage, View};
use glam::{Mat4, Vec2, Vec3};
use std::ops::Range;
use std::sync::OnceLock;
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
    uv: wgpu::RenderPipeline,
    /// With mip levels, and blurred less where text lies flat.
    smooth: wgpu::Sampler,
    person: (wgpu::Buffer, u32),
    /// Made when it is needed.
    extra: OnceLock<Extra>,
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
    /// Corners and places of each mesh.
    draws: Vec<(Range<u32>, Range<u32>)>,
    /// The same for each material, which comes first.
    by_material: Vec<(Option<u32>, Range<u32>, Range<u32>)>,
    pub materials: Vec<Material>,
    pub min: Vec3,
    pub max: Vec3,
    /// If it has bones, or anything that moves. `min` and `max` are around its first frame then.
    pub motion: Option<Motion>,
}

impl GpuModel {
    /// Everything goes to where it is at that moment.
    pub fn put(&self, g: &Gpu, p: &Pose) {
        let Some(m) = &self.motion else { return };
        if !m.order.is_empty() {
            let all: Vec<_> = m.order.iter().map(|&i| place(p.parts[i as usize], CLAY, true)).collect();
            g.queue.write_buffer(&self.places, 0, bytemuck::cast_slice(&all));
        }
        m.put(g, p);
    }

    pub fn has_uvs(&self) -> bool {
        self.uvs.is_some()
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn radius(&self) -> f32 {
        ((self.max - self.min).length() * 0.5).max(1e-5)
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
        let (min, max) = pose.map_or((self.min, self.max), motion::around);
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

fn place(m: Mat4, tint: [f32; 3], wire: bool) -> [[f32; 4]; 4] {
    let r = m.transpose();
    [r.x_axis.into(), r.y_axis.into(), r.z_axis.into(), [tint[0], tint[1], tint[2], wire as u32 as f32]]
}

fn color(c: u32) -> [f32; 3] {
    [c >> 16, c >> 8, c].map(|v| (v & 255) as f32 / 255.0)
}

impl Pipes {
    pub fn new(g: &Gpu) -> Self {
        let d = &g.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(include_str!("stage.wgsl").into()) });
        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
        let place = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
        let letter = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32];
        let uv = wgpu::vertex_attr_array![0 => Float32x2];
        let slot = |size: usize, step_mode, attributes| Some(wgpu::VertexBufferLayout { array_stride: size as u64, step_mode, attributes });
        use wgpu::VertexStepMode::{Instance, Vertex};
        let mesh = [slot(size_of::<Corner>(), Vertex, &corner[..]), slot(64, Instance, &place[..])];
        let text = [slot(size_of::<Letter>(), Instance, &letter[..])];
        let end = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32];
        let stick = [slot(size_of::<Stick>(), Instance, &end[..])];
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
        let [mesh, pick, grid, text, stick, uv] = std::thread::scope(|s| {
            [
                ("mesh_vs", "mesh_fs", &mesh[..], g.format, None, Some(true), SAMPLES),
                ("mesh_vs", "pick_fs", &mesh[..], wgpu::TextureFormat::R32Float, None, Some(true), 1),
                ("grid_vs", "grid_fs", &[], g.format, over, Some(false), SAMPLES),
                ("text_vs", "text_fs", &text[..], g.format, over, Some(false), SAMPLES),
                ("stick_vs", "stick_fs", &stick[..], g.format, over, Some(false), SAMPLES),
                ("uv_vs", "uv_fs", &flat[..], g.format, over, None, SAMPLES),
            ].map(|(vs, fs, b, f, over, depth, n)| s.spawn(move || pipe(vs, fs, b, f, over, depth, n))).map(|t| t.join().unwrap())
        });
        Self {
            mesh,
            pick,
            grid,
            text,
            stick,
            uv,
            smooth: d.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            extra: OnceLock::new(),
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
    let (mut all, mut order, mut draws, mut by_material) = (vec![], vec![], vec![], vec![]);
    for (i, mesh) in m.meshes.iter().enumerate().filter(|(_, m)| m.count > 0) {
        let first = all.len() as u32;
        let parts = || m.parts.iter().filter(|p| p.mesh as usize == i);
        all.extend(parts().map(|p| place(p.world, CLAY, true)));
        order.extend(m.parts.iter().enumerate().filter(|p| p.1.mesh as usize == i).map(|p| p.0 as u32));
        draws.push((mesh.first..mesh.first + mesh.count, first..all.len() as u32));
        for g in &mesh.groups {
            let mut at = first;
            // Neighbours with the same material are drawn together.
            let ids: Vec<_> = parts().map(|p| p.materials.get(g.slot as usize).copied()).collect();
            for same in ids.chunk_by(|a, b| a == b) {
                let to = at + same.len() as u32;
                by_material.push((same[0], mesh.first + g.first..mesh.first + g.first + g.count, at..to));
                at = to;
            }
        }
    }
    by_material.sort_by_key(|d: &(Option<u32>, _, _)| d.0);
    let places = if all.is_empty() { g.vertices(&[0; 64]) } else { g.vertices(bytemuck::cast_slice(&all)) };
    let (mut min, mut max) = (m.min, m.max);
    let motion = match rig {
        Some(r) => {
            let f = r.frame((!r.takes.is_empty()).then_some(0), r.takes.first().map_or(0, |t| t.start))?;
            let p = r.pose(&f, &f, 0.0);
            if p.min.is_finite() && p.max.is_finite() {
                (min, max) = motion::around(&p);
            }
            Some(Motion::new(g, r, m.deform.as_ref(), rest.as_ref().unwrap_or(&corners), &corners, order)?)
        }
        None => None,
    };
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("GPU のメモリが足りません: {e}");
    }
    Ok(GpuModel { corners, uvs, places, draws, by_material, materials: m.materials.clone(), min, max, motion })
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

fn look_u(s: &Sight, cam: &Orbit, st: &Stage, size: (u32, u32)) -> LookU {
    let ink = color(st.ink);
    LookU {
        clip: s.clip.to_cols_array_2d(),
        origin: s.origin.extend(0.0).into(),
        back: cam.axes()[2].extend(cam.flat() as u32 as f32).into(),
        ink: [ink[0], ink[1], ink[2], 1.0],
        wire: [(st.look == Look::Wire) as u32 as f32, size.0 as f32, size.1 as f32, 0.0],
        light: plain_light(st),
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

    fn model(&self, pass: &mut wgpu::RenderPass, m: &GpuModel) {
        pass.set_vertex_buffer(0, m.corners.slice(..));
        pass.set_vertex_buffer(1, m.places.slice(..));
        for (c, p) in &m.draws {
            pass.draw(c.clone(), p.clone());
        }
    }

    pub fn draw(&self, g: &Gpu, view: &wgpu::TextureView, size: (u32, u32), targets: &mut Option<Targets>, s: &Scene) {
        let t = g.targets(size, targets);
        let mut enc = g.device.create_command_encoder(&Default::default());
        let bg = color(s.stage.ground);
        if s.stage.look == Look::Uv {
            g.draw_uv(&mut enc, view, size, t, s.uv, bg, &self.uv, s.model.uvs.as_ref().map(|b| (&s.model.corners, b)), s.model.draws.iter().map(|d| d.0.clone()));
            g.queue.submit([enc.finish()]);
            return;
        }
        let m = s.model;
        let reach = m.reach(s.cam.target, s.cam.view, s.pose);
        let sight = s.cam.sight(size, reach);
        let bind = |p: &wgpu::RenderPipeline, entries: &[wgpu::BindGroupEntry]| g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries });
        let look = g.uniform(bytemuck::bytes_of(&look_u(&sight, &s.cam, s.stage, size)));
        let whole = |binding, b| wgpu::BindGroupEntry { binding, resource: wgpu::Buffer::as_entire_binding(b) };
        let mesh = bind(&self.mesh, &[whole(0, &look)]);
        let (gu, push) = grid_u(&s.cam, size, m.radius(), reach);
        // A panorama lights where that helps to see the shape: not between lines, or colours that are only signs.
        let lit = s.sky.is_some() && s.stage.look == Look::Lit && s.stage.paint != Paint::Slots;
        let rich = s.dress.filter(|_| lit || s.stage.paint != Paint::Clay);
        let around = (rich.is_some() || s.sky.is_some()).then(|| {
            let [r, u, b] = s.cam.axes();
            let half = (FOV * 0.5).tan();
            // Behind a flat view, too, it is seen as by an eye: one direction alone would be one colour.
            let env = EnvU { right: (r * half * size.0 as f32 / size.1.max(1) as f32).extend(0.0).into(), up: (u * half).extend(0.0).into(), back: b.extend(0.0).into(), more: [s.stage.light.turn / 360.0, s.stage.light.ev.exp2(), lit as u32 as f32, 0.0] };
            let x = self.extra(g);
            (x, rich.map(|d| (d, x.around(g, &x.mat, Some(&look), &env, s.sky))), s.sky.filter(|_| s.stage.light.back).map(|p| x.around(g, &x.sky, None, &env, Some(p))))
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
        let sticks_b = (!sticks.is_empty()).then(|| (g.buffer(bytemuck::cast_slice(&sticks), wgpu::BufferUsages::VERTEX), bind(&self.stick, &[whole(0, &look)])));
        let numbers_b = (!numbers.is_empty()).then(|| g.buffer(bytemuck::cast_slice(&numbers), wgpu::BufferUsages::VERTEX));
        {
            let mut pass = gpu::begin(&mut enc, &t.msaa, Some(view), Some((&t.depth, 0.0)), bg);
            if let Some((x, _, Some(sky))) = &around {
                pass.set_pipeline(&x.sky);
                pass.set_bind_group(0, sky, &[]);
                pass.draw(0..3, 0..1);
            }
            if let Some((x, Some((dress, env)), _)) = &around {
                pass.set_pipeline(&x.mat);
                pass.set_bind_group(0, env, &[]);
                // Without UVs there are no pictures either, and it does not matter what is read there.
                pass.set_vertex_buffer(2, m.uvs.as_ref().unwrap_or(&m.corners).slice(..));
                if s.stage.paint == Paint::Clay {
                    pass.set_bind_group(1, dress.of(None), &[]);
                    self.model(&mut pass, m);
                } else {
                    pass.set_vertex_buffer(0, m.corners.slice(..));
                    pass.set_vertex_buffer(1, m.places.slice(..));
                    for same in m.by_material.chunk_by(|a, b| a.0 == b.0) {
                        pass.set_bind_group(1, dress.of(same[0].0), &[]);
                        for d in same {
                            pass.draw(d.1.clone(), d.2.clone());
                        }
                    }
                }
                pass.set_bind_group(1, dress.of(None), &[]);
                pass.set_vertex_buffer(2, self.person.0.slice(..));
            } else {
                pass.set_pipeline(&self.mesh);
                pass.set_bind_group(0, &mesh, &[]);
                self.model(&mut pass, m);
            }
            if let Some(p) = &person {
                pass.set_vertex_buffer(0, self.person.0.slice(..));
                pass.set_vertex_buffer(1, p.slice(..));
                pass.draw(0..self.person.1, 0..1);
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
        let look = g.uniform(bytemuck::bytes_of(&look_u(&sight, &s.cam, s.stage, size)));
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
            self.model(&mut pass, s.model);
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
    use crate::gpu::tests::read;

    const SIZE: (u32, u32) = (640, 400);

    fn cube(dir: &std::path::Path, at: Vec3, half: f32) -> Model {
        let mut s = String::new();
        for i in 0..8 {
            let p = at + Vec3::new((i & 1) as f32 * 2.0 - 1.0, (i >> 1 & 1) as f32 * 2.0 - 1.0, (i >> 2) as f32 * 2.0 - 1.0) * half;
            s += &format!("v {} {} {}\n", p.x, p.y, p.z);
        }
        s += "f 1 3 4 2\nf 5 6 8 7\nf 1 2 6 5\nf 3 7 8 4\nf 1 5 7 3\nf 2 4 8 6\n";
        let p = dir.join("c.obj");
        std::fs::write(&p, s).unwrap();
        clio_media::model::load(&p).unwrap()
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
        let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), &[], Paint::Clay);
        let shot = |yaw: f32, turn: f32, ev: f32, back: bool| {
            let stage = Stage { grid: false, person: false, light: clio_viewer::Light { image: Some(f.clone()), turn, ev, back }, ..Default::default() };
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
        let model = clio_media::model::load(&p).unwrap();
        let m = upload(&g, &model, None).unwrap();
        let skin = || vec![Some(std::sync::Arc::new(crate::skin::load(&g, &d.path().join("a.png")).unwrap()))];
        let shot = |paint: Paint, skins: &[Option<std::sync::Arc<crate::skin::Skin>>]| {
            let stage = Stage { grid: false, person: false, paint, view: View::Front, ..Default::default() };
            let mut cam = Orbit { view: View::Front, ..Default::default() };
            cam.frame(m.center(), m.radius(), SIZE);
            let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), skins, paint);
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky: None, pose: None });
            let p = read(&g, &t);
            // Left and right half of the first quad above, its right half below, and the second.
            [(180, 150), (290, 150), (290, 250), (420, 200)].map(|(x, y)| { let c = p[y * 640 + x]; [c[0], c[1], c[2]] })
        };
        let v = shot(Paint::Materials, &skin());
        assert!(v[0] == [0x13; 3] && v[1][0] > 150 && v[1][1] < 10 && v[2][1] > 150 && v[2][0] < 10 && v[3][2] > 150 && v[3][0] < 10, "{v:?}");
        // Until the picture is there, or if it never comes: grey, and nothing is cut.
        let v = shot(Paint::Materials, &[None]);
        assert!(v[0] == v[1] && v[0][0].abs_diff(v[0][2]) < 16 && v[0][0] > 100 && v[3][2] > 150, "{v:?}");
        let v = shot(Paint::Slots, &[]);
        assert!(v[0] == v[1] && v[1] == v[2] && (0..3).any(|i| v[2][i].abs_diff(v[3][i]) > 60), "{v:?}");
        assert_eq!(v, shot(Paint::Slots, &skin()));
        // Without a paint it is what it always was.
        let c = shot(Paint::Clay, &skin());
        assert!(c[0] == c[3] && c[0][0] > 100);
    }

    fn moving(g: &Gpu, p: &std::path::Path) -> (Model, GpuModel) {
        let mut m = clio_media::model::load(p).unwrap();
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

    /// `CLIO_MOVES`: a model, frames with commas between them, and a folder for pictures of it, with | between them.
    #[test]
    #[ignore]
    fn moved() {
        let v = std::env::var("CLIO_MOVES").unwrap();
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
            let stage = Stage { bones: i % 2 == 1, look: if i % 3 == 2 { Look::Wire } else { Look::Lit }, ..Default::default() };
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

    /// `CLIO_SKINS`: a model, a folder in which to look for its pictures by name, a panorama, and a folder for pictures of it, with | between them.
    #[test]
    #[ignore]
    fn painted() {
        let v = std::env::var("CLIO_SKINS").unwrap();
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
        let model = clio_media::model::load(file.as_ref()).unwrap();
        let t = std::time::Instant::now();
        let skins: Vec<_> = model.textures.iter().map(|n| {
            let name = n.abs.rsplit(['/', '\\']).next().unwrap().to_lowercase();
            let p = all.iter().find(|p| p.file_name().unwrap().to_string_lossy().to_lowercase() == name)?;
            Some(std::sync::Arc::new(crate::skin::load(&g, p).unwrap()))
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
        for (i, (paint, look, light, turn)) in [(Paint::Clay, Look::Lit, false, 0.0), (Paint::Materials, Look::Lit, false, 0.0), (Paint::Slots, Look::Lit, false, 0.0), (Paint::Materials, Look::Wire, false, 0.0), (Paint::Clay, Look::Lit, true, 0.0), (Paint::Materials, Look::Lit, true, 0.0), (Paint::Materials, Look::Lit, true, 120.0), (Paint::Slots, Look::Lit, true, 0.0)].into_iter().enumerate() {
            let mut cam = Orbit::default();
            cam.frame(m.center(), m.radius(), size);
            cam.zoom(1.3, m.center());
            let stage = Stage { paint, look, light: clio_viewer::Light { image: light.then(|| pano.into()), turn, ev: 0.0, back: true }, ..Default::default() };
            let dress = pipes.extra(&g).dress(&g, &m.materials, m.has_uvs(), &skins, paint);
            let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let (mut targets, mut v) = (None, vec![]);
            for _ in 0..40 {
                let at = std::time::Instant::now();
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage, dress: Some(&dress), sky: light.then_some(&sky), pose: None });
                g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                v.push(at.elapsed().as_secs_f32() * 1000.0);
            }
            v.sort_by(f32::total_cmp);
            println!("{paint:?} {look:?} panorama {light}: {:.2} ms", v[20]);
            save(&g, &t, format!("{out}/{i}.bmp"));
        }
    }

    /// `CLIO_TIMES`: models, with | between them. Times to read, to hand over and to draw one picture.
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
        for file in std::env::var("CLIO_TIMES").unwrap().split('|') {
            let t = std::time::Instant::now();
            let m = clio_media::model::load(file.as_ref()).unwrap();
            let (n, read_ms) = (m.triangles, t.elapsed().as_millis());
            let m = upload(&g, &m, None).unwrap();
            let all_ms = t.elapsed().as_millis();
            let size = (1920, 1080);
            let to = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
            let mut line = format!("{} {n} triangles: read {read_ms} ms, on the GPU after {all_ms} ms; one picture", file.rsplit(['/', '\\']).next().unwrap());
            let mut targets = None;
            for look in [Look::Lit, Look::Wire, Look::Uv] {
                let stage = Stage { look, ..Default::default() };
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
                line += &format!(" {look:?} {:.1} (worst {:.1})", v[15], v[29]);
            }
            println!("{line}");
        }
    }

    /// `CLIO_SHOTS`: a model, and the folder for pictures of it. `CLIO_DISTANCES`: 0.5,2 for the grid from there in each view instead.
    #[test]
    #[ignore]
    fn pictures() {
        let v = std::env::var("CLIO_SHOTS").unwrap();
        let (file, out) = v.split_once('|').unwrap();
        let g = Gpu::new().unwrap();
        let (pipes, letters) = (Pipes::new(&g), Letters::new(&g, "Inter"));
        let m = upload(&g, &clio_media::model::load(file.as_ref()).unwrap(), None).unwrap();
        let size = (1280, 800);
        for (i, dist) in std::env::var("CLIO_DISTANCES").iter().flat_map(|v| v.split(',')).enumerate() {
            for (j, view) in [View::Persp, View::Top, View::Front, View::Side].into_iter().enumerate() {
                let cam = Orbit { view, dist: dist.parse().unwrap(), ..Default::default() };
                let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Default::default(), dress: None, sky: None, pose: None });
                save(&g, &t, format!("{out}/{}.bmp", i * 4 + j));
            }
        }
        if std::env::var("CLIO_DISTANCES").is_ok() {
            return;
        }
        for (i, (view, zoom, look, pitch)) in [(View::Persp, 0.8, Look::Lit, 0.32), (View::Persp, 4.0, Look::Wire, 0.32), (View::Persp, 0.05, Look::Lit, 0.5), (View::Persp, 30.0, Look::Lit, 0.6), (View::Front, 0.7, Look::Lit, 0.0), (View::Side, 0.7, Look::Lit, 0.0), (View::Top, 0.7, Look::Lit, 0.0), (View::Persp, 1.0, Look::Uv, 0.0)].into_iter().enumerate() {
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

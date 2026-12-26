//! What the viewer window shows: a model on an endless grid, with a person beside it.
use crate::camera::Flat;
use crate::gpu::{self, DEPTH, Gpu, SAMPLES, Targets};
use crate::grid;
use crate::man;
use crate::orbit::{Orbit, Sight};
use anyhow::{Result, bail};
use clio_media::model::{Corner, Model};
use clio_viewer::{Look, Stage, View};
use glam::{Mat4, Vec2, Vec3};
use std::ops::Range;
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
    uv: wgpu::RenderPipeline,
    /// With mip levels, and blurred less where text lies flat.
    smooth: wgpu::Sampler,
    person: (wgpu::Buffer, u32),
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
    corners: wgpu::Buffer,
    uvs: Option<wgpu::Buffer>,
    places: wgpu::Buffer,
    /// Corners and places of each mesh.
    draws: Vec<(Range<u32>, Range<u32>)>,
    pub min: Vec3,
    pub max: Vec3,
}

impl GpuModel {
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
    fn reach(&self, from: Vec3, view: View) -> f32 {
        let p = self.person(view);
        ((self.center() - from).length() + self.radius()).max((p - from).length() + man::HEIGHT) * 1.02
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
        let [mesh, pick, grid, text, uv] = std::thread::scope(|s| {
            [
                ("mesh_vs", "mesh_fs", &mesh[..], g.format, None, Some(true), SAMPLES),
                ("mesh_vs", "pick_fs", &mesh[..], wgpu::TextureFormat::R32Float, None, Some(true), 1),
                ("grid_vs", "grid_fs", &[], g.format, over, Some(false), SAMPLES),
                ("text_vs", "text_fs", &text[..], g.format, over, Some(false), SAMPLES),
                ("uv_vs", "uv_fs", &flat[..], g.format, over, None, SAMPLES),
            ].map(|(vs, fs, b, f, over, depth, n)| s.spawn(move || pipe(vs, fs, b, f, over, depth, n))).map(|t| t.join().unwrap())
        });
        Self {
            mesh,
            pick,
            grid,
            text,
            uv,
            smooth: d.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            person: (d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&v), usage: wgpu::BufferUsages::VERTEX }), v.len() as u32),
        }
    }
}

pub fn upload(g: &Gpu, m: &Model) -> Result<GpuModel> {
    let bytes = size_of_val(&m.corners[..]) as u64;
    if bytes > g.device.limits().max_buffer_size {
        bail!("三角形が多すぎます ({})", m.triangles);
    }
    let scope = g.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let corners = g.vertices(bytemuck::cast_slice(&m.corners));
    let uvs = (!m.uvs.is_empty()).then(|| g.vertices(bytemuck::cast_slice(&m.uvs)));
    let (mut all, mut draws) = (vec![], vec![]);
    for (i, mesh) in m.meshes.iter().enumerate().filter(|(_, m)| m.count > 0) {
        let first = all.len() as u32;
        all.extend(m.parts.iter().filter(|p| p.mesh as usize == i).map(|p| place(p.world, CLAY, true)));
        draws.push((mesh.first..mesh.first + mesh.count, first..all.len() as u32));
    }
    let places = g.vertices(bytemuck::cast_slice(&all));
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("GPU のメモリが足りません: {e}");
    }
    Ok(GpuModel { corners, uvs, places, draws, min: m.min, max: m.max })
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
}

fn look_u(s: &Sight, cam: &Orbit, st: &Stage) -> LookU {
    let ink = color(st.ink);
    LookU {
        clip: s.clip.to_cols_array_2d(),
        origin: s.origin.extend(0.0).into(),
        back: cam.axes()[2].extend(cam.flat() as u32 as f32).into(),
        ink: [ink[0], ink[1], ink[2], 1.0],
        wire: [(st.look == Look::Wire) as u32 as f32, 0.0, 0.0, 0.0],
    }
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
        let reach = m.reach(s.cam.target, s.cam.view);
        let sight = s.cam.sight(size, reach);
        let bind = |p: &wgpu::RenderPipeline, entries: &[wgpu::BindGroupEntry]| g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries });
        let look = g.uniform(bytemuck::bytes_of(&look_u(&sight, &s.cam, s.stage)));
        let whole = |binding, b| wgpu::BindGroupEntry { binding, resource: wgpu::Buffer::as_entire_binding(b) };
        let mesh = bind(&self.mesh, &[whole(0, &look)]);
        let (gu, push) = grid_u(&s.cam, size, m.radius(), reach);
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
        let numbers_b = (!numbers.is_empty()).then(|| g.buffer(bytemuck::cast_slice(&numbers), wgpu::BufferUsages::VERTEX));
        {
            let mut pass = gpu::begin(&mut enc, &t.msaa, Some(view), Some((&t.depth, 0.0)), bg);
            pass.set_pipeline(&self.mesh);
            pass.set_bind_group(0, &mesh, &[]);
            self.model(&mut pass, m);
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
        }
        g.queue.submit([enc.finish()]);
    }

    /// The place on the model under a pixel.
    pub fn pick(&self, g: &Gpu, size: (u32, u32), s: &Scene, at: Vec2) -> Option<Vec3> {
        let mut sight = s.cam.sight(size, s.model.reach(s.cam.target, s.cam.view));
        let real = sight;
        // That pixel alone fills the picture.
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (x, y) = (at.x / w * 2.0 - 1.0, 1.0 - at.y / h * 2.0);
        let one = Mat4::from_cols(glam::vec4(w, 0., 0., 0.), glam::vec4(0., h, 0., 0.), glam::vec4(0., 0., 1., 0.), glam::vec4(-x * w, -y * h, 0., 1.));
        sight.clip = one * sight.clip;
        let look = g.uniform(bytemuck::bytes_of(&look_u(&sight, &s.cam, s.stage)));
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
        let m = upload(&g, &cube(d.path(), Vec3::new(0.0, 0.5, 0.0), 0.5)).unwrap();
        let shot = |cam: Orbit, stage: &Stage| {
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage });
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
            let scene = |cam| Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &bare };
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
            let m = upload(&g, &cube(d.path(), Vec3::new(0.0, half, 0.0), half)).unwrap();
            let mut cam = Orbit::default();
            cam.frame(m.center(), m.radius(), SIZE);
            let shot = |stage: &Stage| {
                let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
                pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage });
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
        let m = upload(&g, &cube(d.path(), Vec3::ZERO, 0.001)).unwrap();
        let shot = |view, dist| {
            let t = g.texture(SIZE, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let cam = Orbit { view, dist, yaw: 0.6, pitch: 0.35, ..Default::default() };
            pipes.draw(&g, &t.create_view(&Default::default()), SIZE, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Stage { person: false, ..Default::default() } });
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
        let m = upload(&g, &cube(dir.path(), Vec3::ZERO, 0.001)).unwrap();
        let to = g.texture((1920, 1080), g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        for dist in [0.3, 1.5, 7.0, 90.0] {
            let (mut v, mut targets, mut cam) = (vec![], None, Orbit { dist, ..Default::default() });
            for _ in 0..300 {
                let t = std::time::Instant::now();
                cam.rotate(Vec2::new(3.0, 0.0));
                let stage = Stage { person: false, ..Default::default() };
                pipes.draw(&g, &to.create_view(&Default::default()), (1920, 1080), &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage });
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
            let m = upload(&g, &m).unwrap();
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
                    pipes.draw(&g, &to.create_view(&Default::default()), size, &mut targets, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &stage });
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
        let m = upload(&g, &clio_media::model::load(file.as_ref()).unwrap()).unwrap();
        let size = (1280, 800);
        for (i, dist) in std::env::var("CLIO_DISTANCES").iter().flat_map(|v| v.split(',')).enumerate() {
            for (j, view) in [View::Persp, View::Top, View::Front, View::Side].into_iter().enumerate() {
                let cam = Orbit { view, dist: dist.parse().unwrap(), ..Default::default() };
                let t = g.texture(size, g.format, 1, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
                pipes.draw(&g, &t.create_view(&Default::default()), size, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Default::default() });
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
            pipes.draw(&g, &t.create_view(&Default::default()), size, &mut None, &Scene { model: &m, letters: &letters, cam, uv: Default::default(), stage: &Stage { look, ..Default::default() } });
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

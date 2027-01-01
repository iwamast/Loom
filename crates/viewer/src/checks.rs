//! What helps to look a shape over: colours of vertices, lines along the normals, and the shapes that only stop things.
//! Made when it is first asked for, so that a window without it costs nothing more.
use crate::gpu::{DEPTH, Gpu, SAMPLES};
use crate::stage::{GpuModel, place};
use loom_media::anim::Pose;
use loom_viewer::Stage;

pub struct Checks {
    pub color: wgpu::RenderPipeline,
    solid: [wgpu::RenderPipeline; 2],
    normal: wgpu::RenderPipeline,
}

const FINE: [f32; 3] = [0.30, 0.85, 0.42];
const MARKED: [f32; 3] = [1.0, 0.80, 0.16];
/// Normals are never longer than this share of the model.
const LONGEST: f32 = 0.03;

impl Checks {
    pub fn new(g: &Gpu) -> Self {
        let d = &g.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../../media/src/lines.wgsl"), include_str!("stage.wgsl"), include_str!("checks.wgsl")).into()) });
        #[cfg(test)]
        if let Some(m) = pollster::block_on(shader.get_compilation_info()).messages.first() {
            panic!("{m:?}");
        }
        use wgpu::VertexStepMode::{Instance, Vertex};
        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32];
        let at = wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];
        let color = wgpu::vertex_attr_array![6 => Unorm8x4];
        let slot = |array_stride, step_mode, attributes| Some(wgpu::VertexBufferLayout { array_stride, step_mode, attributes });
        let mesh = [slot(16, Vertex, &corner[..]), slot(64, Instance, &at[..]), slot(4, Vertex, &color[..])];
        // A line for each corner, all of one part at a time.
        let line = [slot(16, Instance, &corner[..]), slot(0, Instance, &at[..])];
        let over = Some(wgpu::BlendState::ALPHA_BLENDING);
        let pipe = &|vs, fs, buffers: &[_], topology, blend, write, compare| d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
            primitive: wgpu::PrimitiveState { topology, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: Some(write), depth_compare: Some(compare), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: g.format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        use wgpu::CompareFunction::{Greater, LessEqual};
        use wgpu::PrimitiveTopology::{LineList, TriangleList};
        let [color, front, behind, normal] = std::thread::scope(|s| {
            [
                ("color_vs", "color_fs", &mesh[..], TriangleList, None, true, Greater),
                ("solid_vs", "solid_fs", &mesh[..2], TriangleList, over, false, Greater),
                ("solid_vs", "solid_behind_fs", &mesh[..2], TriangleList, over, false, LessEqual),
                // Those of neighbours at the same place count once.
                ("normal_vs", "normal_fs", &line[..], LineList, over, true, Greater),
            ].map(|(vs, fs, b, t, over, w, c)| s.spawn(move || pipe(vs, fs, b, t, over, w, c))).map(|t| t.join().unwrap())
        });
        Self { color, solid: [front, behind], normal }
    }
}

/// What is needed for one picture. Parts with their places in the buffer.
pub struct Looked<'a> {
    x: &'a Checks,
    lines: Vec<usize>,
    solid: Vec<usize>,
    places: Option<wgpu::Buffer>,
    look: [Option<wgpu::BindGroup>; 3],
}

impl<'a> Looked<'a> {
    pub fn new(x: &'a Checks, g: &Gpu, m: &GpuModel, pose: Option<&Pose>, st: &Stage, look: &wgpu::Buffer) -> Self {
        let pick = |on: bool, f: &dyn Fn(usize) -> bool| (0..m.parts.len()).filter(|&i| on && !m.parts[i].corners.is_empty() && f(i)).collect::<Vec<_>>();
        let lines = pick(st.normals, &|i| m.parts[i].seen(st.lod));
        let solid = pick(st.solids, &|i| m.parts[i].solid);
        let marks = m.marks.lock().unwrap();
        // The marks count only solids.
        let nth = |i: usize| m.parts[..i].iter().filter(|p| p.solid).count();
        let all: Vec<_> = lines.iter().map(|&i| {
            let s = m.parts[i].spacing();
            place(m.place(i, pose), [(s * 0.8).clamp(m.radius() * LONGEST * 0.05, m.radius() * LONGEST), s, 0.0], true)
        }).chain(solid.iter().map(|&i| place(m.place(i, pose), if marks.get(nth(i)) == Some(&true) { MARKED } else { FINE }, true))).collect();
        let places = (!all.is_empty()).then(|| g.buffer(bytemuck::cast_slice(&all), wgpu::BufferUsages::VERTEX));
        let bind = |on: bool, p: &wgpu::RenderPipeline| on.then(|| g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: look.as_entire_binding() }] }));
        let look = [bind(!lines.is_empty(), &x.normal), bind(!solid.is_empty(), &x.solid[0]), bind(!solid.is_empty(), &x.solid[1])];
        Self { x, lines, solid, places, look }
    }

    pub fn normals(&self, pass: &mut wgpu::RenderPass, m: &GpuModel) {
        let (Some(p), Some(look)) = (&self.places, &self.look[0]) else { return };
        pass.set_pipeline(&self.x.normal);
        pass.set_bind_group(0, look, &[]);
        pass.set_vertex_buffer(0, m.corners.slice(..));
        for (n, &i) in self.lines.iter().enumerate() {
            pass.set_vertex_buffer(1, p.slice(n as u64 * 64..(n as u64 + 1) * 64));
            pass.draw(0..2, m.parts[i].corners.clone());
        }
    }

    pub fn solids(&self, pass: &mut wgpu::RenderPass, m: &GpuModel) {
        let Some(p) = &self.places else { return };
        for (pipe, look) in self.x.solid.iter().zip(&self.look[1..]).rev() {
            let Some(look) = look else { continue };
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, look, &[]);
            pass.set_vertex_buffer(0, m.corners.slice(..));
            pass.set_vertex_buffer(1, p.slice(..));
            for (n, &i) in self.solid.iter().enumerate() {
                let n = (self.lines.len() + n) as u32;
                pass.draw(m.parts[i].corners.clone(), n..n + 1);
            }
        }
    }
}

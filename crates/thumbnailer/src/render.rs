//! Offscreen mesh rendering for thumbnails.
use crate::dress::{Picture, Worn};
use loom_media::geo::Dot;
use loom_media::mesh::{MeshData, Vertex};
use anyhow::{Result, anyhow};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

const SAMPLES: u32 = 4;
/// Bytes of a large model that go to the GPU together.
const AT_ONCE: u64 = 512 << 20;
/// Above so many triangles, the picture is drawn larger and made smaller.
const DENSE: usize = 1_000_000;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    /// With materials: another group of bindings, and UVs.
    worn: wgpu::RenderPipeline,
    curve: wgpu::RenderPipeline,
    dot: wgpu::RenderPipeline,
    smooth: wgpu::Sampler,
    white: wgpu::TextureView,
}

/// Without a colour of its own; the same as in the shader for models without materials.
const GREY: [f32; 3] = [0.62, 0.60, 0.57];

fn linear(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// One picture and its smaller versions.
fn upload(device: &wgpu::Device, queue: &wgpu::Queue, levels: &[image::RgbaImage]) -> wgpu::TextureView {
    let size = |i: &image::RgbaImage| wgpu::Extent3d { width: i.width(), height: i.height(), depth_or_array_layers: 1 };
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: size(&levels[0]),
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (l, i) in levels.iter().enumerate() {
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(i.width() * 4), rows_per_image: None };
        queue.write_texture(wgpu::TexelCopyTextureInfo { mip_level: l as u32, ..t.as_image_copy() }, i, layout, size(i));
    }
    t.create_view(&Default::default())
}

fn camera(m: &MeshData) -> (Mat4, Vec3) {
    let center = (m.min + m.max) * 0.5;
    // A single point far from the origin needs room as well.
    let radius = ((m.max - m.min).length() * 0.5).max(center.length() * 1e-5).max(1e-6);
    let (yaw, pitch, fov) = (0.7f32, 0.4f32, 35f32.to_radians());
    let dir = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let dist = radius / (fov * 0.5).sin();
    let eye = center + dir * dist;
    let proj = Mat4::perspective_rh(fov, 1.0, dist - radius * 1.1, dist + radius * 1.1);
    (proj * Mat4::look_at_rh(eye, center, Vec3::Y), eye)
}

impl Gpu {
    pub fn new() -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let limits = wgpu::Limits { max_buffer_size: adapter.limits().max_buffer_size, ..Default::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("../../media/src/lines.wgsl"), include_str!("shader.wgsl")).into()),
        });
        // `over`: lines on what is there already, and whether they hide each other.
        let pipeline = |vs, fs, buffers: &[Option<wgpu::VertexBufferLayout>], over: Option<bool>| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(over != Some(false)),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: COLOR, blend: over.map(|_| wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let corner = Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        });
        let uv = Some(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![2 => Float32x2] });
        let ends = Some(wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3] });
        let dot = Some(wgpu::VertexBufferLayout { array_stride: size_of::<Dot>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4] });
        let (plain, worn, curve, dot) = (pipeline("vs", "fs", &[corner.clone()], None), pipeline("worn_vs", "worn_fs", &[corner, uv], None), pipeline("curve_vs", "stick_fs", &[ends], Some(false)), pipeline("dot_vs", "stick_fs", &[dot], Some(true)));
        let smooth = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });
        let white = upload(&device, &queue, &[image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]))]);
        Ok(Self { device, queue, pipeline: plain, worn, curve, dot, smooth, white })
    }

    fn coat(&self, w: &Worn, seen: &mut Vec<(*const Picture, wgpu::TextureView)>) -> wgpu::BindGroup {
        // Several materials often have the same picture, and most cut themselves.
        let mut view = |p: &Option<std::sync::Arc<Picture>>| match p {
            None => self.white.clone(),
            Some(p) => {
                let at = std::sync::Arc::as_ptr(p);
                if let Some(v) = seen.iter().find(|s| s.0 == at) {
                    return v.1.clone();
                }
                let v = upload(&self.device, &self.queue, &p.levels);
                seen.push((at, v.clone()));
                v
            }
        };
        let (base, cut) = (view(&w.base), view(&w.cut));
        let c = w.color.map_or(GREY, |c| c.map(linear));
        let by = w.cut.as_ref().map_or(0.0, |c| if c.holes { 1.0 } else { 2.0 });
        let u = [c[0], c[1], c[2], 1.0, w.base.is_some() as u32 as f32, by, 0.0, 0.0];
        let u = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&u), usage: wgpu::BufferUsages::UNIFORM });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.worn.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.smooth) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&base) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&cut) },
            ],
        })
    }

    /// Square RGB8 image, `size` pixels a side. `worn`: one for each material of the model, or nothing.
    pub fn render(&self, m: &MeshData, worn: &[Worn], size: u32) -> Result<Vec<u8>> {
        // Many triangles in one pixel would leave grains.
        let by = if m.verts.len() / 3 > DENSE { 4 } else { 1 };
        Ok(shrink(self.render_in(m, worn, size * by, AT_ONCE)?, size as usize, by as usize))
    }

    fn render_in(&self, m: &MeshData, worn: &[Worn], size: u32, at_once: u64) -> Result<Vec<u8>> {
        let usage = wgpu::BufferUsages::VERTEX;
        // So many corners are on the GPU at a time.
        let step = ((self.device.limits().max_buffer_size.min(at_once) as usize / size_of::<Vertex>()) / 3 * 3).max(3);
        let (mvp, eye) = camera(m);
        let mut u = [0f32; 24];
        u[..16].copy_from_slice(&mvp.to_cols_array());
        u[16..19].copy_from_slice(&eye.to_array());
        u[19] = size as f32;
        let [half, fade] = m.dots.look();
        u[20..].copy_from_slice(&[half * size as f32 / 256.0, fade, eye.distance((m.min + m.max) * 0.5), ((m.max - m.min).length() * 0.5).max(1e-6)]);
        let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&u),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bare = worn.iter().all(|w| w.color.is_none() && w.base.is_none() && w.cut.is_none());
        let pipeline = if bare { &self.pipeline } else { &self.worn };
        let bind = |p: &wgpu::RenderPipeline| self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &p.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let coats = (!bare).then(|| {
            let mut uv: Vec<[f32; 2]> = m.uvs.iter().map(|v| if v[0].is_finite() && v[1].is_finite() { *v } else { [0.0; 2] }).collect();
            uv.resize(m.verts.len(), [0.0; 2]);
            let mut seen = vec![];
            let groups: Vec<_> = m.dress.groups.iter().map(|(i, r)| (self.coat(i.and_then(|i| worn.get(i as usize)).unwrap_or(&Worn::default()), &mut seen), r.clone())).collect();
            (uv, groups)
        });
        let extent = wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 };
        let texture = |format, sample_count, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: extent,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let att = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let target = texture(COLOR, 1, att | wgpu::TextureUsages::COPY_SRC);
        let (tv, mv, dv) = (
            target.create_view(&Default::default()),
            texture(COLOR, SAMPLES, att).create_view(&Default::default()),
            texture(DEPTH, SAMPLES, att).create_view(&Default::default()),
        );
        let last = m.verts.len().div_ceil(step).max(1) - 1;
        for n in 0..=last {
            let (from, to) = (n * step, ((n + 1) * step).min(m.verts.len()));
            let verts = &m.verts[from..to];
            let mut enc = self.device.create_command_encoder(&Default::default());
            let vbuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(verts), usage });
            let lines: Vec<_> = m.lines.chunks((step * size_of::<Vertex>() / 24).max(1)).filter(|_| n == last)
                .map(|l| (self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(l), usage }), l.len() as u32)).collect();
            let dots: Vec<_> = m.dots.all.chunks((step * size_of::<Vertex>() / size_of::<Dot>()).max(1)).filter(|_| n == last)
                .map(|l| (self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(l), usage }), l.len() as u32)).collect();
            let uvs = coats.as_ref().map(|c| self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&c.0[from..to]), usage }));
            let store = if n == last { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &mv,
                    depth_slice: None,
                    resolve_target: (n == last).then_some(&tv),
                    ops: wgpu::Operations {
                        load: if n == 0 { wgpu::LoadOp::Clear(wgpu::Color { r: 0.02, g: 0.02, b: 0.02, a: 1.0 }) } else { wgpu::LoadOp::Load },
                        store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &dv,
                    depth_ops: Some(wgpu::Operations { load: if n == 0 { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load }, store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind(pipeline), &[]);
            if !verts.is_empty() {
                pass.set_vertex_buffer(0, vbuf.slice(..));
            }
            match &coats {
                _ if verts.is_empty() => {}
                None => pass.draw(0..verts.len() as u32, 0..1),
                Some((_, groups)) => {
                    pass.set_vertex_buffer(1, uvs.as_ref().unwrap().slice(..));
                    for (b, r) in groups {
                        let r = (r.start as usize).clamp(from, to)..(r.end as usize).clamp(from, to);
                        if r.is_empty() {
                            continue;
                        }
                        pass.set_bind_group(1, b, &[]);
                        pass.draw((r.start - from) as u32..(r.end - from) as u32, 0..1);
                    }
                }
            }
            for (pipe, all) in [(&self.dot, &dots), (&self.curve, &lines)].into_iter().filter(|p| !p.1.is_empty()) {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &bind(pipe), &[]);
                for (b, n) in all {
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, 0..*n);
                }
            }
            drop(pass);
            self.queue.submit([enc.finish()]);
            if n < last {
                // Only then the next ones have the room of these.
                self.device.poll(wgpu::PollType::wait_indefinitely())?;
            }
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        let row = (size * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * size) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
        enc.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout }, extent);
        self.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let data = buf.get_mapped_range(..).map_err(|e| anyhow!("{e:?}"))?;
        let mut rgb = Vec::with_capacity((size * size * 3) as usize);
        for r in data.chunks(row as usize) {
            rgb.extend(r[..size as usize * 4].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
        }
        Ok(rgb)
    }
}

/// The mean of `by` x `by` pixels for each one, as light. `rgb` is a square of `size * by` pixels a side.
fn shrink(rgb: Vec<u8>, size: usize, by: usize) -> Vec<u8> {
    if by == 1 {
        return rgb;
    }
    let light: Vec<f32> = (0..=255).map(linear).collect();
    let mut out = Vec::with_capacity(size * size * 3);
    for y in 0..size {
        for x in 0..size {
            for c in 0..3 {
                let sum: f32 = (0..by * by).map(|i| light[rgb[((y * by + i / by) * size * by + x * by + i % by) * 3 + c] as usize]).sum();
                let v = sum / (by * by) as f32;
                let v = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
                out.push((v * 255.0).round() as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod small {
    #[test]
    fn a_picture_made_smaller_keeps_its_light_and_places() {
        // Left half white and black in turns, right half one grey.
        let mut big = vec![];
        for y in 0..8 {
            for x in 0..8 {
                big.extend([if x >= 4 { 90 } else if (x + y) % 2 == 0 { 255 } else { 0 }; 3]);
            }
        }
        let s = super::shrink(big, 2, 4);
        assert_eq!(s, [[188u8; 3], [90; 3], [188; 3], [90; 3]].concat());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Two sides that cross each other, each with a colour.
    #[test]
    fn a_large_model_looks_the_same_in_pieces() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.obj");
        std::fs::write(&p, "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0.5 0 -0.5\nv 0.5 0 0.5\nv 0.5 1 0.5\nv 0.5 1 -0.5\nusemtl a\nf 1 2 3 4\nusemtl b\nf 5 6 7 8\n").unwrap();
        let (g, m) = (Gpu::new().unwrap(), loom_media::mesh::dressed(&p).unwrap());
        let paint = |c| Worn { color: Some(c), ..Default::default() };
        for worn in [vec![], vec![paint([255, 0, 0]), paint([0, 255, 0])]] {
            let whole = g.render(&m, &worn, 64).unwrap();
            assert!(whole.chunks(3).any(|p| p != &whole[..3]));
            for n in [1, 2, 3] {
                assert!(g.render_in(&m, &worn, 64, n * 3 * size_of::<Vertex>() as u64).unwrap() == whole, "{n}");
            }
        }
    }

    /// A curve through the middle, alone and behind a wall.
    #[test]
    fn curves_are_lines() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        let g = Gpu::new().unwrap();
        let shot = |wall: &str, z: f32| {
            let (n, more) = if wall.is_empty() { (1, "") } else { (2, ",") };
            std::fs::write(&p, format!(r#"["pointcount",6,"vertexcount",6,"primitivecount",{n},"topology",["pointref",["indices",[0,1,2,3,4,5]]],"attributes",["pointattributes",[[["name","P"],["size",3,"values",["size",3,"tuples",[[-1,-1,{z}],[1,1,{z}],[-1,-1,0],[1,-1,0],[1,1,0],[-1,1,0]]]]]]],"primitives",[[["type","PolygonCurve_run"],["startvertex",0,"nprimitives",1,"nvertices",[2]]]{more}{wall}]]"#)).unwrap();
            let m = loom_media::mesh::dressed(&p).unwrap();
            let all = g.render(&m, &[], 64).unwrap();
            all.chunks(3).filter(|p| p[2] > 120 && p[2] as i32 > p[0] as i32 + 40).count()
        };
        let wall = r#"[["type","Poly"],["vertex",[2,3,4,5],"closed",true]]"#;
        let (alone, before, on, behind) = (shot("", 0.0), shot(wall, 0.5), shot(wall, 0.0), shot(wall, -0.5));
        assert!(alone > 30 && before > 30 && on * 10 > alone * 8 && behind < before / 2, "{alone} {before} {on} {behind}");
    }

    /// One far from the origin, and two in a row from the eye of which only the nearer one is seen.
    #[test]
    fn points_are_dots() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.geo");
        let g = Gpu::new().unwrap();
        let shot = |n: usize, at: &str, more: &str| {
            std::fs::write(&p, format!(r#"["pointcount",{n},"vertexcount",0,"primitivecount",0,"topology",["pointref",["indices",[]]],"attributes",["pointattributes",[[["name","P"],["size",3,"values",["size",3,"tuples",[{at}]]]]{more}]],"primitives",[]]"#)).unwrap();
            g.render(&loom_media::mesh::dressed(&p).unwrap(), &[], 256).unwrap()
        };
        let count = |s: &[u8], f: &dyn Fn(&[u8]) -> bool| s.chunks(3).filter(|p| f(p)).count();
        let one = shot(1, "[100,7,-3000]", "");
        assert!((10..60).contains(&count(&one, &|p| p[2] > 120)), "{}", count(&one, &|p| p[2] > 120));
        // Along the way in which the camera looks: red behind, green in front, the same the other way round.
        let dir = Vec3::new(0.7f32.sin() * 0.4f32.cos(), 0.4f32.sin(), 0.7f32.cos() * 0.4f32.cos());
        let (a, b) = (format!("[{},{},{}]", dir.x, dir.y, dir.z), format!("[{},{},{}]", -dir.x, -dir.y, -dir.z));
        for (at, ink) in [(format!("{a},{b}"), "[0,1,0],[1,0,0]"), (format!("{b},{a}"), "[1,0,0],[0,1,0]")] {
            let s = shot(2, &at, &format!(r#",[["name","Cd"],["size",3,"values",["size",3,"tuples",[{ink}]]]]"#));
            let (green, red) = (count(&s, &|p| p[1] > 200 && p[0] < 60), count(&s, &|p| p[0] > 200 && p[1] < 60));
            assert!(green > 8 && red == 0, "{green} {red}");
        }
    }
}

use crate::mesh::{MeshData, Vertex};
use anyhow::{Result, anyhow};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

pub const SAMPLES: u32 = 4;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// Offset of the look-at point from the model centre, in model radii.
    pub target: Vec3,
}
impl Default for Camera {
    fn default() -> Self {
        Self { yaw: 0.7, pitch: 0.4, zoom: 1.0, target: Vec3::ZERO }
    }
}

const FOV: f32 = 35.0 * std::f32::consts::PI / 180.0;

impl Camera {
    /// Unit vector from the look-at point to the eye.
    fn dir(&self) -> Vec3 {
        Vec3::new(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), self.yaw.cos() * self.pitch.cos())
    }

    /// Eye distance in model radii: the model fits the shorter side at zoom 1.
    fn dist(&self, aspect: f32) -> f32 {
        let half = if aspect < 1.0 { ((FOV * 0.5).tan() * aspect).atan() } else { FOV * 0.5 };
        1.0 / half.sin() / self.zoom
    }

    /// Pan by a mouse movement in pixels so the model stays under the cursor.
    pub fn pan(&mut self, dx: f32, dy: f32, (w, h): (u32, u32)) {
        if w == 0 || h == 0 {
            return;
        }
        let per_px = 2.0 * self.dist(w as f32 / h as f32) * (FOV * 0.5).tan() / h as f32;
        let back = self.dir();
        let right = Vec3::Y.cross(back).normalize();
        self.target += (right * -dx + back.cross(right) * dy) * per_px;
    }

    /// View-projection matrix and eye position in world space.
    pub fn matrix(&self, center: Vec3, radius: f32, (w, h): (u32, u32)) -> (Mat4, Vec3) {
        let aspect = w as f32 / h as f32;
        let dist = self.dist(aspect) * radius;
        let at = center + self.target * radius;
        let eye = at + self.dir() * dist;
        // After panning and rotating, the model may be nearer or farther than the look-at point.
        let reach = radius * (1.1 + self.target.length());
        let proj = Mat4::perspective_rh(FOV, aspect, (dist - reach).max(dist * 0.01), dist + reach);
        (proj * Mat4::look_at_rh(eye, at, Vec3::Y), eye)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_keeps_model_under_cursor() {
        for size in [(720, 480), (400, 900)] {
            for (yaw, pitch, zoom) in [(0.7, 0.4, 1.0), (-2.0, -1.2, 5.0), (3.0, 1.5, 0.3)] {
                let mut cam = Camera { yaw, pitch, zoom, ..Default::default() };
                let (c, r) = (Vec3::new(10.0, -3.0, 5.0), 42.0);
                cam.pan(60.0, -35.0, size);
                let p = cam.matrix(c, r, size).0.project_point3(c);
                let px = (p.x * 0.5 * size.0 as f32, -p.y * 0.5 * size.1 as f32);
                assert!((px.0 - 60.0).abs() < 0.1 && (px.1 + 35.0).abs() < 0.1, "{px:?}");
                assert!((0.0..=1.0).contains(&p.z));
            }
        }
    }
}

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    layout: wgpu::PipelineLayout,
    bgl: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    pipelines: Mutex<HashMap<wgpu::TextureFormat, Arc<wgpu::RenderPipeline>>>,
}

pub struct GpuMesh {
    vbuf: wgpu::Buffer,
    count: u32,
    center: Vec3,
    radius: f32,
}

pub struct Targets {
    pub size: (u32, u32),
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    ubuf: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        // Large scans exceed the 256 MiB default buffer limit.
        let limits = wgpu::Limits {
            max_buffer_size: adapter.limits().max_buffer_size,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        Ok(Self { instance, adapter, device, queue, layout, bgl, shader, pipelines: Default::default() })
    }

    fn pipeline(&self, format: wgpu::TextureFormat) -> Arc<wgpu::RenderPipeline> {
        let mut map = self.pipelines.lock().unwrap();
        map.entry(format)
            .or_insert_with(|| {
                Arc::new(self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: None,
                    layout: Some(&self.layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                        })],
                    },
                    primitive: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
                        entry_point: Some("fs"),
                        compilation_options: Default::default(),
                        targets: &[Some(format.into())],
                    }),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .clone()
    }

    pub fn upload(&self, m: &MeshData) -> Result<GpuMesh> {
        let bytes: &[u8] = bytemuck::cast_slice(&m.verts);
        if bytes.len() as u64 > self.device.limits().max_buffer_size {
            return Err(anyhow!("mesh too large for one buffer: {} bytes", bytes.len()));
        }
        let vbuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        Ok(GpuMesh {
            vbuf,
            count: m.verts.len() as u32,
            center: (m.min + m.max) * 0.5,
            radius: ((m.max - m.min).length() * 0.5).max(1e-6),
        })
    }

    pub fn targets(&self, w: u32, h: u32, format: wgpu::TextureFormat) -> Targets {
        let tex = |format, samples| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let ubuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        Targets { size: (w, h), msaa: tex(format, SAMPLES), depth: tex(DEPTH, SAMPLES), ubuf, bind }
    }

    pub fn draw(
        &self,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        t: &Targets,
        mesh: Option<&GpuMesh>,
        cam: Camera,
    ) -> wgpu::CommandEncoder {
        let pipeline = self.pipeline(format);
        if let Some(m) = mesh {
            let (mvp, eye) = cam.matrix(m.center, m.radius, t.size);
            let mut u = [0f32; 20];
            u[..16].copy_from_slice(&mvp.to_cols_array());
            u[16..19].copy_from_slice(&eye.to_array());
            self.queue.write_buffer(&t.ubuf, 0, bytemuck::cast_slice(&u));
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.02, g: 0.022, b: 0.026, a: 1.0 }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(m) = mesh {
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &t.bind, &[]);
                pass.set_vertex_buffer(0, m.vbuf.slice(..));
                pass.draw(0..m.count, 0..1);
            }
        }
        enc
    }

    /// Offscreen render, returns tightly packed RGBA8 (sRGB encoded).
    pub fn render_offscreen(&self, mesh: &GpuMesh, size: u32, cam: Camera) -> Result<Vec<u8>> {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let extent = wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 };
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let t = self.targets(size, size, format);
        let mut enc = self.draw(&tex.create_view(&Default::default()), format, &t, Some(mesh), cam);
        let row = (size * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row * size) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            extent,
        );
        self.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let data = buf.get_mapped_range(..).map_err(|e| anyhow!("{e:?}"))?;
        Ok(data.chunks(row as usize).flat_map(|r| r[..size as usize * 4].iter().copied()).collect())
    }
}

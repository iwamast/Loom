//! A model that moves: its shape is bent on the GPU, into corners that everything else draws as always.
use crate::gpu::Gpu;
use anyhow::Result;
use clio_media::anim::{Deform, Frame, Pose, Rig};
use clio_viewer::Take;
use glam::{Mat4, Vec3};
use wgpu::BufferUsages as U;

pub struct Motion {
    pub rig: Rig,
    bend: Option<Bend>,
    /// For each place in the buffer of places: which part stands there.
    pub order: Vec<u32>,
}

struct Bend {
    joints: wgpu::Buffer,
    shapes: wgpu::Buffer,
    bind: wgpu::BindGroup,
    groups: (u32, u32),
    /// Which vertex each corner is of, and what acts on it.
    acts: [wgpu::Buffer; 3],
}

/// Where pictures run to the right at each corner, as it is now.
pub struct Rights {
    pub now: wgpu::Buffer,
    lean: Option<wgpu::BindGroup>,
}

fn rows(m: &Mat4) -> [[f32; 4]; 3] {
    let r = m.transpose();
    [r.x_axis.into(), r.y_axis.into(), r.z_axis.into()]
}

impl Motion {
    /// `rest`: the corners as they are in the file. `now`: where they go to.
    pub fn new(g: &Gpu, rig: Rig, deform: Option<&Deform>, rest: &wgpu::Buffer, now: &wgpu::Buffer, order: Vec<u32>) -> Result<Self> {
        let pose = rig.frame(None, 0).map(|f| rig.pose(&f, &f, 0.0))?;
        let bend = deform.map(|d| {
            // A buffer must not be empty.
            let put = |b: &[u8]| g.keep(if b.is_empty() { &[0; 48] } else { b }, U::STORAGE);
            let room = |n: usize, each: usize| g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (n.max(1) * each) as u64, usage: U::STORAGE | U::COPY_DST, mapped_at_creation: false });
            let (ids, links, weights, pushes) = (put(bytemuck::cast_slice(&d.ids)), put(bytemuck::cast_slice(&d.links)), put(bytemuck::cast_slice(&d.weights)), put(bytemuck::cast_slice(&d.pushes)));
            let (joints, shapes) = (room(pose.joints.len(), 48), room(pose.shapes.len(), 4));
            let all = [rest, now, &ids, &links, &weights, &pushes, &joints, &shapes];
            let entries: Vec<_> = all.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
            let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &g.bend().get_bind_group_layout(0), entries: &entries });
            let n = d.ids.len().div_ceil(256) as u32;
            Bend { joints, shapes, bind, groups: (n.min(65535), n.div_ceil(65535)), acts: [ids, links, weights] }
        });
        Ok(Self { rig, bend, order })
    }

    pub fn put(&self, g: &Gpu, p: &Pose, rights: Option<&Rights>) {
        let Some(b) = &self.bend else { return };
        if !p.joints.is_empty() {
            let v: Vec<_> = p.joints.iter().map(rows).collect();
            g.queue.write_buffer(&b.joints, 0, bytemuck::cast_slice(&v));
        }
        if !p.shapes.is_empty() {
            g.queue.write_buffer(&b.shapes, 0, bytemuck::cast_slice(&p.shapes));
        }
        let mut enc = g.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(g.bend());
            pass.set_bind_group(0, &b.bind, &[]);
            pass.dispatch_workgroups(b.groups.0, b.groups.1, 1);
            b.lean(g, &mut pass, rights);
        }
        g.queue.submit([enc.finish()]);
    }

    /// Brings them to where everything else is already.
    pub fn follow(&self, g: &Gpu, rights: &Rights) {
        let Some(b) = &self.bend else { return };
        let mut enc = g.device.create_command_encoder(&Default::default());
        b.lean(g, &mut enc.begin_compute_pass(&Default::default()), Some(rights));
        g.queue.submit([enc.finish()]);
    }
}

impl Bend {
    fn lean(&self, g: &Gpu, pass: &mut wgpu::ComputePass, rights: Option<&Rights>) {
        if let Some(l) = rights.and_then(|r| r.lean.as_ref()) {
            pass.set_pipeline(g.lean());
            pass.set_bind_group(0, l, &[]);
            pass.dispatch_workgroups(self.groups.0, self.groups.1, 1);
        }
    }
}

impl Rights {
    pub fn new(g: &Gpu, v: &[u32], motion: Option<&Motion>) -> Self {
        let raw: &[u8] = bytemuck::cast_slice(v);
        let Some(b) = motion.and_then(|m| m.bend.as_ref()) else { return Self { now: g.vertices(raw), lean: None } };
        let (rest, now) = (g.keep(raw, U::STORAGE), g.keep(raw, U::VERTEX | U::STORAGE));
        let all = [(2, &b.acts[0]), (3, &b.acts[1]), (4, &b.acts[2]), (6, &b.joints), (8, &rest), (9, &now)];
        let entries: Vec<_> = all.iter().map(|(i, b)| wgpu::BindGroupEntry { binding: *i, resource: b.as_entire_binding() }).collect();
        let lean = Some(g.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &g.lean().get_bind_group_layout(0), entries: &entries }));
        Self { now, lean }
    }
}

/// The line of each bone to the one above it, and a dot where it begins.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Stick {
    from: [f32; 3],
    to: [f32; 3],
    half: f32,
    ink: [u8; 4],
}

const BONE: [u8; 4] = [240, 200, 96, 255];
const PIVOT: [u8; 4] = [236, 72, 180, 255];
const AXES: [[u8; 4]; 3] = [[232, 72, 76, 255], [116, 200, 72, 255], [72, 132, 244, 255]];

pub fn sticks(rig: &Rig, p: &Pose) -> Vec<Stick> {
    let lines = rig.bones.iter().zip(&p.bones).filter_map(|(b, at)| Some(Stick { from: p.bones[b.parent? as usize].into(), to: (*at).into(), half: 0.8, ink: BONE }));
    lines.chain(p.bones.iter().map(|b| Stick { from: (*b).into(), to: (*b).into(), half: 3.0, ink: BONE })).collect()
}

/// The points around which Maya turns things, and the origin, which is that point in Unreal Engine: there also when they
/// lie on each other. `long`: of its axes.
pub fn pivots(at: impl Iterator<Item = Vec3>, long: f32) -> Vec<Stick> {
    let dot = |p: Vec3, half, ink| Stick { from: p.into(), to: p.into(), half, ink };
    let axes = [Vec3::X, Vec3::Y, Vec3::Z].into_iter().zip(AXES).map(|(a, ink)| Stick { from: [0.0; 3], to: (a * long).into(), half: 1.5, ink });
    let mut v: Vec<Stick> = at.map(|p| dot(p, 6.5, PIVOT)).collect();
    v.extend(axes);
    v.push(dot(Vec3::ZERO, 4.0, [255; 4]));
    v
}

/// What of the animation is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Play {
    /// Number of the last wish of the app.
    pub turn: u64,
    pub on: bool,
    pub take: usize,
    /// While it stands, a whole one.
    pub frame: f64,
}

impl Play {
    pub fn go(&mut self, seconds: f64, takes: &[Take], fps: f64, speed: f64, loops: bool) {
        let Some(t) = takes.get(self.take).filter(|_| self.on) else {
            self.on = false;
            return;
        };
        let (a, b) = (t.start as f64, t.end as f64);
        self.frame = (self.frame + seconds * fps * speed).max(a);
        if self.frame >= b {
            if loops {
                self.frame = a + (self.frame - a) % (b - a);
            } else {
                (self.frame, self.on) = (b, false);
            }
        }
    }

    /// The same place in the file as it is now.
    pub fn keep(&mut self, old: &[Take], new: &[Take]) {
        let name = old.get(self.take).map(|t| &t.name);
        match new.iter().position(|t| Some(&t.name) == name) {
            Some(n) => (self.take, self.frame) = (n, self.frame.clamp(new[n].start as f64, new[n].end as f64)),
            None => *self = Self { turn: self.turn, frame: new.first().map_or(0.0, |t| t.start as f64), ..Default::default() },
        }
    }
}

/// The two whole frames on both sides of what is seen, and what is seen.
#[derive(Default)]
pub struct Reel {
    seq: u64,
    near: Vec<(Option<usize>, i32, Frame)>,
    at: Option<(Option<usize>, f64)>,
    pub pose: Pose,
}

impl Reel {
    /// Whether anything is somewhere else now.
    pub fn turn(&mut self, seq: u64, rig: &Rig, take: usize, frame: f64) -> Result<bool> {
        let take = (!rig.takes.is_empty()).then_some(take);
        if self.seq != seq {
            *self = Self { seq, ..Default::default() };
        }
        if self.at == Some((take, frame)) {
            return Ok(false);
        }
        self.at = Some((take, frame));
        let (a, t) = (frame.floor() as i32, frame.fract() as f32);
        let b = if t > 0.0 { a + 1 } else { a };
        self.near.retain(|n| n.0 == take && (n.1 == a || n.1 == b));
        for n in [a, b] {
            if !self.near.iter().any(|x| x.1 == n) {
                self.near.push((take, n, rig.frame(take, n)?));
            }
        }
        let of = |n: i32| &self.near.iter().find(|x| x.1 == n).unwrap().2;
        self.pose = rig.pose(of(a), of(b), t);
        Ok(true)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::stage::{self, GpuModel};
    use clio_media::anim::STILL;
    use clio_media::model::{Corner, Model, load};
    use std::path::{Path, PathBuf};

    fn file(n: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/tests/anim").join(n)
    }

    pub fn corners(g: &Gpu, m: &GpuModel) -> Vec<Corner> {
        bytemuck::cast_slice(&bytes(g, &m.corners)).to_vec()
    }

    fn bytes(g: &Gpu, b: &wgpu::Buffer) -> Vec<u8> {
        let to = g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: b.size(), usage: U::COPY_DST | U::MAP_READ, mapped_at_creation: false });
        let mut enc = g.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(b, 0, &to, 0, to.size());
        g.queue.submit([enc.finish()]);
        to.map_async(wgpu::MapMode::Read, .., |_| {});
        g.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        to.get_mapped_range(..).unwrap().to_vec()
    }

    fn unpack(v: u32) -> Vec3 {
        let f = |v: u32| (v & 0x3fff) as f32 / 8191.0 - 1.0;
        let (x, y) = (f(v), f(v >> 14));
        let z = 1.0 - x.abs() - y.abs();
        let t = (-z).max(0.0);
        Vec3::new(x - t.copysign(x), y - t.copysign(y), z).normalize()
    }

    /// What the GPU made of a frame beside what `ufbx` works out on its own: the farthest corner, and the share of
    /// corners whose normal leaves its triangle by more than 60 degrees. A bent mesh must have been bent.
    fn beside(g: &Gpu, s: &ufbx::Scene, m: &Model, on: &GpuModel, take: usize, n: i32) -> (f32, f32) {
        let r = &on.motion.as_ref().unwrap().rig;
        let anim = &s.anim_stacks.iter().find(|s| *s.element.name == *r.takes[take].name).unwrap().anim;
        let now = ufbx::evaluate_scene(s, anim, n as f64 / r.fps, ufbx::EvaluateOpts { evaluate_skinning: true, ..Default::default() }).unwrap();
        let mut reel = Reel::default();
        assert!(reel.turn(1, r, take, n as f64).unwrap() && !reel.turn(1, r, take, n as f64).unwrap());
        on.put(g, &reel.pose);
        let (got, d) = (corners(g, on), m.deform.as_ref().unwrap());
        let (mut far, mut off, mut all) = (0f32, 0, 0);
        for (p, world) in m.parts.iter().zip(&reel.pose.parts) {
            if world.x_axis == glam::Vec4::ZERO {
                continue; // hidden; ufbx does not know
            }
            let (to, node) = (&m.meshes[p.mesh as usize], &now.nodes[p.node as usize]);
            let mesh = node.mesh.as_ref().unwrap();
            let range = to.first as usize..(to.first + to.count) as usize;
            let base = *d.ids[range.clone()].iter().min().unwrap();
            for t in range.step_by(3) {
                if d.ids[t] == STILL {
                    assert_eq!(got[t], m.corners[t]);
                    continue;
                }
                for (c, id) in got[t..t + 3].iter().zip(&d.ids[t..t + 3]) {
                    let real = mesh.skinned_position.values[(id - base) as usize];
                    let real = if mesh.skinned_is_local { ufbx::transform_position(&node.geometry_to_world, real) } else { real };
                    far = far.max((world.transform_point3(c.pos.into()) - Vec3::new(real.x as f32, real.y as f32, real.z as f32)).length());
                }
                let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(got[t + i].pos));
                let flat = (b - a).cross(c - a).normalize_or_zero();
                all += 3;
                off += (0..3).filter(|i| flat != Vec3::ZERO && unpack(got[t + i].nrm).dot(flat).abs() < 0.5).count();
                assert!((0..3).all(|i| got[t + i].nrm >> 28 == m.corners[t + i].nrm >> 28));
            }
        }
        (far, off as f32 / all.max(1) as f32)
    }

    fn check(g: &Gpu, p: &Path, most: usize) {
        let mut m = load(p).unwrap();
        let rig = m.rig.take();
        let on = stage::upload(g, &m, rig).unwrap();
        let opts = ufbx::LoadOpts { target_axes: ufbx::CoordinateAxes::right_handed_y_up(), target_unit_meters: 1.0, ignore_embedded: true, generate_missing_normals: true, ..Default::default() };
        let s = ufbx::load_memory(&std::fs::read(p).unwrap(), opts).unwrap();
        if m.deform.is_none() {
            return;
        }
        for (i, t) in on.motion.as_ref().unwrap().rig.takes.iter().enumerate() {
            for n in (t.start..=t.end).step_by(((t.end - t.start) as usize / most).max(1)) {
                let (far, off) = beside(g, &s, &m, &on, i, n);
                println!("{} {} {n}: {far} m, normals {:.2} %", p.display(), t.name, off * 100.0);
                assert!(far < 2e-5 * on.radius().max(1.0) && off < 0.05, "{n}: {far} {off}");
            }
        }
    }

    #[test]
    fn bent_like_ufbx() {
        let g = Gpu::new().unwrap();
        g.bend();
        for n in ["many.fbx", "shapes.fbx"] {
            check(&g, &file(n), 6);
        }
    }

    /// What is to the right goes along: with one edge of each triangle in its place, it is along that edge afterwards, too.
    #[test]
    fn pictures_are_bent_along() {
        let g = Gpu::new().unwrap();
        let mut m = load(&file("many.fbx")).unwrap();
        let rig = m.rig.take();
        let on = stage::upload(&g, &m, rig).unwrap();
        let mut reel = Reel::default();
        let edges = |c: &[Corner]| c.chunks_exact(3).flat_map(|t| [(Vec3::from(t[1].pos) - Vec3::from(t[0].pos)).normalize_or_zero(); 3]).collect::<Vec<_>>();
        let same = |on: &GpuModel| {
            let now: Vec<u32> = bytemuck::cast_slice(&bytes(&g, &on.rights.get().unwrap().now)).to_vec();
            let (now_edges, rest) = (edges(&corners(&g, on)), edges(&m.corners));
            let off = |e: &[Vec3]| e.iter().zip(&now).filter(|(e, r)| e.dot(unpack(**r)) < 0.9).count();
            let (far, bent, all) = (off(&now_edges), off(&rest), now_edges);
            assert!(now.iter().all(|r| r >> 28 == 2));
            (far, bent, all.len())
        };
        // They come while something moves already, and go on with it.
        for n in [9.0, 20.0] {
            reel.turn(1, &on.motion.as_ref().unwrap().rig, 0, n).unwrap();
            on.put(&g, &reel.pose);
            if on.rights.get().is_none() {
                on.lean(&g, &edges(&m.corners).iter().map(|e| clio_media::model::pack(*e, 2)).collect::<Vec<_>>());
            }
            let (far, bent, all) = same(&on);
            assert!(far * 5 < all && bent * 2 > all, "{far} {bent} {all}");
        }
    }

    /// `CLIO_ANIM`: files, with | between them.
    #[test]
    #[ignore]
    fn real_files_like_ufbx() {
        let g = Gpu::new().unwrap();
        std::env::var("CLIO_ANIM").unwrap().split('|').for_each(|p| check(&g, Path::new(p), 5));
    }

    #[test]
    fn plays_on_and_stops() {
        let t = [Take { name: "a".into(), start: 101, end: 141, moves: (101, 141) }, Take { name: "b".into(), start: 0, end: 10, moves: (0, 5) }];
        let mut p = Play { on: true, frame: 101.0, ..Default::default() };
        p.go(0.5, &t, 24.0, 1.0, true);
        assert_eq!((p.on, p.frame), (true, 113.0));
        p.go(1.0, &t, 24.0, 2.0, true);
        assert_eq!((p.on, p.frame), (true, 121.0));
        p.go(1.0, &t, 24.0, 2.0, false);
        assert_eq!((p.on, p.frame), (false, 141.0));
        p.go(1.0, &t, 24.0, 1.0, false);
        assert_eq!(p.frame, 141.0);
        // Saved again with another end, then without that one.
        let new = [t[1].clone(), Take { end: 130, ..t[0].clone() }];
        p.keep(&t, &new);
        assert_eq!((p.take, p.frame), (1, 130.0));
        p.keep(&new, &t[1..]);
        assert_eq!((p.take, p.frame), (0, 0.0));
    }
}

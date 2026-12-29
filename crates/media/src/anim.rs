//! What moves in an FBX: bones, whole objects and blend shapes. `ufbx` works out each whole frame; between two of them
//! the parts turn and slide on, each against its parent, so that limbs keep their length.
use crate::model::Model;
use anyhow::{Result, anyhow, bail};
use glam::{DAffine3, DMat3, DQuat, DVec3, Mat4, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};

/// In frames, with the numbers of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub name: String,
    pub start: i32,
    pub end: i32,
    /// The first and the last frame between which anything changes.
    pub moves: (i32, i32),
}

/// A bone, and the one that it hangs on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bone {
    pub node: u32,
    pub parent: Option<u32>,
}

/// How far a shape pushes a vertex. Half the change of the normal is in 16 bits each, as `pack2x16snorm` has them; the
/// shape is in the upper half of `more`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Push {
    pub by: [f32; 3],
    pub nrm: u32,
    pub more: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Weight {
    pub joint: u32,
    pub share: f32,
}

/// Which vertex a corner is of, and what acts on that vertex. As many as there are: nothing is left out.
#[derive(Default)]
pub struct Deform {
    /// For each corner of the model; `STILL` for those of meshes that keep their shape.
    pub ids: Vec<u32>,
    /// Where the weights and the pushes of each vertex begin. One more than there are vertices.
    pub links: Vec<[u32; 2]>,
    pub weights: Vec<Weight>,
    pub pushes: Vec<Push>,
}

pub const STILL: u32 = u32::MAX;

/// Moves vertices from the space of a mesh to where a node is.
struct Joint {
    /// Whose, as in `Model::meshes`.
    mesh: u32,
    node: u32,
    bind: DAffine3,
    /// Around what it moves, in the space of the node.
    room: Option<(Vec3, Vec3)>,
}

/// How a mesh gets to its place.
struct Place {
    node: u32,
    mesh: u32,
    /// Not to be seen, so that nothing has to have room for it.
    solid: bool,
    geometry: DAffine3,
    /// Its bones do that already.
    skinned: bool,
    /// Around it, in its own space, with all that shapes can do to it.
    room: Option<(Vec3, Vec3)>,
}

pub struct Rig {
    scene: ufbx::SceneRoot,
    pub fps: f64,
    /// Only those in which anything moves.
    pub takes: Vec<Take>,
    stacks: Vec<usize>,
    pub bones: Vec<Bone>,
    joints: Vec<Joint>,
    /// As in `Model::parts`.
    places: Vec<Place>,
    /// Channel and key of each shape.
    shapes: Vec<(u32, u32)>,
}

/// One whole frame.
pub struct Frame {
    /// Each node against its parent, or against the world if the parent is squeezed to nothing.
    nodes: Vec<(Turn, Option<u32>)>,
    shapes: Vec<f32>,
}

#[derive(Clone, Copy)]
struct Turn {
    at: DVec3,
    turn: DQuat,
    /// What is left besides turning: sizes, and slants from uneven ones above.
    size: DMat3,
}

/// Where everything is at a moment.
#[derive(Clone, Debug, Default)]
pub struct Pose {
    /// As in `Model::parts`: from the mesh, as it is after its bones have moved it, to the world.
    pub parts: Vec<Mat4>,
    pub joints: Vec<Mat4>,
    pub shapes: Vec<f32>,
    pub bones: Vec<Vec3>,
    /// Around each part.
    pub rooms: Vec<Room>,
    /// Around all of it; a little wider than needed where a skin bends.
    pub min: Vec3,
    pub max: Vec3,
}

pub(crate) fn affine(m: &ufbx::Matrix) -> DAffine3 {
    DAffine3::from_cols(DVec3::new(m.m00, m.m10, m.m20), DVec3::new(m.m01, m.m11, m.m21), DVec3::new(m.m02, m.m12, m.m22), DVec3::new(m.m03, m.m13, m.m23))
}

/// Where the nodes really are, if `ufbx` has them wrong.
///
/// Saved in another unit than that of its scene, a file has the scale of all nodes that ignore that of their parent (the
/// joints of Maya, with segment scale compensate) multiplied by the ratio of the two: the FBX SDK takes them for nodes
/// that ignore the scale of all above them. It takes that back when it reads the file; `ufbx` does not know of it.
pub(crate) fn mended(s: &ufbx::Scene) -> Option<Vec<DAffine3>> {
    let unit = |n| ufbx::find_prop(&s.settings.props, n).map(|p| p.value_vec4.x).filter(|v| *v > 0.0);
    let k = unit("UnitScaleFactor")? / unit("OriginalUnitScaleFactor")?;
    let alone = |n: &ufbx::Node| n.inherit_mode == ufbx::InheritMode::IgnoreParentScale;
    if (k - 1.0).abs() < 1e-6 || !s.nodes.iter().any(|n| alone(n)) {
        return None;
    }
    // As `ufbx` does it. With a node: its place, that without its scale, and the scale it hands on.
    let mut all: Vec<(DAffine3, DAffine3, DVec3)> = Vec::with_capacity(s.nodes.len());
    for n in &s.nodes {
        let (t, v) = (&n.local_transform, |v: ufbx::Vec3| DVec3::new(v.x, v.y, v.z));
        let (mut at, turn, mut size) = (v(t.translation), DQuat::from_xyzw(t.rotation.x, t.rotation.y, t.rotation.z, t.rotation.w), v(t.scale));
        if alone(n) {
            size *= k;
        }
        let up = n.parent.as_ref().map(|p| all[p.element.typed_id as usize]);
        let mut base = up.map_or(DAffine3::IDENTITY, |p| p.0);
        if let Some(p) = up.filter(|_| n.inherit_mode != ufbx::InheritMode::Normal) {
            size *= n.inherit_scale_node.as_ref().map_or(DVec3::ONE, |p| all[p.element.typed_id as usize].2);
            at *= p.2;
            base = p.1;
        }
        all.push((base * DAffine3::from_scale_rotation_translation(size, turn, at), base * DAffine3::from_rotation_translation(turn, at), size));
    }
    Some(all.into_iter().map(|n| n.0).collect())
}

pub(crate) fn standing(n: &ufbx::Node, mended: &Option<Vec<DAffine3>>) -> DAffine3 {
    mended.as_ref().map_or_else(|| affine(&n.node_to_world), |w| w[n.element.typed_id as usize])
}

/// The place of the shape of a node, given what `mended` said.
pub(crate) fn placed(n: &ufbx::Node, mended: &Option<Vec<DAffine3>>) -> ufbx::Matrix {
    let Some(w) = mended else { return n.geometry_to_world };
    let m = w[n.element.typed_id as usize] * affine(&n.geometry_to_node);
    let (x, y, z, t) = (m.matrix3.x_axis, m.matrix3.y_axis, m.matrix3.z_axis, m.translation);
    ufbx::Matrix { m00: x.x, m10: x.y, m20: x.z, m01: y.x, m11: y.y, m21: y.z, m02: z.x, m12: z.y, m22: z.z, m03: t.x, m13: t.y, m23: t.z }
}

impl Turn {
    fn new(m: DAffine3) -> Self {
        let c = m.matrix3;
        let x = c.x_axis.normalize_or_zero();
        let y = (c.y_axis - x * x.dot(c.y_axis)).normalize_or_zero();
        let turn = if x == DVec3::ZERO || y == DVec3::ZERO { DQuat::IDENTITY } else { DQuat::from_mat3(&DMat3::from_cols(x, y, x.cross(y))) };
        Self { at: m.translation, turn, size: DMat3::from_quat(turn.inverse()) * c }
    }

    fn mix(&self, b: &Self, t: f64) -> DAffine3 {
        let size = self.size * (1.0 - t) + b.size * t;
        DAffine3 { matrix3: DMat3::from_quat(self.turn.slerp(b.turn, t)) * size, translation: self.at.lerp(b.at, t) }
    }
}

pub type Room = Option<(Vec3, Vec3)>;

pub fn wider(a: Room, b: Room) -> Room {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

fn moved(m: &Mat4, r: Room) -> Room {
    let (a, b) = r?;
    (0..8).map(|i| m.transform_point3(Vec3::new([a.x, b.x][i & 1], [a.y, b.y][i >> 1 & 1], [a.z, b.z][i >> 2]))).map(|p| Some((p, p))).fold(None, wider)
}

/// Whether there is anything to look for.
pub(crate) fn any(s: &ufbx::Scene) -> bool {
    !s.anim_curves.is_empty() || !s.skin_deformers.is_empty() || !s.bones.is_empty()
}

pub(crate) fn deforms(m: &ufbx::Mesh) -> bool {
    !m.skin_deformers.is_empty() || !m.blend_deformers.is_empty()
}

/// The file once more, with its animation and without its shapes.
pub(crate) fn scene(data: &[u8], opts: ufbx::LoadOpts) -> Result<ufbx::SceneRoot> {
    let opts = ufbx::LoadOpts { ignore_animation: false, ignore_geometry: true, generate_missing_normals: false, ..opts };
    ufbx::load_memory(data, opts).map_err(|e| anyhow!("ufbx: {}", e.description))
}

/// `shape`: the file as it was read for its shapes. `ids`: which vertex of its mesh each corner is of, for the meshes
/// that change their shape; `meshes`: those meshes, in the order of `Model::meshes`.
pub(crate) fn rig(m: &Model, shape: &ufbx::Scene, scene: ufbx::SceneRoot, mut ids: Vec<u32>, meshes: &[u32]) -> Result<(Rig, Option<Deform>)> {
    if scene.nodes.len() != shape.nodes.len() || scene.meshes.len() != shape.meshes.len() || scene.skin_clusters.len() != shape.skin_clusters.len() || scene.blend_channels.len() != shape.blend_channels.len() {
        bail!("ファイルが読み込み中に変わりました");
    }
    let v3 = |v: ufbx::Vec3| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
    let mut d = Deform { links: vec![[0; 2]], ..Default::default() };
    let (mut joints, mut shapes) = (vec![], vec![]);
    let mut rooms = vec![None; meshes.len()];
    for (at, &id) in meshes.iter().enumerate() {
        let mesh = &shape.meshes[id as usize];
        if !deforms(mesh) {
            continue;
        }
        let mine = &m.meshes[at];
        let first = d.links.len() as u32 - 1;
        ids[mine.first as usize..(mine.first + mine.count) as usize].iter_mut().for_each(|i| *i += first);
        let pos: Vec<Vec3> = mesh.vertices.iter().map(|v| v3(*v)).collect();
        let mut pushes: Vec<Vec<Push>> = vec![vec![]; if mesh.blend_deformers.is_empty() { 0 } else { pos.len() }];
        // How far each vertex may get in any direction, if every shape is there at once.
        let mut least = vec![Vec3::ZERO; pushes.len()];
        let mut most = least.clone();
        for c in mesh.blend_deformers.iter().flat_map(|b| &b.channels) {
            // The keys of one channel take each other's place.
            let mut far = std::collections::HashMap::<u32, (Vec3, Vec3)>::new();
            for (k, key) in c.keyframes.iter().enumerate() {
                let n = shapes.len() as u32;
                if n > 0xffff {
                    bail!("ブレンドシェイプが多すぎます");
                }
                shapes.push((c.element.typed_id, k as u32));
                let s = &key.shape;
                let by: Vec<(u32, Vec3)> = s.offset_vertices.iter().zip(&s.position_offsets).map(|(&v, o)| (v, v3(*o))).filter(|o| o.1 != Vec3::ZERO && (o.0 as usize) < pos.len()).collect();
                for (v, by, nrm) in bend(mesh, &pos, &by) {
                    let h = |a: f32| (a * 0.5 * 32767.0).round() as i16 as u16 as u32;
                    pushes[v as usize].push(Push { by: by.into(), nrm: h(nrm.x) | h(nrm.y) << 16, more: h(nrm.z) | n << 16 });
                    let f = far.entry(v).or_insert((Vec3::ZERO, Vec3::ZERO));
                    *f = (f.0.min(by), f.1.max(by));
                }
            }
            for (v, f) in far {
                least[v as usize] += f.0;
                most[v as usize] += f.1;
            }
        }
        let around = |v: usize| Some((pos[v] + least.get(v).copied().unwrap_or_default(), pos[v] + most.get(v).copied().unwrap_or_default()));
        let base = joints.len() as u32;
        let skin = mesh.skin_deformers.first();
        if let Some(s) = skin {
            joints.extend(s.clusters.iter().map(|c| Joint { mesh: at as u32, node: c.bone_node.as_ref().map_or(STILL, |n| n.element.typed_id), bind: affine(&c.geometry_to_bone), room: None }));
            // What no bone holds stays with the mesh.
            let node = mesh.element.instances.first();
            joints.push(Joint { mesh: at as u32, node: node.map_or(0, |n| n.element.typed_id), bind: node.map_or(DAffine3::IDENTITY, |n| affine(&n.geometry_to_node)), room: None });
        } else {
            rooms[at] = (0..pos.len()).map(around).fold(None, wider);
        }
        let binds: Vec<Mat4> = joints[base as usize..].iter().map(|j| to32(j.bind)).collect();
        for v in 0..pos.len() {
            if let Some(s) = skin {
                let held = s.vertices.get(v).map_or(&[][..], |v| &s.weights.as_ref()[v.weight_begin as usize..(v.weight_begin + v.num_weights) as usize]);
                let held = held.iter().filter(|w| w.weight != 0.0 && joints[base as usize + w.cluster_index as usize].node != STILL);
                let sum: f64 = held.clone().map(|w| w.weight).sum();
                let from = d.weights.len();
                if sum > 1e-9 {
                    d.weights.extend(held.map(|w| Weight { joint: base + w.cluster_index, share: (w.weight / sum) as f32 }));
                } else {
                    d.weights.push(Weight { joint: joints.len() as u32 - 1, share: 1.0 });
                }
                for w in &d.weights[from..] {
                    let j = &mut joints[w.joint as usize];
                    j.room = wider(j.room, moved(&binds[(w.joint - base) as usize], around(v)));
                }
            }
            d.pushes.extend(pushes.get(v).into_iter().flatten());
            d.links.push([d.weights.len() as u32, d.pushes.len() as u32]);
        }
    }
    let any = !ids.is_empty();
    d.ids = ids;
    let places = m.parts.iter().map(|p| {
        let mesh = &m.meshes[p.mesh as usize];
        let skinned = !shape.meshes[meshes[p.mesh as usize] as usize].skin_deformers.is_empty();
        let room = rooms[p.mesh as usize].or_else(|| (!skinned).then(|| {
            m.corners[mesh.first as usize..(mesh.first + mesh.count) as usize].par_iter().with_min_len(1 << 14).map(|c| Some((c.pos.into(), c.pos.into()))).reduce(|| None, wider)
        }).flatten());
        Place { node: p.node, mesh: p.mesh, solid: p.job.solid, geometry: affine(&shape.nodes[p.node as usize].geometry_to_node), skinned, room }
    }).collect::<Vec<_>>();

    // Bones, whether they say so or only hold a skin.
    let set: BTreeMap<u32, u32> = scene.nodes.iter().filter(|n| n.bone.is_some()).map(|n| n.element.typed_id)
        .chain(joints_of(shape)).collect::<std::collections::BTreeSet<_>>().into_iter().enumerate().map(|(i, n)| (n, i as u32)).collect();
    let above = |n: u32| std::iter::successors(scene.nodes[n as usize].parent.as_ref(), |p| p.parent.as_ref()).map(|p| p.element.typed_id);
    let bones: Vec<Bone> = set.keys().map(|&n| Bone { node: n, parent: above(n).find_map(|p| set.get(&p).copied()) }).collect();

    let seen: HashSet<u32> = places.iter().map(|p| p.node).chain(bones.iter().map(|b| b.node)).flat_map(|n| above(n).chain([n])).collect();
    let used: HashSet<u32> = shapes.iter().map(|s| s.0).collect();
    let fps = Some(scene.settings.frames_per_second).filter(|f| f.is_finite() && *f > 0.0).unwrap_or(24.0);
    let (mut takes, mut stacks) = (vec![], vec![]);
    for (i, s) in scene.anim_stacks.iter().enumerate() {
        if let Some(t) = take(s, fps, &seen, &used) {
            takes.push(t);
            stacks.push(i);
        }
    }
    Ok((Rig { scene, fps, takes, stacks, bones, joints, places, shapes }, any.then_some(d)))
}

fn joints_of(s: &ufbx::Scene) -> impl Iterator<Item = u32> {
    s.skin_clusters.iter().filter_map(|c| c.bone_node.as_ref()).map(|n| n.element.typed_id)
}

fn to32(a: DAffine3) -> Mat4 {
    glam::DMat4::from(a).as_mat4()
}

/// How a shape changes the normals: those of the faces around each vertex before and after. What files say about it is
/// often missing or all zero.
fn bend(mesh: &ufbx::Mesh, pos: &[Vec3], by: &[(u32, Vec3)]) -> Vec<(u32, Vec3, Vec3)> {
    let mut to = std::collections::HashMap::with_capacity(by.len());
    by.iter().for_each(|&(v, b)| *to.entry(v).or_insert(Vec3::ZERO) += b);
    let mut near: std::collections::HashMap<u32, (Vec3, Vec3)> = Default::default();
    for f in &mesh.faces {
        let c = &mesh.vertex_indices.as_ref()[f.index_begin as usize..(f.index_begin + f.num_indices) as usize];
        if !c.iter().any(|v| to.contains_key(v)) {
            continue;
        }
        let (mut a, mut b) = (Vec3::ZERO, Vec3::ZERO);
        let new = |v: u32| pos[v as usize] + to.get(&v).copied().unwrap_or_default();
        for i in 1..c.len().max(2) - 1 {
            a += (pos[c[i] as usize] - pos[c[0] as usize]).cross(pos[c[i + 1] as usize] - pos[c[0] as usize]);
            b += (new(c[i]) - new(c[0])).cross(new(c[i + 1]) - new(c[0]));
        }
        for &v in c {
            let n = near.entry(v).or_default();
            (n.0, n.1) = (n.0 + a, n.1 + b);
        }
    }
    for v in to.keys() {
        near.entry(*v).or_default(); // in no face at all
    }
    let mut out: Vec<_> = near.into_iter().map(|(v, (a, b))| (v, to.get(&v).copied().unwrap_or_default(), b.normalize_or_zero() - a.normalize_or_zero())).collect();
    out.sort_by_key(|o| o.0);
    out
}

/// The numbers of its frames, if anything in it moves that one can see.
fn take(s: &ufbx::AnimStack, fps: f64, nodes: &HashSet<u32>, shapes: &HashSet<u32>) -> Option<Take> {
    let mut moves: Option<(f64, f64)> = None;
    let mut keys: Option<(f64, f64)> = None;
    let grow = |r: &mut Option<(f64, f64)>, a: f64, b: f64| *r = Some(r.map_or((a, b), |r| (r.0.min(a), r.1.max(b))));
    for p in s.layers.iter().flat_map(|l| &l.anim_props) {
        let e = &p.element;
        let seen = match e.type_ {
            ufbx::ElementType::Node => nodes.contains(&e.typed_id) && p.prop_name.starts_with("Lcl "),
            ufbx::ElementType::BlendChannel => shapes.contains(&e.typed_id) && p.prop_name.as_ref() == "DeformPercent",
            _ => false,
        };
        for c in p.anim_value.curves.iter().flatten().filter(|_| seen) {
            let least = if p.prop_name.as_ref() == "Lcl Scaling" { 1e-5 } else { 1e-4 };
            let (Some(first), Some(last)) = (c.keyframes.first(), c.keyframes.last()) else { continue };
            grow(&mut keys, first.time, last.time);
            for k in c.keyframes.windows(2) {
                let (a, b) = (&k[0], &k[1]);
                // What happens between two neighbouring frames only is never seen.
                let bent = a.interpolation == ufbx::Interpolation::Cubic && (b.time - a.time) * fps > 1.01 && (a.right.dy.abs() as f64 > least || b.left.dy.abs() as f64 > least);
                if (a.value - b.value).abs() > least || bent {
                    let stepped = matches!(a.interpolation, ufbx::Interpolation::ConstantPrev | ufbx::Interpolation::ConstantNext);
                    grow(&mut moves, if stepped { a.time.max(b.time - 1.0 / fps) } else { a.time }, b.time);
                    if c.post_extrapolation.mode != ufbx::ExtrapolationMode::Constant {
                        grow(&mut moves, b.time, s.time_end);
                    }
                }
            }
        }
    }
    let (moves, keys) = (moves?, keys?);
    let (a, b) = if s.time_end > s.time_begin { (s.time_begin, s.time_end) } else { keys };
    let whole = |t: f64| (t * fps).round() as i32;
    let (start, end) = (whole(a), whole(b));
    // A hair beside a whole frame is that frame.
    let moves = ((moves.0 * fps + 1e-3).floor() as i32, (moves.1 * fps - 1e-3).ceil() as i32);
    (end > start && moves.0 < end && moves.1 > start).then(|| Take { name: s.element.name.to_string(), start, end, moves: (moves.0.max(start), moves.1.min(end)) })
}

impl Rig {
    /// Whether bones hold this part, and not its node.
    pub fn skinned(&self, part: usize) -> bool {
        self.places[part].skinned
    }

    /// A whole frame of a take, or how the file stands without any.
    pub fn frame(&self, take: Option<usize>, n: i32) -> Result<Frame> {
        let now;
        let s: &ufbx::Scene = match take.and_then(|t| self.stacks.get(t)) {
            Some(&s) => {
                now = ufbx::evaluate_scene(&self.scene, &self.scene.anim_stacks[s].anim, n as f64 / self.fps, Default::default()).map_err(|e| anyhow!("ufbx: {}", e.description))?;
                &now
            }
            None => &self.scene,
        };
        let world = mended(s).unwrap_or_else(|| s.nodes.iter().map(|n| affine(&n.node_to_world)).collect());
        let back: Vec<Option<DAffine3>> = world.iter().map(|w| {
            let i = w.inverse();
            (w.matrix3.determinant().abs() > 1e-30 && i.is_finite()).then_some(i)
        }).collect();
        let nodes = s.nodes.iter().zip(&world).map(|(n, w)| {
            let p = n.parent.as_ref().map(|p| p.element.typed_id).filter(|&p| back[p as usize].is_some());
            (Turn::new(p.map_or(*w, |p| back[p as usize].unwrap() * *w)), p)
        }).collect();
        let shapes = self.shapes.iter().map(|&(c, k)| s.blend_channels[c as usize].keyframes[k as usize].effective_weight as f32).collect();
        Ok(Frame { nodes, shapes })
    }

    /// `t` of the way from one frame to the next.
    pub fn pose(&self, a: &Frame, b: &Frame, t: f32) -> Pose {
        let mut world: Vec<DAffine3> = Vec::with_capacity(a.nodes.len());
        // Parents come before their children.
        for (x, y) in a.nodes.iter().zip(&b.nodes) {
            // Only one of the two has a parent to hold on to: no way in between.
            let ((x, p), y) = if x.1 == y.1 { (*x, y.0) } else { (*x, x.0) };
            let m = x.mix(&y, t as f64);
            world.push(p.map_or(m, |p| world[p as usize] * m));
        }
        // What has bones ignores the place of its own node, except for one thing: made next to nothing, as is done to swap
        // one pair of eyes for another, it is not to be seen. In Maya it is so.
        let gone = |p: &Place| { let m = world[p.node as usize].matrix3; m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length()) < 1e-7 };
        let parts: Vec<Mat4> = self.places.iter().map(|p| if p.skinned && gone(p) { Mat4::from_scale(Vec3::ZERO) } else if p.skinned { Mat4::IDENTITY } else { to32(world[p.node as usize] * p.geometry) }).collect();
        let joints: Vec<Mat4> = self.joints.iter().map(|j| if j.node == STILL { Mat4::IDENTITY } else { to32(world[j.node as usize] * j.bind) }).collect();
        let bones: Vec<Vec3> = self.bones.iter().map(|b| world[b.node as usize].translation.as_vec3()).collect();
        let mut held: BTreeMap<u32, Room> = Default::default();
        for j in self.joints.iter().filter(|j| j.room.is_some()) {
            let r = held.entry(j.mesh).or_default();
            *r = wider(*r, moved(&to32(world[j.node as usize]), j.room));
        }
        let rooms: Vec<Room> = self.places.iter().zip(&parts).map(|(p, m)| if p.skinned { held.get(&p.mesh).copied().flatten() } else { moved(m, p.room) }).collect();
        let room = rooms.iter().zip(&self.places).filter(|r| !r.1.solid).map(|r| *r.0).fold(None, wider);
        // Bones stick out of many a model; they count only where there is nothing else.
        let room = room.or_else(|| bones.iter().map(|&b| Some((b, b))).fold(None, wider));
        let (min, max) = room.unwrap_or_default();
        Pose { parts, joints, shapes: a.shapes.iter().zip(&b.shapes).map(|(a, b)| a + (b - a) * t).collect(), bones, rooms, min, max }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model;
    use std::path::{Path, PathBuf};

    fn file(n: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/anim").join(n)
    }

    /// The corners of all parts in the world, as `ufbx` works them out by itself, and as the viewer will.
    fn far(path: &Path, m: &Model, take: Option<usize>, n: i32) -> f32 {
        let opts = ufbx::LoadOpts { target_axes: ufbx::CoordinateAxes::right_handed_y_up(), target_unit_meters: 1.0, ignore_embedded: true, generate_missing_normals: true, ..Default::default() };
        let s = ufbx::load_memory(&std::fs::read(path).unwrap(), opts).unwrap();
        let r = m.rig.as_ref().unwrap();
        let anim = take.map_or(&s.anim, |t| &s.anim_stacks.iter().find(|s| *s.element.name == *r.takes[t].name).unwrap().anim);
        let now = ufbx::evaluate_scene(&s, anim, n as f64 / r.fps, ufbx::EvaluateOpts { evaluate_skinning: true, ..Default::default() }).unwrap();
        let f = r.frame(take, n).unwrap();
        let pose = r.pose(&f, &f, 0.0);
        let empty = Deform::default();
        let d = m.deform.as_ref().unwrap_or(&empty);
        let mut worst = 0f32;
        for (p, world) in m.parts.iter().zip(&pose.parts) {
            if world.x_axis == glam::Vec4::ZERO {
                continue;
            }
            let node = &now.nodes[p.node as usize];
            let mesh = node.mesh.as_ref().unwrap();
            let (to, q) = (&m.meshes[p.mesh as usize], &node.geometry_to_world);
            for i in to.first..to.first + to.count {
                let id = d.ids.get(i as usize).copied().unwrap_or(STILL);
                if id == STILL {
                    continue;
                }
                let base = d.ids[to.first as usize..(to.first + to.count) as usize].iter().min().unwrap();
                let at = world.transform_point3(bent(m, &pose, i as usize));
                let real = mesh.skinned_position.values[(id - base) as usize];
                let real = if mesh.skinned_is_local { ufbx::transform_position(q, real) } else { real };
                worst = worst.max((at - Vec3::new(real.x as f32, real.y as f32, real.z as f32)).length());
                assert!(at.cmpge(pose.min - 1e-3).all() && at.cmple(pose.max + 1e-3).all(), "{at} is outside of {} {}", pose.min, pose.max);
            }
            let same = mat_far(*world, node, &to, p, m);
            worst = worst.max(same);
        }
        for (b, at) in r.bones.iter().zip(&pose.bones) {
            let t = now.nodes[b.node as usize].node_to_world;
            worst = worst.max((*at - Vec3::new(t.m03 as f32, t.m13 as f32, t.m23 as f32)).length());
        }
        worst
    }

    /// A corner in the space of its mesh, as shapes and bones leave it.
    fn bent(m: &Model, pose: &Pose, i: usize) -> Vec3 {
        let mut at = Vec3::from(m.corners[i].pos);
        let Some((d, id)) = m.deform.as_ref().map(|d| (d, d.ids[i])).filter(|d| d.1 != STILL) else { return at };
        let (a, b) = (d.links[id as usize], d.links[id as usize + 1]);
        for x in &d.pushes[a[1] as usize..b[1] as usize] {
            at += Vec3::from(x.by) * pose.shapes[(x.more >> 16) as usize];
        }
        if a[0] < b[0] {
            at = d.weights[a[0] as usize..b[0] as usize].iter().map(|w| pose.joints[w.joint as usize].transform_point3(at) * w.share).sum();
        }
        at
    }

    /// Where a mesh that keeps its shape stands.
    fn mat_far(world: Mat4, n: &ufbx::Node, to: &model::Mesh, _: &model::Part, m: &Model) -> f32 {
        if deforms(n.mesh.as_ref().unwrap()) {
            return 0.0;
        }
        let w = to32(affine(&n.geometry_to_world));
        m.corners[to.first as usize..(to.first + to.count) as usize].iter().map(|c| (world.transform_point3(c.pos.into()) - w.transform_point3(c.pos.into())).length()).fold(0.0, f32::max)
    }

    #[test]
    fn many_bones_like_ufbx() {
        let m = model::load(&file("many.fbx")).unwrap();
        let (r, d) = (m.rig.as_ref().unwrap(), m.deform.as_ref().unwrap());
        assert_eq!((r.fps, r.bones.len(), &r.takes[..]), (30.0, 8, &[Take { name: "Sway".into(), start: 1, end: 49, moves: (1, 49) }][..]));
        assert!(d.links.windows(2).any(|l| l[1][0] - l[0][0] >= 5));
        assert_eq!((r.bones[0].parent, r.bones[7].parent), (None, Some(6)));
        for n in [1, 7, 20, 25, 26, 49] {
            let e = far(&file("many.fbx"), &m, Some(0), n);
            assert!(e < 1e-5, "{n}: {e}");
        }
        assert!(far(&file("many.fbx"), &m, None, 0) < 1e-5);
    }

    #[test]
    fn shapes_and_takes_like_ufbx() {
        let m = model::load(&file("shapes.fbx")).unwrap();
        let r = m.rig.as_ref().unwrap();
        assert_eq!(r.takes.iter().map(|t| (t.name.as_str(), t.start, t.end, t.moves)).collect::<Vec<_>>(), [("Wave", 0, 30, (0, 20)), ("Turn", 101, 141, (101, 141))]);
        assert!(r.bones.is_empty());
        for (t, n) in [(0, 0), (0, 3), (0, 8), (0, 12), (0, 30), (1, 101), (1, 110), (1, 121), (1, 141)] {
            let e = far(&file("shapes.fbx"), &m, Some(t), n);
            assert!(e < 1e-5, "{t} {n}: {e}");
        }
        // Half way between two frames, something that turns has turned half as far.
        let (a, b) = (r.frame(Some(1), 110).unwrap(), r.frame(Some(1), 111).unwrap());
        let [a, h, b] = [r.pose(&a, &a, 0.0), r.pose(&a, &b, 0.5), r.pose(&b, &b, 0.0)].map(|p| p.parts[1]);
        assert!((h.determinant() - a.determinant()).abs() < 1e-5);
        assert!((h.transform_vector3(Vec3::X).normalize() - (a.transform_vector3(Vec3::X) + b.transform_vector3(Vec3::X)).normalize()).length() < 1e-4);
    }

    #[test]
    fn only_bones() {
        let m = model::load(&file("bones.fbx")).unwrap();
        let r = m.rig.as_ref().unwrap();
        assert_eq!((m.triangles, r.fps, r.bones.len(), r.takes[0].moves), (0, 60.0, 4, (6, 48)));
        // A group between two bones is none.
        assert_eq!(r.bones.iter().map(|b| b.parent).collect::<Vec<_>>(), [None, Some(0), Some(0), Some(2)]);
        assert!((m.max - m.min - Vec3::new(0.1, 1.3, 0.0)).length() < 1e-5, "{} {}", m.min, m.max);
    }

    #[test]
    fn scaled_to_nothing_is_hidden() {
        let text = std::fs::read_to_string(file("many.fbx")).unwrap();
        let (a, b) = text.split_at(text.find("\"Mesh\" {").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.fbx");
        let size = "\"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\",";
        let at = b.find(size).unwrap() + size.len();
        std::fs::write(&p, format!("{a}{}1e-12,1e-12,1e-12{}", &b[..at], &b[at + b[at..].find('\n').unwrap()..])).unwrap();
        for (p, gone) in [(p, true), (file("many.fbx"), false)] {
            let m = model::load(&p).unwrap();
            let f = m.rig.as_ref().unwrap().frame(Some(0), 9).unwrap();
            assert_eq!(m.rig.as_ref().unwrap().pose(&f, &f, 0.0).parts[0].x_axis == glam::Vec4::ZERO, gone);
        }
    }

    /// Maya itself put the joints there: three in a row, under a group ten times as large, each with a scale of its own.
    #[test]
    fn saved_in_another_unit() {
        // Unit, what the unit makes of the scale of the topmost node, and of that of joints that ignore their parent's.
        for (unit, top, alone) in [(1.0, 10.0, 1.0), (0.1, 100.0, 10.0), (100.0, 0.1, 0.01)] {
            let node = |id: u32, name: &str, kind: &str, inherit: u32, at: [f64; 2], turn: f64, s: [f64; 3]| format!("Model: {id}, \"Model::{name}\", \"{kind}\" {{\nVersion: 232\nProperties70: {{\nP: \"InheritType\", \"enum\", \"\", \"\",{inherit}\nP: \"Lcl Translation\", \"Lcl Translation\", \"\", \"A\",{},{},0\nP: \"Lcl Rotation\", \"Lcl Rotation\", \"\", \"A\",0,0,{turn}\nP: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\",{},{},{}\n}}\n}}\n", at[0], at[1], s[0], s[1], s[2]);
            let bone = |id: u32| format!("NodeAttribute: {id}, \"NodeAttribute::\", \"LimbNode\" {{\nTypeFlags: \"Skeleton\"\n}}\n");
            let text = format!("; FBX 7.4.0 project file\nFBXHeaderExtension: {{\nFBXVersion: 7400\n}}\nGlobalSettings: {{\nProperties70: {{\nP: \"UpAxis\", \"int\", \"\", \"\",1\nP: \"UpAxisSign\", \"int\", \"\", \"\",1\nP: \"FrontAxis\", \"int\", \"\", \"\",2\nP: \"FrontAxisSign\", \"int\", \"\", \"\",1\nP: \"CoordAxis\", \"int\", \"\", \"\",0\nP: \"CoordAxisSign\", \"int\", \"\", \"\",1\nP: \"UnitScaleFactor\", \"double\", \"\", \"\",{unit}\nP: \"OriginalUnitScaleFactor\", \"double\", \"\", \"\",1\n}}\n}}\nObjects: {{\n{}{}{}{}{}{}{}}}\nConnections: {{\nC: \"OO\",1,0\nC: \"OO\",2,1\nC: \"OO\",3,2\nC: \"OO\",4,3\nC: \"OO\",12,2\nC: \"OO\",13,3\nC: \"OO\",14,4\n}}\n",
                node(1, "G", "Null", 1, [0.0; 2], 0.0, [top; 3]), node(2, "A", "LimbNode", 1, [1.0, 0.5], 0.0, [2.0; 3]),
                node(3, "B", "LimbNode", 2, [1.0, 0.5], 20.0, [3.0 * alone; 3]), node(4, "C", "LimbNode", 2, [1.0, 0.5], 20.0, [5.0 * alone; 3]), bone(12), bone(13), bone(14));
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("a.fbx");
            std::fs::write(&p, text).unwrap();
            let m = model::load(&p).unwrap();
            let r = m.rig.unwrap();
            let f = r.frame(None, 0).unwrap();
            let at = r.pose(&f, &f, 0.0).bones;
            for (a, b) in at.iter().zip([[0.1, 0.05], [0.3, 0.15], [0.530605, 0.39356]]) {
                assert!((*a - Vec3::new(b[0], b[1], 0.0)).length() < 1e-5, "{unit}: {at:?}");
            }
        }
    }

    /// `CLIO_MAYA`: a list of what Maya says, one to a line: file|frame|"box", or the name of a joint|numbers in metres.
    #[test]
    #[ignore]
    fn like_maya() {
        let text = std::fs::read_to_string(std::env::var("CLIO_MAYA").unwrap()).unwrap();
        let mut last: Option<(String, Model)> = None;
        let mut far: std::collections::BTreeMap<(String, String), (f32, f32, usize)> = Default::default();
        for line in text.lines() {
            let [file, at, what, v] = line.split('|').collect::<Vec<_>>()[..] else { panic!() };
            let v: Vec<f32> = v.split(' ').map(|v| v.parse().unwrap()).collect();
            if last.as_ref().is_none_or(|l| l.0 != file) {
                last = Some((file.into(), model::load(Path::new(file)).unwrap()));
            }
            let m = &last.as_ref().unwrap().1;
            let r = m.rig.as_ref().unwrap();
            let f: f32 = at.parse().unwrap();
            let pose = r.pose(&r.frame(Some(0), f.floor() as i32).unwrap(), &r.frame(Some(0), f.ceil() as i32).unwrap(), f.fract());
            let e = far.entry((file.rsplit('/').next().unwrap().into(), at.into())).or_default();
            if what == "box" {
                if m.triangles > 0 {
                    let (a, b) = around(m, &pose);
                    e.0 = (a - Vec3::from_slice(&v)).abs().max_element().max((b - Vec3::from_slice(&v[3..])).abs().max_element());
                }
            } else if let Some(i) = r.bones.iter().position(|b| m.nodes[b.node as usize].name == what) {
                e.1 = e.1.max((pose.bones[i] - Vec3::from_slice(&v)).length());
                e.2 += 1;
            }
        }
        for (k, v) in far {
            println!("{} {}: outline {:.6} m, {} bones {:.6} m", k.0, k.1, v.0, v.2, v.1);
        }
    }

    /// Exactly around all corners.
    fn around(m: &Model, pose: &Pose) -> (Vec3, Vec3) {
        let mut b = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for (p, w) in m.parts.iter().zip(&pose.parts) {
            let s = &m.meshes[p.mesh as usize];
            for i in s.first as usize..(s.first + s.count) as usize {
                let at = w.transform_point3(bent(m, pose, i));
                b = (b.0.min(at), b.1.max(at));
            }
        }
        b
    }

    /// `CLIO_ANIM`: files, with | between them.
    #[test]
    #[ignore]
    fn real_files() {
        for p in std::env::var("CLIO_ANIM").unwrap().split('|') {
            let t = std::time::Instant::now();
            let m = model::load(Path::new(p)).unwrap();
            let ms = t.elapsed().as_secs_f32() * 1e3;
            println!("{p}: {ms:.1} ms, {} triangles, size {}", m.triangles, m.max - m.min);
            let Some(r) = &m.rig else { println!("  nothing moves"); continue };
            println!("  {} fps, {} bones, {} joints, {} shapes, {:?}", r.fps, r.bones.len(), r.joints.len(), r.shapes.len(), r.takes);
            for (i, k) in r.takes.iter().enumerate() {
                let (mut worst, mut spent, mut n) = (0f32, 0.0, 0);
                for f in (k.start..=k.end).step_by(((k.end - k.start) / 12).max(1) as usize) {
                    let t = std::time::Instant::now();
                    let a = r.frame(Some(i), f).unwrap();
                    spent += t.elapsed().as_secs_f32() * 1e3;
                    n += 1;
                    let _ = a;
                    worst = worst.max(far(Path::new(p), &m, Some(i), f));
                }
                let (f, t) = (r.frame(Some(i), k.start).unwrap(), std::time::Instant::now());
                let pose = r.pose(&f, &f, 0.0);
                if let Some(d) = &m.deform {
                    let mut b = (Vec3::INFINITY, Vec3::NEG_INFINITY);
                    for (c, id) in m.corners.iter().zip(&d.ids).filter(|c| *c.1 != STILL) {
                        let (x, y) = (d.links[*id as usize][0] as usize, d.links[*id as usize + 1][0] as usize);
                        let at: Vec3 = d.weights[x..y].iter().map(|w| pose.joints[w.joint as usize].transform_point3(c.pos.into()) * w.share).sum();
                        b = (b.0.min(at), b.1.max(at));
                    }
                    println!("  really {} to {}; stored {} to {}", b.0, b.1, m.min, m.max);
                }
                println!("  {}: at most {worst} m beside ufbx; a frame {:.2} ms, a pose {:.2} ms; around it {} to {}", k.name, spent / n as f32, t.elapsed().as_secs_f32() * 1e3, pose.min, pose.max);
            }
        }
    }
}

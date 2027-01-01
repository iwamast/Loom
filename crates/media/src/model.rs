//! A model as the viewer window needs it: with its nodes, names and material slots, each mesh stored once in its own
//! space. `mesh` puts everything together into one list instead, which is all that a small picture needs.
use crate::anim::{self, Deform, Rig, STILL};
use crate::roles::{self, Job, Role};
use anyhow::{Result, anyhow, bail};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
use std::ops::Range;
use std::path::Path;

/// A corner of a triangle. `nrm` holds the normal as an octahedron in twice 14 bits; bit 28 + i is set when the side
/// opposite corner i of the triangle is an edge of the original polygon.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Corner {
    pub pos: [f32; 3],
    pub nrm: u32,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub parent: Option<u32>,
    /// To the parent.
    pub local: Mat4,
}

/// Triangles that share a material slot, in corners from the start of their mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub slot: u32,
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    /// Its corners in `Model::corners`.
    pub first: u32,
    pub count: u32,
    pub groups: Vec<Group>,
    /// As authored.
    pub vertices: u32,
    pub uv_sets: u32,
    pub colors: bool,
    /// Vertices with a normal that has no length.
    pub blunt: u32,
}

/// A mesh at a place.
#[derive(Clone, Debug)]
pub struct Part {
    pub node: u32,
    pub mesh: u32,
    /// From the mesh to the world.
    pub world: Mat4,
    /// Material of each slot, as a place in `Model::materials`.
    pub materials: Vec<u32>,
    pub job: Job,
    /// Around it, and the point around which Maya turns it, in the world.
    pub min: Vec3,
    pub max: Vec3,
    pub pivot: Option<Vec3>,
}

/// How much there is to see.
#[derive(Clone, Debug, PartialEq)]
pub struct Count {
    pub parts: u32,
    /// As authored, with everything counted as often as it is placed.
    pub vertices: u64,
    pub triangles: u64,
    pub materials: u32,
    pub uv_sets: u32,
    pub blunt: u64,
    pub min: Vec3,
    pub max: Vec3,
}

/// A picture as a model names it. Which file it is, somebody else has to find out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    /// From the folder of the model.
    pub rel: String,
    /// On the computer where it was made.
    pub abs: String,
}

/// Pictures are places in `Model::textures`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    pub name: String,
    /// In linear light, if anything is said about it.
    pub color: Option<[f32; 3]>,
    pub base: Option<u32>,
    /// What cuts holes. Often the same picture, for its alpha channel.
    pub cut: Option<u32>,
}

pub struct Model {
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub parts: Vec<Part>,
    pub materials: Vec<Material>,
    /// Each only once.
    pub textures: Vec<Named>,
    /// Unindexed triangles.
    pub corners: Vec<Corner>,
    /// Curves, in straight pieces, in the world. They belong to the only part.
    pub lines: Vec<[[f32; 3]; 2]>,
    /// How many they were.
    pub curves: u32,
    /// Points that belong to nothing. Theirs is the only part too.
    pub dots: crate::geo::Dots,
    /// Of the first UV set, one for each corner, or empty if there is none.
    pub uvs: Vec<[f32; 2]>,
    /// The same for vertex colours, which are only read on request.
    pub colors: Vec<[u8; 4]>,
    /// The same for where pictures run to the right, see `tangent`. 0 where the file does not say it.
    pub tangents: Vec<u32>,
    /// Levels of detail, if there are any. What follows is about the first one.
    pub levels: Vec<u32>,
    pub uv_sets: u32,
    /// In the world.
    pub min: Vec3,
    pub max: Vec3,
    pub vertices: u64,
    pub triangles: u64,
    /// Positions are in metres. OBJ files do not say which unit they use.
    pub meters: bool,
    /// If it has bones, or anything that moves.
    pub rig: Option<Rig>,
    /// If anything changes its shape.
    pub deform: Option<Deform>,
}

impl Part {
    pub fn seen(&self, level: u32) -> bool {
        !self.job.solid && self.job.levels.contains(&level)
    }
}

impl Model {
    pub fn count(&self, level: u32) -> Count {
        let mut c = Count { parts: 0, vertices: 0, triangles: 0, materials: 0, uv_sets: 0, blunt: 0, min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };
        let mut used = std::collections::HashSet::<u32>::new();
        for p in self.parts.iter().filter(|p| p.seen(level)) {
            let m = &self.meshes[p.mesh as usize];
            c.parts += 1;
            c.vertices += m.vertices as u64;
            c.triangles += m.count as u64 / 3;
            c.uv_sets = c.uv_sets.max(m.uv_sets);
            c.blunt += m.blunt as u64;
            (c.min, c.max) = (c.min.min(p.min), c.max.max(p.max));
            used.extend(&p.materials);
        }
        c.materials = used.len() as u32;
        c
    }
}

const ROOM: f32 = 8191.0;

pub fn pack(n: Vec3, edges: u32) -> u32 {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-20);
    let (mut x, mut y) = (n.x, n.y);
    if n.z < 0.0 {
        (x, y) = ((1.0 - n.y.abs()) * if n.x < 0.0 { -1.0 } else { 1.0 }, (1.0 - n.x.abs()) * if n.y < 0.0 { -1.0 } else { 1.0 });
    }
    let q = |v: f32| ((v * ROOM).round() + ROOM) as u32 & 0x3fff;
    q(x) | q(y) << 14 | edges << 28
}

/// Three at a time. A corner without a normal gets that of its triangle.
fn triangle(p: [Vec3; 3], n: [Vec3; 3], edges: u32) -> [Corner; 3] {
    let flat = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
    std::array::from_fn(|i| {
        let n = n[i].normalize_or_zero();
        Corner { pos: p[i].into(), nrm: pack(if n == Vec3::ZERO { flat } else { n }, edges) }
    })
}

pub fn load(path: &Path) -> Result<Model> {
    load_with(path, false)
}

/// The vertex colours of a model, as `load_with` puts them into it.
pub fn colors(path: &Path) -> Result<Vec<[u8; 4]>> {
    if crate::geo::is_geo(path) {
        return Ok(load_geo(path, true)?.colors);
    }
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj")) {
        return Ok(load_obj(path, true)?.colors);
    }
    let scene = ufbx::load_memory(&std::fs::read(path)?, opts()).map_err(|e| anyhow!("ufbx: {}", e.description))?;
    Ok(shapes(&scene, true, false)?.0.colors)
}

/// The shape alone, with the tangents that are in the file.
pub(crate) fn with_tangents(path: &Path) -> Result<Model> {
    if crate::geo::is_geo(path) {
        return load_geo(path, false);
    }
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj")) {
        return load_obj(path, false);
    }
    let scene = ufbx::load_memory(&std::fs::read(path)?, opts()).map_err(|e| anyhow!("ufbx: {}", e.description))?;
    Ok(shapes(&scene, false, true)?.0)
}

pub fn load_with(path: &Path, colors: bool) -> Result<Model> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut m = match ext.as_str() {
        "fbx" => load_fbx(path, colors)?,
        "obj" => load_obj(path, colors)?,
        _ if crate::geo::is_geo(path) => load_geo(path, colors)?,
        _ => bail!("unsupported: {ext}"),
    };
    if m.lines.is_empty() && m.dots.all.is_empty() && m.parts.iter().all(|p| m.meshes[p.mesh as usize].count == 0) {
        // Only bones: they are all there is to see.
        if let Some(r) = m.rig.as_ref().filter(|r| !r.bones.is_empty()) {
            let f = r.frame((!r.takes.is_empty()).then_some(0), r.takes.first().map_or(0, |t| t.start))?;
            let p = r.pose(&f, &f, 0.0);
            if !(p.min.is_finite() && p.max.is_finite()) {
                bail!("座標に数でない値があります");
            }
            (m.min, m.max) = (p.min, p.max);
            return Ok(m);
        }
        bail!("三角形がありません");
    }
    for p in &mut m.parts {
        let c = &m.meshes[p.mesh as usize];
        (p.min, p.max) =
        m.corners[c.first as usize..(c.first + c.count) as usize].par_iter().with_min_len(1 << 14)
            .map(|c| p.world.transform_point3(c.pos.into())).map(|p| (p, p))
            .reduce(|| (Vec3::INFINITY, Vec3::NEG_INFINITY), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    }
    for p in m.lines.as_flattened().iter().chain(m.dots.all.iter().map(|d| &d.pos)) {
        let (p, at) = (Vec3::from(*p), &mut m.parts[0]);
        (at.min, at.max) = (at.min.min(p), at.max.max(p));
    }
    if !m.parts.iter().any(|p| !p.job.solid && m.meshes[p.mesh as usize].colors) {
        m.colors = vec![]; // nothing but white
    }
    let c = m.count(0);
    (m.min, m.max, m.vertices, m.triangles, m.uv_sets) = (c.min, c.max, c.vertices, c.triangles, c.uv_sets);
    if !(m.min.is_finite() && m.max.is_finite()) || m.corners.par_iter().any(|c| c.pos.iter().any(|v| !v.is_finite())) || m.lines.as_flattened().as_flattened().iter().chain(m.dots.all.iter().flat_map(|d| &d.pos)).any(|v| !v.is_finite()) {
        bail!("座標に数でない値があります");
    }
    Ok(m)
}

pub(crate) fn mat(m: &ufbx::Matrix) -> Mat4 {
    let c = |v: ufbx::Vec3, w: f32| glam::vec4(v.x as f32, v.y as f32, v.z as f32, w);
    let col = |x, y, z| ufbx::Vec3 { x, y, z };
    Mat4::from_cols(c(col(m.m00, m.m10, m.m20), 0.0), c(col(m.m01, m.m11, m.m21), 0.0), c(col(m.m02, m.m12, m.m22), 0.0), c(col(m.m03, m.m13, m.m23), 1.0))
}

/// Its place among the others.
fn note(all: &mut Vec<Named>, t: Named) -> Option<u32> {
    if t.rel.is_empty() && t.abs.is_empty() {
        return None;
    }
    Some(all.iter().position(|x| *x == t).unwrap_or_else(|| {
        all.push(t);
        all.len() - 1
    }) as u32)
}

pub(crate) fn fbx_material(m: &ufbx::Material, all: &mut Vec<Named>) -> Material {
    let mut picture = |maps: [&ufbx::MaterialMap; 2]| {
        let t = maps.into_iter().filter(|m| m.texture_enabled).find_map(|m| m.texture.as_ref())?;
        // Layers and nodes: the first file below them.
        let t = t.file_textures.first().unwrap_or(t);
        let abs = if t.absolute_filename.is_empty() { &t.filename } else { &t.absolute_filename };
        note(all, Named { rel: t.relative_filename.to_string(), abs: abs.to_string() })
    };
    let base = picture([&m.pbr.base_color, &m.fbx.diffuse_color]);
    let cut = picture([&m.pbr.opacity, &m.fbx.transparency_color]);
    let (c, f) = (&m.pbr.base_color, &m.pbr.base_factor);
    let f = if f.has_value { f.value_vec4.x } else { 1.0 };
    let v = c.value_vec4;
    Material { name: m.element.name.to_string(), color: c.has_value.then(|| [v.x, v.y, v.z].map(|v| (v * f).clamp(0.0, 1.0) as f32)), base, cut }
}

fn opts<'a>() -> ufbx::LoadOpts<'a> {
    ufbx::LoadOpts {
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.0,
        ignore_animation: true,
        ignore_embedded: true,
        generate_missing_normals: true,
        ..Default::default()
    }
}

fn load_fbx(path: &Path, colors: bool) -> Result<Model> {
    let data = std::fs::read(path)?;
    let scene = ufbx::load_memory(&data, opts()).map_err(|e| anyhow!("ufbx: {}", e.description))?;
    if !anim::any(&scene) {
        drop(data);
        return Ok(shapes(&scene, colors, false)?.0);
    }
    // What moves is read beside that: without shapes it is quick.
    let (m, moving) = rayon::join(|| shapes(&scene, colors, false), || anim::scene(&data, opts()));
    drop(data);
    let (mut m, ids, meshes) = m?;
    let (rig, deform) = anim::rig(&m, &scene, moving?, ids, &meshes)?;
    if !(rig.takes.is_empty() && rig.bones.is_empty() && deform.is_none()) {
        (m.rig, m.deform) = (Some(rig), deform);
    }
    Ok(m)
}

/// Also which vertex of its mesh each corner is of, if any mesh changes its shape, and which mesh of the file each is.
fn shapes(scene: &ufbx::SceneRoot, colors: bool, tangents: bool) -> Result<(Model, Vec<u32>, Vec<u32>)> {
    let nodes = scene.nodes.iter().map(|n| Node {
        name: n.element.name.to_string(),
        parent: n.parent.as_ref().map(|p| p.element.typed_id),
        local: mat(&n.node_to_parent),
    }).collect();
    let mut m = Model {
        nodes, meshes: vec![], parts: vec![], corners: vec![], uvs: vec![], colors: vec![], lines: vec![], curves: 0, dots: Default::default(), tangents: vec![], levels: vec![], uv_sets: 0, vertices: 0, triangles: 0, meters: true, min: Vec3::ZERO, max: Vec3::ZERO,
        materials: vec![], textures: vec![], rig: None, deform: None,
    };
    let (mut ids, mut order) = (vec![], vec![]);
    // What only stops things, or is seen from afar, is often hidden in the file.
    let roles = roles::of(scene);
    let all: Vec<&ufbx::Node> = scene.nodes.iter().zip(&roles).filter(|(n, r)| n.mesh.is_some() && (n.visible || r.0 != Role::Shown)).map(|n| &**n.0).collect();
    let (jobs, levels) = roles::jobs(&all.iter().map(|n| roles[n.element.typed_id as usize].clone()).collect::<Vec<_>>());
    m.levels = levels;
    let bends = all.iter().filter_map(|n| n.mesh.as_ref()).any(|m| anim::deforms(m));
    let mended = anim::mended(scene);
    let mut place = vec![None; scene.meshes.len()];
    let mut used = std::collections::BTreeSet::new();
    for (node, job) in all.into_iter().zip(jobs) {
        let mesh = node.mesh.as_ref().unwrap();
        let id = mesh.element.typed_id as usize;
        let at = *place[id].get_or_insert_with(|| {
            m.meshes.push(Mesh { name: mesh.element.name.to_string(), first: 0, count: 0, groups: vec![], vertices: mesh.num_vertices as u32, uv_sets: mesh.uv_sets.len() as u32, colors: mesh.vertex_color.exists, blunt: 0 });
            order.push(id as u32);
            m.meshes.len() as u32 - 1
        });
        let materials: Vec<u32> = node.materials.iter().filter(|_| !job.solid).map(|m| m.element.typed_id).collect();
        used.extend(materials.iter().copied());
        let world = anim::placed(node, &mended);
        let own = anim::standing(node, &mended);
        m.parts.push(Part { node: node.element.typed_id, mesh: at, world: mat(&world), materials, pivot: Some(roles::pivot(node, own)).filter(|_| !job.solid), job, min: Vec3::ZERO, max: Vec3::ZERO });
        m.uv_sets = m.uv_sets.max(mesh.uv_sets.len() as u32);
    }
    // Only those that are on something, in their old order.
    let used: Vec<u32> = used.into_iter().collect();
    m.materials = used.iter().map(|&i| fbx_material(&scene.materials[i as usize], &mut m.textures)).collect();
    m.parts.iter_mut().flat_map(|p| &mut p.materials).for_each(|i| *i = used.binary_search(i).unwrap() as u32);
    let uvs = m.uv_sets > 0;
    for (id, at) in place.iter().enumerate() {
        let Some(at) = *at else { continue };
        let mesh = &scene.meshes[id];
        let first = m.corners.len();
        let bent = anim::deforms(mesh);
        let slots = mesh.material_parts.iter().map(|p| p.num_faces).sum::<usize>() == mesh.num_faces;
        let mut groups = vec![];
        let mut blunt = false;
        for slot in 0..if slots { mesh.material_parts.len() } else { 1 } {
            let n = if slots { mesh.material_parts[slot].num_faces } else { mesh.num_faces };
            let start = m.corners.len();
            const STEP: usize = 1 << 13;
            let done: Vec<_> = (0..n.div_ceil(STEP)).into_par_iter().map(|c| {
                let mesh = &scene.meshes[id];
                let (mut out, mut uv, mut of, mut tri, mut col, mut tan, mut blunt) = (vec![], vec![], vec![], vec![], vec![], vec![], false);
                for f in c * STEP..((c + 1) * STEP).min(n) {
                    let f = if slots { mesh.material_parts[slot].face_indices[f] as usize } else { f };
                    let face = mesh.faces[f];
                    let n = ufbx::triangulate_face_vec(&mut tri, mesh, face) as usize;
                    for t in tri[..n * 3].chunks_exact(3) {
                        let v = |v: ufbx::Vec3| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
                        let t: [u32; 3] = [t[0], t[1], t[2]];
                        let e = crate::mesh::edges(t.map(|i| (i - face.index_begin) as usize), face.num_indices as usize);
                        let nrm = t.map(|i| if mesh.vertex_normal.exists { v(mesh.vertex_normal[i as usize]) } else { Vec3::ZERO });
                        blunt |= nrm.iter().any(|n| n.length_squared() < 1e-24);
                        let c = triangle(t.map(|i| v(mesh.vertex_position[i as usize])), nrm, e);
                        out.extend(c);
                        if tangents && mesh.vertex_uv.exists {
                            let uv = t.map(|i| { let u = mesh.vertex_uv[i as usize]; [u.x as f32, u.y as f32] });
                            tan.extend([0, 1, 2].map(|k| {
                                let i = t[k] as usize;
                                let up = mesh.vertex_bitangent.exists.then(|| v(mesh.vertex_bitangent[i])).filter(|u| u.length_squared() > 1e-12);
                                if mesh.vertex_tangent.exists { crate::tangent::said(v(mesh.vertex_tangent[i]), up, &c, &uv, k) } else { 0 }
                            }));
                        } else if tangents {
                            tan.extend([0; 3]);
                        }
                        if bent {
                            of.extend(t.map(|i| mesh.vertex_indices[i as usize]));
                        }
                        if uvs {
                            uv.extend(t.map(|i| if mesh.vertex_uv.exists { let u = mesh.vertex_uv[i as usize]; [u.x as f32, u.y as f32] } else { [f32::NAN; 2] }));
                        }
                        if colors {
                            // White, as Unreal Engine has it, where the others have some.
                            col.extend(t.map(|i| if mesh.vertex_color.exists { let c = mesh.vertex_color[i as usize]; [c.x, c.y, c.z, c.w].map(byte) } else { [255; 4] }));
                        }
                    }
                }
                (out, uv, of, col, tan, blunt)
            }).collect();
            for (c, u, o, col, tan, b) in done {
                m.tangents.extend(tan);
                m.colors.extend(col);
                blunt |= b;
                m.corners.extend(c);
                m.uvs.extend(u);
                ids.extend(o);
            }
            if bends {
                ids.resize(m.corners.len(), STILL);
            }
            if m.corners.len() > start {
                groups.push(Group { slot: slot as u32, first: (start - first) as u32, count: (m.corners.len() - start) as u32 });
            }
        }
        limit(m.corners.len())?;
        let to = &mut m.meshes[at as usize];
        (to.first, to.count, to.groups) = (first as u32, (m.corners.len() - first) as u32, groups);
        // Normals that `ufbx` made itself are missing in the file, which is not the same.
        if blunt && !mesh.generated_normals {
            to.blunt = blunt_vertices(mesh);
        }
    }
    Ok((m, ids, order))
}

fn byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn blunt_vertices(m: &ufbx::Mesh) -> u32 {
    let mut v: Vec<u32> = (0..m.num_indices).filter(|&i| { let n = m.vertex_normal[i]; n.x * n.x + n.y * n.y + n.z * n.z < 1e-24 }).map(|i| m.vertex_indices[i]).collect();
    v.sort_unstable();
    v.dedup();
    v.len() as u32
}

fn limit(corners: usize) -> Result<()> {
    if corners > u32::MAX as usize {
        bail!("三角形が多すぎます");
    }
    Ok(())
}

fn load_obj(path: &Path, colors: bool) -> Result<Model> {
    let file = path.to_path_buf();
    let lines = std::thread::spawn(move || obj_lines(&file));
    let opts = tobj::LoadOptions { triangulate: false, ..Default::default() };
    // A missing .mtl must not fail the mesh.
    let mut r = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (models, _) = tobj::load_obj_buf(&mut r, &opts, |_| Ok(Default::default()))?;
    let mut m = Model {
        nodes: vec![], meshes: vec![], parts: vec![], corners: vec![], uvs: vec![], colors: vec![], lines: vec![], curves: 0, dots: Default::default(), tangents: vec![], levels: vec![], uv_sets: models.iter().any(|m| !m.mesh.texcoord_indices.is_empty()) as u32,
        vertices: 0, triangles: 0, meters: false, min: Vec3::ZERO, max: Vec3::ZERO, materials: vec![], textures: vec![], rig: None, deform: None,
    };
    // First and last corner of each run of faces with one material, by the number of its first face.
    let mut at_face = 0;
    let mut starts: Vec<Vec<(usize, usize)>> = vec![];
    let (jobs, levels) = roles::jobs(&models.iter().map(|m| roles::named(&m.name)).collect::<Vec<_>>());
    m.levels = levels;
    let colors = colors && models.iter().any(|m| !m.mesh.vertex_color.is_empty());
    for (tobj::Model { mesh, name }, job) in models.into_iter().zip(jobs) {
        let mut blunt = std::collections::HashSet::new();
        let at = |v: &[f32], i: usize| v.get(i * 3..i * 3 + 3).map(Vec3::from_slice);
        // No arities means that every face is a triangle.
        let faces = if mesh.face_arities.is_empty() { mesh.indices.len() / 3 } else { mesh.face_arities.len() };
        let (first, mut begin) = (m.corners.len(), 0);
        // Where the corners of each face begin.
        let mut places = vec![(at_face, first)];
        for f in 0..faces {
            let n = mesh.face_arities.get(f).map_or(3, |&n| n as usize);
            for i in 2..n {
                let tri = [0, i - 1, i];
                let (mut p, mut nrm) = ([Vec3::ZERO; 3], [Vec3::ZERO; 3]);
                for (j, c) in tri.into_iter().enumerate() {
                    let k = begin + c;
                    p[j] = mesh.indices.get(k).and_then(|&p| at(&mesh.positions, p as usize)).ok_or_else(|| anyhow!("bad index"))?;
                    let said = mesh.normal_indices.get(k).and_then(|&n| at(&mesh.normals, n as usize));
                    nrm[j] = said.unwrap_or_default();
                    if said.is_some_and(|n| n.length_squared() < 1e-24) {
                        blunt.insert(mesh.indices[k]);
                    }
                    if colors {
                        m.colors.push(at(&mesh.vertex_color, mesh.indices[k] as usize).map_or([255; 4], |c| [c.x, c.y, c.z, 1.0].map(|v| byte(v as f64))));
                    }
                    if m.uv_sets > 0 {
                        let uv = mesh.texcoord_indices.get(k).map(|&i| i as usize * 2).and_then(|i| Some([*mesh.texcoords.get(i)?, *mesh.texcoords.get(i + 1)?]));
                        m.uvs.push(uv.unwrap_or([f32::NAN; 2]));
                    }
                }
                m.corners.extend(triangle(p, nrm, crate::mesh::edges(tri, n)));
            }
            begin += n;
            places.push((at_face + f + 1, m.corners.len()));
        }
        limit(m.corners.len())?;
        let (count, id) = ((m.corners.len() - first) as u32, m.meshes.len() as u32);
        m.nodes.push(Node { name: name.clone(), parent: None, local: Mat4::IDENTITY });
        m.meshes.push(Mesh { name, first: first as u32, count, groups: vec![Group { slot: 0, first: 0, count }], vertices: mesh.positions.len() as u32 / 3, uv_sets: !mesh.texcoord_indices.is_empty() as u32, colors: !mesh.vertex_color.is_empty(), blunt: blunt.len() as u32 });
        m.parts.push(Part { node: id, mesh: id, world: Mat4::IDENTITY, materials: vec![], job, min: Vec3::ZERO, max: Vec3::ZERO, pivot: None });
        at_face += faces;
        starts.push(places);
    }
    if let Ok(Ok(l)) = lines.join() {
        // If it was not read the same way, nothing is known about which face has what.
        if l.faces == at_face && !l.names.is_empty() {
            for (i, places) in starts.into_iter().enumerate() {
                sort_by_material(&mut m, i, &places, &l.runs);
            }
        }
        (m.materials, m.textures) = obj_looks(path, l);
    }
    Ok(m)
}

/// Houdini's names are paths; the last word is what one knows them by.
pub(crate) fn geo_materials(g: &crate::geo::Geo) -> Vec<Material> {
    let last = |n: &str| n.rsplit(['/', '.']).next().unwrap_or(n).trim_end_matches('\'').to_string();
    g.materials.iter().map(|n| Material { name: last(n), ..Default::default() }).collect()
}

fn load_geo(path: &Path, colors: bool) -> Result<Model> {
    let mut g = crate::geo::load(path)?;
    let mut m = Model {
        nodes: vec![], meshes: vec![], parts: vec![], corners: vec![], uvs: vec![], colors: vec![], lines: vec![], curves: 0, dots: Default::default(), tangents: vec![], levels: vec![], uv_sets: !g.uvs.is_empty() as u32,
        vertices: 0, triangles: 0, meters: true, min: Vec3::ZERO, max: Vec3::ZERO, materials: geo_materials(&g), textures: vec![], rig: None, deform: None,
    };
    m.corners.reserve(g.at.len() * 3 / 2);
    for (tri, edges) in g.triangles() {
        m.corners.extend(triangle(tri.map(|c| g.points[g.at[c] as usize].into()), tri.map(|c| g.nrm[c].into()), edges));
        if m.uv_sets > 0 {
            m.uvs.extend(tri.map(|c| g.uvs[c]));
        }
        if colors && !g.colors.is_empty() {
            m.colors.extend(tri.map(|c| g.colors[c]));
        }
    }
    limit(m.corners.len())?;
    (m.lines, m.curves, m.dots) = (std::mem::take(&mut g.lines), g.curves, std::mem::take(&mut g.dots));
    let (name, count) = (path.file_name().unwrap_or_default().to_string_lossy().split('.').next().unwrap_or_default().to_string(), m.corners.len() as u32);
    let groups = if g.slots.is_empty() { vec![Group { slot: 0, first: 0, count }] } else { g.groups().into_iter().map(|(slot, r)| Group { slot, first: r.start, count: r.end - r.start }).collect() };
    m.nodes.push(Node { name: name.clone(), parent: None, local: Mat4::IDENTITY });
    m.meshes.push(Mesh { name, first: 0, count, groups, vertices: g.points.len() as u32, uv_sets: m.uv_sets, colors: !g.colors.is_empty(), blunt: 0 });
    let job = roles::jobs(&[roles::named("")]).0.remove(0);
    m.parts.push(Part { node: 0, mesh: 0, world: Mat4::IDENTITY, materials: (0..m.materials.len() as u32).collect(), job, min: Vec3::ZERO, max: Vec3::ZERO, pivot: None });
    Ok(m)
}

/// What the reader for the shape leaves out.
#[derive(Default)]
pub(crate) struct ObjLines {
    names: Vec<String>,
    /// First face and its material.
    pub runs: Vec<(usize, u32)>,
    pub faces: usize,
    libs: Vec<String>,
}

pub(crate) fn obj_lines(path: &Path) -> std::io::Result<ObjLines> {
    use std::io::BufRead;
    let mut r = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (mut line, mut out, mut known) = (vec![], ObjLines::default(), std::collections::HashMap::<Vec<u8>, u32>::new());
    while r.read_until(b'\n', &mut line)? > 0 {
        let l = line.trim_ascii();
        if matches!(l, [b'f' | b'l', b' ' | b'\t', ..]) {
            out.faces += 1;
        } else if let Some(n) = l.strip_prefix(b"usemtl ") {
            let n = n.trim_ascii();
            let id = *known.entry(n.to_vec()).or_insert_with(|| {
                out.names.push(String::from_utf8_lossy(n).into_owned());
                out.names.len() as u32 - 1
            });
            out.runs.push((out.faces, id));
        } else if let Some(n) = l.strip_prefix(b"mtllib ") {
            out.libs.push(String::from_utf8_lossy(n.trim_ascii()).into_owned());
        }
        line.clear();
    }
    Ok(out)
}

/// Puts the triangles of a mesh together by their materials. `places`: number of each face, and its first corner.
fn sort_by_material(m: &mut Model, mesh: usize, places: &[(usize, usize)], runs: &[(usize, u32)]) {
    let (first, last) = (places[0].0, places[places.len() - 1].0);
    let at = |face: usize| places[face - first].1;
    // Those before the first name have none: they go with the first material.
    let mut from = first;
    let mut parts: Vec<(u32, Range<usize>)> = vec![];
    let mut id = runs[..runs.partition_point(|r| r.0 <= first)].last().map_or(0, |r| r.1);
    for r in runs.iter().filter(|r| r.0 > first && r.0 < last).chain([&(last, 0)]) {
        if r.0 > from {
            parts.push((id, at(from)..at(r.0)));
        }
        (from, id) = *r;
    }
    let start = m.meshes[mesh].first as usize;
    if parts.windows(2).any(|p| p[0].0 > p[1].0) {
        parts.sort_by_key(|p| p.0);
        let take = |v: &mut Vec<Corner>| parts.iter().flat_map(|p| v[p.1.clone()].iter().copied()).collect::<Vec<_>>();
        let sorted = take(&mut m.corners);
        m.corners[start..start + sorted.len()].copy_from_slice(&sorted);
        if !m.uvs.is_empty() {
            let sorted: Vec<_> = parts.iter().flat_map(|p| m.uvs[p.1.clone()].iter().copied()).collect();
            m.uvs[start..start + sorted.len()].copy_from_slice(&sorted);
        }
        if !m.colors.is_empty() {
            let sorted: Vec<_> = parts.iter().flat_map(|p| m.colors[p.1.clone()].iter().copied()).collect();
            m.colors[start..start + sorted.len()].copy_from_slice(&sorted);
        }
    }
    let (mut groups, mut used, mut to) = (Vec::<Group>::new(), vec![], 0);
    for (id, r) in parts.into_iter().filter(|p| !p.1.is_empty()) {
        if used.last() != Some(&id) {
            groups.push(Group { slot: used.len() as u32, first: to, count: 0 });
            used.push(id);
        }
        groups.last_mut().unwrap().count += r.len() as u32;
        to += r.len() as u32;
    }
    m.meshes[mesh].groups = groups;
    m.parts[mesh].materials = used;
}

/// Looks for the materials in the files that the model names.
pub(crate) fn obj_looks(path: &Path, l: ObjLines) -> (Vec<Material>, Vec<Named>) {
    let (mut known, mut all) = (std::collections::HashMap::new(), vec![]);
    for lib in &l.libs {
        if let Ok(b) = std::fs::read(path.with_file_name("").join(lib.replace('\\', "/"))) {
            mtl(&String::from_utf8_lossy(&b), &mut known, &mut all);
        }
    }
    let m = l.names.into_iter().map(|n| known.remove(&n).unwrap_or(Material { name: n, ..Default::default() })).collect();
    (m, all)
}

fn mtl(text: &str, out: &mut std::collections::HashMap<String, Material>, all: &mut Vec<Named>) {
    let mut now: Option<Material> = None;
    // Options come before the name of the file, which may have spaces in it.
    let file = |mut v: &str| {
        while v.starts_with('-') {
            let (o, rest) = v.split_once(char::is_whitespace)?;
            let most = match o { "-o" | "-s" | "-t" => 3, "-mm" => 2, _ => 1 };
            v = rest.trim_start();
            for i in 0..most {
                let Some((w, rest)) = v.split_once(char::is_whitespace) else { break };
                if i > 0 && w.parse::<f32>().is_err() {
                    break;
                }
                v = rest.trim_start();
            }
        }
        let far = v.starts_with(['/', '\\']) || v.as_bytes().get(1) == Some(&b':');
        Some(if far { Named { abs: v.into(), ..Default::default() } } else { Named { rel: v.into(), ..Default::default() } })
    };
    for line in text.lines() {
        let Some((key, v)) = line.trim().split_once(char::is_whitespace) else { continue };
        let v = v.trim();
        if key == "newmtl" {
            out.extend(now.replace(Material { name: v.into(), ..Default::default() }).map(|m| (m.name.clone(), m)));
            continue;
        }
        let Some(m) = &mut now else { continue };
        match key {
            "Kd" => {
                let c: Vec<f32> = v.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                m.color = match c[..] { [r, g, b, ..] => Some([r, g, b]), [v] => Some([v; 3]), _ => None };
            }
            "map_Kd" => m.base = file(v).and_then(|t| note(all, t)),
            "map_d" => m.cut = file(v).and_then(|t| note(all, t)),
            _ => {}
        }
    }
    out.extend(now.map(|m| (m.name.clone(), m)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(v: u32) -> Vec3 {
        let f = |v: u32| (v & 0x3fff) as f32 / ROOM - 1.0;
        let (x, y) = (f(v), f(v >> 14));
        let z = 1.0 - x.abs() - y.abs();
        let t = (-z).max(0.0);
        Vec3::new(x - t.copysign(x), y - t.copysign(y), z).normalize()
    }

    #[test]
    fn normals_survive_packing() {
        for i in 0..2000 {
            let (a, z) = (i as f32 * 2.4, 1.0 - i as f32 / 999.5);
            let r = (1.0 - z * z).max(0.0).sqrt();
            let n = Vec3::new(a.cos() * r, a.sin() * r, z).normalize();
            let p = pack(n, 0b101);
            assert!((unpack(p) - n).length() < 5e-4 && p >> 28 == 0b101, "{n} {}", unpack(p));
        }
    }

    #[test]
    fn obj_like_the_flat_reader() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        std::fs::write(&p, "o a\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nusemtl x\nf 1/1 2/2 3/3 4/1\no b\nv 0 0 2\nv 1 0 2\nv 1 1 2\nusemtl y\nf 5 6 7\n").unwrap();
        let (m, f) = (load(&p).unwrap(), crate::mesh::load(&p, true).unwrap());
        assert_eq!((m.triangles, m.vertices, m.uv_sets, m.parts.len(), m.materials.len(), m.meters), (3, 7, 1, 2, 2, false));
        assert_eq!((m.triangles as usize * 3, m.vertices, m.min, m.max), (f.verts.len(), f.vertices, f.min, f.max));
        assert_eq!(m.nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        for (a, b) in m.corners.iter().zip(&f.verts) {
            assert_eq!((a.pos, a.nrm >> 28), (b.pos, b.edges));
            assert!((unpack(a.nrm) - Vec3::from(b.nrm)).length() < 1e-3);
        }
        std::fs::write(&p, "v 0 0 0\n").unwrap();
        assert!(load(&p).is_err());
    }

    #[test]
    fn obj_with_materials() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        // One object that goes back and forth between two materials, and one that goes on with the last.
        std::fs::write(&p, "mtllib my look.mtl\no a\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nusemtl x\nf 1/1 2/2 3/3 4/1\nusemtl y\nf 1/2 2/2 3/2\nusemtl x\nf 2/3 3/3 4/3\no b\nf 1/1 2/1 3/1\nusemtl z\nf 1/2 2/2 4/2\n").unwrap();
        std::fs::write(d.path().join("my look.mtl"), "newmtl y\nKd 0.5 0.25 1\nmap_Kd -s 2 2 2 -clamp on tex\\wood a.png\nmap_d C:\\t\\m.png\n\nnewmtl x\nKd 1 0 0\n").unwrap();
        let m = load(&p).unwrap();
        assert_eq!(m.materials.iter().map(|m| (m.name.as_str(), m.color, m.base, m.cut)).collect::<Vec<_>>(), [("x", Some([1., 0., 0.]), None, None), ("y", Some([0.5, 0.25, 1.]), Some(0), Some(1)), ("z", None, None, None)]);
        assert_eq!(m.textures, [Named { rel: "tex\\wood a.png".into(), abs: "".into() }, Named { rel: "".into(), abs: "C:\\t\\m.png".into() }]);
        let g = |slot, first, count| Group { slot, first, count };
        assert_eq!((&m.meshes[0].groups[..], &m.parts[0].materials[..]), (&[g(0, 0, 9), g(1, 9, 3)][..], &[0, 1][..]));
        assert_eq!((&m.meshes[1].groups[..], &m.parts[1].materials[..]), (&[g(0, 0, 3), g(1, 3, 3)][..], &[0, 2][..]));
        assert!(m.uvs[6..9].iter().all(|u| *u == [1., 1.]) && m.uvs[9..12].iter().all(|u| *u == [1., 0.]), "{:?}", m.uvs);
        // Without the file there are still the names.
        std::fs::remove_file(d.path().join("my look.mtl")).unwrap();
        let m = load(&p).unwrap();
        assert!(m.materials.len() == 3 && m.textures.is_empty() && m.meshes[0].groups.len() == 2);
    }

    /// `LOOM_MODELS`: a folder of real models that are only read.
    #[test]
    #[ignore]
    fn real_models_like_the_flat_reader() {
        fn walk(d: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else if crate::is_mesh(&p) { out.push(p) }
            }
        }
        let mut v = vec![];
        walk(Path::new(&std::env::var("LOOM_MODELS").unwrap()), &mut v);
        let bad: Vec<_> = v.par_iter().filter_map(|p| {
            let t = std::time::Instant::now();
            let a = load(p);
            let t1 = t.elapsed();
            let b = crate::mesh::load(p, true);
            let t2 = t.elapsed() - t1;
            if t2.as_millis() > 300 {
                eprintln!("{} {t1:?} flat {t2:?}", p.display());
            }
            match (a, b) {
                (Ok(m), Ok(f)) => {
                    let size = (f.max - f.min).length();
                    let same = m.triangles as usize * 3 == f.verts.len() && m.vertices == f.vertices && m.uv_sets == f.uv_sets && m.materials.len() == f.materials as usize && m.parts.len() == f.parts as usize
                        && (m.min - f.min).length() < size * 1e-4 && (m.max - f.max).length() < size * 1e-4;
                    (!same).then(|| format!("{}: {} {} {} {} {}", p.display(), m.triangles * 3, m.vertices, m.uv_sets, m.materials.len(), m.parts.len()) + &format!(" / {} {} {} {} {}", f.verts.len(), f.vertices, f.uv_sets, f.materials, f.parts))
                }
                (Err(_), Err(_)) => None,
                (a, b) => Some(format!("{}: {:?} {:?}", p.display(), a.err(), b.err())),
            }
        }).collect();
        assert!(!v.is_empty() && bad.is_empty(), "{} of {}: {bad:#?}", bad.len(), v.len());
        eprintln!("{} models", v.len());
    }

    /// `LOOM_ABOUT`: a model. What is in it.
    #[test]
    #[ignore]
    fn about() {
        let path = std::env::var("LOOM_ABOUT").unwrap();
        let s = ufbx::load_memory(&std::fs::read(&path).unwrap(), ufbx::LoadOpts { target_axes: ufbx::CoordinateAxes::right_handed_y_up(), target_unit_meters: 1.0, ..Default::default() }).unwrap();
        let m = &s.metadata;
        println!("creator {:?}\nversion {} original {:?} {:?} {:?} latest {:?} {:?} {:?}", &*m.creator, m.version, &*m.original_application.vendor, &*m.original_application.name, &*m.original_application.version, &*m.latest_application.vendor, &*m.latest_application.name, &*m.latest_application.version);
        println!("unit {} axes {:?} {:?}", s.settings.original_unit_meters, s.settings.original_axis_up, s.settings.axes.front);
        for p in m.scene_props.props.iter() { println!("  {} = {:?}", &*p.name, &*p.value_str); }
        println!("skins {} bones {} stacks {} textures {} blend {}", s.skin_deformers.len(), s.bones.len(), s.anim_stacks.len(), s.textures.len(), s.blend_deformers.len());
        let m = load(path.as_ref()).unwrap();
        println!("{} triangles {} vertices {:?} to {:?} size {:?}\nmaterials {:#?}\ntextures {:#?}", m.triangles, m.vertices, m.min, m.max, m.max - m.min, m.materials, m.textures);
        for p in &m.parts { println!("  part {:?} visible mesh {} triangles {:?} pivot {:?} at {:?}", m.nodes[p.node as usize].name, m.meshes[p.mesh as usize].count / 3, p.job, p.pivot, p.world); }
    }
}

//! A model as the viewer window needs it: with its nodes, names and material slots, each mesh stored once in its own
//! space. `mesh` puts everything together into one list instead, which is all that a small picture needs.
use anyhow::{Result, anyhow, bail};
use glam::{Mat4, Vec3};
use rayon::prelude::*;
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
}

pub struct Model {
    pub nodes: Vec<Node>,
    pub meshes: Vec<Mesh>,
    pub parts: Vec<Part>,
    /// Names.
    pub materials: Vec<String>,
    /// Unindexed triangles.
    pub corners: Vec<Corner>,
    /// Of the first UV set, one for each corner, or empty if there is none.
    pub uvs: Vec<[f32; 2]>,
    pub uv_sets: u32,
    /// In the world.
    pub min: Vec3,
    pub max: Vec3,
    /// As authored, with everything counted as often as it is placed.
    pub vertices: u64,
    pub triangles: u64,
    /// Positions are in metres. OBJ files do not say which unit they use.
    pub meters: bool,
}

/// What a name says about a mesh by the rules of Unreal Engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Shown,
    Collision,
    /// A level of detail; 0 is the full one.
    Lod(u32),
}

pub fn role(name: &str) -> Role {
    let up = name.to_ascii_uppercase();
    if ["UCX_", "UBX_", "USP_", "UCP_"].iter().any(|p| up.starts_with(p)) {
        return Role::Collision;
    }
    up.rsplit_once("_LOD").and_then(|(_, n)| n.parse().ok()).map_or(Role::Shown, Role::Lod)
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
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut m = match ext.as_str() {
        "fbx" => load_fbx(path)?,
        "obj" => load_obj(path)?,
        _ => bail!("unsupported: {ext}"),
    };
    if m.parts.iter().all(|p| m.meshes[p.mesh as usize].count == 0) {
        bail!("三角形がありません");
    }
    (m.min, m.max) = m.parts.iter().map(|p| {
        let c = m.meshes[p.mesh as usize].clone();
        m.corners[c.first as usize..(c.first + c.count) as usize].par_iter().with_min_len(1 << 14)
            .map(|c| p.world.transform_point3(c.pos.into())).map(|p| (p, p))
            .reduce(|| (Vec3::INFINITY, Vec3::NEG_INFINITY), |a, b| (a.0.min(b.0), a.1.max(b.1)))
    }).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    if !(m.min.is_finite() && m.max.is_finite()) || m.corners.par_iter().any(|c| c.pos.iter().any(|v| !v.is_finite())) {
        bail!("座標に数でない値があります");
    }
    m.triangles = m.parts.iter().map(|p| m.meshes[p.mesh as usize].count as u64 / 3).sum();
    Ok(m)
}

fn mat(m: &ufbx::Matrix) -> Mat4 {
    let c = |v: ufbx::Vec3, w: f32| glam::vec4(v.x as f32, v.y as f32, v.z as f32, w);
    let col = |x, y, z| ufbx::Vec3 { x, y, z };
    Mat4::from_cols(c(col(m.m00, m.m10, m.m20), 0.0), c(col(m.m01, m.m11, m.m21), 0.0), c(col(m.m02, m.m12, m.m22), 0.0), c(col(m.m03, m.m13, m.m23), 1.0))
}

fn load_fbx(path: &Path) -> Result<Model> {
    let opts = ufbx::LoadOpts {
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.0,
        ignore_animation: true,
        ignore_embedded: true,
        generate_missing_normals: true,
        ..Default::default()
    };
    let data = std::fs::read(path)?;
    let scene = ufbx::load_memory(&data, opts).map_err(|e| anyhow!("ufbx: {}", e.description))?;
    drop(data);
    let nodes = scene.nodes.iter().map(|n| Node {
        name: n.element.name.to_string(),
        parent: n.parent.as_ref().map(|p| p.element.typed_id),
        local: mat(&n.node_to_parent),
    }).collect();
    let mut m = Model {
        nodes, meshes: vec![], parts: vec![], corners: vec![], uvs: vec![], uv_sets: 0, vertices: 0, triangles: 0, meters: true, min: Vec3::ZERO, max: Vec3::ZERO,
        materials: scene.materials.iter().map(|m| m.element.name.to_string()).collect(),
    };
    let mut place = vec![None; scene.meshes.len()];
    let mut used = std::collections::BTreeSet::new();
    for node in &scene.nodes {
        let Some(mesh) = node.mesh.as_ref().filter(|_| node.visible) else { continue };
        let id = mesh.element.typed_id as usize;
        let at = *place[id].get_or_insert_with(|| {
            m.meshes.push(Mesh { name: mesh.element.name.to_string(), first: 0, count: 0, groups: vec![] });
            m.meshes.len() as u32 - 1
        });
        let materials: Vec<u32> = node.materials.iter().map(|m| m.element.typed_id).collect();
        used.extend(materials.iter().copied());
        m.parts.push(Part { node: node.element.typed_id, mesh: at, world: mat(&node.geometry_to_world), materials });
        m.vertices += mesh.num_vertices as u64;
        m.uv_sets = m.uv_sets.max(mesh.uv_sets.len() as u32);
    }
    // Only those that are on something, in their old order.
    let used: Vec<u32> = used.into_iter().collect();
    m.materials = used.iter().map(|&i| std::mem::take(&mut m.materials[i as usize])).collect();
    m.parts.iter_mut().flat_map(|p| &mut p.materials).for_each(|i| *i = used.binary_search(i).unwrap() as u32);
    let uvs = m.uv_sets > 0;
    for (id, at) in place.iter().enumerate() {
        let Some(at) = *at else { continue };
        let mesh = &scene.meshes[id];
        let first = m.corners.len();
        let slots = mesh.material_parts.iter().map(|p| p.num_faces).sum::<usize>() == mesh.num_faces;
        let mut groups = vec![];
        for slot in 0..if slots { mesh.material_parts.len() } else { 1 } {
            let n = if slots { mesh.material_parts[slot].num_faces } else { mesh.num_faces };
            let start = m.corners.len();
            const STEP: usize = 1 << 13;
            let scene = &scene;
            let done: Vec<_> = (0..n.div_ceil(STEP)).into_par_iter().map(|c| {
                let mesh = &scene.meshes[id];
                let (mut out, mut uv, mut tri) = (vec![], vec![], vec![]);
                for f in c * STEP..((c + 1) * STEP).min(n) {
                    let f = if slots { mesh.material_parts[slot].face_indices[f] as usize } else { f };
                    let face = mesh.faces[f];
                    let n = ufbx::triangulate_face_vec(&mut tri, mesh, face) as usize;
                    for t in tri[..n * 3].chunks_exact(3) {
                        let v = |v: ufbx::Vec3| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
                        let t: [u32; 3] = [t[0], t[1], t[2]];
                        let e = crate::mesh::edges(t.map(|i| (i - face.index_begin) as usize), face.num_indices as usize);
                        let nrm = t.map(|i| if mesh.vertex_normal.exists { v(mesh.vertex_normal[i as usize]) } else { Vec3::ZERO });
                        out.extend(triangle(t.map(|i| v(mesh.vertex_position[i as usize])), nrm, e));
                        if uvs {
                            uv.extend(t.map(|i| if mesh.vertex_uv.exists { let u = mesh.vertex_uv[i as usize]; [u.x as f32, u.y as f32] } else { [f32::NAN; 2] }));
                        }
                    }
                }
                (out, uv)
            }).collect();
            for (c, u) in done {
                m.corners.extend(c);
                m.uvs.extend(u);
            }
            if m.corners.len() > start {
                groups.push(Group { slot: slot as u32, first: (start - first) as u32, count: (m.corners.len() - start) as u32 });
            }
        }
        limit(m.corners.len())?;
        let to = &mut m.meshes[at as usize];
        (to.first, to.count, to.groups) = (first as u32, (m.corners.len() - first) as u32, groups);
    }
    Ok(m)
}

fn limit(corners: usize) -> Result<()> {
    if corners > u32::MAX as usize {
        bail!("三角形が多すぎます");
    }
    Ok(())
}

fn load_obj(path: &Path) -> Result<Model> {
    let file = path.to_path_buf();
    let names = std::thread::spawn(move || crate::mesh::obj_materials(&file));
    let opts = tobj::LoadOptions { triangulate: false, ..Default::default() };
    // A missing .mtl must not fail the mesh.
    let mut r = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (models, _) = tobj::load_obj_buf(&mut r, &opts, |_| Ok(Default::default()))?;
    let mut m = Model {
        nodes: vec![], meshes: vec![], parts: vec![], corners: vec![], uvs: vec![], uv_sets: models.iter().any(|m| !m.mesh.texcoord_indices.is_empty()) as u32,
        vertices: 0, triangles: 0, meters: false, min: Vec3::ZERO, max: Vec3::ZERO, materials: names.join().ok().and_then(|r| r.ok()).unwrap_or_default(),
    };
    for tobj::Model { mesh, name } in models {
        m.vertices += mesh.positions.len() as u64 / 3;
        let at = |v: &[f32], i: usize| v.get(i * 3..i * 3 + 3).map(Vec3::from_slice);
        // No arities means that every face is a triangle.
        let faces = if mesh.face_arities.is_empty() { mesh.indices.len() / 3 } else { mesh.face_arities.len() };
        let (first, mut begin) = (m.corners.len(), 0);
        for f in 0..faces {
            let n = mesh.face_arities.get(f).map_or(3, |&n| n as usize);
            for i in 2..n {
                let tri = [0, i - 1, i];
                let (mut p, mut nrm) = ([Vec3::ZERO; 3], [Vec3::ZERO; 3]);
                for (j, c) in tri.into_iter().enumerate() {
                    let k = begin + c;
                    p[j] = mesh.indices.get(k).and_then(|&p| at(&mesh.positions, p as usize)).ok_or_else(|| anyhow!("bad index"))?;
                    nrm[j] = mesh.normal_indices.get(k).and_then(|&n| at(&mesh.normals, n as usize)).unwrap_or_default();
                    if m.uv_sets > 0 {
                        let uv = mesh.texcoord_indices.get(k).map(|&i| i as usize * 2).and_then(|i| Some([*mesh.texcoords.get(i)?, *mesh.texcoords.get(i + 1)?]));
                        m.uvs.push(uv.unwrap_or([f32::NAN; 2]));
                    }
                }
                m.corners.extend(triangle(p, nrm, crate::mesh::edges(tri, n)));
            }
            begin += n;
        }
        limit(m.corners.len())?;
        let (count, id) = ((m.corners.len() - first) as u32, m.meshes.len() as u32);
        m.nodes.push(Node { name: name.clone(), parent: None, local: Mat4::IDENTITY });
        // Which faces have which material is not read yet.
        m.meshes.push(Mesh { name, first: first as u32, count, groups: vec![Group { slot: 0, first: 0, count }] });
        m.parts.push(Part { node: id, mesh: id, world: Mat4::IDENTITY, materials: vec![] });
    }
    Ok(m)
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
    fn names_tell_roles() {
        assert_eq!(["SM_Rock", "UCX_SM_Rock_00", "ubx_a", "SM_Rock_LOD0", "SM_Rock_lod2", "SM_LODGE"].map(role), [Role::Shown, Role::Collision, Role::Collision, Role::Lod(0), Role::Lod(2), Role::Shown]);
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

    /// `CLIO_MODELS`: a folder of real models that are only read.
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
        walk(Path::new(&std::env::var("CLIO_MODELS").unwrap()), &mut v);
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

    /// `CLIO_ABOUT`: a model. What is in it.
    #[test]
    #[ignore]
    fn about() {
        let path = std::env::var("CLIO_ABOUT").unwrap();
        let s = ufbx::load_memory(&std::fs::read(&path).unwrap(), ufbx::LoadOpts { target_axes: ufbx::CoordinateAxes::right_handed_y_up(), target_unit_meters: 1.0, ..Default::default() }).unwrap();
        let m = &s.metadata;
        println!("creator {:?}\nversion {} original {:?} {:?} {:?} latest {:?} {:?} {:?}", &*m.creator, m.version, &*m.original_application.vendor, &*m.original_application.name, &*m.original_application.version, &*m.latest_application.vendor, &*m.latest_application.name, &*m.latest_application.version);
        println!("unit {} axes {:?} {:?}", s.settings.original_unit_meters, s.settings.original_axis_up, s.settings.axes.front);
        for p in m.scene_props.props.iter() { println!("  {} = {:?}", &*p.name, &*p.value_str); }
        println!("skins {} bones {} stacks {} textures {} blend {}", s.skin_deformers.len(), s.bones.len(), s.anim_stacks.len(), s.textures.len(), s.blend_deformers.len());
        let m = load(path.as_ref()).unwrap();
        println!("{} triangles {} vertices {:?} to {:?} size {:?} materials {:?}", m.triangles, m.vertices, m.min, m.max, m.max - m.min, m.materials);
        for p in &m.parts { println!("  part {:?} visible mesh {} triangles at {:?}", m.nodes[p.node as usize].name, m.meshes[p.mesh as usize].count / 3, p.world); }
    }
}

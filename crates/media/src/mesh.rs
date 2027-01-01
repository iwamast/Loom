use crate::model::{Material, Named};
use anyhow::{Result, anyhow, bail};
use glam::Vec3;
use std::io::BufRead;
use std::ops::Range;
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    /// Bit i is set when the triangle side opposite corner i is an edge of the original polygon.
    pub edges: u32,
}

/// Unindexed triangle list.
pub struct MeshData {
    pub verts: Vec<Vertex>,
    /// Curves, in straight pieces. They are there without triangles too.
    pub lines: Vec<[[f32; 3]; 2]>,
    /// How many they were.
    pub curves: u32,
    /// Points that belong to nothing. They, too, may be all there is.
    pub dots: crate::geo::Dots,
    pub min: Vec3,
    pub max: Vec3,
    pub parts: u32,
    /// Vertex count as authored, not the unindexed count.
    pub vertices: u64,
    /// Positions are in metres. OBJ files do not say which unit they use.
    pub meters: bool,
    /// Of the first UV set, one for each of `verts`. Read only on request, and empty if there is none.
    pub uvs: Vec<[f32; 2]>,
    /// Counted only on request.
    pub uv_sets: u32,
    pub materials: u32,
    /// Frames in a second, and the animations.
    pub clips: (f64, Vec<Clip>),
    /// Only from `dressed`.
    pub dress: Dress,
}

/// What the triangles are made of.
#[derive(Default)]
pub struct Dress {
    pub materials: Vec<Material>,
    /// Each only once; the materials name their places.
    pub textures: Vec<Named>,
    /// A material, if there is one, and the corners that have it. In their order, without gaps.
    pub groups: Vec<(Option<u32>, Range<u32>)>,
}

/// Name, first and last frame.
pub type Clip = (String, i32, i32);

fn finish(mut verts: Vec<Vertex>, lines: Vec<[[f32; 3]; 2]>, dots: crate::geo::Dots, parts: usize, vertices: usize, meters: bool) -> Result<MeshData> {
    if verts.is_empty() && lines.is_empty() && dots.all.is_empty() {
        bail!("no triangles");
    }
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for t in verts.chunks_exact_mut(3) {
        let p = [Vec3::from(t[0].pos), Vec3::from(t[1].pos), Vec3::from(t[2].pos)];
        let flat = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        for (v, p) in t.iter_mut().zip(p) {
            min = min.min(p);
            max = max.max(p);
            let n = Vec3::from(v.nrm).normalize_or_zero();
            v.nrm = if n == Vec3::ZERO { flat } else { n }.into();
        }
    }
    for p in lines.as_flattened().iter().chain(dots.all.iter().map(|d| &d.pos)) {
        (min, max) = (min.min(Vec3::from(*p)), max.max(Vec3::from(*p)));
    }
    if !(min.is_finite() && max.is_finite()) {
        bail!("non-finite positions");
    }
    Ok(MeshData { verts, lines, curves: 0, dots, min, max, parts: parts as u32, vertices: vertices as u64, meters, uvs: vec![], uv_sets: 0, materials: 0, clips: Default::default(), dress: Default::default() })
}

/// `more` also reads UVs and counts materials.
pub fn load(path: &Path, more: bool) -> Result<MeshData> {
    read(path, more, false)
}

/// With UVs, and the triangles put together by their materials.
pub fn dressed(path: &Path) -> Result<MeshData> {
    let mut m = read(path, true, true)?;
    // Without any material there may still be something known about the model.
    if m.dress.materials.is_empty() && !m.dress.groups.is_empty() {
        m.dress.materials.push(Material::default());
        m.dress.groups.iter_mut().for_each(|g| g.0 = Some(0));
    }
    Ok(m)
}

fn read(path: &Path, more: bool, dress: bool) -> Result<MeshData> {
    if crate::geo::is_geo(path) {
        return load_geo(path, more, dress);
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "fbx" => load_fbx(path, more, dress),
        "obj" => load_obj(path, more, dress),
        _ => bail!("unsupported: {ext}"),
    }
}

/// Puts the triangles together by what `of` says of each.
fn sorted(verts: &mut Vec<Vertex>, uvs: &mut Vec<[f32; 2]>, of: &[Option<u32>]) -> Vec<(Option<u32>, Range<u32>)> {
    if of.windows(2).any(|w| w[0] > w[1]) {
        let mut order: Vec<u32> = (0..of.len() as u32).collect();
        order.sort_by_key(|i| of[*i as usize]);
        fn take<T: Copy>(v: &[T], order: &[u32]) -> Vec<T> {
            order.iter().flat_map(|i| v[*i as usize * 3..][..3].iter().copied()).collect()
        }
        *verts = take(verts, &order);
        if !uvs.is_empty() {
            *uvs = take(uvs, &order);
        }
    }
    let mut n = std::collections::BTreeMap::<Option<u32>, u32>::new();
    of.iter().for_each(|m| *n.entry(*m).or_default() += 3);
    let mut at = 0;
    n.into_iter().map(|(m, n)| { at += n; (m, at - n..at) }).collect()
}

/// Which sides of a triangle, given by corner numbers within its polygon of `n` corners, are real edges.
pub(crate) fn edges(tri: [usize; 3], n: usize) -> u32 {
    let real = |a: usize, b: usize| a.abs_diff(b) == 1 || a.abs_diff(b) == n - 1;
    real(tri[1], tri[2]) as u32 | (real(tri[2], tri[0]) as u32) << 1 | (real(tri[0], tri[1]) as u32) << 2
}

/// Different names after `usemtl`. The reader below forgets materials that no .mtl file defines.
pub(crate) fn obj_materials(path: &Path) -> std::io::Result<Vec<String>> {
    let mut r = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (mut line, mut known, mut names) = (vec![], std::collections::HashSet::new(), vec![]);
    while r.read_until(b'\n', &mut line)? > 0 {
        if let Some(n) = line.trim_ascii().strip_prefix(b"usemtl ") {
            if !known.contains(n.trim_ascii()) {
                known.insert(n.trim_ascii().to_vec());
                names.push(String::from_utf8_lossy(n.trim_ascii()).into_owned());
            }
        }
        line.clear();
    }
    Ok(names)
}

fn load_obj(path: &Path, more: bool, dress: bool) -> Result<MeshData> {
    let file = path.to_path_buf();
    let count = (more && !dress).then(|| std::thread::spawn(move || obj_materials(&file)));
    let opts = tobj::LoadOptions { triangulate: false, ..Default::default() };
    // Materials are ignored: a missing .mtl must not fail the mesh.
    let mut r = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (models, _) = tobj::load_obj_buf(&mut r, &opts, |_| Ok(Default::default()))?;
    let (mut verts, mut vertices, mut uvs, mut any) = (vec![], 0, vec![], false);
    let (jobs, _) = crate::roles::jobs(&models.iter().map(|m| crate::roles::named(&m.name)).collect::<Vec<_>>());
    // If it was not read the same way, nothing is known about which face has what.
    let faces = |m: &tobj::Mesh| if m.face_arities.is_empty() { m.indices.len() / 3 } else { m.face_arities.len() };
    let lines = if dress { Some(crate::model::obj_lines(path)?).filter(|l| l.faces == models.iter().map(|m| faces(&m.mesh)).sum::<usize>()) } else { None };
    let (mut parts, mut at_face, mut of) = (0, 0, vec![]);
    for (m, job) in models.into_iter().zip(jobs) {
        let (m, first) = (m.mesh, at_face);
        at_face += faces(&m);
        if job.solid || job.levels.start > 0 {
            continue;
        }
        parts += 1;
        any |= !m.texcoord_indices.is_empty();
        vertices += m.positions.len() / 3;
        let at = |v: &[f32], i: usize| v.get(i * 3..i * 3 + 3).map(|s| [s[0], s[1], s[2]]);
        let mut begin = 0;
        for f in 0..faces(&m) {
            // No arities means that every face is a triangle.
            let n = m.face_arities.get(f).map_or(3, |&n| n as usize);
            if let Some(l) = &lines {
                let made = l.runs[..l.runs.partition_point(|r| r.0 <= first + f)].last().map(|r| r.1);
                of.extend(std::iter::repeat_n(made, n.saturating_sub(2)));
            }
            for i in 2..n {
                let tri = [0, i - 1, i];
                for c in tri {
                    let k = begin + c;
                    let Some(pos) = m.indices.get(k).and_then(|&p| at(&m.positions, p as usize)) else { bail!("bad index") };
                    let nrm = m.normal_indices.get(k).and_then(|&n| at(&m.normals, n as usize)).unwrap_or_default();
                    verts.push(Vertex { pos, nrm, edges: edges(tri, n) });
                    if more {
                        // Faces without UVs become points outside of sight.
                        let uv = m.texcoord_indices.get(k).map(|&i| i as usize * 2).and_then(|i| Some([*m.texcoords.get(i)?, *m.texcoords.get(i + 1)?]));
                        uvs.push(uv.unwrap_or([f32::NAN; 2]));
                    }
                }
            }
            begin += n;
        }
    }
    let materials = count.and_then(|c| c.join().ok()).and_then(|r| r.ok()).unwrap_or_default().len() as u32;
    let mut uvs = if any { uvs } else { vec![] };
    let mut dress = Dress::default();
    if let Some(l) = lines {
        dress.groups = sorted(&mut verts, &mut uvs, &of);
        (dress.materials, dress.textures) = crate::model::obj_looks(path, l);
    }
    Ok(MeshData { uv_sets: any as u32, uvs, materials, dress, ..finish(verts, vec![], Default::default(), parts, vertices, false)? })
}

fn load_geo(path: &Path, more: bool, dress: bool) -> Result<MeshData> {
    let g = crate::geo::load(path)?;
    let any = !g.uvs.is_empty();
    let (mut verts, mut uvs) = (Vec::with_capacity(g.at.len() * 3 / 2), vec![]);
    for (tri, edges) in g.triangles() {
        verts.extend(tri.map(|c| Vertex { pos: g.points[g.at[c] as usize], nrm: g.nrm[c], edges }));
        if more && any {
            uvs.extend(tri.map(|c| g.uvs[c]));
        }
    }
    let mut worn = Dress::default();
    if dress {
        worn.groups = if g.slots.is_empty() { vec![(None, 0..verts.len() as u32)] } else { g.groups().into_iter().map(|(s, r)| (Some(s), r)).collect() };
        worn.materials = crate::model::geo_materials(&g);
    }
    Ok(MeshData { curves: g.curves, uv_sets: any as u32, uvs, materials: g.materials.len() as u32, dress: worn, ..finish(verts, g.lines, g.dots, g.parts as usize, g.points.len(), true)? })
}

/// Known without reading any curve. Those that hold none are left out.
fn clips_of(s: &ufbx::Scene) -> (f64, Vec<Clip>) {
    let fps = Some(s.settings.frames_per_second).filter(|f| f.is_finite() && *f > 0.0).unwrap_or(24.0);
    let whole = |t: f64| (t * fps).round() as i32;
    let has = |t: &ufbx::AnimStack| t.time_end > t.time_begin && t.layers.iter().flat_map(|l| &l.anim_values).any(|v| v.curves.iter().any(|c| c.is_some()));
    (fps, s.anim_stacks.iter().filter(|t| has(t)).map(|t| (t.element.name.to_string(), whole(t.time_begin), whole(t.time_end))).collect())
}

/// Of a file that has no triangles.
pub fn clips(path: &Path) -> Result<(f64, Vec<Clip>)> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("fbx")) {
        bail!("no animation");
    }
    let opts = ufbx::LoadOpts { ignore_animation: true, ignore_geometry: true, ignore_embedded: true, ..Default::default() };
    Ok(clips_of(&*ufbx::load_memory(&std::fs::read(path)?, opts).map_err(|e| anyhow!("ufbx: {}", e.description))?))
}

fn load_fbx(path: &Path, more: bool, dress: bool) -> Result<MeshData> {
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
    let mut verts = vec![];
    let mut tri = vec![];
    let (mut parts, mut vertices) = (0, 0);
    let (mut uvs, mut uv_sets, mut materials) = (vec![], 0, std::collections::HashSet::new());
    let mended = crate::anim::mended(&scene);
    let mut of = vec![];
    for (node, _) in scene.nodes.iter().zip(crate::roles::first_sight(&scene)).filter(|n| n.1) {
        let Some(mesh) = &node.mesh else { continue };
        parts += 1;
        vertices += mesh.num_vertices;
        uv_sets = uv_sets.max(mesh.uv_sets.len());
        materials.extend(node.materials.iter().map(|m| m.element.element_id));
        let to_world = &crate::anim::placed(node, &mended);
        let nrm_m = ufbx::matrix_for_normals(to_world);
        for (f, &face) in mesh.faces.iter().enumerate() {
            let n = ufbx::triangulate_face_vec(&mut tri, mesh, face) as usize;
            if dress {
                // A mesh that is placed twice may have other materials there.
                let slot = if f < mesh.face_material.len() { mesh.face_material[f] as usize } else { 0 };
                let made = (slot < node.materials.len()).then(|| node.materials[slot].element.typed_id);
                of.extend(std::iter::repeat_n(made, n));
            }
            for (k, &ix) in tri[..n * 3].iter().enumerate() {
                let t = &tri[k / 3 * 3..k / 3 * 3 + 3];
                let e = edges([t[0], t[1], t[2]].map(|i| (i - face.index_begin) as usize), face.num_indices as usize);
                let p = ufbx::transform_position(to_world, mesh.vertex_position[ix as usize]);
                let nrm = if mesh.vertex_normal.exists {
                    let v = ufbx::transform_direction(&nrm_m, mesh.vertex_normal[ix as usize]);
                    [v.x as f32, v.y as f32, v.z as f32]
                } else {
                    [0.0; 3]
                };
                verts.push(Vertex { pos: [p.x as f32, p.y as f32, p.z as f32], nrm, edges: e });
                if more {
                    uvs.push(if mesh.vertex_uv.exists { mesh.vertex_uv[ix as usize] } else { ufbx::Vec2 { x: f64::NAN, y: f64::NAN } });
                }
            }
        }
    }
    let mut uvs: Vec<[f32; 2]> = if uv_sets > 0 { uvs.into_iter().map(|v| [v.x as f32, v.y as f32]).collect() } else { vec![] };
    let mut worn = Dress::default();
    if dress {
        worn.groups = sorted(&mut verts, &mut uvs, &of);
        for (m, _) in &mut worn.groups {
            if let Some(id) = m {
                worn.materials.push(crate::model::fbx_material(&scene.materials[*id as usize], &mut worn.textures));
                *id = worn.materials.len() as u32 - 1;
            }
        }
    }
    Ok(MeshData { dress: worn, uvs, uv_sets: uv_sets as u32, materials: materials.len() as u32, clips: clips_of(&scene), ..finish(verts, vec![], Default::default(), parts, vertices, true)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uvs_and_materials() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        std::fs::write(&p, "v 0 0 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 .5\nusemtl a\nf 1/1 2/2 3/3\nusemtl b\nf 1 2 3\nusemtl a\nf 3/3 2/2 1/1\n").unwrap();
        let m = load(&p, true).unwrap();
        assert_eq!((m.uv_sets, m.materials, m.uvs.len(), m.verts.len()), (1, 2, 9, 9));
        assert_eq!(m.uvs[..3], [[0.0, 0.0], [1.0, 0.0], [1.0, 0.5]]);
        std::fs::write(&p, "v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3\n").unwrap();
        let m = load(&p, true).unwrap();
        assert_eq!((m.uv_sets, m.materials, m.uvs.len()), (0, 0, 0));
    }

    #[test]
    fn dressed_by_material() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        std::fs::write(d.path().join("q.mtl"), "newmtl b\nmap_Kd b.png\n").unwrap();
        // A face with no material, two that take turns, and a collision in between.
        std::fs::write(&p, "mtllib q.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\no x\nf 1/1 2/2 3/3\nusemtl a\nf 2/2 3/3 4/4\no UCX_x\nf 1/1 2/2 3/3\no y\nusemtl b\nf 1/1 2/2 3/3 4/4\nusemtl a\nf 3/3 4/4 1/1\n").unwrap();
        let m = dressed(&p).unwrap();
        assert_eq!(m.dress.groups, [(None, 0..3), (Some(0), 3..9), (Some(1), 9..15)]);
        assert_eq!(m.dress.materials.iter().map(|m| (m.name.as_str(), m.base)).collect::<Vec<_>>(), [("a", None), ("b", Some(0))]);
        assert_eq!((m.dress.textures[0].rel.as_str(), m.uvs.len(), m.parts), ("b.png", 15, 2));
        assert_eq!((m.verts[3].pos, m.uvs[3], m.verts[6].pos), ([1.0, 0.0, 0.0], [1.0, 0.0], [1.0, 1.0, 0.0]));
        // From elsewhere nothing changes.
        assert!(load(&p, true).unwrap().dress.groups.is_empty());

        let of = |n: &str| dressed(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/check").join(n)).unwrap();
        let m = of("named.fbx");
        assert_eq!(m.dress.groups.last().map(|g| g.1.end as usize), Some(m.verts.len()));
    }

    #[test]
    fn obj_quad() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        std::fs::write(&p, "mtllib missing.mtl\no q\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        let m = load(&p, false).unwrap();
        assert_eq!((m.verts.len(), m.vertices, m.parts), (6, 4, 1));
        assert!(m.uvs.is_empty());
        assert_eq!(m.verts[0].nrm, [0.0, 0.0, 1.0]);
        // The diagonal of the quad is not an edge.
        assert_eq!((m.verts[0].edges, m.verts[3].edges), (0b101, 0b011));
        std::fs::write(&p, "garbage").unwrap();
        assert!(load(&p, true).is_err());
    }
}

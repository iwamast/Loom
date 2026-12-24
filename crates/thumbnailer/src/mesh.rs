use anyhow::{Result, anyhow, bail};
use glam::Vec3;
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
}

/// Unindexed triangle list: simple, and good enough to measure.
pub struct MeshData {
    pub verts: Vec<Vertex>,
    pub min: Vec3,
    pub max: Vec3,
    pub parts: u32,
    /// Vertex count as authored, not the unindexed count.
    pub vertices: u64,
}

fn finish(mut verts: Vec<Vertex>, parts: usize, vertices: usize) -> Result<MeshData> {
    if verts.is_empty() {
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
    if !(min.is_finite() && max.is_finite()) {
        bail!("non-finite positions");
    }
    Ok(MeshData { verts, min, max, parts: parts as u32, vertices: vertices as u64 })
}

pub fn load(path: &Path) -> Result<MeshData> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "fbx" => load_fbx(path),
        "obj" => load_obj(path),
        _ => bail!("unsupported: {ext}"),
    }
}

fn load_obj(path: &Path) -> Result<MeshData> {
    let opts = tobj::LoadOptions { triangulate: true, ..Default::default() };
    // Materials are ignored: a missing .mtl must not fail the mesh.
    let mut r = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(path)?);
    let (models, _) = tobj::load_obj_buf(&mut r, &opts, |_| Ok(Default::default()))?;
    let (mut verts, mut vertices) = (vec![], 0);
    let parts = models.len();
    for m in models {
        let m = m.mesh;
        vertices += m.positions.len() / 3;
        for (k, &i) in m.indices.iter().enumerate() {
            let at = |v: &[f32], i: usize| v.get(i * 3..i * 3 + 3).map(|s| [s[0], s[1], s[2]]);
            let Some(pos) = at(&m.positions, i as usize) else { bail!("bad index") };
            let nrm = m.normal_indices.get(k).and_then(|&n| at(&m.normals, n as usize)).unwrap_or_default();
            verts.push(Vertex { pos, nrm });
        }
    }
    finish(verts, parts, vertices)
}

fn load_fbx(path: &Path) -> Result<MeshData> {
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
    for node in &scene.nodes {
        let Some(mesh) = &node.mesh else { continue };
        if !node.visible {
            continue;
        }
        parts += 1;
        vertices += mesh.num_vertices;
        let to_world = &node.geometry_to_world;
        let nrm_m = ufbx::matrix_for_normals(to_world);
        for &face in &mesh.faces {
            let n = ufbx::triangulate_face_vec(&mut tri, mesh, face) as usize;
            for &ix in &tri[..n * 3] {
                let p = ufbx::transform_position(to_world, mesh.vertex_position[ix as usize]);
                let nrm = if mesh.vertex_normal.exists {
                    let v = ufbx::transform_direction(&nrm_m, mesh.vertex_normal[ix as usize]);
                    [v.x as f32, v.y as f32, v.z as f32]
                } else {
                    [0.0; 3]
                };
                verts.push(Vertex { pos: [p.x as f32, p.y as f32, p.z as f32], nrm });
            }
        }
    }
    finish(verts, parts, vertices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obj_quad() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("q.obj");
        std::fs::write(&p, "mtllib missing.mtl\no q\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        let m = load(&p).unwrap();
        assert_eq!((m.verts.len(), m.vertices, m.parts), (6, 4, 1));
        assert_eq!(m.verts[0].nrm, [0.0, 0.0, 1.0]);
        std::fs::write(&p, "garbage").unwrap();
        assert!(load(&p).is_err());
    }
}

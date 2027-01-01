//! Where the pictures of a surface run to the right and up, for normal maps: as the file says, and worked out for what it
//! says nothing about.
use crate::model::{Corner, Model, pack};
use anyhow::Result;
use glam::{Vec2, Vec3};
use rayon::prelude::*;

/// Set when up is against the cross product of the normal and right: the picture is mirrored there.
pub const MIRRORED: u32 = 1 << 28;
/// Set for every one that is known.
const KNOWN: u32 = 1 << 29;

/// One for each corner of the model, in the order of `Model::corners`: right as an octahedron, like the normals.
pub fn read(path: &std::path::Path) -> Result<Vec<u32>> {
    let mut m = crate::model::with_tangents(path)?;
    fill(&mut m);
    Ok(m.tangents)
}

/// What the file says. `up` may be missing, then the UVs tell.
pub(crate) fn said(right: Vec3, up: Option<Vec3>, c: &[Corner; 3], uv: &[[f32; 2]; 3], i: usize) -> u32 {
    let n = unpack(c[i].nrm);
    let (Some(t), Some(up)) = ((right - n * n.dot(right)).try_normalize(), up.or_else(|| axes(c, uv).map(|a| a.1))) else { return 0 };
    mark(n, t, up)
}

fn mark(n: Vec3, right: Vec3, up: Vec3) -> u32 {
    pack(right, 0) | KNOWN | if n.cross(right).dot(up) < 0.0 { MIRRORED } else { 0 }
}

pub fn unpack(v: u32) -> Vec3 {
    let f = |v: u32| (v & 0x3fff) as f32 / 8191.0 - 1.0;
    let (x, y) = (f(v), f(v >> 14));
    let z = 1.0 - x.abs() - y.abs();
    let t = (-z).max(0.0);
    Vec3::new(x - t.copysign(x), y - t.copysign(y), z).normalize()
}

/// Where a triangle goes when U or V grows.
fn axes(c: &[Corner; 3], uv: &[[f32; 2]; 3]) -> Option<(Vec3, Vec3)> {
    let [a, b, d] = [0, 1, 2].map(|i| Vec3::from(c[i].pos));
    let [u, v, w] = uv.map(Vec2::from);
    let (p, q, s, t) = (b - a, d - a, v - u, w - u);
    let area = s.perp_dot(t);
    let (right, up) = ((p * t.y - q * s.y) * area.signum(), (q * s.x - p * t.x) * area.signum());
    let fine = area.is_finite() && area != 0.0 && right.length_squared() > 0.0 && up.length_squared() > 0.0;
    (fine && right.is_finite() && up.is_finite()).then(|| (right.normalize_or_zero(), up.normalize_or_zero()))
}

/// Works out those that the file does not have: corners at one place with the same normal and UV share theirs, as the
/// larger angle counts more, but never across a seam where the picture is mirrored.
fn fill(m: &mut Model) {
    let n = m.corners.len();
    if m.uvs.len() != n {
        m.tangents.clear();
        return;
    }
    m.tangents.resize(n, 0);
    let (corners, uvs, old) = (&m.corners, &m.uvs, &m.tangents);
    let three = |i: usize| -> ([Corner; 3], [[f32; 2]; 3]) { let i = i / 3 * 3; ([corners[i], corners[i + 1], corners[i + 2]], [uvs[i], uvs[i + 1], uvs[i + 2]]) };
    // Of a mesh that lacks nothing, nothing has to be looked at.
    let lacking: Vec<std::ops::Range<usize>> = m.meshes.iter().map(|x| x.first as usize..(x.first + x.count) as usize).filter(|r| old[r.clone()].contains(&0)).collect();
    for range in lacking {
        type Key = ([u32; 3], u32, [u32; 2], bool);
        let mut all: Vec<(Key, u32, Vec3)> = range.clone().into_par_iter().filter_map(|i| {
            let (c, uv) = three(i);
            let (right, up) = axes(&c, &uv)?;
            let n = unpack(c[i % 3].nrm);
            let t = (right - n * n.dot(right)).try_normalize()?;
            let [a, b, d] = [0, 1, 2].map(|k| Vec3::from(c[(i + k) % 3].pos));
            let angle = (b - a).normalize_or_zero().dot((d - a).normalize_or_zero()).clamp(-1.0, 1.0).acos();
            // Zero has two signs.
            let key = (c[i % 3].pos.map(|v| (v + 0.0).to_bits()), c[i % 3].nrm & 0xfff_ffff, uvs[i].map(|v| (v + 0.0).to_bits()), n.cross(t).dot(up) < 0.0);
            Some((key, i as u32, t * angle.max(1e-4)))
        }).collect();
        all.par_sort_unstable_by_key(|x| (x.0, x.1));
        let done: Vec<(u32, u32)> = all.chunk_by(|a, b| a.0 == b.0).flat_map(|g| {
            let t = g.iter().map(|x| x.2).sum::<Vec3>().try_normalize().unwrap_or_else(|| g[0].2.normalize());
            let v = pack(t, 0) | KNOWN | if g[0].0.3 { MIRRORED } else { 0 };
            g.iter().map(move |x| (x.1, v))
        }).collect();
        for (i, v) in done {
            let to = &mut m.tangents[i as usize];
            if *to == 0 {
                *to = v;
            }
        }
        // Where the UVs say nothing, any direction is as good.
        m.tangents[range.clone()].par_iter_mut().zip(&corners[range]).filter(|(t, _)| **t == 0).for_each(|(t, c)| {
            let n = unpack(c.nrm);
            let right = n.any_orthonormal_vector();
            *t = mark(n, right, n.cross(right));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn obj(text: &str) -> (Model, Vec<u32>) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.obj");
        std::fs::write(&p, text).unwrap();
        (crate::model::load(&p).unwrap(), read(&p).unwrap())
    }

    #[test]
    fn right_and_up_of_a_picture() {
        // Two quads: the picture upright on the first, mirrored on the second.
        let (m, t) = obj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 2 0 0\nv 2 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\nf 2/2 5/1 6/4 3/3\n");
        assert_eq!(t.len(), m.corners.len());
        for (i, v) in t.iter().enumerate() {
            let (right, mirrored) = (unpack(*v), v & MIRRORED != 0);
            assert_eq!(mirrored, i >= 6);
            assert!((right - if i < 6 { Vec3::X } else { Vec3::NEG_X }).length() < 1e-3, "{i} {right}");
            let up = Vec3::Z.cross(right) * if mirrored { -1.0 } else { 1.0 };
            assert!(up.y > 0.99, "{i} {up}");
        }
        // UVs that say nothing still give something to work with, and none give nothing.
        let (_, t) = obj("v 0 0 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nf 1/1 2/1 3/1\n");
        assert!(t.iter().all(|v| unpack(*v).is_finite() && unpack(*v).z.abs() < 1e-3 && *v != 0));
        assert!(obj("v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3\n").1.is_empty());
    }

    #[test]
    fn neighbours_share_theirs() {
        // A bent strip with common normals: both triangles of a side, and both sides of the bend, agree.
        let (m, t) = obj("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 2 0 -1\nv 2 1 -1\nvn 0 0 1\nvn 0.4 0 1\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvt 2 0\nvt 2 1\nf 1/1/1 2/2/2 3/3/2 4/4/1\nf 2/2/2 5/5/2 6/6/2 3/3/2\n");
        let at = |x: f32, y: f32| (0..t.len()).filter(|&i| m.corners[i].pos[0] == x && m.corners[i].pos[1] == y).map(|i| t[i]).collect::<Vec<_>>();
        let v = at(1.0, 0.0);
        assert!(v.len() > 1 && v.iter().all(|x| *x == v[0]));
        assert!(unpack(v[0]).dot(unpack(m.corners[1].nrm)).abs() < 2e-3);
    }

    /// `LOOM_MODELS`: a folder of real models that are only read. How far what is worked out is from what the files say.
    #[test]
    #[ignore]
    fn real_tangents() {
        fn walk(d: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out) } else if crate::is_mesh(&p) { out.push(p) }
            }
        }
        let mut v = vec![];
        walk(Path::new(&std::env::var("LOOM_MODELS").unwrap()), &mut v);
        let (mut files, mut none, mut near, mut all, mut signs) = (0, 0, 0usize, 0usize, 0usize);
        for p in v {
            let Ok(m) = crate::model::load(&p) else { continue };
            let t = std::time::Instant::now();
            let mut own = crate::model::with_tangents(&p).unwrap();
            let read = t.elapsed().as_millis();
            assert!(own.corners == m.corners, "{}", p.display());
            if m.uvs.is_empty() { continue }
            files += 1;
            let said = own.tangents.clone();
            own.tangents = vec![0; own.corners.len()];
            let t = std::time::Instant::now();
            fill(&mut own);
            if t.elapsed().as_millis() > 100 {
                println!("{} {} triangles: read {read} ms, worked out {} ms", p.file_name().unwrap().to_string_lossy(), m.triangles, t.elapsed().as_millis());
            }
            assert!(own.tangents.iter().all(|t| *t != 0));
            if said.iter().all(|t| *t == 0) { none += 1; continue }
            let (mut far, mut turned) = (0, 0);
            for (a, b) in said.iter().zip(&own.tangents).filter(|x| *x.0 != 0) {
                all += 1;
                let ok = unpack(*a).dot(unpack(*b)) > 0.94;
                near += ok as usize;
                far += !ok as usize;
                turned += (a & MIRRORED != b & MIRRORED) as usize;
            }
            signs += turned;
            if (far + turned) * 20 > said.len() {
                println!("{}: {far} far and {turned} turned of {}", p.file_name().unwrap().to_string_lossy(), said.len());
            }
        }
        println!("{files} models with UVs, {none} without tangents; {near} of {all} within 20 degrees, {signs} the other way round");
    }
}

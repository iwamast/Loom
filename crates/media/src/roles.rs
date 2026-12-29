//! What meshes are there for, by the rules of Unreal Engine: most are to be seen, some only stop what falls on them, and
//! some take the place of others from afar.
use crate::anim;
use glam::{DAffine3, DVec3, Vec3};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

/// What a name says about a mesh.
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

/// What one mesh in its place is.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub solid: bool,
    /// It is seen while the chosen level is one of these.
    pub levels: Range<u32>,
}

/// Of meshes with these roles, each with the name of what it is a level of. Also which levels there are.
pub(crate) fn jobs(all: &[(Role, String)]) -> (Vec<Job>, Vec<u32>) {
    let mut groups = BTreeMap::<&str, BTreeSet<u32>>::new();
    for (r, of) in all {
        if let Role::Lod(n) = r {
            groups.entry(of).or_default().insert(*n);
        }
    }
    // Where there is nothing else, collisions are what one came to see.
    let bare = all.iter().all(|r| r.0 == Role::Collision);
    let jobs = all.iter().map(|(r, of)| match r {
        // The first one stands for those before it, and the last for those after it.
        Role::Lod(n) => {
            let g = &groups[of.as_str()];
            Job { solid: false, levels: if g.first() == Some(n) { 0 } else { *n }..g.range(n + 1..).next().copied().unwrap_or(u32::MAX) }
        }
        r => Job { solid: *r == Role::Collision && !bare, levels: 0..u32::MAX },
    }).collect();
    (jobs, groups.into_values().flatten().collect::<BTreeSet<_>>().into_iter().collect())
}

pub(crate) fn named(name: &str) -> (Role, String) {
    let r = role(name);
    (r, if let Role::Lod(_) = r { name.to_ascii_uppercase().rsplit_once("_LOD").map_or(String::new(), |n| n.0.into()) } else { String::new() })
}

/// The same for every node of a file. Its groups of levels come before names.
pub(crate) fn of(s: &ufbx::Scene) -> Vec<(Role, String)> {
    let groups = !s.lod_groups.is_empty();
    s.nodes.iter().map(|n| {
        let r = named(&n.element.name);
        if !groups || r.0 == Role::Collision || n.mesh.is_none() {
            return r;
        }
        let mut at = Some(n);
        while let Some((n, p)) = at.and_then(|n| Some((n, n.parent.as_ref()?))) {
            if p.attrib_type == ufbx::ElementType::LodGroup {
                let i = p.children.iter().position(|c| c.element.typed_id == n.element.typed_id).unwrap_or(0);
                return (Role::Lod(i as u32), format!("\n{}", p.element.typed_id));
            }
            at = Some(p);
        }
        r
    }).collect()
}

/// For readers that show one picture of it all: which nodes belong into it.
pub(crate) fn first_sight(s: &ufbx::Scene) -> Vec<bool> {
    let ids: Vec<usize> = s.nodes.iter().enumerate().filter(|(_, n)| n.mesh.is_some()).map(|n| n.0).collect();
    let all = of(s);
    let (jobs, _) = jobs(&ids.iter().map(|&i| all[i].clone()).collect::<Vec<_>>());
    let mut v = vec![false; s.nodes.len()];
    for (i, j) in ids.into_iter().zip(jobs) {
        // What is only seen from afar is often hidden in the file.
        v[i] = !j.solid && j.levels.start == 0 && (s.nodes[i].visible || matches!(all[i].0, Role::Lod(_)));
    }
    v
}

/// The point around which Maya turns and scales a node, in the world. Its parent has the place of the node, moved by
/// what keeps it in its place when the point is moved.
pub(crate) fn pivot(n: &ufbx::Node, world: DAffine3) -> Vec3 {
    let v = |k| ufbx::find_prop(&n.element.props, k).map_or([0.0; 3], |p| [p.value_vec4.x, p.value_vec4.y, p.value_vec4.z]);
    let (t, o, p) = (v("Lcl Translation"), v("RotationOffset"), v("RotationPivot"));
    let at = |i: usize| t[i] + o[i] + p[i];
    // `ufbx` turns some files as a whole; that is not in the numbers of a node, but in its place in the world.
    let up = world * anim::affine(&n.node_to_parent).inverse();
    let r = up.transform_point3(DVec3::new(at(0), at(1), at(2)));
    if r.is_finite() { r.as_vec3() } else { world.translation.as_vec3() }
}

/// Which mesh a collision is for. Case does not matter; behind the name there may be a number, and the mesh may be a
/// level of detail of what is named.
pub fn partner<'a>(solid: &str, mut meshes: impl Iterator<Item = &'a str>) -> bool {
    let Some(of) = solid.get(4..).map(|n| n.to_ascii_uppercase()) else { return false };
    let short = of.rsplit_once('_').filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|n| n.0);
    meshes.any(|m| {
        let m = m.to_ascii_uppercase();
        let base = m.rsplit_once("_LOD").filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|n| n.0);
        [Some(m.as_str()), base].into_iter().flatten().any(|m| of == m || short == Some(m))
    })
}

/// Whether a shape has a hole, and whether it is dented (or more than one). Unreal Engine wants neither of what `UCX_`
/// names. Given are the corners of its triangles.
pub fn flaws(corners: &[Vec3]) -> (bool, bool) {
    let (min, max) = corners.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |b, p| (b.0.min(*p), b.1.max(*p)));
    let size = (max - min).length();
    if corners.len() < 12 || size <= 0.0 {
        return (true, false);
    }
    // Neighbours have corners of their own where edges are hard: those at one place are one. A place at the border of
    // two boxes is looked for in both.
    let (near, mut points, mut boxes) = (size * 1e-5, Vec::<Vec3>::new(), HashMap::<[i32; 3], Vec<u32>>::new());
    let ids: Vec<u32> = corners.iter().map(|p| {
        let q = (*p - min) / (near * 4.0);
        for i in 0..8 {
            let c = (q + (Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) - 0.5) * 0.5).floor().as_ivec3().to_array();
            if let Some(&id) = boxes.get(&c).into_iter().flatten().find(|&&id| (points[id as usize] - *p).length() <= near) {
                return id;
            }
        }
        points.push(*p);
        boxes.entry(q.floor().as_ivec3().to_array()).or_default().push(points.len() as u32 - 1);
        points.len() as u32 - 1
    }).collect();
    let tris: Vec<[u32; 3]> = ids.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]).collect();
    let mut sides = HashMap::<(u32, u32), u32>::new();
    for t in &tris {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *sides.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let open = tris.is_empty() || sides.values().any(|n| n % 2 == 1);
    // No plane of a face may have points on both sides, by more than what rounding makes.
    let slack = size * 1e-3;
    use rayon::prelude::*;
    let dented = tris.par_iter().any(|t| {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a);
        let longest = (b - a).length().max((c - a).length()).max((c - b).length());
        // Slivers have no direction that one could rely on.
        if n.length() <= longest * slack {
            return false;
        }
        let n = n.normalize();
        let (mut under, mut over) = (false, false);
        points.iter().any(|p| {
            let d = (*p - a).dot(n);
            under |= d < -slack;
            over |= d > slack;
            under && over
        })
    });
    (open, dented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_tell_roles() {
        assert_eq!(["SM_Rock", "UCX_SM_Rock_00", "ubx_a", "SM_Rock_LOD0", "SM_Rock_lod2", "SM_LODGE"].map(role), [Role::Shown, Role::Collision, Role::Collision, Role::Lod(0), Role::Lod(2), Role::Shown]);
        let all = ["A", "UCX_A", "B_LOD0", "B_LOD1", "B_LOD3", "C_LOD1", "C_LOD2"].map(named);
        let (j, levels) = jobs(&all);
        assert_eq!(levels, [0, 1, 2, 3]);
        assert_eq!(j.iter().map(|j| (j.solid, j.levels.clone())).collect::<Vec<_>>(), [(false, 0..u32::MAX), (true, 0..u32::MAX), (false, 0..1), (false, 1..3), (false, 3..u32::MAX), (false, 0..2), (false, 2..u32::MAX)]);
        assert!(!jobs(&["UCX_A", "UCX_B"].map(named)).0[0].solid);
    }

    fn file(n: &str) -> crate::model::Model {
        crate::model::load_with(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/check").join(n), n == "painted.fbx").unwrap()
    }

    #[test]
    fn levels_and_solids_of_files() {
        let m = file("named.fbx");
        assert_eq!(m.levels, [0, 1, 2, 3]);
        let c: Vec<_> = [0, 1, 2, 3, 9].map(|l| m.count(l)).into();
        // The base is always there, and the collision never.
        assert!(c.iter().all(|c| c.parts == 2) && c.windows(2).all(|c| c[1].triangles <= c[0].triangles) && c[3] == c[4], "{c:?}");
        assert_eq!((m.triangles, m.parts.iter().filter(|p| p.job.solid).count()), (c[0].triangles, 1));
        let flat = |n: &str| crate::mesh::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/check").join(n), true).unwrap();
        assert_eq!((flat("named.fbx").verts.len() as u64 / 3, flat("named.fbx").parts), (m.triangles, 2));

        // A group says so without any names, over nodes in between.
        let m = file("grouped.fbx");
        assert_eq!((m.levels.clone(), [0, 1, 2].map(|l| m.count(l).parts)), (vec![0, 1, 2], [2; 3]));
        assert!((m.count(1).max.y - 1.4).abs() < 1e-5 && (m.max.y - 1.3).abs() < 1e-5 && (flat("grouped.fbx").max - m.max).length() < 1e-5);

        let m = file("solids.fbx");
        assert_eq!((m.count(0).parts, m.min.y), (5, 0.0));
        let names = |solid| m.parts.iter().filter(move |p| p.job.solid == solid).map(|p| &m.nodes[p.node as usize].name);
        let got: Vec<_> = m.parts.iter().filter(|p| p.job.solid).map(|p| {
            let (n, s) = (&m.nodes[p.node as usize].name, &m.meshes[p.mesh as usize]);
            let (open, dented) = flaws(&m.corners[s.first as usize..(s.first + s.count) as usize].iter().map(|c| c.pos.into()).collect::<Vec<_>>());
            (n.as_str(), partner(n, names(false).map(|n| n.as_str())), open, dented)
        }).collect();
        assert_eq!(got, [("UCX_SM_Box_00", true, false, false), ("UCX_SM_Box_01", true, false, false), ("UCX_SM_Ball_01", true, false, false), ("UCX_SM_Bent_00", true, false, true), ("UCX_SM_Open", true, true, false),
            ("UBX_SM_Shape", true, false, false), ("USP_SM_Shape_LOD0_01", true, false, false), ("UCP_SM_Shape_02", true, false, false), ("UCX_SM_Nobody", false, false, false)]);
        assert_eq!(flat("solids.fbx").parts, 5);
    }

    /// Worked out by hand. What `about` in `model` prints for real files is what Maya says.
    #[test]
    fn pivots_in_the_world() {
        for (p, at) in file("pivots.fbx").parts.iter().zip([[0.5, 0.0, 0.5], [2.0, 0.0, 0.0], [3.846891, 1.2, 0.434808]]) {
            assert!((p.pivot.unwrap() - Vec3::from(at)).length() < 1e-4, "{:?}", p.pivot);
        }
    }

    #[test]
    fn colours_and_normals() {
        let m = file("painted.fbx");
        assert_eq!(m.colors.len(), m.corners.len());
        for (c, k) in m.corners.iter().zip(&m.colors).take(m.meshes[0].count as usize) {
            assert_eq!(*k, [c.pos[0] / 100.0 + 0.5, c.pos[1] / 100.0, c.pos[2] / 100.0 + 0.5, 1.0 - c.pos[1] / 100.0].map(|v| (v * 255.0).round() as u8));
        }
        assert_eq!((m.meshes.iter().map(|m| m.colors).collect::<Vec<_>>(), *m.colors.last().unwrap()), (vec![true, true, false], [255; 4]));
        assert_eq!(file("sides.fbx").meshes.iter().map(|m| m.blunt).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 4]);
        // Asked for, but not there.
        let bare = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/check/sides.fbx");
        assert!(crate::model::load_with(&bare, true).unwrap().colors.is_empty());
    }

    #[test]
    fn collisions_find_their_mesh() {
        let has = |s, m: &[&str]| partner(s, m.iter().copied());
        assert!(has("UCX_SM_Rock", &["x", "SM_Rock"]) && has("UCX_SM_Rock_00", &["SM_Rock"]) && has("ubx_sm_rock_12", &["SM_Rock"]));
        // A mesh that ends in a number itself: with and without one more.
        assert!(has("UCX_SM_Rock_01", &["SM_Rock_01"]) && has("UCX_SM_Rock_01_02", &["SM_Rock_01"]) && !has("UCX_SM_Rock_01_02", &["SM_Rock"]));
        assert!(has("UCX_SM_Rock_01", &["SM_Rock_LOD0"]) && has("UCX_SM_Rock_LOD0_01", &["SM_Rock_LOD0"]) && has("UCX_SM_Rock", &["SM_Rock_LOD0"]));
        assert!(!has("UCX_SM_Rock_a", &["SM_Rock"]) && !has("UCX_SM_Roc", &["SM_Rock"]) && !has("UCX_", &["SM_Rock"]));
    }

    #[test]
    fn flaws_of_solids() {
        let quad = |v: [[f32; 3]; 4]| { let v = v.map(Vec3::from); [v[0], v[1], v[2], v[0], v[2], v[3]] };
        let cube = |at: Vec3, s: f32| -> Vec<Vec3> {
            [quad([[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]]), quad([[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]]), quad([[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]]),
             quad([[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]]), quad([[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]]), quad([[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]])].concat().into_iter().map(|p| p * s + at).collect()
        };
        for (at, s) in [(Vec3::ZERO, 1.0), (Vec3::splat(300.0), 0.5), (Vec3::ZERO, 0.001), (Vec3::ZERO, 5000.0)] {
            let c = cube(at, s);
            assert_eq!(flaws(&c), (false, false), "{at} {s}");
            assert_eq!(flaws(&c[..30]), (true, false));
            // Corners that are a hair apart are still one.
            let shaken: Vec<Vec3> = c.iter().enumerate().map(|(i, p)| *p + Vec3::splat((i % 3) as f32 * s * 2e-6)).collect();
            assert_eq!(flaws(&shaken), (false, false), "{at} {s}");
            // One corner pushed in.
            let dented: Vec<Vec3> = c.iter().map(|p| if (*p - at - Vec3::splat(s)).length() < s * 1e-3 { *p - Vec3::splat(s * 0.6) } else { *p }).collect();
            assert_eq!(flaws(&dented), (false, true));
            assert_eq!(flaws(&[c.clone(), cube(at + Vec3::X * s * 3.0, s)].concat()), (false, true));
        }
        assert_eq!(flaws(&[]), (true, false));
        // A ball, smooth enough to have thin triangles at its ends.
        let p = |i: usize, j: usize| { let (a, b) = (i as f32 / 40.0 * std::f32::consts::TAU, j as f32 / 24.0 * std::f32::consts::PI); Vec3::new(a.cos() * b.sin(), b.cos(), a.sin() * b.sin()) };
        let ball: Vec<Vec3> = (0..40).flat_map(|i| (0..24).flat_map(move |j| [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j), p(i + 1, j + 1), p(i, j + 1)])).collect();
        assert_eq!(flaws(&ball), (false, false));
    }
}

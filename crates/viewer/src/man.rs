//! A person of 1.8 m to compare sizes with. The shape is part of the program (`person.bin`), without a texture.
//!
//! To put another one in its place, once, from the folder of this crate:
//! `CLIO_PERSON=<model.fbx> cargo test -p clio-viewer make_person -- --ignored --nocapture`
//! It is scaled to the height below, stands on the ground and looks towards +Z. The model itself is not needed later.
//!
//! With the feature `plain-person` a figure of simple shapes stands there instead, and `person.bin` is left out.
use clio_media::model::Corner;
use std::sync::LazyLock;

pub const HEIGHT: f32 = 1.8;
/// Lengths are whole numbers of these.
#[cfg(any(test, not(feature = "plain-person")))]
const UNIT: f32 = 1.0 / 16384.0;

/// Counts of points and of corners; then points (x, y, z, normal), and which point each corner is.
#[cfg(not(feature = "plain-person"))]
static DATA: &[u8] = include_bytes!("person.bin");

/// Half of its width with the arms.
pub static HALF: LazyLock<f32> = LazyLock::new(|| build().iter().fold(0.0, |a, c| a.max(c.pos[0].abs())));

/// Triangles, with the feet at the origin and the face towards +Z.
#[cfg(not(feature = "plain-person"))]
pub fn build() -> Vec<Corner> {
    let word = |i: usize| u32::from_le_bytes(DATA[i..i + 4].try_into().unwrap());
    let half = |i: usize| u16::from_le_bytes([DATA[i], DATA[i + 1]]);
    let (n, corners) = (word(0) as usize, word(4) as usize);
    let at = |i: usize| half(i) as i16 as f32 * UNIT;
    let point = |i: usize| Corner { pos: [at(i), half(i + 2) as f32 * UNIT, at(i + 4)], nrm: word(i + 6) };
    (0..corners).map(|i| point(8 + half(8 + n * 10 + i * 2) as usize * 10)).collect()
}

/// Rounded sticks: from, its radius, to, its radius, how deep it is for its width. Those beside the middle are there twice.
#[cfg(feature = "plain-person")]
#[rustfmt::skip]
const STICKS: &[([f32; 3], f32, [f32; 3], f32, f32)] = &[
    ([0.0, 1.66, 0.01], 0.085, [0.0, 1.70, 0.01], 0.10, 1.0),      // head
    ([0.0, 1.42, 0.0], 0.06, [0.0, 1.58, 0.0], 0.05, 1.0),         // neck
    ([0.0, 1.15, 0.0], 0.14, [0.0, 1.32, 0.0], 0.17, 0.65),        // chest
    ([0.0, 0.97, 0.0], 0.16, [0.0, 1.10, 0.0], 0.14, 0.7),         // hips
    ([0.05, 1.39, 0.0], 0.065, [0.18, 1.39, 0.0], 0.06, 1.0),      // shoulder
    ([0.21, 1.38, 0.0], 0.052, [0.25, 1.12, 0.0], 0.042, 1.0),     // upper arm
    ([0.25, 1.11, 0.0], 0.041, [0.27, 0.87, 0.03], 0.03, 1.0),     // forearm
    ([0.272, 0.82, 0.03], 0.036, [0.275, 0.73, 0.04], 0.028, 0.8), // hand
    ([0.09, 0.92, 0.0], 0.082, [0.10, 0.52, 0.0], 0.055, 1.0),     // thigh
    ([0.10, 0.50, 0.0], 0.053, [0.10, 0.10, -0.01], 0.038, 1.0),   // shin
    ([0.10, 0.04, -0.03], 0.04, [0.105, 0.035, 0.14], 0.035, 1.0), // foot
];

/// Triangles, with the feet at the origin and the face towards +Z.
#[cfg(feature = "plain-person")]
pub fn build() -> Vec<Corner> {
    use glam::Vec3;
    const AROUND: usize = 24;
    const RINGS: usize = 6; // of each end
    let mut all: Vec<(Vec3, Vec3)> = vec![];
    for &(from, r, to, s, deep) in STICKS {
        for side in if from[0] == 0.0 && to[0] == 0.0 { &[1.0][..] } else { &[1.0, -1.0] } {
            let (a, b) = (Vec3::from(from) * Vec3::new(*side, 1.0, 1.0), Vec3::from(to) * Vec3::new(*side, 1.0, 1.0));
            let axis = (b - a).normalize();
            let (u, v) = axis.any_orthonormal_pair();
            let point = |ring: usize, i: usize| {
                // The ring in the middle is there twice, once for each end.
                let end = ring > RINGS;
                let up = ((ring - end as usize) as f32 / RINGS as f32 - 1.0) * std::f32::consts::FRAC_PI_2;
                let turn = (i % AROUND) as f32 / AROUND as f32 * std::f32::consts::TAU;
                let d = axis * up.sin() + (u * turn.cos() + v * turn.sin()) * up.cos();
                let (c, r) = if end { (b, s) } else { (a, r) };
                (c + d * r * Vec3::new(1.0, 1.0, deep), (d / Vec3::new(1.0, 1.0, deep)).normalize())
            };
            for ring in 0..=RINGS * 2 {
                for i in 0..AROUND {
                    let [p, q, s, t] = [point(ring, i), point(ring, i + 1), point(ring + 1, i + 1), point(ring + 1, i)];
                    all.extend([p, q, s, p, s, t]);
                }
            }
        }
    }
    let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(a, b), (p, _)| (a.min(p.y), b.max(p.y)));
    all.iter().map(|(p, n)| Corner { pos: [p.x, (p.y - lo) / (hi - lo) * HEIGHT, p.z], nrm: clio_media::model::pack(*n, 0) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn bounds(v: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
        v.fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)))
    }

    #[test]
    fn is_a_person_of_180_cm() {
        let v = build();
        let (lo, hi) = bounds(v.iter().map(|c| c.pos.into()));
        assert!((hi.y - HEIGHT).abs() < 1e-3 && lo.y == 0.0, "{lo} {hi}");
        assert!((hi.x + lo.x).abs() < 0.01 && (0.2..0.6).contains(&*HALF), "{lo} {hi}");
        // The feet point to the front.
        let (toes, _) = bounds(v.iter().filter(|c| c.pos[1] < 0.1).map(|c| Vec3::from(c.pos)));
        let (_, front) = bounds(v.iter().filter(|c| c.pos[1] < 0.1).map(|c| Vec3::from(c.pos)));
        let (_, shin) = bounds(v.iter().filter(|c| (0.2..0.3).contains(&c.pos[1])).map(|c| Vec3::from(c.pos)));
        assert!(front.z > shin.z + 0.05 && toes.z < 0.0, "{toes} {front} {shin}");
        // Closed: the triangles hold a volume, that of a person.
        let volume: f32 = v.chunks(3).map(|t| Vec3::from(t[0].pos).dot(Vec3::from(t[1].pos).cross(t[2].pos.into())) / 6.0).sum();
        assert!((0.05..0.12).contains(&volume), "{volume}");
        #[cfg(not(feature = "plain-person"))]
        assert!(DATA.len() < 1 << 20);
    }

    #[test]
    #[ignore]
    fn make_person() {
        let m = clio_media::model::load(std::env::var("CLIO_PERSON").unwrap().as_ref()).unwrap();
        let k = HEIGHT / (m.max.y - m.min.y);
        println!("{} m high, times {k}; {} triangles", m.max.y - m.min.y, m.triangles);
        let foot = Vec3::new((m.min.x + m.max.x) * 0.5, m.min.y, (m.min.z + m.max.z) * 0.5);
        let (mut points, mut index) = (std::collections::HashMap::new(), vec![]);
        let mut all = vec![];
        for p in &m.parts {
            let mesh = &m.meshes[p.mesh as usize];
            // Normals stay as they are: parts are expected to be only moved and scaled evenly.
            let (_, turn, _) = p.world.to_scale_rotation_translation();
            assert!(turn.angle_between(glam::Quat::IDENTITY) < 1e-3, "a part is turned: freeze its transform first");
            for c in &m.corners[mesh.first as usize..(mesh.first + mesh.count) as usize] {
                let q = ((p.world.transform_point3(c.pos.into()) - foot) * k / UNIT).round();
                // Without the bits for edges.
                let key = (q.x as i16, q.y as u16, q.z as i16, c.nrm & 0x0fff_ffff);
                index.push(*points.entry(key).or_insert_with(|| {
                    all.push(key);
                    u16::try_from(all.len() - 1).expect("too many points")
                }));
            }
        }
        let mut out = vec![];
        out.extend((all.len() as u32).to_le_bytes());
        out.extend((index.len() as u32).to_le_bytes());
        for (x, y, z, n) in &all {
            out.extend(x.to_le_bytes());
            out.extend(y.to_le_bytes());
            out.extend(z.to_le_bytes());
            out.extend(n.to_le_bytes());
        }
        out.extend(index.iter().flat_map(|i| i.to_le_bytes()));
        println!("{} points, {} bytes", all.len(), out.len());
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/person.bin"), out).unwrap();
    }
}

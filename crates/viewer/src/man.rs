//! A person of 1.8 m to compare sizes with, made here out of a few rounded shapes.
use clio_media::model::{Corner, pack};
use glam::{IVec3, Vec3, vec3};
use std::collections::HashMap;

pub const HEIGHT: f32 = 1.8;
/// Half of its width with the arms.
pub const HALF: f32 = 0.36;
const CELL: f32 = 0.016;

/// Distance to a cone with round ends.
fn limb(p: Vec3, a: Vec3, b: Vec3, ra: f32, rb: f32) -> f32 {
    let (pa, ba) = (p - a, b - a);
    let h = (pa.dot(ba) / ba.length_squared()).clamp(0.0, 1.0);
    (pa - ba * h).length() - (ra + (rb - ra) * h)
}

fn egg(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let q = p - c;
    let (k, g) = ((q / r).length(), (q / (r * r)).length());
    if g < 1e-6 { -r.min_element() } else { k * (k - 1.0) / g }
}

/// Joins two shapes with a soft edge.
fn join(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn shape(p: Vec3) -> f32 {
    // Both sides are the same.
    let p = vec3(p.x.abs(), p.y, p.z);
    let trunk = [
        egg(p, vec3(0.0, 1.32, 0.0), vec3(0.165, 0.20, 0.108)),
        egg(p, vec3(0.0, 1.11, 0.005), vec3(0.143, 0.18, 0.096)),
        egg(p, vec3(0.0, 0.95, -0.005), vec3(0.156, 0.125, 0.106)),
        limb(p, vec3(0.0, 1.44, -0.005), vec3(0.155, 1.43, -0.005), 0.050, 0.056),
    ];
    let mut d = trunk.into_iter().reduce(|a, b| join(a, b, 0.06)).unwrap();
    d = join(d, limb(p, vec3(0.0, 1.44, -0.01), vec3(0.0, 1.60, 0.005), 0.056, 0.050), 0.04);
    let head = join(egg(p, vec3(0.0, 1.692, 0.005), vec3(0.077, 0.108, 0.095)), egg(p, vec3(0.0, 1.635, 0.025), vec3(0.055, 0.062, 0.066)), 0.03);
    d = join(d, head, 0.02);
    let arm = join(limb(p, vec3(0.185, 1.42, -0.005), vec3(0.250, 1.13, -0.015), 0.050, 0.038), limb(p, vec3(0.250, 1.13, -0.015), vec3(0.290, 0.885, 0.035), 0.038, 0.026), 0.004);
    let arm = join(arm, egg(p, vec3(0.305, 0.80, 0.055), vec3(0.026, 0.088, 0.042)), 0.025);
    d = join(d, arm, 0.03);
    let leg = join(limb(p, vec3(0.092, 0.90, 0.0), vec3(0.100, 0.50, 0.008), 0.086, 0.055), limb(p, vec3(0.100, 0.49, 0.004), vec3(0.106, 0.09, -0.018), 0.055, 0.037), 0.004);
    let foot = limb(p, vec3(0.107, 0.042, -0.035), vec3(0.120, 0.030, 0.135), 0.042, 0.030);
    join(join(d, leg, 0.035), foot, 0.03).max(-p.y)
}

/// Triangles, with the feet at the origin and the face towards +Z.
pub fn build() -> Vec<Corner> {
    let (lo, hi) = (IVec3::new(-24, -2, -10), IVec3::new(24, 116, 14));
    let at = |i: IVec3| i.as_vec3() * CELL;
    let size = hi - lo;
    let index = |i: IVec3| ((i.x - lo.x) + size.x * ((i.y - lo.y) + size.y * (i.z - lo.z))) as usize;
    let mut field = vec![0.0; (size.x * size.y * size.z) as usize];
    let every = |hi: IVec3| (lo.z..hi.z).flat_map(move |z| (lo.y..hi.y).flat_map(move |y| (lo.x..hi.x).map(move |x| IVec3::new(x, y, z))));
    for i in every(hi) {
        field[index(i)] = shape(at(i));
    }
    let d = |i: IVec3| field[index(i)];
    // One point in each cell that the surface goes through, then a square around each edge that crosses it.
    let mut points = HashMap::new();
    for c in every(hi - 1) {
        let corner = |n: i32| c + IVec3::new(n & 1, n >> 1 & 1, n >> 2 & 1);
        let (mut sum, mut n) = (Vec3::ZERO, 0.0);
        for (a, b) in (0..8).flat_map(|a| [1, 2, 4].into_iter().filter(move |b| a & b == 0).map(move |b| (a, a | b))) {
            let (x, y) = (d(corner(a)), d(corner(b)));
            if (x < 0.0) != (y < 0.0) {
                sum += at(corner(a)).lerp(at(corner(b)), x / (x - y));
                n += 1.0;
            }
        }
        if n > 0.0 {
            points.insert(c, sum / n);
        }
    }
    let mut out = vec![];
    for i in every(hi - 1) {
        for ax in 0..3 {
            let e = IVec3::AXES[ax];
            let (a, b) = (d(i), d(i + e));
            if (a < 0.0) == (b < 0.0) {
                continue;
            }
            let (u, v) = (IVec3::AXES[(ax + 1) % 3], IVec3::AXES[(ax + 2) % 3]);
            let q = [i - u - v, i - v, i, i - u].map(|c| points[&c]);
            for t in [[0, 1, 2], [0, 2, 3]] {
                let t = if a < 0.0 { t } else { [t[0], t[2], t[1]] };
                out.extend(t.map(|k| {
                    let p = q[k];
                    let g = |e: Vec3| shape(p + e * 1e-3) - shape(p - e * 1e-3);
                    let n = Vec3::new(g(Vec3::X), g(Vec3::Y), g(Vec3::Z));
                    Corner { pos: p.into(), nrm: pack(n.normalize_or(Vec3::NEG_Y), 0) }
                }));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_a_person_of_180_cm() {
        let v = build();
        let (lo, hi) = v.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), c| (a.min(c.pos.into()), b.max(c.pos.into())));
        assert!((hi.y - HEIGHT).abs() < 0.006 && lo.y.abs() < 0.006, "{lo} {hi}");
        assert!(hi.x < HALF && (hi.x + lo.x).abs() < 1e-3 && hi.x > 0.28, "{lo} {hi}");
        // Closed: the triangles hold a volume, that of a person.
        let volume: f32 = v.chunks(3).map(|t| Vec3::from(t[0].pos).dot(Vec3::from(t[1].pos).cross(t[2].pos.into())) / 6.0).sum();
        assert!((0.05..0.09).contains(&volume), "{volume}");
    }
}

//! The endless grid with numbers on its axes, after `core/grid.py` of Arkitekt: which lines there are at a distance, how
//! strong they are, and where numbers stand. Everything changes smoothly with the distance.
use crate::orbit::{Orbit, Sight};
use clio_viewer::View;
use glam::{Vec2, Vec3};

/// Each step between numbers is this many times the one before: 4 cm, 20 cm, 1 m, 5 m, 25 m, 125 m ...
const BASE: f32 = 5.0;
/// A step is used from this many times its length away.
const FROM: f32 = 2.0;
/// Height of the numbers for each metre of distance, and of the smallest.
const TEXT: f32 = 0.045;
const TEXT_MIN: f32 = 0.006;
/// Farthest numbers, in distances.
const FAR: f32 = 40.0;
/// Space between numbers on screen.
const GAP: f32 = 40.0;
pub const LINES: usize = 5;

/// Not finer than 4 cm. Divided at the end, so that whole metres are whole.
fn step(k: i32) -> f32 {
    BASE.powi(k) / 25.0
}

/// The step in use, and how far it is to the next one (0 to 1).
fn level(dist: f32) -> (i32, f32) {
    let l = (dist / (step(0) * FROM)).log(BASE).max(0.0);
    (l as i32, l.fract())
}

/// Lines: step, strength, and how thick they are (0 to 1). The finest are a fifth of the step between numbers. On the way
/// to the next level they go, and each of the others becomes what the one below it was; so going nearer only adds lines.
pub fn at(dist: f32) -> [(f32, f32, f32); LINES] {
    let (k, t) = level(dist);
    let s = step(k);
    [(s / BASE, 0.35 * (1.0 - t), 0.0), (s, 0.55 - 0.2 * t, 0.0), (s * BASE, 0.85 - 0.3 * t, 1.0 - t), (s * 25.0, 0.85, 1.0), (s * 125.0, 0.85 * t, t)]
}

/// How strong the numbers are that the next level does not have. They stay until its first one is in the picture,
/// and are gone before they touch each other.
fn strength(t: f32) -> f32 {
    1.0 - ((t - 0.42) / 0.45).clamp(0.0, 1.0)
}

pub fn height(dist: f32) -> f32 {
    // Smaller where they are as long as "-0.04", so that each has its place.
    let h = dist * TEXT * (0.75 + 0.25 * (dist / (step(1) * FROM)).log(BASE).clamp(0.0, 1.0));
    // Not over everything where a pebble fills the picture.
    h.max(TEXT_MIN.min(h * 2.0))
}

/// Two axes that span it: the ground, or what one looks at from the side.
pub fn plane(v: View) -> [Vec3; 2] {
    match v {
        View::Persp | View::Top => [Vec3::X, Vec3::Z],
        View::Front => [Vec3::X, Vec3::Y],
        View::Side => [Vec3::Z, Vec3::Y],
    }
}

/// How far away the grid is seen from: the target, or the ground when that is farther.
pub fn distance(o: &Orbit) -> f32 {
    if o.flat() { o.dist } else { o.dist.max(o.eye().y.abs()) }
}

fn written(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

#[derive(Clone, Debug)]
pub struct Label {
    pub text: String,
    /// Middle of the text.
    pub at: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub strength: f32,
}

/// `width`: of a text, in heights.
pub fn labels(o: &Orbit, s: &Sight, size: (u32, u32), width: impl Fn(&str) -> f32) -> Vec<Label> {
    let (dist, axes) = (distance(o), plane(o.view));
    let (k, t) = level(dist);
    let (h, far) = (height(dist), dist * FAR);
    let [side, _, back] = o.axes();
    // Read along the first axis, upright, and never from behind.
    let right = if side.dot(axes[0]) < 0.0 { -axes[0] } else { axes[0] };
    let out = axes[0].cross(axes[1]);
    let to_eye = if o.flat() { back } else { o.eye() };
    let up = (if to_eye.dot(out) < 0.0 { -out } else { out }).cross(right);
    let screen = |p: Vec3| {
        let c = s.clip * (p - s.origin).extend(1.0);
        (c.w > 1e-6 && c.x.abs() <= c.w && c.y.abs() <= c.w).then(|| Vec2::new((c.x / c.w + 1.0) * 0.5 * size.0 as f32, (1.0 - c.y / c.w) * 0.5 * size.1 as f32))
    };
    let (mut v, mut taken): (Vec<Label>, Vec<(Vec2, Vec2)>) = (vec![], vec![]);
    let mut put = |text: String, at: Vec3, strength: f32| {
        let Some(p) = screen(at) else { return false };
        // Its own size on screen, however it lies.
        let side = |d: Vec3| screen(at + d).map_or(Vec2::ZERO, |q| (q - p).abs());
        let half = (side(right * (width(&text) * h * 0.5)) + side(up * (h * 0.5))).max(Vec2::new(GAP * 0.4, GAP * 0.2)) + 3.0;
        if taken.iter().any(|(q, r)| (*q - p).abs().cmplt(*r + half).all()) {
            return false;
        }
        taken.push((p, half));
        v.push(Label { text, at, right, up, strength });
        true
    };
    put("0".into(), Vec3::ZERO, 1.0);
    // The coarse ones first: they stay, and the finer ones stand between them.
    for (n, strength) in [(k + 2, 1.0), (k + 1, 1.0), (k, strength(t))] {
        if strength <= 0.02 {
            continue;
        }
        for (ax, sign) in axes.iter().flat_map(|a| [(*a, 1.0), (*a, -1.0)]) {
            let (mut before, mut seen) = (None::<Vec2>, false);
            // Begin where the axis is near instead of counting from the origin.
            let along = o.target.dot(ax) * sign;
            let first = (((along - far) / step(n)).floor() as i64).max(1);
            for i in first..first + 4000 {
                let x = i as f32 * step(n);
                let p = ax * (x * sign);
                if (p - s.origin).length() > far && x > along {
                    break;
                }
                let Some(q) = screen(p) else {
                    if seen { break }
                    continue;
                };
                seen = true;
                // Too close together, as near the horizon.
                if before.is_some_and(|b| (q - b).length() < GAP) {
                    break;
                }
                before = Some(q);
                // Every fifth is one of the coarser ones.
                if n == k + 2 || i % 5 != 0 {
                    put(written(x * sign), p, strength);
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_of_lines_and_numbers() {
        for (d, number) in [(1300.0, 625.0), (260.0, 125.0), (60.0, 25.0), (12.0, 5.0), (9.9, 1.0), (2.1, 1.0), (1.9, 0.2), (0.41, 0.2), (0.39, 0.04), (0.09, 0.04), (0.001, 0.04)] {
            let s = step(level(d).0);
            assert!(s == number && (at(d)[0].0 / (number / 5.0) - 1.0).abs() < 1e-5, "{d}: {s} {:?}", at(d));
        }
        assert_eq!([-0.2, 0.04, 5.0, 125.0, -0.0].map(written), ["-0.2", "0.04", "5", "125", "0"]);
        // All the numbers there can be, without a rest of the arithmetic.
        for k in 0..6 {
            for i in 1..2000i64 {
                let hundredths = i * 4 * 5i64.pow(k);
                let want = format!("{}.{:02}", hundredths / 100, hundredths % 100);
                let x = i as f32 * step(k as i32);
                assert_eq!(written(x), want.trim_end_matches('0').trim_end_matches('.'));
                assert_eq!(written(-x), format!("-{}", written(x)));
            }
        }
    }

    #[test]
    fn nothing_jumps() {
        let find = |v: &[(f32, f32, f32)], s: f32| v.iter().find(|l| (l.0 / s - 1.0).abs() < 1e-3).map_or((0.0, 0.0), |l| (l.1, l.2));
        // Of the numbers at whole steps of level n.
        let number = |n: i32, d: f32| match level(d) {
            (k, _) if n > k => 1.0,
            (k, t) if n == k => strength(t),
            _ => 0.0,
        };
        let mut d = 0.05;
        while d < 5000.0 {
            let n = d * 1.01;
            let (a, b) = (at(d), at(n));
            for s in a.iter().chain(&b).map(|l| l.0) {
                let ((x, m), (y, w)) = (find(&a, s), find(&b, s));
                assert!((x - y).abs() < 0.01 && (m - w).abs() < 0.01, "{s} at {d}: {x} {y} {m} {w}");
                // Those that are there stay, or grow, on the way nearer.
                assert!(x >= y - 1e-4 || s > step(level(d).0) * 30.0, "{s} at {d}: {x} {y}");
            }
            for i in 0..8 {
                assert!((number(i, d) - number(i, n)).abs() < 0.02, "{i} at {d}");
            }
            assert!((height(n) / height(d) - 1.0).abs() < 0.02);
            d = n;
        }
    }

    #[test]
    fn numbers_at_every_distance() {
        let size = (1200, 800);
        for view in [View::Persp, View::Top, View::Front, View::Side] {
            let mut dist = 0.1;
            while dist < 2000.0 {
                let o = Orbit { view, yaw: 0.6, pitch: 0.35, dist, ..Default::default() };
                let v = labels(&o, &o.sight(size, dist * 100.0), size, |t| t.len() as f32 * 0.72);
                assert!(v.iter().any(|l| l.text != "0"), "{view:?} {dist}: {v:?}");
                assert!(v.iter().all(|l| l.text.trim_start_matches('-').len() < 6), "{view:?} {dist}: {v:?}");
                // None is left out in the row from left to right.
                if view == View::Front {
                    let s = step(level(dist).0);
                    let n: Vec<i64> = v.iter().filter(|l| l.at.x > 0.0 && (l.strength < 1.0 || level(dist).1 < 0.42)).map(|l| (l.at.x / s).round() as i64).collect();
                    let last = n.iter().max().copied().unwrap_or(0);
                    assert!((1..last).all(|i| i % 5 == 0 || n.contains(&i)), "{dist}: {n:?}");
                }
                dist *= 1.03;
            }
        }
    }

    #[test]
    fn numbers_stay_apart_and_can_be_read() {
        let size = (1200, 800);
        for view in [View::Persp, View::Top, View::Front, View::Side] {
            for (dist, yaw, pitch) in [(12.0, 0.6, 0.3), (0.3, 2.8, 0.8), (300.0, -2.0, 0.1), (3.0, 1.5, -0.4)] {
                let o = Orbit { view, yaw, pitch, dist, ..Default::default() };
                let s = o.sight(size, dist * 100.0);
                let v = labels(&o, &s, size, |t| t.len() as f32 * 0.6);
                assert!(v.len() > 2 && v.len() < 120, "{view:?} {dist}: {}", v.len());
                let px = |p: Vec3| {
                    let c = s.clip.project_point3(p - s.origin);
                    Vec2::new(c.x * 600.0, -c.y * 400.0)
                };
                for (i, a) in v.iter().enumerate() {
                    let (r, u) = (px(a.at + a.right * 0.01 * dist) - px(a.at), px(a.at + a.up * 0.01 * dist) - px(a.at));
                    // Not mirrored; to the right in the middle of the picture.
                    assert!(r.perp_dot(u) < 0.0, "{view:?} {a:?}");
                    for b in &v[i + 1..] {
                        let d = (px(a.at) - px(b.at)).abs();
                        assert!(d.x > 15.0 || d.y > 8.0, "{a:?} {b:?}");
                    }
                }
                let zero = v.iter().find(|l| l.text == "0").unwrap();
                assert!(px(zero.at + zero.right * 0.01 * dist).x > px(zero.at).x);
            }
        }
    }
}

//! The endless grid with numbers on its axes, after `core/grid.py` of Arkitekt: which lines there are at a distance, how
//! strong they are, and where numbers stand. Everything changes smoothly with the distance.
use crate::orbit::{Orbit, Sight};
use clio_viewer::View;
use glam::{Vec2, Vec3};

/// Steps between numbers, in metres. From the last one on, each is five times the one before.
const STEPS: [f32; 6] = [0.05, 0.1, 0.25, 0.5, 1.0, 5.0];
/// A step is used from this many times its length away.
const FROM: f32 = 2.0;
/// Height of the numbers for each metre of distance, and of the smallest.
const TEXT: f32 = 0.045;
const TEXT_MIN: f32 = 0.006;
/// Farthest numbers, in distances.
const FAR: f32 = 40.0;
/// Space between numbers on screen.
const GAP: f32 = 40.0;
pub const LINES: usize = 8;

fn step(i: usize) -> f32 {
    if i < STEPS.len() { STEPS[i] } else { STEPS[5] * 5f32.powi(i as i32 - 5) }
}

/// The place in the row of steps, and how far it is to the next one.
fn level(dist: f32) -> (usize, f32) {
    let k = (0..20).rev().find(|&i| dist >= step(i) * FROM).unwrap_or(0);
    let (a, b) = (step(k) * FROM, step(k + 1) * FROM);
    (k, ((dist / a).ln() / (b / a).ln()).clamp(0.0, 1.0))
}

fn whole(a: f32, b: f32) -> bool {
    let q = a / b;
    q > 0.5 && (q - q.round()).abs() < 1e-3
}

/// Lines of one level: step, strength, and how thick they are (0 to 1).
fn lines(k: usize) -> [(f32, f32, f32); 4] {
    // The next step that is a clear group of these.
    let above = |s: f32| (0..24).map(step).find(|&n| n > s * 3.5 && whole(n, s)).unwrap();
    let (s, a) = (step(k), above(step(k)));
    [(s / 5.0, 0.35, 0.0), (s, 0.55, 0.0), (a, 0.85, 1.0), (above(a), 0.85, 1.0)]
}

/// Those of two levels on top of each other, the one going as the other comes.
pub fn at(dist: f32) -> Vec<(f32, f32, f32)> {
    let (k, t) = level(dist);
    let mut v: Vec<(f32, f32, f32)> = vec![];
    for (k, w) in [(k, 1.0 - t), (k + 1, t)] {
        for (s, a, m) in lines(k) {
            match v.iter_mut().find(|l| (l.0 / s - 1.0).abs() < 1e-3) {
                Some(l) => (l.1, l.2) = (l.1 + a * w, l.2 + m * w),
                None => v.push((s, a * w, m * w)),
            }
        }
    }
    v
}

/// How strong a number is. One that the next level does not have goes in the first half of the way, and new ones come in the other.
fn strength(v: f32, dist: f32) -> f32 {
    let (k, t) = level(dist);
    match (whole(v, step(k)), whole(v, step(k + 1))) {
        (true, true) => 1.0,
        (true, false) => (1.0 - t * 2.0).max(0.0),
        (false, true) => (t * 2.0 - 1.0).max(0.0),
        _ => 0.0,
    }
}

pub fn height(dist: f32) -> f32 {
    // Not over everything where a pebble fills the picture.
    (dist * TEXT).max(TEXT_MIN.min(dist * TEXT * 2.0))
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
    // Both levels while one goes and the other comes. The coarser one first: its numbers stay.
    let fine = if t < 0.5 { k } else { k + 1 };
    for ax in axes {
        for sign in [1.0, -1.0] {
            let (mut before, mut seen) = (None::<Vec2>, false);
            // Begin where the axis is near instead of counting from the origin.
            let along = o.target.dot(ax) * sign;
            let first = (((along - far) / step(fine)).floor() as i64).max(1);
            for i in first..first + 4000 {
                let x = i as f32 * step(fine);
                let p = ax * (x * sign);
                if (p - s.origin).length() > far && x > along {
                    break;
                }
                let Some(q) = screen(p) else {
                    if seen { break }
                    continue;
                };
                seen = true;
                let a = strength(x, dist);
                if a <= 0.02 {
                    continue;
                }
                // Too close together, as near the horizon.
                if before.is_some_and(|b| (q - b).length() < GAP) {
                    break;
                }
                before = Some(q);
                put(written(x * sign), p, a);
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
        for (d, number, line) in [(1300.0, 625.0, 125.0), (260.0, 125.0, 25.0), (60.0, 25.0, 5.0), (12.0, 5.0, 1.0), (2.1, 1.0, 0.2), (1.1, 0.5, 0.1), (0.55, 0.25, 0.05), (0.21, 0.1, 0.02), (0.11, 0.05, 0.01), (0.001, 0.05, 0.01)] {
            let (k, _) = level(d);
            assert!((step(k) - number).abs() < 1e-3 && (lines(k)[0].0 - line).abs() < 1e-3, "{d}: {} {:?}", step(k), lines(k));
        }
        assert_eq!([-0.25, 0.1, 5.0, 125.0, -0.0].map(written), ["-0.25", "0.1", "5", "125", "0"]);
    }

    #[test]
    fn nothing_jumps() {
        let find = |v: &[(f32, f32, f32)], s: f32| v.iter().find(|l| (l.0 / s - 1.0).abs() < 1e-3).map_or((0.0, 0.0), |l| (l.1, l.2));
        let mut d = 0.05;
        while d < 5000.0 {
            let n = d * 1.01;
            let (a, b) = (at(d), at(n));
            assert!(a.len() <= LINES);
            for s in a.iter().chain(&b).map(|l| l.0) {
                let ((x, m), (y, w)) = (find(&a, s), find(&b, s));
                assert!((x - y).abs() < 0.03 && (m - w).abs() < 0.04, "{s} at {d}: {x} {y} {m} {w}");
            }
            for i in 1..400 {
                let v = i as f32 * if d < 1.0 { 0.05 } else { 1.0 };
                assert!((strength(v, d) - strength(v, n)).abs() < 0.06, "{v} at {d}");
            }
            assert!((height(n) / height(d) - 1.0).abs() < 0.02);
            d = n;
        }
        // The first and last of a level are as strong as they are in the other.
        assert!(strength(0.1, 0.499) == 0.0 && strength(0.25, 0.499) > 0.98 && strength(0.25, 0.5) == 1.0);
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

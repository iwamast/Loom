//! The camera of the viewer window. Lengths are metres; Y is up.
use loom_viewer::View;
use glam::{Mat4, Vec2, Vec3};

pub const FOV: f32 = 45.0 * std::f32::consts::PI / 180.0;
const DIST: std::ops::RangeInclusive<f32> = 1e-4..=1e6;

#[derive(Clone, Copy, Debug)]
pub struct Orbit {
    pub view: View,
    pub yaw: f32,
    pub pitch: f32,
    /// What it turns around, and how far away that is.
    pub target: Vec3,
    pub dist: f32,
    /// Metres per second when flying.
    pub speed: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { view: View::Persp, yaw: 0.6, pitch: 0.32, target: Vec3::ZERO, dist: 5.0, speed: 2.0 }
    }
}

/// What is on screen, as the shaders take it.
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    /// From positions relative to `origin`; depth is 1 near and 0 far.
    pub clip: Mat4,
    pub origin: Vec3,
    pub near: f32,
    /// Depth of the box that is drawn in a flat view.
    pub deep: f32,
}

impl Orbit {
    pub fn flat(&self) -> bool {
        self.view != View::Persp
    }

    /// Right, up, and towards the eye.
    pub fn axes(&self) -> [Vec3; 3] {
        match self.view {
            View::Persp => {
                let back = Vec3::new(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), self.yaw.cos() * self.pitch.cos());
                let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
                [right, back.cross(right), back]
            }
            View::Top => [Vec3::X, Vec3::NEG_Z, Vec3::Y],
            View::Front => [Vec3::X, Vec3::Y, Vec3::Z],
            View::Side => [Vec3::NEG_Z, Vec3::Y, Vec3::X],
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.axes()[2] * self.dist
    }

    /// Half the height of what is seen at the target. A flat view shows as much as the other one at the same distance.
    fn half(&self) -> f32 {
        self.dist * (FOV * 0.5).tan()
    }

    pub fn per_px(&self, (_, h): (u32, u32)) -> f32 {
        2.0 * self.half() / h.max(1) as f32
    }

    /// `reach`: how far from the target something may lie that a flat view must still show.
    pub fn sight(&self, (w, h): (u32, u32), reach: f32) -> Sight {
        let aspect = w.max(1) as f32 / h.max(1) as f32;
        let [r, u, b] = self.axes();
        let turn = Mat4::from_mat3(glam::Mat3::from_cols(r, u, b).transpose());
        if self.flat() {
            let (half, deep) = (self.half(), reach * 2.0);
            // The nearest is at depth 1 here too.
            let p = Mat4::from_cols((Vec3::X / (half * aspect)).extend(0.0), (Vec3::Y / half).extend(0.0), (Vec3::Z / deep).extend(0.0), Vec3::new(0.0, 0.0, 0.5).extend(1.0));
            return Sight { clip: p * turn, origin: self.target, near: 0.0, deep };
        }
        // Without an end, and with depth stored the wrong way round, as fine near a pebble as behind a building.
        let near = (self.dist * 1e-3).clamp(1e-5, 0.005);
        Sight { clip: Mat4::perspective_infinite_reverse_rh(FOV, aspect, near) * turn, origin: self.eye(), near, deep: 0.0 }
    }

    /// The place at a depth from the depth buffer, under a pixel from the top left.
    pub fn at_depth(&self, at: Vec2, size: (u32, u32), s: &Sight, depth: f32) -> Vec3 {
        let [r, u, b] = self.axes();
        let d = (at - Vec2::new(size.0 as f32, size.1 as f32) * 0.5) * self.per_px(size);
        if self.flat() {
            return self.target + r * d.x - u * d.y + b * ((depth - 0.5) * s.deep);
        }
        self.eye() + (r * d.x - u * d.y - b * self.dist) * (s.near / depth / self.dist)
    }

    /// The same at the distance of the target.
    pub fn at_target(&self, at: Vec2, size: (u32, u32)) -> Vec3 {
        let [r, u, _] = self.axes();
        let d = (at - Vec2::new(size.0 as f32, size.1 as f32) * 0.5) * self.per_px(size);
        self.target + r * d.x - u * d.y
    }

    /// Shows a ball as large as it fits, from the same side as before.
    pub fn frame(&mut self, center: Vec3, radius: f32, (w, h): (u32, u32)) {
        let aspect = w.max(1) as f32 / h.max(1) as f32;
        let half = (FOV * 0.5).tan() * aspect.min(1.0);
        self.target = center;
        let fit = if self.flat() { radius / half } else { radius / half.atan().sin() };
        self.dist = (fit * 1.02).clamp(*DIST.start(), *DIST.end());
        self.speed = (radius * 0.8).clamp(0.2, 50.0);
    }

    pub fn rotate(&mut self, d: Vec2) {
        self.yaw -= d.x * 0.01;
        self.pitch = (self.pitch + d.y * 0.01).clamp(-1.55, 1.55);
    }

    /// The target stays under the mouse.
    pub fn pan(&mut self, d: Vec2, size: (u32, u32)) {
        let [r, u, _] = self.axes();
        self.target += (r * -d.x + u * d.y) * self.per_px(size);
    }

    /// Everything comes nearer to `at` by the same share, so that it stays where it is on screen.
    pub fn zoom(&mut self, f: f32, at: Vec3) {
        let dist = (self.dist / f).clamp(*DIST.start(), *DIST.end());
        self.target = at + (self.target - at) * (dist / self.dist);
        self.dist = dist;
    }

    /// Turns the head instead of going around the target.
    pub fn look(&mut self, d: Vec2) {
        let eye = self.eye();
        self.yaw -= d.x * 0.004;
        self.pitch = (self.pitch + d.y * 0.004).clamp(-1.55, 1.55);
        self.target = eye - self.axes()[2] * self.dist;
    }

    /// `to`: right, up (of the world) and ahead, each -1 to 1.
    pub fn fly(&mut self, to: Vec3, seconds: f32) {
        let [r, _, b] = self.axes();
        self.target += (r * to.x + Vec3::Y * to.y - b * to.z).normalize_or_zero() * self.speed * seconds;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (800, 500);

    fn px(o: &Orbit, p: Vec3) -> (Vec2, f32) {
        let s = o.sight(SIZE, 100.0);
        let c = s.clip.project_point3(p - s.origin);
        (Vec2::new((c.x + 1.0) * 400.0, (1.0 - c.y) * 250.0), c.z)
    }

    fn all() -> Vec<Orbit> {
        [View::Persp, View::Top, View::Front, View::Side].into_iter().map(|view| Orbit { view, yaw: 2.0, pitch: -0.7, target: Vec3::new(3.0, 1.0, -2.0), dist: 7.0, speed: 1.0 }).collect()
    }

    #[test]
    fn mouse_and_picture_agree() {
        for mut o in all() {
            let at = Vec2::new(620.0, 90.0);
            // A place read back from the depth buffer.
            let p = o.at_target(at, SIZE) + o.axes()[2] * 2.5;
            let (q, z) = px(&o, p);
            assert!((0.0..=1.0).contains(&z), "{:?} {z}", o.view);
            assert!((o.at_depth(q, SIZE, &o.sight(SIZE, 100.0), z) - p).length() < 1e-3, "{:?}", o.view);
            // It stays under the mouse while zooming.
            o.zoom(3.0, p);
            assert!((px(&o, p).0 - q).length() < 0.1);
            let t = o.target;
            o.pan(Vec2::new(40.0, -25.0), SIZE);
            assert!((px(&o, t).0 - Vec2::new(440.0, 225.0)).length() < 0.05);
        }
    }

    #[test]
    fn everything_fits_and_nothing_is_cut() {
        for mut o in all() {
            for r in [0.01, 1.0, 300.0] {
                o.frame(Vec3::splat(r), r, SIZE);
                for a in 0..64 {
                    let d = Vec3::new((a as f32).sin(), (a as f32 * 1.7).sin(), (a as f32 * 2.9).cos()).normalize() * r;
                    let s = o.sight(SIZE, r * 3.0);
                    let c = s.clip.project_point3(Vec3::splat(r) + d - s.origin);
                    assert!(c.abs().max_element() <= 1.0 && c.z > 0.0, "{:?} {r} {c}", o.view);
                }
            }
        }
        // A hand's breadth and a village in one picture.
        let o = Orbit { dist: 0.1, ..Default::default() };
        let s = o.sight(SIZE, 1.0);
        for d in [0.001, 0.01, 1.0, 5000.0] {
            let z = s.clip.project_point3(-o.axes()[2] * d).z;
            assert!(z > 0.0 && z < 1.0 && (o.sight(SIZE, 1.0).near / z / d - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn flying_and_looking() {
        let mut o = all()[0];
        let e = o.eye();
        o.look(Vec2::new(50.0, 20.0));
        assert!((o.eye() - e).length() < 1e-4);
        let ahead = -o.axes()[2];
        o.fly(Vec3::Z, 0.5);
        assert!((o.eye() - e - ahead * 0.5).length() < 1e-4);
        let e = o.eye();
        o.fly(Vec3::Y, 1.0);
        assert!((o.eye() - e - Vec3::Y).length() < 1e-4);
    }
}

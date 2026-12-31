use glam::{Mat4, Vec2, Vec3};

const FOV: f32 = 35.0 * std::f32::consts::PI / 180.0;

/// Orbit camera for meshes.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// Offset of the look-at point from the model centre, in model radii.
    pub target: Vec3,
}

impl Default for Camera {
    fn default() -> Self {
        Self { yaw: 0.7, pitch: 0.4, zoom: 1.0, target: Vec3::ZERO }
    }
}

impl Camera {
    /// Unit vector from the look-at point to the eye.
    fn dir(&self) -> Vec3 {
        Vec3::new(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), self.yaw.cos() * self.pitch.cos())
    }

    /// Eye distance in model radii: the model fits the shorter side at zoom 1.
    fn dist(&self, aspect: f32) -> f32 {
        let half = if aspect < 1.0 { ((FOV * 0.5).tan() * aspect).atan() } else { FOV * 0.5 };
        1.0 / half.sin() / self.zoom
    }

    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-1.5, 1.5);
    }

    /// Pan by a mouse movement in pixels so the model stays under the cursor.
    pub fn pan(&mut self, dx: f32, dy: f32, (w, h): (u32, u32)) {
        if w == 0 || h == 0 {
            return;
        }
        let per_px = 2.0 * self.dist(w as f32 / h as f32) * (FOV * 0.5).tan() / h as f32;
        let back = self.dir();
        let right = Vec3::Y.cross(back).normalize();
        self.target += (right * -dx + back.cross(right) * dy) * per_px;
    }

    /// View-projection matrix and eye position in world space.
    pub fn matrix(&self, center: Vec3, radius: f32, (w, h): (u32, u32)) -> (Mat4, Vec3) {
        let aspect = w as f32 / h as f32;
        let dist = self.dist(aspect) * radius;
        let at = center + self.target * radius;
        let eye = at + self.dir() * dist;
        // After panning and rotating, the model may be nearer or farther than the look-at point.
        let reach = radius * (1.1 + self.target.length());
        let proj = Mat4::perspective_rh(FOV, aspect, (dist - reach).max(dist * 0.01), dist + reach);
        (proj * Mat4::look_at_rh(eye, at, Vec3::Y), eye)
    }
}

/// Pan and zoom for textures.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flat {
    /// Image position at the middle of the window, in pixels from the middle of the image.
    pub at: Vec2,
    /// Screen pixels per image pixel; fitted to the window until the user zooms.
    pub zoom: Option<f32>,
}

impl Flat {
    pub fn scale(&self, image: Vec2, view: Vec2) -> f32 {
        // Small images are not enlarged beyond their pixels when fitted.
        self.zoom.unwrap_or_else(|| (view / image).min_element().min(1.0)).max(1e-4)
    }

    /// The picture has another size from now on, and the same part of it stays in sight.
    pub fn resize(&mut self, old: Vec2, new: Vec2) {
        if old.min_element() > 0.0 && new.min_element() > 0.0 {
            let k = new / old;
            self.at *= k;
            self.zoom = self.zoom.map(|z| z / k.x);
        }
    }

    pub fn pan(&mut self, d: Vec2, image: Vec2, view: Vec2) {
        self.at -= d / self.scale(image, view);
    }

    /// Zoom by `f`, keeping the image position under `cursor` (from the window's top left) in place.
    pub fn zoom_at(&mut self, f: f32, cursor: Vec2, image: Vec2, view: Vec2) {
        let old = self.scale(image, view);
        let fit = Flat::default().scale(image, view);
        let new = (old * f).clamp(fit.min(1.0) * 0.25, 64.0);
        let d = cursor - view * 0.5;
        self.at += d / old - d / new;
        self.zoom = Some(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_size_shows_the_same_part() {
        let mut f = Flat { at: Vec2::new(100.0, -50.0), zoom: Some(2.0) };
        f.resize(Vec2::splat(1024.0), Vec2::splat(2048.0));
        assert_eq!((f.at, f.zoom), (Vec2::new(200.0, -100.0), Some(1.0)));
        let mut f = Flat::default();
        f.resize(Vec2::splat(1024.0), Vec2::splat(512.0));
        assert_eq!((f.at, f.zoom), (Vec2::ZERO, None));
    }

    #[test]
    fn pan_keeps_model_under_cursor() {
        for size in [(720, 480), (400, 900)] {
            for (yaw, pitch, zoom) in [(0.7, 0.4, 1.0), (-2.0, -1.2, 5.0), (3.0, 1.5, 0.3)] {
                let mut cam = Camera { yaw, pitch, zoom, ..Default::default() };
                let (c, r) = (Vec3::new(10.0, -3.0, 5.0), 42.0);
                cam.pan(60.0, -35.0, size);
                let p = cam.matrix(c, r, size).0.project_point3(c);
                let px = (p.x * 0.5 * size.0 as f32, -p.y * 0.5 * size.1 as f32);
                assert!((px.0 - 60.0).abs() < 0.1 && (px.1 + 35.0).abs() < 0.1, "{px:?}");
                assert!((0.0..=1.0).contains(&p.z));
            }
        }
    }

    #[test]
    fn zoom_keeps_pixel_under_cursor() {
        let (image, view, cur) = (Vec2::new(4096.0, 2048.0), Vec2::new(800.0, 600.0), Vec2::new(700.0, 100.0));
        let under = |f: &Flat| f.at + (cur - view * 0.5) / f.scale(image, view);
        let mut f = Flat::default();
        assert_eq!(f.scale(image, view), 800.0 / 4096.0);
        let p = under(&f);
        for _ in 0..12 {
            f.zoom_at(1.5, cur, image, view);
        }
        assert!((under(&f) - p).length() < 0.05);
        f.pan(Vec2::new(64.0, 0.0), image, view);
        assert!((under(&f) - p + Vec2::new(64.0 / f.zoom.unwrap(), 0.0)).length() < 0.05);
    }
}

//! What a view can see: frustum planes and the size of things on screen.

use glam::{Mat4, Vec3, Vec4};

/// Objects smaller than this many pixels across are skipped.
const MIN_PIXELS: f32 = 0.5;

pub struct View {
    /// Side planes of the view frustum and the near plane (the far plane is at infinity).
    planes: [Vec4; 5],
    eye: Vec3,
    /// Pixels a 1 m long thing covers at 1 m distance.
    pixels_per_unit: f32,
}

impl View {
    /// `proj * view` of a perspective camera at `eye`, drawn `height` pixels high.
    pub fn new(proj: Mat4, view: Mat4, eye: Vec3, height: u32) -> Self {
        let m = proj * view;
        let r = [m.row(0), m.row(1), m.row(2), m.row(3)];
        let n = |p: Vec4| p / p.truncate().length().max(1e-6);
        Self {
            planes: [n(r[3] + r[0]), n(r[3] - r[0]), n(r[3] + r[1]), n(r[3] - r[1]), n(r[3] - r[2])],
            eye,
            pixels_per_unit: proj.y_axis.y.abs() * height as f32 * 0.5,
        }
    }

    /// Whether any of the box can be on screen.
    pub fn intersects(&self, min: Vec3, max: Vec3) -> bool {
        self.planes.iter().all(|p| {
            let v = Vec3::new(
                if p.x >= 0.0 { max.x } else { min.x },
                if p.y >= 0.0 { max.y } else { min.y },
                if p.z >= 0.0 { max.z } else { min.z },
            );
            p.truncate().dot(v) + p.w >= 0.0
        })
    }

    /// Whether the box is on screen and big enough to matter.
    pub fn sees(&self, min: Vec3, max: Vec3) -> bool {
        // Measured at the nearest point of the box, so never too small an estimate.
        let distance = (self.eye.clamp(min, max) - self.eye).length();
        (max - min).length() * self.pixels_per_unit >= MIN_PIXELS * distance && self.intersects(min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_what_is_behind_aside_or_tiny() {
        let eye = Vec3::new(0.0, 2.0, 0.0);
        let proj = Mat4::perspective_infinite_reverse_rh(1.0, 1.5, 0.1);
        let v = View::new(proj, Mat4::look_at_rh(eye, eye - Vec3::Z, Vec3::Y), eye, 720);
        let at = |c: Vec3, half: f32| (c - Vec3::splat(half), c + Vec3::splat(half));
        let sees = |(lo, hi)| v.sees(lo, hi);
        assert!(sees(at(Vec3::new(0.0, 2.0, -10.0), 1.0)));
        assert!(!sees(at(Vec3::new(0.0, 2.0, 10.0), 1.0)), "behind");
        assert!(!sees(at(Vec3::new(50.0, 2.0, -10.0), 1.0)), "aside");
        assert!(sees(at(Vec3::new(0.0, 2.0, -1000.0), 1.0)));
        assert!(!sees(at(Vec3::new(0.0, 2.0, -10_000.0), 0.5)), "a tenth of a pixel");
        assert!(sees(at(eye, 5.0)), "around the camera");
    }
}

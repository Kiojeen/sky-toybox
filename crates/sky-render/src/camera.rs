use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraPreset {
    FullFront,
    ThreeQuarter,
    BackCape,
    FaceCloseup,
    LowHero,
    HighTop,
    SideProfile,
    WideEstablishing,
    OverShoulder,
}

impl CameraPreset {
    pub const ALL: [CameraPreset; 9] = [
        CameraPreset::FullFront,
        CameraPreset::ThreeQuarter,
        CameraPreset::BackCape,
        CameraPreset::FaceCloseup,
        CameraPreset::LowHero,
        CameraPreset::HighTop,
        CameraPreset::SideProfile,
        CameraPreset::WideEstablishing,
        CameraPreset::OverShoulder,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FullFront => "Full Body",
            Self::ThreeQuarter => "3/4 Hero",
            Self::BackCape => "Back / Cape",
            Self::FaceCloseup => "Face",
            Self::LowHero => "Low Hero",
            Self::HighTop => "High Top",
            Self::SideProfile => "Side Profile",
            Self::WideEstablishing => "Wide",
            Self::OverShoulder => "Over Shoulder",
        }
    }

}

/// Default vertical field of view, in degrees (about a 35 mm lens on full frame).
pub const DEFAULT_FOV_DEG: f32 = 38.0;
/// Field-of-view limits: roughly a 12 mm to a 200 mm lens.
pub const FOV_RANGE_DEG: std::ops::RangeInclusive<f32> = 6.8..=90.0;

/// Converts a vertical field of view to the full-frame (24 mm tall sensor) focal length.
pub fn fov_to_focal_mm(fov_deg: f32) -> f32 {
    12.0 / (fov_deg.to_radians() * 0.5).tan().max(1e-4)
}

/// Converts a full-frame focal length to a vertical field of view.
pub fn focal_mm_to_fov(focal_mm: f32) -> f32 {
    (2.0 * (12.0 / focal_mm.max(1.0)).atan()).to_degrees()
}

/// A sub-window of a camera's view: renders only part of the picture, stretched over the
/// whole target. Used to render a capture frame, or one tile of a large capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraCrop {
    /// Aspect of the full picture the window is cut from.
    pub aspect: f32,
    /// Window in the full picture's normalized device coordinates (-1..1, y up).
    pub min: [f32; 2],
    pub max: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    pub auto_rotate: bool,
    /// Vertical field of view in degrees.
    pub fov_deg: f32,
    /// Tilt of the horizon, degrees clockwise.
    pub roll_deg: f32,
    /// When set, `view_proj` renders only this window of the view (capture rendering).
    pub crop: Option<CameraCrop>,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.25,
            pitch: 0.10,
            distance: 30.0,
            target: Vec3::new(0.0, 7.8, 0.0),
            auto_rotate: false,
            fov_deg: DEFAULT_FOV_DEG,
            roll_deg: 0.0,
            crop: None,
        }
    }
}

impl OrbitCamera {
    pub fn apply_preset(&mut self, preset: CameraPreset) {
        match preset {
            CameraPreset::FullFront => {
                self.yaw = 0.0;
                self.pitch = 0.08;
                self.distance = 30.5;
                self.target = Vec3::new(0.0, 7.8, 0.0);
            }
            CameraPreset::ThreeQuarter => {
                self.yaw = -0.58;
                self.pitch = 0.14;
                self.distance = 28.0;
                self.target = Vec3::new(0.0, 7.8, 0.0);
            }
            CameraPreset::BackCape => {
                self.yaw = std::f32::consts::PI - 0.22;
                self.pitch = 0.16;
                self.distance = 28.5;
                self.target = Vec3::new(0.0, 7.9, 0.0);
            }
            CameraPreset::FaceCloseup => {
                self.yaw = 0.18;
                self.pitch = 0.06;
                self.distance = 11.5;
                self.target = Vec3::new(0.0, 13.4, -0.5);
            }
            CameraPreset::LowHero => {
                self.yaw = -0.35;
                self.pitch = -0.18;
                self.distance = 26.0;
                self.target = Vec3::new(0.0, 9.5, 0.0);
            }
            CameraPreset::HighTop => {
                self.yaw = 0.4;
                self.pitch = 0.85;
                self.distance = 34.0;
                self.target = Vec3::new(0.0, 6.0, 0.0);
            }
            CameraPreset::SideProfile => {
                self.yaw = std::f32::consts::FRAC_PI_2;
                self.pitch = 0.05;
                self.distance = 24.0;
                self.target = Vec3::new(0.0, 9.0, 0.0);
            }
            CameraPreset::WideEstablishing => {
                self.yaw = -0.45;
                self.pitch = 0.22;
                self.distance = 48.0;
                self.target = Vec3::new(0.0, 6.5, 0.0);
            }
            CameraPreset::OverShoulder => {
                self.yaw = 2.55;
                self.pitch = 0.12;
                self.distance = 16.0;
                self.target = Vec3::new(0.8, 12.0, 0.0);
            }
        }
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-1.35, 1.35);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let eye = self.eye();
        let forward = (self.target - eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let scale = self.distance * 0.0014;
        self.target += (-right * dx + up * dy) * scale;
    }

    /// Snap camera to align along a signed world axis for the viewport orientation gizmo.
    pub fn snap_to_axis(&mut self, axis: Vec3) {
        self.auto_rotate = false;
        let n = axis.normalize_or_zero();
        if n.y > 0.9 {
            self.pitch = 1.32;
        } else if n.y < -0.9 {
            self.pitch = -1.32;
        } else {
            self.pitch = 0.08;
            // Inverse of eye() offset = (sin(yaw), _, -cos(yaw))
            self.yaw = n.x.atan2(-n.z);
        }
    }

    /// Return orthonormal `(right, up, forward_to_camera)` basis vectors for gizmo projection.
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let eye = self.eye();
        let forward = (self.target - eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let (s, c) = self.roll_deg.to_radians().sin_cos();
        (right * c - up * s, up * c + right * s, -forward)
    }

    pub fn zoom(&mut self, delta: f32) {
        let factor = (1.0 - delta * 0.0032).clamp(0.55, 1.45);
        self.distance = (self.distance * factor).clamp(2.5, 600.0);
    }

    pub fn eye(&self) -> Vec3 {
        // Character faces -Z, so yaw=0 places camera at -Z looking toward +Z.
        let cp = self.pitch.cos();
        let offset = Vec3::new(
            self.distance * cp * self.yaw.sin(),
            self.distance * self.pitch.sin(),
            -self.distance * cp * self.yaw.cos(),
        );
        self.target + offset
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    pub fn view(&self) -> Mat4 {
        self.roll() * Mat4::look_at_rh(self.eye(), self.target, Vec3::Y)
    }

    /// The horizon tilt, to apply after a view matrix.
    pub fn roll(&self) -> Mat4 {
        Mat4::from_rotation_z(self.roll_deg.to_radians())
    }

    /// Stands the camera at `eye`, looking at `target`.
    pub fn look(&mut self, eye: Vec3, target: Vec3) {
        let d = eye - target;
        self.target = target;
        self.distance = d.length().max(0.05);
        self.yaw = d.x.atan2(-d.z);
        self.pitch = (d.y / self.distance).clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55);
    }

    /// The projection of [`Self::view_proj`] (near 0.2, far 2500, crop applied).
    pub fn projection(&self, aspect: f32) -> Mat4 {
        self.projection_with(aspect, |fov, aspect| Mat4::perspective_rh(fov, aspect, 0.2, 2500.0))
    }

    /// The same frustum sides with another depth mapping, e.g. the reverse-Z infinite
    /// projection the level renderer uses: `depth(fov_rad, aspect)`, then the crop.
    pub fn projection_with(&self, aspect: f32, depth: impl Fn(f32, f32) -> Mat4) -> Mat4 {
        let fov = self
            .fov_deg
            .clamp(*FOV_RANGE_DEG.start(), *FOV_RANGE_DEG.end())
            .to_radians();
        match self.crop {
            Some(c) => crop_matrix(c.min, c.max) * depth(fov, c.aspect.max(0.05)),
            None => depth(fov, aspect.max(0.1)),
        }
    }

    /// Changes the field of view; with `keep_size`, dollies so the subject stays the same size.
    pub fn set_fov(&mut self, fov_deg: f32, keep_size: bool) {
        let new = fov_deg.clamp(*FOV_RANGE_DEG.start(), *FOV_RANGE_DEG.end());
        if keep_size {
            let old_t = (self.fov_deg.to_radians() * 0.5).tan();
            let new_t = (new.to_radians() * 0.5).tan();
            if new_t > 1e-4 {
                self.distance = (self.distance * old_t / new_t).clamp(2.5, 600.0);
            }
        }
        self.fov_deg = new;
    }
}

/// Maps the NDC window `min..max` onto the full -1..1 range (x and y; depth untouched).
fn crop_matrix(min: [f32; 2], max: [f32; 2]) -> Mat4 {
    let w = (max[0] - min[0]).max(1e-6);
    let h = (max[1] - min[1]).max(1e-6);
    let sx = 2.0 / w;
    let sy = 2.0 / h;
    let tx = -(max[0] + min[0]) / w;
    let ty = -(max[1] + min[1]) / h;
    Mat4::from_cols_array(&[
        sx, 0.0, 0.0, 0.0, //
        0.0, sy, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        tx, ty, 0.0, 1.0,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focal_length_round_trips() {
        let f = fov_to_focal_mm(DEFAULT_FOV_DEG);
        assert!((f - 34.85).abs() < 0.2, "38 deg is about a 35 mm lens, got {f}");
        assert!((focal_mm_to_fov(f) - DEFAULT_FOV_DEG).abs() < 1e-3);
    }

    #[test]
    fn full_crop_matches_plain_projection() {
        let mut cam = OrbitCamera::default();
        let plain = cam.view_proj(16.0 / 9.0);
        cam.crop = Some(CameraCrop { aspect: 16.0 / 9.0, min: [-1.0, -1.0], max: [1.0, 1.0] });
        let cropped = cam.view_proj(1.0);
        assert!(plain.abs_diff_eq(cropped, 1e-5));
    }

    #[test]
    fn crop_window_maps_to_full_ndc() {
        let mut cam = OrbitCamera::default();
        let full = cam.view_proj(2.0);
        cam.crop = Some(CameraCrop { aspect: 2.0, min: [0.0, 0.0], max: [1.0, 1.0] });
        let quarter = cam.view_proj(1.0);
        let p = glam::Vec3::new(1.5, 9.0, 2.0);
        let a = full.project_point3(p);
        let b = quarter.project_point3(p);
        assert!((b.x - (a.x * 2.0 - 1.0)).abs() < 1e-4);
        assert!((b.y - (a.y * 2.0 - 1.0)).abs() < 1e-4);
    }

    #[test]
    fn keep_size_fov_change_dollies() {
        let mut cam = OrbitCamera::default();
        let d0 = cam.distance;
        let t0 = (cam.fov_deg.to_radians() * 0.5).tan();
        cam.set_fov(20.0, true);
        let t1 = (20.0f32.to_radians() * 0.5).tan();
        assert!((cam.distance * t1 - d0 * t0).abs() < 1e-3);
    }
}

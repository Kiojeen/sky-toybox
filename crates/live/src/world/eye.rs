//! Where the game looks from and what light it has, from the constants its shaders share.

use data::game::env::Derived;
use glam::{DMat3, DVec3, Mat4, Vec3, Vec4Swizzles};

use crate::shaders::Stage;

/// Numbers of a block, by the names the game's reflection files give them.
pub struct Values<'a> {
    pub stage: &'a Stage,
    pub binding: u32,
    pub bytes: &'a [u8],
}

impl Values<'_> {
    /// The floats of a member; `None` when the block has no such member or ends before it.
    pub fn floats<const N: usize>(&self, name: &str) -> Option<[f32; N]> {
        let (binding, m) = self.stage.member(name)?;
        if binding != self.binding || (m.floats as usize) < N {
            return None;
        }
        let part = self.bytes.get(m.offset as usize..)?.get(..N * 4)?;
        let v: [f32; N] = std::array::from_fn(|i| f32::from_le_bytes([part[i * 4], part[i * 4 + 1], part[i * 4 + 2], part[i * 4 + 3]]));
        v.iter().all(|f| f.is_finite()).then_some(v)
    }

    /// One colour of a list; each takes four floats.
    pub fn element(&self, name: &str, i: usize) -> Option<Vec3> {
        let (binding, m) = self.stage.member(name)?;
        if binding != self.binding || m.floats < 3 || i >= m.count as usize {
            return None;
        }
        let part = self.bytes.get(m.offset as usize + i * 16..)?.get(..12)?;
        let v = Vec3::from_array(std::array::from_fn(|i| f32::from_le_bytes([part[i * 4], part[i * 4 + 1], part[i * 4 + 2], part[i * 4 + 3]])));
        v.is_finite().then_some(v)
    }

    pub fn float(&self, name: &str) -> Option<f32> {
        self.floats::<1>(name).map(|v| v[0])
    }

    pub fn vec3(&self, name: &str) -> Option<Vec3> {
        self.floats::<3>(name).map(Vec3::from)
    }

    pub fn matrix(&self, name: &str) -> Option<Mat4> {
        self.floats::<16>(name).map(|v| Mat4::from_cols_array(&v))
    }
}

/// The game's camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub view: Mat4,
    pub proj: Mat4,
    pub view_proj: Mat4,
    pub eye: Vec3,
}

impl Camera {
    /// Where it looks.
    pub fn forward(&self) -> Vec3 {
        -self.view.row(2).xyz().normalize_or(Vec3::Z)
    }

    /// Vertical opening, in radians.
    pub fn fov(&self) -> f32 {
        2.0 * (1.0 / self.proj.y_axis.y.abs().max(1e-3)).atan()
    }

    /// Whether a point is well inside the picture, so the game would have drawn what is there.
    pub fn sees(&self, p: Vec3) -> bool {
        let c = self.view_proj * p.extend(1.0);
        c.w > 0.5 && c.x.abs() < c.w * 0.8 && c.y.abs() < c.w * 0.8
    }
}

/// The light of the moment, as the game's own shaders got it.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// All but the sky's gradient, which the game keeps in a texture.
    pub derived: Derived,
    pub atmosphere_density: f32,
    pub sun_size: f32,
    pub sun_intensity: f32,
    pub fog_density: f32,
    pub fog_height: f32,
}

/// What every draw of a frame shares.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub camera: Camera,
    /// The player's own kid.
    pub player: Option<Vec3>,
    /// `None` when the numbers make no sense.
    pub light: Option<Light>,
    /// Seconds, as the game counts them for what moves by itself.
    pub time: f32,
}

impl Frame {
    pub fn read(v: &Values) -> Option<Self> {
        let view_proj = v.matrix("u_viewProj")?;
        let camera = Camera { view: v.matrix("u_view")?, proj: v.matrix("u_proj")?, view_proj, eye: v.vec3("u_eyePos")? };
        Place::new(&camera.view_proj)?;
        Some(Self {
            camera,
            player: v.vec3("u_localAvatarPos").filter(|p| *p != Vec3::ZERO && p.abs().max_element() < 1e6),
            light: light(v),
            time: v.float("u_levelTime").or_else(|| v.float("u_time")).unwrap_or_default(),
        })
    }
}

fn light(v: &Values) -> Option<Light> {
    let colour = |name: &str| v.vec3(name).filter(|c| c.min_element() >= 0.0 && c.max_element() < 1e4);
    let sun = v.floats::<4>("u_sunSizeIntMoonPhase")?;
    let fog = v.floats::<3>("u_fogDensityHeightDist")?;
    let to_sun = -v.vec3("u_sunDir")?;
    let sun_color = colour("u_sunColor")?;
    if (to_sun.length() - 1.0).abs() > 0.05 || fog[1] <= 0.0 || fog[0] < 0.0 {
        return None;
    }
    Some(Light {
        derived: Derived {
            to_sun: to_sun.normalize(),
            sun_color,
            sky_color: colour("u_averageSkyColor")?,
            skybox_color: colour("u_averageSkyboxColor")?,
            atmosphere_sun: colour("u_atmosphereSunColor")?,
            atmosphere_sample: v.float("u_atmosphereSample")?,
            moon: sun[2],
            point_light: colour("u_pointLight")?,
            surroundings: v.floats::<4>("u_averageProbeColor").map_or_else(|| colour("u_averageSkyColor").map_or(0.0, |c| c.dot(Vec3::new(0.2126, 0.7152, 0.0722))), |c| c[3].clamp(0.0, 1e4)),
            night: (1.0 - sun_color.dot(Vec3::new(0.2126, 0.7152, 0.0722)) * 4.0).clamp(0.0, 1.0),
            lut: [Vec3::ZERO; 5],
        },
        atmosphere_density: v.float("u_atmosphereDensity")?,
        sun_size: sun[0],
        sun_intensity: sun[1],
        fog_density: fog[0],
        fog_height: fog[1],
    })
}

/// Back from the picture to the world. Depth is left out of it, as shaders shift it to settle
/// what lies on top; the other three rows are enough for a point.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    back: DMat3,
    from: DVec3,
}

impl Place {
    /// `None` for a flat projection, as menus have.
    pub fn new(view_proj: &Mat4) -> Option<Self> {
        let rows = [view_proj.row(0), view_proj.row(1), view_proj.row(3)].map(|r| r.as_dvec4());
        let m = DMat3::from_cols(rows[0].truncate(), rows[1].truncate(), rows[2].truncate()).transpose();
        if rows[2].truncate().length() < 1e-3 || m.determinant().abs() < 1e-9 {
            return None;
        }
        Some(Self { back: m.inverse(), from: DVec3::new(rows[0].w, rows[1].w, rows[2].w) })
    }

    pub fn of(&self, clip: [f32; 4]) -> Option<Vec3> {
        let p = self.back * (DVec3::new(f64::from(clip[0]), f64::from(clip[1]), f64::from(clip[3])) - self.from);
        (p.is_finite() && p.abs().max_element() < 1e6).then(|| p.as_vec3())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_comes_back_from_the_picture() {
        let view = Mat4::look_at_rh(Vec3::new(812.0, 90.0, -455.0), Vec3::new(790.0, 70.0, -300.0), Vec3::Y);
        let proj = Mat4::perspective_infinite_reverse_rh(0.9, 16.0 / 9.0, 0.1);
        let place = Place::new(&(proj * view)).unwrap();
        for p in [Vec3::new(800.0, 60.0, -400.0), Vec3::new(-2000.0, 500.0, 3000.0), Vec3::new(812.0, 91.0, -455.0)] {
            let mut clip = (proj * view * p.extend(1.0)).to_array();
            // A decal's nudge towards the camera.
            clip[2] += 0.01;
            let back = place.of(clip).unwrap();
            assert!(back.distance(p) < 2e-3 * (1.0 + p.distance(Vec3::new(812.0, 90.0, -455.0)) * 0.01), "{p} came back as {back}");
        }
        assert!(Place::new(&Mat4::orthographic_rh(0.0, 1.0, 0.0, 1.0, 0.0, 1.0)).is_none());
        assert!(Place::new(&Mat4::ZERO).is_none());
    }
}

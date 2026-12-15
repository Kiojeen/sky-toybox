//! A level's environment (`SetEnvDefault` in `Objects.level.bin`): sun, sky tints, fog.
//!
//! The values feed the same atmosphere model the game's `FogUpsample` shader
//! uses. A few inputs the game derives on the CPU at runtime (the average sky
//! colour, the atmosphere sun colour and how far down the tint gradient the sky
//! samples) are approximated in [`Environment::derived`].

use glam::{Mat4, Vec3, Vec4};

use super::tgcl::{Fields, FieldsExt};

#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    /// Sun azimuth around +Y, degrees.
    pub sun_azimuth: f32,
    /// Sun elevation above the horizon, degrees.
    pub sun_elevation: f32,
    pub sun_color: Vec3,
    pub sun_intensity: f32,
    pub sun_size: f32,
    pub sun_to_moon: f32,
    /// Sky tint gradient from zenith (`[0]`) to horizon (`[4]`).
    pub tints: [Vec3; 5],
    pub atmosphere_density: f32,
    pub fog_density: f32,
    pub fog_height: f32,
    pub exposure: f32,
    pub bloom: f32,
    pub point_color: Vec3,
    pub point_intensity: f32,
    pub draw_distance: f32,
    /// `undulationScale` (`u_cloudUndulationScale`): how far the cloud
    /// surfaces wobble up and down, in metres.
    pub undulation_scale: f32,
}

impl Default for Environment {
    fn default() -> Self {
        // The game's own defaults (seen on most daytime realms).
        Self {
            sun_azimuth: 0.0,
            sun_elevation: 45.0,
            sun_color: Vec3::ONE,
            sun_intensity: 1.0,
            sun_size: 1.0,
            sun_to_moon: 0.0,
            tints: [
                Vec3::new(0.0, 0.0707, 1.0),
                Vec3::new(0.0, 0.4563, 1.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(1.0, 0.2176, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
            ],
            atmosphere_density: 1.0,
            fog_density: 100.0,
            fog_height: 0.1,
            exposure: 1.0,
            bloom: 0.2,
            point_color: Vec3::new(1.0, 0.48, 0.28),
            point_intensity: 100.0,
            draw_distance: 15000.0,
            undulation_scale: 1.0,
        }
    }
}

/// Inputs to the shaders, derived from an [`Environment`].
#[derive(Clone, Copy, Debug)]
pub struct Derived {
    /// Unit vector pointing from the scene towards the sun.
    pub to_sun: Vec3,
    pub sun_color: Vec3,
    /// `u_averageSkyColor`: average sky radiance, what baked sky light is scaled by.
    pub sky_color: Vec3,
    /// `u_averageSkyboxColor`: average radiance of the sky dome, drives haze brightness.
    pub skybox_color: Vec3,
    /// `u_atmosphereSunColor`.
    pub atmosphere_sun: Vec3,
    /// `u_atmosphereSample`.
    pub atmosphere_sample: f32,
    /// `u_sunSizeIntMoonPhase.z`: sharpness of the sun's glow.
    pub sun_glow: f32,
    pub point_light: Vec3,
    /// 0 = day, 1 = night (for the star field).
    pub night: f32,
    /// Atmosphere LUT from the bottom (`[0]`) to the top (`[4]`) of the gradient.
    pub lut: [Vec3; 5],
}

/// An `EnvNode`: an environment that applies inside a box in the level.
///
/// Mirrors the game's environment blender: each node is an oriented box
/// (half extents = scale / 2) with a linear falloff outside it, filed under
/// one of four layers.
#[derive(Clone, Debug)]
pub struct EnvZone {
    pub env: Environment,
    /// World space to the node's unit box, which spans [-0.5, 0.5] on each axis.
    pub to_local: Mat4,
    /// World-space size of the box along its own axes.
    pub size: Vec3,
    /// Metres outside the box over which the node fades out.
    pub falloff: f32,
    /// Blend layer, 0..=3; higher layers are applied over lower ones.
    pub layer: u32,
    /// Off until an event, time of day or quest turns it on.
    pub enabled: bool,
}

/// Sky.exe multiplies an environment's fogDensity by this before upload.
pub const FOG_DENSITY_SCALE: f32 = 0.01;

/// The game keeps four blend layers per environment category.
pub const ENV_LAYERS: u32 = 4;
/// Weights below this are ignored, as in the game.
const MIN_WEIGHT: f32 = 1e-4;

impl EnvZone {
    pub fn from_fields(f: &Fields, transform: Mat4) -> Self {
        let (scale, _, _) = transform.to_scale_rotation_translation();
        Self {
            env: Environment::from_fields(f),
            to_local: transform.inverse(),
            size: scale.abs(),
            falloff: f.f32("falloff").unwrap_or(0.0).max(0.0),
            layer: f.u32("layer").unwrap_or(0).min(ENV_LAYERS - 1),
            enabled: f.bool("enabled").unwrap_or(true),
        }
    }

    /// 1 inside the box, falling linearly to 0 at `falloff` metres outside it.
    pub fn weight_at(&self, p: Vec3) -> f32 {
        let local = self.to_local.transform_point3(p);
        let outside = (local.abs() - Vec3::splat(0.5)).max(Vec3::ZERO) * self.size;
        let d = outside.length();
        if d <= 0.0 {
            1.0
        } else if self.falloff <= 0.0 {
            0.0
        } else {
            (1.0 - d / self.falloff).max(0.0)
        }
    }
}

/// The environment at `p`, blended the way the game does it: start from the
/// level default; then, layer by layer, take the weighted mean of the zones
/// that reach `p` and move towards it by the summed weight (capped at 1).
pub fn environment_at(base: &Environment, zones: &[EnvZone], p: Vec3) -> Environment {
    let mut out = base.clone();
    for layer in 0..ENV_LAYERS {
        let mut mean: Option<Environment> = None;
        let mut total = 0.0;
        for zone in zones.iter().filter(|z| z.enabled && z.layer == layer) {
            let w = zone.weight_at(p);
            if w < MIN_WEIGHT {
                continue;
            }
            total += w;
            mean = Some(match mean {
                None => zone.env.clone(),
                Some(m) => m.lerp(&zone.env, w / total),
            });
        }
        if let Some(m) = mean
            && total > MIN_WEIGHT
        {
            out = out.lerp(&m, total.min(1.0));
        }
    }
    out
}

impl Environment {
    /// Blend towards `other` by `t` (0..=1).
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let f = |a: f32, b: f32| a + (b - a) * t;
        let v = |a: Vec3, b: Vec3| a.lerp(b, t);
        // Plain per-field interpolation, angles included, as the game's blender does.
        Self {
            sun_azimuth: f(self.sun_azimuth, other.sun_azimuth),
            sun_elevation: f(self.sun_elevation, other.sun_elevation),
            sun_color: v(self.sun_color, other.sun_color),
            sun_intensity: f(self.sun_intensity, other.sun_intensity),
            sun_size: f(self.sun_size, other.sun_size),
            sun_to_moon: f(self.sun_to_moon, other.sun_to_moon),
            tints: std::array::from_fn(|i| v(self.tints[i], other.tints[i])),
            atmosphere_density: f(self.atmosphere_density, other.atmosphere_density),
            fog_density: f(self.fog_density, other.fog_density),
            fog_height: f(self.fog_height, other.fog_height),
            exposure: f(self.exposure, other.exposure),
            bloom: f(self.bloom, other.bloom),
            point_color: v(self.point_color, other.point_color),
            point_intensity: f(self.point_intensity, other.point_intensity),
            draw_distance: f(self.draw_distance, other.draw_distance),
            undulation_scale: f(self.undulation_scale, other.undulation_scale),
        }
    }

    /// A short description for picking lighting set-ups by hand.
    pub fn describe(&self) -> &'static str {
        let sun = luma(self.sun_color * self.sun_intensity);
        let tint_sat = self.tints.iter().map(|t| t.max_element() - t.min_element()).fold(0.0, f32::max);
        if sun < 0.1 {
            "Night"
        } else if tint_sat < 0.1 {
            "Overcast"
        } else if self.sun_elevation < 14.0 && self.sun_color.x > self.sun_color.z * 1.4 {
            "Sunset"
        } else if self.sun_color.x > self.sun_color.z * 1.25 {
            "Golden hour"
        } else {
            "Day"
        }
    }

    pub fn from_fields(f: &Fields) -> Self {
        let d = Self::default();
        let rgb = |key: &str, fallback: Vec3| f.vec4(key).map(Vec4::truncate).unwrap_or(fallback);
        Self {
            sun_azimuth: f.f32("sunAngleXZ").unwrap_or(d.sun_azimuth),
            sun_elevation: f.f32("sunAngleY").unwrap_or(d.sun_elevation),
            sun_color: rgb("sunColor", d.sun_color),
            sun_intensity: f.f32("sunInt").unwrap_or(d.sun_intensity),
            sun_size: f.f32("sunSize").unwrap_or(d.sun_size),
            sun_to_moon: f.f32("sunToMoon").unwrap_or(0.0).clamp(0.0, 1.0),
            tints: [
                rgb("tintTop", d.tints[0]),
                rgb("tintMidTop", d.tints[1]),
                rgb("tintMidMid", d.tints[2]),
                rgb("tintMidBot", d.tints[3]),
                rgb("tintBot", d.tints[4]),
            ],
            atmosphere_density: f.f32("atmosphereDensity").unwrap_or(d.atmosphere_density).max(0.0),
            fog_density: f.f32("fogDensity").unwrap_or(d.fog_density).max(0.0),
            fog_height: f.f32("fogHeight").unwrap_or(d.fog_height).max(0.001),
            exposure: f.f32("exposure").unwrap_or(1.0).clamp(0.05, 8.0),
            bloom: f.f32("bloomIntensity").unwrap_or(d.bloom),
            point_color: rgb("pointColor", d.point_color),
            point_intensity: f.f32("pointIntensity").unwrap_or(d.point_intensity),
            draw_distance: f.f32("drawDistance").unwrap_or(d.draw_distance).max(100.0),
            undulation_scale: f.f32("undulationScale").unwrap_or(d.undulation_scale).max(0.0),
        }
    }

    /// `u_fogDensityHeightDist.x`: the game uploads fogDensity scaled by 0.01.
    pub fn fog_density_uniform(&self) -> f32 {
        self.fog_density * FOG_DENSITY_SCALE
    }

    pub fn to_sun(&self) -> Vec3 {
        let (az, el) = (self.sun_azimuth.to_radians(), self.sun_elevation.to_radians());
        Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos()).normalize()
    }

    pub fn derived(&self) -> Derived {
        let to_sun = self.to_sun();
        let sun_color = self.sun_color * self.sun_intensity;
        // Sky gradient LUT, bottom to top, exactly as the level sets it.
        let lut = [self.tints[4], self.tints[3], self.tints[2], self.tints[1], self.tints[0]];
        let mut d = Derived {
            to_sun,
            sun_color,
            sky_color: Vec3::ZERO,
            skybox_color: Vec3::ZERO,
            atmosphere_sun: sun_color,
            atmosphere_sample: 1.0,
            sun_glow: 1.0 - 0.0004 * self.sun_size.clamp(0.1, 10.0),
            point_light: self.point_color * self.point_intensity * 0.01,
            night: (1.0 - luma(sun_color) * 4.0).clamp(0.0, 1.0),
            lut,
        };
        // The game averages its rendered sky dome on the CPU. Approximate the
        // dome with the clear (Rayleigh-only) sky, then average the full sky
        // (haze included) for the ambient light.
        let (dome, _) = self.integrate_sky(&d, false);
        d.skybox_color = dome;
        let (_, ambient) = self.integrate_sky(&d, true);
        d.sky_color = ambient;
        d
    }

    /// Uniform and cosine-weighted averages of sky radiance over the upper hemisphere.
    fn integrate_sky(&self, d: &Derived, haze: bool) -> (Vec3, Vec3) {
        const RINGS: usize = 8;
        const SEGMENTS: usize = 16;
        let mut uniform = Vec3::ZERO;
        let mut cosine = Vec3::ZERO;
        let mut wu = 0.0;
        let mut wc = 0.0;
        for r in 0..RINGS {
            let el = (r as f32 + 0.5) / RINGS as f32 * std::f32::consts::FRAC_PI_2;
            for s in 0..SEGMENTS {
                let az = (s as f32 + 0.5) / SEGMENTS as f32 * std::f32::consts::TAU;
                let dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
                let c = sky_radiance(self, d, dir, 30.0, haze);
                let solid = el.cos();
                uniform += c * solid;
                wu += solid;
                cosine += c * solid * dir.y;
                wc += solid * dir.y;
            }
        }
        (uniform / wu, cosine / wc)
    }
}

fn luma(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

fn lut_sample(lut: &[Vec3; 5], t: f32) -> Vec3 {
    let x = t.clamp(0.0, 1.0) * 4.0;
    let i = (x as usize).min(3);
    lut[i].lerp(lut[i + 1], x - i as f32)
}

/// CPU port of the sky branch of the atmosphere shader (`common.wgsl`).
pub fn sky_radiance(env: &Environment, d: &Derived, dir: Vec3, eye_height: f32, haze: bool) -> Vec3 {
    const R: f32 = 6_360_000.0;
    let eye = Vec3::new(0.0, eye_height, 0.0);
    let earth = Vec3::new(0.0, -R, 0.0);
    let to_earth = (earth - eye).length();
    let far = eye + dir * 15000f32.max((to_earth * to_earth - R * R).max(0.0).sqrt());
    let mut p = eye + dir * 25000.0;
    p.y = (far - earth).length() - R;
    let k = [0.000901684f32, 0.000901684 / env.fog_height];
    let mut dv = p - eye;
    let s = if dv.y < 0.0 { -1.0 } else { 1.0 };
    let dy = s * dv.y.abs().max(0.1);
    dv.y = dy;
    let ratio = dv.length() / dy;
    let depth = |i: usize, density: f32| -> f32 {
        let e0 = (-k[i] * eye.y).exp2();
        let e1 = (-k[i] * (eye.y + dy)).exp2();
        (density * 0.000832548 / k[i] * ratio * (e0 - e1)).clamp(0.0, 64000.0)
    };
    let dr = depth(0, env.atmosphere_density);
    let dm = if haze { depth(1, env.fog_density_uniform()) } else { 0.0 };
    let mu = dir.dot(d.to_sun);
    let phase = 0.2 * mu * mu + 0.4 * mu;
    let p4 = phase + 0.4;
    let a_r = 1.0 - (-5.0 * dr).exp2();
    let a_m = 1.0 - (-20.0 * dm).exp2();
    let g = 1.0 / (2000.0 * d.sun_glow + 200.0);
    let rayleigh = d.atmosphere_sun
        * lut_sample(&d.lut, ((-0.4 - phase) * dr * d.atmosphere_sample * 0.15).exp2())
        * (dr * (1.0 + mu * mu) * p4 * a_r);
    let mie_peak = (3333.3 * dm * (g / (g - (mu - 1.0)).max(1e-5))).min(6400.0);
    let mie = (d.skybox_color * 3.0 + Vec3::splat((mu * mu * mu - d.sun_glow).max(0.0)))
        * d.sun_color
        * (mie_peak + (p4 - mie_peak) * a_m);
    rayleigh.lerp(mie, a_m) * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(env: Environment, center: Vec3, size: f32, falloff: f32, layer: u32) -> EnvZone {
        let t = Mat4::from_scale_rotation_translation(Vec3::splat(size), glam::Quat::IDENTITY, center);
        EnvZone { env, to_local: t.inverse(), size: Vec3::splat(size), falloff, layer, enabled: true }
    }

    fn fog(v: f32) -> Environment {
        Environment { fog_density: v, ..Environment::default() }
    }

    #[test]
    fn weight_is_one_inside_and_linear_outside() {
        let z = zone(fog(1.0), Vec3::ZERO, 10.0, 10.0, 0);
        assert_eq!(z.weight_at(Vec3::new(4.0, 0.0, 0.0)), 1.0);
        assert!((z.weight_at(Vec3::new(10.0, 0.0, 0.0)) - 0.5).abs() < 1e-5);
        assert_eq!(z.weight_at(Vec3::new(20.0, 0.0, 0.0)), 0.0);
    }

    #[test]
    fn zones_in_a_layer_average_then_blend_by_total_weight() {
        let base = fog(0.0);
        let a = zone(fog(100.0), Vec3::ZERO, 10.0, 0.0, 0);
        let b = zone(fog(300.0), Vec3::ZERO, 10.0, 0.0, 0);
        // Both fully cover the point: their mean (200), weight capped at 1.
        let e = environment_at(&base, &[a.clone(), b], Vec3::ZERO);
        assert!((e.fog_density - 200.0).abs() < 1e-3);
        // Outside every zone: the default.
        let e = environment_at(&base, &[a], Vec3::splat(50.0));
        assert_eq!(e.fog_density, 0.0);
    }

    #[test]
    fn higher_layers_override_lower_ones() {
        let base = fog(0.0);
        let low = zone(fog(100.0), Vec3::ZERO, 10.0, 0.0, 0);
        let high = zone(fog(500.0), Vec3::ZERO, 10.0, 0.0, 2);
        let e = environment_at(&base, &[high, low], Vec3::ZERO);
        assert!((e.fog_density - 500.0).abs() < 1e-3);
    }

    #[test]
    fn fog_is_scaled_like_the_game() {
        assert!((fog(250.0).fog_density_uniform() - 2.5).abs() < 1e-6);
    }
}

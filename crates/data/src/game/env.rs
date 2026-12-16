//! A level's environment (`SetEnvDefault` in `Objects.level.bin`): sun, sky tints, fog.
//!
//! The values feed the same atmosphere model the game's `FogUpsample` shader
//! uses. What the game works out from them on the CPU every frame (the sun's
//! colour through the air, the average sky, how the gradient is read) is done the
//! same way in [`Environment::derived_at`]; `docs/lighting.md` describes it.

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
    /// `bloomOverbright`: bloom on top, without taking anything from the picture.
    pub bloom_over: f32,
    pub point_color: Vec3,
    pub point_intensity: f32,
    pub draw_distance: f32,
    /// `undulationScale` (`u_cloudUndulationScale`): how far the cloud
    /// surfaces wobble up and down, in metres.
    pub undulation_scale: f32,
    /// The simpler air some places use instead of the scattering one.
    pub cheap_fog: CheapFog,
}

/// A painted haze: it thickens evenly between two distances and below a height, and takes its
/// colour from a gradient of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheapFog {
    pub enabled: bool,
    /// From straight up (`[0]`) to level (`[4]`).
    pub tints: [Vec3; 5],
    /// Metres from the eye where it starts and where nothing shows through.
    pub near: f32,
    pub far: f32,
    /// How readily bright things shine through.
    pub lum_reduction: f32,
    /// Metres above the sea below which it gathers, and how thick it gets there.
    pub height: f32,
    pub height_density: f32,
}

impl Default for CheapFog {
    fn default() -> Self {
        Self {
            enabled: false,
            tints: Environment::DEFAULT_TINTS,
            near: 30.0,
            far: 3000.0,
            lum_reduction: 0.8,
            height: 0.5,
            height_density: 0.0,
        }
    }
}

impl CheapFog {
    fn lerp(&self, other: &Self, t: f32) -> Self {
        let f = |a: f32, b: f32| a + (b - a) * t;
        Self {
            enabled: if t < 0.5 { self.enabled } else { other.enabled },
            tints: std::array::from_fn(|i| self.tints[i].lerp(other.tints[i], t)),
            near: f(self.near, other.near),
            far: f(self.far, other.far),
            lum_reduction: f(self.lum_reduction, other.lum_reduction),
            height: f(self.height, other.height),
            height_density: f(self.height_density, other.height_density),
        }
    }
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
            tints: Self::DEFAULT_TINTS,
            atmosphere_density: 1.0,
            fog_density: 100.0,
            fog_height: 0.1,
            exposure: 1.0,
            bloom: 0.2,
            bloom_over: 0.0,
            point_color: Vec3::new(1.0, 0.48, 0.28),
            point_intensity: 100.0,
            draw_distance: 15000.0,
            undulation_scale: 1.0,
            cheap_fog: CheapFog::default(),
        }
    }
}

/// Inputs to the shaders, derived from an [`Environment`].
#[derive(Clone, Copy, Debug)]
pub struct Derived {
    /// Unit vector pointing from the scene towards the sun.
    pub to_sun: Vec3,
    /// `u_sunColor`: what is left of the sunlight down here.
    pub sun_color: Vec3,
    /// `u_averageSkyColor`: average sky radiance, what baked sky light is scaled by.
    pub sky_color: Vec3,
    /// `u_averageSkyboxColor`: average colour the gradient has over the sky, which lights the haze.
    pub skybox_color: Vec3,
    /// `u_atmosphereSunColor`: the sunlight before the air has tinted it.
    pub atmosphere_sun: Vec3,
    /// `u_atmosphereSample`: how far down the gradient the sky reads; 0 for a sun overhead.
    pub atmosphere_sample: f32,
    /// `u_sunSizeIntMoonPhase.z`: 0 for a sun with a wide glow in the haze, 1 for a moon with a
    /// tight one.
    pub moon: f32,
    pub point_light: Vec3,
    /// `u_averageProbeColor.w`: how bright the surroundings are on average, what things that
    /// glow by themselves are scaled by.
    pub surroundings: f32,
    /// 0 = day, 1 = night (for the star field).
    pub night: f32,
    /// The gradient's tints from the bottom (`[0]`) to the top (`[4]`); see [`gradient`].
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
    const DEFAULT_TINTS: [Vec3; 5] = [
        Vec3::new(0.0, 0.0707, 1.0),
        Vec3::new(0.0, 0.4563, 1.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(1.0, 0.2176, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
    ];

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
            bloom_over: f(self.bloom_over, other.bloom_over),
            point_color: v(self.point_color, other.point_color),
            point_intensity: f(self.point_intensity, other.point_intensity),
            draw_distance: f(self.draw_distance, other.draw_distance),
            undulation_scale: f(self.undulation_scale, other.undulation_scale),
            cheap_fog: self.cheap_fog.lerp(&other.cheap_fog, t),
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
            bloom: f.f32("bloomIntensity").unwrap_or(d.bloom).clamp(0.0, 2.0),
            bloom_over: f.f32("bloomOverbright").unwrap_or(0.0).clamp(-1.0, 2.0),
            point_color: rgb("pointColor", d.point_color),
            point_intensity: f.f32("pointIntensity").unwrap_or(d.point_intensity),
            draw_distance: f.f32("drawDistance").unwrap_or(d.draw_distance).max(100.0),
            undulation_scale: f.f32("undulationScale").unwrap_or(d.undulation_scale).max(0.0),
            cheap_fog: CheapFog {
                enabled: f.bool("cheapFogEnabled").unwrap_or(false),
                tints: [
                    rgb("cheapFogTintTop", d.tints[0]),
                    rgb("cheapFogTintMidTop", d.tints[1]),
                    rgb("cheapFogTintMidMid", d.tints[2]),
                    rgb("cheapFogTintMidBot", d.tints[3]),
                    rgb("cheapFogTintBot", d.tints[4]),
                ],
                near: f.f32("cheapFogNear").unwrap_or(d.cheap_fog.near).max(0.0),
                far: f.f32("cheapFogFar").unwrap_or(d.cheap_fog.far).max(0.1),
                lum_reduction: f.f32("cheapFogLumReduction").unwrap_or(d.cheap_fog.lum_reduction).max(0.0),
                height: f.f32("cheapFogHeight").unwrap_or(d.cheap_fog.height),
                height_density: f.f32("cheapFogHeightDensity").unwrap_or(0.0).max(0.0),
            },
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

    /// [`Self::derived_at`] a little above the sea.
    pub fn derived(&self) -> Derived {
        self.derived_at(30.0)
    }

    /// What a picture's average brightness is mapped to, with the light the bloom spreads over it
    /// counted as if it stayed where it is: for pictures without a bloom of their own.
    pub fn key(&self) -> f32 {
        let part = self.bloom * 0.5;
        // 0.2237: what the bloom chain leaves of an even picture; 2: its mean tint.
        0.25 * (1.0 - part) + 0.2237 * 2.0 * (part + self.bloom_over)
    }

    /// What the game makes of these settings each frame, for an eye `height` metres up.
    pub fn derived_at(&self, height: f32) -> Derived {
        let to_sun = self.to_sun();
        let cheap = self.cheap_fog.enabled;
        let t = if cheap { self.cheap_fog.tints } else { self.tints };
        // The game never lets the sun be lower than this for its way through the air.
        let up = Vec3::new(1.0, to_sun.y.max(0.05), 0.0).normalize();
        let mut d = Derived {
            to_sun,
            sun_color: self.sun_color,
            sky_color: Vec3::ZERO,
            skybox_color: Vec3::ZERO,
            atmosphere_sun: self.sun_color,
            atmosphere_sample: (1.0 - up.y).powi(5),
            moon: self.sun_to_moon,
            point_light: self.point_color * self.point_intensity / 1000.0,
            surroundings: 0.0,
            night: (1.0 - luma(self.sun_color * self.sun_intensity) * 4.0).clamp(0.0, 1.0),
            lut: [t[4], t[3], t[2], t[1], t[0]],
        };
        if !cheap {
            let way = (-0.5 * self.air(up, height).0 * d.atmosphere_sample).exp2();
            d.sun_color *= gradient(&d.lut, way).lerp(Vec3::ONE, way.clamp(0.0, 1.0)) * self.sun_intensity;
        }
        // The average over the upper half of the sky, every direction alike.
        const DIRECTIONS: usize = 256;
        let directions = (0..DIRECTIONS).map(|i| {
            let y = (i as f32 + 0.5) / DIRECTIONS as f32;
            let turn = i as f32 * 2.399_963_2;
            let r = (1.0 - y * y).sqrt();
            Vec3::new(r * turn.cos(), y, r * turn.sin())
        });
        for dir in directions.clone() {
            let towards = 0.5 * dir.dot(to_sun) + 0.5;
            let way = ((-0.3 - 0.7 * towards * towards) * self.air(dir, height).0 * d.atmosphere_sample).exp2();
            d.skybox_color += gradient(&d.lut, if cheap { way.sqrt() } else { way }) / DIRECTIONS as f32;
        }
        for dir in directions {
            d.sky_color += sky_radiance(self, &d, dir, height, true) / DIRECTIONS as f32;
        }
        // The game averages a picture taken all around. Half of it is sky; the rest is taken to
        // be ground that gives back a quarter of what falls on it.
        let ground = (d.sky_color + d.sun_color * to_sun.y.max(0.0)) * 0.25;
        d.surroundings = luma(d.sky_color + ground) * 0.5;
        d
    }

    /// How much air and how much haze lies towards the sky in `dir`.
    fn air(&self, dir: Vec3, height: f32) -> (f32, f32) {
        let eye = Vec3::new(0.0, height, 0.0);
        let earth = Vec3::new(0.0, -EARTH_RADIUS, 0.0);
        let to_earth = height + EARTH_RADIUS;
        let far = eye + dir * 15000f32.max((to_earth * to_earth - EARTH_RADIUS * EARTH_RADIUS).max(0.0).sqrt());
        let mut way = dir * 25000.0;
        way.y = far.distance(earth) - EARTH_RADIUS - height;
        way.y = way.y.abs().max(0.1).copysign(way.y);
        let ratio = way.length() / way.y;
        let depth = |k: f32, density: f32| {
            let d = density * 0.000832548 / k * ratio * ((-k * height).exp2() - (-k * (height + way.y)).exp2());
            if d.is_nan() { 64000.0 } else { d.clamp(0.0, 64000.0) }
        };
        (depth(0.000901684, self.atmosphere_density), depth(0.000901684 / self.fog_height, self.fog_density_uniform()))
    }
}

/// Metres. The game's world is a tenth of the real one.
pub const EARTH_RADIUS: f32 = 640_000.0;

fn luma(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// The sky's gradient at `t`, 0 at the bottom and 1 at the top: every tint has a say, by a bell
/// curve around its place.
pub fn gradient(lut: &[Vec3; 5], t: f32) -> Vec3 {
    let bell = |at: f32| (-10.0 * (t - at) * (t - at)).exp();
    let w = [bell(-0.25) + bell(0.0), bell(0.25), bell(0.5), bell(0.75), bell(1.0) + bell(1.25)];
    let sum: f32 = w.iter().sum();
    lut.iter().zip(w).map(|(c, w)| *c * w).sum::<Vec3>() / sum.max(1e-12)
}

/// CPU port of the sky branch of the atmosphere shader (`common.wgsl`).
pub fn sky_radiance(env: &Environment, d: &Derived, dir: Vec3, eye_height: f32, haze: bool) -> Vec3 {
    let (dr, dm) = env.air(dir, eye_height);
    let dm = if haze { dm } else { 0.0 };
    let mu = dir.dot(d.to_sun);
    let p4 = 0.2 * mu * mu + 0.4 * mu + 0.4;
    let a_r = 1.0 - (-5.0 * dr).exp2();
    let a_m = 1.0 - (-20.0 * dm).exp2();
    let g = 1.0 / (2000.0 * d.moon + 200.0);
    let way = (-p4 * dr * d.atmosphere_sample * 0.15).exp2();
    let rayleigh =
        d.atmosphere_sun * gradient(&d.lut, if env.cheap_fog.enabled { way.sqrt() } else { way }) * (dr * (1.0 + mu * mu) * p4 * a_r);
    let mie_peak = (3333.3 * dm * (g / (g - (mu - 1.0)).max(1e-5))).min(6400.0);
    let mie =
        (d.skybox_color * 3.0 + Vec3::splat((mu * mu * mu - d.moon).max(0.0))) * d.sun_color * (mie_peak + (p4 - mie_peak) * a_m);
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
    fn the_gradient_meets_its_tints() {
        let grey = [Vec3::splat(0.4); 5];
        for t in [0.0, 0.3, 1.0] {
            assert!((gradient(&grey, t) - grey[0]).length() < 1e-5);
        }
        let mut one = [Vec3::ZERO; 5];
        one[4] = Vec3::ONE;
        assert!(gradient(&one, 1.0).x > 0.6 && gradient(&one, 0.0).x < 0.01);
    }

    #[test]
    fn a_high_sun_keeps_its_colour_and_a_low_one_takes_the_skys() {
        let tints = [Vec3::X; 5];
        let high = Environment { tints, sun_elevation: 90.0, ..Environment::default() }.derived();
        assert!((high.sun_color - Vec3::ONE).length() < 0.02, "{:?}", high.sun_color);
        let low = Environment { tints, sun_elevation: 1.0, ..Environment::default() }.derived();
        assert!(low.sun_color.y < 0.5 && low.sun_color.x > 0.9);
        // A painted haze leaves the sun as it is set.
        let cheap_fog = CheapFog { enabled: true, tints, ..CheapFog::default() };
        let painted = Environment { sun_elevation: 1.0, sun_intensity: 3.0, cheap_fog, ..Environment::default() }.derived();
        assert_eq!(painted.sun_color, Vec3::ONE);
        assert!(painted.sky_color.is_finite() && painted.surroundings > 0.0);
    }

    #[test]
    fn fog_is_scaled_like_the_game() {
        assert!((fog(250.0).fog_density_uniform() - 2.5).abs() < 1e-6);
    }
}


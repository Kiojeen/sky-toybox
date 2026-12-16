//! What a .blend needs to draw a loaded realm as the app does: the game's baked light on every
//! vertex, the sky and fog of the spot, the ground's textures and the exposure the app's eye would
//! settle on. `render` fills it in; `export/blender/realm.py` turns it back into the level
//! shaders.

use crate::space::{EXPORT_SCALE, export_point, y_up_to_blender};
use glam::Vec3;
use data::game::env::{Derived, Environment};
use data::scene::{LEVEL_SCALE, level_to_studio};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The realm's light and air where the camera stands.
#[derive(Clone, Debug)]
pub struct ExportRealm {
    pub origin: [f32; 3],
    pub env: Environment,
    pub derived: Derived,
    /// What radiance is multiplied by before the tone curve.
    pub exposure: f32,
    /// Ground textures by name: bumps, openness and roughness, not colours.
    pub textures: BTreeMap<String, Arc<(u32, u32, Vec<u8>)>>,
}

/// What the level shaders read per vertex, and which of them draws the part.
#[derive(Clone, Debug, Default)]
pub struct LevelSurface {
    /// Rock, Sand, Snow, Grass, Cloud, CloudCard, Lit, Cutout, Translucent, Glow, Unlit,
    /// UnlitCutout, UnlitAlpha, Spirit, Water or Ooze.
    pub kind: &'static str,
    /// Baked light from all around.
    pub light: Vec<[f32; 3]>,
    /// Where most of it comes from.
    pub bounce: Vec<[f32; 3]>,
    /// Colour, on top of the texture.
    pub paint: Vec<[f32; 3]>,
    /// Roughness (for clouds: how much of their light is the sun's), metal, and how much of the
    /// ground is this layer's.
    pub matter: Vec<[f32; 3]>,
    /// How much sun gets there, own light, and light let through.
    pub sun: Vec<[f32; 3]>,
    /// Size and names (top, side, mask) of the ground textures.
    pub uv_scale: f32,
    pub textures: [&'static str; 3],
}

/// The realm as the Blender script reads it. Places and directions stay in the level's own axes.
pub(crate) fn realm_json(realm: &ExportRealm, png: impl Fn(u32, u32, &[u8]) -> anyhow::Result<String>) -> anyhow::Result<serde_json::Value> {
    let (env, d) = (&realm.env, &realm.derived);
    let v = |c: Vec3| c.to_array();
    let mut textures = serde_json::Map::new();
    for (name, t) in &realm.textures {
        textures.insert(name.clone(), png(t.0, t.1, &t.2)?.into());
    }
    // Where level (0, 0, 0) lands, and how long a level unit is, in the exported file.
    let at = export_point(level_to_studio(Vec3::from(realm.origin)).transform_point3(Vec3::ZERO).to_array());
    let turn = (1.0 - 600.0 / 1200.0 * d.to_sun.y.abs()) * 1200.0 * env.sun_size;
    Ok(serde_json::json!({
        "zero": y_up_to_blender(at),
        "unit": LEVEL_SCALE * EXPORT_SCALE,
        "to_sun": v(d.to_sun), "sun": v(d.sun_color), "sky": v(d.sky_color), "skybox": v(d.skybox_color),
        "air_sun": v(d.atmosphere_sun), "air_sample": d.atmosphere_sample, "moon": d.moon,
        "lut": d.lut.map(v), "air": env.atmosphere_density, "fog": env.fog_density_uniform(), "fog_height": env.fog_height,
        "night": d.night, "around": d.surroundings,
        "painted": env.cheap_fog.enabled.then(|| {
            let c = &env.cheap_fog;
            serde_json::json!({ "near": c.near, "far": c.far, "height": c.height, "thick": c.height_density, "bright": c.lum_reduction })
        }), "exposure": realm.exposure,
        "sun_size": env.sun_size, "sun_intensity": env.sun_intensity, "sun_disc": 30000.0 / (turn * turn + 9e8).sqrt(),
        "textures": textures,
    }))
}

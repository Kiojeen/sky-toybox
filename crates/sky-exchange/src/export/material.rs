//! Materials and lights as the plain formats know them.

use crate::scene::{ExportMesh, ExportSceneData};
use crate::space::{linear_color_and_strength, sample_rgba};
use glam::Vec3;

/// Roughness and metal a plain material gets for the active render style. Style ids match
/// `RenderStyle`.
pub(super) fn style_surface(style_id: u32) -> (f32, f32) {
    match style_id {
        // Cel / Toon, Anime, Soft Studio: satin.
        1 | 10 | 23 => (0.5, 0.04),
        2 | 25 => (0.85, 0.0),
        3 => (0.42, 0.08),
        4 => (0.34, 0.1),
        5 | 16 => (0.5, 0.0),
        6 => (0.62, 0.0),
        7 => (0.46, 0.06),
        8 => (0.62, 0.0),
        19 | 22 => (0.75, 0.0),
        15 => (0.6, 0.0),
        24 => (0.9, 0.0),
        // Flat, drawn and painted looks: fully matte.
        9 | 11 | 12 | 13 | 14 | 17 | 18 | 20 => (1.0, 0.0),
        _ => (0.72, 0.02),
    }
}

/// The colour a part glows with (glTF cannot multiply the glow mask with the colour texture, so
/// it is the average under the mask) and how strongly.
pub(super) fn glow_color(mesh: &ExportMesh) -> Option<([f32; 3], f32)> {
    let (_, attrib) = mesh.surface.attrib.as_ref()?;
    let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
    for (uv, uv2) in mesh.uvs.iter().zip(&mesh.surface.uv2) {
        let g = sample_rgba(attrib, *uv2, false)[2].powf(1.25);
        let c = mesh.diffuse_rgba.as_deref().map_or([1.0; 4], |t| sample_rgba(t, *uv, true));
        (0..3).for_each(|k| sum[k] += c[k] * mesh.base_color_rgba[k] * g);
        weight += g;
    }
    if weight < 0.5 || mesh.surface.glow <= 0.0 {
        return None;
    }
    Some((sum.map(|c| (c / weight).clamp(0.0, 1.0)), mesh.surface.glow.min(3.0)))
}

/// Key, fill and rim as `(name, direction toward the light, linear colour, strength)`.
/// Strength is Blender's sun strength (W/m²); glTF stores it ×683 as lux, FBX ×100.
pub(super) fn scene_lights(scene: &ExportSceneData) -> Vec<(&'static str, Vec3, [f32; 3], f32)> {
    let key = Vec3::from(scene.sun_dir).normalize_or(Vec3::Y);
    let fill = (Vec3::Y * 0.7 - key).normalize_or(Vec3::Y);
    let (key_col, key_k) = linear_color_and_strength(scene.sun_color);
    let (fill_col, _) = linear_color_and_strength(scene.sky_horizon);
    let mut lights = vec![("KeyLight", key, key_col, 3.2 * key_k), ("FillLight", fill, fill_col, 0.8)];
    let rim = scene.rim_color;
    let rim_peak = rim[0].max(rim[1]).max(rim[2]);
    if rim_peak > 1e-3 {
        let (rim_col, _) = linear_color_and_strength(rim.map(|c| c / rim_peak));
        lights.push(("RimLight", Vec3::from(scene.rim_dir).normalize_or(Vec3::Z), rim_col, 2.4 * rim_peak));
    }
    lights
}

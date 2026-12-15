//! Which texture a piece of scenery wears.

use super::*;

/// Texture names that only carry a flat colour; a real surface texture reads better.
pub(super) fn is_solid_tint_tex(name: &str) -> bool {
    matches!(
        name,
        "" | "White" | "Gray" | "GrayD1" | "Black" | "RedL2" | "BlueL2" | "None"
    )
}

/// `mesh name -> u_diffuse1Tex` over every level, so placeable props, rocks, trees, statues
/// and structures get the textures the game gives them. Reads every level: run it off the UI
/// thread.
pub fn build_world_mesh_texture_index(game_data_root: &Path) -> HashMap<String, String> {
    let levels = discover_sky_levels(game_data_root);
    let found = data::par::map(&levels, |info| {
        let mut seen = HashMap::new();
        for o in Level::load(info).map(|l| l.objects).unwrap_or_default() {
            if let Some(tex) = o.params.diffuse1.filter(|t| !is_solid_tint_tex(t)) {
                seen.entry(o.mesh).or_insert(tex);
            }
        }
        seen
    });
    // Earlier levels win, as when they were read one by one.
    let mut index = HashMap::new();
    for (mesh, tex) in found.into_iter().flatten() {
        index.entry(mesh).or_insert(tex);
    }
    index
}

pub fn infer_world_mesh_texture(mesh_name: &str, tex_index: &HashMap<String, String>) -> String {
    if let Some(tex) = tex_index.get(mesh_name) {
        return tex.clone();
    }
    let clean = clean_mesh_stem(mesh_name);
    if let Some(tex) = tex_index.get(&clean) {
        return tex.clone();
    }
    let lower = clean.to_ascii_lowercase();
    if lower.contains("leaf")
        || lower.contains("leaves")
        || lower.contains("bush")
        || lower.contains("fern")
        || lower.contains("grass")
        || lower.contains("vine")
    {
        "Leaves".into()
    } else if lower.contains("wisteria") {
        "Wisteria".into()
    } else if lower.contains("flower") || lower.contains("rose") || lower.contains("petal") {
        "Petals".into()
    } else if lower.contains("tree")
        || lower.contains("wood")
        || lower.contains("log")
        || lower.contains("bench")
        || lower.contains("bridge")
        || lower.contains("crate")
    {
        "WoodBase".into()
    } else if lower.contains("candle") || lower.contains("motif") || lower.contains("bell") {
        "StoneBaseMotif".into()
    } else if lower.contains("snow") || lower.contains("ice") || lower.contains("glacier") {
        "White".into()
    } else if lower.contains("statue") {
        "StoneBase2".into()
    } else if lower.contains("cloud") || lower.contains("skydome") || lower.contains("skybox") {
        "CloudFarTex".into()
    } else {
        "StoneBase".into()
    }
}

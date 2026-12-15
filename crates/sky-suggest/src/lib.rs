//! Outfit suggestions, the randomizer and dye picks.
//!
//! - [`color`]: OKLab / OKLCH and colour-harmony maths.
//! - [`index`]: per-item features built once per catalog ([`StyleIndex`]).
//! - [`engine`]: scoring (0–100 with a reason) and seeded generation with locks, modes
//!   and diversity.
//!
//! The Style panel keeps one [`StyleIndex`] and calls [`suggest_outfits`],
//! [`recommend_slot`], [`random_outfit`], [`outfit_for_color`] and [`dyes_for_piece`].

pub mod color;
pub mod engine;
pub mod index;

pub use engine::{
    OutfitScore, OutfitSuggestion, ScoreBreakdown, SlotRecommendation, SuggestMode,
    SuggestRequest, dyes_for_piece, dyes_near, outfit_for_color, random_outfit,
    recommend_slot, score_outfit, suggest_outfits,
};
pub use index::StyleIndex;

use sky_data::kid::catalog::{AssetCatalog, OutfitSlot, ShaderAlphaMode, classify_shader_alpha};
use sky_data::game::ktx::{DecodedImage, load_ktx_file};
use sky_data::game::mesh::load_mesh_file;
use color::Lab;
use std::collections::{HashMap, HashSet};

/// Resolve item colours the way the renderer draws them: `diffuseTex` sampled at `uv0`
/// (area-weighted over the mesh), tinted by `base_hsv` only where the renderer applies it
/// (white / mono ramps and colour overrides). Sets `swatch_rgb` to the main colour and
/// `accent_rgb` to the strongest secondary colour.
pub fn resolve_closet_swatches(
    catalog: &mut AssetCatalog,
    image_cache: &mut HashMap<String, DecodedImage>,
    limit: usize,
) {
    let mut resolved_count = 0usize;
    for idx in 0..catalog.items.len() {
        let item = &catalog.items[idx];
        if item.swatch_resolved || !item.raw.in_closet {
            continue;
        }
        if item.slot.is_none_item(item) {
            catalog.items[idx].swatch_resolved = true;
            continue;
        }
        let applies_base = item.raw.color_override
            || item.raw.diffuse_tex == "White"
            || item.raw.diffuse_tex == "CharRampMono";
        let tint = item
            .raw
            .base_hsv
            .filter(|_| applies_base)
            .map(|h| sky_data::kid::catalog::hsv_deg_pct_to_rgb(h[0], h[1], h[2]));
        let tex_name = item.raw.diffuse_tex.clone();
        if !image_cache.contains_key(&tex_name)
            && let Some(p) = catalog.resolve_image_path(&tex_name)
            && let Ok(img) = load_ktx_file(p)
        {
            image_cache.insert(tex_name.clone(), img);
        }
        let alpha_mode = classify_shader_alpha(&item.raw.shader);
        let mesh = catalog
            .resolve_mesh_path(&item.raw.mesh)
            .and_then(|p| load_mesh_file(p).ok());
        let samples = match (image_cache.get(&tex_name), mesh) {
            (Some(img), Some(mesh)) if !mesh.uv0.is_empty() => {
                sample_mesh_colors(img, &mesh, alpha_mode, tint)
            }
            _ => Vec::new(),
        };
        let item = &mut catalog.items[idx];
        if samples.is_empty() {
            if let Some(t) = tint {
                item.swatch_rgb = t;
                item.accent_rgb = t;
            }
        } else {
            let keep_dark = item.slot != OutfitSlot::Body;
            let (main, accent) = dominant_colors(&samples, keep_dark);
            item.swatch_rgb = main;
            item.accent_rgb = accent;
        }
        item.swatch_resolved = true;
        resolved_count += 1;
        if resolved_count >= limit {
            break;
        }
    }
}

/// (colour, weight) samples at triangle centres, weighted by triangle area.
fn sample_mesh_colors(
    img: &DecodedImage,
    mesh: &sky_data::game::mesh::SkyMesh,
    alpha_mode: ShaderAlphaMode,
    tint: Option<[f32; 3]>,
) -> Vec<(Lab, f32)> {
    let tris = mesh.indices.len() / 3;
    let mut out = Vec::new();
    if tris == 0 {
        for uv in mesh.uv0.iter().step_by((mesh.uv0.len() / 64).max(1)) {
            let c = img.sample_rgba(uv.x, uv.y);
            out.push((tinted(c, tint), 1.0));
        }
        return out;
    }
    let step = (tris / 480).max(1);
    for t in (0..tris).step_by(step) {
        let i = [0, 1, 2].map(|k| mesh.indices[t * 3 + k] as usize);
        if i.iter().any(|&v| v >= mesh.uv0.len() || v >= mesh.positions.len()) {
            continue;
        }
        let p = i.map(|v| mesh.positions[v]);
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
        if area <= 0.0 || !area.is_finite() {
            continue;
        }
        let uv = (mesh.uv0[i[0]] + mesh.uv0[i[1]] + mesh.uv0[i[2]]) / 3.0;
        let c = img.sample_rgba(uv.x, uv.y);
        let w = match alpha_mode {
            ShaderAlphaMode::AlphaTest if c[3] < 0.42 => continue,
            ShaderAlphaMode::Blended => area * c[3],
            _ => area,
        };
        if w > 0.0 {
            out.push((tinted(c, tint), w));
        }
    }
    out
}

fn tinted(c: [f32; 4], tint: Option<[f32; 3]>) -> Lab {
    let t = tint.unwrap_or([1.0; 3]);
    Lab::from_rgb([c[0] * t[0], c[1] * t[1], c[2] * t[2]])
}

/// Weighted 3-means in OKLab. Main colour = heaviest cluster; accent = the most colourful
/// cluster covering at least 8% (falls back to the main colour).
fn dominant_colors(samples: &[(Lab, f32)], keep_dark: bool) -> ([f32; 3], [f32; 3]) {
    let total: f32 = samples.iter().map(|s| s.1).sum();
    // The kid's own dark body shows through pants: ignore it unless it is most of the piece.
    let dark: f32 = samples.iter().filter(|s| s.0.l < 0.25).map(|s| s.1).sum();
    let filtered: Vec<(Lab, f32)> = if !keep_dark && dark < 0.6 * total {
        samples.iter().copied().filter(|s| s.0.l >= 0.25).collect()
    } else {
        samples.to_vec()
    };
    let pts = if filtered.is_empty() { samples.to_vec() } else { filtered };
    let mean = |set: &[(Lab, f32)]| -> Lab {
        let (mut l, mut a, mut b, mut w) = (0.0, 0.0, 0.0, 0.0);
        for (c, cw) in set {
            l += c.l * cw;
            a += c.a * cw;
            b += c.b * cw;
            w += cw;
        }
        if w > 0.0 { Lab::from_lab(l / w, a / w, b / w) } else { Lab::from_rgb([0.5; 3]) }
    };
    // Farthest-point init: deterministic.
    let mut centers = vec![mean(&pts)];
    while centers.len() < 3 {
        let far = pts
            .iter()
            .max_by(|x, y| {
                let dx = centers.iter().map(|c| c.dist(x.0)).fold(f32::MAX, f32::min);
                let dy = centers.iter().map(|c| c.dist(y.0)).fold(f32::MAX, f32::min);
                dx.total_cmp(&dy)
            })
            .map(|p| p.0);
        match far {
            Some(f) if centers.iter().all(|c| c.dist(f) > 0.03) => centers.push(f),
            _ => break,
        }
    }
    let mut weights = vec![0.0f32; centers.len()];
    for _ in 0..8 {
        let mut groups: Vec<Vec<(Lab, f32)>> = vec![Vec::new(); centers.len()];
        for p in &pts {
            let k = (0..centers.len())
                .min_by(|&a, &b| centers[a].dist(p.0).total_cmp(&centers[b].dist(p.0)))
                .unwrap_or(0);
            groups[k].push(*p);
        }
        for (k, g) in groups.iter().enumerate() {
            weights[k] = g.iter().map(|p| p.1).sum();
            if !g.is_empty() {
                centers[k] = mean(g);
            }
        }
    }
    let total: f32 = weights.iter().sum::<f32>().max(1e-6);
    let main = (0..centers.len())
        .max_by(|&a, &b| weights[a].total_cmp(&weights[b]))
        .unwrap_or(0);
    let accent = (0..centers.len())
        .filter(|&k| k != main && weights[k] >= 0.08 * total)
        .max_by(|&a, &b| {
            (centers[a].c * weights[a].sqrt()).total_cmp(&(centers[b].c * weights[b].sqrt()))
        })
        .unwrap_or(main);
    (centers[main].to_rgb(), centers[accent].to_rgb())
}

/// Six mixed looks for `equipped` with `locked` kept. Builds a fresh index; the app keeps
/// one in its state and calls [`suggest_outfits`] instead.
#[allow(dead_code)]
pub fn generate_full_suggestions(
    equipped: &HashMap<OutfitSlot, usize>,
    locked_slots: &HashSet<OutfitSlot>,
    catalog: &AssetCatalog,
    seed: u64,
    include_non_closet: bool,
) -> Vec<OutfitSuggestion> {
    let ix = StyleIndex::new(catalog);
    suggest_outfits(
        &ix,
        &SuggestRequest {
            equipped,
            primary_dyes: None,
            locked: locked_slots,
            mode: SuggestMode::Mix,
            seed,
            count: 6,
            include_non_closet,
        },
    )
}

/// Best pieces for `slot` around the rest of `equipped`. Builds a fresh index; see
/// [`recommend_slot`].
#[allow(dead_code)]
pub fn recommend_for_slot(
    slot: OutfitSlot,
    equipped: &HashMap<OutfitSlot, usize>,
    catalog: &AssetCatalog,
    include_non_closet: bool,
    limit: usize,
) -> Vec<SlotRecommendation> {
    recommend_slot(&StyleIndex::new(catalog), slot, equipped, None, include_non_closet, limit)
}

#[cfg(test)]
mod tests;

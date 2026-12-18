//! Outfit suggestions, the randomizer and dye picks.
//!
//! - `color`: OKLab / OKLCH and colour-harmony maths.
//! - `index`: per-item features built once per catalog ([`StyleIndex`]).
//! - [`engine`]: scoring (0–100 with a reason) and seeded generation with locks, modes
//!   and diversity.
//!
//! The Style panel keeps one [`StyleIndex`] and calls [`suggest_outfits`],
//! [`recommend_slot`], [`random_outfit`], [`outfit_for_color`] and [`dyes_for_piece`].

mod color;
pub mod engine;
mod index;

pub use engine::{
    OutfitScore, OutfitSuggestion, ScoreBreakdown, SlotRecommendation, SuggestMode,
    SuggestRequest, dyes_for_piece, dyes_near, outfit_for_color, random_outfit,
    recommend_slot, score_outfit, suggest_outfits,
};
pub use index::StyleIndex;

use data::kid::catalog::{AssetCatalog, OutfitSlot, ShaderAlphaMode, classify_shader_alpha};
use data::game::ktx::{DecodedImage, load_ktx_file};
use color::Lab;
use std::collections::HashMap;

/// Main and accent colour of every closet item, by item name. Takes a while without a cache.
pub type Swatches = HashMap<String, ([f32; 3], [f32; 3])>;

/// Work out item colours the way the renderer draws them: `diffuseTex` sampled at `uv0`
/// (area-weighted over the mesh), tinted by `base_hsv` only where the renderer applies it
/// (white / mono ramps and colour overrides).
pub fn closet_swatches(catalog: &AssetCatalog) -> Swatches {
    // One job per texture: pieces share ramps, and decoding one is most of the work.
    let mut by_tex: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, item) in catalog.items.iter().enumerate() {
        if item.raw.in_closet && !item.slot.is_none_item(item) {
            by_tex.entry(item.raw.colour_tex()).or_default().push(i);
        }
    }
    // Big groups are cut up so one popular ramp does not hold a thread to the end.
    let mut jobs: Vec<(&str, Vec<usize>)> = Vec::new();
    for (tex, items) in by_tex {
        jobs.extend(items.chunks(24).map(|c| (tex, c.to_vec())));
    }
    jobs.sort();
    let done = data::par::map(&jobs, |(tex, items)| {
        let img = catalog.resolve_image_path(tex).and_then(|p| load_ktx_file(p).ok());
        items.iter().filter_map(|&i| Some((catalog.items[i].name.clone(), item_swatch(catalog, i, img.as_ref())?))).collect::<Vec<_>>()
    });
    done.into_iter().flatten().collect()
}

/// Puts `swatches` on the catalogue's items.
pub fn apply_swatches(catalog: &mut AssetCatalog, swatches: &Swatches) {
    for item in &mut catalog.items {
        if let Some((main, accent)) = swatches.get(&item.name) {
            item.swatch_rgb = *main;
            item.accent_rgb = *accent;
        }
        item.swatch_resolved = item.raw.in_closet;
    }
}

fn item_swatch(catalog: &AssetCatalog, idx: usize, img: Option<&DecodedImage>) -> Option<([f32; 3], [f32; 3])> {
    let item = &catalog.items[idx];
    let tint = item
        .raw
        .base_hsv
        .filter(|_| item.raw.takes_base_tint())
        .map(|h| data::kid::catalog::hsv_deg_pct_to_rgb(h[0], h[1], h[2]));
    let alpha_mode = classify_shader_alpha(&item.raw.shader);
    let mesh = catalog.load_mesh(&item.raw.mesh).and_then(Result::ok);
    let samples = match (img, mesh) {
        (Some(img), Some(mesh)) if !mesh.uv0.is_empty() => {
            // A placeable's colours are in its second texture, at the mesh's fourth set of coordinates.
            let painted = item.raw.paint().is_some() && mesh.uv3.len() == mesh.uv0.len();
            sample_mesh_colors(img, &mesh, painted, alpha_mode, tint)
        }
        _ => Vec::new(),
    };
    if samples.is_empty() {
        return tint.map(|t| (t, t));
    }
    Some(dominant_colors(&samples, item.slot != OutfitSlot::Body))
}

/// (colour, weight) samples at triangle centres, weighted by triangle area.
fn sample_mesh_colors(
    img: &DecodedImage,
    mesh: &data::game::mesh::GameMesh,
    painted: bool,
    alpha_mode: ShaderAlphaMode,
    tint: Option<[f32; 3]>,
) -> Vec<(Lab, f32)> {
    let uvs = if painted { &mesh.uv3 } else { &mesh.uv0 };
    let tris = mesh.indices.len() / 3;
    let mut out = Vec::new();
    if tris == 0 {
        for uv in uvs.iter().step_by((uvs.len() / 64).max(1)) {
            let c = img.sample_rgba(uv.x, uv.y);
            out.push((tinted(c, tint), 1.0));
        }
        return out;
    }
    let step = (tris / 480).max(1);
    for t in (0..tris).step_by(step) {
        let i = [0, 1, 2].map(|k| mesh.indices[t * 3 + k] as usize);
        if i.iter().any(|&v| v >= uvs.len() || v >= mesh.positions.len()) {
            continue;
        }
        let p = i.map(|v| mesh.positions[v]);
        let area = (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
        if area <= 0.0 || !area.is_finite() {
            continue;
        }
        let uv = (uvs[i[0]] + uvs[i[1]] + uvs[i[2]]) / 3.0;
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

#[cfg(test)]
mod tests;

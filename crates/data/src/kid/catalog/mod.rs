mod icons;
mod names;
mod props;
mod raw;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use crate::game::install::strip_mesh_suffixes;
use crate::game::mesh::{GameMesh, load_mesh_file};
use crate::kid::anim::PropClipMarks;
pub use icons::EmoteIconIndex;
use icons::{extract_field_quoted, extract_nth_quoted_after};
pub use names::{humanize_season, season_sort_key};
use names::humanize_outfit_name;
pub use props::{PropActions, PropUse};
pub use raw::{ClipDriverParams, RawAbility, ClipPlaneDef, ClipReceiverParams, ClippingParams, RawOutfitDef, ScaleSpec, ShaderAlphaMode, classify_shader_alpha};
use raw::apply_placeable_meshes;

/// First Sky install found on this machine: `$SKY_PATH` if set, otherwise the
/// usual Steam locations (including extra Steam library folders).
pub fn default_game_path() -> Option<PathBuf> {
    crate::game::install::default_install_candidates()
        .into_iter()
        .find(|p| crate::files::is_dir(p.join("data").join("assets")))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum OutfitSlot {
    Body,
    Wing,
    Hair,
    Hat,
    Mask,
    Face,
    Horn,
    Neck,
    Feet,
    Prop,
}

impl OutfitSlot {
    pub const ALL: [OutfitSlot; 10] = [
        OutfitSlot::Body,
        OutfitSlot::Wing,
        OutfitSlot::Hair,
        OutfitSlot::Hat,
        OutfitSlot::Mask,
        OutfitSlot::Face,
        OutfitSlot::Horn,
        OutfitSlot::Neck,
        OutfitSlot::Feet,
        OutfitSlot::Prop,
    ];

    pub fn from_type_str(s: &str) -> Option<Self> {
        match s {
            "body" => Some(Self::Body),
            "wing" => Some(Self::Wing),
            "hair" => Some(Self::Hair),
            "hat" => Some(Self::Hat),
            "mask" => Some(Self::Mask),
            "face" => Some(Self::Face),
            "horn" => Some(Self::Horn),
            "neck" => Some(Self::Neck),
            "feet" => Some(Self::Feet),
            "prop" => Some(Self::Prop),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Body => "Pants",
            Self::Wing => "Capes",
            Self::Hair => "Hair",
            Self::Hat => "Hair Acc.",
            Self::Mask => "Masks",
            Self::Face => "Face Acc.",
            Self::Horn => "Head Acc.",
            Self::Neck => "Necklaces",
            Self::Feet => "Shoes",
            Self::Prop => "Props",
        }
    }

    pub fn is_none_item(&self, item: &OutfitItem) -> bool {
        item.raw.mesh == "Outfit_None" || item.name.ends_with("_None")
    }
}

#[derive(Clone, Debug)]
pub struct OutfitItem {
    pub id: usize,
    pub slot: OutfitSlot,
    pub name: String,
    pub display_name: String,
    pub season_label: String,
    pub raw: RawOutfitDef,
    /// Representative sRGB color [0..1] (computed from base_hsv or sampled from diffuseTex + uv0).
    pub swatch_rgb: [f32; 3],
    pub accent_rgb: [f32; 3],
    pub swatch_resolved: bool,
    /// Held frames of the clip in the prop mesh's own skeleton, when `AnimationList.dat` lists them.
    pub prop_clip: Option<PropClipMarks>,
}

impl OutfitItem {
    /// Frame of the prop's own clip it keeps while stowed. Umbrellas fold to `umbrellaCloseHold`,
    /// which matches the first frame of their clip; a piano or xylophone is folded at the start
    /// of its take-out clip.
    pub fn folded_frame(&self) -> u32 {
        let marks = self.prop_clip.unwrap_or_default();
        if self.raw.stays_closed_on_back() { marks.closed_hold.or(marks.stowed) } else { marks.stowed.or(marks.closed_hold) }.unwrap_or(0)
    }

    /// The prop's own skeleton has a clip that folds it for the back, so the mesh as stored (often
    /// half open, or standing on its end) is not how it is carried.
    pub fn folds_on_back(&self) -> bool {
        self.slot == OutfitSlot::Prop
            && self.raw.shows_on_back()
            && self.prop_clip.is_some_and(|m| m.stowed.is_some() || (self.raw.stays_closed_on_back() && m.closed_hold.is_some()))
    }

    /// Umbrellas (and any prop whose clip opens on take-out and stays closed on the back) can be
    /// held open in hand instead of riding folded on the back.
    pub fn can_hold_open(&self) -> bool {
        self.slot == OutfitSlot::Prop
            && self.raw.shows_on_back()
            && self.raw.stays_closed_on_back()
            && self.raw.take_out_prop_anim_seq.as_deref().is_some_and(|s| s.contains("StayOpen"))
            && self.prop_clip.is_some_and(|m| m.open_hold.is_some())
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct DyeColorDef {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub primary_dye: String,
    #[serde(default)]
    pub secondary_dye: String,
    pub hsv: [f32; 3],
}

impl DyeColorDef {
    pub fn rgb(&self) -> [f32; 3] {
        hsv_deg_pct_to_rgb(self.hsv[0], self.hsv[1], self.hsv[2])
    }
}

#[derive(Clone, Debug)]
pub struct IconRegion {
    pub atlas_name: String,
    pub uv: [f32; 4],
    /// Authored tint from the atlas lua, when the region line includes `color`.
    pub color: Option<[f32; 3]>,
}

/// The words that name an item's second piece: see [`AssetCatalog::overlay_of`].
const OVERLAY_SUFFIXES: [&str; 2] = ["Strokes", "Ears"];

#[derive(Clone)]
pub struct AssetCatalog {
    pub root: PathBuf,
    pub items: Vec<OutfitItem>,
    pub by_slot: HashMap<OutfitSlot, Vec<usize>>,
    pub by_name: HashMap<String, usize>,
    pub dye_colors: Vec<DyeColorDef>,
    pub mesh_files: HashMap<String, PathBuf>,
    pub mesh_resource_sources: HashMap<String, String>,
    pub image_files: HashMap<String, PathBuf>,
    pub image_resource_sources: HashMap<String, String>,
    pub icon_regions: HashMap<String, IconRegion>,
    pub emote_icons: EmoteIconIndex,
}

impl AssetCatalog {
    pub fn load(game_root: &Path) -> Result<Self> {
        let assets = &crate::game::install::assets_dir(game_root);
        let res_dir = assets.join("initial/Data/Resources");
        let outfits_path = res_dir.join("OutfitDefs.json");
        let outfits_json = crate::files::read_to_string(&outfits_path)
            .with_context(|| format!("failed to read {}", outfits_path.display()))?;
        let mut raw_outfits: Vec<RawOutfitDef> = serde_json::from_str(&outfits_json)
            .with_context(|| format!("failed to parse {}", outfits_path.display()))?;
        apply_placeable_meshes(&mut raw_outfits, &res_dir.join("PlaceableDefs.json"));

        let dye_path = res_dir.join("DyeColorDefs.json");
        let dye_colors: Vec<DyeColorDef> = if crate::files::is_file(&dye_path) {
            let s = crate::files::read_to_string(&dye_path)?;
            serde_json::from_str(&s).unwrap_or_default()
        } else {
            Vec::new()
};

        let mesh_resource_sources = parse_lua_resource_sources(&res_dir.join("MeshDefs.lua"), "Mesh");
        let image_resource_sources =
            parse_lua_resource_sources(&res_dir.join("ImageDefs.lua"), "Image");
        let icon_regions = parse_ui_packed_atlas(&res_dir.join("UIPackedAtlas.lua"));
        let emote_icons = EmoteIconIndex::load(&res_dir.join("CollectibleDefs.json"), &icon_regions);

        let mut mesh_files = HashMap::new();
        let mut image_files = HashMap::new();
        index_asset_files(assets, &mut mesh_files, &mut image_files);

        let prop_clip_marks = crate::kid::anim::find_animation_list(assets)
            .and_then(|p| crate::kid::anim::parse_prop_clip_marks(&p).ok())
            .unwrap_or_default();

        let mut items = Vec::with_capacity(raw_outfits.len());
        let mut by_slot: HashMap<OutfitSlot, Vec<usize>> = HashMap::new();
        let mut by_name = HashMap::new();

        for raw in raw_outfits {
            let Some(slot) = OutfitSlot::from_type_str(&raw.kind) else {
                continue;
};
            let id = items.len();
            let display_name = humanize_outfit_name(&raw.name, slot);
            let season_label = humanize_season(&raw.season);
            let initial_rgb = raw
                .base_hsv
                .map(|h| hsv_deg_pct_to_rgb(h[0], h[1], h[2]))
                .unwrap_or_else(|| fallback_color_from_name(&raw.name, slot));
            let accent_rgb = raw
                .primary_dye_hsv
                .map(|h| hsv_deg_pct_to_rgb(h[0], h[1], h[2]))
                .unwrap_or(initial_rgb);

            by_name.insert(raw.name.clone(), id);
            by_slot.entry(slot).or_default().push(id);
            let prop_clip = prop_clip_marks.find(&raw.mesh, raw.take_out_anim_seq.as_deref());
            items.push(OutfitItem {
                id,
                slot,
                name: raw.name.clone(),
                display_name,
                season_label,
                raw,
                swatch_rgb: initial_rgb,
                accent_rgb,
                swatch_resolved: false,
                prop_clip,
            });
        }

        Ok(Self {
            root: game_root.to_path_buf(),
            items,
            by_slot,
            by_name,
            dye_colors,
            mesh_files,
            mesh_resource_sources,
            image_files,
            image_resource_sources,
            icon_regions,
            emote_icons,
        })
    }

    /// The mesh `name` as it is worn. Some ear and hat pieces are stored for one side of the head
    /// only (`mirrorX`); the game draws them a second time on the other.
    pub fn load_mesh(&self, name: &str) -> Option<Result<GameMesh>> {
        let path = self.resolve_mesh_path(name)?;
        let both_sides = self.items.iter().any(|i| i.raw.mirror_x && i.raw.mesh == name);
        Some(load_mesh_file(path).map(|mut m| {
            if both_sides {
                m.add_mirror_image();
            }
            m
        }))
    }

    /// The second piece the game draws with `item`, if it has one. It is another item of the same
    /// slot, kept out of the closet and named like the first with a word added: `Strokes` for the
    /// brush strokes of the Van Gogh season, whose scarf, mask and earrings draw only a dark soft
    /// shadow of their swirl themselves, and `Ears` for the cat ears and the like that a hat
    /// must not clip with the hair. Nothing in the tables links the two.
    pub fn overlay_of(&self, item: &OutfitItem) -> Option<&OutfitItem> {
        OVERLAY_SUFFIXES.iter().find_map(|suffix| {
            let overlay = self.items.get(*self.by_name.get(&format!("{}{suffix}", item.name))?)?;
            (overlay.slot == item.slot && !overlay.raw.in_closet).then_some(overlay)
        })
    }

    pub fn resolve_mesh_path(&self, mesh_name: &str) -> Option<&PathBuf> {
        if mesh_name.is_empty() || mesh_name == "None" {
            return None;
        }
        if let Some(p) = self.mesh_files.get(mesh_name) {
            return Some(p);
        }
        if let Some(src) = self.mesh_resource_sources.get(mesh_name) {
            let stem = src.strip_suffix(".fbx").unwrap_or(src);
            if let Some(p) = self.mesh_files.get(stem) {
                return Some(p);
            }
        }
        None
    }

    pub fn resolve_image_path(&self, image_name: &str) -> Option<&PathBuf> {
        if image_name.is_empty() || image_name == "None" {
            return None;
        }
        if let Some(p) = self.image_files.get(image_name) {
            return Some(p);
        }
        if let Some(src) = self.image_resource_sources.get(image_name) {
            let stem = src
                .strip_suffix(".png")
                .or_else(|| src.strip_suffix(".tga"))
                .unwrap_or(src);
            if let Some(p) = self.image_files.get(stem) {
                return Some(p);
            }
        }
        None
    }

    pub fn default_equipped(&self) -> HashMap<OutfitSlot, usize> {
        let mut equipped = HashMap::new();
        for &slot in &OutfitSlot::ALL {
            if let Some(list) = self.by_slot.get(&slot) {
                // Prefer classic defaults for a clean iconic Sky Kid look
                let chosen = match slot {
                    OutfitSlot::Body => list
                        .iter()
                        .copied()
                        .find(|&id| self.items[id].name == "CharSkyKid_Body_ClassicShortPants"),
                    OutfitSlot::Mask => list
                        .iter()
                        .copied()
                        .find(|&id| self.items[id].name == "CharSkyKid_Mask_Basic"),
                    OutfitSlot::Hair => list
                        .iter()
                        .copied()
                        .find(|&id| self.items[id].name == "CharSkyKid_Hair_BraidSideSmall"),
                    OutfitSlot::Wing => list
                        .iter()
                        .copied()
                        .find(|&id| self.items[id].name == "CharSkyKid_Wing_ClassicOne_Default"),
                    _ => None,
                }
                .or_else(|| {
                    list.iter()
                        .copied()
                        .find(|&id| self.items[id].raw.is_default)
                })
                .or_else(|| list.first().copied());

                if let Some(id) = chosen {
                    equipped.insert(slot, id);
                }
            }
        }
        equipped
    }
}

fn index_asset_files(
    assets_root: &Path,
    mesh_files: &mut HashMap<String, PathBuf>,
    image_files: &mut HashMap<String, PathBuf>,
) {
    let mut stack = vec![assets_root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = crate::files::read_dir(&dir) else {
            continue;
};
        for entry in entries.flatten() {
            let path = entry.path();
            if crate::files::is_dir(&path) {
                stack.push(path);
                continue;
            }
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
};
            if let Some(stem) = fname.strip_suffix(".mesh") {
                // Exact stem AND canonical stripped stem
                mesh_files.entry(stem.to_string()).or_insert_with(|| path.clone());
                let base = strip_mesh_suffixes(stem);
                // Prefer `initial/` over other folders if duplicate
                let should_insert = match mesh_files.get(base) {
                    None => true,
                    Some(existing) => {
                        !existing.to_string_lossy().contains("/initial/")
                            && path.to_string_lossy().contains("/initial/")
                    }
};
                if should_insert {
                    mesh_files.insert(base.to_string(), path);
                }
            } else if let Some(stem) = fname.strip_suffix(".ktx") {
                let should_insert = match image_files.get(stem) {
                    None => true,
                    Some(existing) => {
                        !existing.to_string_lossy().contains("/initial/")
                            && path.to_string_lossy().contains("/initial/")
                    }
};
                if should_insert {
                    image_files.insert(stem.to_string(), path);
                }
            }
        }
    }
}

fn parse_lua_resource_sources(path: &Path, kind: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = crate::files::read_to_string(path) else {
        return map;
};
    let needle = format!("\"{kind}\"");
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("--") || !trimmed.contains(&needle) {
            continue;
        }
        if let (Some(name), Some(src)) = (
            extract_nth_quoted_after(trimmed, &needle, 0),
            extract_field_quoted(trimmed, "source"),
        ) {
            map.entry(name).or_insert(src);
        }
    }
    map
}

fn parse_ui_packed_atlas(path: &Path) -> HashMap<String, IconRegion> {
    let mut map = HashMap::new();
    let Ok(text) = crate::files::read_to_string(path) else {
        return map;
};
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("resource") || !trimmed.contains("\"ImageRegion\"") {
            continue;
        }
        let Some(name) = extract_nth_quoted_after(trimmed, "\"ImageRegion\"", 0) else {
            continue;
};
        let Some(atlas_name) = extract_field_quoted(trimmed, "image") else {
            continue;
};
        let Some(uv_start) = trimmed.find("uv") else {
            continue;
};
        let Some(brace_open) = trimmed[uv_start..].find('{') else {
            continue;
};
        let rest = &trimmed[uv_start + brace_open + 1..];
        let Some(brace_close) = rest.find('}') else {
            continue;
};
        let parts: Vec<f32> = rest[..brace_close]
            .split(',')
            .filter_map(|p| eval_simple_float(p.trim()))
            .collect();
        if parts.len() == 4 {
            map.insert(
                name,
                IconRegion {
                    atlas_name,
                    uv: [parts[0], parts[1], parts[2], parts[3]],
                    color: parse_region_color(trimmed),
                },
            );
        }
    }
    map
}

fn eval_simple_float(expr: &str) -> Option<f32> {
    if let Some((a, b)) = expr.split_once('/') {
        let num: f32 = a.trim().parse().ok()?;
        let den: f32 = b.trim().parse().ok()?;
        if den != 0.0 {
            return Some(num / den);
        }
    }
    expr.parse().ok()
}

/// `color = { r, g, b }` on an ImageRegion line. Components above 1 are 0–255.
fn parse_region_color(line: &str) -> Option<[f32; 3]> {
    let idx = line.find("color =").or_else(|| line.find("color="))?;
    let rest = &line[idx..];
    let brace = rest.find('{')?;
    let inner = &rest[brace + 1..];
    let end = inner.find('}')?;
    let mut parts = Vec::new();
    for piece in inner[..end].split(',') {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        let num = piece.split_once('=').map(|(_, v)| v.trim()).unwrap_or(piece);
        parts.push(eval_simple_float(num)?);
        if parts.len() == 3 {
            break;
        }
    }
    if parts.len() < 3 {
        return None;
    }
    let mut c = [parts[0], parts[1], parts[2]];
    if c.iter().any(|v| *v > 1.0) {
        for v in &mut c {
            *v /= 255.0;
        }
    }
    Some(c)
}

pub fn hsv_deg_pct_to_rgb(h_deg: f32, s_pct: f32, v_pct: f32) -> [f32; 3] {
    let h = h_deg.rem_euclid(360.0) / 60.0;
    let s = (s_pct / 100.0).clamp(0.0, 1.0);
    let v = (v_pct / 100.0).clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
};
    [r + m, g + m, b + m]
}

fn fallback_color_from_name(name: &str, slot: OutfitSlot) -> [f32; 3] {
    let l = name.to_lowercase();
    if l.contains("black") || l.contains("dark") || l.contains("goth") || l.contains("raven") {
        [0.16, 0.17, 0.21]
    } else if l.contains("white") || l.contains("snow") || l.contains("ivory") {
        [0.88, 0.89, 0.92]
    } else if l.contains("red") || l.contains("crimson") || l.contains("rose") {
        [0.78, 0.24, 0.26]
    } else if l.contains("blue") || l.contains("ocean") || l.contains("teal") {
        [0.24, 0.52, 0.78]
    } else if l.contains("green") || l.contains("leaf") || l.contains("emerald") {
        [0.30, 0.65, 0.42]
    } else if l.contains("pink") || l.contains("sakura") || l.contains("bloom") {
        [0.88, 0.58, 0.68]
    } else if l.contains("gold") || l.contains("yellow") || l.contains("sun") {
        [0.88, 0.70, 0.28]
    } else if l.contains("purple") || l.contains("violet") {
        [0.54, 0.36, 0.72]
    } else {
        match slot {
            OutfitSlot::Wing => [0.68, 0.42, 0.26],
            OutfitSlot::Body => [0.36, 0.36, 0.42],
            OutfitSlot::Hair => [0.76, 0.74, 0.70],
            OutfitSlot::Mask => [0.85, 0.82, 0.76],
            _ => [0.58, 0.56, 0.54],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_with_a_second_piece_draw_it_too() {
        let Some(root) = crate::testing::game_root("items_with_a_second_piece_draw_it_too") else {
            return;
        };
        let catalog = AssetCatalog::load(&root).expect("catalog");
        let overlay = |name: &str| {
            let item = catalog.items.iter().find(|it| it.name == name).unwrap_or_else(|| panic!("missing {name}"));
            catalog.overlay_of(item).map(|o| o.name.as_str())
        };
        for kind in ["Neck", "Mask"] {
            let name = format!("CharSkyKid_{kind}_AP31Starry");
            assert_eq!(overlay(&name), Some(format!("{name}Strokes").as_str()));
        }
        assert_eq!(overlay("CharSkyKid_Horn_AP31StarryEarring"), Some("CharSkyKid_Horn_AP31StarryEarringStrokes"));
        assert_eq!(overlay("CharSkyKid_Hair_MischiefCat"), Some("CharSkyKid_Hair_MischiefCatEars"));
        assert_eq!(overlay("CharSkyKid_Hair_IvoryHat"), Some("CharSkyKid_Hair_IvoryHatEars"));
        // A piece in the closet is an item of its own, not a second piece.
        assert_eq!(overlay("CharSkyKid_Hat_MischiefCatEars"), None);
        let pieces = catalog.items.iter().filter(|it| catalog.overlay_of(it).is_some()).count();
        assert_eq!(pieces, 5, "items that bring a second piece");
        for item in catalog.items.iter().filter_map(|it| catalog.overlay_of(it)) {
            assert!(catalog.resolve_mesh_path(&item.raw.mesh).is_some(), "{}: mesh {}", item.name, item.raw.mesh);
            assert!(catalog.resolve_image_path(&item.raw.diffuse_tex).is_some(), "{}: texture {}", item.name, item.raw.diffuse_tex);
        }
    }

    /// The textures an item names must exist and decode, or the piece is drawn white or black. The
    /// few pieces below name something the install does not have; the table is as it ships.
    #[test]
    fn every_texture_an_item_names_decodes() {
        let Some(root) = crate::testing::game_root("every_texture_an_item_names_decodes") else {
            return;
        };
        let catalog = AssetCatalog::load(&root).expect("catalog");
        let mut seen: HashMap<String, bool> = HashMap::new();
        let mut broken: Vec<String> = Vec::new();
        for item in &catalog.items {
            let r = &item.raw;
            let paint = r.paint().unwrap_or("");
            for name in [&r.diffuse_tex, &r.attrib_tex, &r.mask_tex, paint] {
                if name.is_empty() || name == "None" {
                    continue;
                }
                let ok = *seen.entry(name.to_string()).or_insert_with(|| {
                    catalog.resolve_image_path(name).is_some_and(|p| crate::game::ktx::load_ktx_file(p).is_ok_and(|i| i.width > 0 && !i.rgba.is_empty()))
                });
                if !ok {
                    broken.push(format!("{}: {name}", item.name));
                }
            }
            let has_mesh = !r.mesh.is_empty() && r.mesh != "None" && !r.use_placeable_mesh;
            if has_mesh && catalog.resolve_mesh_path(&r.mesh).is_none() {
                broken.push(format!("{}: mesh {}", item.name, r.mesh));
            }
        }
        broken.sort();
        // Four pieces that name a mesh the install does not hold (a basket and a hat in the
        // closet among them); every texture is there.
        assert_eq!(
            broken,
            [
                "CharSkyKid_Neck_AP31StrawHat: mesh Neck_AP31StrawHat",
                "CharSkyKid_Prop_Basket: mesh IvoryBasket",
                "CharSkyKid_Wing_MaskRampEffects: mesh Wing_MaskRampEffects",
                "NPC_SkinnyIntellectualShawlUp: mesh NPC_SkinnyIntellectualShawlUp",
            ]
        );
    }

    #[test]
    fn non_back_props_are_identified_from_outfit_defs() {
        let Some(root) = crate::testing::game_root("non_back_props_are_identified_from_outfit_defs") else {
            return;
};
        let root = root.as_path();
        let catalog = AssetCatalog::load(root).expect("catalog");
        let by_name = |name: &str| {
            catalog
                .items
                .iter()
                .find(|it| it.name == name)
                .unwrap_or_else(|| panic!("missing {name}"))
};

        assert!(by_name("CharSkyKid_Prop_Umbrella").raw.shows_on_back());
        assert!(by_name("CharSkyKid_Prop_Piano").raw.shows_on_back());
        assert!(by_name("CharSkyKid_Prop_Table").raw.shows_on_back());
        assert!(!by_name("CharSkyKid_Prop_AP31PaintBrush").raw.shows_on_back());
        assert!(!by_name("CharSkyKid_Prop_Snowman").raw.shows_on_back());
        assert!(!by_name("CharSkyKid_Prop_MoonlightMural_Moon").raw.shows_on_back());
        assert!(!by_name("CharSkyNPC_Prop_Sword").raw.shows_on_back());
        assert!(!by_name("CharSkyNPC_Prop_Horn").raw.shows_on_back());
    }
}

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::kid::anim::PropClipMarks;

/// First Sky install found on this machine: `$SKY_PATH` if set, otherwise the
/// usual Steam locations (including extra Steam library folders).
pub fn default_game_path() -> Option<PathBuf> {
    crate::game::install::default_install_candidates()
        .into_iter()
        .find(|p| p.join("data").join("assets").is_dir())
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

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum ScaleSpec {
    Uniform(f32),
    Vec3([f32; 3]),
}

impl ScaleSpec {
    #[allow(dead_code)]
    pub fn max_or_one(self) -> f32 {
        match self {
            ScaleSpec::Uniform(v) => v,
            ScaleSpec::Vec3(a) => a[0].max(a[1]).max(a[2]),
        }
    }

    pub fn as_vec3(self) -> [f32; 3] {
        match self {
            ScaleSpec::Uniform(v) => [v, v, v],
            ScaleSpec::Vec3(a) => a,
        }
    }
}

/// Alpha mode derived from Sky's `ShaderDefs.lua` shader groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderAlphaMode {
    Opaque = 0,
    AlphaTest = 1,
    Blended = 2,
}

/// Classify a Sky shader name into its rendering alpha mode (`Opaque`, `AlphaTest`, or `Blended`).
pub fn classify_shader_alpha(shader: &str) -> ShaderAlphaMode {
    match shader {
        "AvatarHairClipped"
        | "AvatarClipped"
        | "AvatarAlphaTest"
        | "AvatarChamAlphaTest"
        | "AvatarScrollAlphaTest"
        | "SpiritBodyClipped"
        | "SpiritBodyAlphaTest"
        | "SpiritBodyMemoryAlphaTest"
        | "AvatarOceanCausticsClipped"
        | "LitAlphaTest" => ShaderAlphaMode::AlphaTest,
        "AvatarAlpha"
        | "AvatarChamAlpha"
        | "AvatarChamElderMask"
        | "AvatarChamButterfly"
        | "AvatarGlass"
        | "AvatarChamGlass"
        | "AvatarChamBlueTear"
        | "AvatarScrollAlpha"
        | "AvatarChamGlitterAlpha"
        | "AvatarChamGlitterAlphaRevamp"
        | "AvatarChamGlitterAlphaAttrib"
        | "AvatarChamAlphaFullGlitter"
        | "SpiritBodyAlpha"
        | "LitAlphaColor"
        | "LitAlpha" => ShaderAlphaMode::Blended,
        _ => ShaderAlphaMode::Opaque,
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClipPlaneDef {
    #[serde(default)]
    pub normal: [f32; 3],
    #[serde(default)]
    pub origin: [f32; 3],
    #[serde(default)]
    pub parent: String,
    #[serde(default, rename = "radiusSq")]
    pub radius_sq: f32,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClipDriverParams {
    #[serde(default, rename = "aoFactor")]
    pub ao_factor: f32,
    #[serde(default, rename = "invFalloff")]
    pub inv_falloff: f32,
    #[serde(default, rename = "planeA")]
    pub plane_a: ClipPlaneDef,
    #[serde(default, rename = "planeB")]
    pub plane_b: ClipPlaneDef,
    #[serde(default, rename = "planeC")]
    pub plane_c: ClipPlaneDef,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClipReceiverParams {
    #[serde(default, rename = "clipAcceptTypes")]
    pub clip_accept_types: Vec<u32>,
    #[serde(default, rename = "clipExclude")]
    pub clip_exclude: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ClippingParams {
    #[serde(default, rename = "driverParams")]
    pub driver_params: ClipDriverParams,
    #[serde(default, rename = "receiverParams")]
    pub receiver_params: ClipReceiverParams,
}

#[derive(Clone, Debug, Deserialize)]
#[allow(dead_code)]
pub struct RawOutfitDef {
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub mesh: String,
    #[serde(default, rename = "diffuseTex")]
    pub diffuse_tex: String,
    #[serde(default, rename = "attribTex")]
    pub attrib_tex: String,
    #[serde(default, rename = "maskTex")]
    pub mask_tex: String,
    #[serde(default, rename = "normTex")]
    pub norm_tex: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub icon_hsv: Option<[f32; 3]>,
    #[serde(default)]
    pub season: String,
    #[serde(default)]
    pub shader: String,
    #[serde(default, rename = "inCloset")]
    pub in_closet: bool,
    #[serde(default, rename = "isDefault")]
    pub is_default: bool,
    #[serde(default, rename = "isSkyKid")]
    pub is_sky_kid: bool,
    #[serde(default, rename = "isOnesie")]
    pub is_onesie: bool,
    #[serde(default, rename = "disableEyes")]
    pub disable_eyes: bool,
    #[serde(default)]
    pub dyeable_primary: bool,
    #[serde(default)]
    pub dyeable_secondary: bool,
    #[serde(default)]
    pub base_hsv: Option<[f32; 3]>,
    #[serde(default)]
    pub primary_dye_hsv: Option<[f32; 3]>,
    #[serde(default)]
    pub secondary_dye_hsv: Option<[f32; 3]>,
    #[serde(default)]
    pub color_override: bool,
    #[serde(default, rename = "hairOffset")]
    pub hair_offset: Option<[f32; 3]>,
    #[serde(default, rename = "hairScale")]
    pub hair_scale: Option<ScaleSpec>,
    #[serde(default, rename = "maskOffset")]
    pub mask_offset: Option<[f32; 3]>,
    #[serde(default, rename = "maskScale")]
    pub mask_scale: Option<ScaleSpec>,
    #[serde(default, rename = "wingOffset")]
    pub wing_offset: Option<[f32; 3]>,
    #[serde(default, rename = "wingScale")]
    pub wing_scale: Option<ScaleSpec>,
    #[serde(default, rename = "neckOffset")]
    pub neck_offset: Option<[f32; 3]>,
    #[serde(default, rename = "neckScale")]
    pub neck_scale: Option<ScaleSpec>,
    #[serde(default, rename = "propOffset")]
    pub prop_offset: Option<[f32; 3]>,
    #[serde(default, rename = "propRot")]
    pub prop_rot: Option<[f32; 3]>,
    #[serde(default, rename = "propScale")]
    pub prop_scale: Option<ScaleSpec>,
    /// Animation the prop's own skeleton plays while it sits on the back, e.g. `UmbrellaStayClosed`.
    #[serde(default, rename = "putBackPropAnimSeq")]
    pub put_back_prop_anim_seq: Option<String>,
    /// Animation the prop's own skeleton plays once taken out, e.g. `UmbrellaStayOpen`.
    #[serde(default, rename = "takeOutPropAnimSeq")]
    pub take_out_prop_anim_seq: Option<String>,
    /// Stance the kid holds while using the prop, e.g. `umbrellaHoldPose`.
    #[serde(default, rename = "idleAnim")]
    pub idle_anim: Option<String>,
    #[serde(default, rename = "footYOffset")]
    pub foot_y_offset: Option<f32>,
    /// Extra translation along the face-forward axis so a mask sits on the cheeks.
    #[serde(default, rename = "hanging_mask_pushout")]
    pub hanging_mask_pushout: Option<f32>,
    /// Pitch, in degrees, that hangs a snout or cloth down onto the face.
    #[serde(default, rename = "hanging_mask_tilt")]
    pub hanging_mask_tilt: Option<f32>,
    #[serde(default, rename = "mirrorX")]
    pub mirror_x: bool,
    #[serde(default, rename = "wingStar")]
    pub wing_star: Option<String>,
    #[serde(default, rename = "wingStarColors")]
    pub wing_star_colors: Option<Vec<serde_json::Value>>,
    #[serde(default, rename = "wingStar_scale")]
    pub wing_star_scale: Option<f32>,
    #[serde(default)]
    pub glitter_intensity: Option<f32>,
    #[serde(default)]
    pub glitter_scale: Option<f32>,
    #[serde(default)]
    pub glitter_size: Option<f32>,
    #[serde(default)]
    pub shader_params: Option<serde_json::Value>,
    #[serde(default)]
    pub outfit_event: Option<String>,
    #[serde(default, rename = "clippingParams")]
    pub clipping_params: Option<ClippingParams>,
    /// The worn prop is drawn with the mesh of its `PlaceableDefs.json` entry, scaled by `propScale`.
    #[serde(default, rename = "usePlaceableMesh")]
    pub use_placeable_mesh: bool,
}

/// The fields of a `PlaceableDefs.json` entry a worn prop needs.
#[derive(Clone, Debug, Deserialize)]
struct RawPlaceableDef {
    #[serde(default)]
    outfit_name: String,
    #[serde(default)]
    mesh: String,
    #[serde(default, rename = "diffuse1Tex")]
    diffuse1_tex: String,
    #[serde(default, rename = "diffuse2Tex")]
    diffuse2_tex: String,
    #[serde(default, rename = "attribTex")]
    attrib_tex: Option<String>,
}

/// Props flagged `usePlaceableMesh` list a placeholder sack as their mesh. Swap in the mesh and
/// color ramp of the matching placeable, which is what Sky draws on the back.
fn apply_placeable_meshes(raw_outfits: &mut [RawOutfitDef], placeables_path: &Path) {
    let Ok(text) = std::fs::read_to_string(placeables_path) else {
        return;
    };
    let Ok(defs) = serde_json::from_str::<Vec<RawPlaceableDef>>(&text) else {
        return;
    };
    let by_outfit: HashMap<&str, &RawPlaceableDef> = defs
        .iter()
        .filter(|d| !d.outfit_name.is_empty() && !d.mesh.is_empty())
        .map(|d| (d.outfit_name.as_str(), d))
        .collect();
    for raw in raw_outfits.iter_mut() {
        if !raw.use_placeable_mesh || raw.kind != "prop" {
            continue;
        }
        let Some(def) = by_outfit.get(raw.name.as_str()) else {
            continue;
        };
        raw.mesh = def.mesh.clone();
        let ramp = &def.diffuse2_tex;
        raw.diffuse_tex = if ramp.is_empty() || ramp == "White" || ramp == "None" {
            def.diffuse1_tex.clone()
        } else {
            ramp.clone()
        };
        raw.attrib_tex = def.attrib_tex.clone().unwrap_or_else(|| "None".to_string());
        raw.mask_tex = "None".to_string();
    }
}

impl RawOutfitDef {
    /// Returns true if a prop is actually worn/mounted on the avatar's back.
    /// Held-only brushes, NPC hand props, Moonlight murals, and the Snowman spell
    /// omit `propOffset` (or `isSkyKid`) and do not attach to the back.
    pub fn shows_on_back(&self) -> bool {
        if self.kind != "prop" {
            return true;
        }
        if self.mesh.is_empty() || self.mesh == "None" || self.mesh == "Outfit_None" {
            return false;
        }
        self.is_sky_kid && self.prop_offset.is_some()
    }

    /// Umbrellas ride the back folded: their put-back sequence holds the prop's closed pose.
    pub fn stays_closed_on_back(&self) -> bool {
        self.put_back_prop_anim_seq
            .as_deref()
            .is_some_and(|s| s.contains("StayClosed"))
    }

    pub fn scroll_speed(&self) -> f32 {
        let Some(floats) = self
            .shader_params
            .as_ref()
            .and_then(|v| v.get("floats"))
            .and_then(|v| v.as_array())
        else {
            return 0.0;
        };
        for item in floats {
            if item.get("shader_param_name").and_then(|v| v.as_str()) == Some("u_scrollSpeed")
                && let Some(val) = item.get("value").and_then(|v| v.as_f64()) {
                    return val as f32;
                }
        }
        0.0
    }

    pub fn wing_star_tint_rgb(&self) -> [f32; 3] {
        if let Some(arr) = &self.wing_star_colors
            && let Some(hsv) = arr
                .first()
                .and_then(|v| v.get("highEnergy"))
                .and_then(|v| v.as_array())
                .filter(|a| a.len() >= 3)
            {
                let h = hsv[0].as_f64().unwrap_or(45.0) as f32;
                let s = hsv[1].as_f64().unwrap_or(50.0) as f32;
                let v = hsv[2].as_f64().unwrap_or(95.0) as f32;
                return hsv_deg_pct_to_rgb(h, s, v);
            }
        [1.0, 0.90, 0.56]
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
    /// which matches the first frame of their clip.
    pub fn folded_frame(&self) -> u32 {
        self.prop_clip.and_then(|m| m.closed_hold).unwrap_or(0)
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
#[allow(dead_code)]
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
        let res_dir = game_root.join("data/assets/initial/Data/Resources");
        let outfits_path = res_dir.join("OutfitDefs.json");
        let outfits_json = std::fs::read_to_string(&outfits_path)
            .with_context(|| format!("failed to read {}", outfits_path.display()))?;
        let mut raw_outfits: Vec<RawOutfitDef> = serde_json::from_str(&outfits_json)
            .with_context(|| format!("failed to parse {}", outfits_path.display()))?;
        apply_placeable_meshes(&mut raw_outfits, &res_dir.join("PlaceableDefs.json"));

        let dye_path = res_dir.join("DyeColorDefs.json");
        let dye_colors: Vec<DyeColorDef> = if dye_path.exists() {
            let s = std::fs::read_to_string(&dye_path)?;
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
        index_asset_files(&game_root.join("data/assets"), &mut mesh_files, &mut image_files);

        let prop_clip_marks = crate::kid::anim::find_animation_list(&game_root.join("data/assets"))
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
            let raw_mesh = raw.mesh.clone();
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
                prop_clip: prop_clip_marks.get(&raw_mesh).copied(),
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
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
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

fn strip_mesh_suffixes(mut stem: &str) -> &str {
    const SUFFIXES: &[&str] = &[
        "_CopyFrameDelay",
        "_StripNorm",
        "_StripUv13",
        "_StripUv3",
        "_ZipUvs",
        "_ZipPos",
        "_CompOcc",
        "_StripAnim",
    ];
    loop {
        let mut changed = false;
        for s in SUFFIXES {
            if let Some(rest) = stem.strip_suffix(s) {
                stem = rest;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    stem
}

fn parse_lua_resource_sources(path: &Path, kind: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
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
    let Ok(text) = std::fs::read_to_string(path) else {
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

/// Maps a real animation clip to the expression icon the game uses for it.
#[derive(Clone, Debug)]
pub struct EmoteIconIndex {
    /// Longest token first. Token must begin a word in the clip name.
    keys: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct RawCollectible {
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    params: String,
    #[serde(default, rename = "type")]
    kind: String,
}

impl EmoteIconIndex {
    fn load(path: &Path, regions: &HashMap<String, IconRegion>) -> Self {
        let mut map: HashMap<String, String> = HashMap::new();
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self { keys: Vec::new() };
        };
        let Ok(rows) = serde_json::from_str::<Vec<RawCollectible>>(&text) else {
            return Self { keys: Vec::new() };
        };
        for row in rows {
            if row.kind == "attitude" || row.icon.is_empty() {
                continue;
            }
            let Some(region) = resolve_icon_region(&row.icon, regions) else {
                continue;
            };
            for key in [alnum_lower(&row.name), strip_emote_suffix(&alnum_lower(&row.params))] {
                if key.len() >= 3 && !key.chars().all(|c| c.is_ascii_digit()) {
                    map.entry(key).or_insert_with(|| region.clone());
                }
            }
        }
        let mut keys: Vec<(String, String)> = map.into_iter().collect();
        keys.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
        Self { keys }
    }

    /// Stance and friend-action clips use their real icons. Unmatched clips return none
    /// instead of a substring guess (that turned stands into handstands and sits into confetti).
    pub fn resolve(&self, anim_name: &str, display_name: &str) -> Option<String> {
        if let Some(icon) = stance_or_sit_icon(anim_name) {
            return Some(icon.to_string());
        }
        let clip = alnum_lower(anim_name);
        if let Some(icon) = self.match_keys(&clip) {
            return Some(icon);
        }
        let display = alnum_lower(display_name);
        if display != clip {
            self.match_keys(&display)
        } else {
            None
        }
    }

    fn match_keys(&self, hay: &str) -> Option<String> {
        if let Some(icon) = self.find_key(hay) {
            return Some(icon);
        }
        if let Some(rest) = hay.strip_prefix("offer")
            && rest.len() >= 3 {
                return self.find_key(rest);
            }
        None
    }

    fn find_key(&self, hay: &str) -> Option<String> {
        self.keys
            .iter()
            .find(|(key, _)| key_at_token_start(hay, key))
            .map(|(_, icon)| icon.clone())
    }
}

fn resolve_icon_region(icon: &str, regions: &HashMap<String, IconRegion>) -> Option<String> {
    if regions.contains_key(icon) {
        return Some(icon.to_string());
    }
    let stem = icon.strip_suffix("Anim")?;
    let frame = format!("{stem}0");
    regions.contains_key(&frame).then_some(frame)
}

fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn strip_emote_suffix(s: &str) -> String {
    s.strip_suffix("emote").filter(|rest| rest.len() >= 3).unwrap_or(s).to_string()
}

fn key_at_token_start(hay: &str, key: &str) -> bool {
    if key.len() < 3 || hay.len() < key.len() {
        return false;
    }
    let bytes = hay.as_bytes();
    let mut start = 0;
    while let Some(rel) = hay[start..].find(key) {
        let i = start + rel;
        let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if before_ok {
            return true;
        }
        start = i + 1;
    }
    false
}

/// Standing attitudes use `UiEmoteStance*`. Neutral sit / kneel / lie use the three sit frames.
fn stance_or_sit_icon(anim_name: &str) -> Option<&'static str> {
    let n = anim_name.to_ascii_lowercase();
    let pose = n.contains("idlestand")
        || n.contains("idlesit")
        || n.contains("idlesquat")
        || n.contains("idlesleep")
        || n.starts_with("sleep")
        || n == "idle";
    if pose {
        let attitude = if n.contains("handsout") {
            Some("UiEmoteStanceWide")
        } else if n.contains("tough") {
            Some("UiEmoteStanceHero")
        } else if n.contains("sneak") {
            Some("UiEmoteStanceSneak")
        } else if n.contains("proud") {
            Some("UiEmoteStanceCrossArm")
        } else if n.contains("solemn") {
            Some("UiEmoteStanceSolemn")
        } else if n.contains("sass") {
            Some("UiEmoteStanceSassy")
        } else if n.contains("lazy") {
            Some("UiEmoteStanceLazyCool")
        } else if n.contains("wise") || n.contains("think") {
            Some("UiEmoteStanceWise")
        } else if n.contains("timid") || n.contains("nervous") {
            Some("UiEmoteStanceTimid")
        } else if n.contains("nerdy") {
            Some("UiEmoteStanceNerdy")
        } else if n.contains("injur") {
            Some("UiEmoteStanceInjured")
        } else if n.contains("sad") || n.contains("weak") {
            Some("UiEmoteStanceSad")
        } else if n.contains("guard") {
            Some("UiEmoteStanceGuard")
        } else if n.contains("idlestand") || n == "idle" {
            Some("UiEmoteStanceDefault")
        } else {
            None
        };
        if let Some(icon) = attitude {
            return Some(icon);
        }
    }
    if n.contains("idlesleep") || n.starts_with("sleep") {
        return Some("UiEmoteSit2");
    }
    if n.contains("idlesquat") || n.contains("kneel") {
        return Some("UiEmoteSit0");
    }
    if n.contains("idlesit") || n == "sit" || n.starts_with("sit") || n.starts_with("gosit") {
        return Some("UiEmoteSit1");
    }
    None
}

fn extract_nth_quoted_after(s: &str, marker: &str, skip: usize) -> Option<String> {
    let idx = s.find(marker)? + marker.len();
    let mut rest = &s[idx..];
    for i in 0..=skip {
        let q1 = rest.find('"')? + 1;
        let q2 = rest[q1..].find('"')?;
        let val = &rest[q1..q1 + q2];
        if i == skip {
            return Some(val.to_string());
        }
        rest = &rest[q1 + q2 + 1..];
    }
    None
}

fn extract_field_quoted(s: &str, field: &str) -> Option<String> {
    let idx = s.find(field)?;
    let rest = &s[idx + field.len()..];
    let eq = rest.find('=')?;
    let after_eq = &rest[eq + 1..];
    let q1 = after_eq.find('"')? + 1;
    let q2 = after_eq[q1..].find('"')?;
    Some(after_eq[q1..q1 + q2].to_string())
}

/// Season names for when the game's string tables cannot be read;
/// `world::strings::Strings::season_name` is the first choice.
pub fn humanize_season(s: &str) -> String {
    if s.is_empty() {
        return "Base / Realm".to_string();
    }
    match s {
        "season_01" => "Season 1".into(),
        "season_02" => "Gratitude".into(),
        "season_03" => "Lightseekers".into(),
        "season_04" => "Belonging".into(),
        "season_05" => "Rhythm".into(),
        "season_06" => "Enchantment".into(),
        "season_07" => "Sanctuary".into(),
        "season_08" => "Prophecy".into(),
        "season_09" => "Dreams".into(),
        "season_10" => "Assembly".into(),
        "season_11" => "The Little Prince".into(),
        "season_12" => "Flight".into(),
        "season_13" => "Abyss".into(),
        "season_14" => "Performance".into(),
        "season_15" => "Shattering".into(),
        "season_16" => "Aurora".into(),
        "season_17" => "Remembrance".into(),
        "season_18" => "Passage".into(),
        "season_19" => "Moments".into(),
        "season_20" => "Revival".into(),
        "season_21" => "Nine-Colored Deer".into(),
        "season_22" => "Nesting".into(),
        "season_23" => "Duets".into(),
        "season_24" => "Moomin".into(),
        "season_25" => "Radiance".into(),
        "season_26" => "Blue Bird".into(),
        "season_27" => "Two Embers".into(),
        "season_28" => "Migration".into(),
        "season_29" => "Season 29".into(),
        "season_30" => "Season 30".into(),
        "season_31" => "Season 31".into(),
        "season_32" => "Season 32".into(),
        other => {
            if let Some((ev, yr)) = other.split_once('_') {
                let ev_name = match ev {
                    "bloom" => "Days of Bloom",
                    "feast" => "Days of Feast",
                    "fortune" => "Days of Fortune",
                    "mischief" => "Days of Mischief",
                    "love" => "Days of Love",
                    "nature" => "Days of Nature",
                    "sunlight" => "Days of Sunlight",
                    "moonlight" => "Days of Moonlight",
                    "anniv" => "Anniversary",
                    "color" => "Days of Color",
                    "rainbow" => "Days of Rainbow",
                    "style" => "Days of Style",
                    "music" => "Days of Music",
                    "summer" => "Days of Summer",
                    "treasure" => "Days of Treasure",
                    "camping" => "Days of Camping",
                    "ivory" => "Ivory",
                    "sanrio" => "Cinnamoroll",
                    "tot" => "Tournament of Triumph",
                    _ => ev,
                };
                if yr.is_empty() {
                    ev_name.to_string()
                } else {
                    format!("{ev_name} '{yr}")
                }
            } else {
                other.to_string()
            }
        }
    }
}

/// Sort key placing Base / Realm first, then chronological Sky Seasons, then Days/Events.
pub fn season_sort_key(raw_season: &str, label: &str) -> (u8, u32, String) {
    if raw_season.is_empty() {
        return (0, 0, label.to_string());
    }
    if let Some(num_str) = raw_season.strip_prefix("season_")
        && let Ok(n) = num_str.parse::<u32>() {
            return (1, n, label.to_string());
        }
    (2, 0, label.to_ascii_lowercase())
}

fn humanize_outfit_name(raw_name: &str, slot: OutfitSlot) -> String {
    let mut s = raw_name
        .strip_prefix("CharSkyKid_")
        .unwrap_or(raw_name);
    let slot_prefixes = [
        "Body_", "Wing_", "Hair_", "Hat_", "Mask_", "Face_", "Horn_", "Neck_", "Feet_", "Prop_",
    ];
    for p in slot_prefixes {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest;
            break;
        }
    }
    if s == "None" {
        return format!("None ({})", slot.label());
    }
    // Strip leading APxx season tag if present
    if let Some(rest) = s.strip_prefix("AP")
        && rest.len() > 2 && rest.as_bytes()[0].is_ascii_digit() && rest.as_bytes()[1].is_ascii_digit() {
            s = &rest[2..];
        }
    s = s.trim_start_matches('_');

    // Insert spaces at CamelCase / underscore boundaries
    let mut out = String::with_capacity(s.len() + 8);
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if (prev.is_lowercase() || (prev.is_uppercase() && next_lower) || prev.is_ascii_digit())
                && !out.ends_with(' ') {
                    out.push(' ');
                }
        }
        out.push(c);
    }
    out.trim().to_string()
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

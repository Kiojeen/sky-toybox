//! `OutfitDefs.json` as the game writes it.

use super::*;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum ScaleSpec {
    Uniform(f32),
    Vec3([f32; 3]),
}

impl ScaleSpec {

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

/// One entry of an outfit's `abilities`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RawAbility {
    pub event: String,
    /// The family of an instrument (`melody`, `wind`, `drums`, `bass`), or a buff or a pair of shades.
    #[serde(rename = "type")]
    pub kind: String,
    /// The prop the menu belongs to: `Umbrella`, `PhotographyCamera`...
    pub prop_event: String,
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
    /// Clip of the kid taking the prop out, e.g. `HarpTakeOut`.
    #[serde(default, rename = "takeOutAnimSeq")]
    pub take_out_anim_seq: Option<String>,
    /// Clip of the kid putting the prop away.
    #[serde(default, rename = "putBackAnimSeq")]
    pub put_back_anim_seq: Option<String>,
    /// Clip the kid loops while using the prop quickly: playing, shooting, waving it.
    #[serde(default, rename = "fastPlayAnimSeq")]
    pub fast_play_anim_seq: Option<String>,
    /// What the prop lets the player do: play it, fire it, open a menu.
    #[serde(default)]
    pub abilities: Vec<RawAbility>,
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
pub(super) fn apply_placeable_meshes(raw_outfits: &mut [RawOutfitDef], placeables_path: &Path) {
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

    /// The emblem on the back of a cape. Every cape has levels, and one that names no emblem of its
    /// own has the plain diamond.
    pub fn cape_star(&self) -> &str {
        self.wing_star.as_deref().filter(|n| !n.is_empty() && *n != "None").unwrap_or("Diamond")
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

#[cfg(test)]
mod cape_star_tests {
    use super::*;

    fn cape(star: &str) -> RawOutfitDef {
        serde_json::from_str(&format!(r#"{{"name":"X"{star}}}"#)).unwrap()
    }

    /// Every cape has levels: one that names no emblem has the plain diamond.
    #[test]
    fn a_cape_without_an_emblem_has_the_plain_diamond() {
        assert_eq!(cape("").cape_star(), "Diamond");
        assert_eq!(cape(r#","wingStar":"None""#).cape_star(), "Diamond");
        assert_eq!(cape(r#","wingStar":"""#).cape_star(), "Diamond");
        assert_eq!(cape(r#","wingStar":"Bat""#).cape_star(), "Bat");
    }
}

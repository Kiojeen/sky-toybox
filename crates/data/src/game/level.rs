//! A Sky level as the viewer needs it: placed objects with their real shader
//! and textures, terrain materials, water, spawn points and the environment.

use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::collections::HashMap;

use super::env::{EnvZone, Environment};
use super::events::{self, LevelEvent, Made};
use super::install::LevelInfo;
use super::plants::PlantPatch;
use super::shaders::{Defines, ShaderDefs};
use super::tgcl::{self, FieldsExt, Object, Value};
use super::timeline::{self, Timeline};
use crate::world::tgcl_scan::{Scan, Val};

/// The made-up mesh of a portal: a square about its middle, one unit across, in the plane its
/// `transform` stands it in. Such a mesh has no file.
pub const PORTAL_CARD: &str = "<portal>";

/// The picture the game keeps of the first nine worlds, three by three, for the portals to show.
const PORTAL_PICTURES: &str = "Portal";

/// How a placed object is drawn, derived from the game's shader name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShaderFamily {
    /// `Mesh`, `MeshSh`, `MeshSl`, ... — the standard lit surface.
    Lit,
    /// Alpha-tested foliage and cut-outs.
    Cutout,
    /// Alpha-blended lit surfaces (glass, cloth, fog cards).
    Translucent,
    /// Unlit or emissive cards, drawn additively.
    Glow,
    /// Unlit opaque.
    Unlit,
    /// Spirit memory props: ghostly, additive.
    Spirit,
    /// Volumes, portals and helpers that are not visible surfaces.
    Hidden,
}

impl ShaderFamily {
    pub fn from_shader(name: &str) -> Self {
        let n = name;
        const HIDDEN: &[&str] = &["FogVolume", "TerrainDepth", "Portal", "Debug", "RepulsionField", "Occluder", "Invisible"];
        // `NoShadows` props are ordinary ones that cast none.
        let shadow = n.contains("Shadow") && !n.contains("NoShadow");
        if shadow || HIDDEN.iter().any(|h| n.contains(h)) {
            Self::Hidden
        } else if n.starts_with("Spirit") {
            Self::Spirit
        } else if n.contains("AlphaTest") || n.contains("Foliage") || n.ends_with("Sdf") || n.contains("Dither") {
            Self::Cutout
        } else if n == "Anni4Light" || n.starts_with("Unlit") && (n.contains("Alpha") || n.contains("Point")) {
            // `Anni4Light`: the beams of stage lights, lamps and windows.
            Self::Glow
        } else if n.starts_with("Unlit") {
            Self::Unlit
        } else if n.contains("Alpha")
            || n.starts_with("Cham")
            || n.starts_with("Spirit")
            || n.starts_with("Aurora")
            || n.contains("Glass")
            || n.starts_with("SkyboxCloud")
        {
            Self::Translucent
        } else {
            Self::Lit
        }
    }
}

/// What the game works out in a shader of its own instead of painting a surface. A level's files
/// never say this; it is for things seen in the running game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Special {
    /// Skin, hair and clothes, with their dyes.
    Kid(Dyes),
    /// The column of light over a place to go to.
    Beam,
    /// A flame's outer and inner colour.
    Flame { outer: Vec3, inner: Vec3 },
    /// The ring of light around a candle.
    Aura,
    /// A window to another place: how bright it is, its edge, and where on its picture it looks
    /// (left, top and size, as fractions, then the card's width over its height; a size of 0 is
    /// the whole picture, as the game's own portal meshes show it).
    Portal { glow: f32, edge: f32, tile: [f32; 4] },
    /// The light a star or a flying kid leaves behind.
    Trail,
    Ember,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dyes {
    /// Colour, and how much of it.
    pub first: Vec4,
    pub second: Vec4,
    /// Added where each dye goes.
    pub shine: Vec2,
    /// 1 is grey.
    pub grey: f32,
    pub emission: f32,
    /// Where the light in the chest is, and how strong.
    pub heart: Vec4,
    /// Its attribute texture is there.
    pub attributes: bool,
}

/// How a colour goes onto the picture. `Ready` ones have their opacity in them already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Over,
    ReadyOver,
    Add,
    ReadyAdd,
}

#[derive(Clone, Debug, Default)]
pub struct MaterialParams {
    pub special: Option<Special>,
    /// As the game blends it, where that is known.
    pub blend: Option<Blend>,
    pub diffuse1: Option<String>,
    pub diffuse2: Option<String>,
    /// `u_normTex`: the game's `...Sh` maps (normal xy, sun occlusion z, roughness w).
    pub normal: Option<String>,
    /// `u_lightTex`: x = ambient occlusion, y = sun shadow.
    pub light: Option<String>,
    pub diffuse1_scale: f32,
    pub normal_scale: f32,
    pub diffuse2_offset: Vec2,
    /// `u_color` / `u_tintColor` when the shader has one.
    pub color: Option<Vec4>,
    /// `u_diffuseColor` (`DarkStone`, the alpha card shaders).
    pub diffuse_color: Option<Vec4>,
    /// `u_uvScroll`: UV units per second the texture moves (cloud and fog cards).
    pub uv_scroll: Vec2,
    /// `u_alphaFade`: alpha is multiplied by `1 - alpha_fade`.
    pub alpha_fade: f32,
    /// `u_uvScale` and `u_uvOffset` of the see-through shaders; the scale is added to 1.
    pub uv_scale: Vec2,
    pub uv_offset: Vec2,
    /// Offset and scroll of the second texture, whose alpha the `...Dual` shaders multiply in.
    pub uv_offset2: Vec2,
    pub uv_scroll2: Vec2,
    /// `u_scatter`: how much a surface thins where it is seen edge-on (1), or face-on (-1).
    pub scatter: f32,
    /// `u_alphaSoftness`: metres, less one, over which the surface fades where it meets the
    /// solid things behind it. `None` for shaders that cut straight through them.
    pub softness: Option<f32>,
    /// `u_fadingStartEnd`: distances from the camera in metres, clear to full.
    pub fading: Option<Vec2>,
    /// `u_selfLit`: how far down from white it glows, how strongly, and a further boost.
    pub self_lit: Vec3,
    /// `v_UVSoft`: a beam's alpha is multiplied by `(1 - v)` to this power, along its length.
    pub beam_fade: Option<f32>,
    /// `u_lumGlowAdapt`: how much a self-lit glow grows with the brightness the eye is used to.
    pub glow_adapt: f32,
    /// `u_glowIntensity`: the glow is multiplied by it; 0 means 1.
    pub glow_intensity: f32,
    /// `u_overrideGlowColor`: the colour of the glow of the vertices marked as glowing, instead
    /// of the surface's own.
    pub glow_colour: Vec3,
    /// What the game's shader of this name is compiled to do (`ShaderDefs.lua`); `None` when
    /// that is not known, and the renderer goes by the name.
    pub defines: Option<Defines>,
    /// `u_chamTex`: the picture a `DAZZLECHAM` surface turns into, read at the first coordinates.
    pub cham_tex: Option<String>,
    /// `u_noise`: what frays the edge of the turn, read at the fourth coordinates.
    pub noise: Option<String>,
    /// `u_chamColor`, `u_chamAmountGain`: the colour of the band where the surface turns, and how
    /// much brighter (times `1 + 7 gain`).
    pub cham_colour: Vec3,
    pub cham_gain: f32,
    /// `u_chamAmount`: how far it has turned; the fourth coordinates' `v` from 0.1 to 0.9 say
    /// where it gets to first.
    pub cham_amount: f32,
    /// `u_chamTexIntensity`: the picture is multiplied by `1 +` this.
    pub cham_tex_intensity: f32,
}

#[derive(Clone, Debug)]
pub struct PlacedObject {
    pub guid: u32,
    pub mesh: String,
    pub shader: String,
    pub family: ShaderFamily,
    pub transform: Mat4,
    pub params: MaterialParams,
    /// Visible when the level starts. Disabled objects belong to seasonal or
    /// scripted content that the game switches on later.
    pub enabled: bool,
    pub is_cloud: bool,
    /// Set for a `Beamo` drawn with a terrain material (the game's
    /// `RockFaceShMesh` / `SandShMesh` / `GrassShMesh` ... shaders): the
    /// terrain material id whose triplanar shading applies.
    pub terrain_material: Option<u8>,
    /// Placed by a `Beamo` / `BeamoDecal` (baked static scenery) rather than a
    /// `LevelMesh`.
    pub beamo: bool,
}

#[derive(Clone, Debug)]
pub struct TerrainMaterial {
    pub base_color: Vec3,
}

#[derive(Clone, Debug)]
pub struct Water {
    /// Volume transform. As in Sky.exe's ocean system the volume is the unit
    /// box [-0.5, 0.5]^3 under this transform and the surface is its top face.
    pub transform: Mat4,
    /// Dark "ooze" water (`kWaterType_ooze`, drawn with `OceanDarkMesh`)
    /// rather than clean water (`OceanMesh`).
    pub ooze: bool,
}

#[derive(Clone, Debug)]
pub struct SpawnPoint {
    pub name: String,
    pub position: Vec3,
}

/// What the loader left out of a level, by why. Most is on purpose (colliders and transforms are
/// no pictures); a `without_material` mesh is one the file places but this reader cannot dress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// `LevelMesh` with no mesh name.
    pub unnamed: usize,
    /// `LevelMesh` that only stands in for a collision shape.
    pub collider: usize,
    /// `LevelMesh` the game does not draw (`render` is off).
    pub not_drawn: usize,
    /// `LevelMesh` that only carries a transform for other things.
    pub transform_only: usize,
    /// Any mesh object with no usable transform, or a `Beamo` / `CloudCard` with no mesh name.
    pub unplaceable: usize,
    /// `Beamo` whose material is not in the file.
    pub without_material: usize,
}

impl Skipped {
    pub fn total(&self) -> usize {
        self.unnamed + self.collider + self.not_drawn + self.transform_only + self.unplaceable + self.without_material
    }
}

pub struct Level {
    pub info: LevelInfo,
    pub objects: Vec<PlacedObject>,
    /// What [`Self::from_objects`] did not place.
    pub skipped: Skipped,
    pub terrain_materials: HashMap<u8, TerrainMaterial>,
    pub waters: Vec<Water>,
    /// Where grass blades and flowers grow.
    pub plants: Vec<PlantPatch>,
    pub spawns: Vec<SpawnPoint>,
    pub env: Environment,
    /// Every `EnvNode`: environments that apply inside boxes in the level.
    pub env_zones: Vec<EnvZone>,
    /// Distinct zone environments, named for picking one by hand.
    pub env_presets: Vec<(String, Environment)>,
    /// The level starts with the open ocean on (an auto-started
    /// `SetOceanRender`). The ocean is a 10 km square at height 0 around the
    /// world origin.
    pub ocean: bool,
    /// The level's default water is ooze: `waterType` 0 ("use level default")
    /// and the open ocean draw dark. The Golden Wasteland's levels mark their
    /// clear pools as `kWaterType_water`, so ooze is their default.
    pub ooze_default: bool,
    /// Scheduled events that change which objects are present, by name.
    pub events: Vec<LevelEvent>,
    /// Cut scenes and the other timelines, in file order.
    pub timelines: Vec<Timeline>,
    /// The spirits and other characters the timelines move.
    pub characters: Vec<timeline::Character>,
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.filter(|s| !s.is_empty() && *s != "None").map(str::to_string)
}

fn read_params(arr: &[tgcl::Fields]) -> MaterialParams {
    let mut p = MaterialParams {
        diffuse1_scale: 1.0,
        normal_scale: 1.0,
        ..Default::default()
    };
    for param in arr {
        let Some(name) = param.str("uniformName").or_else(|| param.str("name")) else {
            continue;
        };
        let tex = non_empty(param.str("texValue").or_else(|| param.str("tex")));
        let vec = param.vec4("vecValue").or_else(|| param.vec4("vec"));
        match name {
            "u_diffuse1Tex" | "u_texture" | "u_diffuseTex" if p.diffuse1.is_none() => p.diffuse1 = tex,
            "u_diffuse2Tex" | "u_texture2" => p.diffuse2 = tex,
            "u_normTex" | "u_normal" if p.normal.is_none() => p.normal = tex,
            "u_lightTex" => p.light = tex,
            "u_diffuse1TexScale" => {
                p.diffuse1_scale = vec.map(|v| v.x).filter(|v| *v > 1e-4).unwrap_or(1.0);
            }
            "u_normTexScale" => {
                p.normal_scale = vec.map(|v| v.x).filter(|v| *v > 1e-4).unwrap_or(1.0);
            }
            "u_diffuse2TexOffset" => p.diffuse2_offset = vec.map(|v| v.truncate().truncate()).unwrap_or_default(),
            "u_color" | "u_tintColor" | "u_colorTint" => p.color = vec,
            "u_diffuseColor" => p.diffuse_color = vec,
            "u_uvScroll" => p.uv_scroll = vec.map(|v| v.truncate().truncate()).unwrap_or_default(),
            "u_uvScale" => p.uv_scale = vec.map(|v| v.truncate().truncate()).unwrap_or_default(),
            "u_uvOffset" => p.uv_offset = vec.map(|v| v.truncate().truncate()).unwrap_or_default(),
            "u_uvOffset2" => p.uv_offset2 = vec.map(|v| v.truncate().truncate()).unwrap_or_default(),
            "u_uvScroll2" => p.uv_scroll2 = vec.map(|v| v.truncate().truncate()).unwrap_or_default(),
            "u_scatter" => p.scatter = vec.map(|v| v.x).unwrap_or(0.0).clamp(-1.0, 1.0),
            "u_alphaSoftness" => p.softness = vec.map(|v| v.x.max(0.0)),
            "u_fadingStartEnd" => p.fading = vec.map(|v| v.truncate().truncate()),
            "u_selfLit" => p.self_lit = vec.map(|v| v.truncate().max(Vec3::ZERO)).unwrap_or_default(),
            "v_UVSoft" => p.beam_fade = vec.map(|v| v.x.max(0.0)),
            "u_alphaFade" => p.alpha_fade = vec.map(|v| v.x).unwrap_or(0.0).clamp(0.0, 1.0),
            "u_lumGlowAdapt" => p.glow_adapt = vec.map(|v| v.x.max(0.0)).unwrap_or(0.0),
            "u_glowIntensity" => p.glow_intensity = vec.map(|v| v.x).unwrap_or(0.0),
            "u_overrideGlowColor" => p.glow_colour = vec.map(|v| v.truncate().max(Vec3::ZERO)).unwrap_or_default(),
            "u_chamTex" => p.cham_tex = tex,
            "u_noise" => p.noise = tex,
            "u_chamColor" => p.cham_colour = vec.map(|v| v.truncate().max(Vec3::ZERO)).unwrap_or_default(),
            "u_chamAmountGain" => p.cham_gain = vec.map(|v| v.x).unwrap_or(0.0),
            "u_chamAmount" => p.cham_amount = vec.map(|v| v.x).unwrap_or(0.0),
            "u_chamTexIntensity" => p.cham_tex_intensity = vec.map(|v| v.x).unwrap_or(0.0),
            _ => {}
        }
    }
    p
}

/// Classes [`Level::from_objects`] looks at, with [`timeline::CLASSES`].
const CLASSES: [&str; 22] = [
    "LevelMesh", "Beamo", "BeamoDecal", "CloudCard", "LevelMaterial", "Water", "SetOceanRender", "SetEnvDefault", "EnvNode", "FlowerPatch",
    "AvatarSetPos", "Marker", "Clump", "ScheduledEvent", "Enable", "Delay", "IfEnabled", "SetMeshShaderParam", "SetFlame",
    "Flame", "CandleObject", "Portal",
];

/// The fields read from every other object: timelines point cameras and characters at all sorts.
const PLACE_FIELDS: [&str; 4] = ["pos", "quat", "scale", "transform"];

/// The fields read from the two classes that fill most of a level; of the others all are kept.
fn wanted_field(class: &str, name: &str) -> bool {
    match class {
        "LevelMesh" => matches!(
            name,
            "resourceName" | "isInvisibleColliderOnly" | "render" | "isTransformOnly" | "transform" | "shaderName" | "bstGuid"
                | "shaderParams" | "enabled" | "isCloud"
        ),
        "Beamo" | "BeamoDecal" => matches!(name, "meshName" | "transform" | "materialBstGuid" | "bstGuid"),
        _ => true,
    }
}

/// The level's objects as [`tgcl::parse`] gives them, with the fields of everything a [`Level`] has
/// no use for left empty: decoding and freeing all of it takes longer than the rest of the file.
/// Classes are kept, as timelines tell what they switch on by its class.
fn read_objects(data: &[u8]) -> Result<Vec<Object>> {
    let scan = Scan::new(data, |_| true)?;
    let mut out = Vec::with_capacity(scan.records.len());
    for r in &scan.records {
        out.resize_with(r.index as usize, || Object { class: String::new(), fields: HashMap::new() });
        let mut fields = tgcl::Fields::new();
        let all = CLASSES.contains(&r.class) || timeline::CLASSES.contains(&r.class);
        scan.each(r, |name, value| {
            if if all { wanted_field(r.class, name) } else { PLACE_FIELDS.contains(&name) } {
                fields.insert(name.to_string(), owned(&scan, value));
            }
            true
        })?;
        out.push(Object { class: r.class.to_string(), fields });
    }
    Ok(out)
}

fn owned(scan: &Scan, value: Val) -> Value {
    match value {
        Val::Raw(b) => Value::Raw(b.to_vec()),
        Val::Str(s) => Value::Str(s.to_string()),
        Val::Ref(r) => Value::Ref(r),
        Val::Refs(b) => Value::Refs(b.as_chunks::<4>().0.iter().map(|r| u32::from_le_bytes(*r)).collect()),
        Val::Nested { .. } => {
            let mut items: Vec<tgcl::Fields> = Vec::new();
            // An array that does not read to its end keeps what came before.
            let _ = scan.each_nested(value, |i, name, v| {
                items.resize_with(items.len().max(i + 1), HashMap::new);
                items[i].insert(name.to_string(), owned(scan, v));
            });
            Value::Array(items)
        }
    }
}

/// The card a portal is drawn on, made to fill its gate. The object's own size is the box the game
/// tests for walking through; the picture is bigger than that where it meets the stones, and the
/// stones in front of the card's edges hide the rest. The card grows to the sides and downwards,
/// which is where the posts and the ground are, and a little upwards under the lintel.
fn portal_fit(t: Mat4) -> Mat4 {
    const WIDER: f32 = 1.4;
    const TALLER: f32 = 1.25;
    // Local units of the card: 1 is its whole height, and its middle is 0.
    const LOWER: f32 = 0.12;
    t * Mat4::from_translation(Vec3::new(0.0, -LOWER, 0.0)) * Mat4::from_scale(Vec3::new(WIDER, TALLER, 1.0))
}

/// Home's arches (`_02a`) are in the file switched off and come once the realm is unlocked; the
/// app shows Home as a full account sees it, so they stand. Under each arch sits a base of rocks
/// (`_02b`, a baked mesh from the first metre above the ground to the arch's feet). Nothing in the
/// level ever switches those, so they are there for every account: an arch is held by them and
/// hangs in the air without.
fn open_gates(placed: &mut [PlacedObject]) {
    for o in placed.iter_mut().filter(|o| o.mesh.starts_with("LevelGates") && o.mesh.ends_with("_02a")) {
        o.enabled = true;
    }
}

impl Level {
    /// Tells every object what its shader does, from the game's list of shaders.
    pub fn apply_shaders(&mut self, defs: &ShaderDefs) {
        for o in &mut self.objects {
            o.params.defines = defs.get(&o.shader).map(|d| d.defines);
        }
    }

    pub fn load(info: &LevelInfo) -> Result<Self> {
        let path = info.dir.join("Objects.level.bin");
        let data = crate::files::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let objects = read_objects(&data).with_context(|| format!("parsing {}", path.display()))?;
        Ok(Self::from_objects(info.clone(), &objects))
    }

    pub fn from_objects(info: LevelInfo, objects: &[Object]) -> Self {
        let mut placed = Vec::new();
        let mut terrain_materials: HashMap<u8, TerrainMaterial> = HashMap::new();
        let mut waters = Vec::new();
        let mut plants = Vec::new();
        let mut env = None;
        let mut env_zones: Vec<EnvZone> = Vec::new();
        let mut spawn_refs = Vec::new();
        let mut ocean = false;
        let ooze_default = info.realm == "Golden Wasteland";
        // `Beamo`s name their material by the `LevelMaterial`'s bstGuid, so
        // they are resolved once every material is known.
        let mut beamos: Vec<(usize, &tgcl::Fields)> = Vec::new();
        let mut made = Made::default();
        let mut skipped = Skipped::default();
        let mut materials_by_guid: HashMap<u32, &tgcl::Fields> = HashMap::new();

        for (node, obj) in objects.iter().enumerate() {
            let f = &obj.fields;
            match obj.class.as_str() {
                "LevelMesh" => {
                    let Some(mesh) = non_empty(f.str("resourceName")) else {
                        skipped.unnamed += 1;
                        continue;
                    };
                    if f.bool("isInvisibleColliderOnly") == Some(true) {
                        skipped.collider += 1;
                        continue;
                    }
                    if f.bool("render") == Some(false) {
                        skipped.not_drawn += 1;
                        continue;
                    }
                    if f.bool("isTransformOnly") == Some(true) {
                        skipped.transform_only += 1;
                        continue;
                    }
                    let Some(transform) = f.mat4("transform") else {
                        skipped.unplaceable += 1;
                        continue;
                    };
                    let shader = f.str("shaderName").unwrap_or("Mesh").to_string();
                    made.objects.insert(node, vec![placed.len()]);
                    placed.push(PlacedObject {
                        guid: f.u32("bstGuid").unwrap_or(0),
                        family: ShaderFamily::from_shader(&shader),
                        shader,
                        mesh,
                        transform,
                        params: read_params(f.array("shaderParams")),
                        enabled: f.bool("enabled").unwrap_or(true),
                        is_cloud: f.bool("isCloud").unwrap_or(false),
                        terrain_material: None,
                        beamo: false,
                    });
                }
                // A window to another world, standing in front of its gate. The game shows a picture
                // of that world in it; its `enabled` is whether it can be walked through, not seen.
                "Portal" => {
                    let Some(transform) = f.mat4("transform") else { continue };
                    let kind = f.u32("portalType").unwrap_or(0);
                    let own = non_empty(f.str("texture")).filter(|t| t != PORTAL_PICTURES);
                    // The portals of other places have pictures of their own that are not here, and one
                    // is far off in the sky.
                    if own.is_some() || !(1..=9).contains(&kind) || transform.x_axis.length() > 50.0 {
                        continue;
                    }
                    let at = (kind - 1) as f32;
                    let transform = portal_fit(transform);
                    let aspect = transform.x_axis.length() / transform.y_axis.length().max(1e-3);
                    // The fields are the game's own dials: how bright the picture is, and how much the
                    // rim shines (a gate that stands behind doors has none).
                    let bright = f.f32("textureBrightness").unwrap_or(1.0).clamp(0.0, 4.0);
                    let rim = f.f32("hightlightIntensity").unwrap_or(1.0).clamp(0.0, 4.0);
                    placed.push(PlacedObject {
                        guid: f.u32("bstGuid").unwrap_or(0),
                        mesh: PORTAL_CARD.to_string(),
                        shader: "Portal".to_string(),
                        family: ShaderFamily::Translucent,
                        transform,
                        params: MaterialParams {
                            special: Some(Special::Portal { glow: 0.45 * bright, edge: 0.4 * rim, tile: [(at % 3.0) / 3.0, (at / 3.0).floor() / 3.0, 1.0 / 3.0, aspect] }),
                            blend: Some(Blend::Over),
                            diffuse1: Some(PORTAL_PICTURES.to_string()),
                            diffuse1_scale: 1.0,
                            normal_scale: 1.0,
                            ..Default::default()
                        },
                        enabled: true,
                        is_cloud: false,
                        terrain_material: None,
                        beamo: false,
                    });
                }
                "Beamo" | "BeamoDecal" => beamos.push((node, f)),
                // Soft cloud cards (CloudCard shader): the engine draws them
                // with `CloudFinTex` as their alpha texture.
                "CloudCard" => {
                    let (Some(mesh), Some(transform)) = (non_empty(f.str("meshName")), f.mat4("transform")) else {
                        skipped.unplaceable += 1;
                        continue;
                    };
                    made.objects.insert(node, vec![placed.len()]);
                    placed.push(PlacedObject {
                        guid: f.u32("bstGuid").unwrap_or(0),
                        mesh,
                        shader: "CloudCard".to_string(),
                        family: ShaderFamily::Translucent,
                        transform,
                        params: MaterialParams {
                            diffuse1: Some("CloudFinTex".to_string()),
                            diffuse1_scale: 1.0,
                            normal_scale: 1.0,
                            ..Default::default()
                        },
                        enabled: f.bool("enabled").unwrap_or(true),
                        is_cloud: true,
                        terrain_material: None,
                        beamo: false,
                    });
                }
                "LevelMaterial" => {
                    if let Some(g) = f.u32("bstGuid") {
                        materials_by_guid.insert(g, f);
                    }
                    let Some(id) = f.u8("material") else {
                        continue;
                    };
                    let custom = f.bool("useCustomShader").unwrap_or(false);
                    // Terrain uses the non-custom entry for its material id.
                    if custom && terrain_materials.contains_key(&id) {
                        continue;
                    }
                    let base = f.vec4("baseColor").map(Vec4::truncate).unwrap_or(Vec3::splat(0.5));
                    let entry = TerrainMaterial {
                        base_color: base,
                    };
                    if !custom || !terrain_materials.contains_key(&id) {
                        terrain_materials.insert(id, entry);
                    }
                }
                "Water" => {
                    let surface = f.bool("renderSurface").unwrap_or(true) && f.bool("enabled").unwrap_or(true);
                    if let Some(transform) = f.mat4("transform").filter(|_| surface) {
                        // kWaterType_useLevelDefualt = 0, _water = 1, _ooze = 2.
                        let ooze = match f.u32("waterType").unwrap_or(0) {
                            1 => false,
                            2 => true,
                            _ => ooze_default,
                        };
                        waters.push(Water { transform, ooze });
                    }
                }
                "FlowerPatch" => plants.extend(PlantPatch::from_fields(f)),
                "SetOceanRender" => {
                    // Event-driven nodes switch the ocean later; the ones that
                    // auto-start set its state when the level opens.
                    if f.bool("autoStart").unwrap_or(false) {
                        ocean = f.bool("render").unwrap_or(false);
                    }
                }
                "SetEnvDefault" => {
                    if env.is_none() {
                        env = Some(Environment::from_fields(f));
                    }
                }
                "EnvNode" => {
                    if let Some(t) = f.mat4("transform") {
                        made.areas.insert(node, env_zones.len());
                        env_zones.push(EnvZone::from_fields(f, t));
                    }
                }
                "AvatarSetPos" => {
                    if let Some(Value::Ref(r)) = f.get("marker") {
                        spawn_refs.push(*r as usize);
                    }
                }
                _ => {}
            }
        }

        // Beamos: static scenery baked with the level. A custom material
        // supplies a mesh shader and its parameters; otherwise the mesh is
        // shaded like terrain of the material's id.
        for (node, f) in beamos {
            let (Some(mesh), Some(transform)) = (non_empty(f.str("meshName")), f.mat4("transform")) else {
                skipped.unplaceable += 1;
                continue;
            };
            let Some(mat) = f.u32("materialBstGuid").and_then(|g| materials_by_guid.get(&g)) else {
                skipped.without_material += 1;
                continue;
            };
            let custom = mat.bool("useCustomShader").unwrap_or(false);
            let (shader, params, terrain_material) = if custom {
                let shader = mat.str("shaderName").unwrap_or("Mesh").to_string();
                (shader, read_params(mat.array("shaderParams")), None)
            } else {
                let id = mat.u8("material").unwrap_or(0);
                let name = match super::terrain::builtin(id).kind {
                    super::terrain::TerrainKind::Sand => "SandShMesh",
                    super::terrain::TerrainKind::Snow => "SnowShMesh",
                    super::terrain::TerrainKind::Grass => "GrassShMesh",
                    super::terrain::TerrainKind::Cloud => "CloudShMesh",
                    super::terrain::TerrainKind::Rock => "RockFaceShMesh",
                };
                (name.to_string(), MaterialParams { diffuse1_scale: 1.0, normal_scale: 1.0, ..Default::default() }, Some(id))
            };
            let family = ShaderFamily::from_shader(&shader);
            made.objects.insert(node, vec![placed.len()]);
            placed.push(PlacedObject {
                guid: f.u32("bstGuid").unwrap_or(0),
                mesh,
                family,
                shader,
                transform,
                params,
                enabled: true,
                is_cloud: false,
                terrain_material,
                beamo: true,
            });
        }

        // Last, so that the objects before them keep the numbers saved scenes know them by.
        for (node, obj) in objects.iter().enumerate().filter(|(_, o)| matches!(o.class.as_str(), "Flame" | "CandleObject")) {
            let things = super::flames::placed(&obj.class, &obj.fields);
            let flame = things.iter().position(|t| t.mesh == super::flames::CARD).map(|i| placed.len() + i);
            if let Some(i) = flame {
                made.flames.insert(node, i);
                if !obj.fields.bool("lit").unwrap_or(obj.class == "Flame") {
                    made.unlit.insert(node);
                }
            }
            made.objects.insert(node, (placed.len()..placed.len() + things.len()).collect());
            placed.extend(things);
        }

        open_gates(&mut placed);
        made.off = made.objects.iter().filter(|(_, o)| o.first().is_some_and(|o| !placed[*o].enabled || placed[*o].params.alpha_fade >= 1.0)).map(|(n, _)| *n).collect();
        let timelines = timeline::read(objects, &made);
        let mut events = events::resolve(objects, &made);
        // Many only confirm what is there anyway.
        let on = |i: &usize| placed[*i].enabled;
        let lit = |i: &usize| env_zones[*i].enabled;
        events.retain(|e| !e.show.iter().all(on) || e.hide.iter().any(on) || !e.light.iter().all(lit) || e.unlight.iter().any(lit));

        let mut spawns: Vec<SpawnPoint> = Vec::new();
        for r in spawn_refs {
            let Some(marker) = objects.get(r).filter(|o| o.class == "Marker") else {
                continue;
            };
            let Some(pos) = marker.fields.vec4("pos").map(Vec4::truncate) else {
                continue;
            };
            if spawns.iter().any(|s| s.position.distance(pos) < 8.0) {
                continue;
            }
            spawns.push(SpawnPoint {
                name: format!("Point {}", spawns.len() + 1),
                position: pos,
            });
        }

        // Distinct zone environments, named by look ("Sunset 2").
        let env = env.unwrap_or_default();
        let mut unique: Vec<Environment> = Vec::new();
        for z in &env_zones {
            if z.env != env && !unique.contains(&z.env) {
                unique.push(z.env.clone());
            }
        }
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let env_presets = unique
            .into_iter()
            .map(|e| {
                let kind = e.describe();
                let n = counts.entry(kind).or_default();
                *n += 1;
                (format!("{kind} {n}"), e)
            })
            .collect();

        Self {
            info,
            objects: placed,
            skipped,
            terrain_materials,
            waters,
            plants,
            spawns,
            env,
            env_zones,
            env_presets,
            ocean,
            ooze_default,
            events,
            timelines,
            characters: timeline::characters(objects),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything in a level as text, hash maps in order.
    fn describe(l: &Level) -> String {
        let mut materials: Vec<_> = l.terrain_materials.iter().collect();
        materials.sort_by_key(|(id, _)| **id);
        let flags = (l.ocean, l.ooze_default);
        format!("{:?} {materials:?} {:?} {:?} {:?} {:?} {:?} {flags:?} {:?} {:?} {:?}", l.objects, l.waters, l.plants, l.spawns, l.env, l.env_zones, l.env_presets, l.events, (&l.timelines, &l.characters))
    }

    #[test]
    fn reading_only_what_is_needed_changes_nothing() {
        let Some(root) = crate::testing::game_root("reading_only_what_is_needed_changes_nothing") else {
            return;
        };
        let install = crate::game::install::GameInstall::open(&root).expect("install opens");
        for info in install.levels.iter().step_by(6) {
            let data = crate::files::read(info.dir.join("Objects.level.bin")).expect("reads");
            let full = Level::from_objects(info.clone(), &tgcl::parse(&data).expect("parses"));
            let quick = Level::load(info).expect("loads");
            let (f, q) = (describe(&full), describe(&quick));
            if f != q {
                let at = f.bytes().zip(q.bytes()).position(|(a, b)| a != b).unwrap_or(0);
                panic!("{}: {} | {}", info.id, &f[at.saturating_sub(300)..(at + 200).min(f.len())], &q[at.saturating_sub(300)..(at + 200).min(q.len())]);
            }
        }
    }

    #[test]
    fn shader_families() {
        assert_eq!(ShaderFamily::from_shader("MeshSh"), ShaderFamily::Lit);
        assert_eq!(ShaderFamily::from_shader("MeshFoliageAlphaTest"), ShaderFamily::Cutout);
        assert_eq!(ShaderFamily::from_shader("MeshShAlphaSdf"), ShaderFamily::Cutout);
        assert_eq!(ShaderFamily::from_shader("UnlitAlphaColorSoft"), ShaderFamily::Glow);
        assert_eq!(ShaderFamily::from_shader("LitAlpha"), ShaderFamily::Translucent);
        assert_eq!(ShaderFamily::from_shader("Unlit"), ShaderFamily::Unlit);
        assert_eq!(ShaderFamily::from_shader("FogVolume"), ShaderFamily::Hidden);
        assert_eq!(ShaderFamily::from_shader("SpiritProps"), ShaderFamily::Spirit);
        assert_eq!(ShaderFamily::from_shader("Anni4Light"), ShaderFamily::Glow);
        assert_eq!(ShaderFamily::from_shader("MeshSlNoShadowsFlag"), ShaderFamily::Lit);
        assert_eq!(ShaderFamily::from_shader("MeshAlphaOpaqueShadows"), ShaderFamily::Hidden);
    }

    fn home() -> Option<Level> {
        let root = crate::testing::game_root("home")?;
        let install = crate::game::install::GameInstall::open(&root).expect("install opens");
        let info = install.levels.iter().find(|i| i.id == "CandleSpace").expect("Home");
        Some(Level::load(info).expect("loads"))
    }

    /// Each arch of Home's gates stands on a base of rocks that the level never switches off.
    #[test]
    fn homes_gates_stand_on_their_rocks() {
        let Some(level) = home() else { return };
        let of = |tail: &str| -> Vec<&PlacedObject> { level.objects.iter().filter(|o| o.mesh.starts_with("LevelGates") && o.mesh.ends_with(tail)).collect() };
        let (arches, bases) = (of("_02a"), of("_02b"));
        assert!(arches.len() >= 5 && arches.iter().all(|o| o.enabled), "the arches of the unlocked realms stand");
        assert_eq!(arches.len(), bases.len(), "a base for each arch");
        assert!(bases.iter().all(|o| o.enabled && o.beamo), "the bases are always there");
        for arch in arches {
            let at = arch.transform.w_axis.truncate();
            let base = bases.iter().find(|b| b.mesh.replace("_02b", "_02a") == arch.mesh).expect("the arch's own base");
            assert!(base.transform.w_axis.truncate().distance(at) < 0.1, "{} sits where its arch does", base.mesh);
        }
    }

    /// Every mesh object in a level's file is either placed or counted as left out, for a spread of
    /// levels, and none is left out for want of a name, a place or a material.
    #[test]
    fn every_mesh_object_is_placed_or_counted() {
        let Some(root) = crate::testing::game_root("every_mesh_object_is_placed_or_counted") else { return };
        let install = crate::game::install::GameInstall::open(&root).expect("install opens");
        for info in install.levels.iter().step_by(3).chain(install.level("CandleSpace")) {
            let data = crate::files::read(info.dir.join("Objects.level.bin")).expect("reads");
            let objects = tgcl::parse(&data).expect("parses");
            let in_file = objects.iter().filter(|o| matches!(o.class.as_str(), "LevelMesh" | "Beamo" | "BeamoDecal" | "CloudCard")).count();
            let level = Level::from_objects(info.clone(), &objects);
            // Flames, candles and portal cards are made from other classes.
            let placed = level.objects.iter().filter(|o| o.mesh != PORTAL_CARD && o.shader != crate::game::flames::FLAME && o.shader != crate::game::flames::CANDLE).count();
            let s = level.skipped;
            assert_eq!(placed + s.total(), in_file, "{}: {in_file} in the file, {placed} placed, {s:?} left out", info.id);
            assert_eq!((s.unnamed, s.unplaceable, s.without_material), (0, 0, 0), "{}: left out for want of a name, a place or a material", info.id);
        }
    }

    #[test]
    fn homes_portal_cards_are_upright_and_fitted() {
        let Some(root) = crate::testing::game_root("homes_portal_cards_are_upright_and_fitted") else { return };
        let install = crate::game::install::GameInstall::open(&root).expect("install opens");
        let info = install.levels.iter().find(|i| i.id == "CandleSpace").expect("Home");
        let level = Level::load(info).expect("loads");
        let cards: Vec<_> = level.objects.iter().filter(|o| o.mesh == PORTAL_CARD).collect();
        assert_eq!(cards.len(), 7);
        for o in cards {
            let Some(Special::Portal { glow, tile, .. }) = o.params.special else { panic!("a portal card without portal data") };
            assert!(glow > 0.0, "a portal that shines");
            assert!(tile[3] > 0.2 && tile[3] < 1.5, "a card taller than it is wide, as a gate is: {}", tile[3]);
        }
    }

    #[test]
    fn portal_fit_widens_and_lowers_the_card() {
        let t = portal_fit(Mat4::IDENTITY);
        assert!(t.x_axis.length() > 1.0 && t.y_axis.length() > 1.0);
        assert!(t.w_axis.y < 0.0, "extends to the ground");
    }
}

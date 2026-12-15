//! The scene file: kids, props, level, camera, light. What a project saves and every section shares.

use crate::kid::catalog::OutfitSlot;
use crate::kid::pose::CustomPoseState;
use crate::look::{LightRig, MapAtmosphere};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// Field of view of a new camera, vertical degrees.
pub const DEFAULT_FOV_DEG: f32 = 38.0;

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

/// A named folder in the outliner. Nested via `parent_id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

/// Placement specification for one environment mesh in a Sky Kid Studio stage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapMeshPlacement {
    pub mesh_name: String,
    pub custom_path: Option<PathBuf>,
    pub diffuse_tex: String,
    /// A second texture that colours the first, read at the mesh's fourth set of texture
    /// coordinates. Most furniture has its colours there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint_tex: Option<String>,
    pub tint: [f32; 3],
    pub target_height: Option<f32>,
    pub offset: [f32; 3],
    #[serde(default = "default_one")]
    pub scale: f32,
    #[serde(default)]
    pub rot_x_deg: f32,
    #[serde(default)]
    pub rot_y_deg: f32,
    #[serde(default)]
    pub rot_z_deg: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub world_matrix: Option<[f32; 16]>,
    /// Optional display name in the outliner.
    #[serde(default)]
    pub label: Option<String>,
    /// Outliner group this object belongs to.
    #[serde(default)]
    pub group_id: Option<String>,
    /// How the piece is drawn, from the game's shader; `None` guesses from the names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<MapSurface>,
    /// For a piece of a loaded Sky level: which part of the level it is. The level renderer
    /// draws these; the studio keeps them for picking, floors and export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_piece: Option<LevelPiece>,
    /// For an item of one of the game's shared spaces: what it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Box<SpaceItem>>,
    /// Clicks on the stage go through it and nothing moves it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
}

/// What a shared space keeps about an item beside its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceItem {
    /// The game's name for it.
    pub name: String,
    /// Width, height and depth against its normal size. Only building blocks have another than 1.
    #[serde(default = "no_stretch")]
    pub stretch: [f32; 3],
    /// Values the game keeps with it that the app carries along unread.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub kept: serde_json::Map<String, serde_json::Value>,
}

fn no_stretch() -> [f32; 3] {
    [1.0; 3]
}

impl SpaceItem {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), stretch: no_stretch(), kept: Default::default() }
    }
}

impl Default for MapMeshPlacement {
    fn default() -> Self {
        Self {
            mesh_name: String::new(),
            custom_path: None,
            diffuse_tex: "StoneBase".into(),
            paint_tex: None,
            tint: [0.95, 0.95, 0.95],
            target_height: Some(12.0),
            offset: [0.0, 0.0, 8.0],
            scale: 1.0,
            rot_x_deg: 0.0,
            rot_y_deg: 0.0,
            rot_z_deg: 0.0,
            visible: true,
            world_matrix: None,
            label: None,
            group_id: None,
            surface: None,
            level_piece: None,
            item: None,
            locked: false,
        }
    }
}

/// A piece of a loaded level, as the level renderer knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LevelPiece {
    /// A terrain layer (`TerrainData::layers` index).
    Terrain(usize),
    /// Every cloud bank of the baked terrain.
    Clouds,
    /// A placed object (`SceneData::objects` index).
    Object(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvatarSceneTransform {
    pub offset: [f32; 3],
    pub yaw_deg: f32,
    pub scale: f32,
    #[serde(default)]
    pub pitch_deg: f32,
    #[serde(default)]
    pub roll_deg: f32,
}

impl Default for AvatarSceneTransform {
    fn default() -> Self {
        Self {
            offset: [0.0, 0.0, 0.0],
            yaw_deg: 0.0,
            scale: 1.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneAvatarDef {
    pub name: String,
    pub equipped_names: HashMap<OutfitSlot, String>,
    #[serde(default)]
    pub primary_dyes: HashMap<OutfitSlot, [f32; 3]>,
    #[serde(default)]
    pub secondary_dyes: HashMap<OutfitSlot, [f32; 3]>,
    pub transform: AvatarSceneTransform,
    #[serde(default)]
    pub anim_name: Option<String>,
    #[serde(default)]
    pub anim_norm_t: f32,
    #[serde(default)]
    pub custom_pose: CustomPoseState,
    /// Animation pack of `anim_name`; clip names repeat across packs.
    #[serde(default)]
    pub anim_pack: Option<String>,
    /// Sky's height value, -2 (short) to 2 (tall).
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub chibi: bool,
    #[serde(default = "default_one")]
    pub anim_speed: f32,
    #[serde(default)]
    pub anim_paused: bool,
    #[serde(default = "default_true")]
    pub anim_loop: bool,
}

impl Default for SceneAvatarDef {
    fn default() -> Self {
        Self {
            name: String::new(),
            equipped_names: HashMap::new(),
            primary_dyes: HashMap::new(),
            secondary_dyes: HashMap::new(),
            transform: AvatarSceneTransform::default(),
            anim_name: None,
            anim_norm_t: 0.0,
            custom_pose: CustomPoseState::default(),
            anim_pack: None,
            height: 0.0,
            chibi: false,
            anim_speed: 1.0,
            anim_paused: false,
            anim_loop: true,
        }
    }
}

/// Orbit camera placement as stored in a scene file.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
    #[serde(default = "default_fov")]
    pub fov_deg: f32,
}

fn default_fov() -> f32 {
    DEFAULT_FOV_DEG
}

impl Default for SceneCamera {
    fn default() -> Self {
        Self { yaw: 0.25, pitch: 0.10, distance: 30.0, target: [0.0, 7.8, 0.0], fov_deg: default_fov() }
    }
}

/// A named camera position the user saved for re-use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraShotDef {
    pub name: String,
    pub camera: SceneCamera,
}

/// Breeze settings stored with a scene.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneBreeze {
    pub enabled: bool,
    pub strength: f32,
    pub speed: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneFile {
    pub name: String,
    pub map_id: String,
    pub avatar: AvatarSceneTransform,
    pub layers: Vec<MapMeshPlacement>,
    #[serde(default)]
    pub avatars: Vec<SceneAvatarDef>,
    #[serde(default)]
    pub groups: Vec<SceneGroup>,
    /// Which kid was selected.
    #[serde(default)]
    pub active_avatar: usize,
    /// Render style by name (the enum's variant name).
    #[serde(default)]
    pub render_style: Option<String>,
    /// Lighting preset by name (the enum's variant name).
    #[serde(default)]
    pub lighting: Option<String>,
    #[serde(default)]
    pub light_rig: Option<LightRig>,
    /// Viewport background (solid, gradient…) as the renderer stores it, if it supports one.
    #[serde(default)]
    pub background: Option<serde_json::Value>,
    #[serde(default)]
    pub camera: Option<SceneCamera>,
    #[serde(default)]
    pub camera_shots: Vec<CameraShotDef>,
    #[serde(default)]
    pub breeze: Option<SceneBreeze>,
    #[serde(default)]
    pub show_pedestal: Option<bool>,
    /// A whole Sky level loaded as the set, by its folder id. Its meshes are not stored in
    /// `layers`; they are loaded again from the game files.
    #[serde(default)]
    pub sky_level: Option<String>,
    /// Indices (in load order) of the level's meshes the user hid. Only meaningful with
    /// `level_origin`: files without it come from the old loader, whose order differs.
    #[serde(default)]
    pub hidden_level_meshes: Vec<usize>,
    /// The level's world point at the scene's origin. Missing in scenes from builds that
    /// centred levels on a guessed hub; those are loaded around the same guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_origin: Option<[f32; 3]>,
    /// Studio units per level unit the scene was saved with ([`LEVEL_SCALE`]). Missing in
    /// scenes from builds that loaded levels at 1:1, ten times too small for the kid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_scale: Option<f32>,
}

impl Default for SceneFile {
    fn default() -> Self {
        Self {
            name: String::new(),
            map_id: "studio".into(),
            avatar: AvatarSceneTransform::default(),
            layers: Vec::new(),
            avatars: Vec::new(),
            groups: Vec::new(),
            active_avatar: 0,
            render_style: None,
            lighting: None,
            light_rig: None,
            background: None,
            camera: None,
            camera_shots: Vec::new(),
            breeze: None,
            show_pedestal: None,
            sky_level: None,
            hidden_level_meshes: Vec::new(),
            level_origin: None,
            level_scale: None,
        }
    }
}

impl SceneFile {
    /// Brings a level scene from a build that loaded levels at 1:1 to [`LEVEL_SCALE`]: the
    /// active kid keeps its spot in the level (now ten times farther from the origin), and the
    /// other kids, props and the camera move with it so the arrangement stays as it was.
    /// Hidden pieces are dropped: their indices refer to the old loader's pieces.
    pub fn upgrade_level_scale(&mut self) {
        if self.sky_level.is_none() || self.level_scale.is_some() {
            return;
        }
        let anchor = Vec3::from(
            self.avatars.get(self.active_avatar).map_or(self.avatar.offset, |a| a.transform.offset),
        );
        let delta = anchor * (LEVEL_SCALE - 1.0);
        let shift = |p: &mut [f32; 3]| *p = (Vec3::from(*p) + delta).to_array();
        shift(&mut self.avatar.offset);
        for a in &mut self.avatars {
            shift(&mut a.transform.offset);
        }
        for l in &mut self.layers {
            shift(&mut l.offset);
            if let Some(wm) = l.world_matrix.as_mut() {
                wm[12] += delta.x;
                wm[13] += delta.y;
                wm[14] += delta.z;
            }
        }
        if let Some(c) = self.camera.as_mut() {
            shift(&mut c.target);
        }
        for s in &mut self.camera_shots {
            shift(&mut s.camera.target);
        }
        self.hidden_level_meshes.clear();
        self.level_scale = Some(LEVEL_SCALE);
    }
}

/// How a level piece is drawn, from the game's shader family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapSurface {
    Opaque,
    /// Alpha-tested (foliage, cut-outs).
    Cutout,
    /// Alpha-blended (glass, cloth, clouds). The kid never stands on these.
    Blended,
}

/// Studio units per level unit: Sky levels are drawn 10x larger than their files.
///
/// The kid's meshes and animations (and so the studio, its camera, gizmos and speeds)
/// are authored in units 10x smaller than the world's. Evidence from the game data:
/// * `PlaceableDefs.json` places seats at world scale 1 with their sit marker 0.32-0.45
///   above the ground (stools/benches `sitStoneStoolState`, pianos and tables
///   `SitOnEdgeStart`, movie seats `sitMovieSeatState`), while the kid's sit clips put
///   the seat 3.7-4.1 kid units above the lowest vertex: 0.086-0.12 world per kid unit.
/// * Most props there that are authored in kid units (bonfire, cushions, ...) are placed
///   with `scale: 0.1`, and a memory spirit's backpack (the kid's own backpack mesh) at
///   0.076-0.125.
/// * The default kid is 14.9 kid units tall: 1.49 world units, a fifth of Isle of Dawn's
///   temple door (7.3) and three times its stone bench seat (0.47).
///
/// The level is scaled up rather than the kid down, so everything sized for the kid
/// (camera ranges, gizmos, lineups, game-mode speeds, export scale) stays as it was.
pub const LEVEL_SCALE: f32 = 10.0;

/// Level (world) space to studio space for a level whose world point `origin` sits at the
/// studio origin.
pub fn level_to_studio(origin: Vec3) -> Mat4 {
    Mat4::from_scale(Vec3::splat(LEVEL_SCALE)) * Mat4::from_translation(-origin)
}

/// Preset or user-customized 3D Sky Realm map background.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct MapStagePreset {
    pub id: String,
    pub name: String,
    pub realm: String,
    pub atmosphere: MapAtmosphere,
    pub meshes: Vec<MapMeshPlacement>,
}

/// Catalog entry for any browsable environment `.mesh` file in Sky's data directory.
#[derive(Clone, Debug)]
pub struct StageMeshEntry {
    pub name: String,
    pub path: PathBuf,
}

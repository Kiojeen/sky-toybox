//! The project: everything the user makes, shared by every section.
//!
//! Outfit pieces, clips, levels, textures and sounds are referred to by the game's names, so a
//! project is plain data that loads without the game and keeps pieces it does not know.

use serde::{Deserialize, Serialize};
use data::kid::anim::{own_clip, own_id};
use data::kid::catalog::{AssetCatalog, OutfitSlot};
use data::kid::motion::Motion;
use data::kid::pose::CustomPoseState;
use data::kid::wind::WindSettings;
use data::level_look::LevelLook;
use data::look::{BackgroundMode, LightRig, LightingPreset, RenderStyle};
use data::scene::{
    AvatarSceneTransform, CameraShotDef, LEVEL_SCALE, MapMeshPlacement, SceneCamera, SceneFile, SceneGroup,
};
use film::{ClipRef, Film};
use print::PrintSettings;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Raised when the file's meaning changes; older files load through `#[serde(default)]`.
pub const FILE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub version: u32,
    pub name: String,
    /// Never empty.
    pub scenes: Vec<Scene>,
    /// Id of the scene on the stage.
    pub open: u64,
    pub film: Film,
    /// The user started a film, even if it has no shot yet. Set by `New film`, cleared by `Close film`.
    pub film_open: bool,
    pub print: PrintPlan,
    /// Messages for other players, to put up in the game by hand.
    pub messages: Vec<spaces::Message>,
    /// Game textures this project repaints: texture name to a PNG of the user's.
    pub repaints: BTreeMap<String, PathBuf>,
    /// Sheets of music that belong to this project.
    pub sheets: Vec<ProjectSheet>,
    /// The user's own animations. Kids and films play them by [`own_play`].
    pub animations: Vec<Motion>,
    /// The next scene, kid, sheet or animation id.
    pub next_id: u64,
}

/// A sheet that is kept in the project's own file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSheet {
    pub id: u64,
    pub sheet: music::Sheet,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            version: FILE_VERSION,
            name: "Untitled".into(),
            scenes: vec![Scene { id: 1, name: "Studio".into(), ..Scene::default() }],
            open: 1,
            film: Film::default(),
            film_open: false,
            print: PrintPlan::default(),
            messages: Vec::new(),
            repaints: BTreeMap::new(),
            sheets: Vec::new(),
            animations: Vec::new(),
            next_id: 2,
        }
    }
}

impl Project {
    /// Whether there is a film to work on: one that was started, or any film that has something in it.
    pub fn has_film(&self) -> bool {
        self.film_open || !self.film.is_empty() || !self.film.sounds.is_empty() || !self.film.titles.is_empty()
    }

    /// Puts the film away. It can be taken back with undo.
    pub fn close_film(&mut self) {
        self.film = Film::default();
        self.film_open = false;
    }

    /// A new project with one kid in the starter outfit.
    pub fn starter() -> Self {
        let mut p = Self::default();
        let kid = p.new_kid("Kid 1");
        p.scene_mut().active = kid.id;
        p.scene_mut().kids.push(kid);
        p
    }

    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn new_kid(&mut self, name: impl Into<String>) -> Kid {
        Kid { id: self.new_id(), name: name.into(), ..Kid::default() }
    }

    pub fn animation(&self, id: u64) -> Option<&Motion> {
        self.animations.iter().find(|a| a.id == id)
    }

    pub fn animation_mut(&mut self, id: u64) -> Option<&mut Motion> {
        self.animations.iter_mut().find(|a| a.id == id)
    }

    /// Keeps an animation under a name no other one has, and returns its id.
    pub fn add_animation(&mut self, mut m: Motion) -> u64 {
        m.id = self.new_id();
        let name = m.name.trim().to_owned();
        let name = if name.is_empty() { "Animation".to_owned() } else { name };
        let taken = |n: &str| self.animations.iter().any(|a| a.name == n);
        m.name = if taken(&name) { (2..).map(|i| format!("{name} {i}")).find(|n| !taken(n)).unwrap_or(name) } else { name };
        let id = m.id;
        self.animations.push(m);
        id
    }

    /// How many kids and parts of the film play an animation.
    pub fn uses_of(&self, id: u64) -> usize {
        let plays = |clips: &[ClipRef]| clips.iter().any(|c| own_id(&c.pack) == Some(id));
        self.scenes.iter().flat_map(|s| &s.kids).filter(|k| plays(&k.play.clips)).count()
            + self.film.shots.iter().flat_map(|s| &s.roles).flat_map(|r| &r.acts).filter(|a| plays(&a.clips)).count()
    }

    pub fn open_index(&self) -> usize {
        self.scenes.iter().position(|s| s.id == self.open).unwrap_or(0)
    }

    pub fn scene(&self) -> &Scene {
        &self.scenes[self.open_index()]
    }

    pub fn scene_mut(&mut self) -> &mut Scene {
        let i = self.open_index();
        &mut self.scenes[i]
    }

    pub fn scene_by_id(&self, id: u64) -> Option<&Scene> {
        self.scenes.iter().find(|s| s.id == id)
    }

    /// The kid the Avatar panels edit.
    pub fn kid(&self) -> Option<&Kid> {
        self.scene().active_kid()
    }

    pub fn kid_mut(&mut self) -> Option<&mut Kid> {
        self.scene_mut().active_kid_mut()
    }

    /// Any kid in any scene.
    pub fn find_kid(&self, id: u64) -> Option<&Kid> {
        self.scenes.iter().flat_map(|s| &s.kids).find(|k| k.id == id)
    }

    /// Makes a file from disk safe to use: at least one scene, unique ids, a valid open scene.
    pub fn repair(&mut self) {
        if self.scenes.is_empty() {
            self.scenes.push(Scene { id: 0, name: "Studio".into(), ..Scene::default() });
        }
        let top = self.scenes.iter().map(|s| s.id).chain(self.scenes.iter().flat_map(|s| s.kids.iter().map(|k| k.id))).chain(self.sheets.iter().map(|s| s.id)).chain(self.animations.iter().map(|a| a.id)).max();
        self.next_id = self.next_id.max(top.unwrap_or(0) + 1).max(1);
        let mut seen = BTreeSet::new();
        for i in 0..self.scenes.len() {
            if self.scenes[i].id == 0 || !seen.insert(self.scenes[i].id) {
                self.scenes[i].id = self.new_id();
                seen.insert(self.scenes[i].id);
            }
            for k in 0..self.scenes[i].kids.len() {
                if self.scenes[i].kids[k].id == 0 || !seen.insert(self.scenes[i].kids[k].id) {
                    self.scenes[i].kids[k].id = self.new_id();
                    seen.insert(self.scenes[i].kids[k].id);
                }
            }
            let s = &mut self.scenes[i];
            if let Some(m) = &mut s.memory {
                m.repair();
            }
            if !s.kids.iter().any(|k| k.id == s.active) {
                s.active = s.kids.first().map_or(0, |k| k.id);
            }
        }
        for i in 0..self.sheets.len() {
            if self.sheets[i].id == 0 || !seen.insert(self.sheets[i].id) {
                self.sheets[i].id = self.new_id();
                seen.insert(self.sheets[i].id);
            }
            self.sheets[i].sheet.settle();
        }
        for i in 0..self.animations.len() {
            if self.animations[i].id == 0 || !seen.insert(self.animations[i].id) {
                self.animations[i].id = self.new_id();
                seen.insert(self.animations[i].id);
            }
            self.animations[i].settle();
        }
        if !self.scenes.iter().any(|s| s.id == self.open) {
            self.open = self.scenes[0].id;
        }
        for i in 0..self.messages.len() {
            let id = self.messages[i].id;
            self.next_id = self.next_id.max(id.saturating_add(1));
            if id == 0 || !seen.insert(id) {
                self.messages[i].id = self.new_id();
                seen.insert(self.messages[i].id);
            }
        }
        self.film.fps = self.film.fps.clamp(1, 120);
        self.film.shots.retain(|s| s.secs.is_finite() && s.secs > 0.0);
        let f = &self.film;
        let acts = f.shots.iter().flat_map(|s| &s.roles).flat_map(|r| &r.acts).map(|a| a.id);
        let sounds = f.sounds.iter().flat_map(|t| &t.clips).map(|c| c.id);
        let top = f.shots.iter().map(|s| s.id).chain(acts).chain(sounds).chain(f.titles.iter().map(|t| t.id)).max();
        self.film.next_id = self.film.next_id.max(top.unwrap_or(0) + 1);
        self.version = FILE_VERSION;
    }
}

/// A place with kids, props, light and a camera. A project can have several; a film cuts
/// between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub id: u64,
    pub name: String,
    pub kids: Vec<Kid>,
    /// Id of the selected kid.
    pub active: u64,
    pub props: Vec<MapMeshPlacement>,
    pub groups: Vec<SceneGroup>,
    pub level: Option<LevelRef>,
    /// Built-in studio backdrop, by id.
    pub stage: String,
    pub style: RenderStyle,
    pub lighting: LightingPreset,
    pub rig: LightRig,
    /// Light of the level and what it shows.
    pub level_look: LevelLook,
    pub background: BackgroundMode,
    pub pedestal: bool,
    pub wind: WindSettings,
    pub camera: SceneCamera,
    /// Saved camera positions.
    pub bookmarks: Vec<CameraShotDef>,
    /// Set when the scene is a design for one of the game's shared spaces.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    /// Set when the scene plans a shared memory, acted by its first kid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<spaces::Memory>,
}

/// The shared space a scene is designed for. Its items are the scene's props.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    /// A copy, so that a design can be read without the game.
    pub place: spaces::Place,
    /// Points the place has in the user's game, where they raised them.
    #[serde(default)]
    pub limit: Option<u32>,
    /// What the game measures positions from, once that is known for this place.
    #[serde(default)]
    pub origin: Option<spaces::Origin>,
    /// Its items came from the game and stand where `origin` puts them.
    #[serde(default)]
    pub from_game: bool,
    #[serde(default)]
    pub notes: String,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Scene".into(),
            kids: Vec::new(),
            active: 0,
            props: Vec::new(),
            groups: Vec::new(),
            level: None,
            stage: "studio".into(),
            style: RenderStyle::default(),
            lighting: LightingPreset::default(),
            rig: LightRig::default(),
            level_look: LevelLook::default(),
            background: BackgroundMode::default(),
            pedestal: true,
            wind: WindSettings::default(),
            camera: SceneCamera::default(),
            bookmarks: Vec::new(),
            space: None,
            memory: None,
        }
    }
}

impl Scene {
    pub fn active_index(&self) -> Option<usize> {
        self.kids.iter().position(|k| k.id == self.active)
    }

    pub fn active_kid(&self) -> Option<&Kid> {
        self.kids.iter().find(|k| k.id == self.active).or_else(|| self.kids.first())
    }

    pub fn active_kid_mut(&mut self) -> Option<&mut Kid> {
        let i = self.active_index().or((!self.kids.is_empty()).then_some(0))?;
        self.kids.get_mut(i)
    }

    pub fn kid(&self, id: u64) -> Option<&Kid> {
        self.kids.iter().find(|k| k.id == id)
    }

    pub fn kid_mut(&mut self, id: u64) -> Option<&mut Kid> {
        self.kids.iter_mut().find(|k| k.id == id)
    }

    /// "Kid 3": the first free number.
    pub fn free_kid_name(&self) -> String {
        (1..).map(|n| format!("Kid {n}")).find(|n| !self.kids.iter().any(|k| &k.name == n)).unwrap_or_default()
    }
}

/// A Sky level used as the set. Its pieces are read from the game again when the project opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LevelRef {
    /// Folder id in the install.
    pub id: String,
    /// The level's world point at the scene's origin; `None` until it has been loaded once.
    #[serde(default)]
    pub origin: Option<[f32; 3]>,
    /// Pieces the user hid, by load order.
    #[serde(default)]
    pub hidden: BTreeSet<usize>,
    /// Kids and props are already where they belong. Set for scenes from early builds of Sky Kid
    /// Studio, which did not note the origin.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_places: bool,
    /// All the ground slides when walking as the kid, for trying the slide where the game has no
    /// ice. The game's ice is found by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub icy: bool,
    /// Pieces the user moved, turned or sized, by load order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub moved: BTreeMap<usize, PieceMove>,
}

impl LevelRef {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into(), origin: None, hidden: BTreeSet::new(), keep_places: false, icy: false, moved: BTreeMap::new() }
    }
}

/// How far a level piece is from where the level puts it. The turn and the size are about the
/// piece's own origin, and the move is in studio units, so it holds wherever the scene's origin
/// is in the level.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PieceMove {
    #[serde(default)]
    pub by: [f32; 3],
    #[serde(default)]
    pub yaw_deg: f32,
    #[serde(default)]
    pub pitch_deg: f32,
    #[serde(default)]
    pub roll_deg: f32,
    #[serde(default = "one")]
    pub scale: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for PieceMove {
    fn default() -> Self {
        Self { by: [0.0; 3], yaw_deg: 0.0, pitch_deg: 0.0, roll_deg: 0.0, scale: 1.0 }
    }
}

impl PieceMove {
    /// It leaves the piece where the level has it.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// The piece as the level has it, moved by this.
    pub fn apply(&self, p: &MapMeshPlacement) -> MapMeshPlacement {
        let o = p.offset;
        MapMeshPlacement {
            offset: [o[0] + self.by[0], o[1] + self.by[1], o[2] + self.by[2]],
            rot_y_deg: self.yaw_deg,
            rot_x_deg: self.pitch_deg,
            rot_z_deg: self.roll_deg,
            scale: self.scale,
            ..p.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kid {
    pub id: u64,
    pub name: String,
    pub outfit: Outfit,
    pub play: Play,
    pub pose: CustomPoseState,
    pub at: AvatarSceneTransform,
    /// Sky's height value, -2 (short) to 2 (tall).
    pub height: f32,
    pub chibi: bool,
    /// The emblems on a cape with levels.
    pub cape: data::kid::pose::CapeLevel,
    pub visible: bool,
}

impl Default for Kid {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Kid".into(),
            outfit: Outfit::default(),
            play: Play::default(),
            pose: CustomPoseState::default(),
            at: AvatarSceneTransform::default(),
            height: 0.0,
            chibi: false,
            cape: Default::default(),
            visible: true,
        }
    }
}

/// What a kid wears, by item name. A slot without an entry wears the starter piece.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Outfit {
    pub items: BTreeMap<OutfitSlot, String>,
    pub primary: BTreeMap<OutfitSlot, [f32; 3]>,
    pub secondary: BTreeMap<OutfitSlot, [f32; 3]>,
}

impl Outfit {
    /// Catalogue index of the piece worn in `slot`.
    pub fn index(&self, slot: OutfitSlot, catalog: &AssetCatalog) -> Option<usize> {
        self.items
            .get(&slot)
            .and_then(|n| catalog.by_name.get(n).copied())
            .filter(|&i| catalog.items.get(i).is_some_and(|it| it.slot == slot))
            .or_else(|| catalog.default_equipped().get(&slot).copied())
    }

    /// Every slot as catalogue indices, starter pieces filled in.
    pub fn indices(&self, catalog: &AssetCatalog) -> std::collections::HashMap<OutfitSlot, usize> {
        let mut out = catalog.default_equipped();
        for (slot, name) in &self.items {
            if let Some(&i) = catalog.by_name.get(name)
                && catalog.items.get(i).is_some_and(|it| it.slot == *slot)
            {
                out.insert(*slot, i);
            }
        }
        out
    }

}

/// The clips that play an animation of the user's.
pub fn own_play(id: u64) -> Vec<ClipRef> {
    let c = own_clip(id);
    vec![ClipRef { pack: c.pack, name: c.name }]
}

/// The emote or stance a kid plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Play {
    /// What the interface calls it.
    pub label: String,
    /// Clips played one after the other (an intro, then its body). Empty: a relaxed stand.
    pub clips: Vec<ClipRef>,
    /// The last clip repeats instead of holding its final pose.
    pub looping: bool,
    /// 1 is the pace emotes have in Sky.
    pub speed: f32,
    /// Stopped at this point of the clip, 0 to 1.
    pub paused: Option<f32>,
    /// The particle effects of the clip are shown. Off for the odd levels of an emote, which are
    /// the clip as it is; see `data::kid::anim::EmoteLevel`.
    pub effects: bool,
}

impl Default for Play {
    fn default() -> Self {
        Self { label: String::new(), clips: Vec::new(), looping: true, speed: 1.0, paused: None, effects: true }
    }
}

/// What the Print section makes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintPlan {
    /// The kid on the stand; `None` follows the selected kid.
    pub kid: Option<u64>,
    /// How far along its emote the kid is held, 0 to 1; `None` is where it is paused, or the
    /// beginning.
    pub moment: Option<f32>,
    /// Clothes are caught as the scene's wind moves them.
    pub wind: bool,
    pub letters: Letters,
    pub settings: PrintSettings,
}

impl Default for PrintPlan {
    fn default() -> Self {
        Self { kid: None, moment: None, wind: true, letters: Letters::default(), settings: PrintSettings::default() }
    }
}

/// The shapes of the letters on a stand.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Letters {
    /// The app's own typeface.
    #[default]
    Sans,
    /// Round strokes of one width, which print well when small.
    Plain,
    /// A font file of the user's.
    File(PathBuf),
}

/// Wind a scene file from Sky Kid Studio keeps beside `breeze`.
#[derive(Deserialize)]
struct OldWind {
    preset: data::kid::wind::WindPreset,
    gustiness: f32,
    direction_deg: f32,
}

/// Reads a scene saved by Sky Kid Studio as a scene of `project`.
pub fn import_old_scene(text: &str, project: &mut Project) -> anyhow::Result<Scene> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    anyhow::ensure!(value.get("map_id").is_some() && value.get("layers").is_some(), "not a scene file");
    let wind: Option<OldWind> = value.get("wind").cloned().and_then(|w| serde_json::from_value(w).ok());
    let mut f: SceneFile = serde_json::from_value(value)?;
    f.upgrade_level_scale();
    let mut s = Scene {
        id: project.new_id(),
        name: if f.name.is_empty() { "Scene".into() } else { f.name.clone() },
        props: f.layers,
        groups: f.groups,
        level: f.sky_level.map(|id| LevelRef {
            id,
            origin: f.level_origin,
            hidden: f.hidden_level_meshes.into_iter().collect(),
            keep_places: f.level_origin.is_none(),
            icy: false,
            moved: BTreeMap::new(),
        }),
        stage: f.map_id,
        style: f.render_style.as_deref().and_then(RenderStyle::from_name).unwrap_or_default(),
        lighting: f.lighting.as_deref().and_then(LightingPreset::from_name).unwrap_or_default(),
        rig: f.light_rig.unwrap_or_default(),
        background: f.background.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
        pedestal: f.show_pedestal.unwrap_or(true),
        camera: f.camera.unwrap_or_default(),
        bookmarks: f.camera_shots,
        ..Scene::default()
    };
    if let Some(b) = f.breeze {
        s.wind.set_preset(data::kid::wind::WindPreset::nearest(b.strength));
        s.wind.enabled = b.enabled;
        s.wind.strength = b.strength;
        s.wind.speed = b.speed;
    }
    if let Some(w) = wind {
        s.wind.preset = w.preset;
        s.wind.gustiness = w.gustiness;
        s.wind.direction_deg = w.direction_deg;
    }
    for (i, a) in f.avatars.into_iter().enumerate() {
        let id = project.new_id();
        if i == f.active_avatar {
            s.active = id;
        }
        let clips = match (a.anim_pack, a.anim_name) {
            (Some(pack), Some(name)) => vec![ClipRef { pack, name }],
            _ => Vec::new(),
        };
        s.kids.push(Kid {
            id,
            name: a.name,
            outfit: Outfit {
                items: a.equipped_names.into_iter().collect(),
                primary: a.primary_dyes.into_iter().collect(),
                secondary: a.secondary_dyes.into_iter().collect(),
            },
            play: Play {
                label: clips.first().map(|c| c.name.clone()).unwrap_or_default(),
                clips,
                looping: a.anim_loop,
                speed: a.anim_speed,
                paused: a.anim_paused.then_some(a.anim_norm_t),
                effects: true,
            },
            pose: a.custom_pose,
            at: a.transform,
            height: a.height,
            chibi: a.chibi,
            cape: Default::default(),
            visible: true,
        });
    }
    if s.kids.is_empty() {
        let mut k = project.new_kid("Kid 1");
        k.at = f.avatar;
        s.active = k.id;
        s.kids.push(k);
    }
    debug_assert!(LEVEL_SCALE > 0.0);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_round_trip_and_repair() {
        let mut p = Project::starter();
        p.kid_mut().unwrap().outfit.items.insert(OutfitSlot::Hat, "Some_Hat".into());
        p.kid_mut().unwrap().play.clips.push(ClipRef { pack: "a".into(), name: "b".into() });
        p.scene_mut().level = Some(LevelRef::new("CandleSpace"));
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), p);

        // A damaged file still opens: ids are made unique, the open scene exists.
        let mut bad: Project = serde_json::from_str(r#"{"name":"x","open":9,"scenes":[{"id":4,"kids":[{"id":4},{"id":0}]},{"id":4}]}"#).unwrap();
        bad.repair();
        let mut ids: Vec<u64> = bad.scenes.iter().map(|s| s.id).chain(bad.scenes.iter().flat_map(|s| s.kids.iter().map(|k| k.id))).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(bad.kid().is_some());
        let mut empty: Project = serde_json::from_str(r#"{"scenes":[]}"#).unwrap();
        empty.repair();
        assert_eq!(empty.scene().name, "Studio");
    }

    #[test]
    fn old_studio_scenes_open() {
        let text = r#"{"name":"Beach","map_id":"dawn","avatar":{"offset":[1,0,2],"yaw_deg":10,"scale":1},
            "layers":[{"mesh_name":"Rock","custom_path":null,"diffuse_tex":"StoneBase","tint":[1,1,1],"target_height":null,"offset":[0,0,0]}],
            "avatars":[{"name":"A","equipped_names":{"Hat":"Hat_X"},"transform":{"offset":[0,0,0],"yaw_deg":0,"scale":1}},
                       {"name":"B","equipped_names":{},"transform":{"offset":[5,0,0],"yaw_deg":0,"scale":1},"anim_name":"wave","anim_pack":"P","anim_paused":true,"anim_norm_t":0.5}],
            "active_avatar":1,"render_style":"VanGogh","wind":{"preset":"Windy","gustiness":0.4,"direction_deg":80}}"#;
        let mut p = Project::starter();
        let s = import_old_scene(text, &mut p).unwrap();
        assert_eq!((s.name.as_str(), s.kids.len(), s.props.len()), ("Beach", 2, 1));
        assert_eq!(s.active_kid().unwrap().name, "B");
        assert_eq!(s.active_kid().unwrap().play.paused, Some(0.5));
        assert_eq!(s.style, RenderStyle::VanGogh);
        assert_eq!(s.wind.direction_deg, 80.0);
        assert!(import_old_scene("{}", &mut p).is_err());
    }
}

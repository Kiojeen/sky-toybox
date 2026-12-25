//! The shared 3D stage. Avatar, World and Film all look at it, with different panels around it.
//!
//! The project says what a scene holds; [`Stage`] keeps what it takes to draw it: the renderer,
//! each kid's clip clock and wind, the level's pieces, the live camera. All of that follows from
//! comparing the project with what is loaded, so undo, opening a file or an edit anywhere need
//! no extra bookkeeping.

pub mod build;
pub mod capture;
pub mod clips;
pub mod exchange;
pub mod feel;
pub mod figure;
pub mod film;
mod fingers;
pub mod detail;
mod film_replay;
pub mod focus;
pub(crate) mod gizmo;
mod hand;
mod indoors;
pub mod level;
mod menu;
pub mod place;
pub mod play;
mod walk;
pub mod steps;
pub mod portrait;
mod pose_gizmo;
pub mod record;
#[cfg(test)]
mod bar_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod film_match;
pub mod tour;
pub mod view;

use crate::core::{Jobs, Library, Soon};
use crate::core::project::{Kid, Outfit, Project, Scene};
use clips::{Clock, Playing};
use egui_wgpu::RenderState;
use glam::Vec3;
use level::Set;
use data::kid::catalog::{AssetCatalog, OutfitSlot};
use data::kid::pose::{AvatarPose, AvatarSize, CustomPoseState};
use data::kid::wind::{WindFrame, WindRuntime, WindSettings};
use data::level_look::LevelLook;
use data::look::{BackgroundMode, LightRig, LightingPreset, RenderStyle};
use data::scene::{AvatarSceneTransform, MapMeshPlacement, MapStagePreset, SceneCamera};
use render::camera::OrbitCamera;
use render::stage::{AvatarRenderInput, AvatarRenderState, AvatarSyncInput, Finish, SceneFrame, SceneGpu, maps};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

pub use view::Tool;

/// Scenes kept ready beside the one on the stage, so films cut between them without loading.
const PARKED: usize = 3;

/// What is picked in the scene. The project's active kid is picked when nothing else is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    Kid,
    /// Index into `Scene::props`.
    Prop(usize),
    /// Index into the level's pieces.
    Piece(usize),
}

pub struct Stage {
    /// Its shaders take most of a second to compile, so it is made while the window opens.
    pub render: Soon<AvatarRenderState>,
    /// The camera the user moves.
    pub camera: OrbitCamera,
    pub tool: Tool,
    pub selection: Selection,
    /// More selected props beside `Selection::Prop` of this number. Void when that changes.
    also: (usize, Vec<usize>),
    /// What can be placed, from the library, and whether things keep to a grid: both as they were
    /// at the last view.
    items: Option<Arc<items::Items>>,
    grid: bool,
    /// Walking as the kid.
    pub walk: Option<play::Walk>,
    /// Flying with the keyboard.
    pub fly: bool,
    /// Fingers on the view while walking or flying.
    fingers: fingers::Fingers,
    /// On a phone only the tools for looking are shown.
    pub few_tools: bool,
    /// The part of the view that is free of other controls, for this frame.
    pub room: Option<egui::Rect>,
    /// What is selected was tapped, so that the view of a phone says what can be done with it.
    pub touched: bool,
    /// The selection that was last looked at for that.
    offered: Selection,
    /// The panel of the selected thing was asked for on the view.
    pub details: bool,
    /// The window is a phone held upright, where the tools lie over the top of the view.
    pub narrow: bool,
    /// What the kid on the move shows and sounds like.
    pub feel: feel::Feel,
    /// Draw pins and handles over the picture.
    pub overlays: bool,
    /// Built-in sets: the studio and small corners of Sky's realms.
    pub presets: Vec<MapStagePreset>,
    /// Seconds, for water, wind and particles.
    pub time: f32,
    /// Errors and notes for the user, taken by the app.
    pub notes: Vec<Result<String, String>>,
    open: u64,
    cameras: HashMap<u64, OrbitCamera>,
    set: Set,
    parked: Vec<(Set, SceneGpu)>,
    clocks: HashMap<u64, Clock>,
    winds: HashMap<u64, WindRuntime>,
    /// The shot each film wind belongs to, by its key in `winds`.
    film_winds: HashMap<u64, u64>,
    worn: HashMap<u64, Worn>,
    /// What the renderer's outfits were last synced to.
    repaints: BTreeMap<String, PathBuf>,
    pub(crate) imports: exchange::Imports,
    ghost: Option<MapMeshPlacement>,
    view: view::ViewState,
    pace: detail::Pace,
    /// The last frame of the picture asked for the next at once.
    steady: bool,
    in_the_way: indoors::InTheWay,
    /// Size of the last piece drawn by itself.
    portrait_bounds: (Vec3, Vec3),
    /// Kids played for a while by something other than their own emote and place, as a level's
    /// timeline plays them. Nothing of it is kept in the project.
    pub acting: Vec<Acting>,
    /// Kids drawn after the scene's own for as long as something needs them, standing in for the
    /// characters of a level's timeline. Not in the project; ids from [`GUEST_IDS`] down.
    pub guests: Vec<Kid>,
}

/// The first id of [`Stage::guests`], counting down; far above any id a project gives out.
pub const GUEST_IDS: u64 = u64::MAX - 1;

/// What a kid does while a timeline plays it.
#[derive(Clone, Debug)]
pub struct Acting {
    pub kid: u64,
    /// The clip in place of the kid's own emote; `None` keeps the emote.
    pub clip: Option<Playing>,
    /// The clip before, while `clip` blends in over it, and how much of it is left.
    pub fade: Option<(Playing, f32)>,
    /// Where it stands in place of its own place; `None` keeps the place.
    pub at: Option<AvatarSceneTransform>,
    pub hidden: bool,
}

/// A kid's outfit as catalogue indices.
struct Worn {
    outfit: Outfit,
    /// The catalogue the indices belong to.
    catalog: Arc<AssetCatalog>,
    items: HashMap<OutfitSlot, usize>,
    primary: HashMap<OutfitSlot, [f32; 3]>,
    secondary: HashMap<OutfitSlot, [f32; 3]>,
    /// Wears a mask that makes the kid small.
    tiny: bool,
}

impl Worn {
    fn new(outfit: &Outfit, catalog: &Arc<AssetCatalog>) -> Self {
        let items = outfit.indices(catalog);
        let tiny = items.get(&OutfitSlot::Mask).and_then(|i| catalog.items.get(*i)).is_some_and(|it| it.raw.mesh == "Mask_BasicQ");
        Self {
            outfit: outfit.clone(),
            catalog: catalog.clone(),
            items,
            primary: outfit.primary.iter().map(|(s, c)| (*s, *c)).collect(),
            secondary: outfit.secondary.iter().map(|(s, c)| (*s, *c)).collect(),
            tiny,
        }
    }
}

/// How one kid appears in a frame.
#[derive(Clone)]
pub struct KidShow {
    pub visible: bool,
    pub clip: Option<Playing>,
    /// The clip before, and how much of it is left.
    pub fade: Option<(Playing, f32)>,
    /// Clips mixed over `clip`, each by its weight: the parts of a walk or a flight.
    pub layers: Vec<(Playing, f32)>,
    pub at: AvatarSceneTransform,
    pub wind: Option<WindFrame>,
    /// Posed like this instead of as the project has it.
    pub pose: Option<CustomPoseState>,
}

/// One frame's instructions: made from the live view, or from a moment of a film.
#[derive(Clone)]
pub struct Show {
    pub camera: OrbitCamera,
    pub lighting: LightingPreset,
    pub style: RenderStyle,
    pub rig: LightRig,
    pub level: LevelLook,
    pub background: BackgroundMode,
    pub pedestal: bool,
    /// One per kid of the scene, in order.
    pub kids: Vec<KidShow>,
    pub active: usize,
    pub time: f32,
    pub transparent: bool,
    /// Only the kids: no set, props or level.
    pub bare: bool,
    pub finish: Finish,
}

impl Stage {
    pub fn new(ctx: &egui::Context, gpu: &RenderState) -> Self {
        let device = gpu.clone();
        Self {
            render: Soon::start(ctx, move || AvatarRenderState::new(&device)),
            camera: OrbitCamera::default(),
            tool: Tool::default(),
            selection: Selection::default(),
            also: Default::default(),
            items: None,
            grid: false,
            walk: None,
            feel: Default::default(),
            fly: false,
            fingers: Default::default(),
            few_tools: false,
            room: None,
            touched: false,
            offered: Selection::Kid,
            details: false,
            narrow: false,
            overlays: true,
            presets: maps::builtin_map_presets(),
            time: 0.0,
            notes: Vec::new(),
            open: 0,
            cameras: HashMap::new(),
            set: Set::default(),
            parked: Vec::new(),
            clocks: HashMap::new(),
            winds: HashMap::new(),
            film_winds: HashMap::new(),
            worn: HashMap::new(),
            repaints: BTreeMap::new(),
            imports: Default::default(),
            ghost: None,
            view: Default::default(),
            pace: Default::default(),
            steady: false,
            in_the_way: Default::default(),
            portrait_bounds: Default::default(),
            acting: Vec::new(),
            guests: Vec::new(),
        }
    }

    /// Forgets everything that belongs to a project, for opening another.
    pub fn reset(&mut self) {
        self.cameras.clear();
        self.clocks.clear();
        self.winds.clear();
        self.film_winds.clear();
        self.worn.clear();
        self.selection = Selection::Kid;
        self.walk = None;
        self.feel.stop();
        self.acting.clear();
        self.guests.clear();
        self.open = 0;
        // Scene ids start again in the new project; level pieces are told apart by level id.
        self.set.scene = 0;
        self.parked.clear();
    }

    /// Follows the open scene: its camera, and the selection if its target is gone.
    pub fn follow(&mut self, project: &Project) {
        let scene = project.scene();
        if self.open != scene.id {
            if self.open != 0 {
                self.cameras.insert(self.open, self.camera.clone());
            }
            self.open = scene.id;
            self.camera = self.cameras.remove(&scene.id).unwrap_or_else(|| {
                let mut c = camera_of(&scene.camera);
                if self.narrow && scene.camera == SceneCamera::default() {
                    // The whole kid above the tools.
                    c.distance = 35.0;
                    c.target.y -= 0.8;
                }
                c
            });
            self.selection = Selection::Kid;
            if self.walk.take().is_some() {
                self.feel.stop();
            }
        }
        let gone = match self.selection {
            Selection::Kid => false,
            Selection::Prop(i) => i >= scene.props.len(),
            Selection::Piece(i) => self.set.scene == scene.id && i >= self.set.pieces().len(),
        };
        if gone {
            self.selection = Selection::Kid;
        }
        self.also.1.retain(|i| *i < scene.props.len());
    }

    /// Writes the live cameras into the project, for saving.
    pub fn store_cameras(&self, project: &mut Project) {
        for s in &mut project.scenes {
            if s.id == self.open {
                s.camera = saved_camera(&self.camera);
            } else if let Some(c) = self.cameras.get(&s.id) {
                s.camera = saved_camera(c);
            }
        }
    }

    /// Whether something moves by itself, so the next frame differs from this one.
    pub fn is_moving(&self, scene: &Scene) -> bool {
        self.walk.is_some()
            || !self.acting.is_empty()
            || self.camera.auto_rotate
            || scene.level.is_some()
            || self.imports.is_loading()
            || scene.kids.iter().filter(|k| k.visible).any(|k| {
                k.play.paused.is_none() || self.winds.get(&k.id).is_some_and(|w| w.active())
            })
    }

    /// How many pixels to draw a view of `size` pixels with, for the frame `dt` after the last.
    /// `goes_on` says that the picture moves, so that the next frame follows at once.
    pub(crate) fn drawn_size(&mut self, size: [u32; 2], want: detail::Detail, dt: f32, goes_on: bool) -> [u32; 2] {
        let steady = std::mem::replace(&mut self.steady, goes_on);
        // Loading keeps the machine busy for a while and says nothing about drawing.
        let share = self.pace.scale(want, dt, steady && goes_on && self.set.loading().is_none());
        detail::scaled(size, share)
    }

    /// What the live view shows, with every clock moved on by `dt`.
    pub fn live(&mut self, scene: &Scene, lib: &mut Library, dt: f32) -> Show {
        self.time += dt;
        if self.camera.auto_rotate {
            self.camera.yaw += dt * 0.35;
        }
        let mut kids = Vec::with_capacity(scene.kids.len() + self.guests.len());
        let guests = std::mem::take(&mut self.guests);
        for k in scene.kids.iter().chain(&guests) {
            let (mut clip, mut fade, mut layers) = self.clocks.entry(k.id).or_default().step(&k.play, lib, dt);
            let (mut at, mut visible) = (k.at, k.visible);
            if let Some(a) = self.acting.iter().find(|a| a.kid == k.id) {
                if a.clip.is_some() {
                    (clip, fade, layers) = (a.clip.clone(), a.fade.clone(), Vec::new());
                }
                at = a.at.unwrap_or(at);
                visible &= !a.hidden;
            }
            let wind = self.step_wind(k.id, &scene.wind, at, dt, true);
            kids.push(KidShow { visible, clip, fade, layers, at, wind, pose: None });
        }
        self.clocks.retain(|id, _| scene.kids.iter().chain(&guests).any(|k| k.id == *id) || self.parked.iter().any(|(s, _)| s.scene != scene.id));
        self.guests = guests;
        Show {
            camera: self.camera.clone(),
            lighting: scene.lighting,
            style: scene.style,
            rig: scene.rig,
            level: scene.level_look.clone(),
            background: scene.background,
            pedestal: scene.pedestal,
            kids,
            active: scene.active_index().unwrap_or(0),
            time: self.time,
            transparent: false,
            bare: false,
            finish: Finish::default(),
        }
    }

    /// One kid's wind after `dt` more seconds. `motion` lets clothes trail behind its steps.
    pub fn step_wind(&mut self, kid: u64, s: &WindSettings, at: AvatarSceneTransform, dt: f32, motion: bool) -> Option<WindFrame> {
        let w = self.winds.entry(kid).or_default();
        w.step(dt, s);
        let yaw = at.yaw_deg.to_radians();
        if dt > 0.0 {
            w.track_avatar(dt, Vec3::from(at.offset), yaw);
        }
        (w.active() || motion).then(|| WindFrame { kid, ..w.frame(s, yaw, motion, !motion) })
    }

    /// Wind that has settled on `s`, for pictures that must not depend on what came before.
    pub fn settle_wind(&mut self, kid: u64, s: &WindSettings, period: Option<f32>) {
        let w = self.winds.entry(kid).or_default();
        w.snap(s);
        w.forget_motion();
        w.period_override = period;
    }

    /// Where an emote is: 0 to 1 over the whole of it, and its length in seconds at its own speed.
    pub fn progress(&mut self, kid: &Kid, lib: &mut Library) -> (f32, f32) {
        self.clocks.entry(kid.id).or_default().progress(&kid.play, lib)
    }

    /// Starts a kid's emote again from its first frame.
    pub fn restart(&mut self, kid: u64) {
        self.clocks.insert(kid, Clock::default());
    }

    pub(crate) fn clock_mut(&mut self, kid: u64) -> &mut Clock {
        self.clocks.entry(kid).or_default()
    }

    /// `scene` is the one on the stage.
    pub fn shows(&self, scene: &Scene) -> bool {
        self.open == scene.id && self.set.scene == scene.id
    }

    /// The level of `scene` stands and can be stood on.
    pub fn is_set_up(&self, scene: &Scene) -> bool {
        self.shows(scene) && self.set.is_ready() && !self.set.needs_composing()
    }

    /// The scene currently on the stage.
    pub fn set(&self) -> &Set {
        &self.set
    }

    /// Puts `scene` on the stage and draws `show` of it into the viewport, or into the capture
    /// that is open.
    pub fn draw(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, scene: &Scene, show: &Show, ctx: &egui::Context, jobs: &mut Jobs) {
        let Some(catalog) = lib.outfits.clone() else { return };
        self.bring(gpu, scene.id);
        self.apply_repaints(project);
        self.follow_level(gpu, lib, scene, ctx, jobs);
        if self.imports.follow(gpu, &mut self.render, &scene.props, ctx, jobs, &mut self.notes) {
            self.set.stale();
        }

        // The set, props and level pieces.
        let preset = self.presets.iter().position(|p| p.id == scene.stage).unwrap_or(0);
        let empty;
        let preset = if show.bare || scene.level.is_some() {
            empty = MapStagePreset { meshes: Vec::new(), ..self.presets[preset].clone() };
            &empty
        } else {
            &self.presets[preset]
        };
        if self.set.compose(scene, &self.imports, &preset.id, show.bare) || self.render.level.needs_sync() {
            self.render.sync_map(&gpu.device, &gpu.queue, &catalog, preset, self.set.composed());
        }
        self.render.set_drag_ghost(&gpu.device, &gpu.queue, &catalog, self.ghost.as_ref());

        // Outfits. Guests are drawn only with a picture of their own to go with.
        let guests: &[Kid] = if show.kids.len() == scene.kids.len() + self.guests.len() { &self.guests } else { &[] };
        let all: Vec<&Kid> = scene.kids.iter().chain(guests).collect();
        for k in &all {
            if self.worn.get(&k.id).is_none_or(|w| w.outfit != k.outfit || !Arc::ptr_eq(&w.catalog, &catalog)) {
                self.worn.insert(k.id, Worn::new(&k.outfit, &catalog));
            }
        }
        self.worn.retain(|id, _| *id < GUEST_IDS - 64 || all.iter().any(|k| k.id == *id));
        let worn: Vec<&Worn> = all.iter().filter_map(|k| self.worn.get(&k.id)).collect();
        let sync: Vec<AvatarSyncInput> = worn
            .iter()
            .map(|w| AvatarSyncInput { equipped: &w.items, primary_dyes: &w.primary, secondary_dyes: &w.secondary })
            .collect();
        self.render.sync_avatars(&gpu.device, &gpu.queue, &catalog, &sync);

        let kids: Vec<AvatarRenderInput> = all
            .iter()
            .zip(&worn)
            .zip(&show.kids)
            .map(|((k, w), s)| AvatarRenderInput {
                visible: s.visible,
                rest: AvatarPose::RelaxedIdle,
                clip: s.clip.as_ref().map(Playing::sample),
                fade: s.fade.as_ref().map(|(c, left)| (c.sample(), *left)),
                layers: s.layers.iter().map(|(c, w)| (c.sample(), *w)).collect(),
                avatar_xf: s.at,
                custom_pose: s.pose.as_ref().unwrap_or(&k.pose),
                size: size_of(k.height, k.chibi || w.tiny),
                wind: s.wind,
                cape: k.cape,
            })
            .collect();
        self.render.light_rig = show.rig;
        self.render.level.look = show.level.clone();
        self.render.background = show.background;
        self.render.render_scene(
            &gpu.device,
            &gpu.queue,
            lib.anims.as_mut(),
            &SceneFrame {
                camera: &show.camera,
                lighting: show.lighting,
                style: show.style,
                atmosphere: &preset.atmosphere,
                kids: &kids,
                active: show.active,
                pedestal: show.pedestal && !show.bare && scene.level.is_none(),
                time: show.time,
                transparent: show.transparent,
                finish: show.finish,
            },
        );
    }

    /// Swaps `scene` onto the stage, parking the one that was there.
    fn bring(&mut self, gpu: &RenderState, scene: u64) {
        if self.set.scene == scene {
            return;
        }
        if self.set.scene == 0 && self.parked.is_empty() {
            self.set.scene = scene;
            return;
        }
        let (mut set, mut gpu_side) = match self.parked.iter().position(|(s, _)| s.scene == scene) {
            Some(i) => self.parked.remove(i),
            None => (Set::of(scene), SceneGpu::new(&gpu.device)),
        };
        self.render.swap_scene(&mut gpu_side);
        std::mem::swap(&mut self.set, &mut set);
        self.parked.push((set, gpu_side));
        if self.parked.len() > PARKED {
            self.parked.remove(0);
        }
    }

    /// Draws the user's versions of game textures where the project has them.
    fn apply_repaints(&mut self, project: &Project) {
        if self.repaints == project.repaints {
            return;
        }
        for name in self.repaints.keys().filter(|n| !project.repaints.contains_key(*n)) {
            self.render.repaint(name, None);
        }
        for (name, path) in &project.repaints {
            if self.repaints.get(name) == Some(path) {
                continue;
            }
            match read_picture(path) {
                Ok(p) => self.render.repaint(name, Some(Arc::new(p))),
                Err(e) => {
                    self.render.repaint(name, None);
                    self.notes.push(Err(format!("The picture for {name} could not be read: {e:#}")));
                }
            }
        }
        self.repaints = project.repaints.clone();
        self.set.stale();
    }

    /// Reads the project's pictures again: one of them was painted over in place.
    pub fn refresh_repaints(&mut self) {
        for name in std::mem::take(&mut self.repaints).keys() {
            self.render.repaint(name, None);
        }
        self.set.stale();
    }

    /// Highest walkable ground at `(x, z)` below `max_y`.
    pub fn floor(&self, x: f32, z: f32, max_y: f32) -> Option<f32> {
        self.render.map_floor_height_at(x, z, max_y)
    }

    /// Brings the selection into view.
    pub fn frame_selection(&mut self, scene: &Scene) {
        let (lo, hi) = match self.selection {
            Selection::Kid => {
                let Some(k) = scene.active_kid() else { return };
                let at = Vec3::from(k.at.offset);
                self.camera.target = at + Vec3::Y * 7.8 * k.at.scale;
                self.camera.distance = 30.0 * k.at.scale.max(0.4);
                return;
            }
            Selection::Prop(_) | Selection::Piece(_) => {
                let mut of: Vec<usize> = self.chosen();
                of.extend(self.set.index_of(self.selection));
                let bounds = self.render.map_layer_world_bounds().into_iter().filter(|(l, ..)| of.contains(l)).map(|(_, lo, hi)| (lo, hi));
                let Some(all) = bounds.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) else { return };
                all
            }
        };
        self.frame(lo, hi);
    }

    /// Brings a box into view.
    pub fn frame(&mut self, lo: Vec3, hi: Vec3) {
        self.camera.target = (lo + hi) * 0.5;
        // Far enough that a ball round the box fits the narrower way of the view, with a margin.
        let half = (self.camera.fov_deg.to_radians() * 0.5).clamp(0.1, 1.4);
        self.camera.distance = ((hi - lo).length() * 0.5 / half.tan() * 1.15).clamp(6.0, 900.0);
    }
}

pub fn size_of(height: f32, tiny: bool) -> AvatarSize {
    if tiny { AvatarSize::chibi() } else { AvatarSize { height, build: 0.0 } }
}

pub fn camera_of(c: &SceneCamera) -> OrbitCamera {
    OrbitCamera {
        yaw: c.yaw,
        pitch: c.pitch,
        distance: c.distance,
        target: Vec3::from(c.target),
        fov_deg: c.fov_deg,
        ..OrbitCamera::default()
    }
}

pub fn saved_camera(c: &OrbitCamera) -> SceneCamera {
    SceneCamera { yaw: c.yaw, pitch: c.pitch, distance: c.distance, target: c.target.to_array(), fov_deg: c.fov_deg }
}

/// An RGBA picture from a PNG.
fn read_picture(path: &std::path::Path) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    data::image::decode_png_rgba(&std::fs::read(path)?)
}

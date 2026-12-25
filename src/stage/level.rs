//! What a scene's set is made of: its props, and the pieces of the Sky level it uses.

use super::exchange::Imports;
use super::{Selection, Stage};
use crate::core::project::{LevelRef, PieceMove, Project, Scene};
use crate::core::jobs::{Job, Jobs};
use crate::core::Library;
use egui_wgpu::RenderState;
use glam::Vec3;
use data::scene::{LEVEL_SCALE, MapMeshPlacement};
use render::stage::{PreparedLevel, maps};
use std::collections::{BTreeMap, BTreeSet};

/// The set of one scene as the renderer knows it.
#[derive(Default)]
pub struct Set {
    pub(super) scene: u64,
    level: Option<Level>,
    /// Props, then level pieces, as they were last given to the renderer.
    composed: Vec<MapMeshPlacement>,
    /// What `composed` was made from.
    from: Option<Composed>,
}

/// What a list for the renderer was made from: props, hidden and moved pieces, stage and bare.
type Composed = (Vec<MapMeshPlacement>, BTreeSet<usize>, BTreeMap<usize, PieceMove>, String, bool);

struct Level {
    id: String,
    state: State,
}

enum State {
    Loading(Job<PreparedLevel>),
    Ready { pieces: Vec<MapMeshPlacement>, origin: [f32; 3], spawn: Option<[f32; 3]>, settled: bool },
    Failed(String),
}

impl Set {
    pub(super) fn of(scene: u64) -> Self {
        Self { scene, ..Self::default() }
    }

    /// Pieces of the loaded level, in load order; `LevelRef::hidden` counts in the same order.
    pub fn pieces(&self) -> &[MapMeshPlacement] {
        match &self.level {
            Some(Level { state: State::Ready { pieces, .. }, .. }) => pieces,
            _ => &[],
        }
    }

    /// Why the scene's level is not there.
    pub fn failed(&self) -> Option<&str> {
        match &self.level {
            Some(Level { state: State::Failed(e), .. }) => Some(e),
            _ => None,
        }
    }

    /// The running load: progress 0 to 1 and what it is doing.
    pub fn loading(&self) -> Option<(f32, String)> {
        match &self.level {
            Some(Level { state: State::Loading(j), .. }) => Some((j.progress.fraction(), j.progress.stage())),
            _ => None,
        }
    }

    pub fn cancel_loading(&self) {
        if let Some(Level { state: State::Loading(j), .. }) = &self.level {
            j.cancel();
        }
    }

    /// The loaded level's world point at the scene's origin, and the game's own start there.
    pub(super) fn start(&self) -> Option<([f32; 3], Option<[f32; 3]>)> {
        match &self.level {
            Some(Level { state: State::Ready { origin, spawn, .. }, .. }) => Some((*origin, *spawn)),
            _ => None,
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(&self.level, Some(Level { state: State::Ready { .. }, .. }))
    }

    /// The renderer's list and whether it differs from last time.
    pub(super) fn compose(&mut self, scene: &Scene, imports: &Imports, stage: &str, bare: bool) -> bool {
        let (none, still) = (BTreeSet::new(), BTreeMap::new());
        let hidden = scene.level.as_ref().map_or(&none, |l| &l.hidden);
        let moved = scene.level.as_ref().map_or(&still, |l| &l.moved);
        if let Some((props, h, m, s, b)) = &self.from
            && *b == bare
            && s == stage
            && h == hidden
            && m == moved
            && *props == scene.props
        {
            return false;
        }
        self.composed.clear();
        if !bare {
            let shown = |g: &Option<String>| group_shown(scene, g.as_deref());
            self.composed.extend(scene.props.iter().map(|p| MapMeshPlacement {
                visible: p.visible && shown(&p.group_id),
                surface: p.surface.or_else(|| imports.surface(&p.mesh_name)),
                ..p.clone()
            }));
        }
        let pieces = match &self.level {
            Some(Level { state: State::Ready { pieces, .. }, .. }) => pieces.as_slice(),
            _ => &[],
        };
        self.composed.extend(pieces.iter().enumerate().map(|(i, p)| {
            let p = match moved.get(&i) {
                Some(m) if movable(p) => m.apply(p),
                _ => p.clone(),
            };
            MapMeshPlacement { visible: !bare && !hidden.contains(&i), ..p }
        }));
        self.from = Some((scene.props.clone(), hidden.clone(), moved.clone(), stage.to_owned(), bare));
        true
    }

    pub(super) fn composed(&self) -> &[MapMeshPlacement] {
        &self.composed
    }

    /// A level stands but its pieces have not been given to the renderer.
    pub(super) fn needs_composing(&self) -> bool {
        self.from.is_none()
    }

    /// Hands the list to the renderer again at the next frame.
    pub(super) fn stale(&mut self) {
        self.from = None;
    }

    /// Where a selected thing is in the renderer's list.
    pub fn index_of(&self, s: Selection) -> Option<usize> {
        let props = self.composed.len() - self.pieces().len().min(self.composed.len());
        match s {
            Selection::Kid => None,
            Selection::Prop(i) => (i < props).then_some(i),
            Selection::Piece(i) => (i < self.pieces().len()).then_some(props + i),
        }
    }

    /// The thing at `i` of the renderer's list.
    pub(super) fn selection_at(&self, i: usize) -> Selection {
        let props = self.composed.len() - self.pieces().len().min(self.composed.len());
        if i < props { Selection::Prop(i) } else { Selection::Piece(i - props) }
    }
}

/// A placed object of the level, which can be moved. Terrain and cloud banks are drawn as one
/// with the ground around them and stay where they are.
pub fn movable(p: &MapMeshPlacement) -> bool {
    matches!(p.level_piece, Some(data::scene::LevelPiece::Object(_)))
}

/// Whether a group and everything above it is shown.
pub fn group_shown(scene: &Scene, id: Option<&str>) -> bool {
    let mut id = id;
    // Depth-limited: a damaged file could make groups contain each other.
    for _ in 0..32 {
        let Some(g) = id.and_then(|i| scene.groups.iter().find(|g| g.id == i)) else { return true };
        if !g.visible {
            return false;
        }
        id = g.parent_id.as_deref();
    }
    true
}

impl Stage {
    /// Starts, swaps or drops the level so it matches the scene's.
    pub(super) fn follow_level(&mut self, gpu: &RenderState, lib: &Library, scene: &Scene, ctx: &egui::Context, jobs: &mut Jobs) {
        let Some(want) = &scene.level else {
            if self.set.level.take().is_some() {
                self.render.level.clear();
                self.render.forget_meshes(|k| k.starts_with("terrain:") || k.starts_with("clouds:"));
                self.set.stale();
            }
            return;
        };
        let same = self.set.level.as_ref().is_some_and(|l| {
            l.id == want.id
                && match (&l.state, want.origin) {
                    (State::Ready { origin, .. }, Some(o)) => *origin == o,
                    _ => true,
                }
        });
        if !same {
            let Some(job) = load(gpu, lib, want, ctx, jobs) else { return };
            let state = match job {
                Ok(j) => State::Loading(j),
                Err(e) => State::Failed(e),
            };
            self.set.level = Some(Level { id: want.id.clone(), state });
            return;
        }
        let Some(level) = &mut self.set.level else { return };
        let State::Loading(job) = &mut level.state else { return };
        let Some(done) = job.poll() else { return };
        level.state = match done {
            Ok(mut l) => {
                let pieces = std::mem::take(&mut l.placements);
                let (origin, spawn) = (l.origin, l.spawn);
                self.render.adopt_level(l);
                State::Ready { pieces, origin, spawn, settled: false }
            }
            Err(e) => {
                let cancelled = job.progress.is_cancelled();
                let text = if cancelled { "Loading was stopped.".to_owned() } else { format!("{e:#}") };
                if !cancelled {
                    self.notes.push(Err(format!("The level could not be loaded: {e:#}")));
                }
                State::Failed(text)
            }
        };
        self.set.stale();
    }

    /// Where the game puts a player who arrives in the level on the stage.
    pub fn start_spot(&self) -> Option<[f32; 3]> {
        let (_, spawn) = self.set.start()?;
        find_spawn_point(|x, z, y| self.render.map_floor_height_at(x, z, y), spawn).or(spawn)
    }

    /// Objects of the level on the stage: the game's name for the mesh, and the box around it.
    pub fn things(&self) -> Vec<(String, Vec3, Vec3)> {
        let all = self.set.composed();
        let boxes = self.render.map_layer_world_bounds();
        let name = |i: usize| all.get(i).filter(|p| p.level_piece.is_some() && p.visible && !is_backdrop(&p.mesh_name)).map(|p| p.mesh_name.clone());
        boxes.into_iter().filter_map(|(i, lo, hi)| Some((name(i)?, lo, hi))).collect()
    }

    /// The level's world point at the origin of the scene on the stage.
    pub fn level_origin(&self) -> Option<[f32; 3]> {
        self.set.start().map(|s| s.0)
    }

    /// Tries a level again after it failed.
    pub fn retry_level(&mut self) {
        self.set.level = None;
    }

    /// Once a new level stands, puts the kids on its ground. Returns true when it changed the
    /// project, which belongs to the step that asked for the level.
    pub fn settle_level(&mut self, project: &mut Project) -> bool {
        let open = project.open;
        let Some(scene) = project.scenes.iter_mut().find(|s| s.id == self.set.scene) else { return false };
        if self.set.from.is_none() {
            return false;
        }
        let Some(Level { state: State::Ready { origin, spawn, settled, .. }, .. }) = &mut self.set.level else { return false };
        if std::mem::replace(settled, true) {
            return false;
        }
        let (origin, spawn) = (*origin, *spawn);
        let Some(level) = &mut scene.level else { return false };
        if level.origin.is_some() {
            return false;
        }
        level.origin = Some(origin);
        if level.keep_places {
            return true;
        }
        let spot = find_spawn_point(|x, z, y| self.render.map_floor_height_at(x, z, y), spawn);
        let [x, y, z] = spot.or(spawn).unwrap_or_default();
        // All kids move by the same amount, so a group keeps its arrangement.
        let from = scene.active_kid().map_or(Vec3::ZERO, |k| Vec3::from(k.at.offset));
        let by = Vec3::new(x, y, z) - from;
        for k in &mut scene.kids {
            let p = Vec3::from(k.at.offset) + by;
            k.at.offset = p.to_array();
            if let Some(fy) = self.render.map_floor_height_at(p.x, p.z, p.y + 6.0) {
                k.at.offset[1] = fy;
            }
        }
        for p in &mut scene.props {
            p.offset = (Vec3::from(p.offset) + by).to_array();
        }
        if open == scene.id {
            self.selection = Selection::Kid;
            self.camera.target = Vec3::new(x, y + 7.8, z);
            self.camera.distance = 40.0;
            self.camera.pitch = self.camera.pitch.max(0.12);
            if let Some(to) = self.come_in(Vec3::new(x, y, z)) {
                let by = to - Vec3::new(x, y, z);
                let offsets = scene.kids.iter_mut().map(|k| &mut k.at.offset).chain(scene.props.iter_mut().map(|p| &mut p.offset));
                for o in offsets {
                    *o = (Vec3::from(*o) + by).to_array();
                }
            }
        }
        if spot.is_none() {
            self.notes.push(Ok("No ground was found near the start, so the kid stands at the level's centre".into()));
        }
        true
    }
}

/// `None` while the game's files are still being listed.
fn load(gpu: &RenderState, lib: &Library, want: &LevelRef, ctx: &egui::Context, jobs: &mut Jobs) -> Option<Result<Job<PreparedLevel>, String>> {
    let (install, catalog) = (lib.install.clone()?, lib.outfits.clone()?);
    let Some(info) = install.level(&want.id).cloned() else {
        return Some(Err(format!("This copy of Sky has no level called {}.", want.id)));
    };
    let origin = match want.origin {
        Some(p) => maps::LevelOrigin::At(p),
        None if want.keep_places => maps::LevelOrigin::LegacyHub,
        None => maps::LevelOrigin::Spawn,
    };
    let (device, queue, want) = (gpu.device.clone(), gpu.queue.clone(), want.clone());
    let bc = device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
    let label = format!("Loading {}", info.title);
    Some(Ok(Job::start(jobs, ctx, label, move |progress| {
        let loaded = maps::load_sky_level(&install, &info, &catalog, origin, bc, progress)?;
        anyhow::ensure!(!loaded.placements.is_empty(), "it has no pieces");
        PreparedLevel::new(&device, &queue, &want.id, loaded, |i| want.hidden.contains(&i), progress)
    })))
}

/// Where to stand a kid on a freshly loaded level: the ground under the game's own start, else
/// the first ground found going outward from the middle. `floor_at(x, z, max_y)` returns the
/// highest ground below `max_y`. Roofs and the sea bed are too far from the start to count.
pub fn find_spawn_point(floor_at: impl Fn(f32, f32, f32) -> Option<f32>, near: Option<[f32; 3]>) -> Option<[f32; 3]> {
    if let Some([x, y, z]) = near
        && let Some(fy) = floor_at(x, z, y + 0.25 * LEVEL_SCALE).filter(|fy| *fy > y - 1.2 * LEVEL_SCALE)
    {
        return Some([x, fy, z]);
    }
    // In level units: 3 up, 4 down, 8 out in steps of 0.4.
    const MAX_Y: f32 = 3.0 * LEVEL_SCALE;
    const MIN_Y: f32 = -4.0 * LEVEL_SCALE;
    const STEP: f32 = 0.4 * LEVEL_SCALE;
    let try_at = |x: f32, z: f32| floor_at(x, z, MAX_Y).filter(|y| *y > MIN_Y).map(|y| [x, y, z]);
    if let Some(p) = try_at(0.0, 0.0) {
        return Some(p);
    }
    for ring in 1..=20 {
        let r = ring as f32 * STEP;
        let steps = ((r * std::f32::consts::TAU) / STEP).ceil() as usize;
        for i in 0..steps {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            if let Some(p) = try_at(r * a.cos(), r * a.sin()) {
                return Some(p);
            }
        }
    }
    None
}

impl Stage {
    /// The box around some of the level's pieces, as they are drawn now.
    pub fn pieces_box(&self, pieces: &[usize]) -> Option<(Vec3, Vec3)> {
        let of: Vec<usize> = pieces.iter().filter_map(|&i| self.set.index_of(Selection::Piece(i))).collect();
        let bounds = self.render.map_layer_world_bounds().into_iter().filter(|(l, ..)| of.contains(l)).map(|(_, lo, hi)| (lo, hi));
        bounds.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Brings some of the level's pieces into view.
    pub fn frame_pieces(&mut self, pieces: &[usize]) -> bool {
        let Some((lo, hi)) = self.pieces_box(pieces) else { return false };
        self.frame(lo, hi);
        true
    }

    /// Stands the active kid on the ground beside a piece, on the side the camera is on and
    /// facing it, and brings both into view.
    pub fn take_kid_to(&mut self, project: &mut Project, piece: usize) -> bool {
        let Some((lo, hi)) = self.pieces_box(&[piece]) else { return false };
        let middle = (lo + hi) * 0.5;
        let toward = self.camera.eye() - middle;
        let out = Vec3::new(toward.x, 0.0, toward.z).normalize_or(Vec3::Z);
        let reach = ((hi.x - lo.x).abs().max((hi.z - lo.z).abs()) * 0.5).min(400.0);
        let at = middle + out * (reach + 6.0);
        // The ground below the top of the piece, so that a kid by a tree does not end up on it.
        let y = self.render.map_floor_height_at(at.x, at.z, hi.y.max(lo.y + 2.0) + 15.0).unwrap_or(lo.y);
        let Some(k) = project.scene_mut().active_kid_mut() else { return false };
        let face = -out;
        k.at.offset = [at.x, y, at.z];
        k.at.yaw_deg = (-face.x).atan2(-face.z).to_degrees();
        (k.at.pitch_deg, k.at.roll_deg) = (0.0, 0.0);
        let scale = k.at.scale.max(0.4);
        self.camera.target = Vec3::new(at.x, y, at.z).lerp(middle, 0.35) + Vec3::Y * 7.8 * scale;
        self.camera.distance = ((hi - lo).length() * 0.9).clamp(30.0 * scale, 400.0);
        true
    }
}

/// Sky, clouds, terrain and distant hills: scenery, not things to pick.
pub fn is_backdrop(mesh: &str) -> bool {
    if mesh.starts_with("outfit:") || mesh.starts_with(super::exchange::IMPORT_PREFIX) {
        return false;
    }
    if mesh.starts_with("terrain:") {
        return true;
    }
    let lower = mesh.rsplit(['/', '\\']).next().unwrap_or(mesh).to_ascii_lowercase();
    lower.starts_with("sky") || ["cloud", "skydome", "skybox", "distant"].iter().any(|w| lower.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_takes_the_floor_under_the_games_start() {
        let floor = |_x: f32, _z: f32, max_y: f32| [40.0, 1.0].into_iter().find(|y| *y <= max_y);
        assert_eq!(find_spawn_point(floor, Some([5.0, 2.0, 5.0])), Some([5.0, 1.0, 5.0]));
    }

    #[test]
    fn spawn_looks_outward_when_there_is_nothing_in_the_middle() {
        let floor = |x: f32, z: f32, _| (x * x + z * z > 100.0).then_some(0.5);
        let p = find_spawn_point(floor, None).unwrap();
        assert!((p[0].hypot(p[2])) < 16.0 && p[1] == 0.5);
        assert_eq!(find_spawn_point(|_, _, _| None, None), None);
    }
}

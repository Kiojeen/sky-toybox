//! A loaded Sky level drawn the way the game (and the Sky Map Loader) draws it, by
//! sky-core's level renderer: terrain, materials, baked light, water, clouds, sky, fog and
//! exposure. It renders into the studio's own colour and depth targets first; the studio then
//! draws the kids, props and gizmos over it, depth-tested against the level.
//!
//! The level lives in level units; the studio is [`LEVEL_SCALE`] times larger (see there).
//! Its pieces are also studio placements (`MapMeshPlacement::level_piece`) for the outliner,
//! floor queries and export; hiding or moving one there hides or moves it here.

use data::level_look::LevelLook;
use data::look::MapAtmosphere;
use data::scene::{LEVEL_SCALE, LevelPiece, MapMeshPlacement, level_to_studio};
use crate::camera::OrbitCamera;
use glam::{Mat4, Vec3};
use data::game::env::{EnvZone, Environment};
use data::game::flames;
use data::game::events::{self, LevelEvent};
use data::game::timeline::{Character, Timeline};
use data::game::terrain::TerrainKind;
use crate::level::scene::{SceneData, event_state};
use crate::level::light_field::{LightField, LocalLight};
use crate::level::{Caster, FrameInput, FrameMode, HostTarget, LevelRenderer};

/// Near plane of the level camera, in level units (the studio's 0.2).
const LEVEL_NEAR: f32 = 0.2 / LEVEL_SCALE;
/// Level surfaces are written in front of this host depth, so the studio's backdrop (drawn
/// at 0.9999) can still show through a transparent sky without covering distant hills.
const MAX_SURFACE_DEPTH: f32 = 0.99985;

/// The studio's frame targets the level is drawn into.
pub struct LevelTarget<'a> {
    pub color: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub depth: &'a wgpu::TextureView,
    pub depth_format: wgpu::TextureFormat,
    pub samples: u32,
    pub size: [u32; 2],
}

/// How to draw one frame.
pub struct LevelFrame<'a> {
    pub camera: &'a OrbitCamera,
    pub aspect: f32,
    /// Seconds since the studio started (water and cloud motion).
    pub time: f32,
    /// Hold exposure adaptation (captures and their tiles must match).
    pub frozen: bool,
    /// Leave the sky transparent (transparent background).
    pub transparent_sky: bool,
    /// The studio's exposure on top of the level's own.
    pub exposure: f32,
    /// Those whose shadow falls on it, in the level's metres (see [`LevelLayer::to_level`]).
    pub casters: &'a [Caster],
}

pub struct LevelLayer {
    /// Smooth the level's edges: over time in the viewport, by averaging in captures.
    pub antialias: bool,
    /// Expose each capture for its own picture instead of holding the viewport's exposure. For
    /// films, whose frames must depend on the film alone; off, so that the tiles of one picture
    /// match.
    pub meter_captures: bool,
    /// Films: every frame, shown or written, is exposed for itself at once when the look adapts
    /// exposure, and holds it when the look does not. So the Film section shows what an export
    /// writes.
    pub film: bool,
    /// The light asked for, and what is shown.
    pub look: LevelLook,
    bc_supported: bool,
    renderer: Option<LevelRenderer>,
    level: Option<Loaded>,
}

struct Loaded {
    /// Level id and the world point at the studio origin.
    id: String,
    origin: [f32; 3],
    env: Environment,
    zones: Vec<EnvZone>,
    presets: Vec<(String, Environment)>,
    events: Vec<LevelEvent>,
    places: Vec<Option<EventPlace>>,
    timelines: Vec<Timeline>,
    characters: Vec<Character>,
    /// What a playing timeline has switched, by level object and by area: on or off.
    forced: std::collections::HashMap<usize, bool>,
    forced_areas: Vec<(usize, bool)>,
    /// Scene objects a playing timeline has moved, with their models (level space), and whether
    /// those are yet to be given to the renderer.
    carried: std::collections::HashMap<usize, Mat4>,
    carried_new: bool,
    /// The scene objects of each level object, in order.
    drawn_as: std::collections::HashMap<usize, Vec<usize>>,
    /// Per scene object: its index in the level and whether the level starts with it.
    starts: Vec<(usize, bool)>,
    /// Objects of the level, drawn or not.
    level_objects: usize,
    to_level: Mat4,
    /// Each scene object's own model (level space).
    object_models: Vec<Mat4>,
    /// Terrain layers drawn as cloud banks (hidden with [`LevelPiece::Clouds`]).
    cloud_layers: Vec<usize>,
    layer_count: usize,
    /// Scene objects that are a flame, and the candle each burns on if it has one. Flames have no
    /// mesh file and so no placement of their own.
    flames: Vec<(usize, Option<usize>)>,
    /// Scene objects that are the picture in a gate. They are no piece of the set, so they follow
    /// whether any piece is shown.
    portals: Vec<usize>,
    hidden: Vec<bool>,
    hidden_layers: Vec<bool>,
    /// Whether any piece is shown; with none (all hidden, e.g. a subject-only capture) the
    /// level and its sky are not drawn at all.
    any_shown: bool,
    /// Whether `sync_pieces` ran since the upload.
    synced: bool,
    last_time: Option<f32>,
    light: std::sync::Arc<LightField>,
    /// Light asked for before, by place: props stand still, and the field takes a while to ask.
    lights: std::collections::HashMap<[u32; 3], LocalLight>,
}

/// What there is to choose in a level.
pub struct LevelChoices<'a> {
    /// Areas with a light of their own.
    pub areas: usize,
    /// The distinct ones, by name.
    pub presets: &'a [(String, Environment)],
    pub events: &'a [LevelEvent],
    /// For each event, where most of what it changes is.
    pub places: &'a [Option<EventPlace>],
}

/// Where an event is to be seen, in studio space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventPlace {
    pub min: Vec3,
    pub max: Vec3,
}

impl Loaded {
    /// The first drawn scene object of a group of level objects.
    fn lead(&self, objects: &[usize]) -> Option<usize> {
        objects.iter().find_map(|o| self.drawn_as.get(o)?.first().copied())
    }

    fn light_at(&self, look: &LevelLook, p: Vec3) -> Environment {
        let mut zones = events::areas(&self.zones, &self.events, |e| look.is_running(e));
        for &(area, lit) in &self.forced_areas {
            if zones.get(area).is_some_and(|z| z.enabled != lit) {
                zones.to_mut()[area].enabled = lit;
            }
        }
        look.environment_in(&self.id, &self.env, &zones, &self.presets, p)
    }

    /// Per scene object: what the user hid, then what the running events bring and take away.
    fn hidden_now(&self, look: &LevelLook) -> Vec<bool> {
        let state = event_state(&self.events, self.level_objects, |e| look.is_running(e));
        let one = |(&hidden, &(object, starts)): (&bool, &(usize, bool))| match self.forced.get(&object).copied().or(state.get(object).copied().flatten()) {
            Some(false) => true,
            Some(true) if !starts => false,
            _ if starts => hidden,
            _ => !look.every_event,
        };
        self.hidden.iter().zip(&self.starts).map(one).collect()
    }
}

impl LevelLayer {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            antialias: true,
            meter_captures: false,
            film: false,
            look: LevelLook::default(),
            bc_supported: device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            renderer: None,
            level: None,
        }
    }

    /// Whether the GPU takes BC textures as they are (pass to `scene::load`).
    pub fn bc_supported(&self) -> bool {
        self.bc_supported
    }

    /// Uploads level `id` (`scene`), whose world point `origin` sits at the studio origin.
    /// Its pieces are all shown until [`Self::sync_pieces`] says otherwise.
    pub fn set_level(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &SceneData,
        id: &str,
        origin: [f32; 3],
    ) -> anyhow::Result<()> {
        self.clear();
        let bc = self.bc_supported;
        let renderer = self.renderer.get_or_insert_with(|| LevelRenderer::new(device, bc));
        renderer.upload_scene(device, queue, scene)?;
        let to_studio = level_to_studio(Vec3::from(origin));
        let (cloud_layers, layer_count) = match &scene.terrain {
            Some(t) => (
                t.layers.iter().enumerate().filter(|(_, l)| l.def.kind == TerrainKind::Cloud).map(|(i, _)| i).collect(),
                t.layers.len(),
            ),
            None => (Vec::new(), 0),
        };
        self.level = Some(Loaded {
            id: id.to_string(),
            origin,
            env: scene.level.env.clone(),
            zones: scene.level.env_zones.clone(),
            presets: scene.level.env_presets.clone(),
            events: scene.level.events.clone(),
            places: scene.level.events.iter().map(|e| place_of(scene, e, to_studio)).collect(),
            timelines: scene.level.timelines.clone(),
            characters: scene.level.characters.clone(),
            forced: Default::default(),
            forced_areas: Vec::new(),
            carried: Default::default(),
            carried_new: false,
            drawn_as: scene.objects.iter().enumerate().fold(Default::default(), |mut m: std::collections::HashMap<usize, Vec<usize>>, (i, o)| {
                m.entry(o.object).or_default().push(i);
                m
            }),
            starts: scene.objects.iter().map(|o| (o.object, scene.level.objects[o.object].enabled)).collect(),
            level_objects: scene.level.objects.len(),
            to_level: to_studio.inverse(),
            object_models: scene.objects.iter().map(|o| scene.level.objects[o.object].transform).collect(),
            cloud_layers,
            layer_count,
            flames: flames_of(scene),
            portals: scene.objects.iter().enumerate().filter(|(_, o)| scene.level.objects[o.object].mesh == data::game::level::PORTAL_CARD).map(|(i, _)| i).collect(),
            hidden: vec![false; scene.objects.len()],
            hidden_layers: vec![false; layer_count + 1],
            any_shown: true,
            synced: false,
            last_time: None,
            light: scene.light.clone(),
            lights: Default::default(),
        });
        Ok(())
    }

    /// Drops the level and its GPU memory.
    pub fn clear(&mut self) {
        self.level = None;
        if let Some(r) = self.renderer.as_mut() {
            r.clear_scene();
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.level.is_some()
    }

    /// The uploaded level's id and origin.
    pub fn loaded(&self) -> Option<(&str, [f32; 3])> {
        self.level.as_ref().map(|l| (l.id.as_str(), l.origin))
    }

    /// The average luminance the level's picture is exposed for now.
    pub fn adapted_luminance(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<f32> {
        self.renderer.as_ref().filter(|_| self.is_loaded())?.adapted_luminance(device, queue).ok()
    }

    /// Whether [`Self::sync_pieces`] has to run even if the placements did not change.
    pub fn needs_sync(&self) -> bool {
        self.level.as_ref().is_some_and(|l| !l.synced)
    }

    /// Follows the studio's level placements: hidden (or deleted) pieces are not drawn, and
    /// moved objects move. With no level placement left nothing is drawn (the app unloads
    /// the level itself).
    pub fn sync_pieces(&mut self, queue: &wgpu::Queue, placements: &[MapMeshPlacement]) {
        let Some(level) = self.level.as_mut() else {
            return;
        };
        level.synced = true;
        level.hidden.fill(true);
        level.hidden_layers.fill(true);
        let mut models: Vec<Option<Mat4>> = vec![None; level.object_models.len()];
        for p in placements {
            let Some(piece) = p.level_piece else {
                continue;
            };
            if !p.visible {
                continue;
            }
            match piece {
                LevelPiece::Terrain(i) => {
                    if let Some(h) = level.hidden_layers.get_mut(i) {
                        *h = false;
                    }
                }
                LevelPiece::Clouds => {
                    for &i in &level.cloud_layers {
                        level.hidden_layers[i] = false;
                    }
                    level.hidden_layers[level.layer_count] = false;
                }
                LevelPiece::Object(i) => {
                    if let Some(h) = level.hidden.get_mut(i) {
                        *h = false;
                        models[i] = moved(p).then(|| placement_model(p)).flatten();
                    }
                }
            }
        }
        let anything = level.hidden.iter().chain(&level.hidden_layers).any(|h| !h);
        for &(flame, candle) in &level.flames {
            level.hidden[flame] = !anything || candle.is_some_and(|c| level.hidden[c]);
            if let Some((c, m)) = candle.and_then(|c| Some((c, models[c]?))) {
                // Along with a candle that was moved.
                models[flame] = Some(m * level.object_models[c].inverse() * level.object_models[flame]);
            }
        }
        for &p in &level.portals {
            level.hidden[p] = !anything;
        }
        level.any_shown = level.hidden.iter().chain(&level.hidden_layers).any(|h| !h);
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        for (i, studio) in models.into_iter().enumerate() {
            let own = level.object_models[i];
            let model = level.carried.get(&i).copied().unwrap_or_else(|| studio.map_or(own, |m| level.to_level * m));
            renderer.set_object_model(queue, i, model);
        }
        level.carried_new = false;
    }

    /// Whether a frame would show any of it.
    pub fn is_shown(&self) -> bool {
        self.level.as_ref().is_some_and(|l| l.any_shown)
    }

    /// From the studio to the level's own metres.
    pub fn to_level(&self) -> Mat4 {
        self.level.as_ref().map_or(Mat4::IDENTITY, |l| l.to_level)
    }

    /// The baked light at the studio point `at`.
    pub fn local_light(&mut self, at: Vec3) -> LocalLight {
        let Some(level) = self.level.as_mut() else { return LocalLight::OPEN };
        if level.lights.len() > 4096 {
            level.lights.clear();
        }
        let (field, p) = (&level.light, level.to_level.transform_point3(at));
        *level.lights.entry(at.to_array().map(f32::to_bits)).or_insert_with(|| field.at(p))
    }

    /// What shaders need to light their own things as the last frame was lit: its uniforms and
    /// the exposure.
    pub(crate) fn bindings(&self) -> Option<(&wgpu::Buffer, &wgpu::TextureView)> {
        self.renderer.as_ref().map(|r| (r.frame_buffer(), r.exposure_view()))
    }

    /// The level's light where the studio point `at` is, for the "Map Matched" lighting.
    pub fn atmosphere(&self, at: Vec3) -> Option<MapAtmosphere> {
        let level = self.level.as_ref()?;
        Some(atmosphere_of(&level.light_at(&self.look, level.to_level.transform_point3(at))))
    }

    /// What the loaded level offers to choose from.
    pub fn choices(&self) -> Option<LevelChoices<'_>> {
        let l = self.level.as_ref()?;
        Some(LevelChoices { areas: l.zones.iter().filter(|z| z.enabled).count(), presets: &l.presets, events: &l.events, places: &l.places })
    }

    /// The loaded level's timelines.
    pub fn timelines(&self) -> &[Timeline] {
        self.level.as_ref().map_or(&[], |l| &l.timelines)
    }

    /// The loaded level's characters, for the timelines that move them.
    pub fn characters(&self) -> &[Character] {
        self.level.as_ref().map_or(&[], |l| &l.characters)
    }

    /// Shows and hides objects of the level (indices into its objects) and lights or darkens areas,
    /// over what its events and the user say, as a playing timeline has them. Empty lists give the
    /// level back as it was.
    pub fn force(&mut self, objects: &[(usize, bool)], areas: &[(usize, bool)]) {
        if let Some(l) = self.level.as_mut() {
            l.forced = objects.iter().copied().collect();
            l.forced_areas = areas.to_vec();
        }
    }

    /// The model (level space) of the object of the group `objects` that stands for all of it, as
    /// the level places it: the first that is drawn. `None` when none of them is.
    pub fn group_model(&self, objects: &[usize]) -> Option<Mat4> {
        let l = self.level.as_ref()?;
        l.lead(objects).map(|i| l.object_models[i])
    }

    /// Moves groups of objects of the level (indices into its objects) where a playing timeline
    /// has them: each group by what takes its [`Self::group_model`] to the model given (level
    /// space), so that the pieces of a door go together. An empty list gives the level back as it
    /// was placed, the user's moves included.
    pub fn carry(&mut self, groups: &[(Vec<usize>, Mat4)]) {
        let Some(l) = self.level.as_mut() else { return };
        let mut carried = std::collections::HashMap::new();
        for (objects, to) in groups {
            let Some(lead) = l.lead(objects) else { continue };
            let by = *to * l.object_models[lead].inverse();
            for &i in objects.iter().filter_map(|o| l.drawn_as.get(o)).flatten() {
                carried.insert(i, by * l.object_models[i]);
            }
        }
        if carried.keys().any(|i| !l.carried.contains_key(i)) || l.carried.keys().any(|i| !carried.contains_key(i)) {
            // Pieces let go of go back to where the placements have them.
            l.synced = false;
        }
        l.carried_new = l.carried_new || carried != l.carried;
        l.carried = carried;
    }

    /// How many drawn objects a timeline has moved.
    pub fn moving(&self) -> usize {
        self.level.as_ref().map_or(0, |l| l.carried.len())
    }

    /// Whether a timeline has switched anything.
    pub fn is_forced(&self) -> bool {
        self.level.as_ref().is_some_and(|l| !l.forced.is_empty() || !l.forced_areas.is_empty())
    }

    /// Height and direction of the sun at the studio point `at`, degrees.
    pub fn sun(&self, look: &LevelLook, at: Vec3) -> Option<(f32, f32)> {
        let level = self.level.as_ref()?;
        let env = level.light_at(look, level.to_level.transform_point3(at));
        Some((env.sun_elevation, env.sun_azimuth))
    }

    /// Draws the level into `target` (clearing it) when one is loaded and any of it is shown.
    /// Returns whether it drew; if so the studio draws over it with `LoadOp::Load`.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &LevelTarget,
        frame: &LevelFrame,
    ) -> bool {
        let (Some(level), Some(renderer)) = (self.level.as_mut(), self.renderer.as_mut()) else {
            return false;
        };
        if !level.any_shown {
            return false;
        }
        if level.carried_new {
            for (&i, &model) in &level.carried {
                renderer.set_object_model(queue, i, model);
            }
            level.carried_new = false;
        }
        let camera = frame.camera;
        let eye = level.to_level.transform_point3(camera.eye());
        let look_at = level.to_level.transform_point3(camera.target);
        let view = camera.roll() * Mat4::look_at_rh(eye, look_at, Vec3::Y);
        let proj = camera.projection_with(frame.aspect, |fov, aspect| {
            Mat4::perspective_infinite_reverse_rh(fov, aspect, LEVEL_NEAR)
        });
        let dt = match level.last_time {
            Some(t) if !frame.frozen => (frame.time - t).clamp(0.0, 0.5),
            _ => 0.0,
        };
        if !frame.frozen {
            level.last_time = Some(frame.time);
        }
        let look = &self.look;
        let env = level.light_at(look, eye);
        let hidden = level.hidden_now(look);
        let derived = env.derived_at(eye.y);
        let input = FrameInput {
            view,
            proj,
            eye,
            env: &derived,
            atmosphere_density: env.atmosphere_density,
            sun_size: env.sun_size,
            sun_intensity: env.sun_intensity,
            fog_density: env.fog_density_uniform(),
            fog_height: env.fog_height,
            time: frame.time,
            dt,
            mode: if frame.frozen {
                FrameMode::Still { samples: if self.antialias { still_samples(target.size) } else { 1 } }
            } else {
                FrameMode::Live
            },
            auto_exposure: if frame.frozen && !self.film { self.meter_captures } else { look.auto_exposure },
            exposure_at_once: self.film,
            taa: self.antialias,
            // A cropped capture is one tile of a picture: tiles only match when none of them
            // reflects its own part of the screen.
            screen_reflections: !(frame.frozen && camera.crop.is_some()),
            undulation: env.undulation_scale,
            exposure: env.exposure * frame.exposure,
            bloom: env.bloom,
            bloom_over: env.bloom_over,
            cheap_fog: env.cheap_fog,
            fog: look.fog,
            // `hidden` has the last word on what an event brings.
            show_disabled: true,
            show_clouds: look.clouds,
            show_water: look.water,
            show_terrain: look.terrain,
            show_plants: look.plants,
            hidden: &hidden,
            hidden_layers: &level.hidden_layers,
            selected: &[],
            casters: frame.casters,
        };
        let host = HostTarget {
            color: target.color,
            format: target.format,
            depth: target.depth,
            depth_format: target.depth_format,
            sample_count: target.samples,
            size: target.size,
            depth_proj: camera.projection(frame.aspect),
            units_per_level: LEVEL_SCALE,
            transparent_sky: frame.transparent_sky,
            max_surface_depth: MAX_SURFACE_DEPTH,
            // The studio's shaders write display values (see `srgb_byte_lut`).
            encoded_output: true,
        };
        renderer.render_into(device, queue, encoder, &input, &host)
    }
}

/// Passes to average for a capture of this size: 8 up to 1080p, fewer for larger ones. They all
/// go to the GPU at once, and drivers reset a GPU that is busy for several seconds.
fn still_samples([w, h]: [u32; 2]) -> u32 {
    const PIXELS: u64 = 16 << 20;
    (PIXELS / (w as u64 * h as u64).max(1)).clamp(1, 8) as u32
}

/// Whether the user moved, turned or scaled a level placement away from where the level has it.
fn moved(p: &MapMeshPlacement) -> bool {
    let at = p.world_matrix.map(|m| [m[12], m[13], m[14]]);
    at != Some(p.offset) || p.scale != 1.0 || p.rot_x_deg != 0.0 || p.rot_y_deg != 0.0 || p.rot_z_deg != 0.0
}

/// The model a level placement asks for (studio space), as the map renderer places it.
fn placement_model(p: &MapMeshPlacement) -> Option<Mat4> {
    crate::stage::world_matrix_model(p)
}

/// Linear colour scaled so its brightest channel is at most `max`, as sRGB.
fn srgb_capped(c: Vec3, max: f32) -> [f32; 3] {
    let c = c.max(Vec3::ZERO);
    let m = c.max_element();
    let c = if m > max { c * (max / m) } else { c };
    c.to_array().map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

/// The box around the things an event changes. They can be all over the level: then it is that of the
/// ones nearest to the middle one of them.
fn place_of(scene: &SceneData, e: &LevelEvent, to_studio: Mat4) -> Option<EventPlace> {
    const NEAR: f32 = 25.0;
    let changed = |o: usize| if scene.level.objects[o].enabled { e.hide.binary_search(&o) } else { e.show.binary_search(&o) }.is_ok();
    let mut boxes: Vec<(Vec3, Vec3)> = scene.objects.iter().filter(|o| changed(o.object)).map(|o| (o.world_min, o.world_max)).collect();
    if boxes.is_empty() {
        let areas = e.light.iter().chain(&e.unlight).filter_map(|a| scene.level.env_zones.get(*a));
        boxes = areas.map(|z| z.to_local.inverse().w_axis.truncate()).map(|m| (m - Vec3::splat(10.0), m + Vec3::splat(10.0))).collect();
    }
    let middle = |b: &(Vec3, Vec3)| (b.0 + b.1) * 0.5;
    let centre = |axis: usize| {
        let mut all: Vec<f32> = boxes.iter().map(|b| middle(b)[axis]).collect();
        all.sort_by(f32::total_cmp);
        all.get(all.len() / 2).copied()
    };
    let typical = Vec3::new(centre(0)?, centre(1)?, centre(2)?);
    let far = |a: &&(Vec3, Vec3), b: &&(Vec3, Vec3)| middle(a).distance(typical).total_cmp(&middle(b).distance(typical));
    let at = middle(boxes.iter().min_by(far)?);
    let around = boxes.iter().filter(|b| middle(b).distance(at) < NEAR);
    let (lo, hi) = around.fold((at, at), |(lo, hi), b| (lo.min(b.0.max(at - NEAR)), hi.max(b.1.min(at + NEAR))));
    let (a, b) = (to_studio.transform_point3(lo), to_studio.transform_point3(hi));
    Some(EventPlace { min: a.min(b), max: a.max(b) })
}

fn flames_of(scene: &SceneData) -> Vec<(usize, Option<usize>)> {
    let shader = |o: usize| scene.level.objects[o].shader.as_str();
    let by_object: std::collections::HashMap<usize, usize> = scene.objects.iter().enumerate().map(|(i, o)| (o.object, i)).collect();
    // The level lists the flame of a candle right after the candle.
    let candle = |o: usize| o.checked_sub(1).filter(|c| shader(*c) == flames::CANDLE).and_then(|c| by_object.get(&c).copied());
    scene.objects.iter().enumerate().filter(|(_, o)| shader(o.object) == flames::FLAME).map(|(i, o)| (i, candle(o.object))).collect()
}

/// The studio's light setup from a level environment: the sun as the key light, the sky's
/// average radiance for the sky and fill, the sun's atmosphere colour for the rim.
fn atmosphere_of(env: &Environment) -> MapAtmosphere {
    let d = env.derived();
    // The level's picture is exposed for its surroundings, so a dim sun in a dark level is still
    // a light to see by. The studio's lights are in 0..1.
    let sun = d.sun_color.max(Vec3::splat(1e-6)) * (0.25 / d.surroundings.max(1e-5)).max(1.0);
    let sun = sun / sun.max_element().max(1.0);
    let sky = d.skybox_color.max(d.sky_color);
    let sky_scale = 1.0 / sky.max_element().max(1e-4);
    let sky_top = d.sky_color * sky_scale;
    let sky_bottom = d.skybox_color * sky_scale;
    MapAtmosphere {
        sky_top: srgb_capped(sky_top, 1.0),
        sky_bottom: srgb_capped(sky_bottom, 1.0),
        sun_dir: d.to_sun.to_array(),
        sun_color: srgb_capped(sun, 1.0),
        ambient_color: srgb_capped(d.sky_color * sky_scale * 0.8, 1.0),
        rim_color: srgb_capped(d.atmosphere_sun / d.atmosphere_sun.max_element().max(1e-4), 1.0),
        floor_tint: srgb_capped(sky_bottom * 0.55, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_light_makes_a_sane_studio_setup() {
        let a = atmosphere_of(&Environment::default());
        for c in [a.sky_top, a.sky_bottom, a.sun_color, a.ambient_color, a.rim_color, a.floor_tint] {
            assert!(c.iter().all(|v| (0.0..=1.0).contains(v)), "{c:?}");
        }
        let sun = Vec3::from(a.sun_dir);
        assert!((sun.length() - 1.0).abs() < 1e-3 && sun.y > 0.5, "{sun:?}");
        assert!(a.sun_color.iter().any(|v| *v > 0.9), "the key light is not dim: {:?}", a.sun_color);
    }
}

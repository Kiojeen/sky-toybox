//! The game's world on this app's graphics card: the level from the install, and what the game
//! has put into it since.
//!
//! The section has a level renderer of its own, so looking at the game never changes the
//! project's scene. One level is held at a time: the game needs the card's memory too.

use super::fly::Eye;
use super::light::Lamp;
use super::prefs::LivePrefs;
use super::share::Share;
use crate::core::Cx;
use crate::core::jobs::Job;
use data::game::ktx::{Packed, Upload};
use data::game::flames;
use data::game::level::{Level, Special};
use data::game::{GameInstall, LevelInfo};
use egui_wgpu::RenderState;
use glam::{Mat4, Vec2, Vec3};
use live::world::who::{Sort, sort};
use live::world::{LevelIndex, Moment, Picture, Placed};
use render::level::guests::{Guest, casters, gather};
use render::level::light_field::LightField;
use render::level::scene::{self, SceneData};
use render::level::{Caster, DEPTH_FORMAT, FrameInput, FrameMode, HostTarget, LevelRenderer};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// The colour the picture is kept in: display values, as egui shows them.
const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Looks without it, while the game looks its way, before something switched on counts as gone.
const PATIENCE: u8 = 4;
/// Side of the picture while the game runs on the same card, as a part of the full one.
const COARSE: f32 = 0.7;
/// Beyond this many metres the game leaves out small things of its own accord.
const CLEAR: f32 = 40.0;

/// A level on the card, and what the app still needs to know of it.
pub struct Loaded {
    pub info: LevelInfo,
    pub level: Level,
    /// The light where somebody stands.
    pub light: Arc<LightField>,
    /// In the renderer's order, which is also that of the numbers in a moment.
    pub objects: Vec<Object>,
    pub index: Arc<LevelIndex>,
    pub triangles: usize,
    /// Where the game starts the player, or the middle of the level.
    pub start: Vec3,
    pub middle: Vec3,
}

pub struct Object {
    /// Index into the level's own list.
    pub of_level: usize,
    pub transform: Mat4,
    pub middle: Vec3,
    /// It is there when the level starts.
    pub enabled: bool,
    /// A flame of the level's file, which the game's own takes the place of.
    flame: bool,
    /// Above 0 while the game is known to have it switched on.
    seen: u8,
    moved: bool,
}

/// What a worker hands back: the renderer in any case, and the level if all went well.
struct Fresh {
    renderer: LevelRenderer,
    level: anyhow::Result<Loaded>,
}

#[derive(Default)]
enum Stands {
    #[default]
    Nothing,
    Loading(LevelInfo, Job<Fresh>),
    Ready(Box<Loaded>),
    Failed(String, String),
}

struct Target {
    size: [u32; 2],
    /// The same on the screen.
    points: egui::Vec2,
    colour: wgpu::TextureView,
    depth: wgpu::TextureView,
}

/// Guests on their way to the card.
struct Building {
    rx: Receiver<(SceneData, Vec<Caster>)>,
    keys: Vec<u64>,
}

#[derive(Default)]
pub struct Shown {
    stands: Stands,
    renderer: Option<LevelRenderer>,
    target: Option<Target>,
    pub texture: Option<egui::TextureId>,
    /// Number of the level, so others can tell a new one.
    pub version: u64,
    /// Moment last taken in, by its frame.
    taken: Option<u64>,
    drawn: Vec<bool>,
    hidden: Vec<bool>,
    /// Flames of the level that the game draws itself now, or has put out.
    replaced: Vec<bool>,
    /// Keys of the guests on the card, and the textures there with them.
    guests: Vec<u64>,
    textures: HashSet<String>,
    /// Shadows of the kids among the guests.
    casters: Vec<Caster>,
    building: Option<Building>,
    time: f32,
    /// When the last picture was drawn, in the app's seconds.
    drawn_at: f64,
    pub share: Share,
    /// A picture has been drawn of the level that stands.
    pub pictured: bool,
}

impl Shown {
    pub fn loaded(&self) -> Option<&Loaded> {
        match &self.stands {
            Stands::Ready(l) => Some(l),
            _ => None,
        }
    }

    /// The level that stands or is on its way.
    pub fn id(&self) -> Option<&str> {
        match &self.stands {
            Stands::Nothing => None,
            Stands::Loading(i, _) => Some(&i.id),
            Stands::Ready(l) => Some(&l.info.id),
            Stands::Failed(id, _) => Some(id),
        }
    }

    pub fn loading(&self) -> Option<(&LevelInfo, f32, String)> {
        match &self.stands {
            Stands::Loading(i, j) => Some((i, j.progress.fraction(), j.progress.stage())),
            _ => None,
        }
    }

    pub fn failed(&self) -> Option<&str> {
        match &self.stands {
            Stands::Failed(_, why) => Some(why),
            _ => None,
        }
    }

    pub fn cancel(&self) {
        if let Stands::Loading(_, j) = &self.stands {
            j.cancel();
        }
    }

    /// Lets go of everything on the card.
    pub fn clear(&mut self, gpu: &RenderState) {
        if let Some(t) = self.texture.take() {
            gpu.renderer.write().free_texture(&t);
        }
        *self = Self { version: self.version + 1, ..Self::default() };
    }

    /// Starts on a level. The last picture stays until the new one is there.
    pub fn load(&mut self, cx: &mut Cx, install: Arc<GameInstall>, info: LevelInfo) {
        if let Stands::Loading(_, j) = &self.stands {
            // Its renderer is lost with it, and made again.
            j.cancel();
        }
        let (device, queue) = (cx.gpu.device.clone(), cx.gpu.queue.clone());
        let packed = Packed::of(device.features());
        let held = self.renderer.take();
        let which = info.clone();
        let job = Job::start(cx.jobs, cx.ctx, format!("Loading {}", info.title), move |progress| {
            let mut renderer = held.unwrap_or_else(|| LevelRenderer::new(&device, packed));
            renderer.clear_scene();
            let _ = renderer.set_guests(&device, &queue, None);
            let level = scene::load(&install, &which, packed, progress).and_then(|s| {
                progress.check_cancelled()?;
                renderer.upload_scene(&device, &queue, &s)?;
                Ok(loaded(which, s))
            });
            Ok(Fresh { renderer, level })
        });
        self.stands = Stands::Loading(info, job);
        (self.taken, self.building, self.pictured) = (None, None, false);
        self.guests.clear();
        self.textures.clear();
        self.casters.clear();
        self.version += 1;
    }

    /// Says why a level cannot be shown.
    pub fn refuse(&mut self, id: String, why: String) {
        self.cancel();
        self.stands = Stands::Failed(id, why);
        self.version += 1;
    }

    /// Takes a level that has arrived. True when it did.
    pub fn poll(&mut self) -> bool {
        let Stands::Loading(info, job) = &self.stands else { return false };
        let Some(done) = job.poll() else { return false };
        let (id, stopped) = (info.id.clone(), job.progress.is_cancelled());
        let level = done.and_then(|f| {
            self.renderer = Some(f.renderer);
            f.level
        });
        self.stands = match level {
            Ok(l) => {
                self.drawn = vec![false; l.objects.len()];
                self.replaced = vec![false; l.objects.len()];
                self.hidden = l.objects.iter().map(|o| !o.enabled).collect();
                self.version += 1;
                Stands::Ready(Box::new(l))
            }
            Err(_) if stopped => Stands::Failed(id, "Loading was stopped.".into()),
            Err(e) => Stands::Failed(id, format!("{e:#}")),
        };
        self.loaded().is_some()
    }

    /// Brings the level in step with a moment of the game.
    pub fn take(&mut self, gpu: &RenderState, moment: Option<&Moment>) {
        let Stands::Ready(l) = &mut self.stands else { return };
        let Some(m) = moment.filter(|m| self.taken != Some(m.frame)) else { return };
        self.taken = Some(m.frame);
        self.drawn.fill(false);
        for &o in &m.drawn {
            if let (Some(d), Some(o)) = (self.drawn.get_mut(o), l.objects.get_mut(o)) {
                *d = true;
                o.seen = PATIENCE;
            }
        }
        let Some(renderer) = &mut self.renderer else { return };
        let mut elsewhere: HashMap<usize, Mat4> = m.moved.iter().copied().collect();
        let camera = m.view.as_ref().map(|v| v.camera);
        let burning: Vec<Vec3> = m.guests.iter().filter(|g| matches!(g.params.special, Some(Special::Flame { .. }))).flat_map(|g| g.shape.copies.iter().map(|c| (c.min + c.max) * 0.5)).collect();
        for (i, o) in l.objects.iter_mut().enumerate() {
            if let Some(to) = elsewhere.remove(&i) {
                renderer.set_object_model(&gpu.queue, i, to);
                o.moved = true;
            } else if o.moved && self.drawn[i] {
                renderer.set_object_model(&gpu.queue, i, o.transform);
                o.moved = false;
            }
            let in_view = || camera.is_some_and(|c| c.sees(o.middle) && c.eye.distance(o.middle) < CLEAR);
            if !self.drawn[i] && o.seen > 0 && in_view() {
                o.seen -= 1;
            }
            if o.flame {
                // Where the game looks it shows its flames itself, and what it does not show is out.
                self.replaced[i] = in_view() || burning.iter().any(|b| b.distance(o.middle) < 1.0);
            }
        }
    }

    /// Objects the game draws now, those it has switched on, and those it has moved.
    pub fn counts(&self) -> [usize; 3] {
        let Some(l) = self.loaded() else { return [0; 3] };
        let on = l.objects.iter().filter(|o| !o.enabled && o.seen > 0).count();
        [self.drawn.iter().filter(|d| **d).count(), on, l.objects.iter().filter(|o| o.moved).count()]
    }

    /// Objects that the game switched on after the level started, by the level's own numbers.
    pub fn switched_on(&self) -> HashSet<usize> {
        self.loaded().map(|l| l.objects.iter().filter(|o| !o.enabled && o.seen > 0).map(|o| o.of_level).collect()).unwrap_or_default()
    }

    /// Puts other players, creatures and effects on the card, a few at a time while more are on
    /// their way. They are prepared on a thread of their own, one set after the other.
    pub fn take_guests(&mut self, cx: &Cx, install: &Arc<GameInstall>, moment: Option<&Arc<Moment>>, prefs: &LivePrefs) {
        let Some(renderer) = &mut self.renderer else { return };
        if let Some(b) = &self.building {
            let Ok((scene, casters)) = b.rx.try_recv() else { return };
            let (device, queue) = (&cx.gpu.device, &cx.gpu.queue);
            self.textures = scene.textures.iter().map(|t| t.name.clone()).collect();
            self.guests.clone_from(&b.keys);
            self.casters = casters;
            self.building = None;
            if let Err(e) = renderer.set_guests(device, queue, Some(&scene)) {
                eprintln!("what the game has added could not be shown: {e:#}");
            }
        }
        let shown = |g: &live::world::Guest| (g.drawn || (g.still && !prefs.only_drawn)) && wanted(sort(g), prefs);
        let of = |m: &Arc<Moment>| m.guests.iter().enumerate().filter(|(_, g)| shown(g)).map(|(i, _)| i).collect::<Vec<_>>();
        let which = moment.map(of).unwrap_or_default();
        let keys: Vec<u64> = moment.map_or_else(Vec::new, |m| which.iter().map(|i| m.guests[*i].key).collect());
        if keys == self.guests {
            return;
        }
        let Some(moment) = moment.filter(|_| !keys.is_empty()).cloned() else {
            let _ = renderer.set_guests(&cx.gpu.device, &cx.gpu.queue, None);
            self.guests.clear();
            self.textures.clear();
            self.casters.clear();
            return;
        };
        let (tx, rx) = channel();
        let Stands::Ready(level) = &self.stands else { return };
        let light = level.light.clone();
        let (held, install, packed, ctx) = (self.textures.clone(), install.clone(), renderer.packed, cx.ctx.clone());
        let made = std::thread::Builder::new().name("live guests".into()).spawn(move || {
            let _ = tx.send(scene_of(&moment, &which, &held, &install, &light, packed));
            ctx.request_repaint();
        });
        // A set that could not be started is tried again with the next moment.
        self.building = made.ok().map(|_| Building { rx, keys });
    }

    /// Nothing is on its way to the card.
    #[cfg(test)]
    pub fn settled(&self) -> bool {
        self.building.is_none() && self.taken.is_some()
    }

    #[cfg(test)]
    pub fn guests_shown(&self) -> usize {
        self.guests.len()
    }

    /// Draws the world. `None` while there is nothing to draw.
    pub fn draw(&mut self, cx: &Cx, eye: &Eye, lamp: &Lamp, prefs: &LivePrefs, live: bool, shared: bool) -> Option<egui::TextureId> {
        let (Stands::Ready(l), Some(renderer)) = (&self.stands, &mut self.renderer) else { return self.texture };
        let gentle = prefs.gentle && shared;
        // Every move of the mouse repaints the window; the world need not be drawn each time.
        if gentle && self.pictured && self.target.as_ref().is_some_and(|t| t.points == eye.rect.size()) && cx.now - self.drawn_at < self.share.gap() * 0.9 {
            return self.texture;
        }
        let dt = if self.pictured { (cx.now - self.drawn_at).clamp(0.0, 0.2) as f32 } else { cx.dt };
        self.drawn_at = cx.now;
        let ppp = cx.ctx.pixels_per_point() * if gentle { COARSE } else { 1.0 };
        let size = [(eye.rect.width() * ppp).round() as u32, (eye.rect.height() * ppp).round() as u32].map(|v| v.clamp(16, 4096));
        let device = &cx.gpu.device;
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let t = Target::new(device, size, eye.rect.size());
            let mut r = cx.gpu.renderer.write();
            match self.texture {
                Some(id) => r.update_egui_texture_from_wgpu_texture(device, &t.colour, wgpu::FilterMode::Linear, id),
                None => self.texture = Some(r.register_native_texture(device, &t.colour, wgpu::FilterMode::Linear)),
            }
            self.target = Some(t);
        }
        let target = self.target.as_ref()?;
        for ((h, o), (drawn, replaced)) in self.hidden.iter_mut().zip(&l.objects).zip(self.drawn.iter().zip(&self.replaced)) {
            *h = if live && prefs.only_drawn { !drawn } else { (!o.enabled && o.seen == 0) || (live && *replaced) };
        }
        self.time += dt;
        let input = FrameInput {
            view: eye.view,
            proj: eye.proj,
            eye: eye.fly.eye,
            env: &lamp.derived,
            atmosphere_density: lamp.atmosphere_density,
            sun_size: lamp.sun_size,
            sun_intensity: lamp.sun_intensity,
            fog_density: lamp.fog_density,
            fog_height: lamp.fog_height,
            time: self.time,
            dt,
            mode: FrameMode::Live,
            auto_exposure: true,
            exposure_at_once: false,
            taa: true,
            screen_reflections: !gentle,
            undulation: lamp.undulation,
            exposure: lamp.exposure,
            bloom: lamp.bloom,
            bloom_over: lamp.bloom_over,
            cheap_fog: lamp.cheap_fog,
            fog: prefs.fog,
            // `hidden` says what is switched on.
            show_disabled: true,
            show_clouds: true,
            show_water: true,
            show_terrain: true,
            show_plants: true,
            hidden: &self.hidden,
            hidden_layers: &[],
            selected: &[],
            casters: if live { &self.casters } else { &[] },
        };
        let host = HostTarget {
            color: &target.colour,
            format: COLOUR,
            depth: &target.depth,
            depth_format: DEPTH_FORMAT,
            sample_count: 1,
            size,
            depth_proj: eye.proj,
            units_per_level: 1.0,
            transparent_sky: false,
            max_surface_depth: 1.0,
            encoded_output: true,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("live") });
        if renderer.render_into(device, &cx.gpu.queue, &mut encoder, &input, &host) {
            cx.gpu.queue.submit([encoder.finish()]);
            self.pictured = true;
            if gentle {
                self.share.measure(cx.gpu, cx.now);
            }
        }
        self.texture
    }

    /// What is seen at a point of the picture, 0 to 1 across and down.
    pub fn surface_at(&self, cx: &Cx, uv: Vec2) -> Option<Vec3> {
        self.renderer.as_ref().filter(|_| self.pictured)?.surface_point(&cx.gpu.device, &cx.gpu.queue, uv)
    }
}

/// Whether the user wants to see this sort of thing.
pub fn wanted(s: Sort, p: &LivePrefs) -> bool {
    match s {
        Sort::You | Sort::Person | Sort::Spirit => p.people,
        Sort::Creature => p.creatures,
        Sort::Effect => p.effects,
        Sort::Thing => p.things,
    }
}

impl Target {
    fn new(device: &wgpu::Device, [width, height]: [u32; 2], points: egui::Vec2) -> Self {
        let make = |label, format, usage| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            t.create_view(&Default::default())
        };
        Self {
            size: [width, height],
            points,
            colour: make("live", COLOUR, wgpu::TextureUsages::TEXTURE_BINDING),
            depth: make("live depth", DEPTH_FORMAT, wgpu::TextureUsages::empty()),
        }
    }
}

fn loaded(info: LevelInfo, scene: SceneData) -> Loaded {
    // Terrain draws its own pieces, with as many indices as it made of them.
    let pieces: HashMap<usize, usize> = scene.terrain.iter().flat_map(|t| &t.pieces).map(|p| (p.object, p.indices.len())).collect();
    let count = |i: usize, mesh: usize| pieces.get(&i).copied().unwrap_or_else(|| scene.meshes[mesh].indices.len());
    let placed = scene.objects.iter().enumerate().map(|(i, o)| Placed {
        object: i,
        transform: scene.level.objects[o.object].transform,
        indices: count(i, o.mesh) as u32,
        min: o.world_min,
        max: o.world_max,
    });
    let index = Arc::new(LevelIndex::new(placed));
    let objects: Vec<Object> = scene
        .objects
        .iter()
        .map(|o| {
            let p = &scene.level.objects[o.object];
            Object { of_level: o.object, transform: p.transform, middle: (o.world_min + o.world_max) * 0.5, enabled: p.enabled, flame: p.shader == flames::FLAME, seen: 0, moved: false }
        })
        .collect();
    let ground: usize = scene.terrain.iter().flat_map(|t| &t.layers).map(|l| l.indices.len()).sum();
    let triangles = (ground + scene.objects.iter().enumerate().map(|(i, o)| count(i, o.mesh)).sum::<usize>()) / 3;
    let middle = (scene.bounds_min + scene.bounds_max) * 0.5;
    let start = scene.level.spawns.first().map_or(middle, |s| s.position);
    Loaded { info, light: scene.light, level: scene.level, objects, index, triangles, start, middle }
}

fn scene_of(moment: &Moment, which: &[usize], held: &HashSet<String>, install: &GameInstall, light: &LightField, packed: Packed) -> (SceneData, Vec<Caster>) {
    // Pictures of the game's own are named by their number, which no file is.
    let name = |p: &Picture| match p {
        Picture::None => None,
        Picture::File(n) => Some(n.to_string()),
        Picture::Own(key) => Some(format!("#{key:x}")),
    };
    let names: Vec<[Option<String>; 4]> = which.iter().map(|i| moment.guests[*i].pictures.each_ref().map(name)).collect();
    let own: HashMap<String, u64> = moment.pictures.keys().map(|k| (format!("#{k:x}"), *k)).collect();
    let guests: Vec<Guest> = which
        .iter()
        .zip(&names)
        .map(|(i, names)| {
            let g = &moment.guests[*i];
            let textures = names.each_ref().map(Option::as_deref);
            Guest { shader: &g.shader, family: g.family, params: &g.params, mesh: &g.shape.mesh, light: &g.shape.light, textures }
        })
        .collect();
    let scene = gather(&guests, light, |n| {
        if held.contains(n) {
            // It is on the card already.
            return Some(Upload { width: 1, height: 1, format: wgpu::TextureFormat::Rgba8Unorm, levels: Vec::new() });
        }
        let read = match own.get(n) {
            Some(k) => scene::texture_for(moment.pictures[k].as_ref().clone(), packed),
            None => scene::load_texture(install.image_path(n)?, packed),
        };
        read.map_err(|e| eprintln!("{n} is drawn without its texture: {e:#}")).ok()
    });
    (scene, casters(&guests))
}

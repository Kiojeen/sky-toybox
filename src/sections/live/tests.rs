//! Live without the game: what it would say is told by the test, with real kids from the
//! install standing in a real level.

use super::link::Told;
use super::prefs::Pace;
use crate::core::{Action, Section};
use crate::dev::{SIZES, Window};
use crate::stage::exchange::{ExportParts, IMPORT_PREFIX};
use data::game::env::environment_at;
use data::game::ktx::{Codec, KtxImage};
use data::game::level::{MaterialParams, ShaderFamily};
use data::game::mesh::{DEFAULT_COLOR, Mesh};
use data::scene::{LEVEL_SCALE, level_to_studio};
use egui::{Key, Modifiers};
use exchange::scene::ExportAlpha;
use glam::{Mat4, Quat, Vec2, Vec3};
use live::follow::Seen;
use live::session::{Connected, Status};
use live::world::{Camera, Counts, Frame, Guest, Light, Moment, Picture, Shape};
use std::sync::Arc;
use std::time::Duration;

const LEVEL: &str = "Prairie_ButterflyFields";

impl Window {
    fn live(&mut self) -> &mut super::Live {
        &mut self.app.sections.live
    }

    fn tell(&mut self, runs: bool, level: Option<&str>, status: Option<Status>) {
        self.live().link.told = Some(Told { seen: Seen { runs, level: level.map(str::to_owned) }, status });
    }

    fn go_live(&mut self) {
        self.app.actions.push(Action::Go(Section::Live));
        self.frames(3);
    }
}

fn connected() -> Option<Status> {
    Some(Status::Connected(Connected { program: "Sky.exe".into(), card: "Test card".into(), idle: false, looks: 12, cost: Duration::from_micros(280), copied: 3 << 20 }))
}

/// A piece of a kid, its picture, and how it is drawn.
type Part = (Mesh, Arc<(u32, u32, Vec<u8>)>, ShaderFamily);

/// The selected kid of the app as parts in metres, its feet at the middle.
fn kid(w: &mut Window) -> Vec<Part> {
    let app = &mut w.app;
    let scene = app.session.project.scene().clone();
    let show = app.stage.live(&scene, &mut app.lib, 0.0);
    let out = app.stage.export_scene(&app.lib, &scene, &show, ExportParts { scenery: false, skeleton: false, textures: true }).unwrap();
    let parts = out.meshes.into_iter().map(|m| {
        let p: Vec<Vec3> = m.positions.iter().map(|p| Vec3::from(*p) / LEVEL_SCALE).collect();
        let (lo, hi) = p.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let family = match m.alpha {
            ExportAlpha::Opaque => ShaderFamily::Lit,
            ExportAlpha::Mask(_) => ShaderFamily::Cutout,
            ExportAlpha::Blend => ShaderFamily::Translucent,
        };
        let mesh = Mesh {
            bbox_min: lo,
            bbox_max: hi,
            normals: m.normals.iter().map(|n| Vec3::from(*n)).collect(),
            colors: vec![DEFAULT_COLOR; p.len()],
            uv: [m.uvs.iter().map(|uv| Vec2::from(*uv)).collect(), Vec::new(), Vec::new(), Vec::new()],
            positions: p,
            indices: m.indices,
            ..Default::default()
        };
        let plain = || Arc::new((1, 1, m.base_color_rgba.map(|c| (c * 255.0) as u8).to_vec()));
        (mesh, m.diffuse_rgba.unwrap_or_else(plain), family)
    });
    parts.collect()
}

/// A moment with a few kids in the level that stands, the game's camera behind the first.
fn moment(w: &mut Window, parts: &[Part]) -> Moment {
    let mut m = Moment { frame: 1, ..Default::default() };
    for (i, (_, px, _)) in parts.iter().enumerate() {
        let image = KtxImage { width: px.0, height: px.1, codec: Codec::Rgba8, srgb: true, levels: vec![px.2.clone()] };
        m.pictures.insert(i as u64, Arc::new(image));
    }
    let l = w.live().shown.loaded().unwrap();
    let start = l.start;
    for (n, (dx, dz, turn)) in [(0.0, 0.0, 0.3f32), (1.6, 0.9, 2.4), (-1.5, 1.4, -1.9)].into_iter().enumerate() {
        let at = Mat4::from_rotation_translation(Quat::from_rotation_y(turn), start + Vec3::new(dx, 0.0, dz));
        for (i, (mesh, _, family)) in parts.iter().enumerate() {
            let mut mesh = mesh.clone();
            mesh.positions.iter_mut().for_each(|p| *p = at.transform_point3(*p));
            mesh.normals.iter_mut().for_each(|v| *v = at.transform_vector3(*v));
            (mesh.bbox_min, mesh.bbox_max) = mesh.positions.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            m.guests.push(Guest {
                key: (n * 100 + i) as u64,
                shape: Arc::new(Shape { mesh, light: Vec::new(), copies: Vec::new() }),
                shader: "Avatar".into(),
                family: *family,
                params: MaterialParams { diffuse1_scale: 1.0, normal_scale: 1.0, ..Default::default() },
                pictures: [Picture::Own(i as u64), Picture::None, Picture::None, Picture::None],
                still: false,
                drawn: true,
            });
        }
    }
    let to = (l.middle - start).with_y(0.0).normalize_or(Vec3::Z);
    let eye = start - to * 4.0 + Vec3::Y * 2.0;
    let (view, proj) = (Mat4::look_at_rh(eye, start + Vec3::Y, Vec3::Y), Mat4::perspective_infinite_reverse_rh(0.9, 1.7, 0.1));
    let camera = Camera { view, proj, view_proj: proj * view, eye };
    // A quarter of an hour later than the level starts, with a redder sun.
    let env = environment_at(&l.level.env, &l.level.env_zones, eye);
    let mut derived = env.derived();
    derived.sun_color *= Vec3::new(1.1, 0.8, 0.6);
    derived.to_sun = (derived.to_sun + Vec3::new(0.25, -0.1, 0.0)).normalize();
    let light = Light { derived, atmosphere_density: env.atmosphere_density, sun_size: env.sun_size, sun_intensity: env.sun_intensity, fog_density: env.fog_density_uniform(), fog_height: env.fog_height };
    m.view = Some(Frame { camera, player: Some(start), light: Some(light), time: 3.0 });
    m.drawn = (0..l.objects.len()).filter(|i| camera.sees(l.objects[*i].middle)).collect();
    m.counts = Counts { draws: m.drawn.len() + m.guests.len(), level: m.drawn.len(), ..Default::default() };
    m
}

/// A window with the level open and the moment in it.
fn visiting(name: &str, size: [f32; 2]) -> Option<(Window, Arc<Moment>)> {
    let mut w = Window::open(name, size)?;
    w.app.actions.push(Action::Go(Section::Avatar));
    w.settle();
    w.frames(6);
    // Its pieces load on threads, which takes longer on a busy machine.
    let mut parts = kid(&mut w);
    for _ in 0..1000 {
        if parts.len() > 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        w.frames(1);
        parts = kid(&mut w);
    }
    assert!(parts.len() > 3, "a kid of {} parts", parts.len());
    w.tell(true, Some(LEVEL), None);
    w.go_live();
    w.settle();
    w.tell(true, Some(LEVEL), connected());
    let m = Arc::new(moment(&mut w, &parts));
    w.live().link.moment = Some(m.clone());
    arrive(&mut w);
    Some((w, m))
}

/// Until the people are on the card.
fn arrive(w: &mut Window) {
    for _ in 0..400 {
        w.frames(1);
        if w.live().shown.settled() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(w.live().shown.settled());
    w.frames(30);
}

#[test]
fn live_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("live", size) else { return };
        w.go_live();
        w.settle();
        w.shot(&format!("live-off-{tag}"));
        w.tell(false, Some(LEVEL), None);
        w.frames(3);
        w.shot(&format!("live-last-{tag}"));
        w.tell(true, Some(LEVEL), None);
        w.frames(4);
        w.shot(&format!("live-loading-{tag}"));
        w.settle();
        w.frames(30);
        w.shot(&format!("live-log-{tag}"));
        drop(w);
        let Some((mut w, _)) = visiting("live", size) else { return };
        // A little to the side, as the user would.
        let f = w.live().flight.now;
        let aside = f.axes().x_axis * 2.2 + Vec3::Y * 0.5 - f.forward() * 1.5;
        w.live().flight.put(super::fly::Fly::looking(f.eye + aside, f.eye + f.forward() * 4.0));
        w.frames(30);
        w.shot(&format!("live-live-{tag}"));
        w.tab("Loaded");
        w.frames(3);
        w.shot(&format!("live-loaded-{tag}"));
    }
}

#[test]
fn the_app_goes_where_the_game_goes() {
    let Some(mut w) = Window::open("live travel", SIZES[0].1) else { return };
    w.go_live();
    w.settle();
    assert_eq!(w.live().shown.id(), None, "nothing is loaded unasked while the game is off");
    w.tell(true, Some("CandleSpace"), None);
    w.frames(2);
    assert_eq!(w.live().shown.id(), Some("CandleSpace"));
    // On before the first one has loaded.
    w.tell(true, Some(LEVEL), None);
    w.frames(2);
    w.settle();
    assert_eq!(w.live().shown.loaded().map(|l| l.info.id.clone()).as_deref(), Some(LEVEL));
    let start = w.live().shown.loaded().unwrap().start;
    assert!(w.live().flight.now.eye.distance(start) < 10.0);
    // Told to stay, it stays, and offers the way.
    w.hit("Follow the game");
    w.tell(true, Some("CandleSpace"), None);
    w.frames(4);
    assert_eq!(w.live().shown.id(), Some(LEVEL));
    w.shot("live-elsewhere");
    w.hit("Go there");
    w.settle();
    assert_eq!(w.live().shown.loaded().map(|l| l.info.id.clone()).as_deref(), Some("CandleSpace"));
    // A level that is not in the install, and back.
    w.hit("Follow the game");
    w.tell(true, Some("Nowhere"), None);
    w.frames(3);
    assert!(w.live().shown.failed().is_some());
    w.shot("live-failed");
    w.tell(true, Some(LEVEL), None);
    w.frames(3);
    w.settle();
    assert!(w.live().shown.loaded().is_some());
}

#[test]
fn flying_is_the_users_own() {
    let Some((mut w, m)) = visiting("live fly", SIZES[0].1) else { return };
    let game = m.view.unwrap().camera;
    let at = |w: &mut Window| w.live().flight.now;
    assert!(at(&mut w).eye.distance(game.eye) < 1e-3, "it begins where the game looks from");
    let (from, ahead) = (at(&mut w).eye, at(&mut w).forward());
    w.hold(Key::W, 20);
    let went = at(&mut w).eye - from;
    assert!(went.dot(ahead) > 0.2 && went.normalize().dot(ahead) > 0.99, "{went}");
    let c = w.live().dock.centre().center();
    let yaw = at(&mut w).yaw;
    w.drag(c, c + egui::vec2(120.0, 0.0));
    assert!((at(&mut w).yaw - yaw).abs() > 0.05);
    // To the kid, and from then on with the game.
    w.press(Key::F, Modifiers::NONE);
    w.wait(60);
    let feet = m.view.unwrap().player.unwrap();
    assert!(at(&mut w).eye.distance(feet) < 6.0 && at(&mut w).forward().dot((feet - at(&mut w).eye).normalize()) > 0.9);
    w.press(Key::R, Modifiers::NONE);
    w.wait(60);
    assert!(w.live().flight.riding && at(&mut w).eye.distance(game.eye) < 0.1);
    w.hold(Key::D, 4);
    assert!(!w.live().flight.riding);
    // The game goes: what it alone knew goes with it, the level stays.
    w.tell(false, Some(LEVEL), None);
    w.frames(6);
    assert!(w.live().found.is_empty() && w.live().shown.loaded().is_some());
}

#[test]
fn a_moment_becomes_a_scene() {
    let Some((mut w, m)) = visiting("live keep", SIZES[1].1) else { return };
    w.live().flight.go_see(m.view.unwrap().player.unwrap() + Vec3::Y * 0.8, 4.0, 55.0);
    w.wait(60);
    w.shot("live-keep-before");
    let dir = std::env::temp_dir().join(format!("toybox-keep-{}", std::process::id()));
    w.app.prefs.recent = vec![dir.join("project.toybox")];
    w.hit("Keep this moment");
    w.settle();
    w.frames(4);
    w.settle();
    w.frames(60);
    let project = &w.app.session.project;
    let scene = project.scene().clone();
    assert_eq!((w.app.section, scene.level.as_ref().unwrap().id.as_str()), (Section::World, LEVEL));
    let origin = Vec3::from(scene.level.as_ref().unwrap().origin.unwrap());
    assert!(scene.props.len() >= 3 && scene.props.iter().all(|p| p.mesh_name.starts_with(IMPORT_PREFIX)));
    assert!(scene.level_look.sun_height.is_some() && scene.level_look.sun_direction.is_some());
    // Each file comes back where its thing was, and the scene leaves it there.
    let to_studio = level_to_studio(origin);
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for p in &scene.props {
        let model = exchange::import::load_model(std::path::Path::new(&p.mesh_name[IMPORT_PREFIX.len()..])).unwrap();
        let (a, b) = (model.mesh.bbox_min, model.mesh.bbox_max);
        assert!(((a + b) * 0.5).with_y(a.y).distance(Vec3::from(p.offset)) < 0.02, "{a} {b} {:?}", p.offset);
        (lo, hi) = (lo.min(a), hi.max(b));
    }
    let all = m.guests.iter().map(|g| &g.shape.mesh).fold((Vec3::MAX, Vec3::MIN), |(a, b), s| (a.min(s.bbox_min), b.max(s.bbox_max)));
    assert!(lo.distance(to_studio.transform_point3(all.0)) < 0.05 && hi.distance(to_studio.transform_point3(all.1)) < 0.05, "{lo} {hi} {all:?}");
    w.shot("live-keep-after");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_add_on_comes_and_goes_with_a_click() {
    let Some(mut w) = Window::open("live add-on", SIZES[1].1) else { return };
    w.go_live();
    w.settle();
    if w.live().link.obstacle.is_some() {
        return;
    }
    let places = w.live().link.add_on.as_ref().unwrap().places.clone();
    assert!(places.library.starts_with(std::env::temp_dir()));
    assert!(!places.library.exists());
    w.hit("Install the add-on");
    assert!(places.library.exists() && places.manifest.exists() && w.live().link.is_installed());
    w.tell(true, Some("CandleSpace"), None);
    w.settle();
    w.shot("live-installed");
    w.hit("Remove the add-on");
    assert!(!places.library.exists() && !places.manifest.exists() && !w.live().link.is_installed());
}

#[test]
fn what_the_user_hides_is_hidden() {
    let Some((mut w, _)) = visiting("live hide", SIZES[0].1) else { return };
    let people = w.live().shown.guests_shown();
    assert!(people > 6);
    w.app.prefs.live.people = false;
    arrive(&mut w);
    assert_eq!(w.live().shown.guests_shown(), 0);
    w.app.prefs.live.people = true;
    w.app.prefs.live.only_drawn = true;
    w.app.prefs.live.pace = Pace::Paused;
    arrive(&mut w);
    assert_eq!(w.live().shown.guests_shown(), people);
    w.shot("live-only-drawn");
}

#[test]
fn live_in_a_light_theme() {
    let Some((mut w, _)) = visiting("live light", SIZES[1].1) else { return };
    w.app.prefs.theme = ui::UiThemeId::CherryBlossom;
    ui::apply_scaled(&w.ctx, 13.0, 1.0, ui::UiThemeId::CherryBlossom);
    w.frames(10);
    w.shot("live-light");
    w.tell(true, Some(LEVEL), None);
    w.frames(10);
    w.shot("live-light-log");
}

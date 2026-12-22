//! The stage against the real game. Skipped without an install or a graphics device.

use super::capture::Picture;
use super::*;
use crate::core::project::LevelRef;
use crate::core::{Jobs, Library};
use data::cache::Cache;

pub(crate) struct Bench {
    pub gpu: RenderState,
    pub lib: Library,
    pub jobs: Jobs,
    pub stage: Stage,
    pub project: Project,
    pub ctx: egui::Context,
}

pub(crate) fn bench(name: &str) -> Option<Bench> {
    let root = data::testing::game_root(name)?;
    let gpu = render::headless::gpu()?;
    let ctx = egui::Context::default();
    let mut lib = Library::open_with(&root, &ctx, Cache::none());
    lib.wait();
    Some(Bench { stage: Stage::new(&ctx, &gpu), gpu, lib, jobs: Jobs::default(), project: Project::starter(), ctx })
}

impl Bench {
    pub fn frame(&mut self, dt: f32) -> Show {
        self.stage.follow(&self.project);
        let show = self.stage.live(self.project.scene(), &mut self.lib, dt);
        self.stage.render.ensure_size(&self.gpu, [320, 320]);
        self.stage.draw(&self.gpu, &mut self.lib, &self.project, self.project.scene(), &show, &self.ctx, &mut self.jobs);
        show
    }

    pub fn shot(&mut self, show: &Show, name: &str) -> Vec<u8> {
        let p = self.stage.picture(&self.gpu, &mut self.lib, &self.project, self.project.scene(), show, Picture::new(480, 360)).unwrap();
        if let Some(dir) = std::env::var_os("TOYBOX_SHOT_DIR") {
            let path = std::path::Path::new(&dir).join(format!("{name}.png"));
            data::image::write_png(&path, 480, 360, &p).unwrap();
        }
        p
    }

    pub fn load_level(&mut self, id: &str) {
        self.project.scene_mut().level = Some(LevelRef::new(id));
        let start = std::time::Instant::now();
        while !self.stage.set().is_ready() {
            self.frame(0.016);
            assert!(self.stage.set().failed().is_none(), "{:?}", self.stage.set().failed());
            assert!(start.elapsed().as_secs() < 120);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.frame(0.016);
        assert!(self.stage.settle_level(&mut self.project));
        self.frame(0.016);
    }
}

#[test]
fn a_level_loads_with_the_kid_on_its_ground_and_undo_takes_it_away() {
    let Some(mut b) = bench("stage level") else { return };
    b.frame(0.016);
    let before = b.project.clone();
    b.load_level("CandleSpace");
    let kid = b.project.kid().unwrap().at.offset;
    let floor = b.stage.floor(kid[0], kid[2], kid[1] + 1.0).expect("ground under the kid");
    assert!((floor - kid[1]).abs() < 0.2, "{floor} {kid:?}");
    assert!(b.project.scene().level.as_ref().unwrap().origin.is_some());
    let show = b.frame(0.016);
    b.shot(&show, "level");
    // Hiding a piece keeps the rest; taking the level away empties the set.
    let n = b.stage.set().pieces().len();
    assert!(n > 10);
    b.project.scene_mut().level.as_mut().unwrap().hidden.insert(0);
    b.frame(0.016);
    assert_eq!(b.stage.set().composed().iter().filter(|p| p.visible).count(), n - 1);
    b.project = before;
    b.frame(0.016);
    assert!(b.stage.set().composed().is_empty() && !b.stage.render.level.is_loaded());
}

#[test]
fn scenes_swap_without_loading_again() {
    let Some(mut b) = bench("stage swap") else { return };
    b.project.scene_mut().stage = "studio".into();
    let first = b.project.open;
    b.frame(0.016);
    b.load_level("CandleSpace");
    let mut other = Scene { id: b.project.new_id(), name: "Other".into(), ..Scene::default() };
    let kid = b.project.new_kid("B");
    other.active = kid.id;
    other.kids.push(kid);
    b.project.open = other.id;
    b.project.scenes.push(other);
    b.frame(0.016);
    assert!(!b.stage.set().is_ready());
    b.project.open = first;
    let t = std::time::Instant::now();
    b.frame(0.016);
    assert!(b.stage.set().is_ready(), "the level stayed on the graphics card");
    assert!(t.elapsed().as_millis() < 1500, "{:?}", t.elapsed());
}

#[test]
fn walking_moves_the_kid_and_stopping_returns_the_camera() {
    let Some(mut b) = bench("stage walk") else { return };
    b.frame(0.016);
    let cam = b.stage.camera.clone();
    b.stage.toggle_walk(&mut b.project);
    let go = play::Input { forward: 1.0, sprint: true, ..Default::default() };
    for _ in 0..90 {
        b.stage.step_walk(&mut b.project, &b.lib, &go, false, 1.0 / 60.0);
        b.frame(1.0 / 60.0);
    }
    let at = Vec3::from(b.project.kid().unwrap().at.offset);
    assert!(at.length() > 5.0, "{at}");
    b.stage.stop_walk(&mut b.project);
    assert!((b.stage.camera.target - cam.target - at).length() < 0.5);
    assert_eq!(b.stage.camera.distance, cam.distance);
}

#[test]
fn pictures_repeat_exactly_and_can_be_see_through() {
    let Some(mut b) = bench("stage pictures") else { return };
    let mut show = b.frame(0.2);
    show.kids[0].wind = None;
    let a = b.shot(&show, "studio");
    assert_eq!(a, b.shot(&show, "studio"));
    show.transparent = true;
    show.bare = true;
    let p = b.shot(&show, "cutout");
    assert_eq!(p[3], 0, "the corner is empty");
    assert!(p.chunks(4).filter(|p| p[3] == 255).count() > 2000, "the kid is there");
}

#[test]
fn levels_are_pictured_beside_the_open_scene() {
    let Some(mut b) = bench("tour") else { return };
    b.frame(0.016);
    let open = b.stage.set().scene;
    let world = b.lib.world.clone();
    for id in ["Dawn", "Prairie_ButterflyFields", "Rain", "Sunset"] {
        let start = std::time::Instant::now();
        let spot = world.as_ref().and_then(|w| w.spots_in(id).find(|s| s.kind == data::world::camera_spots::SpotKind::Shrine));
        let px = loop {
            if let Some(r) = b.stage.level_picture(&b.gpu, &mut b.lib, id, spot, [320, 180]) {
                break r.unwrap();
            }
            assert!(start.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        println!("{id}: {:.2} s", start.elapsed().as_secs_f32());
        assert_eq!(b.stage.set().scene, open);
        let (lo, hi) = px.as_chunks::<4>().0.iter().fold((255, 0), |(l, h), p| (p[1].min(l), p[1].max(h)));
        assert!(hi - lo > 40, "{id} is one flat colour");
        if let Some(dir) = std::env::var_os("TOYBOX_SHOT_DIR") {
            data::image::write_png(&std::path::Path::new(&dir).join(format!("tour-{id}.png")), 320, 180, &px).unwrap();
        }
    }
    b.stage.end_tour();
}

#[test]
fn a_level_takes_its_light_events_and_parts_from_the_scene() {
    let Some(mut b) = bench("level look") else { return };
    b.load_level("Prairie_Village");
    for _ in 0..20 {
        b.frame(0.05);
    }
    let mut look = |name: &str, change: &dyn Fn(&mut data::level_look::LevelLook, &Stage)| {
        let mut l = Default::default();
        change(&mut l, &b.stage);
        b.project.scene_mut().level_look = l;
        for _ in 0..12 {
            b.frame(0.2);
        }
        let mut show = b.frame(0.0);
        (show.time, show.camera.distance) = (4.0, 140.0);
        (show.kids[0].wind, show.camera.pitch) = (None, 0.35);
        b.shot(&show, &format!("look-{name}"))
    };
    let plain = look("plain", &|_, _| {});
    let off = |a: &[u8]| a.iter().zip(&plain).filter(|(a, b)| a.abs_diff(**b) > 10).count() as f32 / plain.len() as f32;
    let again = look("plain", &|_, _| {});
    assert!(off(&again) < 0.01, "the same settings give the same picture: {}", off(&again));
    assert!(off(&look("low-sun", &|l, _| (l.sun_height, l.sun_direction) = (Some(2.0), Some(150.0)))) > 0.1);
    assert!(off(&look("no-plants", &|l, _| l.plants = false)) > 0.02);
    assert!(off(&look("no-ground", &|l, _| l.terrain = false)) > 0.1);
    assert!(off(&look("area", &|l, s| {
        let (name, _) = s.render.level.choices().unwrap().presets.last().unwrap();
        l.light = data::level_look::LevelLight::Area(name.clone());
    })) > 0.1);
    let all = look("events", &|l, s| {
        for e in s.render.level.choices().unwrap().events {
            l.set_running(&e.name, true);
        }
    });
    assert!(off(&all) > 0.002, "events bring something: {}", off(&all));
}

/// A kid in levels, for holding against pictures of the game. `TOYBOX_VIEWS` lists
/// `level[:x,y,z[:yaw:pitch:distance]]`, the place in the level's own metres; without one the kid stands
/// where the game starts. Writes to `TOYBOX_SHOT_DIR`.
#[test]
fn what_is_worn_on_both_ears_shows_on_both() {
    let Some(mut b) = bench("both ears") else { return };
    let both: Vec<(OutfitSlot, String)> =
        b.lib.outfits.as_ref().unwrap().items.iter().filter(|i| i.raw.mirror_x).map(|i| (i.slot, i.name.clone())).collect();
    assert!(!both.is_empty());
    let face = |b: &mut Bench, name: &str| {
        b.frame(0.0);
        let mut show = b.frame(0.0);
        show.camera.target = Vec3::from(b.project.kid().unwrap().at.offset) + Vec3::Y * 14.5;
        (show.camera.yaw, show.camera.pitch, show.camera.distance) = (0.0, 0.0, 16.0);
        b.shot(&show, name)
    };
    // Hair that hangs down can lie over an ear piece, which is right; a bun leaves the ears free.
    b.project.kid_mut().unwrap().outfit.items.insert(OutfitSlot::Hair, "CharSkyKid_Hair_Bun".into());
    let before = b.project.clone();
    let mut bare: HashMap<OutfitSlot, Vec<u8>> = HashMap::new();
    for (slot, name) in both {
        b.project = before.clone();
        if let std::collections::hash_map::Entry::Vacant(e) = bare.entry(slot) {
            b.project.kid_mut().unwrap().outfit.items.remove(&slot);
            e.insert(face(&mut b, "ears-bare"));
        }
        b.project.kid_mut().unwrap().outfit.items.insert(slot, name.clone());
        let worn = face(&mut b, &format!("ears-{name}"));
        let mut sides = [0; 2];
        for (i, (w, n)) in worn.as_chunks::<4>().0.iter().zip(bare[&slot].as_chunks::<4>().0).enumerate() {
            sides[usize::from(i % 480 >= 240)] += usize::from((0..3).any(|c| w[c].abs_diff(n[c]) > 24));
        }
        assert!(sides.iter().all(|s| *s > 20), "{name} shows on one side only: {sides:?}");
    }
}

#[test]
#[ignore = "for looking at"]
fn a_kid_in_levels() {
    let Some(dir) = std::env::var_os("TOYBOX_SHOT_DIR").map(std::path::PathBuf::from) else { return };
    let views = std::env::var("TOYBOX_VIEWS").unwrap_or_else(|_| "CandleSpace Dawn Prairie_Village Rain Sunset Dusk Night".into());
    for (n, view) in views.split_whitespace().enumerate() {
        let parts: Vec<&str> = view.split(':').collect();
        let number = |i: usize, or: f32| parts.get(i).and_then(|v| v.parse().ok()).unwrap_or(or);
        let Some(mut b) = bench("kid in levels") else { return };
        b.project.scene_mut().lighting = data::look::LightingPreset::AutoFromMap;
        b.project.scene_mut().pedestal = false;
        b.load_level(parts[0]);
        let origin = Vec3::from(b.stage.level_origin().unwrap());
        let at: Vec<f32> = parts.get(1).map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default();
        if let [x, y, z] = at[..] {
            let p = data::scene::level_to_studio(origin).transform_point3(Vec3::new(x, y, z));
            let floor = b.stage.floor(p.x, p.z, p.y + 10.0).unwrap_or(p.y);
            b.project.scene_mut().kids[0].at.offset = [p.x, floor, p.z];
        }
        let kid = Vec3::from(b.project.kid().unwrap().at.offset);
        let on = data::scene::level_to_studio(origin).inverse().transform_point3(kid);
        for _ in 0..30 {
            b.frame(0.2);
        }
        let mut show = b.frame(0.0);
        show.camera.target = kid + Vec3::Y * 12.0;
        (show.camera.yaw, show.camera.pitch, show.camera.distance) = (number(2, 0.6), number(3, 0.12), number(4, 45.0));
        b.stage.render.level.meter_captures = true;
        let p = b.stage.picture(&b.gpu, &mut b.lib, &b.project, b.project.scene(), &show, Picture::new(960, 600)).unwrap();
        println!("{n} {view}: the kid is at {on}");
        data::image::write_png(&dir.join(format!("kid-{}-{n}.png", parts[0])), 960, 600, &p).unwrap();
    }
}

/// A kid walking, running, jumping and flying, a picture every so often, from the side. Writes to
/// `TOYBOX_SHOT_DIR`.
#[test]
#[ignore = "for looking at"]
fn a_walk_in_pictures() {
    let Some(dir) = std::env::var_os("TOYBOX_SHOT_DIR").map(std::path::PathBuf::from) else { return };
    let Some(mut b) = bench("walk pictures") else { return };
    b.project.scene_mut().pedestal = false;
    b.frame(0.016);
    b.stage.toggle_walk(&mut b.project);
    let plan: [(&str, play::Input, f32, f32); 8] = [
        ("walk", play::Input { forward: 1.0, ..Default::default() }, 2.4, 0.2),
        ("run", play::Input { forward: 1.0, sprint: true, ..Default::default() }, 3.0, 0.25),
        ("stop", play::Input::default(), 0.9, 0.1),
        ("jump", play::Input { jump_just_pressed: true, ..Default::default() }, 0.02, 0.1),
        ("air", play::Input::default(), 0.3, 0.1),
        ("flap", play::Input { jump_just_pressed: true, forward: 1.0, ..Default::default() }, 0.02, 0.1),
        ("fly", play::Input { forward: 1.0, ..Default::default() }, 2.4, 0.15),
        ("dive", play::Input { forward: 1.0, dive_held: true, ..Default::default() }, 1.0, 0.15),
    ];
    let mut n = 0;
    for (name, input, secs, every) in plan {
        let mut next = 0.0;
        let mut t = 0.0;
        while t < secs {
            b.stage.step_walk(&mut b.project, &b.lib, &input, false, 1.0 / 60.0);
            let mut show = b.frame(1.0 / 60.0);
            t += 1.0 / 60.0;
            if t >= next {
                next += every;
                let at = Vec3::from(b.project.kid().unwrap().at.offset);
                show.camera.target = at + Vec3::Y * 8.0;
                (show.camera.yaw, show.camera.pitch, show.camera.distance) = (1.55, 0.05, 55.0);
                let p = b.shot(&show, &format!("walk-{n:03}-{name}"));
                let _ = p;
                n += 1;
            }
            if input.jump_just_pressed {
                break;
            }
        }
    }
    let _ = dir;
}

/// Dust, a take-off, a glide, a boost, a dive and a landing, with the particles, from the side. Writes to
/// `TOYBOX_SHOT_DIR`.
#[test]
#[ignore = "for looking at"]
fn movement_in_pictures() {
    let Some(mut b) = bench("movement pictures") else { return };
    b.project.scene_mut().pedestal = false;
    b.frame(0.016);
    // A level gives it ground to raise dust from and to land on.
    let near = if let Some(level) = std::env::var_os("TOYBOX_LEVEL") {
        b.load_level(&level.to_string_lossy());
        true
    } else {
        false
    };
    b.stage.toggle_walk(&mut b.project);
    let go = |forward: f32| play::Input { forward, ..Default::default() };
    let plan: Vec<(&str, play::Input, f32, f32)> = vec![
        ("run", play::Input { sprint: true, ..go(1.0) }, 1.6, 0.08),
        ("hop", play::Input { jump_just_pressed: true, ..go(1.0) }, 0.02, 0.1),
        ("fall", go(1.0), 1.2, 0.08),
        ("walk", go(1.0), 1.0, 0.1),
        ("jump", play::Input { jump_just_pressed: true, jump_held: true, ..go(1.0) }, 0.02, 0.1),
        ("rise", play::Input { jump_held: true, ..go(1.0) }, 0.5, 0.1),
        ("flap", play::Input { jump_just_pressed: true, jump_held: true, ..go(1.0) }, 0.02, 0.1),
        ("fly", play::Input { jump_held: true, ..go(1.0) }, 1.6, 0.1),
        ("glide", go(1.0), 1.5, 0.1),
        ("boost", play::Input { sprint: true, endless_flaps: true, ..go(1.0) }, 1.0, 0.1),
        ("dive", play::Input { dive_held: true, ..go(1.0) }, 1.2, 0.1),
        ("level", go(1.0), 1.5, 0.1),
        ("stop", play::Input::default(), 1.0, 0.1),
    ];
    let mut n = 0;
    for (name, input, secs, every) in plan {
        let mut next = 0.0;
        let mut t = 0.0;
        while t < secs {
            b.stage.step_walk(&mut b.project, &b.lib, &input, false, 1.0 / 60.0);
            let mut show = b.frame(1.0 / 60.0);
            t += 1.0 / 60.0;
            if t >= next {
                next += every;
                let at = Vec3::from(b.project.kid().unwrap().at.offset);
                show.camera.target = at + Vec3::Y * 8.0;
                (show.camera.yaw, show.camera.pitch, show.camera.distance) = (1.2, 0.1, if near { 26.0 } else { 70.0 });
                b.shot(&show, &format!("move-{n:03}-{name}"));
                n += 1;
            }
            if input.jump_just_pressed {
                break;
            }
        }
    }
}

/// A kid running onto ice, sliding, steering, hopping and sliding off it, from the side, with the
/// glow, the ripples and the spray. Writes to `TOYBOX_SHOT_DIR`.
#[test]
#[ignore = "for looking at"]
fn a_slide_in_pictures() {
    if std::env::var_os("TOYBOX_SHOT_DIR").is_none() {
        return;
    }
    let Some(mut b) = bench("slide pictures") else { return };
    b.project.scene_mut().pedestal = false;
    b.frame(0.016);
    b.stage.toggle_walk(&mut b.project);
    let go = |forward: f32, right: f32, icy: bool| play::Input { forward, right, icy_ground: icy, ..Default::default() };
    let plan: Vec<(&str, play::Input, f32, f32)> = vec![
        ("run", play::Input { sprint: true, ..go(1.0, 0.0, false) }, 1.4, 0.2),
        ("onto-ice", play::Input { sprint: true, ..go(1.0, 0.0, true) }, 1.2, 0.1),
        ("slide", go(1.0, 0.0, true), 1.0, 0.2),
        ("steer", go(1.0, 1.0, true), 1.6, 0.2),
        ("coast", go(0.0, 0.0, true), 0.8, 0.2),
        ("hop", play::Input { jump_just_pressed: true, ..go(0.0, 0.0, true) }, 0.02, 0.1),
        ("air", go(0.0, 0.0, true), 0.9, 0.15),
        ("again", go(0.0, 0.0, true), 0.6, 0.2),
        ("off-ice", go(0.0, 0.0, false), 1.6, 0.15),
    ];
    let mut n = 0;
    for (name, input, secs, every) in plan {
        let mut next = 0.0;
        let mut t = 0.0;
        while t < secs {
            b.stage.step_walk(&mut b.project, &b.lib, &input, true, 1.0 / 60.0);
            let mut show = b.frame(1.0 / 60.0);
            t += 1.0 / 60.0;
            if t >= next {
                next += every;
                let at = Vec3::from(b.project.kid().unwrap().at.offset);
                show.camera.target = at + Vec3::Y * 5.0;
                (show.camera.yaw, show.camera.pitch, show.camera.distance) = (0.9, 0.35, 34.0);
                b.shot(&show, &format!("slide-{n:03}-{name}"));
                n += 1;
            }
            if input.jump_just_pressed {
                break;
            }
        }
    }
}

/// Each single pose the game keeps for flying, on its own, from the side. Writes to `TOYBOX_SHOT_DIR`.
#[test]
#[ignore = "for looking at"]
fn the_flying_poses_one_by_one() {
    use ::film::ClipRef;
    let Some(mut b) = bench("flying poses") else { return };
    b.project.scene_mut().pedestal = false;
    for name in ["airIdle", "forward", "left", "right", "up", "down", "dive", "boost", "brake", "hoverA", "hoverB", "wingDive", "armsWide", "wingOpenTpose", "airSurfFR", "flipF", "strafe left", "airA", "airB", "freeFallA"] {
        let k = b.project.kid_mut().unwrap();
        k.play.clips = vec![ClipRef { pack: "CharKidAnimFlyState".into(), name: name.into() }];
        k.play.paused = Some(0.0);
        b.frame(0.1);
        let mut show = b.frame(0.1);
        show.camera.target = Vec3::from(b.project.kid().unwrap().at.offset) + Vec3::Y * 8.0;
        (show.camera.yaw, show.camera.pitch, show.camera.distance) = (1.55, 0.05, 40.0);
        b.shot(&show, &format!("pose-{}", name.replace(' ', "_")));
    }
}

#[test]
fn a_level_piece_moves_turns_and_goes_back() {
    let Some(mut b) = bench("stage piece moves") else { return };
    b.frame(0.016);
    b.load_level("CandleSpace");
    let pieces = b.stage.set().pieces().to_vec();
    // The biggest placed object that is drawn, so that its box is easy to follow.
    let size = |i: usize| b.stage.pieces_box(&[i]).map_or(0.0, |(lo, hi)| (hi - lo).length());
    let i = (0..pieces.len()).filter(|&i| level::movable(&pieces[i]) && size(i) > 2.0 && size(i) < 200.0).max_by(|&a, &c| size(a).total_cmp(&size(c))).expect("a placed object");
    let (lo, hi) = b.stage.pieces_box(&[i]).unwrap();
    let show = b.frame(0.016);
    let before = b.shot(&show, "piece-before");

    let level = b.project.scene_mut().level.as_mut().unwrap();
    level.moved.insert(i, crate::core::project::PieceMove { by: [20.0, 0.0, 0.0], ..Default::default() });
    let show = b.frame(0.016);
    let (lo2, hi2) = b.stage.pieces_box(&[i]).unwrap();
    assert!((lo2 - lo - Vec3::X * 20.0).length() < 0.05 && (hi2 - hi - Vec3::X * 20.0).length() < 0.05, "{lo} {hi} -> {lo2} {hi2}");
    let k = b.stage.set().index_of(Selection::Piece(i)).unwrap();
    assert_eq!(b.stage.set().composed()[k].offset[0], pieces[i].offset[0] + 20.0);
    b.stage.selection = Selection::Piece(i);
    assert!(b.stage.frame_pieces(&[i]));
    let show2 = b.frame(0.016);
    let moved = b.shot(&show2, "piece-moved");
    assert_ne!(before, moved);
    let _ = show;

    // A quarter turn about its own origin swaps the box's width and depth.
    let level = b.project.scene_mut().level.as_mut().unwrap();
    level.moved.insert(i, crate::core::project::PieceMove { yaw_deg: 90.0, ..Default::default() });
    b.frame(0.016);
    let (lo3, hi3) = b.stage.pieces_box(&[i]).unwrap();
    let (a, c) = (hi - lo, hi3 - lo3);
    assert!((a.x - c.z).abs() < 0.1 && (a.z - c.x).abs() < 0.1 && (a.y - c.y).abs() < 0.1, "{a} {c}");

    // The kid is taken beside it, on the ground and facing it.
    assert!(b.stage.take_kid_to(&mut b.project, i));
    let kid = Vec3::from(b.project.kid().unwrap().at.offset);
    let middle = (lo3 + hi3) * 0.5;
    let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
    let reach = (c.x.max(c.z)) * 0.5;
    assert!(flat(kid - middle).length() > reach && flat(kid - middle).length() < reach + 7.0, "{kid} {middle}");
    let yaw = b.project.kid().unwrap().at.yaw_deg.to_radians();
    let facing = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    assert!(facing.dot(flat(middle - kid).normalize()) > 0.99);

    // Put back, it is where the level has it.
    b.project.scene_mut().level.as_mut().unwrap().moved.clear();
    b.frame(0.016);
    let (lo4, hi4) = b.stage.pieces_box(&[i]).unwrap();
    assert!((lo4 - lo).length() < 0.01 && (hi4 - hi).length() < 0.01);
    // Moves are kept in the project file.
    let mut m = LevelRef::new("CandleSpace");
    m.moved.insert(3, crate::core::project::PieceMove { by: [1.0, 2.0, 3.0], scale: 2.0, ..Default::default() });
    let text = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<LevelRef>(&text).unwrap(), m);
    assert!(!serde_json::to_string(&LevelRef::new("CandleSpace")).unwrap().contains("moved"));
}

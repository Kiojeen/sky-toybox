//! Items in World and in the studio, driven as a person would.

use crate::core::project::LevelRef;
use crate::core::{Action, Project, Section};
use crate::dev::{SIZES, Window};
use crate::stage::build::{STEP, fresh, hangs_at};
use egui::{Key, Modifiers};
use glam::{Quat, Vec3};

const NEST: &str = "MainStreet_Apartment";

fn world(name: &str, size: [f32; 2], level: Option<&str>) -> Option<Window> {
    let mut w = Window::open(name, size)?;
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.frames(3);
    if let Some(l) = level {
        w.app.actions.push(Action::UseLevel(l.into()));
        w.frames(2);
        let start = std::time::Instant::now();
        while !w.app.stage.is_set_up(w.app.session.project.scene()) {
            w.frame();
            assert!(start.elapsed().as_secs() < 120, "{l} did not load");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    w.settle();
    // A phone begins with the places to go to.
    if ui::Form::of(size.into()) == ui::Form::Tall && level.is_none() {
        w.hit("Empty studio");
        w.wait(3);
    }
    w.tab("Items");
    w.wait(15);
    w.settle();
    Some(w)
}

fn props(w: &Window) -> usize {
    w.app.session.project.scene().props.len()
}

/// Looks an item up and clicks it.
fn pick(w: &mut Window, name: &str) {
    w.ctx.memory_mut(|m| m.request_focus(egui::Id::unique("item-search")));
    w.frames(2);
    w.press(Key::A, Modifiers::COMMAND);
    // In small letters, or the field itself would be what is clicked.
    w.text(&name.to_lowercase());
    w.frames(3);
    w.hit(name);
}

fn at(w: &Window, i: usize) -> Vec3 {
    Vec3::from(w.app.session.project.scene().props[i].offset)
}

#[test]
fn a_room_is_furnished() {
    let Some(mut w) = world("items_room", [1600.0, 900.0], Some(NEST)) else { return };
    pick(&mut w, "Stone armchair");
    pick(&mut w, "Stone bench");
    assert_eq!(props(&w), 2);
    let (a, b) = (at(&w, 0), at(&w, 1));
    assert!(a.distance(b) > 5.0, "the second one does not stand in the first: {a} {b}");
    w.press(Key::ArrowRight, Modifiers::NONE);
    assert!((at(&w, 1).distance(b) - STEP).abs() < 0.01, "one step for each press");
    w.press(Key::D, Modifiers::COMMAND);
    assert_eq!(props(&w), 3);
    w.pictures();
    w.shot("items-room");
    w.tab("Sets");
    w.hit("Tea for two");
    let n = props(&w);
    assert!(n > 5 && w.app.stage.chosen().len() == n - 3);
    assert_eq!(w.app.session.project.scene().groups.len(), 1);
    w.pictures();
    w.tab("Selected");
    w.frames(3);
    w.shot("items-set");
    // All of it as one group, gone, and back.
    w.press(Key::A, Modifiers::COMMAND);
    w.press(Key::G, Modifiers::COMMAND);
    assert_eq!((w.app.stage.chosen().len(), w.app.session.project.scene().groups.len()), (n, 1));
    w.press(Key::Delete, Modifiers::NONE);
    assert_eq!(props(&w), 0);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(props(&w), n);
    // From above, with the ceiling out of the way.
    w.app.stage.camera.pitch = 1.1;
    w.app.stage.camera.distance = 90.0;
    w.frames(3);
    w.hit("Hide what is in the way");
    w.frames(6);
    w.shot("items-open");
    assert!(w.find("Hide what is in the way").is_none() && w.find("Show all walls").is_some());
}

/// Any level will do, and so will the studio, which has a flat floor.
#[test]
fn items_stand_on_the_ground_everywhere() {
    for level in [None, Some("Dawn"), Some("Prairie_ButterflyFields"), Some("Rain")] {
        let Some(mut w) = world("items_everywhere", [1600.0, 900.0], level) else { return };
        pick(&mut w, "Stone armchair");
        w.pictures();
        w.shot(&format!("items-in-{}", level.unwrap_or("studio")));
        let p = at(&w, 0);
        // The studio is flat, at 0.
        let ground = w.app.stage.floor_without(p.x, p.z, p.y + 3.0, &[0]).or(level.is_none().then_some(0.0));
        assert!(ground.is_some_and(|y| (y - p.y).abs() < 0.1), "{level:?}: {p} over {ground:?}");
        assert!(w.app.stage.sees(p, 0.0), "{level:?}: it is in view");
    }
}

#[test]
fn a_grid_is_kept_when_asked_for() {
    let Some(mut w) = world("items_grid", [1600.0, 900.0], None) else { return };
    let grid = "Keep to a grid: things move and turn in steps. Hold Ctrl for the opposite";
    w.hit(grid);
    assert!(w.app.prefs.grid);
    pick(&mut w, "Stone armchair");
    let off = |v: f32| (v / STEP - (v / STEP).round()).abs();
    let p = at(&w, 0);
    assert!(off(p.x) < 0.01 && off(p.z) < 0.01, "{p}");
    w.hit(grid);
    assert!(!w.app.prefs.grid);
}

#[test]
fn pictures_hang_on_walls() {
    let Some(mut w) = world("items_walls", [1600.0, 900.0], Some(NEST)) else { return };
    let items = w.app.lib.items.clone().unwrap();
    w.shot("items-nest");
    for def in ["AP31PaintingFarm", "StoneWallMirror"] {
        let it = items.by_def(def).unwrap();
        w.app.actions.push(Action::PlaceItem(it.id.clone()));
        w.frames(3);
        let p = w.app.session.project.scene().props.last().unwrap().clone();
        let (yaw, roll) = hangs_at(&p, it).expect("it found a wall");
        assert!(roll.abs() < 0.1);
        w.press(Key::Comma, Modifiers::NONE);
        let turned = w.app.session.project.scene().props.last().unwrap().clone();
        let (after, roll) = hangs_at(&turned, it).unwrap();
        assert!((after - yaw).abs() < 0.1 && (roll.abs() - 22.5).abs() < 0.1 && turned.offset == p.offset, "it rolls on its wall");
        w.press(Key::Period, Modifiers::NONE);
    }
    w.hit("Every shelf");
    w.frames(12);
    w.hit("On walls");
    w.pictures();
    w.shot("items-walls");
}

#[test]
fn the_panel_fits_every_window() {
    for (tag, size) in SIZES.into_iter().chain([("phone", [412.0, 900.0])]) {
        let Some(mut w) = world("items_sizes", size, None) else { return };
        w.tab("Sets");
        w.hit("Reading corner");
        w.pictures();
        w.shot(&format!("items-sets-{tag}"));
        w.hit("All");
        w.pictures();
        w.shot(&format!("items-{tag}"));
    }
}

/// Files of versions that had the Spaces section: what stood in a space is there, and what the
/// app no longer does is left out.
#[test]
fn a_furnished_space_of_an_older_version_opens() {
    let mut p = Project::starter();
    let items = items::Items::sample(&[("Chair", "Chairs")]);
    let scene = p.scene_mut();
    scene.level = Some(LevelRef::new(NEST));
    scene.props.push(fresh(&items.all()[0], Vec3::ONE, Quat::IDENTITY));
    let props = scene.props.clone();
    let mut v = serde_json::to_value(&p).unwrap();
    v["messages"] = serde_json::json!([{ "id": 9, "text": "Hello" }]);
    let scene = &mut v["scenes"][0];
    scene["space"] = serde_json::json!({ "place": { "level": NEST }, "notes": "By the window" });
    scene["memory"] = serde_json::json!({ "steps": [] });
    scene["props"][0]["item"]["kept"] = serde_json::json!({ "userDataBool": true });
    let q: Project = serde_json::from_value(v).unwrap();
    assert_eq!(q.scenes[0].props, props);
    let prefs: crate::core::Prefs = serde_json::from_str(r#"{ "section": "Spaces", "spaces": { "snap": true }, "volume": 0.5 }"#).unwrap();
    assert_eq!((prefs.section, prefs.volume), (Section::World, 0.5));
}

#[test]
fn pictures_of_items_have_their_colours() {
    let Some(mut w) = world("items_colours", [1280.0, 720.0], None) else { return };
    let items = w.app.lib.items.clone().unwrap();
    let gpu = render::headless::gpu().unwrap();
    // White but for its second texture, and stone under one.
    for def in ["AP31PaintingSunflower", "BeachChairCloth"] {
        let it = items.by_def(def).unwrap();
        assert!(it.paint.is_some());
        let piece = fresh(it, Vec3::ZERO, Quat::IDENTITY);
        let coming = w.app.stage.piece_portrait(&gpu, &mut w.app.lib, piece, [96, 72]).unwrap();
        let c = loop {
            if let Some(c) = coming.poll(&gpu.device) {
                break c.unwrap();
            }
        };
        assert_eq!(c.rgba[3], 0, "the corner is empty");
        let seen: Vec<&[u8; 4]> = c.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).collect();
        assert!(seen.len() > 600, "{def} fills its picture");
        let strong = seen.iter().filter(|p| p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap() > 50).count();
        assert!(strong * 4 > seen.len(), "{def} is not grey: {strong} of {}", seen.len());
    }
}

/// An item is pictured alone, whoever stood in the same small studio before it.
#[test]
fn pictures_of_items_have_no_kid_in_them() {
    let Some(mut w) = world("items_alone", [1280.0, 720.0], None) else { return };
    let items = w.app.lib.items.clone().unwrap();
    let gpu = render::headless::gpu().unwrap();
    let picture = |w: &mut Window| {
        let piece = fresh(items.by_def("BeachChairCloth").unwrap(), Vec3::ZERO, Quat::IDENTITY);
        let coming = w.app.stage.piece_portrait(&gpu, &mut w.app.lib, piece, [96, 72]).unwrap();
        loop {
            if let Some(c) = coming.poll(&gpu.device) {
                break c.unwrap().rgba;
            }
        }
    };
    let alone = picture(&mut w);
    let kid = w.app.session.project.kid().cloned().unwrap();
    w.app.stage.style_portrait(&gpu, &mut w.app.lib, &kid, data::look::RenderStyle::Original, [64, 64]).unwrap();
    w.frames(2);
    let after = picture(&mut w);
    let off = alone.iter().zip(&after).filter(|(a, b)| a.abs_diff(**b) > 24).count();
    assert!(off * 50 < alone.len(), "{off} of {} values differ", alone.len());
}

//! The walk's bar and its card of keys, and the switches of its sounds, as a person uses them.

use crate::core::{Action, Section};
use crate::dev::{SIZES, Window};
use egui::Key;

#[test]
fn the_walk_bar_mutes_and_its_keys_can_be_closed() {
    for (tag, size) in [SIZES[0], SIZES[1]] {
        let Some(mut w) = Window::open("walk-bar", size) else { return };
        w.settle();
        w.app.actions.push(Action::Go(Section::World));
        w.settle();
        w.press(Key::P, egui::Modifiers::NONE);
        assert!(w.app.stage.walk.is_some(), "{tag}: the walk key starts the walk");
        w.frames(4);
        // The speaker mutes all movement sounds at once, and is kept.
        assert!(w.app.prefs.movement_sounds);
        w.hit("Mute movement sounds");
        assert!(!w.app.prefs.movement_sounds);
        w.hit("Play movement sounds");
        assert!(w.app.prefs.movement_sounds);
        // The keys are on show.
        assert!(w.app.prefs.walk_keys);
        assert!(w.find("Close the keys").is_some());
        if std::env::var_os("TOYBOX_SHOT_DIR").is_some() {
            w.shot(&format!("walk-bar-{tag}"));
        }
        // The card closes, and the bar brings it back.
        w.hit("Close the keys");
        assert!(!w.app.prefs.walk_keys);
        w.frames(2);
        assert!(w.find("Close the keys").is_none());
        w.hit("Show the keys");
        assert!(w.app.prefs.walk_keys);
        // Forward runs the kid along the view.
        let from = glam::Vec3::from(w.app.session.project.kid().unwrap().at.offset);
        w.hold(Key::W, 40);
        let to = glam::Vec3::from(w.app.session.project.kid().unwrap().at.offset);
        assert!(from.distance(to) > 5.0, "{tag}: {from} to {to}");
        w.press(Key::P, egui::Modifiers::NONE);
        assert!(w.app.stage.walk.is_none());
        assert!(w.find("Mute movement sounds").is_none(), "the bar goes with the walk");
    }
}

#[test]
fn each_kind_of_movement_sound_has_its_switch() {
    let Some(mut w) = Window::open("walk-sounds", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Preferences);
    w.frames(4);
    for (label, get) in [
        ("Footsteps", (|p: &crate::core::Prefs| p.move_sounds.footsteps) as fn(&crate::core::Prefs) -> bool),
        ("Flight", |p| p.move_sounds.flight),
        ("Slides", |p| p.move_sounds.slides),
        ("Movement sounds", |p| p.movement_sounds),
    ] {
        assert!(get(&w.app.prefs), "{label} starts on");
        w.hit(label);
        assert!(!get(&w.app.prefs), "{label} switches off");
    }
    if std::env::var_os("TOYBOX_SHOT_DIR").is_some() {
        w.shot("walk-sounds-settings");
    }
    // Footsteps off leaves them out of an exported film, whatever the speaker says.
    assert_eq!(crate::stage::steps::loudness(&w.app.prefs), None);
    w.app.prefs.move_sounds.footsteps = true;
    w.app.prefs.move_sounds.volume = 0.5;
    assert_eq!(crate::stage::steps::loudness(&w.app.prefs), Some(0.5));
}

#[test]
fn a_flying_kid_is_drawn_where_it_flies() {
    let Some(mut w) = in_level("walk-fly", "Prairie_ButterflyFields") else { return };
    w.press(Key::P, egui::Modifiers::NONE);
    assert!(w.app.stage.walk.is_some());
    w.frames(4);
    let at = |w: &Window| glam::Vec3::from(w.app.session.project.kid().unwrap().at.offset);
    let from = at(&w);
    // Jump, hold to take off and climb, then fly on.
    w.press(Key::Space, egui::Modifiers::NONE);
    w.wait(10);
    w.hold_keys(&[Key::Space, Key::W], 90);
    let up = at(&w);
    assert!(w.app.stage.walk.as_ref().is_some_and(|k| k.flying()), "the kid is in the air");
    w.hold_keys(&[Key::W], 90);
    let on = at(&w);
    shot(&mut w, "fly-on");
    assert!(up.y > from.y + 5.0 && on.distance(up) > 10.0, "{from} {up} {on}");
    // The view goes along with the kid, a little ahead of it.
    let target = w.app.stage.camera.target;
    assert!(target.distance(on) < 15.0, "the view at {target}, the kid at {on}");
}

#[test]
fn the_free_camera_has_a_speed_and_leaves_the_kid_where_it_is() {
    let Some(mut w) = in_level("fly-camera", "Prairie_ButterflyFields") else { return };
    let kid = w.app.session.project.kid().unwrap().at.offset;
    let fly = format!("Fly the camera alone with W A S D, Q and E; the kid stays where it is ({})", w.app.prefs.keys.fly);
    w.hit(&fly);
    assert!(w.app.stage.fly);
    assert!(w.find("Camera speed").is_some(), "the bar of the free camera");
    let mut went = Vec::new();
    for speed in [1.0, 0.1] {
        w.app.prefs.camera_speed = speed;
        let from = w.app.stage.camera.target;
        w.hold_keys(&[Key::W], 30);
        went.push(w.app.stage.camera.target.distance(from));
    }
    shot(&mut w, "fly-camera");
    assert!(went[0] > 5.0 && went[1] < went[0] * 0.2, "{went:?}");
    assert_eq!(w.app.session.project.kid().unwrap().at.offset, kid);
}

#[test]
fn a_door_shows_its_name_under_the_pointer_and_is_picked_with_a_click() {
    let Some(mut w) = in_level("pick-door", "Dawn") else { return };
    let set = w.app.stage.set();
    let (i, piece) = set
        .composed()
        .iter()
        .enumerate()
        .find(|(_, m)| m.mesh_name.starts_with("DawnExitDoor") && crate::stage::level::movable(m))
        .map(|(i, _)| (i, set.selection_at(i)))
        .expect("Isle of Dawn has its exit doors");
    let crate::stage::Selection::Piece(n) = piece else { panic!("{piece:?}") };
    w.app.stage.frame_pieces(&[n]);
    w.frames(20);
    // The middle of the picture.
    let middle = egui::pos2(826.0, 444.0);
    w.point(middle);
    w.wait(8);
    assert_eq!(w.app.stage.hovered(), Some(i), "the door is under the pointer");
    shot(&mut w, "pick-door-hover");
    w.click(middle);
    w.frames(3);
    assert_eq!(w.app.stage.selection, piece);
    assert!(w.find("Take the kid there").is_some(), "the panel of the selected piece comes forward");
    shot(&mut w, "pick-door");
}

#[test]
fn a_right_click_offers_what_can_be_done_with_a_thing() {
    let Some(mut w) = in_level("picture-menu", "Dawn") else { return };
    let set = w.app.stage.set();
    let door = |m: &data::scene::MapMeshPlacement| m.mesh_name.starts_with("DawnExitDoor") && crate::stage::level::movable(m);
    let n = set.pieces().iter().position(door).expect("Isle of Dawn has its exit doors");
    w.app.stage.frame_pieces(&[n]);
    w.frames(20);
    let middle = egui::pos2(826.0, 444.0);
    w.right_click(middle);
    w.frames(3);
    shot(&mut w, "picture-menu");
    assert_eq!(w.app.stage.selection, crate::stage::Selection::Piece(n));
    w.hit("Hide");
    let hidden = |w: &Window| w.app.session.project.scene().level.as_ref().unwrap().hidden.clone();
    assert!(hidden(&w).contains(&n));
    // The menu is there again for what is behind it, and brings the door back.
    w.right_click(middle);
    w.hit("Show the 1 hidden");
    assert!(hidden(&w).is_empty());
    // The ground takes the kid, and the search finds the door again.
    let kid = |w: &Window| glam::Vec3::from(w.app.session.project.kid().unwrap().at.offset);
    let from = kid(&w);
    w.app.stage.selection = crate::stage::Selection::Kid;
    let scene = w.app.session.project.scene().clone();
    w.app.stage.frame_selection(&scene);
    (w.app.stage.camera.pitch, w.app.stage.camera.distance) = (0.6, 60.0);
    w.frames(20);
    w.right_click(egui::pos2(960.0, 600.0));
    shot(&mut w, "ground-menu");
    w.hit("Bring the kid here");
    assert!(kid(&w).distance(from) > 5.0, "{from} to {}", kid(&w));
    w.press(Key::K, egui::Modifiers::COMMAND);
    w.text("dawn exit door");
    w.frames(3);
    shot(&mut w, "find-in-level");
    w.press(Key::Enter, egui::Modifiers::NONE);
    w.frames(3);
    let crate::stage::Selection::Piece(found) = w.app.stage.selection else { panic!("{:?}", w.app.stage.selection) };
    assert!(door(&w.app.stage.set().pieces()[found]));
}

fn in_level(name: &str, level: &str) -> Option<Window> {
    let mut w = Window::open(name, SIZES[1].1)?;
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.app.actions.push(Action::UseLevel(level.into()));
    let start = std::time::Instant::now();
    while !w.app.stage.set().is_ready() {
        w.frame();
        assert!(start.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    w.settle();
    Some(w)
}

fn shot(w: &mut Window, name: &str) {
    if std::env::var_os("TOYBOX_SHOT_DIR").is_some() {
        w.shot(name);
    }
}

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

//! The app at the sizes of phones and tablets.

use super::Window;
use crate::core::{Action, Section};

/// In points, at the size a phone's interface starts with: a phone upright and sideways, a small
/// tablet upright, a tablet.
pub const SIZES: [(&str, [f32; 2]); 4] = [("tall", [320.0, 660.0]), ("low", [660.0, 310.0]), ("tablet-tall", [667.0, 1066.0]), ("tablet", [1066.0, 667.0])];

/// Has the window know that fingers are used.
fn touch(w: &mut Window) {
    for phase in [egui::TouchPhase::Start, egui::TouchPhase::End] {
        w.event(egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos: egui::pos2(1.0, 1.0), force: None });
        w.frame();
    }
}

/// One finger down at `from`, over to `to` and up, as Android and the window library tell it.
fn swipe(w: &mut Window, from: egui::Pos2, to: egui::Pos2) {
    let finger = |phase, pos| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos, force: None };
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    w.queue(finger(egui::TouchPhase::Start, from));
    w.queue(egui::Event::PointerMoved(from));
    w.queue(button(from, true));
    w.frame();
    for i in 1..=10 {
        let at = from + (to - from) * (i as f32 / 10.0);
        w.queue(finger(egui::TouchPhase::Move, at));
        w.queue(egui::Event::PointerMoved(at));
        w.frame();
    }
    w.queue(finger(egui::TouchPhase::End, to));
    w.queue(button(to, false));
    w.queue(egui::Event::PointerGone);
    w.frames(4);
}

/// A swipe that begins on something to tap scrolls the list, and taps nothing.
#[test]
fn a_finger_scrolls_the_lists() {
    let Some(mut w) = Window::open("small-scroll", SIZES[0].1) else { return };
    touch(&mut w);
    w.app.actions.push(Action::Go(Section::World));
    w.settle();
    let level = w.app.session.project.scene().level.clone();
    let row = w.find("No level").expect("the first row");
    swipe(&mut w, row, row - egui::vec2(0.0, 160.0));
    let now = w.find("No level");
    assert!(now.is_none_or(|n| n.y < row.y - 100.0), "from {row:?} to {now:?}");
    assert_eq!(w.app.session.project.scene().level, level, "the swipe opened a level");

    // The closet begins with buttons and goes on with tiles.
    w.app.actions.push(Action::Go(Section::Avatar));
    w.settle();
    let tile = w.find("Capes").expect("a kind of clothes");
    swipe(&mut w, tile, tile - egui::vec2(0.0, 120.0));
    let now = w.find("Capes");
    assert!(now.is_none_or(|n| n.y < tile.y - 80.0), "from {tile:?} to {now:?}");
}

/// What the export window is for can be reached on a phone, both ways up.
#[test]
fn the_button_of_a_dialog_stays_in_sight() {
    for (name, size) in &SIZES[..2] {
        let Some(mut w) = Window::open("small-export", *size) else { return };
        touch(&mut w);
        w.app.actions.push(Action::Go(Section::Avatar));
        w.app.actions.push(Action::Export);
        w.settle();
        let at = w.find("Choose where to save").unwrap_or_else(|| panic!("no button, {name}"));
        assert!(at.y < size[1] - 15.0 && at.x < size[0], "{name}: the button is at {at:?}");
    }
}

/// Pictures of every section at every size, to look at: `TOYBOX_SHOT_DIR`.
#[test]
#[ignore = "makes pictures to look at"]
fn pictures_of_small_screens() {
    let only = std::env::var("TOYBOX_FORM").ok();
    for (name, size) in SIZES {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let Some(mut w) = Window::open("small", size) else { return };
        w.ctx.set_pixels_per_point(2.0);
        touch(&mut w);
        w.settle();
        for s in Section::ALL {
            w.app.actions.push(Action::Go(s));
            w.frames(3);
            w.settle();
            w.pictures();
            w.shot(&format!("{name}-{}", s.title()));
        }
    }
}

/// Every panel of every section with something open in it, and the app's own windows, upright and
/// sideways.
#[test]
#[ignore = "makes pictures to look at"]
fn pictures_of_every_panel_on_a_phone() {
    use crate::core::Example;
    let only = std::env::var("TOYBOX_FORM").ok();
    let part = std::env::var("TOYBOX_PART").ok();
    for (name, size) in &SIZES[..2] {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let Some(mut w) = Window::open("small-panels", *size) else { return };
        w.ctx.set_pixels_per_point(1.5);
        touch(&mut w);
        w.settle();
        let open = [
            (Section::Film, Action::ExampleFilm(Example::Travellers)),
            (Section::Audio, Action::Go(Section::Audio)),
            (Section::World, Action::UseLevel("CandleSpace".into())),
            (Section::Avatar, Action::Go(Section::Avatar)),
            (Section::Animate, Action::Go(Section::Animate)),
            (Section::Print, Action::Go(Section::Print)),
            (Section::Music, Action::Go(Section::Music)),
        ];
        for (s, a) in open {
            if part.as_ref().is_some_and(|p| p != s.title()) {
                continue;
            }
            w.app.actions.push(a);
            w.app.actions.push(Action::Go(s));
            w.frames(3);
            w.settle();
            // A panel comes from the strip of names; the ones without room slide in.
            for i in 0..w.tabs().len() {
                // What can be done with a selection comes and goes with it.
                let Some(&at) = w.tabs().get(i) else { break };
                if at.x > size[0] - 60.0 {
                    let y = at.y;
                    w.point([size[0] * 0.4, y]);
                    w.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(size[0] * 0.5 - at.x, 0.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
                    w.wait(20);
                }
                let Some(&at) = w.tabs().get(i) else { break };
                // The open one would close.
                if i > 0 {
                    w.click(at);
                }
                w.settle();
                w.pictures();
                w.shot(&format!("panel-{name}-{}-{i}", s.title()));
            }
        }
        if part.as_ref().is_none_or(|p| p == "Dialogs") {
            dialogs(&mut w, name);
        }
        if part.as_ref().is_none_or(|p| p == "Windows") {
            for (i, a) in [Action::Preferences, Action::Shortcuts, Action::Tutorials, Action::About, Action::Palette].into_iter().enumerate() {
                w.app.actions.push(a);
                w.frames(4);
                w.shot(&format!("panel-{name}-Window-{i}"));
                w.press(egui::Key::Escape, egui::Modifiers::NONE);
                w.frames(3);
            }
        }
    }
}

/// The questions that lie over the window.
fn dialogs(w: &mut Window, name: &str) {
    let shot = |w: &mut Window, what: &str, acts: Vec<Action>| {
        for a in acts {
            w.app.actions.push(a);
            w.frames(3);
        }
        w.settle();
        w.pictures();
        w.shot(&format!("panel-{name}-Dialogs-{what}"));
        w.press(egui::Key::Escape, egui::Modifiers::NONE);
        w.frames(3);
    };
    shot(w, "1", vec![Action::Go(Section::Avatar), Action::Export]);
    shot(w, "2", vec![Action::NewScene, Action::NewProject]);
    // Nothing to lose, so the film opens without a question.
    w.app.session = crate::core::Session::new(crate::core::Project::starter());
    shot(w, "3", vec![Action::ExampleFilm(crate::core::Example::Travellers), Action::Go(Section::Film), Action::Export]);
}

//! The app at the sizes of phones and tablets.

use super::Window;
use crate::core::{Action, Section};

/// In points, at the size a phone's interface starts with: a phone upright and sideways, a small
/// tablet upright, a tablet.
pub const SIZES: [(&str, [f32; 2]); 4] = [("tall", [343.0, 744.0]), ("low", [744.0, 343.0]), ("tablet-tall", [667.0, 1066.0]), ("tablet", [1066.0, 667.0])];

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
    shot(w, "3", vec![Action::Go(Section::Spaces)]);
    for (i, what) in ["Account: Your user id and session, to load from the game and post to it", "Load from the game: Reads the layout of one of your own spaces"].iter().enumerate() {
        if let Some(at) = w.seek(what, |r| r == egui::Role::Button) {
            w.click(at);
        }
        shot(w, &format!("{}", 4 + i), Vec::new());
    }
    // Nothing to lose, so the film opens without a question.
    w.app.session = crate::core::Session::new(crate::core::Project::starter());
    shot(w, "6", vec![Action::ExampleFilm(crate::core::Example::Travellers), Action::Go(Section::Film), Action::Export]);
}

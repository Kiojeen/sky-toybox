//! The app at the sizes of phones and tablets.

use super::Window;
use crate::core::{Action, Section};

/// In points, at the size a phone's interface starts with: a phone upright and sideways, a small
/// tablet upright, a tablet.
pub const SIZES: [(&str, [f32; 2]); 4] = [("tall", [320.0, 660.0]), ("low", [660.0, 310.0]), ("tablet-tall", [667.0, 1066.0]), ("tablet", [1066.0, 667.0])];

/// Has the window know that fingers are used.
pub(super) fn touch(w: &mut Window) {
    w.event(crate::core::device::touch_screen());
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
    let card = w.find("Dawn Cave").expect("a card");
    swipe(&mut w, card, card - egui::vec2(0.0, 160.0));
    let now = w.find("Dawn Cave");
    assert!(now.is_none_or(|n| n.y < card.y - 100.0), "from {card:?} to {now:?}");
    assert_eq!(w.app.session.project.scene().level, level, "the swipe opened a level");

    // The closet begins with buttons and goes on with tiles.
    w.app.actions.push(Action::Go(Section::Avatar));
    w.settle();
    w.tab("Closet");
    w.wait(15);
    let tile = w.find("Capes").expect("a kind of clothes");
    let from = tile + egui::vec2(0.0, 150.0);
    swipe(&mut w, from, from - egui::vec2(0.0, 120.0));
    let now = w.find("Capes");
    assert!(now.is_none_or(|n| n.y < tile.y - 80.0), "from {tile:?} to {now:?}");
}

/// The way back on a phone, one thing at a time: the open panel, the page behind "More", the
/// section, and only then the app.
#[test]
fn back_closes_what_is_open() {
    let Some(mut w) = Window::open("small-back", SIZES[0].1) else { return };
    touch(&mut w);
    w.app.actions.push(Action::Go(Section::Avatar));
    w.settle();
    let back = |w: &mut Window| {
        let ctx = w.ctx.clone();
        if w.app.back(&ctx) {
            w.press(egui::Key::Escape, egui::Modifiers::NONE);
        }
        w.wait(20);
    };
    let nav = w.find("Film").expect("the bar");
    w.tab("Closet");
    w.wait(20);
    assert!(w.app.shell.sheet && w.find("Film").is_none(), "the panel has the room of the bar");
    back(&mut w);
    assert!(!w.app.shell.sheet);
    assert_eq!(w.find("Film"), Some(nav));
    w.hit("More");
    assert!(w.find("Preferences").is_some());
    back(&mut w);
    assert!(w.find("Preferences").is_none() && w.app.section == Section::Avatar);
    // A section behind it opens and is left again.
    w.hit("More");
    w.hit("Animate");
    w.wait(3);
    assert!(w.app.section == Section::Animate && w.find("Preferences").is_none());
}

/// World begins with places, a thing that was put down can be worked on where it is, and walking
/// has the whole screen.
#[test]
fn world_works_with_one_thumb() {
    let Some(mut w) = Window::open("small-world", [320.0, 693.0]) else { return };
    touch(&mut w);
    w.app.actions.push(Action::Go(Section::World));
    w.settle();
    w.hit("Empty studio");
    w.wait(3);
    assert!(w.find("Empty studio").is_none() && w.find("Avatar").is_some());
    let name = w.app.lib.stage_meshes.first().expect("something to place").name.clone();
    w.app.actions.push(Action::PlaceProp(name));
    w.wait(5);
    assert_eq!(w.app.session.project.scene().props.len(), 1);
    w.hit("Move");
    w.hit("Copy");
    assert_eq!(w.app.session.project.scene().props.len(), 2);
    w.app.actions.push(Action::Go(Section::Animate));
    w.wait(5);
    assert!(w.find("Details").is_none(), "things are moved in World");
    w.app.actions.push(Action::Go(Section::World));
    w.wait(5);
    w.hit("Delete");
    assert_eq!(w.app.session.project.scene().props.len(), 1);
    assert!(w.find("Move").is_none(), "nothing is selected any more");
    w.hit("Walk and fly as the kid");
    w.wait(3);
    assert!(w.app.stage.walk.is_some());
    assert!(w.find("Avatar").is_none() && w.tabs().is_empty(), "nothing but the world");
    w.hit("Stop walking");
    w.wait(3);
    assert!(w.app.stage.walk.is_none() && w.find("Avatar").is_some());
}

/// Enter saves, but not from the button that says not to.
#[test]
fn enter_on_do_not_save_drops_the_work() {
    let Some(mut w) = Window::open("small-unsaved", [320.0, 693.0]) else { return };
    w.app.actions.push(Action::NewScene);
    w.app.actions.push(Action::NewProject);
    w.wait(4);
    assert!(w.app.shell.unsaved.is_some() && w.app.session.is_dirty());
    for _ in 0..4 {
        w.press(egui::Key::Tab, egui::Modifiers::NONE);
        if w.focused().as_deref() == Some("Do not save") {
            break;
        }
    }
    assert_eq!(w.focused().as_deref(), Some("Do not save"));
    w.press(egui::Key::Enter, egui::Modifiers::NONE);
    w.wait(4);
    assert!(w.app.shell.unsaved.is_none());
    assert_eq!(w.app.session.project.scenes.len(), 1, "a new project, not a question where to save");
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

/// What a phone held upright shows on the way through the app: `TOYBOX_SHOT_DIR`.
#[test]
#[ignore = "makes pictures to look at"]
fn pictures_of_the_way_through() {
    let Some(mut w) = Window::open("small-way", [320.0, 693.0]) else { return };
    w.ctx.set_pixels_per_point(2.0);
    touch(&mut w);
    w.app.actions.push(Action::Go(Section::Avatar));
    w.settle();
    let shot = |w: &mut Window, name: &str| {
        w.wait(15);
        w.settle();
        w.pictures();
        w.shot(&format!("way-{name}"));
    };
    shot(&mut w, "1-avatar");
    w.tab("Closet");
    shot(&mut w, "2-closet");
    w.tab("Emotes");
    shot(&mut w, "3-emotes");
    w.hit("Close");
    w.hit("Walk and fly as the kid");
    shot(&mut w, "4-walk");
    w.hit("Stop walking");
    w.wait(5);
    w.hit("Camera angles and lens");
    shot(&mut w, "5-camera");
    w.press(egui::Key::Escape, egui::Modifiers::NONE);
    w.app.actions.push(Action::Go(Section::World));
    shot(&mut w, "6-places");
    w.app.actions.push(Action::UseLevel("CandleSpace".into()));
    w.settle();
    shot(&mut w, "7-home");
    w.tab("Items");
    shot(&mut w, "8-items");
    w.hit("Close");
    w.wait(15);
    w.click([160.0, 330.0]);
    shot(&mut w, "9-tapped");
    w.tab("Levels");
    shot(&mut w, "a-levels");
    w.hit("Close");
    w.wait(15);
    w.hit("More");
    shot(&mut w, "b-more");
    let rest = [
        (Section::Avatar, &["Outfit", "Capture", "Style", "Playback"][..]),
        (Section::World, &["Scene", "Capture", "Cut scenes", "Emotes"][..]),
        (Section::Music, &["Instruments", "Sheets", "Sheet", "MIDI", "Timeline"][..]),
    ];
    for (section, tools) in rest {
        w.app.actions.push(Action::Go(section));
        w.app.shell.close_more(section);
        w.frames(3);
        for name in tools {
            tool(&mut w, name);
            shot(&mut w, &format!("c-{}-{name}", section.title()));
        }
    }
}

/// Opens a panel, sliding the row of tools until it is in reach.
fn tool(w: &mut Window, name: &str) {
    for _ in 0..12 {
        let at = w.seek(name, |r| r == egui::Role::Tab).unwrap_or_else(|| panic!("no tool {name}"));
        if (20.0..300.0).contains(&at.x) {
            return w.click(at);
        }
        w.point([160.0, at.y]);
        let by = (160.0 - at.x).clamp(-160.0, 160.0);
        w.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(by, 0.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
        w.wait(20);
    }
    panic!("{name} stays out of reach");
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
                if i > 0 || !w.app.shell.sheet {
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

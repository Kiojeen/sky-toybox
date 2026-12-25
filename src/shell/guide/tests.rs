use super::*;
use super::lessons::of;
use crate::core::Section;
use crate::dev::{SIZES, Window};

fn at(w: &Window) -> Option<usize> {
    w.app.shell.guide.as_ref().map(|r| r.at)
}

/// The card's place on screen.
fn card_rect(w: &Window) -> Rect {
    w.ctx.memory(|m| m.area_rect(Id::unique("guide-card"))).unwrap()
}

#[test]
fn texts_are_whole() {
    let keys = Keys::default();
    let mut ids = std::collections::BTreeSet::new();
    for g in GUIDES {
        assert!(ids.insert(g.id), "{} is there twice", g.id);
        assert!(g.steps.len() >= 3, "{}", g.id);
        for s in g.steps {
            let t = filled(s.text, &keys);
            assert!(!t.contains(['{', '}', '!']), "{}: {t}", s.title);
            assert!(t.len() < 330, "{} is long: {}", s.title, t.len());
            assert!(!s.title.ends_with('.'));
        }
    }
    for s in Section::ALL {
        assert!(s == Section::Home || of(s).section == s, "{s:?} has no tutorial");
    }
}

/// The tutorial that teaches the walk names the keys the walk reads, and no key it does not.
#[test]
fn the_walk_is_taught_with_its_own_keys() {
    let level = GUIDES.iter().find(|g| g.id == "level").unwrap();
    let step = level.steps.iter().find(|s| s.title == "Walk through it").unwrap();
    let text = filled(step.text, &Keys::default());
    for key in ["W A S D", "Shift", "Space", "C"] {
        assert!(text.contains(key), "{key}: {text}");
        assert!(crate::stage::play::KEYS.iter().any(|(k, _)| k.contains(key)), "{key} is not on the stage's card");
    }
    // F once opened the cape; flight needs no key of its own now.
    assert!(!text.contains(" F "), "{text}");
}

#[test]
fn cards_stand_beside_what_they_point_at() {
    let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
    let size = vec2(340.0, 200.0);
    for t in [
        Rect::from_min_size(pos2(68.0, 68.0), vec2(290.0, 600.0)),
        Rect::from_min_size(pos2(970.0, 68.0), vec2(300.0, 600.0)),
        Rect::from_min_size(pos2(360.0, 430.0), vec2(600.0, 270.0)),
        Rect::from_min_size(pos2(1000.0, 4.0), vec2(90.0, 26.0)),
        Rect::from_min_size(pos2(4.0, 690.0), vec2(40.0, 26.0)),
    ] {
        let r = Rect::from_min_size(place(Some(t), None, size, area), size);
        assert!(area.contains_rect(r) && !r.intersects(t), "{t:?} {r:?}");
    }
    // A tab: the card keeps off its panel as well.
    let (tab, panel) = (Rect::from_min_size(pos2(120.0, 40.0), vec2(60.0, 26.0)), Rect::from_min_size(pos2(68.0, 68.0), vec2(290.0, 600.0)));
    assert_eq!(place(Some(tab), Some(panel), size, area), pos2(panel.right() + GAP, tab.top()));
}

/// Every step of every guide points at something that is there, and the card keeps off it.
#[test]
fn every_step_finds_its_control() {
    for (tag, window) in [SIZES[0], SIZES[1]] {
        let Some(mut w) = Window::open("guides", window) else { return };
        w.settle();
        for g in GUIDES {
            w.app.actions.push(Action::Guide(g.id));
            w.settle();
            for (i, s) in g.steps.iter().enumerate() {
                // What the step before asks for.
                if (g.id, i) == ("atlas", 1) {
                    w.hit("Atlases");
                    w.settle();
                }
                if (g.id, i) == ("atlas", 2) {
                    // The atlas list is read on its own worker, which a busy machine makes slow.
                    let start = std::time::Instant::now();
                    while w.find("UIPackedAtlas1").is_none() && start.elapsed().as_secs() < 120 {
                        w.wait(10);
                    }
                    w.hit("UIPackedAtlas1");
                    w.settle();
                }
                if (g.id, i) == ("spaces", 1) {
                    let nest = w.app.lib.places.iter().find(|p| p.nest).unwrap().level.clone();
                    w.hit(&crate::sections::spaces::level_title(&w.app.lib, &nest));
                    w.settle();
                }
                if (g.id, i) == ("textures", 1) {
                    let name = w.app.lib.outfits.as_ref().unwrap().items[0].raw.diffuse_tex.clone();
                    w.app.actions.push(Action::ShowTexture(name));
                    w.settle();
                }
                if (g.id, i) == ("level-pieces", 1) {
                    open_level(&mut w);
                }
                if (g.id, i) == ("level-pieces", 2) {
                    pick_piece(&mut w);
                }
                if (g.id, i) == ("cut-scenes", 1) {
                    open_level(&mut w);
                }
                if (g.id, i) == ("cut-scenes", 2) {
                    w.tab("Cut scenes");
                    w.settle();
                    w.hit(CUT_SCENE);
                    w.settle();
                }
                if (g.id, i) == ("film-places", 1) && w.app.session.project.film.is_empty() {
                    w.hit("Add this view as a shot");
                    w.settle();
                }
                // A film is there from the step after the one that starts it.
                if g.id == "film" {
                    w.app.session.project.film_open = i > 0;
                    w.settle();
                }
                if let Some(run) = &mut w.app.shell.guide {
                    run.turn(i);
                }
                w.frames(40);
                let area = w.ctx.content_rect();
                let t = find::find(&w.ctx, s.at, area);
                // Some controls come with the step before them.
                let later = ["Make the video", "Add a second shot", "Let the camera move", "Play it", "Write a title", "Add sound", "That is a film"];
                assert!(s.at.is_empty() || t.is_some() || later.contains(&s.title), "{tag} {}: nothing to point at for {:?}", g.id, s.title);
                let card = card_rect(&w);
                assert!(area.contains_rect(card), "{tag} {} {}: {card:?}", g.id, s.title);
                if let Some(t) = t {
                    assert!(!card.intersects(t), "{tag} {} {}: the card covers {t:?}", g.id, s.title);
                }
                if tag == "m" && std::env::var_os("TOYBOX_SHOT_DIR").is_some() {
                    w.shot(&format!("guide-{}-{i}", g.id));
                }
            }
        }
    }
}

/// The film tutorial from its first step to its last, doing what it says.
#[test]
fn the_film_guide_can_be_followed() {
    let Some(mut w) = Window::open("guide-film", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Guide("film"));
    w.settle();
    assert_eq!((w.app.section, at(&w)), (Section::Film, Some(0)));
    w.hit("New film");
    w.frames(90);
    assert_eq!(at(&w), Some(1), "a finished step goes on by itself");
    w.hit("Next");
    w.hit("Next");
    w.hit("Add this view as a shot");
    assert_eq!(w.app.session.project.film.shots.len(), 1);
    w.frames(90);
    assert_eq!(at(&w), Some(4), "a finished step goes on by itself");
    w.hit("Push in");
    w.frames(90);
    assert_eq!(at(&w), Some(5));
    w.tab("Emotes");
    w.settle();
    w.hit("Bow");
    w.frames(90);
    assert_eq!(at(&w), Some(6));
    w.press(egui::Key::Space, egui::Modifiers::NONE);
    w.frames(90);
    assert_eq!(at(&w), Some(7));
    w.hit("Shot");
    w.frames(90);
    w.hit("Title");
    w.frames(90);
    assert_eq!(at(&w), Some(9));
    w.hit("Skip");
    w.hit("Export film");
    w.frames(90);
    assert_eq!(at(&w), Some(11));
    w.press(egui::Key::Escape, egui::Modifiers::NONE);
    w.hit("Finish");
    assert_eq!(at(&w), None);
    assert!(w.app.prefs.seen.contains("guide:film"));
}

/// The tutorial on places, doing what it says: a shot in another level, then playing.
#[test]
fn the_places_guide_can_be_followed() {
    let Some(mut w) = Window::open("guide-film-places", SIZES[1].1) else { return };
    w.settle();
    let Some(title) = w.app.lib.level("Prairie_ButterflyFields").map(|l| l.title.clone()) else { return };
    w.app.actions.push(Action::Guide("film-places"));
    w.settle();
    assert_eq!((w.app.section, at(&w)), (Section::Film, Some(0)));
    w.hit("New film");
    w.frames(4);
    w.hit("Add this view as a shot");
    w.frames(90);
    assert_eq!(at(&w), Some(1), "a finished step goes on by itself");
    w.hit("A new shot in another place, with the same kids");
    w.frames(4);
    w.text(&title[..6]);
    w.frames(4);
    w.hit(&title);
    w.frames(90);
    assert_eq!(at(&w), Some(2));
    let p = &w.app.session.project;
    let maps: Vec<_> = p.film.shots.iter().map(|s| p.scene_by_id(s.scene).and_then(|s| s.level.as_ref()).map(|l| l.id.clone())).collect();
    assert_eq!(maps, [None, Some("Prairie_ButterflyFields".to_owned())]);
    w.hit("Next");
    w.hit("Skip");
    w.hit("Next");
    assert_eq!(at(&w), Some(5));
    w.press(egui::Key::Space, egui::Modifiers::NONE);
    w.frames(90);
    w.hit("Finish");
    assert_eq!(at(&w), None);
    assert!(w.app.prefs.seen.contains("guide:film-places"));
}

/// Opens a level in World and waits for it.
fn open_level(w: &mut Window) {
    if w.app.session.project.scene().level.is_none() {
        w.app.actions.push(Action::UseLevel("Prairie_ButterflyFields".into()));
    }
    let start = std::time::Instant::now();
    while !w.app.stage.set().is_ready() {
        w.frame();
        assert!(start.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    w.settle();
}

/// Selects a placed object of the open level, as a click on it would.
fn pick_piece(w: &mut Window) -> usize {
    let i = w.app.stage.set().pieces().iter().position(crate::stage::level::movable).expect("a placed object");
    w.app.stage.selection = crate::stage::Selection::Piece(i);
    w.frames(2);
    i
}

/// The level pieces tutorial from its first step to its last, doing what it says.
#[test]
fn the_pieces_guide_can_be_followed() {
    let Some(mut w) = Window::open("guide-level-pieces", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Guide("level-pieces"));
    w.settle();
    assert_eq!((w.app.section, at(&w)), (Section::World, Some(0)));
    open_level(&mut w);
    w.frames(90);
    assert_eq!(at(&w), Some(1), "a finished step goes on by itself");
    let i = pick_piece(&mut w);
    w.frames(90);
    assert_eq!(at(&w), Some(2));
    w.tab("Selected");
    w.settle();
    w.hit("Take the kid there");
    w.frames(4);
    w.hit("Next");
    assert_eq!(at(&w), Some(3));
    w.app.session.project.scene_mut().level.as_mut().unwrap().moved.insert(i, crate::core::project::PieceMove { by: [5.0, 0.0, 0.0], ..Default::default() });
    w.frames(90);
    assert_eq!(at(&w), Some(4));
    w.hit("Hide");
    w.frames(90);
    assert!(w.app.session.project.scene().level.as_ref().unwrap().hidden.contains(&i));
    assert!(at(&w).is_none_or(|s| s == 4));
    if at(&w).is_some() {
        w.hit("Finish");
    }
    assert_eq!(at(&w), None);
    assert!(w.app.prefs.seen.contains("guide:level-pieces"));
}

/// A cut scene of the level [`open_level`] opens.
const CUT_SCENE: &str = "Intro (AP15)";

/// The cut scene tutorial from its first step to its last, doing what it says.
#[test]
fn the_cut_scene_guide_can_be_followed() {
    let Some(mut w) = Window::open("guide-cut-scenes", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Guide("cut-scenes"));
    w.settle();
    assert_eq!((w.app.section, at(&w)), (Section::World, Some(0)));
    open_level(&mut w);
    w.frames(90);
    assert_eq!(at(&w), Some(1), "a finished step goes on by itself");
    w.tab("Cut scenes");
    w.settle();
    w.hit(CUT_SCENE);
    w.frames(90);
    assert_eq!(at(&w), Some(2));
    w.hit("Play");
    w.frames(90);
    assert_eq!(at(&w), Some(3));
    w.hit("Stop and give the level and the camera back");
    w.frames(4);
    w.hit("Next");
    assert_eq!(at(&w), Some(4));
    w.hit("Make a film");
    w.frames(90);
    assert!(!w.app.session.project.film.shots.is_empty());
    assert!(at(&w).is_none_or(|s| s == 4));
    if at(&w).is_some() {
        w.hit("Finish");
    }
    assert_eq!(at(&w), None);
    assert!(w.app.prefs.seen.contains("guide:cut-scenes"));
}

/// Someone with a finger is not told about the mouse or the keyboard.
#[test]
fn tutorials_speak_of_fingers_on_a_phone() {
    let all: Vec<_> = GUIDES.iter().filter(|g| g.section != Section::Live).flat_map(|g| g.steps).map(|s| s.text).collect();
    for (mouse, _) in super::TOUCH {
        assert!(GUIDES.iter().flat_map(|g| g.steps).any(|s| s.text.contains(mouse)), "no longer said: {mouse}");
    }
    for text in all {
        let said = super::by_touch(text);
        for word in ["Ctrl", "wheel", "mouse", "right button", "click", "Click", "W A S D", "computer"] {
            assert!(!said.contains(word), "{word}: {said}");
        }
    }
}

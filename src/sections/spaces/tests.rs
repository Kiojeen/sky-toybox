//! The section in a window without a screen, and everything that goes to the game against a
//! stand-in with invented values.

use super::prefs::Mode;
use crate::core::{Action, Section};
use crate::dev::{SIZES, Window};
use ::account::{Fault, Reply, Route, Service, Session, Transport};
use egui::{Key, Modifiers};
use serde_json::{Value, json};
use spaces::{Layout, Origin};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const USER: &str = "00000000-1111-2222-3333-44444444abcd";
const TOKEN: &str = "invented0invented1invented2";
const NEST: &str = "MainStreet_Apartment";

fn open(name: &str, size: [f32; 2], mode: Mode) -> Option<Window> {
    let mut w = Window::open(name, size)?;
    w.app.prefs.spaces.mode = mode;
    w.app.actions.push(Action::Go(Section::Spaces));
    w.settle();
    Some(w)
}

/// The service as the tests need it: one space, kept in memory.
#[derive(Default)]
struct Game {
    has: Mutex<Option<Value>>,
    asked: Mutex<Vec<Route>>,
    /// Answers every request with this status instead.
    trouble: Mutex<Option<u16>>,
}

impl Transport for Game {
    fn post(&self, route: Route, _: &Session, body: &Value) -> Result<Reply, Fault> {
        self.asked.lock().unwrap().push(route);
        assert_eq!((body["user"].as_str(), body["session"].as_str()), (Some(USER), Some(TOKEN)));
        if let Some(status) = *self.trouble.lock().unwrap() {
            return Ok(Reply { status, body: "{}".into() });
        }
        let mut has = self.has.lock().unwrap();
        let out = match route {
            Route::LoadSpace => match &*has {
                Some(v) if v["level_id"] == body["level_id"] => {
                    let mut v = v.clone();
                    v["status"] = "OK".into();
                    v
                }
                _ => json!({ "status": "no result" }),
            },
            Route::SaveSpace => {
                *has = Some(json!({ "level_id": body["level_id"], "stage_id": body["stage_id"], "props": body["props"] }));
                json!({ "status": "OK" })
            }
            Route::Feeds => json!({ "feeds": [{ "message": "Hello from the water", "user_id": USER, "extra_data": { "prompt_used": "" } }] }),
        };
        Ok(Reply { status: 200, body: out.to_string() })
    }
}

#[test]
fn start_pages() {
    for (tag, size) in SIZES {
        let Some(mut w) = open("spaces_start", size, Mode::Spaces) else { return };
        w.shot(&format!("spaces-start-{tag}"));
        w.app.prefs.spaces.mode = Mode::Memories;
        w.frames(3);
        w.shot(&format!("memories-start-{tag}"));
        w.app.prefs.spaces.mode = Mode::Messages;
        w.frames(3);
        w.shot(&format!("messages-start-{tag}"));
    }
}

/// Opens an empty design in the nest.
fn nest(name: &str, size: [f32; 2]) -> Option<Window> {
    let mut w = open(name, size, Mode::Spaces)?;
    let title = super::level_title(&w.app.lib, NEST);
    w.hit(&title);
    w.settle();
    w.frames(20);
    Some(w)
}

fn props(w: &Window) -> usize {
    w.app.session.project.scene().props.len()
}

#[test]
fn a_nest_is_furnished() {
    let Some(mut w) = nest("spaces_nest", [1600.0, 900.0]) else { return };
    let place = w.app.lib.places.iter().find(|p| p.level == NEST).unwrap().clone();
    let space = w.app.session.project.scene().space.clone().unwrap();
    assert_eq!((space.place, space.limit, space.from_game), (place, None, false));
    w.hit("Stone armchair");
    w.hit("Stone bench");
    assert_eq!(props(&w), 2);
    let at = |w: &Window, i: usize| glam::Vec3::from(w.app.session.project.scene().props[i].offset);
    let (a, b) = (at(&w, 0), at(&w, 1));
    assert!(a.distance(b) > 5.0, "the second one does not stand in the first: {a} {b}");
    // One step of the grid per key press.
    w.press(Key::ArrowRight, Modifiers::NONE);
    assert!((at(&w, 1).distance(b) - crate::stage::build::STEP).abs() < 0.01);
    w.press(Key::D, Modifiers::COMMAND);
    assert_eq!(props(&w), 3);
    w.pictures();
    w.shot("nest-one");
    w.tab("Sets");
    w.hit("Tea for two");
    let n = props(&w);
    assert!(n > 5 && w.app.stage.chosen().len() == n - 3);
    assert_eq!(w.app.session.project.scene().groups.len(), 1);
    w.pictures();
    w.shot("nest-set");
    w.tab("Check");
    w.tab("Notes");
    w.frames(3);
    w.shot("nest-check");
    // All of it as one group, gone, and back.
    w.press(Key::A, Modifiers::COMMAND);
    w.press(Key::G, Modifiers::COMMAND);
    let groups = |w: &Window| w.app.session.project.scene().groups.len();
    assert_eq!((w.app.stage.chosen().len(), groups(&w)), (n, 1));
    w.press(Key::Delete, Modifiers::NONE);
    assert_eq!(props(&w), 0);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(props(&w), n);
    // From above, with the ceiling out of the way.
    w.app.stage.camera.pitch = 1.1;
    w.app.stage.camera.distance = 90.0;
    w.frames(3);
    w.shot("nest-above");
    w.hit("Hide what is in the way");
    w.frames(6);
    w.shot("nest-open");
    assert!(w.find("Hide what is in the way").is_none() && w.find("Show all walls").is_some());
}

#[test]
fn pictures_hang_on_walls() {
    let Some(mut w) = nest("spaces_walls", [1600.0, 900.0]) else { return };
    let items = w.app.lib.items.clone().unwrap();
    w.app.prefs.spaces.only_mine = false;
    for def in ["AP31PaintingFarm", "StoneWallMirror"] {
        let it = items.by_def(def).unwrap();
        w.app.stage.place_item(&mut w.app.session.project, it, None);
        w.frames(3);
        let p = w.app.session.project.scene().props.last().unwrap().clone();
        let (yaw, roll) = crate::stage::build::hangs_at(&p, it).expect("it found a wall");
        assert!(roll.abs() < 0.1);
        w.press(Key::Comma, Modifiers::NONE);
        let turned = w.app.session.project.scene().props.last().unwrap().clone();
        let (after, roll) = crate::stage::build::hangs_at(&turned, it).unwrap();
        assert!((after - yaw).abs() < 0.1 && (roll.abs() - 22.5).abs() < 0.1 && turned.offset == p.offset, "it rolls on its wall");
        w.press(Key::Period, Modifiers::NONE);
    }
    let scene = w.app.session.project.scene();
    let t = super::model::tally(scene, scene.space.as_ref().unwrap(), &items);
    assert!(t.fits(), "{:?}", t.problems);
    w.hit("All items");
    w.frames(12);
    w.shot("walls-list");
    w.hit("On walls");
    w.pictures();
    w.shot("walls");
}

#[test]
fn every_kind_of_place_starts_well() {
    let Some(mut w) = open("spaces_places", [1600.0, 900.0], Mode::Spaces) else { return };
    let places = w.app.lib.places.clone();
    let prefs = w.app.prefs.spaces.clone();
    for (i, p) in places.iter().enumerate().filter(|(i, p)| p.nest || p.open || i % 6 == 0) {
        let id = super::model::add_scene(&mut w.app.session.project, p, &p.stage, &prefs);
        w.app.sections.spaces.arriving = Some(id);
        w.settle();
        w.frames(10);
        w.tab("Sets");
        w.hit("Tea for two");
        w.frames(3);
        w.shot(&format!("place-{i}"));
        let at = w.app.session.project.scene().props.iter().map(|p| glam::Vec3::from(p.offset)).sum::<glam::Vec3>() / 5.0;
        assert!(w.app.stage.sees(at, 0.0), "the new set is in view in {}", p.level);
    }
}

#[test]
fn the_editor_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = nest("spaces_sizes", size) else { return };
        w.tab("Sets");
        w.hit("Reading corner");
        w.tab("Items");
        w.pictures();
        w.shot(&format!("nest-{tag}"));
    }
}

/// Whether anything on screen has `part` in its words.
fn says(w: &mut Window, part: &str) -> bool {
    w.ctx.enable_accesskit();
    w.frame();
    let Some(tree) = w.frame().platform_output.accesskit_update else { return false };
    tree.nodes.iter().any(|(_, n)| n.label().or(n.value()).is_some_and(|t| t.contains(part)))
}

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-spaces").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Puts the stand-in behind the section, and copies where tests may write.
fn connect(w: &mut Window, name: &str) -> (Arc<Game>, PathBuf) {
    let (game, dir) = (Arc::new(Game::default()), folder(name));
    let t = &mut w.app.sections.spaces.transfer;
    (t.service, t.folder) = (Service::with(game.clone(), Duration::ZERO), dir.clone());
    (game, dir)
}

impl Game {
    fn holds(&self) -> Layout {
        let v = self.has.lock().unwrap().clone().unwrap();
        Layout::parse(&v.to_string()).unwrap().unwrap()
    }

    fn asked(&self) -> Vec<Route> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

fn type_in(w: &mut Window, field: egui::Id, text: &str) {
    w.ctx.memory_mut(|m| m.request_focus(field));
    w.frames(2);
    w.press(Key::A, Modifiers::COMMAND);
    w.text(text);
}

#[test]
fn a_space_comes_from_the_game_and_goes_back() {
    use super::account::{token_id, user_id};
    let Some(mut w) = nest("spaces_post", [1600.0, 900.0]) else { return };
    let (game, dir) = connect(&mut w, "post");
    // What the player has in the game: a few things on the floor of the nest.
    w.tab("Sets");
    w.hit("Round the fire");
    let was = super::model::layout_of(w.app.session.project.scene(), Origin::Shrine).unwrap();
    assert!(was.props.len() > 3);
    *game.has.lock().unwrap() = Some(json!({ "level_id": was.level, "stage_id": was.stage, "props": was.props_json() }));

    w.hit("Load from the game");
    w.frames(3);
    w.shot("load");
    assert!(w.find("Load it").is_none(), "nobody is signed in yet");
    w.hit("Set up the account");
    w.frames(3);
    w.shot("account-empty");
    type_in(&mut w, user_id(), "not a user id");
    type_in(&mut w, token_id(), TOKEN);
    w.hit("Use and check");
    assert!(w.app.sections.spaces.account.session.is_none() && game.asked().is_empty());
    w.shot("account-wrong");
    type_in(&mut w, user_id(), USER);
    w.hit("Use and check");
    w.settle();
    assert!(says(&mut w, "The game accepts it."));
    assert!(!says(&mut w, TOKEN) && !says(&mut w, USER), "neither is shown");
    w.shot("account-in-use");
    w.press(Key::Escape, Modifiers::NONE);
    w.shot("load-ready");
    w.hit("Load it");
    w.settle();
    w.frames(20);
    let space = w.app.session.project.scene().space.clone().unwrap();
    assert!(space.from_game && space.origin == Some(Origin::Shrine), "the floor tells the origin: {:?}", space.origin);
    let mine = w.app.prefs.spaces.mine.clone();
    assert!(!mine.is_empty(), "what stands there is the player's");
    assert_eq!(game.asked(), [Route::LoadSpace, Route::LoadSpace]);

    // Nothing changed means nothing to post.
    w.hit("Post to the game");
    w.hit("Compare with the game");
    w.settle();
    assert!(says(&mut w, "exactly this"));
    w.press(Key::Escape, Modifiers::NONE);
    w.tab("Items");
    w.hit("Beach recliner");
    w.hit("Post to the game");
    w.frames(3);
    w.shot("post-needs");
    assert!(says(&mut w, "not marked as yours"));
    w.hit("I have Beach recliner");
    w.hit("Compare with the game");
    w.settle();
    w.shot("post-changes");
    game.asked();
    w.hit("Post now");
    w.settle();
    assert!(game.asked().is_empty(), "not before the notice was read");
    w.hit("I understand, and I want to post to my own account");
    w.hit("Post now");
    w.settle();
    w.shot("post-done");
    assert_eq!(game.asked(), [Route::SaveSpace, Route::LoadSpace]);
    assert!(says(&mut w, "gives back exactly this layout"));
    assert_eq!(game.holds().props.len(), was.props.len() + 1);
    let copy: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(copy.len(), 1);
    let text = std::fs::read_to_string(copy[0].path()).unwrap();
    assert!(!text.contains(USER) && !text.contains(TOKEN));

    w.hit("Put the old layout back");
    w.hit("Compare with the game");
    w.settle();
    assert!(says(&mut w, "The next post can go in"));
    w.shot("post-back");
    w.hit("Post now");
    w.settle();
    assert_eq!(game.holds().props.len(), was.props.len() + 1, "posts are a minute apart");
    w.app.sections.spaces.transfer.posted = None;
    w.hit("Post now");
    w.settle();
    assert!(spaces::compare::changes(&game.holds(), &was).is_empty());
    w.press(Key::Escape, Modifiers::NONE);

    // A session that ended.
    *game.trouble.lock().unwrap() = Some(401);
    w.hit("Post to the game");
    w.hit("Compare with the game");
    w.settle();
    w.shot("post-ended");
    w.hit("Paste a new session");
    assert!(w.app.sections.spaces.account.session.is_none() && w.app.sections.spaces.account.open);
    let project = serde_json::to_string(&w.app.session.project).unwrap() + &serde_json::to_string(&w.app.prefs).unwrap();
    assert!(!project.contains(TOKEN) && !project.contains(USER));
}

#[test]
fn a_closed_shrine_is_not_posted_to() {
    let Some(mut w) = open("spaces_closed", [1600.0, 900.0], Mode::Spaces) else { return };
    let (game, _) = connect(&mut w, "closed");
    w.app.sections.spaces.account.session = Session::new(USER, TOKEN).ok();
    let place = w.app.lib.places.iter().find(|p| !p.nest && !p.open).unwrap().clone();
    let prefs = w.app.prefs.spaces.clone();
    super::model::add_scene(&mut w.app.session.project, &place, "Waiting", &prefs);
    w.settle();
    w.frames(10);
    w.tab("Sets");
    w.hit("Tea for two");
    w.hit("Post to the game");
    w.frames(3);
    w.shot("post-closed");
    assert!(says(&mut w, "This shrine is closed"));
    assert!(w.find("Compare with the game").is_none() && game.asked().is_empty());
}

#[test]
fn designs_go_through_files() {
    let Some(mut w) = nest("spaces_files", [1600.0, 900.0]) else { return };
    let dir = folder("files");
    w.tab("Sets");
    w.hit("Reading corner");
    w.hit("Share");
    w.frames(3);
    w.shot("share");
    w.press(Key::Escape, Modifiers::NONE);
    let items = w.app.lib.items.clone().unwrap();
    let scene = w.app.session.project.scene().clone();
    let (design, _) = super::model::design_of(&scene, &items).unwrap();
    let layout = super::model::layout_of(&scene, Origin::Shrine).unwrap();
    let files = [("a.space.json", design.to_text()), ("b.json", layout.to_json().to_string()), ("c.json", "{ \"title\": 4 }".to_owned())];
    for (name, text) in &files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let scenes = |w: &Window| w.app.session.project.scenes.len();
    let before = scenes(&w);
    w.app.actions.push(Action::OpenDesign(dir.join("a.space.json")));
    w.settle();
    w.frames(20);
    assert_eq!((scenes(&w), props(&w)), (before + 1, scene.props.len()));
    assert_eq!(w.app.session.project.scene().groups.len(), scene.groups.len());
    for (a, b) in w.app.session.project.scene().props.iter().zip(&scene.props) {
        assert!(glam::Vec3::from(a.offset).distance(b.offset.into()) < 0.02 && (a.rot_y_deg - b.rot_y_deg).abs() < 0.1, "{a:?} {b:?}");
    }
    w.app.actions.push(Action::OpenDesign(dir.join("b.json")));
    w.settle();
    w.frames(20);
    assert_eq!((scenes(&w), props(&w)), (before + 2, scene.props.len()));
    assert!(w.app.session.project.scene().space.as_ref().unwrap().from_game);
    w.app.actions.push(Action::OpenDesign(dir.join("c.json")));
    w.settle();
    assert_eq!(scenes(&w), before + 2);
    assert!(says(&mut w, "Could not open c.json"));
}

#[test]
fn messages_are_written_and_read() {
    let Some(mut w) = open("spaces_messages", [1600.0, 900.0], Mode::Messages) else { return };
    let (game, _) = connect(&mut w, "messages");
    w.hit("New message");
    w.text("Meet me by the old harbour when the tide is out.");
    let q = w.app.lib.prompts.iter().find(|p| p.about == spaces::message::About::Message).unwrap().text.clone();
    w.hit(&q);
    let m = w.app.session.project.messages[0].clone();
    assert_eq!((m.text.as_str(), m.prompt.as_str()), ("Meet me by the old harbour when the tide is out.", q.as_str()));
    w.shot("message");
    w.press(Key::Escape, Modifiers::NONE);
    w.hit("Write without the question");
    assert!(w.app.session.project.messages[0].prompt.is_empty());

    w.app.sections.spaces.account.session = Session::new(USER, TOKEN).ok();
    let level = w.app.lib.levels[0].id.clone();
    for _ in 0..2 {
        w.hit("Read the boats you left in a level of the game");
        w.app.sections.spaces.transfer.level = level.clone();
        w.frames(3);
        w.shot("boats");
        w.hit("Read them");
        w.settle();
    }
    assert_eq!(game.asked(), [Route::Feeds, Route::Feeds]);
    let all = &w.app.session.project.messages;
    assert_eq!((all.len(), all[1].text.as_str(), &all[1].level), (2, "Hello from the water", &level), "the same boat is taken once");
    w.hit("Delete this message");
    assert_eq!(w.app.session.project.messages.len(), 1);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.session.project.messages.len(), 2);
}

#[test]
fn a_memory_is_staged() {
    let Some(mut w) = open("spaces_memory", [1600.0, 900.0], Mode::Memories) else { return };
    let level = w.app.lib.levels.iter().find(|l| l.id == "Dawn").unwrap().id.clone();
    let id = super::places::add_memory(&mut w.app.session.project, level, "Farewell");
    w.app.sections.spaces.arriving = Some(id);
    w.settle();
    w.frames(30);
    let steps = |w: &Window| w.app.session.project.scene().memory.as_ref().unwrap().steps.clone();
    assert_eq!(steps(&w).len(), 1);
    w.hit("Jolly Dance");
    w.hit("Add step");
    assert_eq!(steps(&w).len(), 2);
    assert_eq!(steps(&w)[0].at, steps(&w)[1].at);
    // The second step happens elsewhere: the kid is moved, the first step stays.
    let from = steps(&w)[0].at;
    w.app.session.project.scene_mut().kids[0].at.offset[0] += 20.0;
    w.frames(3);
    assert_eq!((steps(&w)[0].at, steps(&w)[1].at[0]), (from, from[0] + 20.0));
    w.app.session.project.scene_mut().memory.as_mut().unwrap().steps[1].say = "See you on the other side".into();
    w.pictures();
    w.shot("memory");
    let sees = |w: &Window| w.app.stage.sees(glam::Vec3::from(w.app.session.project.scene().kids[0].at.offset) + glam::Vec3::Y * 7.0, 4.0);
    w.hit("Step 1: Jolly Dance");
    assert_eq!(w.app.session.project.scene().kids[0].at.offset, from, "the kid goes where the step is");
    assert!(sees(&w));
    w.hit("Step 2: Stands still");
    assert!(sees(&w), "the camera goes along");
    w.hit("Step 1: Jolly Dance");
    w.hit("Play");
    w.frames(60);
    w.shot("memory-plays");
    assert!(w.find("Stop").is_some());
    // Stopped on the way to the second spot, and shortly before the end.
    let bar = w.find("Place in the memory").unwrap();
    w.click(bar);
    w.frames(20);
    w.hit("Stop");
    w.frames(3);
    assert!(sees(&w), "the camera finds back to the kid");
    w.hit("Step 1: Jolly Dance");
    w.hit("Play");
    w.click(bar + egui::vec2(100.0, 0.0));
    w.frames(20);
    w.shot("memory-second");
    w.hit("Stop");
    w.frames(3);
    assert!(sees(&w));
    w.press(Key::Z, Modifiers::COMMAND);
    w.press(Key::Z, Modifiers::COMMAND);
    assert!(steps(&w).len() < 2 || steps(&w)[1].say.is_empty());
}

#[test]
fn pictures_of_items_have_their_colours() {
    let Some(mut w) = nest("spaces_colours", [1280.0, 720.0]) else { return };
    let items = w.app.lib.items.clone().unwrap();
    let gpu = render::headless::gpu().unwrap();
    // White but for its second texture, and stone under one.
    for def in ["AP31PaintingSunflower", "BeachChairCloth"] {
        let it = items.by_def(def).unwrap();
        assert!(it.paint.is_some());
        let piece = crate::stage::build::fresh(it, glam::Vec3::ZERO, glam::Quat::IDENTITY);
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
    let Some(mut w) = nest("spaces_alone", [1280.0, 720.0]) else { return };
    let items = w.app.lib.items.clone().unwrap();
    let gpu = render::headless::gpu().unwrap();
    let picture = |w: &mut Window| {
        let piece = crate::stage::build::fresh(items.by_def("BeachChairCloth").unwrap(), glam::Vec3::ZERO, glam::Quat::IDENTITY);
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

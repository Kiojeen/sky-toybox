//! The film section as a user meets it: what it looks like, editing with the pointer, and
//! films written to files.

use super::*;
use crate::dev::{SIZES, Window};
use crate::core::Section;
use crate::stage::play::Gait;
use egui::{Modifiers, pos2};
use glam::Vec3;

fn show(w: &mut Window, t: f32) {
    let f = &mut w.app.sections.film;
    (f.at, f.loose, f.drawn) = (t, None, None);
}

/// A short film to look at: two shots of two kids with a move, an emote, a walk, a title and a
/// sound file.
fn sample_film(w: &mut Window) {
    use film::camera::{Move, Pose};
    use film::{Join, Mark, Title, TitlePlace};
    let items = &w.app.lib.anims.as_ref().unwrap().browser_items;
    let wave = items.iter().find(|i| i.display_name().to_lowercase().contains("wave")).or(items.first()).map(crate::sections::studio::emotes::clips_of).unwrap();
    let p = &mut w.app.session.project;
    let second = p.new_kid("Moth");
    let scene = p.scene_mut();
    scene.kids.push(second);
    scene.kids[1].at.offset = [9.0, 0.0, 2.0];
    let (kid, other, scene) = (scene.kids[0].id, scene.kids[1].id, scene.id);
    w.app.actions.push(Action::Go(Section::Film));
    w.frames(3);
    w.hit("New film");
    w.hit("Add this view as a shot");
    let film = &mut w.app.session.project.film;
    let near = Pose { eye: [4.0, 11.0, -26.0], target: [3.0, 8.0, 0.0], ..Pose::default() };
    film.shots[0].scene = scene;
    film.shots[0].camera.keys = Move::PushIn.keys(near, 4.0);
    film.shots[0].name = "Hello".into();
    let role = film.shots[0].role_mut(kid);
    role.acts.push(film::Act { id: 900, start: 0.8, secs: 2.2, label: "Wave".into(), clips: wave, speed: 1.0, looping: true, trim: 0.0, effects: true });
    film.duplicate_shot(0);
    film.shots[1].join = Join::Crossfade(1.0);
    film.shots[1].camera.keys = Move::OrbitLeft.keys(Pose { eye: [18.0, 14.0, -34.0], target: [4.0, 7.0, 0.0], ..Pose::default() }, 4.0);
    let mark = |t, x, z| Mark { t, pos: [x, 0.0, z], yaw_deg: None };
    film.shots[1].role_mut(other).path = vec![mark(0.5, 9.0, 2.0), mark(2.0, 6.0, -8.0), mark(3.6, -6.0, -9.0)];
    let mut t = Title::new(901, 0.5);
    (t.text, t.under) = ("Two travellers".into(), "A film made in Sky Toybox".into());
    film.titles.push(t);
    let mut t = Title::new(902, 4.2);
    (t.text, t.place, t.size, t.secs) = ("They always find each other.".into(), TitlePlace::Caption, 0.045, 2.4);
    film.titles.push(t);
    film.next_id = 903;
    w.frames(2);
}

/// Two seconds of a rising tone, so no game sound is needed.
fn tone() -> std::path::PathBuf {
    use audio::bank::{Pcm, wav};
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/film-test/tone.wav");
    let v = (0..48_000 * 5).map(|i| (i as f32 * (0.02 + i as f32 * 1e-8)).sin() * (0.2 + 0.6 * ((i / 12_000) % 2) as f32)).collect();
    wav::write(&path, &Pcm::new(48_000, 1, v), wav::WavFormat::Float32, None).unwrap();
    path
}

#[test]
fn film_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("film", size) else { return };
        w.settle();
        if tag == "m" {
            w.app.actions.push(Action::Go(Section::Film));
            w.frames(20);
            w.shot("film-empty");
        }
        sample_film(&mut w);
        let film = &mut w.app.session.project.film;
        let pick = crate::core::SoundPick { source: film::SoundSource::File(tone()), label: "tone".into(), trim: 0.0, secs: 5.0, looping: false, effects: None };
        film.place_sound(pick.clip(903, 1.0));
        film.next_id = 904;
        w.frames(3);
        w.settle();
        w.frames(30);
        w.shot(&format!("film-{tag}"));
        if tag != "m" {
            continue;
        }
        for tab in ["Look", "Film", "Emotes"] {
            w.tab(tab);
            w.settle();
            w.frames(30);
            w.shot(&format!("film-{}", tab.to_lowercase()));
        }
        show(&mut w, 3.5);
        w.tab("Details");
        w.frames(4);
        w.shot("film-crossfade");
        show(&mut w, 5.2);
        w.frames(2);
        w.hit("Moth");
        w.frames(4);
        w.shot("film-path");
        w.hit("Export film");
        w.settle();
        w.shot("film-export");
    }
}

/// Where film time `t` is on the timeline.
fn x(w: &Window, t: f32) -> f32 {
    w.app.sections.film.line.place(t)
}

#[test]
fn the_pointer_edits_the_timeline() {
    let Some(mut w) = Window::open("film-edit", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    w.frames(4);
    let y = w.find("Shots").unwrap().y;
    // The second shot goes first.
    let before: Vec<u64> = w.app.session.project.film.shots.iter().map(|s| s.id).collect();
    w.drag(pos2(x(&w, 5.5), y), pos2(x(&w, 0.5), y));
    let film = &w.app.session.project.film;
    assert_eq!(film.shots.iter().map(|s| s.id).collect::<Vec<_>>(), [before[1], before[0]]);
    // Its end pulled in by a second, and all of it one step to undo.
    let end = film.shots[0].secs;
    w.drag(pos2(x(&w, end) - 3.0, y), pos2(x(&w, end - 1.0) - 3.0, y));
    let now = w.app.session.project.film.shots[0].secs;
    assert!((now - 3.0).abs() < 0.12, "{now}");
    w.press(egui::Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.session.project.film.shots[0].secs, 4.0);
    w.press(egui::Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.session.project.film.shots[0].id, before[0]);
    // A title moves and is pulled to the start of the film.
    let ty = w.find("Titles").unwrap().y;
    w.drag(pos2(x(&w, 2.0), ty), pos2(x(&w, 1.55), ty));
    let t = w.app.session.project.film.titles[0].start;
    assert_eq!(t, 0.0);
    assert_eq!(w.app.sections.film.sel, Sel::Shot, "a drag selects what it moves");
}

/// Writes the sample film and gives back the file.
fn written(w: &mut Window, name: &str) -> std::path::PathBuf {
    let file = tone().with_file_name(name);
    let _ = std::fs::remove_file(&file);
    w.app.sections.film.export.target = Some(file.clone());
    w.frames(2);
    let start = std::time::Instant::now();
    while w.app.sections.film.export.is_running() {
        w.frame();
        assert!(start.elapsed().as_secs() < 240, "the export hangs");
    }
    eprintln!("{name}: {:.1} s", start.elapsed().as_secs_f32());
    w.frames(2);
    file
}

#[test]
fn films_are_written_the_same_twice() {
    let Some(mut w) = Window::open("film-export", SIZES[0].1) else { return };
    w.settle();
    sample_film(&mut w);
    w.app.prefs.film = serde_json::from_str(r#"{"short": 480, "quality": "Draft"}"#).unwrap();
    let film = &mut w.app.session.project.film;
    let pick = crate::core::SoundPick { source: film::SoundSource::File(tone()), label: "tone".into(), trim: 0.0, secs: 5.0, looping: false, effects: None };
    film.place_sound(pick.clip(903, 1.0));
    film.next_id = 904;
    let a = std::fs::read(written(&mut w, "a.mp4")).unwrap();
    let b = std::fs::read(written(&mut w, "b.mp4")).unwrap();
    assert!(a.len() > 50_000, "{}", a.len());
    assert!(a == b, "the same film gives the same file");
}

#[test]
fn a_quick_choice_sets_the_shape_and_the_format() {
    let Some(mut w) = Window::open("film-quick", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    w.hit("Export film");
    w.settle();
    w.hit("Phone");
    w.frames(3);
    assert_eq!(w.app.session.project.film.aspect, film::Aspect::Portrait);
    assert_eq!((w.app.prefs.film.short, w.app.prefs.film.format), (1080, film::encode::VideoFormat::Mp4H264));
    w.hit("Animation");
    w.frames(3);
    assert_eq!(w.app.session.project.film.aspect, film::Aspect::Wide);
    assert_eq!((w.app.prefs.film.short, w.app.prefs.film.format), (480, film::encode::VideoFormat::Gif));
}

#[test]
fn deleting_a_shot_keeps_titles_and_sound_with_their_picture() {
    let Some(mut w) = Window::open("film-delete", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    // Two shots of four seconds; the second title starts in the second one, at 4.2 s.
    let before = w.app.session.project.film.titles.iter().map(|t| t.start).collect::<Vec<_>>();
    show(&mut w, 0.5);
    w.frames(2);
    w.press(egui::Key::Delete, Modifiers::NONE);
    w.frames(2);
    let film = &w.app.session.project.film;
    assert_eq!(film.shots.len(), 1);
    assert!(film.titles[1].start < before[1], "{:?} {:?}", before, film.titles.iter().map(|t| t.start).collect::<Vec<_>>());
}

/// Random clicks, drags and keys on a film, as an impatient user might. Nothing may panic, clash
/// or leave the film in a state that cannot be shown.
#[test]
fn an_impatient_user_cannot_break_the_film() {
    use egui::Key;
    let Some(mut w) = Window::open("film-random", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    w.frames(4);
    let mut n = 12345u64;
    let mut seen = std::collections::BTreeSet::new();
    let mut die = |most: u64| {
        n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (n >> 33) % most
    };
    // The timeline and the transport above it, and the picture.
    let (left, top, right, bottom) = (370.0, 120.0, 1280.0, 890.0);
    let keys = [Key::K, Key::C, Key::Delete, Key::Space, Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End, Key::Escape];
    for step in 0..220 {
        let mut p = || pos2(left + die((right - left) as u64) as f32, top + die((bottom - top) as u64) as f32);
        let (a, b) = (p(), p());
        match die(10) {
            0..=3 => w.drag(a, b),
            4..=5 => w.click(a),
            6..=7 => w.press(keys[die(keys.len() as u64) as usize], Modifiers::NONE),
            8 => w.press(Key::D, Modifiers::COMMAND),
            _ => w.press(if die(3) == 0 { Key::Y } else { Key::Z }, Modifiers::COMMAND),
        }
        // A drag or click may have opened something over the timeline.
        w.press(Key::Escape, Modifiers::NONE);
        if w.app.section != Section::Film {
            w.app.actions.push(Action::Go(Section::Film));
            w.frames(3);
        }
        let film = &w.app.session.project.film;
        seen.insert((film.shots.len(), film.titles.len(), film.sounds.iter().map(|t| t.clips.len()).sum::<usize>(), (film.secs() * 10.0) as i64));
        assert!(film.secs().is_finite() && film.shots.iter().all(|s| s.secs >= film::MIN_SHOT - 1e-4), "step {step}: {:?}", film.shots.iter().map(|s| s.secs).collect::<Vec<_>>());
        assert!(film.sounds.iter().flat_map(|t| &t.clips).all(|c| c.secs > 0.0 && c.start >= -1e-4), "step {step}: a sound went before the start");
        assert!(film.titles.iter().all(|t| t.secs > 0.0 && t.start >= -1e-4), "step {step}: a title went before the start");
    }
    assert!(seen.len() > 10, "the clicks and keys hardly changed the film: {seen:?}");
}

/// Resting on a shot brings up its hint. The hint and the shot's edges once had one name between
/// them, as `false` and the number 0 are the same to egui, and the app stopped.
#[test]
fn resting_on_a_shot_shows_its_hint() {
    let Some(mut w) = Window::open("film-hint", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    w.frames(4);
    let lane = w.find("Shots").unwrap().y;
    let (a, b) = (x(&w, 0.0), x(&w, 1.5));
    for at in [b, a + 2.0, b] {
        w.point([at, lane]);
        w.wait(60);
    }
    assert!(w.find("Drag to reorder, drag its ends to trim").is_some(), "the hint never came");
}

#[test]
fn copy_and_paste_carry_things_between_shots() {
    use egui::Key;
    let Some(mut w) = Window::open("film-paste", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    w.frames(4);
    let kid = w.app.session.project.scene().kids[0].id;
    // A whole shot goes in after the one under the playhead, with a cut for its join.
    show(&mut w, 0.5);
    w.frames(2);
    w.press(Key::C, Modifiers::COMMAND);
    assert!(matches!(w.app.sections.film.copied, Some(film::edit::Copied::Shot(_))));
    show(&mut w, 5.0);
    w.frames(2);
    w.press(Key::V, Modifiers::COMMAND);
    let film = &w.app.session.project.film;
    assert_eq!(film.shots.len(), 3);
    assert_eq!((film.shots[2].name.as_str(), film.shots[2].join), ("Shot 2", film::Join::Cut));
    assert!(w.app.sections.film.at >= film.starts()[2] - 1e-3, "the playhead went to the new shot");
    // A title starts where the playhead is.
    w.app.sections.film.sel = Sel::Title(901);
    w.press(Key::C, Modifiers::COMMAND);
    show(&mut w, 6.0);
    w.press(Key::V, Modifiers::COMMAND);
    let film = &w.app.session.project.film;
    assert_eq!(film.titles.len(), 3);
    assert!(film.titles.iter().any(|t| t.text == "Two travellers" && (t.start - 6.0).abs() < 1e-3));
    // An emote goes into the shot under the playhead, for the kid it was copied from.
    w.app.sections.film.sel = Sel::Act { shot: film.shots[0].id, kid, id: 900 };
    w.press(Key::C, Modifiers::COMMAND);
    show(&mut w, 4.5);
    w.press(Key::V, Modifiers::COMMAND);
    let film = &w.app.session.project.film;
    let second = film.shots[1].role(kid).map_or(0, |r| r.acts.len());
    // The shot had an emote of its own already.
    assert_eq!(second, 2, "{:?}", film.shots[1].roles);
    // What the other kid does in the second shot goes to the third.
    let other = w.app.session.project.scene().kids[1].id;
    w.app.sections.film.sel = Sel::Kid(other);
    show(&mut w, 4.5);
    w.press(Key::C, Modifiers::COMMAND);
    show(&mut w, 11.0);
    w.press(Key::V, Modifiers::COMMAND);
    let film = &w.app.session.project.film;
    assert_eq!(film.shots[2].role(other).map(|r| r.path.len()), Some(3), "its walk came along");
    // The camera of the first shot, onto the second.
    w.app.sections.film.sel = Sel::Key(film.shots[0].id, 0);
    show(&mut w, 0.5);
    w.press(Key::C, Modifiers::COMMAND);
    show(&mut w, 4.5);
    w.press(Key::V, Modifiers::COMMAND);
    let film = &w.app.session.project.film;
    assert_eq!(film.shots[1].camera.keys, film.shots[0].camera.keys);
    // Cut takes it out, and one step of undo brings it back.
    w.app.sections.film.sel = Sel::Title(901);
    w.press(Key::X, Modifiers::COMMAND);
    assert_eq!(w.app.session.project.film.titles.len(), 2);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.app.session.project.film.titles.len(), 3);
}

#[test]
fn titles_have_styles_and_tracks_give_way() {
    let Some(mut w) = Window::open("film-styles", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    let pick = crate::core::SoundPick { source: film::SoundSource::File(tone()), label: "tone".into(), trim: 0.0, secs: 3.0, looping: false, effects: None };
    let film = &mut w.app.session.project.film;
    film.place_sound(pick.clip(903, 0.0));
    film.place_sound(pick.clip(904, 1.0));
    film.next_id = 905;
    w.frames(4);
    w.tab("Details");
    w.app.sections.film.sel = Sel::Title(901);
    show(&mut w, 1.0);
    w.frames(6);
    w.shot("film-title-details");
    assert!(w.find("Shadow").is_some(), "a title has a style to pick, and it starts with a shadow");
    // The same title in each style is drawn, and each is different.
    let ctx = w.ctx.clone();
    let mut seen = Vec::new();
    for style in film::TitleStyle::ALL {
        let mut f = film::Film { titles: vec![film::Title { style, ..film::Title::new(1, 0.0) }], ..film::Film::default() };
        f.titles[0].color = [0.9, 0.7, 0.3];
        let px = titles::burn(&ctx, &f, 1.0, 640, 360, vec![90u8; 640 * 360 * 4]);
        assert!(px != vec![90u8; 640 * 360 * 4], "{style:?} draws something");
        assert!(!seen.contains(&px), "{style:?} looks like another style");
        seen.push(px);
    }
    // Two tracks: the second one can be told to give way, and says how far.
    w.tab("Film");
    w.frames(4);
    w.app.session.project.film.sounds[0].duck = 0.6;
    w.frames(3);
    w.shot("film-ducking");
    let film = &w.app.session.project.film;
    assert_eq!(film.dips(0).len(), 1);
    assert!(film.dips(1).is_empty());
}

#[test]
fn an_export_can_be_looked_at_before_it_is_written() {
    let Some(mut w) = Window::open("film-preview", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    show(&mut w, 1.0);
    w.hit("Export film");
    w.settle();
    assert!(w.app.sections.film.export.preview.is_none());
    w.hit("Preview this frame");
    w.settle();
    w.frames(4);
    assert!(w.app.sections.film.export.preview.is_some(), "the frame was drawn");
    assert!(w.find("Preview this frame").is_none(), "the button gives way to the picture");
    w.shot("film-export-preview");
    // Another size is another picture.
    w.hit("Phone");
    w.frames(3);
    assert!(w.find("Preview this frame").is_some());
}

/// The level the place tests film in.
const FIELDS: &str = "Prairie_ButterflyFields";

#[test]
fn a_shot_goes_to_another_map_and_the_others_stay() {
    let Some(mut w) = Window::open("film-place", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    let Some(title) = w.app.lib.level(FIELDS).map(|l| l.title.clone()) else { return };
    let before = w.app.session.project.clone();
    let studio = before.film.shots[1].scene;
    show(&mut w, 5.2);
    w.tab("Details");
    w.frames(4);
    // The place of the second shot, from the list in Details.
    open_place(&mut w);
    w.text(&title[..6]);
    w.frames(4);
    w.shot("film-place-menu");
    w.hit(&title);
    w.frames(4);
    let p = &w.app.session.project;
    let (first, second) = (&p.film.shots[0], &p.film.shots[1]);
    assert_eq!(first, &before.film.shots[0], "the other shot is left alone");
    assert_ne!(second.scene, studio);
    let there = p.scene_by_id(second.scene).unwrap();
    assert_eq!(there.level.as_ref().map(|l| l.id.as_str()), Some(FIELDS));
    assert_eq!(there.name, title);
    let old = before.scene_by_id(studio).unwrap();
    let names = |s: &crate::core::Scene| s.kids.iter().map(|k| (k.name.clone(), k.outfit.clone())).collect::<Vec<_>>();
    assert_eq!(names(there), names(old), "the same kids, dressed the same");
    assert!(second.roles.iter().all(|r| there.kid(r.kid).is_some() && r.path.is_empty()), "parts go to the kids there; paths stay behind");
    assert!(second.roles.iter().any(|r| !r.acts.is_empty() || r.hidden) || before.film.shots[1].roles.iter().all(|r| r.acts.is_empty()));
    assert_eq!(p.scenes.len(), before.scenes.len() + 1);
    assert_eq!(p.open, there.id, "the shot's scene is open");
    // The level loads, the kids go to its start and the camera with them.
    let deadline = std::time::Instant::now();
    while w.app.session.project.scene_by_id(second_scene(&w)).and_then(|s| s.level.as_ref()).is_some_and(|l| l.origin.is_none()) {
        assert!(deadline.elapsed().as_secs() < 120, "the level does not load");
        w.frames(2);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    w.settle();
    w.frames(30);
    w.shot("film-place");
    let p = &w.app.session.project;
    let (shot, scene) = (&p.film.shots[1], p.scene_by_id(second_scene(&w)).unwrap());
    let kid = Vec3::from(scene.active_kid().unwrap().at.offset);
    let aim = crate::stage::film::aim(shot, scene, 0.0);
    assert!(Vec3::from(aim.target).distance(kid) < 12.0, "the camera looks at the kids where the level put them");

    // The first shot to the same map: the scene there is used again.
    show(&mut w, 1.0);
    w.frames(4);
    open_place(&mut w);
    w.text(&title[..6]);
    w.frames(4);
    w.hit(&title);
    w.frames(4);
    let p = &w.app.session.project;
    assert_eq!(p.film.shots[0].scene, p.film.shots[1].scene);
    assert_eq!(p.scenes.len(), before.scenes.len() + 1);
    // Undo puts it back where it was, and again the second one.
    w.press(egui::Key::Z, Modifiers::COMMAND);
    w.press(egui::Key::Z, Modifiers::COMMAND);
    let p = &w.app.session.project;
    assert_eq!(p.film, before.film);
    assert_eq!(p.scenes.len(), before.scenes.len());
}

/// Opens the list of places beside "Place" in Details.
fn open_place(w: &mut Window) {
    w.hit("Place");
    w.frames(4);
}

fn second_scene(w: &Window) -> u64 {
    w.app.session.project.film.shots[1].scene
}

#[test]
fn a_new_shot_can_start_in_another_map_and_the_top_bar_goes_there() {
    let Some(mut w) = Window::open("film-new-place", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    let Some(title) = w.app.lib.level(FIELDS).map(|l| l.title.clone()) else { return };
    show(&mut w, 1.0);
    w.frames(4);
    w.hit("A new shot in another place, with the same kids");
    w.frames(4);
    w.text(&title[..6]);
    w.frames(4);
    w.shot("film-new-shot-place");
    w.hit(&title);
    w.frames(4);
    let p = &w.app.session.project;
    assert_eq!(p.film.shots.len(), 3);
    let new = &p.film.shots[1];
    assert_eq!(p.scene_by_id(new.scene).and_then(|s| s.level.as_ref()).map(|l| l.id.as_str()), Some(FIELDS));
    assert_eq!(w.app.sections.film.now(&p.film).map(|n| n.0), Some(1), "the playhead is on the new shot");
    let (studio, fields) = (p.film.shots[0].scene, new.scene);
    // Opening the studio scene from the top bar goes to the first shot filmed there.
    w.app.actions.push(Action::OpenScene(studio));
    w.frames(4);
    let p = &w.app.session.project;
    assert_eq!(w.app.sections.film.now(&p.film).map(|n| n.0), Some(0));
    assert_eq!(p.open, studio);
    w.app.actions.push(Action::OpenScene(fields));
    w.frames(4);
    assert_eq!(w.app.sections.film.now(&w.app.session.project.film).map(|n| n.0), Some(1));
}

/// The way most people try first: choosing another map in World while the film is open.
#[test]
fn a_map_chosen_in_world_leaves_the_shots_where_they_were() {
    let Some(mut w) = Window::open("film-world-map", SIZES[1].1) else { return };
    w.settle();
    sample_film(&mut w);
    if w.app.lib.level(FIELDS).is_none() {
        return;
    }
    let before = w.app.session.project.clone();
    let studio = before.film.shots[0].scene;
    w.app.actions.push(Action::Go(Section::World));
    w.frames(4);
    w.app.actions.push(Action::UseLevel(FIELDS.into()));
    w.frames(4);
    let p = &w.app.session.project;
    assert_eq!(p.film, before.film, "the shots keep their scene");
    assert_eq!(p.scene_by_id(studio).unwrap().level, None, "and their scene keeps its map");
    let fields = p.open;
    assert_ne!(fields, studio, "the map opens as a scene of its own");
    assert_eq!(p.scene().level.as_ref().map(|l| l.id.as_str()), Some(FIELDS));
    let said = w.app.notes.message.as_ref().map_or(String::new(), |m| m.text.clone());
    assert!(said.contains("keeps its map"), "{said}");
    w.shot("film-world-map");

    // Back in Film, the new scene is offered over the picture.
    w.app.actions.push(Action::Go(Section::Film));
    w.frames(6);
    assert_eq!(w.app.sections.film.unfilmed, Some(fields));
    assert_eq!(w.app.session.project.open, studio, "the film still shows its own shot");
    w.shot("film-unfilmed");
    w.hit("Add a shot there");
    w.frames(4);
    let p = &w.app.session.project;
    assert_eq!(p.film.shots.len(), before.film.shots.len() + 1);
    let n = w.app.sections.film.now(&p.film).map(|n| n.0).unwrap();
    assert_eq!(p.film.shots[n].scene, fields, "the new shot is filmed there");
    assert!(p.film.shots.iter().filter(|s| s.id != p.film.shots[n].id).all(|s| s.scene == studio));
    assert_eq!(w.app.sections.film.unfilmed, None);
    // The map of a scene with no shot changes as before.
    w.app.actions.push(Action::NewScene);
    w.frames(2);
    let fresh = w.app.session.project.open;
    w.app.actions.push(Action::UseLevel(FIELDS.into()));
    w.frames(2);
    let p = &w.app.session.project;
    assert_eq!(p.open, fresh);
    assert_eq!(p.scene().level.as_ref().map(|l| l.id.as_str()), Some(FIELDS));
}

/// A kid that walks across the studio in the first shot, with the camera following it.
fn walker(w: &mut Window) -> u64 {
    sample_film(w);
    let p = &mut w.app.session.project;
    let kid = p.scene().kids[0].id;
    let mark = |t, x, z| film::Mark { t, pos: [x, 0.0, z], yaw_deg: None };
    let shot = &mut p.film.shots[0];
    shot.secs = 4.0;
    let role = shot.role_mut(kid);
    role.acts.clear();
    role.path = vec![mark(0.0, 0.0, 0.0), mark(2.0, 0.0, -32.0), mark(3.5, 24.0, -40.0)];
    kid
}

#[test]
fn a_following_camera_keeps_the_walker_in_the_middle() {
    let Some(mut w) = Window::open("film-follow", SIZES[1].1) else { return };
    w.settle();
    let kid = walker(&mut w);
    show(&mut w, 0.0);
    w.tab("Details");
    w.frames(4);
    w.app.session.project.film.shots[0].camera.follow = Some(kid);
    w.frames(4);
    let name = w.app.session.project.find_kid(kid).unwrap().name.clone();
    w.hit(&format!("Start behind {name}"));
    w.frames(4);
    let p = &w.app.session.project;
    let (shot, scene) = (&p.film.shots[0], p.scene());
    assert!(shot.camera.turns_with && shot.camera.keys.len() == 1);
    for t in [0.0, 1.0, 2.0, 3.0, 3.9] {
        let pose = crate::stage::film::aim(shot, scene, t);
        let at = Vec3::from(crate::stage::film::place_of(shot.role(kid), scene.kid(kid).unwrap(), t).offset) + Vec3::Y * 7.0;
        let (eye, ahead) = (Vec3::from(pose.eye), (Vec3::from(pose.target) - Vec3::from(pose.eye)).normalize());
        let off = ahead.angle_between((at - eye).normalize()).to_degrees();
        // A 35 mm lens sees about 27 degrees either side of the middle across, 16 up and down.
        assert!(off < 8.0, "at {t} s the kid is {off} degrees off the middle");
    }
    show(&mut w, 2.4);
    w.frames(30);
    w.shot("film-follow");
    // Following changes and undoes as one step.
    w.press(egui::Key::Z, Modifiers::COMMAND);
    assert!(!w.app.session.project.film.shots[0].camera.turns_with);
}

#[test]
fn the_pace_of_a_walk_sets_how_long_it_takes() {
    let Some(mut w) = Window::open("film-pace", SIZES[1].1) else { return };
    w.settle();
    let kid = walker(&mut w);
    show(&mut w, 1.0);
    w.app.sections.film.sel = Sel::Kid(kid);
    w.tab("Details");
    w.frames(4);
    let long = |w: &Window| {
        let r = w.app.session.project.film.shots[0].role(kid).unwrap().clone();
        (r.path.last().unwrap().t - r.path[0].t, r.pace_now().unwrap())
    };
    let length = 32.0 + (24.0f32 * 24.0 + 8.0 * 8.0).sqrt();
    for (way, pace, gait) in [("Run", RUN_PACE, Gait::Run), ("Stroll", PACES[0].1, Gait::Walk), ("Jog", PACES[2].1, Gait::Jog)] {
        w.hit(way);
        w.frames(3);
        let (secs, now) = long(&w);
        assert!((now - pace).abs() < 1e-3, "{way}: {now}");
        assert!((secs - length / pace).abs() < 1e-3, "{way} takes {secs} s");
        assert_eq!(Gait::for_speed(now), gait);
        assert!(w.app.session.project.film.shots[0].secs >= secs, "the shot waits for the kid");
    }
    w.shot("film-pace");
    // A path still to be walked takes the pace too.
    let role = w.app.session.project.film.shots[0].role_mut(kid);
    role.path.clear();
    w.frames(3);
    w.hit("Run");
    w.frames(3);
    assert_eq!(w.app.session.project.film.shots[0].role(kid).unwrap().pace, Some(RUN_PACE));
}

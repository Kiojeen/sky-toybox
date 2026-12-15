//! The film section as a user meets it: what it looks like, editing with the pointer, and
//! films written to files.

use super::*;
use crate::dev::{SIZES, Window};
use crate::core::Section;
use egui::{Modifiers, pos2};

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
    let wave = items.iter().find(|i| i.display_name().to_lowercase().contains("wave")).or(items.first()).map(|i| crate::sections::studio::emotes::clips_of(i)).unwrap();
    let p = &mut w.app.session.project;
    let second = p.new_kid("Moth");
    let scene = p.scene_mut();
    scene.kids.push(second);
    scene.kids[1].at.offset = [9.0, 0.0, 2.0];
    let (kid, other, scene) = (scene.kids[0].id, scene.kids[1].id, scene.id);
    w.app.actions.push(Action::Go(Section::Film));
    w.frames(3);
    w.hit("Add this view as a shot");
    let film = &mut w.app.session.project.film;
    let near = Pose { eye: [4.0, 11.0, -26.0], target: [3.0, 8.0, 0.0], ..Pose::default() };
    film.shots[0].scene = scene;
    film.shots[0].camera.keys = Move::PushIn.keys(near, 4.0);
    film.shots[0].name = "Hello".into();
    let role = film.shots[0].role_mut(kid);
    role.acts.push(film::Act { id: 900, start: 0.8, secs: 2.2, label: "Wave".into(), clips: wave, speed: 1.0, looping: true, trim: 0.0 });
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

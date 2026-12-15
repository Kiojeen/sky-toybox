//! The section as a user sees it, with the game's own recordings and no sound output.

use super::*;
use crate::core::Section;
use crate::dev::{SIZES, Window};
use egui::{Pos2, pos2};
use files::Format;
use music::midi::{Connection, Keyboard, Port, Ports, Sink, Wanted};
use music::sheet::{Grid, Place};
use music::{BEAT, Layer, Note};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The section with its instruments read and nothing in the user's folder.
fn open(name: &str, size: [f32; 2]) -> Option<Window> {
    let mut w = Window::open(name, size)?;
    let _ = std::fs::remove_dir_all(shelf::folder());
    w.app.prefs.music.last = None;
    w.app.actions.push(Action::Go(Section::Music));
    w.settle();
    ready(&mut w);
    Some(w)
}

fn room(w: &mut Window) -> &mut Room {
    &mut w.app.sections.music.room
}

/// Waits for the instruments and the recordings that the open sheet needs.
fn ready(w: &mut Window) {
    until(w, "the instruments are not read", |w| {
        let r = room(w);
        let sheet = Arc::clone(r.desk.sheet());
        r.stand.all.is_some() && r.wait.is_none() && sheet.layers.iter().all(|l| !r.stand.is_loading(&l.instrument))
    });
    w.frames(3);
}

fn until(w: &mut Window, why: &str, done: impl Fn(&mut Window) -> bool) {
    let start = Instant::now();
    loop {
        w.frame();
        if done(w) {
            return;
        }
        assert!(start.elapsed().as_secs() < 60, "{why}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Runs frames for a while, as the sheet plays in real time.
fn run(w: &mut Window, secs: f32) {
    let start = Instant::now();
    while start.elapsed().as_secs_f32() < secs {
        w.frame();
        std::thread::sleep(Duration::from_millis(6));
    }
}

fn put(w: &mut Window, notes: &[(u32, u8, u32)]) {
    room(w).desk.edit("test", |s| {
        for (at, key, len) in notes {
            s.put(0, Note::new(*at, *key, *len));
        }
    });
}

fn starter(w: &mut Window, n: usize) {
    let r = room(w);
    let tune = r.starters[n].clone();
    r.desk.open(tune, Home::New);
    r.roll.fit();
    ready(w);
}

#[test]
fn looks() {
    for (tag, size) in SIZES {
        let Some(mut w) = open("music", size) else { return };
        w.pictures();
        w.shot(&format!("music-empty-{tag}"));
        starter(&mut w, 2);
        w.pictures();
        w.shot(&format!("music-{tag}"));
        w.hit("Play");
        run(&mut w, 3.2);
        w.shot(&format!("music-playing-{tag}"));
        assert!(room(&mut w).stand.position() > f64::from(BEAT));
        w.press(Key::Space, Modifiers::NONE);
        assert!(!room(&mut w).stand.is_playing());
    }
}

/// Windows as a tiling desktop makes them.
#[test]
fn narrow_windows() {
    for size in [[960.0, 527.0], [760.0, 1054.0], [640.0, 1054.0], [480.0, 527.0]] {
        let Some(mut w) = open("music-narrow", size) else { return };
        starter(&mut w, 2);
        w.pictures();
        w.shot(&format!("music-tile-{}x{}", size[0], size[1]));
        assert_eq!(room(&mut w).pad.rects.len(), 15);
    }
}

#[test]
fn every_panel() {
    let Some(mut w) = open("music-panels", SIZES[1].1) else { return };
    starter(&mut w, 1);
    for tab in ["Export", "Practice", "MIDI", "Sheet", "Record"] {
        w.tab(tab);
        w.frames(4);
        w.shot(&format!("music-panel-{}", tab.to_lowercase()));
    }
    w.hit("Pages");
    w.frames(6);
    w.shot("music-pages");
    room(&mut w).choose_for_test("Percussion");
    w.hit("Pad");
    ready(&mut w);
    w.shot("music-drums");
}

#[test]
fn keys_are_played_with_the_mouse_and_the_computers_keys() {
    let Some(mut w) = open("music-keys", SIZES[0].1) else { return };
    let at: Vec<Pos2> = room(&mut w).pad.rects.iter().map(Rect::center).collect();
    assert_eq!(at.len(), 15);
    w.click(at[3]);
    assert_eq!(room(&mut w).pad.last, Some(3));
    w.press(Key::Semicolon, Modifiers::NONE);
    assert_eq!(room(&mut w).pad.last, Some(9), "the last key of the middle row");
    assert!(!room(&mut w).is_held(9), "let go again");
    // In a field the same letters are text.
    let field = room(&mut w).roll.area.min;
    w.click(pos2(170.0, 88.0));
    w.press(Key::Y, Modifiers::NONE);
    assert_eq!(room(&mut w).pad.last, Some(9));
    w.click(field + vec2(30.0, 30.0));
    // Drums have eight keys, so the others do nothing.
    room(&mut w).choose_for_test("Percussion");
    ready(&mut w);
    assert_eq!(room(&mut w).pad.rects.len(), 8);
    w.press(Key::N, Modifiers::NONE);
    assert_eq!(room(&mut w).pad.last, Some(9));
    w.press(Key::H, Modifiers::NONE);
    assert_eq!(room(&mut w).pad.last, Some(4));
}

#[test]
fn notes_are_drawn_moved_stretched_and_erased() {
    let Some(mut w) = open("music-edit", SIZES[1].1) else { return };
    room(&mut w).choose_for_test("Cello");
    ready(&mut w);
    w.app.prefs.music.grid = Grid::Half;
    let spot = |w: &mut Window, beat: f64, key: u8| {
        let r = &room(w).roll;
        let n = Note::new(0, key, 1);
        pos2(r.x(beat * f64::from(BEAT)), r.place(&n, 15, true).center().y)
    };
    let notes = |w: &mut Window| room(w).desk.now().notes.iter().map(|n| (n.start, n.key, n.len)).collect::<Vec<_>>();
    w.press(Key::B, Modifiers::NONE);
    let at = spot(&mut w, 1.1, 5);
    w.click(at);
    assert_eq!(notes(&mut w), [(960, 5, 480)]);
    // Drawn with a length.
    let (a, b) = (spot(&mut w, 3.1, 8), spot(&mut w, 4.4, 8));
    w.drag(a, b);
    assert_eq!(notes(&mut w), [(960, 5, 480), (2_880, 8, 1_440)]);
    // Back to selecting; the last note moves by a beat and two keys.
    w.press(Key::V, Modifiers::NONE);
    let (a, b) = (spot(&mut w, 3.4, 8), spot(&mut w, 4.4, 10));
    w.drag(a, b);
    assert_eq!(notes(&mut w), [(960, 5, 480), (3_840, 10, 1_440)]);
    // Its end is a handle.
    let (a, b) = (spot(&mut w, 5.48, 10), spot(&mut w, 5.98, 10));
    w.drag(a, b);
    assert_eq!(notes(&mut w)[1], (3_840, 10, 1_920));
    // A frame around both, then the arrow keys.
    let (a, b) = (spot(&mut w, 0.2, 13), spot(&mut w, 7.0, 2));
    w.drag(a, b);
    assert_eq!(room(&mut w).desk.picked.len(), 2);
    w.press(Key::ArrowRight, Modifiers::NONE);
    w.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(notes(&mut w), [(1_440, 4, 480), (4_320, 9, 1_920)]);
    w.shot("music-edit");
    w.press(Key::D, Modifiers::COMMAND);
    assert_eq!(notes(&mut w).len(), 4);
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(notes(&mut w).len(), 2, "Ctrl+Z is the sheet's while Music is shown");
    w.press(Key::E, Modifiers::NONE);
    let (a, b) = (spot(&mut w, 1.6, 4), spot(&mut w, 1.7, 4));
    w.drag(a, b);
    assert_eq!(notes(&mut w), [(4_320, 9, 1_920)]);
    w.press(Key::V, Modifiers::NONE);
    let at = spot(&mut w, 5.0, 9);
    w.click(at);
    w.press(Key::Delete, Modifiers::NONE);
    assert!(notes(&mut w).is_empty());
    while room(&mut w).desk.steps()[0].is_some_and(|s| s != "instrument") {
        w.press(Key::Z, Modifiers::COMMAND);
    }
    assert!(notes(&mut w).is_empty());
    for _ in 0..3 {
        w.press(Key::Y, Modifiers::COMMAND);
    }
    assert_eq!(notes(&mut w), [(960, 5, 480), (3_840, 10, 1_440)]);
}

#[test]
fn a_part_of_the_ruler_goes_round_and_a_click_goes_there() {
    let Some(mut w) = open("music-ruler", SIZES[1].1) else { return };
    put(&mut w, &[(0, 0, 480), (15 * BEAT, 1, 480)]);
    w.frames(2);
    let r = &room(&mut w).roll;
    let at = |beat: u32| pos2(r.x(f64::from(beat * BEAT)), r.area.top() - 8.0);
    let (a, b, c) = (at(4), at(8), at(10));
    w.drag(a, b);
    assert_eq!((room(&mut w).stand.round, room(&mut w).stand.looping), (Some((4 * BEAT, 8 * BEAT)), true));
    w.click(c);
    assert_eq!(room(&mut w).stand.position(), f64::from(10 * BEAT));
    // Its end can be pulled.
    w.drag(b, c);
    assert_eq!(room(&mut w).stand.round, Some((4 * BEAT, 10 * BEAT)));
    w.press(Key::G, Modifiers::NONE);
    assert!(!room(&mut w).stand.looping);
}

#[test]
fn what_is_played_is_recorded_and_can_be_thrown_away() {
    let Some(mut w) = open("music-record", SIZES[1].1) else { return };
    w.app.prefs.music.count_in = 1;
    room(&mut w).desk.edit("tempo", |s| s.bpm = 240.0);
    w.frames(2);
    w.press(Key::R, Modifiers::NONE);
    assert!(room(&mut w).stand.is_recording() && room(&mut w).stand.position() < 0.0);
    run(&mut w, 0.3);
    w.shot("music-count-in");
    until(&mut w, "the count-in does not end", |w| room(w).stand.position() > 400.0);
    for k in [Key::Y, Key::U, Key::I] {
        w.press(k, Modifiers::NONE);
        run(&mut w, 0.2);
    }
    w.shot("music-recording");
    w.press(Key::R, Modifiers::NONE);
    let r = room(&mut w);
    assert!(!r.stand.is_playing());
    let notes: Vec<Note> = r.desk.now().notes.clone();
    assert_eq!(notes.iter().map(|n| n.key).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(notes.windows(2).all(|p| (400..1_800).contains(&(p[1].start - p[0].start))), "{notes:?}");
    assert_eq!(r.desk.picked.len(), 3, "what was recorded is selected");
    w.press(Key::Q, Modifiers::NONE);
    let step = w.app.prefs.music.grid.ticks(4 * BEAT);
    assert!(room(&mut w).desk.now().notes.iter().all(|n| n.start % step == 0));
    w.press(Key::Escape, Modifiers::NONE);
    w.app.prefs.music.count_in = 0;
    w.press(Key::R, Modifiers::NONE);
    w.press(Key::P, Modifiers::NONE);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!room(&mut w).stand.is_playing() && room(&mut w).desk.sheet().count() == 3);
    // It has a file of its own by now.
    until(&mut w, "the sheet is not kept", |w| matches!(room(w).desk.home, Home::Own(_)));
    let Home::Own(p) = room(&mut w).desk.home.clone() else { unreachable!() };
    until(&mut w, "the last change is not kept", |w| !room(w).desk.is_changed());
    assert_eq!(shelf::read_own(&p).unwrap(), **room(&mut w).desk.sheet());
}

#[test]
fn practising_waits_for_the_right_keys() {
    let Some(mut w) = open("music-practice", SIZES[1].1) else { return };
    put(&mut w, &[(0, 2, 480), (BEAT, 7, 480), (BEAT, 9, 480), (2 * BEAT, 4, 480)]);
    w.tab("Practice");
    w.hit("You, and it waits");
    w.press(Key::Space, Modifiers::NONE);
    run(&mut w, 0.2);
    let key = |k: usize| pad::computer_keys(Pad::Fifteen)[k];
    let at = room(&mut w).stand.position();
    assert!(at < 10.0, "it went on without the first note: {at}");
    w.press(key(3), Modifiers::NONE);
    w.press(key(2), Modifiers::NONE);
    run(&mut w, 0.9);
    let at = room(&mut w).stand.position();
    assert!((at - f64::from(BEAT)).abs() < 10.0, "{at}");
    w.press(key(7), Modifiers::NONE);
    run(&mut w, 0.1);
    w.shot("music-practising");
    w.press(key(9), Modifiers::NONE);
    run(&mut w, 0.2);
    w.press(key(4), Modifiers::NONE);
    until(&mut w, "the lesson does not end", |w| !room(w).stand.is_playing());
    let s = *room(&mut w).stand.last.as_ref().unwrap().score();
    assert_eq!((s.hit, s.missed, s.extra), (4, 0, 1));
    w.frames(2);
    w.shot("music-practised");
}

#[test]
fn sheets_go_out_and_come_back_in() {
    let Some(mut w) = open("music-files", SIZES[1].1) else { return };
    starter(&mut w, 1);
    let before = (**room(&mut w).desk.sheet()).clone();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/music");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in Format::ALL {
        // Note text has no place for a name: it is the file's.
        let path = dir.join(format!("{f:?}")).join(format!("{}.{}", before.name, f.filter().1[0]));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let ctx = w.ctx.clone();
        room(&mut w).desk.open(before.clone(), Home::New);
        ready(&mut w);
        w.app.with_cx(&ctx, 0.0, |cx, _, s, _| s.music.room.save(cx, f, path.clone()));
        until(&mut w, "nothing is written", |w| !room(w).files.is_busy());
        assert!(path.exists(), "{f:?}: {:?}", w.app.notes.message.as_ref().map(|m| &m.text));
        if matches!(f, Format::Picture | Format::Sound) {
            continue;
        }
        w.app.with_cx(&ctx, 0.0, |cx, _, s, _| s.music.room.import(cx, vec![path]));
        w.settle();
        if f == Format::Midi {
            assert!(room(&mut w).files.is_asking());
            w.shot("music-midi-file");
            w.hit("Make the sheet");
        }
        w.frames(3);
        let now = Arc::clone(room(&mut w).desk.sheet());
        assert_eq!(now.name, before.name, "{f:?}");
        let keys = |s: &Sheet| {
            let mut k: Vec<u8> = s.layers.iter().flat_map(|l| l.notes.iter().map(|n| n.key)).collect();
            k.sort_unstable();
            k.dedup();
            k
        };
        assert_eq!(keys(&now), keys(&before), "{f:?}");
    }
    // Every import was kept, and the last is open.
    assert!(room(&mut w).shelf.list.len() >= 5);
    w.frames(2);
    w.shot("music-imported");
    let (pcm, _) = audio::bank::wav::from_bytes(&std::fs::read(dir.join("Sound").join(format!("{}.wav", before.name))).unwrap()).unwrap();
    let secs = pcm.frames() as f64 / f64::from(pcm.sample_rate);
    assert!(secs > before.secs(f64::from(before.end())) && secs < before.secs(f64::from(before.end())) + 20.0);
    let top = pcm.samples.iter().fold(0.0f32, |a, s| a.max(s.abs()));
    assert!((0.05..=1.0).contains(&top), "{top}");
}

#[test]
fn a_sheet_goes_to_the_film_and_into_the_project() {
    let Some(mut w) = open("music-film", SIZES[1].1) else { return };
    starter(&mut w, 0);
    w.tab("Sheet");
    w.hit("Put a copy in the project");
    let Home::Project(id) = room(&mut w).desk.home else { panic!("not in the project") };
    put(&mut w, &[(0, 14, 480)]);
    w.frames(3);
    let mine = Arc::clone(room(&mut w).desk.sheet());
    assert_eq!(w.app.session.project.sheets[0].sheet, *mine, "an edit reaches the project");
    assert_eq!(w.app.session.project.sheets[0].id, id);
    w.hit("Add to film");
    until(&mut w, "the film gets nothing", |w| w.app.section == Section::Film);
    w.settle();
    let film = &w.app.session.project.film;
    let clip = film.sounds.iter().flat_map(|t| &t.clips).next().expect("no sound in the film");
    assert!(clip.secs > 20.0);
    w.shot("music-in-film");
    // Back again, and from another section into an instrument.
    w.app.actions.push(Action::OpenProjectSheet(id));
    w.frames(3);
    assert!(w.app.section == Section::Music && room(&mut w).desk.home == Home::Project(id));
}

#[test]
fn an_instruments_sound_goes_to_audio_and_back() {
    let Some(mut w) = open("music-audio", SIZES[1].1) else { return };
    room(&mut w).choose_for_test("Harp");
    room(&mut w).pad.last = Some(5);
    ready(&mut w);
    w.hit("Show in Audio");
    until(&mut w, "Audio does not open", |w| w.app.section == Section::Audio && w.app.sections.audio.is_open());
    w.pictures();
    w.shot("music-to-audio");
    w.tab("About");
    w.hit("Play on the pad");
    w.frames(4);
    assert_eq!(w.app.section, Section::Music);
    let r = room(&mut w);
    assert_eq!((r.desk.now().instrument.as_str(), r.pad.last), ("Harp", Some(5)));
}

/// A keyboard that tests press.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Option<Sink>>>);

impl Ports for Fake {
    fn list(&mut self) -> anyhow::Result<Vec<Port>> {
        Ok(vec![Port { id: "1".into(), name: "Test keys 49".into() }])
    }

    fn open(&mut self, _: &Port, sink: Sink) -> anyhow::Result<Box<dyn Connection>> {
        struct Open;
        impl Connection for Open {}
        *self.0.lock().unwrap() = Some(sink);
        Ok(Box::new(Open))
    }
}

#[test]
fn a_midi_keyboard_plays_and_records() {
    let Some(mut w) = open("music-midi", SIZES[1].1) else { return };
    let fake = Fake::default();
    let (player, ctx) = (w.app.audio.player.clone(), w.ctx.clone());
    let r = room(&mut w);
    let hands = r.stand.band.as_ref().unwrap().hands().clone();
    let ports = fake.clone();
    r.midi.put_in(Keyboard::new(move || Ok(Box::new(ports) as Box<dyn Ports>), hands, player, Wanted::Any, move || ctx.request_repaint()));
    until(&mut w, "the keyboard does not connect", |_| fake.0.lock().unwrap().is_some());
    let send = |bytes: &[u8]| fake.0.lock().unwrap().as_mut().unwrap()(bytes);
    w.tab("MIDI");
    w.frames(3);
    w.app.prefs.music.count_in = 0;
    w.press(Key::R, Modifiers::NONE);
    run(&mut w, 0.3);
    for note in [60u8, 64, 67] {
        send(&[0x90, note, 80]);
    }
    run(&mut w, 0.1);
    assert!([0, 2, 4].iter().all(|k| room(&mut w).is_held(*k)));
    w.shot("music-midi-playing");
    for note in [60u8, 64, 67] {
        send(&[0x80, note, 0]);
    }
    run(&mut w, 0.1);
    w.press(Key::R, Modifiers::NONE);
    assert_eq!(room(&mut w).desk.now().notes.iter().map(|n| n.key).collect::<Vec<_>>(), [0, 2, 4]);
    // Any key can be taught to play any of the pad's.
    w.hit("Keys you choose");
    w.settle();
    w.hit("Set B3");
    send(&[0x90, 100, 80]);
    send(&[0x80, 100, 0]);
    run(&mut w, 0.1);
    assert_eq!(w.app.prefs.music.map.learned, [(100, 7)]);
    w.shot("music-midi-learning");
    send(&[0x90, 100, 80]);
    run(&mut w, 0.1);
    assert!(room(&mut w).is_held(7));
    // Away from Music it is silent.
    w.app.actions.push(Action::Go(Section::Home));
    w.frames(3);
    assert!(!room(&mut w).is_held(7));
}

#[test]
fn layers_are_added_silenced_and_removed() {
    let Some(mut w) = open("music-layers", SIZES[1].1) else { return };
    put(&mut w, &[(0, 0, 480)]);
    w.hit("Add a layer");
    assert_eq!((room(&mut w).desk.layer, room(&mut w).desk.sheet().layers.len()), (1, 2));
    w.hit("Harp");
    assert_eq!(room(&mut w).desk.now().instrument, "Harp");
    w.hit("Silence Harp");
    assert!(room(&mut w).desk.now().muted);
    w.hit("More for Harp");
    w.shot("music-layer-menu");
    w.hit("Delete the layer");
    let r = room(&mut w);
    assert_eq!((r.desk.layer, r.desk.sheet().layers.len(), r.desk.sheet().count()), (0, 1, 1));
    // Notes go along to another layer.
    r.desk.edit("test", |s| s.add_layer(Layer::of("Piano")));
    r.desk.layer = 0;
    r.desk.picked = [Place { layer: 0, start: 0, key: 0 }].into();
    w.event(egui::Event::Copy);
    let r = room(&mut w);
    r.desk.layer = 1;
    let text = r.desk.clip_text.clone();
    w.event(egui::Event::Paste(text));
    let sheet = room(&mut w).desk.sheet();
    assert_eq!(sheet.layers.iter().map(|l| l.notes.len()).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(sheet.layers[1].notes[0].key, 0);
}

#[test]
fn the_search_finds_sheets_and_instruments() {
    let Some(mut w) = open("music-search", SIZES[1].1) else { return };
    starter(&mut w, 3);
    put(&mut w, &[(0, 14, 480)]);
    until(&mut w, "the sheet is not kept", |w| matches!(room(w).desk.home, Home::Own(_)) && !room(w).desk.is_changed());
    // As if the app had just begun, with Music never opened.
    w.app.actions.push(Action::Go(Section::Home));
    w.frames(3);
    w.app.sections.music = Music::new(&w.app.prefs);
    w.app.prefs.music.last = None;
    for (words, name) in [("cello", "Cello"), ("lullaby", "Lullaby")] {
        w.app.actions.push(Action::Go(Section::Home));
        w.frames(3);
        w.press(Key::K, Modifiers::COMMAND);
        w.text(words);
        until(&mut w, "it is not found", |w| w.find(name).is_some());
        w.shot(&format!("music-search-{words}"));
        w.hit(name);
        w.frames(3);
        assert_eq!(w.app.section, Section::Music);
        ready(&mut w);
    }
    let r = room(&mut w);
    assert!(r.desk.sheet().name == "Lullaby" && matches!(r.desk.home, Home::Own(_)));
}

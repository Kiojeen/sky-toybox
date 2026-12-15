//! The section as a user works it, without a window. With `SKY_SHOT_DIR` set it also leaves
//! pictures of every state.

use super::deck::Item;
use super::*;
use crate::core::Section;
use crate::dev::{SIZES, Window};
use crate::stage::place::Dragged;
use sky_audio::bank::wav;
use sky_audio::dsp::builtin_presets;
use egui::{Event, PointerButton, Pos2, RawInput, Rect};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn room(w: &mut Window) -> &mut Room {
    &mut w.app.sections.audio.room
}

/// Runs frames until `done`, or fails after a while.
fn until(w: &mut Window, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
    let start = Instant::now();
    while !done(w) {
        w.frame();
        assert!(start.elapsed() < Duration::from_secs(60), "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
    w.frames(2);
}

/// One frame with these events, a moment after the last, so the window's own clock stays ahead.
fn step(w: &mut Window, events: Vec<Event>) {
    let time = Some(w.ctx.input(|i| i.time) + 0.001);
    let input = RawInput { time, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, w.size)), events, focused: true, max_texture_side: Some(8192), ..Default::default() };
    let gpu = w.app.gpu.clone();
    let Window { app, ctx, .. } = w;
    let mut out = ctx.run_ui(input, |ui| app.frame(ui));
    let mut r = gpu.renderer.write();
    for (id, deltas) in &out.textures_delta.set {
        deltas.iter().for_each(|d| r.update_texture(&gpu.device, &gpu.queue, *id, d));
    }
    out.textures_delta.set.clear();
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// Presses at `from` and moves to `to` without letting go.
fn hold(w: &mut Window, from: Pos2, to: Pos2) {
    step(w, vec![Event::PointerMoved(from)]);
    step(w, vec![button(from, true)]);
    for i in 1..=8 {
        step(w, vec![Event::PointerMoved(from + (to - from) * (i as f32 / 8.0))]);
    }
}

fn drag(w: &mut Window, from: Pos2, to: Pos2) {
    hold(w, from, to);
    step(w, vec![button(to, false)]);
    w.frames(2);
}

/// The section with the list read and named.
fn open(name: &str, size: [f32; 2]) -> Option<Window> {
    let mut w = Window::open(name, size)?;
    w.app.prefs.audio.autoplay = false;
    w.app.actions.push(Action::Go(Section::Audio));
    w.settle();
    until(&mut w, "names", |w| {
        let r = room(w);
        r.names.is_some() && r.naming.is_none() && r.built.is_some_and(|b| b.1 && b.2)
    });
    Some(w)
}

fn ready(w: &mut Window) {
    until(w, "the sound", |w| !room(w).deck.is_reading());
}

/// Opens a long piece of music with stereo sound.
fn music(w: &mut Window) -> usize {
    let index = w.app.lib.sounds.clone().unwrap();
    let i = (0..index.sounds.len())
        .find(|&i| {
            let s = &index.sounds[i];
            s.playable() && s.info.channels == 2 && (40.0..90.0).contains(&s.info.duration_secs()) && index.groups[s.group].name == "Music_Rain"
        })
        .unwrap();
    show(w, i);
    i
}

fn show(w: &mut Window, i: usize) {
    let index = w.app.lib.sounds.clone().unwrap();
    let names = room(w).names.clone().unwrap();
    let bank = index.groups[index.sounds[i].group].name.clone();
    w.app.actions.push(Action::ShowSound { bank, name: names.sounds[i].key.clone() });
    w.frames(3);
    ready(w);
    w.frames(30);
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sky-audio-ui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn find_hear_change_and_export() {
    let Some(mut w) = open("find_hear_change_and_export", [1600.0, 900.0]) else { return };
    // Search by what the emote is called, not by the file.
    w.ctx.memory_mut(|m| m.request_focus(list::search_id()));
    w.frames(2);
    w.text("crab call");
    let found = room(&mut w).list.found().to_vec();
    assert!(!found.is_empty() && found.len() < 400, "{}", found.len());
    w.press(Key::ArrowDown, Modifiers::NONE);
    ready(&mut w);
    let first = room(&mut w).sound().expect("the first one is open");
    assert!(found.contains(&first));
    w.press(Key::ArrowDown, Modifiers::NONE);
    ready(&mut w);
    let i = room(&mut w).sound().unwrap();
    assert_ne!(i, first);
    w.ctx.memory_mut(|m| m.surrender_focus(list::search_id()));

    // Favourites and playing from the keyboard.
    w.press(Key::F, Modifiers::NONE);
    assert_eq!(w.app.prefs.favourite_sounds.len(), 1);
    let player = w.app.audio.player.clone();
    w.press(Key::Space, Modifiers::NONE);
    assert!(player.sound.is_playing());
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!player.sound.is_playing());

    // Export as it is: the samples are those of the game.
    let dir = temp("one");
    let index = w.app.lib.sounds.clone().unwrap();
    let plain = index.decode(i).unwrap();
    export(&mut w, dir.join("plain.wav"));
    let (pcm, _) = wav::from_bytes(&std::fs::read(dir.join("plain.wav")).unwrap()).unwrap();
    assert_eq!((pcm.sample_rate, pcm.channels, pcm.frames()), (plain.sample_rate, plain.channels, plain.frames()));
    assert!(pcm.samples.iter().zip(&plain.samples).all(|(a, b)| (a - b).abs() < 1e-4));
    assert_eq!(w.app.notes.file.as_deref(), Some(dir.join("plain.wav").as_path()));

    // At half speed it is twice as long; a name without an ending gets one.
    w.app.prefs.audio.fx.speed = sky_audio::dsp::settings::Speed { on: true, rate: 0.5, reverse: false };
    export(&mut w, dir.join("slow"));
    let (slow, _) = wav::from_bytes(&std::fs::read(dir.join("slow.wav")).unwrap()).unwrap();
    assert!((slow.frames() as i64 - 2 * plain.frames() as i64).abs() < 64, "{} of {}", slow.frames(), plain.frames());

    // Working it in changes the open sound, and undo brings the old one back.
    w.hit("Apply to sound");
    until(&mut w, "the effects", |w| !room(w).deck.is_applying());
    let frames = |w: &mut Window| room(w).deck.open.as_ref().unwrap().sound.pcm.frames();
    assert!(frames(&mut w) > plain.frames() * 3 / 2);
    assert!(w.app.prefs.audio.fx.is_clean());
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(frames(&mut w), plain.frames());
    w.press(Key::Y, Modifiers::COMMAND);
    assert!(frames(&mut w) > plain.frames() * 3 / 2);
    std::fs::remove_dir_all(dir).unwrap();
}

fn export(w: &mut Window, to: PathBuf) {
    let ctx = w.ctx.clone();
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| {
        let r = &mut sections.audio.room;
        r.output.save_open(cx, &r.deck, to);
    });
    until(w, "the export", |w| !room(w).output.is_busy());
}

#[test]
fn many_sounds_go_into_a_folder() {
    let Some(mut w) = open("many_sounds_go_into_a_folder", [1280.0, 720.0]) else { return };
    let index = w.app.lib.sounds.clone().unwrap();
    // Two banks, one with sounds that share a name, and one sound nobody can decode.
    let names = room(&mut w).names.clone().unwrap();
    let twin = (0..index.sounds.len()).find(|&i| names.sounds[i].key.starts_with('#')).unwrap();
    let twins: Vec<usize> = (0..index.sounds.len())
        .filter(|&i| index.sounds[i].group == index.sounds[twin].group && index.sounds[i].info.name == index.sounds[twin].info.name)
        .collect();
    let other = (0..index.sounds.len()).find(|&i| index.sounds[i].group != index.sounds[twin].group && index.sounds[i].playable()).unwrap();
    let bad = (0..index.sounds.len()).find(|&i| !index.sounds[i].playable());
    let wanted: Vec<usize> = twins.iter().copied().chain([other]).chain(bad).collect();
    let good = wanted.iter().filter(|&&i| index.sounds[i].playable()).count();
    let dir = temp("many");
    let ctx = w.ctx.clone();
    let to = dir.clone();
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.audio.room.output.save_many(cx, &index, wanted, to));
    until(&mut w, "the export", |w| !room(w).output.is_busy());
    let files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten().map(|f| f.path()).collect::<Vec<_>>()).collect();
    assert_eq!(files.len(), good, "{files:?}");
    for f in &files {
        assert!(wav::from_bytes(&std::fs::read(f).unwrap()).unwrap().0.frames() > 0);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn exports_stop_and_an_idle_section_rests() {
    let Some(mut w) = open("exports_stop", [1600.0, 900.0]) else { return };
    let index = w.app.lib.sounds.clone().unwrap();
    let dir = temp("stop");
    let ctx = w.ctx.clone();
    let (all, to) = ((0..index.sounds.len()).collect(), dir.clone());
    w.app.with_cx(&ctx, 0.0, |cx, _, sections, _| sections.audio.room.output.save_many(cx, &index, all, to));
    w.tab("Export");
    w.frames(5);
    w.shot("exporting");
    w.hit("Stop");
    let start = Instant::now();
    until(&mut w, "the export to stop", |w| !room(w).output.is_busy());
    assert!(start.elapsed() < Duration::from_secs(5));
    let written = std::fs::read_dir(&dir).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap()).count();
    assert!(written < index.sounds.len() / 2, "{written}");
    std::fs::remove_dir_all(dir).unwrap();

    // Once the sound has ended and the meters have fallen, nothing asks for another frame.
    music(&mut w);
    w.press(Key::Space, Modifiers::NONE);
    w.frames(20);
    assert!(w.ctx.has_requested_repaint());
    w.press(Key::Escape, Modifiers::NONE);
    w.settle();
    // A message on screen waits for its time to go.
    w.app.notes = Default::default();
    w.frames(600);
    assert!(!w.ctx.has_requested_repaint(), "{:?}", w.ctx.repaint_causes());
}

#[test]
fn the_waveform_takes_a_selection_and_the_film_gets_it() {
    let Some(mut w) = open("the_waveform_takes_a_selection", [1600.0, 900.0]) else { return };
    music(&mut w);
    let wave = w.find("Waveform").unwrap();
    // The label is also on the button that shows it; the picture is the one in the middle.
    let y = wave.y.max(300.0);
    drag(&mut w, Pos2::new(600.0, y), Pos2::new(900.0, y));
    let (a, b) = room(&mut w).deck.part.expect("a selection");
    assert!(a < b);
    // An edge can be taken hold of.
    drag(&mut w, Pos2::new(900.0, y), Pos2::new(1000.0, y));
    let (a2, b2) = room(&mut w).deck.part.unwrap();
    assert!((a2 - a).abs() < 1.0 && b2 > b);
    let fx = w.app.prefs.audio.fx;
    let o = room(&mut w).deck.pick(&fx, false).unwrap();
    let rate = room(&mut w).deck.open.as_ref().unwrap().rate();
    assert!((f64::from(o.secs) - (b2 - a2) / rate).abs() < 0.01 && o.effects.is_none());

    // Leaving keeps it playing, but not round and round.
    w.app.prefs.audio.looping = true;
    let player = w.app.audio.player.clone();
    w.press(Key::Space, Modifiers::NONE);
    w.app.actions.push(Action::Go(Section::Home));
    w.frames(3);
    assert!(player.sound.is_playing() && room(&mut w).deck.away);
    w.app.actions.push(Action::Go(Section::Audio));
    w.frames(3);
    assert!(player.sound.is_playing() && !room(&mut w).deck.away);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(room(&mut w).deck.part.is_none());
}

#[test]
fn a_sound_leads_to_the_film_its_emote_and_its_level() {
    let Some(mut w) = open("a_sound_leads_elsewhere", [1600.0, 900.0]) else { return };
    let i = music(&mut w);
    let o = room(&mut w).deck.open.as_ref().unwrap();
    let (n, rate) = (o.frames(), o.rate());
    // Half of it at double speed lasts a quarter as long.
    room(&mut w).deck.part = Some((0.0, n * 0.5));
    w.app.prefs.audio.fx.speed = sky_audio::dsp::settings::Speed { on: true, rate: 2.0, reverse: false };
    w.frames(2);
    let clips = |w: &Window| -> Vec<sky_film::SoundClip> { w.app.session.project.film.sounds.iter().flat_map(|t| t.clips.clone()).collect() };
    let hit_film = |w: &mut Window| {
        w.app.actions.push(Action::Go(Section::Audio));
        w.frames(3);
        w.hit("Add to film");
        w.frames(10);
    };
    hit_film(&mut w);
    let got = clips(&w);
    assert_eq!(got.len(), 1);
    assert!((f64::from(got[0].secs) - n * 0.25 / rate).abs() < 0.05 && got[0].effects.is_some(), "{:?}", got[0]);
    assert!(matches!(&got[0].source, sky_film::SoundSource::Game { .. }));

    // What was worked in is not in the game: the film gets a file of it.
    w.app.actions.push(Action::Go(Section::Audio));
    w.frames(3);
    w.hit("Apply to selection");
    until(&mut w, "the effects", |w| !room(w).deck.is_applying());
    hit_film(&mut w);
    until(&mut w, "the file", |w| clips(w).len() == 2);
    let got = clips(&w);
    let sky_film::SoundSource::File(path) = &got.iter().find(|c| matches!(c.source, sky_film::SoundSource::File(_))).unwrap().source else { unreachable!() };
    assert!(wav::from_bytes(&std::fs::read(path).unwrap()).unwrap().0.frames() > 1000);
    std::fs::remove_file(path).unwrap();

    // From its level, by the row in About.
    w.app.actions.push(Action::Go(Section::Audio));
    let names = room(&mut w).names.clone().unwrap();
    show(&mut w, i);
    w.tab("About");
    let level = names.sounds[i].levels[0].clone();
    let title = w.app.lib.level(&level).unwrap().title.clone();
    w.hit(&title);
    w.frames(3);
    assert_eq!(w.app.session.project.scene().level.as_ref().map(|l| l.id.clone()), Some(level));

    // An emote's sound plays the emote on the kid.
    w.app.actions.push(Action::Go(Section::Audio));
    let index = w.app.lib.sounds.clone().unwrap();
    let e = (0..index.sounds.len()).find(|&i| index.sounds[i].playable() && names.sounds[i].emotes.len() == 1).unwrap();
    show(&mut w, e);
    w.shot("emote");
    let emote = names.emotes[names.sounds[e].emotes[0] as usize].clone();
    // The title of the sound may read the same, so take the row below its heading.
    let y = w.find("Heard in this emote").map(|p| p.y);
    let at = w.find(&emote.name).unwrap();
    assert!(y.is_none_or(|y| at.y > y));
    w.click(at);
    w.frames(3);
    assert_eq!(w.app.session.project.kid().unwrap().play.clips, emote.clips);
}

#[test]
fn rows_can_be_marked_and_dragged() {
    let Some(mut w) = open("rows_can_be_marked_and_dragged", [1280.0, 720.0]) else { return };
    music(&mut w);
    let rows = room(&mut w).list.found().to_vec();
    let names = room(&mut w).names.clone().unwrap();
    let at = room(&mut w).sound().unwrap();
    let p = w.find(&names.sounds[at].title).expect("the list went to the open sound");
    hold(&mut w, Pos2::new(100.0, p.y), Pos2::new(700.0, 300.0));
    let held = egui::DragAndDrop::payload::<Dragged>(&w.ctx);
    assert!(matches!(held.as_deref(), Some(Dragged::Sound(s)) if s.secs > 30.0), "{held:?}");
    step(&mut w, vec![button(Pos2::new(700.0, 300.0), false)]);
    assert!(rows.contains(&at));
}

#[test]
fn presets_keys_and_marks() {
    let Some(mut w) = open("presets_keys_and_marks", [1280.0, 720.0]) else { return };
    let i = music(&mut w);
    let n = room(&mut w).deck.open.as_ref().unwrap().frames();
    room(&mut w).deck.part = Some((0.0, n * 0.5));
    // Escape while naming a preset closes the field and leaves the selection alone.
    w.app.prefs.audio.fx.reverb.on = true;
    w.frames(2);
    w.hit("Keep these effects as a preset");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!room(&mut w).effects.is_naming() && room(&mut w).deck.part.is_some());
    w.hit("Keep these effects as a preset");
    w.text("My hall");
    w.shot("naming");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!((w.app.prefs.audio.presets.len(), w.app.prefs.audio.preset.as_str()), (1, "My hall"));
    assert!(w.app.prefs.audio.presets[0].settings.reverb.on);
    assert!(!w.app.audio.player.sound.is_playing(), "Enter was for the name");
    w.hit("Delete this preset of yours");
    assert!(w.app.prefs.audio.presets.is_empty());

    // Letters typed in the search are not shortcuts.
    w.ctx.memory_mut(|m| m.request_focus(list::search_id()));
    w.frames(2);
    w.text("fl");
    w.press(Key::F, Modifiers::NONE);
    w.press(Key::L, Modifiers::NONE);
    assert!(w.app.prefs.favourite_sounds.is_empty() && !w.app.prefs.audio.looping);
    w.ctx.memory_mut(|m| m.surrender_focus(list::search_id()));
    room(&mut w).list.text.clear();
    show(&mut w, i);

    // Several rows marked, and the export panel offers them.
    let found = room(&mut w).list.found().to_vec();
    let at = found.iter().position(|&f| f == i).unwrap();
    room(&mut w).list.marked = found[at..at + 4].iter().copied().collect();
    w.tab("Export");
    w.point([200.0, 400.0]);
    w.shot("marked");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(room(&mut w).list.marked.is_empty() && room(&mut w).deck.part.is_some());
}

#[test]
fn a_file_of_ones_own() {
    let Some(mut w) = open("a_file_of_ones_own", [1280.0, 720.0]) else { return };
    let dir = temp("own");
    let pcm = sky_audio::bank::Pcm::new(44_100, 2, (0..88_200).map(|i| (i as f32 * 0.02).sin() * 0.5).collect());
    let path = dir.join("my tune.wav");
    wav::write(&path, &pcm, wav::WavFormat::Float32, Some((100, 40_000))).unwrap();
    room(&mut w).deck.open_file(path.clone(), false);
    w.frames(2);
    ready(&mut w);
    let o = room(&mut w).deck.open.as_ref().unwrap();
    assert_eq!((o.title.as_str(), &o.item, o.loop_points()), ("my tune", &Item::File(path), Some((100.0, 40_000.0))));
    w.tab("About");
    w.shot("own-file");
    room(&mut w).deck.open_file(dir.join("gone.mp3"), false);
    w.frames(2);
    ready(&mut w);
    assert!(room(&mut w).deck.open.is_none() && room(&mut w).deck.problem.is_some());
    w.shot("cannot-open");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_state_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = Window::open("every_state", size) else { return };
        w.app.prefs.audio.autoplay = false;
        w.app.actions.push(Action::Go(Section::Audio));
        w.frames(3);
        w.shot(&format!("loading-{tag}"));
        drop(w);
        let Some(mut w) = open("every_state", size) else { return };
        w.shot(&format!("list-{tag}"));
        let i = music(&mut w);
        w.shot(&format!("open-{tag}"));
        // Playing, with a selection going round and effects on.
        let p = builtin_presets().into_iter().find(|p| p.name == "Cave").unwrap();
        w.app.prefs.audio.preset = p.name;
        w.app.prefs.audio.fx = p.settings;
        w.app.prefs.audio.looping = true;
        let n = room(&mut w).deck.open.as_ref().unwrap().frames();
        room(&mut w).deck.part = Some((n * 0.3, n * 0.55));
        w.press(Key::Enter, Modifiers::NONE);
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(700) {
            w.frame();
            std::thread::sleep(Duration::from_millis(8));
        }
        w.shot(&format!("playing-{tag}"));
        w.tab("About");
        w.shot(&format!("about-{tag}"));
        w.tab("Export");
        w.shot(&format!("export-{tag}"));
        room(&mut w).wave.look = Look::Spectrogram;
        w.frames(2);
        until(&mut w, "the spectrogram", |w| !room(w).wave.is_drawing());
        w.tab("Effects");
        w.shot(&format!("spectrogram-{tag}"));
        w.press(Key::Escape, Modifiers::NONE);
        w.press(Key::Escape, Modifiers::NONE);
        if tag != "m" {
            continue;
        }
        room(&mut w).wave.look = Look::Waveform;
        // Close up: single samples.
        w.frames(1);
        for _ in 0..14 {
            w.press(Key::Plus, Modifiers::NONE);
        }
        w.shot("samples");
        w.press(Key::Z, Modifiers::NONE);
        room(&mut w).list.text = "doze".into();
        w.frames(3);
        w.shot("search");
        room(&mut w).list.text = "nothing is called this".into();
        w.frames(3);
        w.shot("not-found");
        room(&mut w).list.text.clear();
        let index = w.app.lib.sounds.clone().unwrap();
        if let Some(bad) = index.sounds.iter().position(|s| !s.playable()) {
            show(&mut w, bad);
            w.tab("About");
            w.shot("unplayable");
        }
        show(&mut w, i);
        w.app.prefs.theme = sky_ui::UiThemeId::PaperLight;
        let ctx = w.ctx.clone();
        sky_ui::apply_scaled(&ctx, 13.0, 1.0, w.app.prefs.theme);
        w.frames(3);
        w.tab("Effects");
        w.shot("light");
        sky_ui::apply_scaled(&ctx, 13.0, 1.0, sky_ui::UiThemeId::StudioDark);
    }
}

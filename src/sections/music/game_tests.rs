//! Playing in the game, with a keyboard and a screen that are made up: the keys that would be sent
//! are written down, and the screen is a picture the test draws. Nothing reaches the system.

use super::game::COUNTS;
use super::tests::{open, ready, room};
use super::*;
use crate::dev::{SIZES, Window};
use input::{Area, Fault, Frame, KeySender, Look, Support};
use music::autoplay::{Calibration, Control, Learning, Playing, ScreenWatch, Settings, State, Why, detect};
use music::autoplay::run::Watch;
use music::{BEAT, Layer, Note};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Log = Arc<Mutex<Vec<(Instant, Vec<(input::Key, bool)>)>>>;

struct Keys(Log);

impl KeySender for Keys {
    fn send(&mut self, changes: &[(input::Key, bool)]) -> Result<(), Fault> {
        self.0.lock().unwrap().push((Instant::now(), changes.to_vec()));
        Ok(())
    }
}

/// A screen that is one picture, which the test changes.
struct Screen(Arc<Mutex<Frame>>);

impl Look for Screen {
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault> {
        let f = self.0.lock().unwrap();
        match area {
            Some(a) => f.crop(a).ok_or_else(|| Fault::new("off the screen")),
            None => Ok(f.clone()),
        }
    }
}

struct NoWatch;

impl Watch for NoWatch {
    fn watch(&mut self) -> Result<music::autoplay::Sight, Fault> {
        Ok(music::autoplay::Sight::Shown)
    }
}

/// A made-up screen with the fifteen keys on it, or without.
fn picture(keys: bool) -> Frame {
    let mut f = Frame::filled(640, 360, [0; 3]);
    for y in 0..360 {
        for x in 0..640 {
            f.put(x, y, [70 + (x / 8) as u8, 80 + (y / 6) as u8, 100]);
        }
    }
    if keys {
        for key in 0..15 {
            let (cx, cy) = (150 + (key % 5) as i32 * 80, 100 + (key / 5) as i32 * 80);
            for dy in -22..=22i32 {
                for dx in -22..=22i32 {
                    if dx * dx + dy * dy < 22 * 22 {
                        f.put((cx + dx) as u32, (cy + dy) as u32, [250, 250, 250]);
                    }
                }
            }
        }
    }
    f
}

fn learnt() -> Calibration {
    detect::learn(&picture(true), &picture(false), Pad::Fifteen).unwrap()
}

/// Makes the system a made-up one and says what it can do.
fn arm(w: &mut Window, log: &Log, screen: &Arc<Mutex<Frame>>) {
    let g = &mut room(w).game;
    g.support = Some(Support { system: "Test".into(), ..Support::default() });
    let log = Arc::clone(log);
    g.open_keys = Arc::new(move || Ok(Box::new(Keys(Arc::clone(&log)))));
    let screen = Arc::clone(screen);
    g.open_look = Arc::new(move || Ok(Box::new(Screen(Arc::clone(&screen)))));
    g.cals.insert(15, learnt());
    g.cals_read = true;
}

/// A sheet of notes every beat for a minute at 240 beats a minute, on four keys.
fn busy_sheet() -> Sheet {
    let mut layer = Layer::default();
    layer.notes = (0..240).map(|i| Note::new(i * BEAT, (i % 4) as u8, BEAT / 2)).collect();
    let mut s = Sheet { bpm: 240.0, layers: vec![layer], ..Sheet::default() };
    s.settle();
    s
}

fn open_sheet(w: &mut Window, sheet: Sheet) {
    let r = room(w);
    r.desk.open(sheet, Home::New);
    r.roll.fit();
    ready(w);
}

fn state(w: &mut Window) -> Option<State> {
    room(w).game.playing.as_ref().map(|p| p.status().state)
}

/// Keys that are down at the end of what was sent.
fn down(log: &Log) -> Vec<input::Key> {
    let mut held = Vec::new();
    for (_, batch) in log.lock().unwrap().iter() {
        for (k, d) in batch {
            if *d {
                held.push(*k);
            } else {
                held.retain(|h| h != k);
            }
        }
    }
    held
}

fn presses(log: &Log) -> usize {
    log.lock().unwrap().iter().flat_map(|(_, b)| b).filter(|c| c.1).count()
}

fn wait_for(w: &mut Window, secs: u64, why: &str, done: impl Fn(&mut Window) -> bool) {
    let start = Instant::now();
    loop {
        w.frame();
        if done(w) {
            return;
        }
        assert!(start.elapsed().as_secs() < secs, "{why}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_panel_at_every_size() {
    for (tag, size) in SIZES {
        let Some(mut w) = open("music-game", size) else { return };
        let (log, screen) = (Log::default(), Arc::new(Mutex::new(picture(true))));
        arm(&mut w, &log, &screen);
        super::tests::starter(&mut w, 1);
        w.tab("In the game");
        w.frames(6);
        w.shot(&format!("music-game-{tag}"));
        assert!(w.find("Play in the game").is_some());
        // With no layer chosen it says what to do instead.
        room(&mut w).game.chosen.fill(false);
        w.frames(3);
        assert!(w.find("Choose at least one layer to send").is_some());
        // Nothing was sent, and nothing is started by looking at the panel.
        assert_eq!(presses(&log), 0);
        assert!(!room(&mut w).game.running());
    }
}

#[test]
fn a_system_that_cannot_look_says_so_and_still_plays() {
    let Some(mut w) = open("music-game-blind", SIZES[1].1) else { return };
    let (log, screen) = (Log::default(), Arc::new(Mutex::new(picture(true))));
    arm(&mut w, &log, &screen);
    room(&mut w).game.support = Some(Support { system: "Linux, Wayland".into(), screen: Some("The desktop does not allow it".into()), on_top: Some("Wayland desktops do not let a program keep its window above the others".into()), ..Support::default() });
    room(&mut w).game.cals.clear();
    super::tests::starter(&mut w, 1);
    w.tab("In the game");
    w.frames(6);
    w.shot("music-game-blind");
    assert!(w.find("Play in the game").is_some(), "it can be started with the pause by hand");
    assert!(!w.app.prefs.music.game.watch, "the pause that needs the screen is off, not offered");
}

#[test]
fn layers_of_different_pads_are_not_sent_together() {
    let Some(mut w) = open("music-game-pads", SIZES[1].1) else { return };
    let (log, screen) = (Log::default(), Arc::new(Mutex::new(picture(true))));
    arm(&mut w, &log, &screen);
    let mut s = busy_sheet();
    s.layers.push(Layer { instrument: "Percussion".into(), notes: vec![Note::new(0, 1, 100)], ..Layer::default() });
    open_sheet(&mut w, s);
    w.tab("In the game");
    room(&mut w).game.chosen = vec![true, true];
    w.frames(4);
    assert!(w.find("Play in the game").is_some());
    let r = room(&mut w);
    let reason = r.game_parts_for_test();
    assert!(reason.is_err_and(|e| e.contains("different keys")));
    w.shot("music-game-two-pads");
}

/// A key of the pad is given another computer key, and Escape leaves it.
#[test]
fn keys_are_chosen_by_pressing_them() {
    let Some(mut w) = open("music-game-keys", SIZES[1].1) else { return };
    w.tab("In the game");
    w.frames(4);
    room(&mut w).game.rebinding = Some((Pad::Fifteen, 0));
    w.frames(2);
    w.press(Key::Q, Modifiers::NONE);
    assert_eq!(w.app.prefs.music.game.keys.key(Pad::Fifteen, 0), Some(input::Key::Q));
    assert_eq!(w.app.prefs.music.game.keys.key(Pad::Fifteen, 5), Some(input::Key::H), "the others stay");
    assert!(room(&mut w).game.rebinding.is_none());
    assert_eq!(room(&mut w).pad.last, None, "the key that was chosen was not played");
    room(&mut w).game.rebinding = Some((Pad::Fifteen, 1));
    w.frames(2);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(room(&mut w).game.rebinding.is_none());
    assert_eq!(w.app.prefs.music.game.keys.key(Pad::Fifteen, 1), Some(input::Key::U));
    // A key that cannot be sent stays asked for.
    room(&mut w).game.rebinding = Some((Pad::Fifteen, 1));
    w.frames(2);
    w.press(Key::Enter, Modifiers::NONE);
    assert!(room(&mut w).game.rebinding.is_some());
    assert!(room(&mut w).game.said.as_ref().is_some_and(|s| s.0));
    room(&mut w).game.rebinding = None;
    w.frames(2);
    w.shot("music-game-keys");
}

/// The whole way: the count in, the keys, the stop when the instrument goes, the start again and
/// Escape.
#[test]
fn a_sheet_is_sent_and_waits_when_the_instrument_is_gone() {
    let Some(mut w) = open("music-game-run", SIZES[1].1) else { return };
    let (log, screen) = (Log::default(), Arc::new(Mutex::new(picture(true))));
    arm(&mut w, &log, &screen);
    open_sheet(&mut w, busy_sheet());
    w.app.prefs.music.game.count_in = COUNTS[0];
    w.app.prefs.music.game.from = game::From::Beginning;
    w.tab("In the game");
    w.frames(3);
    // The window of the app has not the keyboard: the player has gone to the game.
    w.focused = false;
    let begun = Instant::now();
    w.hit("Play in the game");
    w.frames(3);
    assert!(matches!(state(&mut w), Some(State::CountIn { .. })), "{:?}", state(&mut w));
    w.shot("music-game-count-in");
    wait_for(&mut w, 30, "no key was sent", |_| presses(&log) > 0);
    let first = log.lock().unwrap()[0].0.duration_since(begun);
    assert!(first.as_secs_f32() > 2.8, "the count in was kept: {first:?}");
    // The marker on the roll goes along with what is sent.
    wait_for(&mut w, 10, "the marker did not move", |w| room(w).stand.position() > 0.0);
    assert!(!room(&mut w).stand.is_playing() && room(&mut w).moving());

    // The instrument is gone: every key is let go and nothing is sent.
    *screen.lock().unwrap() = picture(false);
    wait_for(&mut w, 10, "it did not stop", |w| matches!(state(w), Some(State::Held { why: Why::NotShown, started: true })));
    assert!(down(&log).is_empty(), "no key is left down");
    w.shot("music-game-paused");
    let n = presses(&log);
    let tick = room(&mut w).game.playing.as_ref().unwrap().status().tick;
    for _ in 0..40 {
        w.frame();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(presses(&log), n);
    assert_eq!(room(&mut w).game.playing.as_ref().unwrap().status().tick, tick, "its place is kept");
    assert!((room(&mut w).stand.position() - tick).abs() < 2.0, "the marker waits where it is");

    // It is back: sending goes on.
    *screen.lock().unwrap() = picture(true);
    wait_for(&mut w, 10, "it did not go on", |_| presses(&log) > n);

    // Escape, with the keyboard in the app, ends it for good.
    w.focused = true;
    w.press(Key::Escape, Modifiers::NONE);
    wait_for(&mut w, 5, "it did not stop", |w| room(w).game.playing.is_none());
    assert_eq!(room(&mut w).game.ended, Some(State::Stopped));
    assert!(room(&mut w).stand.position() > 0.0, "the marker stays where it stopped");
    assert!(down(&log).is_empty());
    w.shot("music-game-stopped");
}

#[test]
fn the_small_window_and_learning_are_drawn() {
    let Some(mut w) = open("music-game-window", SIZES[1].1) else { return };
    let (log, screen) = (Log::default(), Arc::new(Mutex::new(picture(true))));
    arm(&mut w, &log, &screen);
    open_sheet(&mut w, busy_sheet());
    w.tab("In the game");
    w.app.prefs.music.game.window = true;
    // Sending that has only begun to count in, so that nothing is pressed.
    let schedule = music::autoplay::Schedule::build(&busy_sheet(), &[music::autoplay::Part { layer: 0, pad: Pad::Fifteen, sustains: false }], &Default::default(), Default::default());
    let set = Settings { count_in: Duration::from_secs(60), ..Settings::default() };
    let play = Playing::start(schedule, Keys(Arc::clone(&log)), None::<ScreenWatch>, set);
    room(&mut w).game.view = Arc::new(game::View { layers: "Piano".into(), bpm: 240.0, bar: BEAT * 4 });
    room(&mut w).game.playing = Some(play);
    w.frames(8);
    w.shot("music-game-window-count-in");
    let control: Arc<Control> = room(&mut w).game.playing.as_ref().unwrap().control();
    control.hand.store(true, std::sync::atomic::Ordering::Relaxed);
    w.frames(4);
    room(&mut w).game.playing = None;
    assert_eq!(presses(&log), 0);

    // Learning: the instructions for the first picture.
    let learning = Learning::start(Box::new(Screen(Arc::clone(&screen))), Pad::Fifteen, 5);
    room(&mut w).game.learning = Some((learning, Pad::Fifteen));
    w.frames(6);
    w.shot("music-game-learning");
    if let Some((l, _)) = &room(&mut w).game.learning {
        l.cancel();
    }
    wait_for(&mut w, 5, "learning did not end", |w| room(w).game.learning.is_none());
    let _ = NoWatch;
}

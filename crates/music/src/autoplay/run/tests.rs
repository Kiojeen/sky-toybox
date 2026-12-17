use super::*;
use crate::autoplay::keymap::Keymap;
use crate::autoplay::schedule::{Part, Plan};
use crate::{BEAT, Layer, Note, Pad, Sheet};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

type Log = Arc<Mutex<Vec<(u64, Vec<(Key, bool)>)>>>;

/// Keys that are written down with the time they were sent.
struct Keys {
    log: Log,
    now: Arc<AtomicU64>,
    fail: Arc<AtomicBool>,
}

impl KeySender for Keys {
    fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault> {
        if self.fail.load(Ordering::Relaxed) {
            return Err(Fault::new("the system said no"));
        }
        self.log.lock().unwrap().push((self.now.load(Ordering::Relaxed), changes.to_vec()));
        Ok(())
    }
}

/// A screen that shows what the test says.
struct Screen(Arc<Mutex<Result<Sight, String>>>);

impl Watch for Screen {
    fn watch(&mut self) -> Result<Sight, Fault> {
        self.0.lock().unwrap().clone().map_err(Fault::new)
    }
}

/// A runner with a fake clock, fake keys and a fake screen.
struct Rig {
    runner: Runner<Keys, Screen>,
    ctl: Control,
    log: Log,
    now: Arc<AtomicU64>,
    screen: Arc<Mutex<Result<Sight, String>>>,
    fail: Arc<AtomicBool>,
    /// The time of the next call, in milliseconds.
    wake: u64,
}

const COUNT: u64 = 2_000;

/// 120 beats a minute, so a beat is half a second. Notes at 0, 0.5 and 1 second on key 0, 4 and 14.
fn sheet() -> Sheet {
    let mut a = Layer::default();
    a.notes = vec![Note::new(0, 0, BEAT), Note::new(BEAT, 4, BEAT), Note::new(2 * BEAT, 14, BEAT)];
    let mut b = Layer::of("Guitar");
    b.notes = vec![Note::new(BEAT, 7, BEAT)];
    let mut s = Sheet { layers: vec![a, b], ..Sheet::default() };
    s.settle();
    s
}

fn rig(layers: &[usize], watched: bool) -> Rig {
    let parts: Vec<Part> = layers.iter().map(|l| Part { layer: *l, pad: Pad::Fifteen, sustains: false }).collect();
    let schedule = Schedule::build(&sheet(), &parts, &Keymap::default(), Plan::default());
    let (log, now, fail) = (Log::default(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let screen = Arc::new(Mutex::new(Ok(Sight::Shown)));
    let keys = Keys { log: Arc::clone(&log), now: Arc::clone(&now), fail: Arc::clone(&fail) };
    let set = Settings { count_in: Duration::from_millis(COUNT), ..Settings::default() };
    let runner = Runner::new(schedule, keys, watched.then(|| Screen(Arc::clone(&screen))), set);
    Rig { runner, ctl: Control::default(), log, now, screen, fail, wake: 0 }
}

impl Rig {
    /// Calls the runner when it asked to be called, until `until` milliseconds.
    fn run_to(&mut self, until: u64) {
        while self.wake <= until && !self.runner.state.is_over() {
            self.now.store(self.wake, Ordering::Relaxed);
            match self.runner.step(Duration::from_millis(self.wake), &self.ctl) {
                // Calls are on whole milliseconds, which the real thread is finer than.
                Some(next) => self.wake = (next.as_micros() as u64).div_ceil(1000).max(self.wake + 1),
                None => break,
            }
        }
    }

    fn state(&self) -> State {
        self.runner.status().state
    }

    /// Every key sent, as (time in ms, key, down), one by one.
    fn sent(&self) -> Vec<(u64, Key, bool)> {
        self.log.lock().unwrap().iter().flat_map(|(t, b)| b.iter().map(move |(k, d)| (*t, *k, *d))).collect()
    }

    fn downs(&self) -> Vec<(u64, Key)> {
        self.sent().into_iter().filter(|s| s.2).map(|s| (s.0, s.1)).collect()
    }

    fn down_now(&self) -> Vec<Key> {
        let mut held: Vec<Key> = Vec::new();
        for (_, k, down) in self.sent() {
            if down {
                held.push(k);
            } else {
                held.retain(|h| *h != k);
            }
        }
        held
    }

    fn set_screen(&self, what: Result<Sight, String>) {
        *self.screen.lock().unwrap() = what;
    }
}

#[test]
fn nothing_is_sent_while_counting_in_and_then_the_keys_come_in_time() {
    let mut r = rig(&[0], false);
    r.run_to(COUNT - 1);
    assert!(r.sent().is_empty());
    assert!(matches!(r.state(), State::CountIn { left } if left <= Duration::from_millis(COUNT)));
    r.run_to(10_000);
    assert_eq!(r.downs(), [(COUNT, Key::Y), (COUNT + 500, Key::P), (COUNT + 1000, Key::Slash)]);
    // Each one is let go 45 ms later, and the last ends it.
    assert_eq!(r.sent().iter().filter(|s| !s.2).map(|s| s.0).collect::<Vec<_>>(), [COUNT + 45, COUNT + 545, COUNT + 1045]);
    assert_eq!(r.state(), State::Done);
    assert!(r.down_now().is_empty());
    assert_eq!(r.runner.status().notes, 3);
}

#[test]
fn a_chord_is_one_batch() {
    let mut r = rig(&[0, 1], false);
    r.run_to(10_000);
    let batches = r.log.lock().unwrap().clone();
    let chord = batches.iter().find(|b| b.0 == COUNT + 500).unwrap();
    assert_eq!(chord.1, [(Key::P, true), (Key::K, true)]);
}

#[test]
fn it_waits_for_the_instrument_and_goes_on_when_it_shows() {
    let mut r = rig(&[0], true);
    r.set_screen(Ok(Sight::Hidden));
    r.run_to(COUNT + 3_000);
    assert!(r.sent().is_empty());
    assert_eq!(r.state(), State::Held { why: Why::NotShown, started: false });
    r.set_screen(Ok(Sight::Shown));
    r.run_to(COUNT + 3_600);
    // The first time one look is enough, and the music begins where it began.
    let first = r.downs()[0];
    assert_eq!(first.1, Key::Y);
    assert!((COUNT + 3_000..=COUNT + 3_300).contains(&first.0), "{first:?}");
    r.run_to(60_000);
    assert_eq!(r.state(), State::Done);
    assert_eq!(r.downs().len(), 3);
}

#[test]
fn it_stops_when_the_instrument_goes_and_goes_on_from_where_it_was() {
    let mut r = rig(&[0], true);
    r.run_to(COUNT + 600);
    assert_eq!(r.downs().iter().map(|d| d.1).collect::<Vec<_>>(), [Key::Y, Key::P], "two notes in");
    // A menu opens a little after the second note.
    r.set_screen(Ok(Sight::Hidden));
    r.run_to(COUNT + 900);
    assert_eq!(r.state(), State::Held { why: Why::NotShown, started: true });
    assert!(r.down_now().is_empty(), "every key was let go");
    let paused_at = r.now.load(Ordering::Relaxed);
    let tick = r.runner.status().tick;
    let sent = r.sent().len();
    r.run_to(COUNT + 30_000);
    assert_eq!(r.sent().len(), sent, "nothing for a long while");
    assert_eq!(r.runner.status().tick, tick, "the place is kept");
    // The sheet is at 600 ms or so; the third note is at 1000.
    let at_ms = tick / f64::from(2 * BEAT) * 1000.0;
    r.set_screen(Ok(Sight::Shown));
    let back = r.now.load(Ordering::Relaxed);
    r.run_to(COUNT + 60_000);
    let (resumed, key) = *r.downs().last().unwrap();
    assert_eq!(key, Key::Slash);
    assert!(paused_at < back);
    // Resuming took two looks, then the rest of the time to the note.
    let resumed_at = resumed as f64 - (1000.0 - at_ms);
    assert!(resumed_at > COUNT as f64 + 30_000.0 && resumed_at <= COUNT as f64 + 30_000.0 + 1_000.0, "{resumed_at}");
    assert_eq!(r.state(), State::Done);
    assert_eq!(r.downs().len(), 3, "no note lost and none twice");
}

#[test]
fn coming_back_needs_two_looks_and_one_bad_look_is_enough_to_stop() {
    let mut r = rig(&[0], true);
    r.run_to(COUNT + 100);
    assert_eq!(r.state(), State::Playing);
    r.set_screen(Ok(Sight::Partly));
    r.run_to(COUNT + 400);
    assert_eq!(r.state(), State::Held { why: Why::Covered, started: true });
    // One picture with the instrument, and then it is gone again: still stopped.
    r.set_screen(Ok(Sight::Shown));
    let t = r.wake;
    r.run_to(t);
    assert!(matches!(r.state(), State::Held { .. }), "one look is not enough: {:?}", r.state());
    r.set_screen(Ok(Sight::Hidden));
    r.run_to(t + 600);
    assert_eq!(r.state(), State::Held { why: Why::NotShown, started: true });
    r.set_screen(Ok(Sight::Shown));
    r.run_to(r.wake + 600);
    assert_eq!(r.state(), State::Playing);
}

#[test]
fn a_screen_that_cannot_be_seen_stops_it_and_the_reason_is_kept() {
    let mut r = rig(&[0], true);
    r.run_to(COUNT + 100);
    r.set_screen(Err("no picture".into()));
    r.run_to(COUNT + 500);
    assert_eq!(r.state(), State::Held { why: Why::NoPicture("no picture".into()), started: true });
    assert!(r.down_now().is_empty());
    r.set_screen(Ok(Sight::Shown));
    r.run_to(r.wake + 800);
    assert_eq!(r.state(), State::Playing);
}

#[test]
fn the_user_can_pause_and_the_app_having_the_keyboard_holds_it_back() {
    let mut r = rig(&[0], false);
    // The window of the app still has the keyboard when the count in ends.
    r.ctl.focus.store(true, Ordering::Relaxed);
    r.run_to(COUNT + 800);
    assert!(r.sent().is_empty());
    assert_eq!(r.state(), State::Held { why: Why::AppHasFocus, started: false });
    r.ctl.focus.store(false, Ordering::Relaxed);
    r.run_to(r.wake + 100);
    assert_eq!(r.state(), State::Playing);
    r.ctl.hand.store(true, Ordering::Relaxed);
    r.run_to(r.wake + 100);
    assert_eq!(r.state(), State::Held { why: Why::ByHand, started: true });
    assert!(r.down_now().is_empty());
    let n = r.sent().len();
    r.run_to(r.wake + 5_000);
    assert_eq!(r.sent().len(), n);
    r.ctl.hand.store(false, Ordering::Relaxed);
    r.run_to(r.wake + 10_000);
    assert_eq!(r.state(), State::Done);
    assert_eq!(r.downs().len(), 3);
}

#[test]
fn stop_lets_go_of_every_key_at_once() {
    let mut r = rig(&[0, 1], false);
    r.run_to(COUNT + 520);
    assert!(!r.down_now().is_empty(), "a chord is down");
    r.ctl.stop.store(true, Ordering::Relaxed);
    r.run_to(r.wake + 1);
    assert_eq!(r.state(), State::Stopped);
    assert!(r.down_now().is_empty());
    let n = r.sent().len();
    r.run_to(r.wake + 10_000);
    assert_eq!(r.sent().len(), n);
    // Stopping during the count in sends nothing at all.
    let mut early = rig(&[0], false);
    early.run_to(500);
    early.ctl.stop.store(true, Ordering::Relaxed);
    early.run_to(early.wake + 1);
    assert_eq!((early.state(), early.sent().len()), (State::Stopped, 0));
}

#[test]
fn a_system_that_refuses_the_keys_ends_it_with_the_reason() {
    let mut r = rig(&[0], false);
    r.fail.store(true, Ordering::Relaxed);
    r.run_to(COUNT + 100);
    assert_eq!(r.state(), State::Failed("the system said no".into()));
    assert!(r.state().is_over());
}

#[test]
fn a_long_stall_does_not_send_the_keys_of_the_whole_time_at_once() {
    let mut r = rig(&[0], false);
    r.run_to(COUNT);
    // The computer slept for ten seconds.
    r.now.store(COUNT + 10_000, Ordering::Relaxed);
    r.runner.step(Duration::from_millis(COUNT + 10_000), &r.ctl);
    assert_eq!(r.downs().len(), 1, "only what was due in the time that counts");
    assert_eq!(r.state(), State::Playing);
}

#[test]
fn the_position_is_told_in_ticks_of_the_sheet() {
    let mut r = rig(&[0], false);
    r.run_to(COUNT + 500);
    let tick = r.runner.status().tick;
    assert!((tick - f64::from(BEAT)).abs() < 150.0, "{tick}");
}

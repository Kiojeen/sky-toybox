//! The threads: one that sends the keys, one that learns what the instrument looks like.
//!
//! Neither runs on the UI thread. The one that plays keeps time with the system's monotonic clock,
//! sleeps until just before a press is due and then waits the last moment by yielding, which is
//! what makes the presses fall within a millisecond or two of their time even where the system's
//! sleep is coarse.

use super::detect::{self, Calibration, Probe, Sight};
use super::run::{Control, Runner, Settings, Status, Watch};
use super::schedule::Schedule;
use crate::Pad;
use input::{Fault, KeySender, Look};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Looks at the real screen, at the part where the keys are.
pub struct ScreenWatch {
    look: Box<dyn Look>,
    probe: Probe,
}

impl ScreenWatch {
    pub fn new(look: Box<dyn Look>, probe: Probe) -> Self {
        Self { look, probe }
    }
}

impl Watch for ScreenWatch {
    fn watch(&mut self) -> Result<Sight, Fault> {
        let frame = self.look.grab(Some(self.probe.area()))?;
        Ok(self.probe.look(&frame).sight)
    }
}

/// A sheet being sent. Dropping it stops it.
pub struct Playing {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

impl Playing {
    pub fn start<K: KeySender + 'static, W: Watch + 'static>(schedule: Schedule, keys: K, watch: Option<W>, set: Settings) -> Playing {
        let control = Arc::new(Control::default());
        let c = Arc::clone(&control);
        let thread = thread::Builder::new().name("autoplay".into()).spawn(move || {
            let mut runner = Runner::new(schedule, keys, watch, set);
            let clock = Instant::now();
            while let Some(wake) = runner.step(clock.elapsed(), &c) {
                wait_until(&clock, wake, &c);
            }
        });
        let thread = thread.ok();
        if let Some(t) = &thread {
            control.set_waker(t.thread().clone());
        }
        Playing { control, thread }
    }

    pub fn status(&self) -> Status {
        self.control.status()
    }

    pub fn stop(&self) {
        self.control.end();
    }

    /// Pauses or goes on, by the user's hand.
    pub fn pause(&self, on: bool) {
        self.control.hand.store(on, Ordering::Relaxed);
    }

    /// Tells that a window of the app has the keyboard, which the keys must not go to.
    pub fn focus(&self, on: bool) {
        self.control.focus.store(on, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.control.hand.load(Ordering::Relaxed)
    }

    pub fn control(&self) -> Arc<Control> {
        Arc::clone(&self.control)
    }

    /// Over for any reason.
    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Waits until `wake` on the clock, or until stopped. The last stretch is spent yielding.
fn wait_until(clock: &Instant, wake: Duration, control: &Control) {
    /// What is left to the yielding: more than the oversleep of a system whose timer is coarse.
    const FINISH: Duration = Duration::from_micros(1_500);
    loop {
        let now = clock.elapsed();
        if now >= wake || control.stop.load(Ordering::Relaxed) {
            return;
        }
        let left = wake - now;
        if left > FINISH {
            thread::park_timeout(left - FINISH);
        } else {
            thread::yield_now();
        }
    }
}

/// One look at the screen, to try what was learnt.
pub struct Checking {
    result: Arc<Mutex<Option<Result<Sight, String>>>>,
}

impl Checking {
    pub fn start(look: Box<dyn Look>, probe: Probe) -> Checking {
        let result = Arc::new(Mutex::new(None));
        let r = Arc::clone(&result);
        let spawned = thread::Builder::new().name("checking".into()).spawn(move || {
            let seen = ScreenWatch::new(look, probe).watch().map_err(|f| f.0);
            *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(seen);
        });
        if spawned.is_err() {
            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err("A thread could not be started".into()));
        }
        Checking { result }
    }

    /// `None` until the look is done.
    pub fn result(&self) -> Option<Result<Sight, String>> {
        self.result.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// How far learning is.
#[derive(Clone, Debug, PartialEq)]
pub enum Learn {
    /// A picture will be taken in `left` seconds: the first (instrument shown), then the second
    /// (instrument hidden).
    Counting { step: u8, left: u32 },
    Working,
    Done(Calibration),
    Failed(String),
    Cancelled,
}

/// Takes the two pictures and finds the keys in them.
pub struct Learning {
    state: Arc<Mutex<Learn>>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Learning {
    /// `secs` is the time given before each picture, to bring the game forward and to show or hide
    /// the instrument.
    pub fn start(look: Box<dyn Look>, pad: Pad, secs: u32) -> Learning {
        let state = Arc::new(Mutex::new(Learn::Counting { step: 1, left: secs }));
        let cancel = Arc::new(AtomicBool::new(false));
        let (s, c) = (Arc::clone(&state), Arc::clone(&cancel));
        let thread = thread::Builder::new()
            .name("learning".into())
            .spawn(move || {
                let say = |l: Learn| *s.lock().unwrap_or_else(|e| e.into_inner()) = l;
                let mut look = look;
                // Whole seconds, in steps short enough to notice a cancel.
                let wait = |d: Duration| {
                    let end = Instant::now() + d;
                    while Instant::now() < end && !c.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(20).min(end - Instant::now()));
                    }
                };
                run_learning(look.as_mut(), pad, secs, &c, &say, &wait);
            })
            .ok();
        Learning { state, cancel, thread }
    }

    pub fn state(&self) -> Learn {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Learning {
    fn drop(&mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The steps of learning, with the waiting and the reporting handed in so that a test can run them
/// at once.
fn run_learning(look: &mut dyn Look, pad: Pad, secs: u32, cancel: &AtomicBool, say: &dyn Fn(Learn), wait: &dyn Fn(Duration)) {
    let mut pictures = Vec::with_capacity(2);
    for step in 1..=2u8 {
        for left in (1..=secs).rev() {
            say(Learn::Counting { step, left });
            wait(Duration::from_secs(1));
            if cancel.load(Ordering::Relaxed) {
                return say(Learn::Cancelled);
            }
        }
        match look.grab(None) {
            Ok(f) => pictures.push(f),
            Err(f) => return say(Learn::Failed(f.0)),
        }
    }
    say(Learn::Working);
    let [shown, hidden] = &pictures[..] else { return say(Learn::Failed("The pictures were not taken".into())) };
    say(match detect::learn(shown, hidden, pad) {
        Ok(c) => Learn::Done(c),
        Err(why) => Learn::Failed(why),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoplay::keymap::Keymap;
    use crate::autoplay::schedule::{Part, Plan};
    use crate::autoplay::synth::pair;
    use crate::{BEAT, Layer, Note, Sheet};
    use input::{Frame, Key};
    use std::collections::VecDeque;

    /// A screen that gives the pictures it was given, in turn.
    struct Pictures(VecDeque<Frame>);

    impl Look for Pictures {
        fn grab(&mut self, _: Option<input::Area>) -> Result<Frame, Fault> {
            self.0.pop_front().ok_or_else(|| Fault::new("no more pictures"))
        }
    }

    fn learn_with(frames: Vec<Frame>, cancel_at: Option<u32>) -> Learn {
        let now = Mutex::new(Learn::Working);
        let cancel = AtomicBool::new(false);
        let counted = Mutex::new(0u32);
        let wait = |_: Duration| {
            let mut n = counted.lock().unwrap();
            *n += 1;
            if Some(*n) == cancel_at {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        run_learning(&mut Pictures(frames.into()), Pad::Fifteen, 3, &cancel, &|l| *now.lock().unwrap() = l, &wait);
        now.into_inner().unwrap()
    }

    #[test]
    fn learning_takes_two_pictures_and_finds_the_keys() {
        let (shown, hidden) = pair(Pad::Fifteen, 3);
        match learn_with(vec![shown, hidden], None) {
            Learn::Done(c) => assert_eq!(c.cells.len(), 15),
            other => panic!("{other:?}"),
        }
        // In the wrong order the first picture has no keys to measure, which is told as such.
        let (shown, hidden) = pair(Pad::Fifteen, 3);
        assert!(matches!(learn_with(vec![hidden, shown], None), Learn::Failed(w) if w.contains("hardly differ")));
    }

    #[test]
    fn learning_says_why_it_failed_and_can_be_cancelled() {
        let (shown, _) = pair(Pad::Fifteen, 3);
        assert!(matches!(learn_with(vec![shown.clone(), shown.clone()], None), Learn::Failed(w) if w.contains("Nothing changed")));
        assert!(matches!(learn_with(vec![shown], None), Learn::Failed(w) if w.contains("no more pictures")));
        let (shown, hidden) = pair(Pad::Fifteen, 3);
        assert_eq!(learn_with(vec![shown, hidden], Some(2)), Learn::Cancelled);
    }

    #[test]
    fn one_look_can_be_tried() {
        let (shown, hidden) = pair(Pad::Fifteen, 3);
        let cal = detect::learn(&shown, &hidden, Pad::Fifteen).unwrap();
        let check = |f: Frame| {
            let c = Checking::start(Box::new(Whole(f)), Probe::new(&cal, Pad::Fifteen).unwrap());
            for _ in 0..500 {
                if let Some(r) = c.result() {
                    return r;
                }
                thread::sleep(Duration::from_millis(4));
            }
            panic!("no answer");
        };
        let (a, b) = pair(Pad::Fifteen, 11);
        assert_eq!((check(a), check(b)), (Ok(Sight::Shown), Ok(Sight::Hidden)));
    }

    #[test]
    fn the_screen_is_looked_at_where_the_keys_are() {
        let (shown, hidden) = pair(Pad::Fifteen, 3);
        let cal = detect::learn(&shown, &hidden, Pad::Fifteen).unwrap();
        let probe = Probe::new(&cal, Pad::Fifteen).unwrap();
        let (a, b) = pair(Pad::Fifteen, 9);
        let look = |f: Frame| ScreenWatch::new(Box::new(Whole(f)), Probe::new(&cal, Pad::Fifteen).unwrap());
        assert_eq!(look(a).watch(), Ok(Sight::Shown));
        assert_eq!(look(b).watch(), Ok(Sight::Hidden));
        assert!(probe.area().w < 640, "only the part with the keys is taken");
    }

    /// A screen that is one picture, cut to what is asked for.
    struct Whole(Frame);

    impl Look for Whole {
        fn grab(&mut self, area: Option<input::Area>) -> Result<Frame, Fault> {
            match area {
                Some(a) => self.0.crop(a).ok_or_else(|| Fault::new("off the screen")),
                None => Ok(self.0.clone()),
            }
        }
    }

    struct Noted(Arc<Mutex<Vec<(Instant, Vec<(Key, bool)>)>>>);

    impl KeySender for Noted {
        fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault> {
            self.0.lock().unwrap().push((Instant::now(), changes.to_vec()));
            Ok(())
        }
    }

    struct Never;

    impl Watch for Never {
        fn watch(&mut self) -> Result<Sight, Fault> {
            Ok(Sight::Shown)
        }
    }

    /// The real thread and the real clock: presses fall where the sheet puts them.
    #[test]
    fn the_thread_keeps_time() {
        let mut layer = Layer::default();
        // A note every eighth of a second at 120 beats a minute, on four keys, for about 1.5 seconds.
        layer.notes = (0..12).map(|i| Note::new(i * BEAT / 4, (i % 4) as u8, BEAT / 4)).collect();
        let mut sheet = Sheet { layers: vec![layer], ..Sheet::default() };
        sheet.settle();
        let schedule = Schedule::build(&sheet, &[Part { layer: 0, pad: Pad::Fifteen, sustains: false }], &Keymap::default(), Plan::default());
        let want: Vec<u64> = schedule.events.iter().filter(|e| e.down).map(|e| e.at).collect();
        let log = Arc::new(Mutex::new(Vec::new()));
        let set = Settings { count_in: Duration::ZERO, ..Settings::default() };
        let start = Instant::now();
        let play = Playing::start(schedule, Noted(Arc::clone(&log)), None::<Never>, set);
        while !play.is_over() {
            assert!(start.elapsed() < Duration::from_secs(10), "it never ended");
            thread::sleep(Duration::from_millis(10));
        }
        let log = log.lock().unwrap();
        let downs: Vec<Duration> = log.iter().filter(|(_, b)| b.iter().any(|k| k.1)).map(|(t, _)| t.duration_since(start)).collect();
        assert_eq!(downs.len(), want.len());
        // Times are from the first call of the thread, which is a little after `start`.
        let skew = downs[0].as_secs_f64() - want[0] as f64 / 1e6;
        let worst = downs.iter().zip(&want).map(|(d, w)| (d.as_secs_f64() - *w as f64 / 1e6 - skew).abs()).fold(0.0, f64::max);
        eprintln!("worst press was {:.2} ms off", worst * 1000.0);
        assert!(worst < 0.03, "{worst}");
        assert_eq!(play.status().state, super::super::run::State::Done);
    }

    #[test]
    fn dropping_it_lets_go_of_the_keys() {
        let mut layer = Layer::default();
        layer.notes = vec![Note::new(0, 0, BEAT * 20)];
        let sheet = Sheet { layers: vec![layer], ..Sheet::default() };
        let schedule = Schedule::build(&sheet, &[Part { layer: 0, pad: Pad::Fifteen, sustains: true }], &Keymap::default(), Plan::default());
        let log = Arc::new(Mutex::new(Vec::new()));
        let play = Playing::start(schedule, Noted(Arc::clone(&log)), None::<Never>, Settings { count_in: Duration::ZERO, ..Settings::default() });
        thread::sleep(Duration::from_millis(200));
        assert!(!play.is_over());
        drop(play);
        let log = log.lock().unwrap();
        let last = log.last().unwrap();
        assert_eq!(last.1, [(Key::Y, false)], "the held key was let go");
    }
}

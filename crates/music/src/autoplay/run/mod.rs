//! Sending a schedule, and stopping while the instrument is not there.
//!
//! [`Runner`] is a state machine that knows nothing of threads or the system: it is told the time,
//! given something that sends keys and something that tells whether the instrument is shown, and
//! says when it wants to be called next. That makes every case testable with a fake clock.
//!
//! The rules:
//!
//! * Nothing is sent during the count in, which is the time to click the game's window.
//! * Nothing is sent unless the instrument is seen (when it is being watched), the user has not
//!   paused by hand, and none of the app's own windows has the keyboard, which would take the keys.
//! * It stops the moment one of these stops holding, lets go of every key, and keeps its place. The
//!   clock of the sheet does not run meanwhile, so the music goes on where it was.
//! * It begins again only after the instrument was seen twice in a row, so a flicker does not
//!   restart it, while one picture without the instrument is enough to stop it.

use super::detect::Sight;
use super::schedule::Schedule;
use input::{Fault, Key, KeySender};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Tells whether the instrument is on the screen.
pub trait Watch: Send {
    fn watch(&mut self) -> Result<Sight, Fault>;
}

impl<T: Watch + ?Sized> Watch for Box<T> {
    fn watch(&mut self) -> Result<Sight, Fault> {
        (**self).watch()
    }
}

/// How the runner behaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Time to bring the game's window to the front before anything is sent.
    pub count_in: Duration,
    /// Time between two looks at the screen.
    pub look_every: Duration,
    /// How many looks in a row must show the instrument before sending goes on after a stop.
    pub resume_after: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self { count_in: Duration::from_secs(5), look_every: Duration::from_millis(250), resume_after: 2 }
    }
}

/// Longest time that counts as having passed between two calls. After a longer one the computer
/// was asleep or the thread starved, and the keys of the whole time must not come at once.
pub const MOST_STALL: Duration = Duration::from_millis(200);
/// How often the status is brought up to date even when nothing else is due.
const TICK: Duration = Duration::from_millis(100);

/// Why nothing is being sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The user paused it.
    ByHand,
    /// A window of the app has the keyboard, so the keys would go to it and not to the game.
    AppHasFocus,
    /// The instrument is not on the screen.
    NotShown,
    /// Part of the instrument is covered.
    Covered,
    /// The screen could not be looked at.
    NoPicture(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    CountIn { left: Duration },
    Playing,
    /// Not sending. `started` tells whether any key was sent before, which tells waiting from
    /// pausing.
    Held { why: Why, started: bool },
    /// The last key was sent.
    Done,
    Stopped,
    Failed(String),
}

impl State {
    /// Over, for whatever reason.
    pub fn is_over(&self) -> bool {
        matches!(self, State::Done | State::Stopped | State::Failed(_))
    }
}

/// What is shown to the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub state: State,
    /// Where in the sheet it is, in ticks.
    pub tick: f64,
    /// Notes sent so far.
    pub notes: usize,
    /// What the last look found, if the screen is watched.
    pub seen: Option<Sight>,
}

/// What the user and the app tell the runner, and what it tells back. Shared between threads.
pub struct Control {
    /// Ends it. It lets go of every key first.
    pub stop: AtomicBool,
    /// The user paused it.
    pub hand: AtomicBool,
    /// A window of the app has the keyboard.
    pub focus: AtomicBool,
    status: Mutex<Status>,
    /// The thread that sends, so that a stop does not wait for its next sleep to end.
    waker: Mutex<Option<std::thread::Thread>>,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            stop: AtomicBool::new(false),
            hand: AtomicBool::new(false),
            focus: AtomicBool::new(false),
            status: Mutex::new(Status { state: State::CountIn { left: Duration::ZERO }, tick: 0.0, notes: 0, seen: None }),
            waker: Mutex::new(None),
        }
    }
}

impl Control {
    /// Where to wake the sending thread.
    pub(super) fn set_waker(&self, t: std::thread::Thread) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
    }

    /// Ends the run, from any thread.
    pub fn end(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            t.unpark();
        }
    }

    /// Pauses or goes on, from any thread.
    pub fn hold(&self, on: bool) {
        self.hand.store(on, std::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            t.unpark();
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn publish(&self, s: Status) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = s;
    }
}

pub struct Runner<K: KeySender, W: Watch> {
    keys: K,
    watch: Option<W>,
    schedule: Schedule,
    set: Settings,
    state: State,
    /// When the first call was.
    t0: Option<Duration>,
    /// Index of the next event.
    next: usize,
    /// Microseconds of the schedule that have been played.
    pos: u64,
    /// Time of the last call that played.
    last: Duration,
    playing: bool,
    started: bool,
    held: Vec<Key>,
    /// Downs sent, which is the notes.
    sent: usize,
    last_look: Option<Duration>,
    /// Looks in a row that showed the instrument.
    good: u8,
    /// What the last look made of it: nothing is sent while this is `Some`.
    block: Option<Why>,
    seen: Option<Sight>,
}

impl<K: KeySender, W: Watch> Runner<K, W> {
    /// `watch` is `None` when the screen is not looked at, and then only the user stops it.
    pub fn new(schedule: Schedule, keys: K, watch: Option<W>, set: Settings) -> Self {
        let watch_on = watch.is_some();
        Self {
            keys,
            watch,
            schedule,
            set,
            state: State::CountIn { left: set.count_in },
            t0: None,
            next: 0,
            pos: 0,
            last: Duration::ZERO,
            playing: false,
            started: false,
            held: Vec::new(),
            sent: 0,
            last_look: None,
            good: 0,
            // Until the screen was looked at nothing is known of the instrument.
            block: watch_on.then_some(Why::NotShown),
            seen: None,
        }
    }

    pub fn status(&self) -> Status {
        Status { state: self.state.clone(), tick: self.schedule.tick_at(self.pos), notes: self.sent, seen: self.seen }
    }

    /// Does what is due at `now`, which is the time since some fixed moment and never goes back.
    /// Returns when to be called again, or `None` once it is over.
    pub fn step(&mut self, now: Duration, ctl: &Control) -> Option<Duration> {
        let next = self.run(now, ctl);
        ctl.publish(self.status());
        next
    }

    fn run(&mut self, now: Duration, ctl: &Control) -> Option<Duration> {
        let t0 = *self.t0.get_or_insert(now);
        if self.state.is_over() {
            return None;
        }
        if ctl.stop.load(Ordering::Relaxed) {
            self.end(State::Stopped);
            return None;
        }
        let go = t0 + self.set.count_in;
        if now < go {
            self.state = State::CountIn { left: go - now };
            return Some(go.min(now + TICK));
        }

        let why = self.gate(now, ctl);
        match why {
            Some(why) => {
                if self.playing {
                    self.playing = false;
                    if !self.release() {
                        return None;
                    }
                }
                self.state = State::Held { why, started: self.started };
            }
            None => {
                if !self.playing {
                    // The clock of the sheet starts again from here.
                    self.playing = true;
                    self.last = now;
                }
                self.started = true;
                self.state = State::Playing;
                if !self.play(now) {
                    return None;
                }
            }
        }

        let mut wake = now + TICK;
        if self.watch.is_some() {
            wake = wake.min(self.last_look.map_or(now, |l| l + self.set.look_every));
        }
        if self.playing && let Some(e) = self.schedule.events.get(self.next) {
            wake = wake.min(now + Duration::from_micros(e.at.saturating_sub(self.pos)));
        }
        Some(wake.max(now))
    }

    /// Why nothing should be sent now, looking at the screen when it is time to.
    fn gate(&mut self, now: Duration, ctl: &Control) -> Option<Why> {
        if let Some(watch) = &mut self.watch
            && self.last_look.is_none_or(|l| now >= l + self.set.look_every)
        {
            self.last_look = Some(now);
            match watch.watch() {
                Ok(sight) => {
                    self.seen = Some(sight);
                    if sight == Sight::Shown {
                        // The first time there was no stop to flicker from.
                        self.good = if self.started { self.good.saturating_add(1) } else { self.set.resume_after };
                        if self.good >= self.set.resume_after || self.playing {
                            self.block = None;
                        }
                    } else {
                        self.good = 0;
                        self.block = Some(if sight == Sight::Partly { Why::Covered } else { Why::NotShown });
                    }
                }
                Err(f) => {
                    self.seen = None;
                    self.good = 0;
                    self.block = Some(Why::NoPicture(f.0));
                }
            }
        }
        if ctl.hand.load(Ordering::Relaxed) {
            Some(Why::ByHand)
        } else if ctl.focus.load(Ordering::Relaxed) {
            Some(Why::AppHasFocus)
        } else {
            self.block.clone()
        }
    }

    /// Sends what is due and ends when the last key was let go.
    fn play(&mut self, now: Duration) -> bool {
        let passed = (now.saturating_sub(self.last)).min(MOST_STALL);
        self.last = now;
        self.pos += passed.as_micros() as u64;
        let from = self.next;
        while self.schedule.events.get(self.next).is_some_and(|e| e.at <= self.pos) {
            self.next += 1;
        }
        if self.next > from {
            let batch: Vec<(Key, bool)> = self.schedule.events[from..self.next].iter().map(|e| (e.key, e.down)).collect();
            if let Err(f) = self.keys.send(&batch) {
                self.held.clear();
                self.state = State::Failed(f.0);
                return false;
            }
            for (key, down) in batch {
                if down {
                    self.sent += 1;
                    self.held.push(key);
                } else if let Some(i) = self.held.iter().position(|k| *k == key) {
                    self.held.swap_remove(i);
                }
            }
        }
        if self.next >= self.schedule.events.len() {
            self.end(State::Done);
            return false;
        }
        true
    }

    /// Lets go of every key that is down. `false` if that failed, which ends it.
    fn release(&mut self) -> bool {
        if self.held.is_empty() {
            return true;
        }
        let ups: Vec<(Key, bool)> = self.held.drain(..).map(|k| (k, false)).collect();
        match self.keys.send(&ups) {
            Ok(()) => true,
            Err(f) => {
                self.state = State::Failed(f.0);
                false
            }
        }
    }

    fn end(&mut self, state: State) {
        let released = self.release();
        if released || state == State::Stopped {
            self.state = state;
        }
        self.playing = false;
    }
}

#[cfg(test)]
mod tests;

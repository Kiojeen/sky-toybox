//! Playing sound. The app has one [`Player`]; every section uses the same one, so there is one
//! output stream and never two things at once.
//!
//! It holds two sources. [`Player::sound`] is a single sound with live effects, in source
//! frames, for the Audio section. [`Player::mix`] is a film's [`Mix`], in seconds. Starting one
//! pauses the other, and each keeps its own place.
//!
//! [`Player::bed`] is a third lane for one track that goes round behind the others, such as the
//! music of a level. It never stops the decks and they never stop it.
//!
//! [`Player::set_live`] puts an instrument on top of both. While [`Player::hold`] is on, the output
//! stays open with a short buffer, so that a key is heard as soon as the device allows.
//!
//! The output opens when something first plays and closes after a few quiet seconds. Calls never
//! wait for it: they only leave a note for the thread that owns the stream. Positions are where
//! the ear is, with the device's delay taken off, and run smoothly between two callbacks.

mod bed;
mod desk;
mod live;
mod output;
#[cfg(target_os = "android")]
mod quick;
#[cfg(target_os = "ios")]
mod session;
mod shared;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crate::bank::Pcm;
use crate::dsp::FxSettings;
use crate::mix::{Mix, RATE};

use desk::Cmd;
pub use live::Live;
use output::Order;
use shared::{Shared, Wish};
pub use shared::{Clock, Mark, SCOPE_LEN, Scope};

/// What is known about the output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The device last opened and its rate, such as "Speakers, 48 kHz".
    pub device: Option<String>,
    /// Why nothing can be heard. Playing goes on in silence, so positions still move.
    pub problem: Option<String>,
}

/// The app's sound output. Cloning gives another handle to the same one.
#[derive(Clone)]
pub struct Player {
    pub sound: SoundDeck,
    pub mix: MixDeck,
    pub bed: BedDeck,
    line: Arc<Line>,
}

struct Line {
    shared: Arc<Shared>,
    status: Arc<Mutex<Status>>,
    /// `None` only while the last handle is being dropped.
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Line {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Line {
    fn send(&self, cmd: Cmd) {
        self.order(Order::Pass(Box::new(cmd)));
    }

    fn order(&self, order: Order) {
        if let Some(tx) = &self.orders {
            let _ = tx.send(order);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    /// Plays through the system's default output, which is not touched before something plays.
    pub fn new() -> Self {
        Self::with(false)
    }

    /// Never opens a device, but keeps time as if it had: for tests.
    pub fn silent() -> Self {
        Self::with(true)
    }

    fn with(silent: bool) -> Self {
        let shared = Arc::new(Shared::default());
        let status = Arc::new(Mutex::new(Status::default()));
        let (tx, rx) = channel();
        let (s, st) = (Arc::clone(&shared), Arc::clone(&status));
        let thread = std::thread::Builder::new().name("sound output".into()).spawn(move || output::Control::new(s, st, silent).run(&rx));
        if let Err(e) = &thread {
            lock(&status).problem = Some(format!("The sound output cannot be started: {e}"));
        }
        let line = Arc::new(Line { shared, status, orders: Some(tx), thread: thread.ok() });
        Self {
            sound: SoundDeck { line: Arc::clone(&line), wish: Arc::default() },
            mix: MixDeck { line: Arc::clone(&line), wish: Arc::default() },
            bed: BedDeck { line: Arc::clone(&line), playing: Arc::default() },
            line,
        }
    }

    pub fn status(&self) -> Status {
        lock(&self.line.status).clone()
    }

    /// 1 is as loud as the sound is; at most 2.
    pub fn volume(&self) -> f32 {
        self.line.shared.volume()
    }

    /// Cheap enough for every frame.
    pub fn set_volume(&self, v: f32) {
        self.line.shared.volume.store(v.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    /// Loudest sample of each channel since the last call, after the volume. Above 1 means the
    /// output was clipped.
    pub fn take_peaks(&self) -> [f32; 2] {
        [0, 1].map(|c: usize| f32::from_bits(self.line.shared.meter[c].swap(0, Ordering::Relaxed)))
    }

    /// The latest output, for a spectrum.
    pub fn scope(&self) -> &Scope {
        &self.line.shared.scope
    }

    /// Puts an instrument in, in place of the one before. It gets its notes by a way of its own;
    /// call [`Player::wake`] after sending it some.
    pub fn set_live(&self, live: Box<dyn Live>) {
        self.line.send(Cmd::Live(live));
    }

    /// Puts a second live source in, in place of the one before it, beside the instrument: the
    /// sounds of something that moves, such as footsteps. Call [`Player::wake`] after sending it
    /// some.
    pub fn set_extra(&self, live: Box<dyn Live>) {
        self.line.send(Cmd::Extra(live));
    }

    /// Looks whether the instrument has something to play, and opens the output if it does.
    pub fn wake(&self) {
        self.line.order(Order::Wake);
    }

    /// Keeps the output open and its buffer short, for playing by hand.
    pub fn hold(&self, on: bool) {
        if self.line.shared.hold.swap(on, Ordering::Relaxed) != on {
            self.wake();
        }
    }

    /// The clock that [`Live::add`] and [`Mark::heard`] speak of, in nanoseconds.
    pub fn now(&self) -> u64 {
        self.line.shared.now()
    }

    /// Seconds between the output asking for sound and the sound being heard, as the device tells
    /// it. `None` while it is closed.
    pub fn delay(&self) -> Option<f32> {
        let us = self.line.shared.ahead.load(Ordering::Relaxed);
        (us > 0).then_some(us as f32 * 1e-6)
    }

    /// One of the decks is playing.
    pub fn is_playing(&self) -> bool {
        self.sound.is_playing() || self.mix.is_playing()
    }
}

/// A single sound with live effects. Positions are frames of the sound.
#[derive(Clone)]
pub struct SoundDeck {
    line: Arc<Line>,
    wish: Arc<Mutex<Wish>>,
}

impl SoundDeck {
    /// Notes a transport change and sends it.
    fn transport(&self, playing: bool, pos: f64, cmd: impl FnOnce(u32) -> Cmd) {
        let mut w = lock(&self.wish);
        *w = Wish { serial: w.serial.wrapping_add(1).max(1), playing, pos };
        self.line.send(cmd(w.serial));
    }

    /// Puts a sound in, stopped at its start. Forgets the region and the loop, keeps the effects.
    pub fn load(&self, pcm: Option<Arc<Pcm>>) {
        let peak = pcm.as_ref().map_or(1.0, |p| p.peak());
        self.transport(false, 0.0, |s| Cmd::Load(pcm, peak, s));
    }

    /// Swaps in an edited version, keeping the position and whether it plays.
    pub fn replace(&self, pcm: Arc<Pcm>) {
        let peak = pcm.peak();
        self.line.send(Cmd::Replace(pcm, peak));
    }

    /// From the position, or from the start when that is at the end.
    pub fn play(&self) {
        self.transport(true, self.position(), Cmd::Play);
    }

    pub fn pause(&self) {
        let at = self.position();
        self.transport(false, at, |s| Cmd::Pause(at, s));
    }

    /// Stops and goes to the start of the region or the sound.
    pub fn stop(&self) {
        self.transport(false, self.position(), Cmd::Stop);
    }

    pub fn seek(&self, frame: f64) {
        self.transport(self.is_playing(), frame, |s| Cmd::Seek(frame, s));
    }

    pub fn set_fx(&self, fx: &FxSettings) {
        self.line.send(Cmd::Fx(*fx));
    }

    /// Hear the sound without its effects.
    pub fn set_bypass(&self, on: bool) {
        self.line.send(Cmd::Bypass(on));
    }

    /// Play only these frames.
    pub fn set_region(&self, region: Option<(f64, f64)>) {
        self.line.send(Cmd::Region(region));
    }

    /// Go round these frames.
    pub fn set_loop(&self, frames: Option<(f64, f64)>) {
        self.line.send(Cmd::Loop(frames));
    }

    pub fn is_playing(&self) -> bool {
        lock(&self.wish).playing(&self.line.shared.sound)
    }

    /// The frame that is heard now.
    pub fn position(&self) -> f64 {
        lock(&self.wish).position(&self.line.shared.sound, self.line.shared.now())
    }
}

/// A film's sound. Positions are seconds on its timeline.
#[derive(Clone)]
pub struct MixDeck {
    line: Arc<Line>,
    wish: Arc<Mutex<Wish>>,
}

/// Seconds to mix frames.
fn frames(secs: f64) -> i64 {
    (secs.clamp(0.0, 86_400.0) * f64::from(RATE)).round() as i64
}

impl MixDeck {
    /// Puts a mix in. While playing, the new one takes over within 10 ms without a gap, so a
    /// film can be edited while it runs.
    pub fn set(&self, mix: Arc<Mix>) {
        self.line.send(Cmd::Mix(mix));
    }

    /// Plays `from..to` seconds. `to` is the film's end, not the last sound's: the clock keeps
    /// running through silence. Call it again to jump while playing.
    pub fn play(&self, from: f64, to: f64) {
        let mut w = lock(&self.wish);
        *w = Wish { serial: w.serial.wrapping_add(1).max(1), playing: true, pos: from.max(0.0) };
        self.line.send(Cmd::MixPlay(frames(from), frames(to), w.serial));
    }

    /// Stops where the ear is.
    pub fn pause(&self) {
        let at = self.position();
        let mut w = lock(&self.wish);
        *w = Wish { serial: w.serial.wrapping_add(1).max(1), playing: false, pos: at };
        self.line.send(Cmd::MixPause(frames(at), w.serial));
    }

    /// False once the end is reached, and when the other source takes over.
    pub fn is_playing(&self) -> bool {
        lock(&self.wish).playing(&self.line.shared.mix)
    }

    /// The moment of the film that is heard now: show the picture for this time.
    pub fn position(&self) -> f64 {
        lock(&self.wish).position(&self.line.shared.mix, self.line.shared.now())
    }
}

/// One track that goes round behind everything else. It takes the app's volume like the rest.
#[derive(Clone)]
pub struct BedDeck {
    line: Arc<Line>,
    playing: Arc<AtomicBool>,
}

impl BedDeck {
    /// Puts a track in, silent and at its start; `None` takes it out.
    pub fn load(&self, pcm: Option<Arc<Pcm>>) {
        self.line.send(Cmd::BedLoad(pcm));
    }

    /// Plays from where it is, coming in over `fade` seconds.
    pub fn play(&self, fade: f32) {
        self.playing.store(true, Ordering::Relaxed);
        self.line.send(Cmd::BedPlay(true, fade));
    }

    /// Goes out over `fade` seconds and waits where it is.
    pub fn pause(&self, fade: f32) {
        self.playing.store(false, Ordering::Relaxed);
        self.line.send(Cmd::BedPlay(false, fade));
    }

    /// 0 to 1, on top of the app's volume.
    pub fn set_level(&self, level: f32) {
        self.line.send(Cmd::BedLevel(level));
    }

    /// Goes quiet while something else is heard, and returns after. A track that is ducked is
    /// still asked to play.
    pub fn duck(&self, on: bool) {
        self.line.send(Cmd::BedDuck(on));
    }

    pub fn seek(&self, secs: f64) {
        self.line.send(Cmd::BedSeek(secs.max(0.0)));
    }

    /// Asked to play and not paused. Says nothing about whether it is ducked.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    /// Seconds into the track, as of the last block the output made.
    pub fn position(&self) -> f64 {
        f64::from_bits(self.line.shared.bed.load(Ordering::Relaxed))
    }
}

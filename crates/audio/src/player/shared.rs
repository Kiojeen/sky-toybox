//! What the audio callback tells the rest of the app, without locks.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};
use std::time::Instant;

/// Samples of output kept for the spectrum display.
pub const SCOPE_LEN: usize = 4096;
/// Longest a position is carried on past the last news from the callback, in seconds.
const CARRY_ON: f64 = 0.25;

/// The last [`SCOPE_LEN`] output samples (mono), written by the audio thread.
pub struct Scope {
    buf: Box<[AtomicU32]>,
    write: AtomicUsize,
}

impl Default for Scope {
    fn default() -> Self {
        Self { buf: (0..SCOPE_LEN).map(|_| AtomicU32::new(0)).collect(), write: AtomicUsize::new(0) }
    }
}

impl Scope {
    pub(super) fn push(&self, v: f32) {
        let i = self.write.load(Ordering::Relaxed);
        self.buf[i % SCOPE_LEN].store(v.to_bits(), Ordering::Relaxed);
        self.write.store(i.wrapping_add(1), Ordering::Release);
    }

    /// Copies the newest `out.len()` samples (at most [`SCOPE_LEN`]), oldest first.
    pub fn snapshot(&self, out: &mut [f32]) {
        let end = self.write.load(Ordering::Acquire);
        let n = out.len().min(SCOPE_LEN);
        for (k, o) in out.iter_mut().take(n).enumerate() {
            let i = end.wrapping_sub(n).wrapping_add(k);
            *o = f32::from_bits(self.buf[i % SCOPE_LEN].load(Ordering::Relaxed));
        }
    }
}

/// Where a deck was, and when that was heard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    /// The transport command this belongs to.
    pub serial: u32,
    /// Position of a frame, in the deck's own unit.
    pub pos: f64,
    /// When that frame leaves the speakers, in the nanoseconds of [`super::Player::now`].
    pub heard: u64,
    /// Units per second; 0 when standing still.
    pub speed: f64,
    /// The position has stayed between these since it last jumped.
    pub lo: f64,
    pub hi: f64,
}

impl Mark {
    /// The position at a moment.
    pub fn at(&self, now: u64) -> f64 {
        let dt = (now as f64 - self.heard as f64) * 1e-9;
        (self.pos + self.speed * dt.clamp(-1.0, CARRY_ON)).clamp(self.lo.min(self.hi), self.hi.max(self.lo))
    }
}

/// One [`Mark`] that one thread writes and others read whole. Readers try again when they catch
/// a write in progress; the writer never waits.
#[derive(Default)]
pub struct Clock {
    version: AtomicU32,
    words: [AtomicU64; 6],
}

impl Clock {
    pub fn write(&self, m: Mark) {
        let v = self.version.load(Ordering::Relaxed);
        self.version.store(v.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        let words = [u64::from(m.serial), m.pos.to_bits(), m.heard, m.speed.to_bits(), m.lo.to_bits(), m.hi.to_bits()];
        for (a, w) in self.words.iter().zip(words) {
            a.store(w, Ordering::Relaxed);
        }
        self.version.store(v.wrapping_add(2), Ordering::Release);
    }

    pub fn read(&self) -> Mark {
        loop {
            let v = self.version.load(Ordering::Acquire);
            let w = [0, 1, 2, 3, 4, 5].map(|i: usize| self.words[i].load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if v.is_multiple_of(2) && self.version.load(Ordering::Relaxed) == v {
                let f = f64::from_bits;
                return Mark { serial: w[0] as u32, pos: f(w[1]), heard: w[2], speed: f(w[3]), lo: f(w[4]), hi: f(w[5]) };
            }
            std::hint::spin_loop();
        }
    }
}

/// One source's side of the news.
#[derive(Default)]
pub(super) struct Deck {
    pub clock: Clock,
    /// The transport command whose playing came to an end by itself.
    pub ended: AtomicU32,
}

pub(super) struct Shared {
    pub epoch: Instant,
    pub sound: Deck,
    pub mix: Deck,
    pub scope: Scope,
    /// Peak of each channel since somebody last looked. Above 1 it was clipped.
    pub meter: [AtomicU32; 2],
    pub volume: AtomicU32,
    /// Something is playing, as the callback sees it.
    pub busy: AtomicBool,
    /// The stream is dead and has to be opened again.
    pub broken: AtomicBool,
    /// Keep the stream open and its buffer short.
    pub hold: AtomicBool,
    /// Microseconds until what the callback makes is heard; 0 while there is no stream.
    pub ahead: AtomicU32,
    /// Where the background track is, as seconds in `f64` bits.
    pub bed: AtomicU64,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            sound: Deck::default(),
            mix: Deck::default(),
            scope: Scope::default(),
            meter: Default::default(),
            volume: AtomicU32::new(0.8f32.to_bits()),
            busy: AtomicBool::new(false),
            broken: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            ahead: AtomicU32::new(0),
            bed: AtomicU64::new(0),
        }
    }
}

impl Shared {
    pub fn now(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    /// [`Shared::now`] for another moment.
    pub fn at(&self, t: Instant) -> u64 {
        t.saturating_duration_since(self.epoch).as_nanos() as u64
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    pub fn meet(&self, channel: usize, peak: f32) {
        // Positive floats sort like their bits.
        self.meter[channel].fetch_max(peak.max(0.0).to_bits(), Ordering::Relaxed);
    }
}

/// When blocks are heard, with the jitter of the driver's reports taken out. Sound leaves the
/// device at a steady pace, however unevenly the callbacks come, and the picture follows this.
#[derive(Default)]
pub(super) struct Pace {
    /// Where the next block should start.
    due: Option<u64>,
}

impl Pace {
    /// Share of the difference made up in each block.
    const LEAN: f64 = 0.05;
    /// More than this, in nanoseconds, is a dropout or a changed route: believe it at once.
    const JUMP: f64 = 40e6;

    /// When a block of `secs` starts to be heard, given what the driver says.
    pub fn next(&mut self, said: u64, secs: f64) -> u64 {
        let start = match self.due {
            Some(due) if (said as f64 - due as f64).abs() < Self::JUMP => (due as f64 + (said as f64 - due as f64) * Self::LEAN) as u64,
            _ => said,
        };
        self.due = Some(start + (secs * 1e9) as u64);
        start
    }
}

/// The transport as the app last asked for it. Answers come from here until the callback has
/// caught up, so a button never shows the old state for a moment.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Wish {
    pub serial: u32,
    pub playing: bool,
    pub pos: f64,
}

impl Wish {
    pub fn playing(&self, deck: &Deck) -> bool {
        self.playing && deck.ended.load(Ordering::Acquire) != self.serial
    }

    pub fn position(&self, deck: &Deck, now: u64) -> f64 {
        let m = deck.clock.read();
        if m.serial == self.serial { m.at(now) } else { self.pos }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_the_ear() {
        // The frame at 10.0 is heard at 1 s, at 2 units a second, after a jump to 9.9.
        let m = Mark { serial: 1, pos: 10.0, heard: 1_000_000_000, speed: 2.0, lo: 9.9, hi: 20.0 };
        assert_eq!(m.at(1_000_000_000), 10.0);
        assert!((m.at(1_020_000_000) - 10.04).abs() < 1e-9);
        assert!((m.at(980_000_000) - 9.96).abs() < 1e-9, "before it is heard the older sound still is");
        assert_eq!(m.at(0), 9.9, "never before the jump");
        assert_eq!(m.at(60_000_000_000), 10.5, "a stalled stream does not run on");
    }

    #[test]
    fn jitter_is_smoothed_and_jumps_are_followed() {
        let mut p = Pace::default();
        // Blocks of 10 ms that the driver reports up to 6 ms off.
        let mut last = p.next(1_000_000_000, 0.01);
        for i in 1..200u64 {
            let off = [0, 6, -6, 3, -2][(i % 5) as usize] * 1_000_000i64;
            let said = (1_000_000_000 + i * 10_000_000).saturating_add_signed(off);
            let at = p.next(said, 0.01);
            assert!((at as f64 - last as f64 - 10e6).abs() < 1e6, "steady to a millisecond");
            assert!((at as f64 - (1e9 + i as f64 * 10e6)).abs() < 2e6, "and where it should be");
            last = at;
        }
        assert_eq!(p.next(9_000_000_000, 0.01), 9_000_000_000);
    }

    #[test]
    fn the_clock_is_never_read_half_written() {
        let c = std::sync::Arc::new(Clock::default());
        let w = std::sync::Arc::clone(&c);
        let t = std::thread::spawn(move || {
            for i in 1..200_000u32 {
                let x = f64::from(i);
                w.write(Mark { serial: i, pos: x, heard: u64::from(i), speed: x, lo: x, hi: x });
            }
        });
        while !t.is_finished() {
            let m = c.read();
            let x = f64::from(m.serial);
            assert_eq!((m.pos, m.heard, m.speed, m.lo, m.hi), (x, u64::from(m.serial), x, x, x));
        }
        t.join().unwrap();
    }
}

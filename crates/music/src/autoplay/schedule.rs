//! A sheet as the key presses that play it, with the time of each in microseconds.

use super::keymap::Keymap;
use crate::{Pad, Sheet};
use input::Key;

/// A layer to send: where it is in the sheet, and what its instrument is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub layer: usize,
    pub pad: Pad,
    /// Holding the key holds the note (violin, flute and the like); the others only need a tap.
    pub sustains: bool,
}

/// How the sheet is sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Milliseconds a key stays down for a note that is not held. The game registers a tap, and
    /// a short one keeps notes of a fast passage apart.
    pub tap_ms: u32,
    /// 1 is the sheet's tempo.
    pub speed: f32,
    /// The tick of the sheet to begin at. Notes before it are left out.
    pub from: u32,
}

impl Default for Plan {
    fn default() -> Self {
        Self { tap_ms: 45, speed: 1.0, from: 0 }
    }
}

/// Shortest and longest a tap may be set to, in milliseconds.
pub const TAP: std::ops::RangeInclusive<u32> = 20..=150;
/// Slowest and fastest the sheet may be sent.
pub const SPEED: std::ops::RangeInclusive<f32> = 0.25..=2.0;

/// One key going down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// Microseconds from the start.
    pub at: u64,
    pub key: Key,
    pub down: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    /// By time, a key being let go before one is pressed at the same time.
    pub events: Vec<Press>,
    /// When the last key has been let go.
    pub len: u64,
    pub plan: Plan,
    /// Beats a minute of the sheet, to tell where in it a time is.
    bpm: f32,
    /// Notes sent.
    pub notes: usize,
}

impl Schedule {
    pub fn build(sheet: &Sheet, parts: &[Part], keymap: &Keymap, plan: Plan) -> Schedule {
        let speed = if plan.speed.is_finite() { plan.speed.clamp(*SPEED.start(), *SPEED.end()) } else { 1.0 };
        let plan = Plan { speed, tap_ms: plan.tap_ms.clamp(*TAP.start(), *TAP.end()), ..plan };
        let micros = |ticks: u32| (sheet.secs(f64::from(ticks)) * 1e6 / f64::from(speed)).round() as u64;
        let tap = u64::from(plan.tap_ms) * 1000;

        // Each press, with the time it would like to be held for.
        let mut presses: Vec<(Key, u64, u64)> = Vec::new();
        for part in parts {
            let Some(layer) = sheet.layers.get(part.layer) else { continue };
            for n in layer.notes.iter().filter(|n| n.start >= plan.from) {
                let Some(key) = keymap.key(part.pad, usize::from(n.key)) else { continue };
                let at = micros(n.start - plan.from);
                let held = micros(n.len);
                let want = if part.sustains { held.saturating_sub(15_000).max(tap) } else { tap };
                presses.push((key, at, want));
            }
        }
        // By key and time, to give each press room before the same key is struck again, and to
        // keep one press where two layers play the same key at once.
        presses.sort_by_key(|p| (p.0, p.1));
        let mut events = Vec::with_capacity(presses.len() * 2);
        let mut notes = 0;
        let mut i = 0;
        while i < presses.len() {
            let (key, at, mut want) = presses[i];
            let mut j = i + 1;
            while j < presses.len() && presses[j].0 == key && presses[j].1 == at {
                want = want.max(presses[j].2);
                j += 1;
            }
            // Let go before the key is struck again, with a little time to register it.
            let hold = match presses.get(j).filter(|p| p.0 == key) {
                Some(next) => want.min((next.1 - at).saturating_sub(10_000).max((next.1 - at) / 2)),
                None => want,
            };
            events.push(Press { at, key, down: true });
            events.push(Press { at: at + hold.max(1), key, down: false });
            notes += 1;
            i = j;
        }
        events.sort_by_key(|e| (e.at, e.down));
        let len = events.last().map_or(0, |e| e.at);
        Schedule { events, len, plan, bpm: sheet.bpm, notes }
    }

    /// The tick of the sheet that a time since the start is at.
    pub fn tick_at(&self, micros: u64) -> f64 {
        f64::from(self.plan.from) + micros as f64 / 1e6 * f64::from(self.plan.speed) * f64::from(self.bpm) / 60.0 * f64::from(crate::BEAT)
    }

    /// Seconds of real time it takes.
    pub fn secs(&self) -> f64 {
        self.len as f64 / 1e6
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BEAT, Layer, Note};

    /// 120 beats a minute: a beat is half a second. Two layers of three notes each.
    fn sheet() -> Sheet {
        let mut a = Layer::default();
        a.notes = vec![Note::new(0, 0, BEAT), Note::new(BEAT, 4, BEAT), Note::new(2 * BEAT, 14, BEAT)];
        let mut b = Layer::of("Guitar");
        b.notes = vec![Note::new(0, 7, 2 * BEAT), Note::new(BEAT, 7, BEAT)];
        let mut s = Sheet { layers: vec![a, b], ..Sheet::default() };
        s.settle();
        s
    }

    fn part(layer: usize) -> Part {
        Part { layer, pad: Pad::Fifteen, sustains: false }
    }

    fn downs(s: &Schedule) -> Vec<(u64, Key)> {
        s.events.iter().filter(|e| e.down).map(|e| (e.at, e.key)).collect()
    }

    #[test]
    fn the_notes_of_a_layer_become_presses_at_their_times() {
        let s = Schedule::build(&sheet(), &[part(0)], &Keymap::default(), Plan::default());
        assert_eq!(downs(&s), [(0, Key::Y), (500_000, Key::P), (1_000_000, Key::Slash)]);
        assert_eq!((s.notes, s.events.len()), (3, 6));
        // Each key is let go 45 ms after it went down.
        assert!(s.events.iter().filter(|e| !e.down).all(|e| e.at % 500_000 == 45_000));
        assert_eq!(s.len, 1_045_000);
    }

    #[test]
    fn notes_that_start_together_are_pressed_together_and_layers_are_chosen() {
        let both = Schedule::build(&sheet(), &[part(0), part(1)], &Keymap::default(), Plan::default());
        let first: Vec<_> = both.events.iter().filter(|e| e.at == 0).map(|e| (e.key, e.down)).collect();
        assert_eq!(first, [(Key::Y, true), (Key::K, true)], "a chord is two keys at one time");
        let only_second = Schedule::build(&sheet(), &[part(1)], &Keymap::default(), Plan::default());
        assert!(downs(&only_second).iter().all(|d| d.1 == Key::K));
        assert!(Schedule::build(&sheet(), &[], &Keymap::default(), Plan::default()).is_empty());
        assert!(Schedule::build(&sheet(), &[part(9)], &Keymap::default(), Plan::default()).is_empty(), "a layer that is not there");
    }

    #[test]
    fn two_layers_on_one_key_press_it_once() {
        let mut s = sheet();
        s.layers[1].notes = vec![Note::new(0, 0, 100)];
        let p = Schedule::build(&s, &[part(0), part(1)], &Keymap::default(), Plan::default());
        assert_eq!(downs(&p).iter().filter(|d| d.1 == Key::Y).count(), 1);
    }

    #[test]
    fn speed_and_the_start_change_the_times() {
        let fast = Schedule::build(&sheet(), &[part(0)], &Keymap::default(), Plan { speed: 2.0, ..Plan::default() });
        assert_eq!(downs(&fast), [(0, Key::Y), (250_000, Key::P), (500_000, Key::Slash)]);
        let late = Schedule::build(&sheet(), &[part(0)], &Keymap::default(), Plan { from: BEAT, ..Plan::default() });
        assert_eq!(downs(&late), [(0, Key::P), (500_000, Key::Slash)], "the first note is before the start");
        let mid = Schedule::build(&sheet(), &[part(0)], &Keymap::default(), Plan { from: BEAT / 2, ..Plan::default() });
        assert_eq!(downs(&mid)[0].0, 250_000, "the next note is half a beat, a quarter of a second, away");
        // A time in the schedule is a tick of the sheet again.
        assert!((late.tick_at(500_000) - f64::from(2 * BEAT)).abs() < 1e-6);
        assert!((fast.tick_at(250_000) - f64::from(BEAT)).abs() < 1e-6);
        // Numbers that make no sense are brought back.
        let odd = Schedule::build(&sheet(), &[part(0)], &Keymap::default(), Plan { speed: f32::NAN, tap_ms: 0, from: 0 });
        assert_eq!((odd.plan.speed, odd.plan.tap_ms), (1.0, *TAP.start()));
    }

    #[test]
    fn the_keys_follow_the_bindings_of_the_pad() {
        let mut map = Keymap::default();
        map.set(Pad::Fifteen, 0, Key::Q);
        let s = Schedule::build(&sheet(), &[part(0)], &map, Plan::default());
        assert_eq!(downs(&s)[0].1, Key::Q);
        let drums = Part { layer: 0, pad: Pad::Four, sustains: false };
        // Key 4 does not exist on four keys, nor 14.
        let s = Schedule::build(&sheet(), &[drums], &map, Plan::default());
        assert_eq!(downs(&s), [(0, Key::Y)]);
    }

    #[test]
    fn held_notes_are_held_and_a_key_is_let_go_before_it_is_struck_again() {
        let mut s = sheet();
        s.layers[0].notes = vec![Note::new(0, 0, 2 * BEAT), Note::new(2 * BEAT, 0, BEAT)];
        let held = Schedule::build(&s, &[Part { sustains: true, ..part(0) }], &Keymap::default(), Plan::default());
        let up = held.events.iter().find(|e| !e.down).unwrap().at;
        assert_eq!(up, 1_000_000 - 15_000, "held for the length of the note, a little short");
        // A tap of 150 ms cannot be longer than the time to the next note at a fast speed.
        s.layers[0].notes = vec![Note::new(0, 0, 100), Note::new(100, 0, 100)];
        let fast = Schedule::build(&s, &[part(0)], &Keymap::default(), Plan { tap_ms: 150, ..Plan::default() });
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| fast.events[i]);
        assert!(a.down && !b.down && c.down && !d.down, "down, up, down, up in turn");
        assert!(b.at < c.at, "let go before it is struck again");
        assert!(a.at < b.at);
    }
}

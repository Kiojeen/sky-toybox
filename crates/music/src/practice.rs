//! Playing a layer by hand, with the sheet waiting for the right keys or going on without them.

use crate::sheet::{BEAT, Layer};

/// Notes this close together are one chord.
const TOGETHER: u32 = BEAT / 32;
/// Seconds before and after a note in which its key counts.
pub const NEAR: f64 = 0.15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Coming,
    Hit,
    Missed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub tick: u32,
    pub key: u8,
    pub state: State,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    pub hit: usize,
    pub missed: usize,
    /// Presses that no note asked for.
    pub extra: usize,
    /// Right ones since the last that was not.
    pub row: usize,
    /// Seconds by which keys came late, on average; early is below 0.
    pub late: f64,
}

impl Score {
    /// Share of right keys among all that were asked for or pressed.
    pub fn share(&self) -> Option<f32> {
        let all = self.hit + self.missed + self.extra;
        (all > 0).then(|| self.hit as f32 / all as f32)
    }
}

/// A layer, or a stretch of it, to be played by hand.
#[derive(Clone, Debug, Default)]
pub struct Lesson {
    targets: Vec<Target>,
    /// The sheet waits for the right key.
    pub waits: bool,
    /// The first target that is still coming.
    at: usize,
    score: Score,
}

/// What a press was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Struck {
    Right,
    Wrong,
    /// Between the notes, with nothing near: while the sheet waits, or before it has begun.
    Beside,
}

impl Lesson {
    pub fn new(layer: &Layer, range: Option<(u32, u32)>, waits: bool) -> Self {
        let (a, b) = range.unwrap_or((0, u32::MAX));
        let targets = layer.within(a, b).iter().map(|n| Target { tick: n.start, key: n.key, state: State::Coming }).collect();
        Self { targets, waits, ..Self::default() }
    }

    pub fn score(&self) -> &Score {
        &self.score
    }

    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    /// Starts over from a tick. Notes before it are not asked for.
    pub fn begin(&mut self, from: f64) {
        self.score = Score::default();
        self.again(from);
    }

    /// Goes round: the notes come again and the score goes on.
    pub fn again(&mut self, from: f64) {
        self.targets.iter_mut().for_each(|t| t.state = State::Coming);
        self.at = self.targets.partition_point(|t| f64::from(t.tick) < from - 1.0);
    }

    /// The chord that is next.
    fn chord(&self) -> std::ops::Range<usize> {
        let Some(first) = self.targets.get(self.at) else { return self.at..self.at };
        let end = self.at + self.targets[self.at..].partition_point(|t| t.tick <= first.tick + TOGETHER);
        self.at..end
    }

    /// Where the sheet has to wait.
    pub fn gate(&self) -> Option<u32> {
        self.targets.get(self.at).filter(|_| self.waits).map(|t| t.tick)
    }

    pub fn done(&self) -> bool {
        self.at >= self.targets.len()
    }

    /// Whether the sheet stands still for this chord.
    pub fn waiting(&self, pos: f64) -> bool {
        self.gate().is_some_and(|g| pos >= f64::from(g) - 1.0)
    }

    /// Takes a key that was pressed when the sheet was at `pos`. `second` is how many ticks a
    /// second has.
    pub fn press(&mut self, key: u8, pos: f64, second: f64) -> Struck {
        let found = if self.waits {
            // Up to a beat ahead, so that nobody has to wait for the sheet in a run.
            let near = self.targets.get(self.at).is_some_and(|t| pos > f64::from(t.tick) - f64::from(BEAT));
            if !near {
                return Struck::Beside;
            }
            self.chord().find(|i| self.targets[*i].key == key && self.targets[*i].state == State::Coming)
        } else {
            let off = |i: &usize| (f64::from(self.targets[*i].tick) - pos).abs();
            let from = self.targets.partition_point(|t| f64::from(t.tick) < pos - NEAR * second);
            let to = self.targets.partition_point(|t| f64::from(t.tick) <= pos + NEAR * second);
            (from..to).filter(|i| self.targets[*i].key == key && self.targets[*i].state == State::Coming).min_by(|a, b| off(a).total_cmp(&off(b)))
        };
        let Some(i) = found else {
            self.score.extra += 1;
            self.score.row = 0;
            return Struck::Wrong;
        };
        self.targets[i].state = State::Hit;
        self.score.hit += 1;
        self.score.row += 1;
        let late = (pos - f64::from(self.targets[i].tick)) / second.max(1.0);
        self.score.late += (late - self.score.late) / self.score.hit as f64;
        while self.targets.get(self.at).is_some_and(|t| t.state != State::Coming) {
            self.at += 1;
        }
        // In a chord that is not complete, the first missing note is not always the first.
        Struck::Right
    }

    /// Keeps up with the sheet: what has gone by without its key is missed.
    pub fn heard(&mut self, pos: f64, second: f64) {
        if self.waits {
            return;
        }
        while let Some(t) = self.targets.get_mut(self.at).filter(|t| t.state != State::Coming || f64::from(t.tick) < pos - NEAR * second) {
            if t.state == State::Coming {
                t.state = State::Missed;
                self.score.missed += 1;
                self.score.row = 0;
            }
            self.at += 1;
        }
    }

    /// The notes still to come within `ahead` ticks: key, and ticks until it is due.
    pub fn coming(&self, pos: f64, ahead: f64) -> impl Iterator<Item = (u8, f64)> {
        let rest = self.targets.get(self.at..).unwrap_or_default();
        rest.iter().take_while(move |t| f64::from(t.tick) <= pos + ahead).filter(|t| t.state == State::Coming).map(move |t| (t.key, f64::from(t.tick) - pos))
    }

    /// Keys of the next chord that are still to be pressed.
    pub fn next(&self) -> impl Iterator<Item = u8> {
        self.chord().map(|i| &self.targets[i]).filter(|t| t.state == State::Coming).map(|t| t.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Note;

    fn layer() -> Layer {
        Layer { notes: [(0, 0), (960, 2), (962, 4), (1_920, 7), (2_880, 2)].map(|(t, k)| Note::new(t, k, 480)).to_vec(), ..Layer::default() }
    }

    #[test]
    fn the_sheet_waits_for_every_key_of_a_chord() {
        let mut l = Lesson::new(&layer(), None, true);
        l.begin(0.0);
        assert_eq!((l.gate(), l.waiting(0.0), l.next().collect::<Vec<_>>()), (Some(0), true, vec![0]));
        assert_eq!(l.press(5, 0.0, 1_920.0), Struck::Wrong);
        assert_eq!(l.press(0, 0.0, 1_920.0), Struck::Right);
        assert_eq!((l.gate(), l.next().collect::<Vec<_>>()), (Some(960), vec![2, 4]));
        // Later keys first; it still waits for the other.
        assert_eq!(l.press(4, 500.0, 1_920.0), Struck::Right);
        assert_eq!((l.gate(), l.next().collect::<Vec<_>>()), (Some(960), vec![2]));
        assert_eq!(l.press(4, 960.0, 1_920.0), Struck::Wrong);
        assert_eq!(l.press(2, 960.0, 1_920.0), Struck::Right);
        assert_eq!(l.gate(), Some(1_920));
        // Far too early for the next.
        assert_eq!(l.press(7, 900.0, 1_920.0), Struck::Beside);
        l.press(7, 1_920.0, 1_920.0);
        l.press(2, 2_880.0, 1_920.0);
        assert!(l.done() && l.gate().is_none());
        assert_eq!((l.score().hit, l.score().extra, l.score().missed), (5, 2, 0));
    }

    #[test]
    fn the_sheet_goes_on_and_counts() {
        let mut l = Lesson::new(&layer(), None, false);
        l.begin(0.0);
        let second = 1_920.0;
        assert_eq!(l.press(0, 96.0, second), Struck::Right);
        l.heard(700.0, second);
        assert_eq!(l.press(4, 900.0, second), Struck::Right);
        assert_eq!(l.press(4, 910.0, second), Struck::Wrong);
        l.heard(1_500.0, second);
        assert_eq!((l.score().missed, l.score().row, l.targets()[1].state), (1, 0, State::Missed));
        assert_eq!(l.coming(1_500.0, 500.0).collect::<Vec<_>>(), [(7, 420.0)]);
        l.heard(9_000.0, second);
        assert!(l.done());
        let s = l.score();
        assert_eq!((s.hit, s.missed, s.extra), (2, 3, 1));
        assert!((s.late - 0.5 * (0.05 - 62.0 / 1_920.0)).abs() < 1e-9 && s.share().unwrap() > 0.33);
    }

    #[test]
    fn a_stretch_goes_round() {
        let mut l = Lesson::new(&layer(), Some((960, 2_000)), true);
        l.begin(960.0);
        for k in [2, 4, 7] {
            assert_eq!(l.press(k, 1_900.0, 1_920.0), Struck::Right);
        }
        assert!(l.done());
        l.again(960.0);
        assert_eq!((l.gate(), l.score().hit), (Some(960), 3));
        l.begin(1_920.0);
        assert_eq!((l.gate(), l.score().hit), (Some(1_920), 0));
    }
}

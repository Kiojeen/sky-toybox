//! Time onto a grid, and lengths into the values that can be written.

use std::collections::{BTreeMap, BTreeSet};

use super::{Base, Value};
use crate::sheet::BEAT;

/// The finest straight step, a 32nd.
pub const FINE: u32 = BEAT / 8;
/// The finest step of a beat in triplets, a sixteenth of a triplet.
pub const TRIPLE: u32 = BEAT / 6;

/// Parts a beat may be cut into, coarsest first, with how far off in ticks a note may be for that
/// to be good enough. The last always is.
const CUTS: [(u32, u32); 6] = [(1, BEAT / 16), (2, BEAT / 16), (3, BEAT / 24), (4, BEAT / 16), (6, BEAT / 32), (8, BEAT)];

/// How the beats of a sheet are divided: 32nds, or sixteenth triplets where its notes say so.
#[derive(Default)]
pub struct Grid {
    triplets: BTreeSet<u32>,
    cuts: BTreeMap<u32, u32>,
}

impl Grid {
    /// Looks at where notes start and picks for each beat the coarsest division that holds them.
    pub fn read(starts: impl Iterator<Item = u32>) -> Self {
        let mut beats: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for t in starts {
            beats.entry(t / BEAT).or_default().push(t % BEAT);
        }
        let mut grid = Self::default();
        for (beat, at) in beats {
            let off = |cut: u32| {
                let step = BEAT / cut;
                at.iter().map(|&t| t.abs_diff((t + step / 2) / step * step)).max().unwrap_or(0)
            };
            let cut = CUTS.iter().find(|c| off(c.0) <= c.1).map_or(8, |c| c.0);
            grid.cuts.insert(beat, cut);
            if cut.is_multiple_of(3) {
                grid.triplets.insert(beat);
            }
        }
        grid
    }

    pub fn is_triplet(&self, beat: u32) -> bool {
        self.triplets.contains(&beat)
    }

    fn step(&self, beat: u32) -> u32 {
        if self.is_triplet(beat) { TRIPLE } else { FINE }
    }

    /// The nearest point of the grid for the start of a note.
    pub fn start(&self, t: u32) -> u32 {
        let beat = t / BEAT;
        let step = self.cuts.get(&beat).map_or_else(|| self.step(beat), |c| BEAT / c);
        beat * BEAT + (t % BEAT + step / 2) / step * step
    }

    /// The nearest point of the grid for the end of a note that starts at `from`, one step after it
    /// at least. Ends are only as fine as a sixteenth, unless the beat is finer.
    pub fn end(&self, t: u32, from: u32) -> u32 {
        let beat = t / BEAT;
        let step = if self.is_triplet(beat) { TRIPLE } else if self.cuts.get(&beat) == Some(&8) { FINE } else { BEAT / 4 };
        let at = beat * BEAT + (t % BEAT + step / 2) / step * step;
        at.max(from + self.step(from / BEAT))
    }
}

/// A piece of a note or rest that is written as one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start: u32,
    pub len: u32,
    pub value: Value,
}

const STRAIGHT: [(u32, Base, u8); 10] = [
    (BEAT * 4, Base::Whole, 0),
    (BEAT * 3, Base::Half, 1),
    (BEAT * 2, Base::Half, 0),
    (BEAT * 3 / 2, Base::Quarter, 1),
    (BEAT, Base::Quarter, 0),
    (BEAT * 3 / 4, Base::Eighth, 1),
    (BEAT / 2, Base::Eighth, 0),
    (BEAT * 3 / 8, Base::Sixteenth, 1),
    (BEAT / 4, Base::Sixteenth, 0),
    (BEAT / 8, Base::ThirtySecond, 0),
];

const IN_THREE: [(u32, Base); 3] = [(BEAT * 2 / 3, Base::Quarter), (BEAT / 3, Base::Eighth), (BEAT / 6, Base::Sixteenth)];

/// Cuts a stretch of a bar into values that keep the beats visible. `at` is from the start of the
/// bar, which starts `bar` ticks into the sheet; `beats` is what a bar holds.
pub fn split(grid: &Grid, bar: u32, at: u32, len: u32, beats: u8, rest: bool) -> Vec<Piece> {
    let mut out = Vec::new();
    let (mut at, end) = (at, at + len);
    while at < end {
        let left = end - at;
        let beat = (bar + at) / BEAT;
        let inside = at % BEAT;
        let piece = if grid.is_triplet(beat) && (inside != 0 || left < BEAT) {
            let room = left.min(BEAT - inside);
            IN_THREE.iter().find(|v| v.0 <= room && (!rest || inside.is_multiple_of(v.0))).map(|&(len, base)| (len, Value { base, dots: 0, triplet: true }))
        } else {
            STRAIGHT.iter().find(|&&(v, _, dots)| v <= left && fits(grid, bar, at, v, dots, beats, rest, v == left)).map(|&(len, base, dots)| (len, Value { base, dots, triplet: false }))
        };
        // Not reached with times that are on the grid.
        let (len, value) = piece.unwrap_or((left, Value { base: Base::ThirtySecond, dots: 0, triplet: false }));
        out.push(Piece { start: at, len, value });
        at += len;
    }
    out
}

/// Whether a value of `v` ticks may start `at`; `ends` says that it is all that is left.
#[allow(clippy::too_many_arguments)]
fn fits(grid: &Grid, bar: u32, at: u32, v: u32, dots: u8, beats: u8, rest: bool, ends: bool) -> bool {
    let inside = at % BEAT;
    let end = at + v;
    // Into a beat of triplets only as far as its start.
    if !end.is_multiple_of(BEAT) && end / BEAT != at / BEAT && grid.is_triplet((bar + end) / BEAT) {
        return false;
    }
    if rest {
        // Rests are not dotted and stand on their own multiples; a half rest only where a bar of
        // an even number of beats halves.
        return dots == 0 && v <= BEAT * 2 && at.is_multiple_of(v) && (v < BEAT * 2 || beats.is_multiple_of(2));
    }
    if inside == 0 {
        return true;
    }
    if v + inside <= BEAT {
        return dots == 0 && inside.is_multiple_of(v);
    }
    // The common syncopation: a quarter from the middle of a beat.
    ends && v == BEAT && inside == BEAT / 2 && !grid.is_triplet((bar + at) / BEAT + 1)
}

//! How wide the bars are: every moment at which something starts is a column over all staves, and
//! longer waits get more room, though not in proportion.

use super::staff::{Prepared, extents};
use super::super::Score;
use crate::sheet::BEAT;

/// Room between a barline and the first symbol, and what is left before the next barline.
const LEAD: f32 = 0.9;
const TRAIL: f32 = 0.2;
/// Room that two neighbouring symbols keep at least.
const APART: f32 = 0.35;
/// A bar in which nothing happens.
const EMPTY: f32 = 7.0;

pub(super) struct Column {
    /// Ticks from the start of the bar.
    pub tick: u32,
    /// What its symbols need on either side of where the note heads begin.
    left: f32,
    right: f32,
    /// How far to the next column when nothing is in the way, at no stretch.
    ideal: f32,
}

pub(super) struct Bar {
    columns: Vec<Column>,
}

impl Bar {
    fn slot(&self, i: usize, stretch: f32) -> f32 {
        let c = &self.columns[i];
        let next = self.columns.get(i + 1).map_or(TRAIL, |n| n.left + APART);
        (c.ideal * stretch).max(c.right + next)
    }

    pub fn width(&self, stretch: f32) -> f32 {
        if self.columns.is_empty() {
            return EMPTY * stretch.clamp(0.85, 1.6);
        }
        LEAD + self.columns[0].left + (0..self.columns.len()).map(|i| self.slot(i, stretch)).sum::<f32>()
    }

    /// Where each column is, from the barline before it.
    pub fn places(&self, stretch: f32) -> Vec<(u32, f32)> {
        let mut x = LEAD + self.columns.first().map_or(0.0, |c| c.left);
        self.columns
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let at = (c.tick, x);
                x += self.slot(i, stretch);
                at
            })
            .collect()
    }
}

pub(super) fn bars(score: &Score) -> Vec<Bar> {
    let ticks = super::bar_ticks(score);
    (0..score.bars)
        .map(|n| {
            let mut columns: std::collections::BTreeMap<u32, (f32, f32)> = Default::default();
            for staff in score.parts.iter().flat_map(|p| &p.staves) {
                let Some(measure) = staff.measures.get(n) else { continue };
                let prepared = Prepared::new(measure, score.fifths);
                for (tick, left, right) in extents(measure, &prepared) {
                    let e = columns.entry(tick).or_insert((0.0, 0.0));
                    *e = (e.0.max(left), e.1.max(right));
                }
            }
            let starts: Vec<u32> = columns.keys().copied().collect();
            let columns = columns
                .into_iter()
                .enumerate()
                .map(|(i, (tick, (left, right)))| {
                    let lasts = starts.get(i + 1).copied().unwrap_or(ticks).saturating_sub(tick);
                    let ideal = 3.5 * (lasts as f32 / BEAT as f32).powf(0.55);
                    Column { tick, left, right, ideal }
                })
                .collect();
            Bar { columns }
        })
        .collect()
}

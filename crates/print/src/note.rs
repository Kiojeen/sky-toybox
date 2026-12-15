//! What the job decided on its own, for the user to read.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// See-through in the game, so there is nothing solid to print.
    LeftOut { name: String },
    /// Pieces that touched nothing and got struts, with the widest gap.
    Connected { name: String, count: usize, gap_mm: f32 },
    /// Pieces that touched nothing and were dropped, with their volume together.
    Removed { name: String, count: usize, volume_mm3: f32 },
    PostAdded,
    /// The pose is much wider than tall, so the wanted height was not used in full.
    SizedByWidth { height_mm: f32 },
    StandGrown { diameter_mm: f32 },
    /// Nothing of the figure reaches the ground where the stand could hold it.
    LooseFromStand,
    TextShrunk { size_mm: f32 },
    TextLeftOut { why: &'static str },
    GlyphsMissing { chars: String },
    /// The cut went through this many separate places that had no room for a peg.
    NoPeg { cuts: usize },
    CutMissed { height_mm: f32 },
    /// A cut left this many pieces in all.
    Pieces { count: usize },
    DrainHoleMissed { count: usize },
    /// Nothing inside is thick enough to hollow.
    NotHollowed,
}

impl Note {
    /// Adds the note, or counts it into one that says the same about the same item.
    pub(crate) fn add(self, notes: &mut Vec<Note>) {
        for n in notes.iter_mut() {
            match (n, &self) {
                (Note::Connected { name, count, gap_mm }, Note::Connected { name: other, count: more, gap_mm: gap }) if name == other => {
                    *count += more;
                    *gap_mm = gap_mm.max(*gap);
                    return;
                }
                (Note::Removed { name, count, volume_mm3 }, Note::Removed { name: other, count: more, volume_mm3: volume }) if name == other => {
                    *count += more;
                    *volume_mm3 += volume;
                    return;
                }
                _ => {}
            }
        }
        notes.push(self);
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Note::LeftOut { name } => write!(f, "{name} is see-through and was left out"),
            Note::Connected { name, count: 1, gap_mm } => write!(f, "{name} had a piece floating {gap_mm:.1} mm away, now tied on"),
            Note::Connected { name, count, gap_mm } => {
                write!(f, "{name} had {count} pieces floating up to {gap_mm:.1} mm away, now tied on")
            }
            Note::Removed { name, count: 1, volume_mm3 } => write!(f, "A loose piece of {name} ({volume_mm3:.1} mm³) was removed"),
            Note::Removed { name, count, volume_mm3 } => {
                write!(f, "{count} loose pieces of {name} ({volume_mm3:.1} mm³ together) were removed")
            }
            Note::PostAdded => write!(f, "A post holds the figure above the ground"),
            Note::SizedByWidth { height_mm } => write!(f, "The pose is wide, so the figure is only {height_mm:.0} mm tall"),
            Note::StandGrown { diameter_mm } => write!(f, "The stand was widened to {diameter_mm:.0} mm to hold the feet"),
            Note::LooseFromStand => write!(f, "The figure does not reach the stand"),
            Note::TextShrunk { size_mm } => write!(f, "The text was reduced to {size_mm:.1} mm to fit"),
            Note::TextLeftOut { why } => write!(f, "The text was left out: {why}"),
            Note::GlyphsMissing { chars } => write!(f, "The font has no shape for: {chars}"),
            Note::NoPeg { cuts: 1 } => write!(f, "One cut has no room for a peg"),
            Note::NoPeg { cuts } => write!(f, "{cuts} cuts have no room for a peg"),
            Note::CutMissed { height_mm } => write!(f, "The cut at {height_mm:.0} mm does not meet the figure"),
            Note::Pieces { count } => write!(f, "The figure comes apart into {count} pieces"),
            Note::DrainHoleMissed { count: 1 } => write!(f, "One drain hole found no cavity to open"),
            Note::DrainHoleMissed { count } => write!(f, "{count} drain holes found no cavity to open"),
            Note::NotHollowed => write!(f, "No part is thick enough to hollow"),
        }
    }
}

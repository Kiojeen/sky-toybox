//! A sheet as staff notation: what a pianist or a violinist reads.
//!
//! [`convert`] turns the notes of a [`crate::Sheet`], which are keys of the pad at ticks, into a
//! [`Score`] of bars, voices and written values. [`layout`] engraves a score onto systems,
//! [`musicxml`] and [`pdf`] write it out. The rules are told in `docs/notation.md`.

mod convert;
pub mod glyph;
mod glyphs;
pub mod layout;
pub mod musicxml;
pub mod pdf;
pub mod pitch;
pub mod raster;
mod rhythm;
#[cfg(test)]
mod tests;

pub use convert::{Arrange, Options, PartOf, convert};

/// Percussion keys on a five line staff, from the lowest, as steps from the middle line.
pub const DRUMS_8: [i8; 8] = [-3, -2, -1, 0, 1, 2, 3, 4];
pub const DRUMS_4: [i8; 4] = [-3, -1, 1, 3];

/// The longest score that is drawn or written: an hour and a half at 120 beats a minute.
pub const MOST_BARS: usize = 3_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    pub title: String,
    /// Who wrote the music and who made the sheet, in one line; may be empty.
    pub credits: String,
    /// Quarter notes a minute.
    pub bpm: f32,
    /// Sharps of the key signature, flats as negative numbers.
    pub fifths: i8,
    /// Quarter notes in a bar.
    pub beats: u8,
    pub bars: usize,
    pub parts: Vec<Part>,
    /// What the drum lines mean, when there are drums.
    pub legend: Option<String>,
    /// Bars past [`MOST_BARS`] were left out.
    pub cut: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    /// The General MIDI program that sounds like it, from 0.
    pub program: u8,
    pub percussion: bool,
    /// One staff, or two that are braced together.
    pub staves: Vec<Staff>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Staff {
    pub clef: pitch::Clef,
    /// One for every bar of the score.
    pub measures: Vec<Measure>,
}

/// A bar of a staff. It has one voice, or two where a note is held while others move; the first is
/// then the higher one. Each voice fills the bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measure {
    pub voices: Vec<Vec<Event>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Ticks from the start of the bar.
    pub start: u32,
    pub len: u32,
    pub value: Value,
    pub kind: Kind,
    /// Events of a voice with the same number share a beam; 0 has none.
    pub beam: u16,
}

impl Event {
    pub fn heads(&self) -> &[Head] {
        match &self.kind {
            Kind::Notes(h) => h,
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// From the lowest.
    Notes(Vec<Head>),
    Rest,
    /// A rest that fills the whole bar, written as a whole rest in the middle.
    BarRest,
    /// Room in the second voice that is not written.
    Space,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// Steps from the middle line of the staff, upwards.
    pub pos: i8,
    /// How it sounds; zero for drums.
    pub pitch: pitch::Pitch,
    /// A cross instead of a round head.
    pub cross: bool,
    /// Tied to the same note before, or after.
    pub tie_in: bool,
    pub tie_out: bool,
}

/// A written length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    pub base: Base,
    pub dots: u8,
    /// Three in the time of two.
    pub triplet: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Base {
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

impl Base {
    /// Flags or beams.
    pub fn flags(self) -> u8 {
        match self {
            Self::Whole | Self::Half | Self::Quarter => 0,
            Self::Eighth => 1,
            Self::Sixteenth => 2,
            Self::ThirtySecond => 3,
        }
    }
}

//! A sheet: notes in layers, each layer with its own instrument.
//!
//! Time is counted in ticks, [`BEAT`] to a beat, so that a sheet can be played at any tempo and
//! notes sit exactly on their beats. A note names a key of the pad, not a pitch: the sheet's
//! musical key raises all of them, as it does in the game.

mod draft;
mod edit;

pub use draft::Draft;
pub use edit::{Clip, Grid, Picked, Place, round_to};

use serde::{Deserialize, Serialize};

use crate::pad::{KEYS, TONICS};

/// Ticks in a beat. Divides by 2, 3, 4, 5, 6, 8, 12, 16, 24 and 32.
pub const BEAT: u32 = 960;
/// Tempos that can be set, in beats a minute.
pub const TEMPO: std::ops::RangeInclusive<f32> = 20.0..=400.0;
/// The longest sheet: some five hours at 120 beats a minute. Files that claim more are damaged.
pub const LONGEST: u32 = BEAT * 36_000;
/// Most notes of one layer.
pub const MOST_NOTES: usize = 100_000;
/// The loudness of the game itself, which is the same for every note.
pub const FULL: u8 = 100;

/// One key struck and held. Orders by time, then by key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "[u32; 4]", into = "[u32; 4]")]
pub struct Note {
    /// Ticks from the start of the sheet.
    pub start: u32,
    /// Key of the pad, from the top left.
    pub key: u8,
    /// Ticks until the key goes up. Only instruments that sustain care.
    pub len: u32,
    /// 1 to [`FULL`].
    pub loud: u8,
}

impl Note {
    pub fn new(start: u32, key: u8, len: u32) -> Self {
        Self { start, key, len: len.max(1), loud: FULL }
    }

    pub fn end(&self) -> u32 {
        self.start.saturating_add(self.len)
    }
}

impl From<[u32; 4]> for Note {
    fn from([start, key, len, loud]: [u32; 4]) -> Self {
        Self { start: start.min(LONGEST), key: key.min(KEYS as u32 - 1) as u8, len: len.clamp(1, LONGEST), loud: loud.clamp(1, u32::from(FULL)) as u8 }
    }
}

impl From<Note> for [u32; 4] {
    fn from(n: Note) -> Self {
        [n.start, u32::from(n.key), n.len, u32::from(n.loud)]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    /// What the player calls it; empty shows the instrument's name.
    pub name: String,
    /// See [`crate::Instrument::id`].
    pub instrument: String,
    /// 0 to 1.5, 1 being the game's level.
    pub volume: f32,
    pub muted: bool,
    pub solo: bool,
    /// In order, with one note at most for a key and a tick.
    pub notes: Vec<Note>,
}

impl Default for Layer {
    fn default() -> Self {
        Self { name: String::new(), instrument: "Piano".into(), volume: 1.0, muted: false, solo: false, notes: Vec::new() }
    }
}

impl Layer {
    pub fn of(instrument: impl Into<String>) -> Self {
        Self { instrument: instrument.into(), ..Self::default() }
    }

    /// Puts the notes in order, drops doubles (the last one given stays) and ends each note
    /// before its key is struck again.
    pub fn settle(&mut self) {
        // Stable, so among doubles the last given is the last here.
        self.notes.sort_by_key(|n| (n.start, n.key));
        let mut kept: Vec<Note> = Vec::with_capacity(self.notes.len());
        for n in &self.notes {
            match kept.last_mut() {
                Some(l) if (l.start, l.key) == (n.start, n.key) => *l = *n,
                _ => kept.push(*n),
            }
        }
        kept.truncate(MOST_NOTES);
        let mut next = [u32::MAX; KEYS];
        for n in kept.iter_mut().rev() {
            let next = &mut next[usize::from(n.key).min(KEYS - 1)];
            n.len = n.len.min(next.saturating_sub(n.start)).max(1);
            *next = n.start;
        }
        self.notes = kept;
    }

    pub fn end(&self) -> u32 {
        self.notes.iter().map(Note::end).max().unwrap_or(0)
    }

    /// The notes that start in a range of ticks.
    pub fn within(&self, from: u32, to: u32) -> &[Note] {
        let a = self.notes.partition_point(|n| n.start < from);
        let b = self.notes.partition_point(|n| n.start < to);
        &self.notes[a..b.max(a)]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sheet {
    pub name: String,
    /// Who wrote the music, and who made a sheet of it.
    pub author: String,
    pub arranger: String,
    pub transcriber: String,
    /// Beats a minute.
    pub bpm: f32,
    pub beats_per_bar: u8,
    /// The musical key, 0 to 11 from C.
    pub tonic: u8,
    /// Never empty.
    pub layers: Vec<Layer>,
}

impl Default for Sheet {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            author: String::new(),
            arranger: String::new(),
            transcriber: String::new(),
            bpm: 120.0,
            beats_per_bar: 4,
            tonic: 0,
            layers: vec![Layer::default()],
        }
    }
}

/// Most layers of a sheet. Sky Studio has three and the sheets of the web rarely more than six.
pub const MOST_LAYERS: usize = 12;

impl Sheet {
    /// Brings everything into its limits, after reading it from somewhere.
    pub fn settle(&mut self) {
        if !self.bpm.is_finite() {
            self.bpm = 120.0;
        }
        self.bpm = self.bpm.clamp(*TEMPO.start(), *TEMPO.end());
        self.beats_per_bar = self.beats_per_bar.clamp(1, 12);
        self.tonic %= TONICS.len() as u8;
        self.layers.truncate(MOST_LAYERS);
        if self.layers.is_empty() {
            self.layers.push(Layer::default());
        }
        for l in &mut self.layers {
            l.volume = if l.volume.is_finite() { l.volume.clamp(0.0, 1.5) } else { 1.0 };
            l.settle();
        }
    }

    /// The last tick with a note, held to its end.
    pub fn end(&self) -> u32 {
        self.layers.iter().map(Layer::end).max().unwrap_or(0)
    }

    pub fn bar(&self) -> u32 {
        BEAT * u32::from(self.beats_per_bar.max(1))
    }

    /// The end of the last bar that has a note, and one bar at least.
    pub fn whole(&self) -> u32 {
        self.end().max(1).div_ceil(self.bar()) * self.bar()
    }

    pub fn count(&self) -> usize {
        self.layers.iter().map(|l| l.notes.len()).sum()
    }

    pub fn secs(&self, ticks: f64) -> f64 {
        ticks / f64::from(BEAT) * 60.0 / f64::from(self.bpm)
    }

    pub fn ticks(&self, secs: f64) -> f64 {
        secs * f64::from(self.bpm) / 60.0 * f64::from(BEAT)
    }

    /// Whether a layer is heard, going by its own switches and those of the others.
    pub fn heard(&self, layer: usize) -> bool {
        let solo = self.layers.iter().any(|l| l.solo);
        self.layers.get(layer).is_some_and(|l| !l.muted && (l.solo || !solo))
    }

    /// The other layers are heard with one that is being played or practised by hand, unless they
    /// are muted.
    pub fn heard_beside(&self, layer: usize, by_hand: usize) -> bool {
        layer != by_hand && self.heard(layer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settling_orders_notes_and_lets_none_overlap_itself() {
        let mut l = Layer { notes: vec![Note::new(960, 2, 400), Note::new(0, 2, 5_000), Note::new(0, 1, 5_000), Note { loud: 50, ..Note::new(960, 2, 100) }], ..Layer::default() };
        l.settle();
        assert_eq!(l.notes, [Note::new(0, 1, 5_000), Note::new(0, 2, 960), Note { loud: 50, ..Note::new(960, 2, 100) }]);
        assert_eq!((l.end(), l.within(0, 960).len(), l.within(960, 961).len(), l.within(5, 2).len()), (5_000, 2, 1, 0));
    }

    #[test]
    fn damaged_numbers_are_brought_back() {
        let text = r#"{"bpm":1e9,"beats_per_bar":0,"tonic":40,"layers":[{"volume":-3,"notes":[[4294967295,99,0,900],[0,0,10,0]]}]}"#;
        let mut s: Sheet = serde_json::from_str(text).unwrap();
        s.settle();
        assert_eq!((s.bpm, s.beats_per_bar, s.tonic, s.layers[0].volume), (400.0, 1, 4, 0.0));
        assert_eq!(s.layers[0].notes, [Note { loud: 1, ..Note::new(0, 0, 10) }, Note::new(LONGEST, 14, 1)]);
        let mut none: Sheet = serde_json::from_str(r#"{"layers":[]}"#).unwrap();
        none.settle();
        assert_eq!(none.layers.len(), 1);
    }

    #[test]
    fn time_and_bars() {
        let mut s = Sheet { bpm: 90.0, beats_per_bar: 3, ..Sheet::default() };
        assert_eq!((s.whole(), s.bar()), (2_880, 2_880));
        s.layers[0].notes = vec![Note::new(2_880, 0, 10)];
        assert_eq!(s.whole(), 5_760);
        assert!((s.secs(f64::from(BEAT * 3)) - 2.0).abs() < 1e-9 && (s.ticks(2.0) - 2_880.0).abs() < 1e-6);
    }

    #[test]
    fn solo_and_mute() {
        let mut s = Sheet { layers: vec![Layer::default(); 3], ..Sheet::default() };
        s.layers[1].solo = true;
        assert_eq!([0, 1, 2, 3].map(|l| s.heard(l)), [false, true, false, false]);
        s.layers[1].muted = true;
        assert!(!s.heard(1));
        s.layers[1] = Layer { muted: true, ..Layer::default() };
        assert_eq!([0, 1, 2].map(|l| s.heard_beside(l, 0)), [false, false, true]);
    }
}

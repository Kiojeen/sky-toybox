//! Keys of the pad as pitches, their spelling in a musical key, and clefs.

use crate::instrument::{Tuning, Written, tuning, written};
use crate::pad::{KEYS, SCALE, TONICS};

/// Semitones above C of the letters C to B.
const NATURAL: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Sharps of each musical key in the game's order, C to B; flats are negative.
const FIFTHS: [i8; 12] = [0, -5, 2, -3, 4, -1, -6, 1, -4, 3, -2, 5];
/// Letter of each musical key, 0 being C.
const LETTER: [i32; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];

/// A spelled pitch. The octave is that of scientific notation, so middle C is `C4`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pitch {
    pub midi: i16,
    /// 0 for C up to 6 for B.
    pub step: u8,
    /// -1 a flat, 1 a sharp.
    pub alter: i8,
    pub octave: i8,
}

impl Pitch {
    /// Letter and octave as one number, so that neighbours on the staff are one apart.
    pub fn diatonic(self) -> i32 {
        i32::from(self.octave) * 7 + i32::from(self.step)
    }

    pub fn letter(self) -> char {
        ['C', 'D', 'E', 'F', 'G', 'A', 'B'][usize::from(self.step) % 7]
    }
}

pub fn fifths(tonic: u8) -> i8 {
    FIFTHS[usize::from(tonic) % TONICS.len()]
}

/// What the key signature does to a letter: -1, 0 or 1.
pub fn signature(fifths: i8, step: u8) -> i8 {
    // Sharps come in the order F C G D A E B, flats the other way round.
    const ORDER: [u8; 7] = [3, 0, 4, 1, 5, 2, 6];
    let n = usize::from(fifths.unsigned_abs().min(7));
    let at = ORDER.iter().position(|&s| s == step % 7).unwrap_or(0);
    if fifths > 0 && at < n {
        1
    } else if fifths < 0 && 6 - at < n {
        -1
    } else {
        0
    }
}

/// A MIDI note as it is written in the musical key `tonic`: the notes of its major scale get the
/// scale's own letters, others a sharp in keys with sharps and a flat in keys with flats.
pub fn spell(midi: i32, tonic: u8) -> Pitch {
    let tonic = usize::from(tonic) % TONICS.len();
    let midi = midi.clamp(0, 127);
    let degree = SCALE[..7].iter().position(|&s| i32::from(s) == (midi - tonic as i32).rem_euclid(12));
    let (step, alter) = match degree {
        Some(d) => {
            let step = (LETTER[tonic] + d as i32) % 7;
            (step, (midi - NATURAL[step as usize] + 6).rem_euclid(12) - 6)
        }
        None => {
            let pc = midi.rem_euclid(12);
            match NATURAL.iter().position(|&n| n == pc) {
                Some(s) => (s as i32, 0),
                None => {
                    let alter = if FIFTHS[tonic] < 0 { -1 } else { 1 };
                    (NATURAL.iter().position(|&n| n == pc - alter).unwrap_or(0) as i32, alter)
                }
            }
        }
    };
    let octave = (midi - alter).div_euclid(12) - 1;
    Pitch { midi: midi as i16, step: step as u8, alter: alter as i8, octave: octave as i8 }
}

/// The pitch a key sounds on an instrument in a musical key, as a MIDI note; none for drums. A
/// sound that is not known counts as a piano, as in MIDI files.
pub fn sounding(instrument: &str, key: usize, tonic: u8) -> Option<i32> {
    let tonic = i32::from(tonic) % TONICS.len() as i32;
    let (how, _) = written(instrument);
    match how {
        Written::Scale(low) => {
            // The microphone's voice would get too deep in the lowest keys and jumps an octave.
            let up = if tuning(instrument) == Some(Tuning::Voice) && tonic < 3 { 12 } else { 0 };
            Some(low + i32::from(SCALE[key.min(KEYS - 1)]) + tonic + up)
        }
        Written::Notes(t) => Some(t[key.min(t.len() - 1)] + tonic),
        Written::Drums(_) => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Clef {
    #[default]
    Treble,
    /// Sounds an octave above what is written.
    TrebleUp,
    /// Sounds an octave below what is written.
    TrebleDown,
    Bass,
    BassDown,
    Percussion,
}

impl Clef {
    /// Octaves between what is written and what sounds.
    pub fn octave(self) -> i32 {
        match self {
            Self::TrebleUp => 1,
            Self::TrebleDown | Self::BassDown => -1,
            _ => 0,
        }
    }

    pub fn is_bass(self) -> bool {
        matches!(self, Self::Bass | Self::BassDown)
    }

    /// Steps of a pitch from the middle line.
    pub fn position(self, p: Pitch) -> i32 {
        // Middle lines: B4 in the treble, D3 in the bass.
        let middle = if self.is_bass() { 3 * 7 + 1 } else { 4 * 7 + 6 };
        p.diatonic() - self.octave() * 7 - middle
    }

    /// How awkward a set of notes is to read in this clef: ledger lines a note, and something for
    /// the small figure of an octave clef.
    fn cost(self, notes: &[Pitch]) -> f32 {
        let ledgers: i32 = notes.iter().map(|&p| ((self.position(p).abs() - 4) / 2).max(0)).sum();
        let odd = match self {
            Self::Treble => 0.0,
            Self::Bass => 0.05,
            _ => 1.0,
        };
        ledgers as f32 / notes.len().max(1) as f32 + odd
    }

    /// The clef of `choices` that needs the fewest ledger lines; the first on a tie.
    pub fn best(choices: &[Clef], notes: &[Pitch]) -> Clef {
        let mut best = choices.first().copied().unwrap_or_default();
        if notes.is_empty() {
            return best;
        }
        for &c in choices {
            if c.cost(notes) < best.cost(notes) - 1e-6 {
                best = c;
            }
        }
        best
    }
}

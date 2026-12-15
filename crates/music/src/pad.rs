//! The keys of an instrument: how many, in which rows, with which shapes, and what they sound.

/// Semitones of the fifteen keys above the lowest: two octaves of a major scale and the note
/// above.
pub const SCALE: [u8; 15] = [0, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23, 24];

/// Most keys a pad has, so the most notes that can start together in a layer.
pub const KEYS: usize = SCALE.len();

/// The twelve musical keys in the game's order.
pub const TONICS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

/// What is drawn on a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Circle,
    Diamond,
    /// A circle in a diamond, on the three C of the scale.
    Both,
}

/// The arrangement of an instrument's keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pad {
    /// Three rows of five: everything that plays a melody.
    #[default]
    Fifteen,
    /// Two rows of four: drums, bells and handpans.
    Eight,
    /// Two rows of two: the fortune drum and the cymbals.
    Four,
}

impl Pad {
    pub fn keys(self) -> usize {
        self.rows() * self.columns()
    }

    pub fn rows(self) -> usize {
        match self {
            Self::Fifteen => 3,
            Self::Eight | Self::Four => 2,
        }
    }

    pub fn columns(self) -> usize {
        match self {
            Self::Fifteen => 5,
            Self::Eight => 4,
            Self::Four => 2,
        }
    }

    /// Row and column of a key, from the top left.
    pub fn place(self, key: usize) -> (usize, usize) {
        (key / self.columns(), key % self.columns())
    }

    pub fn face(self, key: usize) -> Face {
        match self.place(key).1 {
            _ if self == Self::Fifteen && key.is_multiple_of(7) => Face::Both,
            column if column % 2 == 1 => Face::Diamond,
            _ => Face::Circle,
        }
    }

    /// The key as the note text writes it, such as `B3`: the row's letter and the column.
    pub fn label(self, key: usize) -> String {
        let (row, column) = self.place(key);
        format!("{}{}", (b'A' + row as u8) as char, column + 1)
    }
}

/// Letter and octave of a MIDI note, such as `F#4`. 60 is `C4`.
pub fn note_name(midi: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_the_games() {
        use Face::{Both as B, Circle as C, Diamond as D};
        let faces = |p: Pad| (0..p.keys()).map(|k| p.face(k)).collect::<Vec<_>>();
        assert_eq!(faces(Pad::Fifteen), [B, D, C, D, C, C, D, B, D, C, C, D, C, D, B]);
        assert_eq!(faces(Pad::Eight), [C, D, C, D, C, D, C, D]);
        assert_eq!(faces(Pad::Four), [C, D, C, D]);
    }

    #[test]
    fn keys_have_places_and_names() {
        assert_eq!([Pad::Fifteen, Pad::Eight, Pad::Four].map(Pad::keys), [15, 8, 4]);
        assert_eq!((Pad::Fifteen.label(0), Pad::Fifteen.label(14), Pad::Eight.label(4), Pad::Four.label(3)), ("A1".into(), "C5".into(), "B1".into(), "B2".into()));
        assert_eq!((note_name(60), note_name(59), note_name(-1), note_name(127)), ("C4".into(), "B3".into(), "B-2".into(), "G9".into()));
    }
}

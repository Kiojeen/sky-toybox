//! Which computer key plays which key of the pad, for the key presses sent to the game.

use crate::Pad;
use input::Key;
use serde::{Deserialize, Serialize};

/// The game's keys: Y to P, H to ; and N to / for fifteen. The game reads them by place, so these
/// are the places of a US keyboard. The smaller pads take the same rows from the left, which is a
/// guess for the game itself, so they can be changed.
const FIFTEEN: [Key; 15] =
    [Key::Y, Key::U, Key::I, Key::O, Key::P, Key::H, Key::J, Key::K, Key::L, Key::Semicolon, Key::N, Key::M, Key::Comma, Key::Period, Key::Slash];
const EIGHT: [Key; 8] = [Key::Y, Key::U, Key::I, Key::O, Key::H, Key::J, Key::K, Key::L];
const FOUR: [Key; 4] = [Key::Y, Key::U, Key::H, Key::J];

/// The keys sent for each kind of pad, in the order of the pad's keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keymap {
    pub fifteen: Vec<Key>,
    pub eight: Vec<Key>,
    pub four: Vec<Key>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self { fifteen: FIFTEEN.to_vec(), eight: EIGHT.to_vec(), four: FOUR.to_vec() }
    }
}

impl Keymap {
    pub fn of(&self, pad: Pad) -> &[Key] {
        match pad {
            Pad::Fifteen => &self.fifteen,
            Pad::Eight => &self.eight,
            Pad::Four => &self.four,
        }
    }

    fn of_mut(&mut self, pad: Pad) -> &mut Vec<Key> {
        match pad {
            Pad::Fifteen => &mut self.fifteen,
            Pad::Eight => &mut self.eight,
            Pad::Four => &mut self.four,
        }
    }

    fn standard(pad: Pad) -> &'static [Key] {
        match pad {
            Pad::Fifteen => &FIFTEEN,
            Pad::Eight => &EIGHT,
            Pad::Four => &FOUR,
        }
    }

    pub fn key(&self, pad: Pad, key: usize) -> Option<Key> {
        self.of(pad).get(key).copied()
    }

    /// Gives a key of the pad another computer key. The key that had it takes the one given up, so
    /// that no two keys of a pad share one.
    pub fn set(&mut self, pad: Pad, key: usize, to: Key) {
        let keys = self.of_mut(pad);
        let Some(old) = keys.get(key).copied() else { return };
        if let Some(other) = keys.iter().position(|k| *k == to) {
            keys[other] = old;
        }
        keys[key] = to;
    }

    pub fn reset(&mut self, pad: Pad) {
        *self.of_mut(pad) = Self::standard(pad).to_vec();
    }

    pub fn is_standard(&self, pad: Pad) -> bool {
        self.of(pad) == Self::standard(pad)
    }

    /// Puts back the keys of any pad that came from a file with the wrong number of them or with
    /// one key twice.
    pub fn settle(&mut self) {
        for pad in [Pad::Fifteen, Pad::Eight, Pad::Four] {
            let keys = self.of(pad);
            let twice = keys.iter().enumerate().any(|(i, k)| keys[..i].contains(k));
            if keys.len() != pad.keys() || twice {
                self.reset(pad);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_keys_are_the_start() {
        let m = Keymap::default();
        assert_eq!(m.key(Pad::Fifteen, 0), Some(Key::Y));
        assert_eq!(m.key(Pad::Fifteen, 9), Some(Key::Semicolon));
        assert_eq!(m.key(Pad::Fifteen, 14), Some(Key::Slash));
        assert_eq!(m.key(Pad::Fifteen, 15), None);
        assert_eq!([Pad::Fifteen, Pad::Eight, Pad::Four].map(|p| m.of(p).len()), [15, 8, 4]);
        assert!(m.is_standard(Pad::Eight));
    }

    #[test]
    fn a_key_given_away_is_never_on_two_keys() {
        let mut m = Keymap::default();
        m.set(Pad::Fifteen, 0, Key::U);
        assert_eq!((m.key(Pad::Fifteen, 0), m.key(Pad::Fifteen, 1)), (Some(Key::U), Some(Key::Y)), "they swapped");
        m.set(Pad::Fifteen, 0, Key::Q);
        assert_eq!(m.key(Pad::Fifteen, 0), Some(Key::Q));
        assert!(!m.is_standard(Pad::Fifteen) && m.is_standard(Pad::Four));
        m.reset(Pad::Fifteen);
        assert!(m.is_standard(Pad::Fifteen));
    }

    #[test]
    fn a_damaged_file_is_set_right() {
        let mut m: Keymap = serde_json::from_str(r#"{"fifteen":["Y","Y"],"eight":["Y","U","I","O","H","J","K","L"]}"#).unwrap();
        m.settle();
        assert_eq!(m, Keymap::default());
        assert!(serde_json::from_str::<Keymap>(r#"{"four":["Enter"]}"#).is_err());
    }
}

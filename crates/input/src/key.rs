//! Keys by where they lie on the keyboard.
//!
//! The game's instruments are played by place (Y to P in the top row, and so on), not by what is
//! printed on the key, so a key here is a place on a US keyboard. Each system names that place in
//! its own number; the table has all of them.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! keys {
    ($($id:ident $name:literal $evdev:literal $mac:literal,)*) => {
        /// A place on the keyboard.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Key { $($id,)* }

        impl Key {
            /// Every key that can be sent.
            pub const ALL: &'static [Key] = &[$(Key::$id,)*];

            /// What is written on the key of a US keyboard.
            pub fn name(self) -> &'static str {
                match self { $(Key::$id => $name,)* }
            }

            /// The Linux input code, which is also the scan code of Windows for these keys.
            pub fn evdev(self) -> u16 {
                match self { $(Key::$id => $evdev,)* }
            }

            /// The virtual key code of macOS, for an ANSI keyboard.
            pub fn mac(self) -> u16 {
                match self { $(Key::$id => $mac,)* }
            }
        }
    };
}

keys! {
    Q "Q" 16 12, W "W" 17 13, E "E" 18 14, R "R" 19 15, T "T" 20 17, Y "Y" 21 16, U "U" 22 32, I "I" 23 34, O "O" 24 31, P "P" 25 35,
    A "A" 30 0, S "S" 31 1, D "D" 32 2, F "F" 33 3, G "G" 34 5, H "H" 35 4, J "J" 36 38, K "K" 37 40, L "L" 38 37,
    Z "Z" 44 6, X "X" 45 7, C "C" 46 8, V "V" 47 9, B "B" 48 11, N "N" 49 45, M "M" 50 46,
    Digit1 "1" 2 18, Digit2 "2" 3 19, Digit3 "3" 4 20, Digit4 "4" 5 21, Digit5 "5" 6 23, Digit6 "6" 7 22, Digit7 "7" 8 26, Digit8 "8" 9 28, Digit9 "9" 10 25, Digit0 "0" 11 29,
    Minus "-" 12 27, Equals "=" 13 24, LeftBracket "[" 26 33, RightBracket "]" 27 30, Backslash "\\" 43 42,
    Semicolon ";" 39 41, Quote "'" 40 39, Backtick "`" 41 50, Comma "," 51 43, Period "." 52 47, Slash "/" 53 44,
}

impl Key {
    pub fn from_name(name: &str) -> Option<Key> {
        let name = name.trim();
        Self::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(name))
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Key::from_name(&text).ok_or_else(|| serde::de::Error::custom(format!("no key called {text}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_key_has_its_own_names_and_codes() {
        let names: HashSet<_> = Key::ALL.iter().map(|k| k.name()).collect();
        let evdev: HashSet<_> = Key::ALL.iter().map(|k| k.evdev()).collect();
        let mac: HashSet<_> = Key::ALL.iter().map(|k| k.mac()).collect();
        assert_eq!((names.len(), evdev.len(), mac.len()), (Key::ALL.len(), Key::ALL.len(), Key::ALL.len()));
        // Scan codes of the first set stop below 0x58 for all of these, so none is an extended key.
        assert!(Key::ALL.iter().all(|k| (1..0x58).contains(&k.evdev())));
    }

    #[test]
    fn the_games_keys_have_the_codes_of_their_places() {
        // The top, home and bottom row of the right hand, as the pad's fifteen keys lie.
        let row = |keys: [Key; 5]| keys.map(Key::evdev);
        assert_eq!(row([Key::Y, Key::U, Key::I, Key::O, Key::P]), [21, 22, 23, 24, 25]);
        assert_eq!(Key::Slash.evdev(), 53);
        assert_eq!((Key::Y.mac(), Key::Semicolon.mac(), Key::Slash.mac()), (16, 41, 44));
    }

    #[test]
    fn names_go_through_files_and_back() {
        for k in Key::ALL {
            assert_eq!(Key::from_name(k.name()), Some(*k));
            let json = serde_json::to_string(k).unwrap();
            assert_eq!(serde_json::from_str::<Key>(&json).unwrap(), *k);
        }
        assert_eq!(Key::from_name(" y "), Some(Key::Y));
        assert!(serde_json::from_str::<Key>("\"Enter\"").is_err());
    }
}

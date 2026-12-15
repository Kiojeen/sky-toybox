//! FMOD GUIDs and the event path listing.
//!
//! Sky ships its string table as `MasterBankGold.strings.bank`, a text listing
//! of `event:/music/...`, `bus:/...`, `vca:/...` paths with their GUIDs (one per
//! line: `path, xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`). Banks store GUIDs as 16
//! bytes in Microsoft order (first three groups little-endian).

use std::collections::HashMap;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    pub fn from_slice(b: &[u8]) -> Option<Self> {
        Some(Self(b.get(..16)?.try_into().ok()?))
    }

    /// Parses `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` (braces allowed).
    pub fn parse(s: &str) -> Option<Self> {
        let hex: String = s.trim().trim_matches(['{', '}']).chars().filter(|&c| c != '-').collect();
        if hex.len() != 32 || !hex.is_ascii() {
            return None;
        }
        let mut be = [0u8; 16];
        for (i, b) in be.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
        }
        let mut b = be;
        b[0..4].reverse();
        b[4..6].reverse();
        b[6..8].reverse();
        Some(Self(b))
    }

    pub fn is_zero(&self) -> bool {
        self.0 == [0; 16]
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            u16::from_le_bytes([b[4], b[5]]),
            u16::from_le_bytes([b[6], b[7]]),
            b[8],
            b[9],
            b[10],
            b[11],
            b[12],
            b[13],
            b[14],
            b[15]
        )
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Guid({self})")
    }
}

/// Paths by GUID from a strings listing. Lines that don't parse are skipped.
pub fn parse_listing(bytes: &[u8]) -> HashMap<Guid, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim_matches(['\r', '\n', ' ']);
        let Some((path, guid)) = line.rsplit_once(", ") else {
            continue;
        };
        if !path.contains(":/") {
            continue;
        }
        if let Some(g) = Guid::parse(guid) {
            out.insert(g, path.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_round_trip_in_microsoft_order() {
        let g = Guid::parse("8361f495-f918-4793-bb36-efaf14b5d999").unwrap();
        assert_eq!(g.0[..4], [0x95, 0xf4, 0x61, 0x83]);
        assert_eq!(g.0[8..10], [0xbb, 0x36]);
        assert_eq!(g.to_string(), "8361f495-f918-4793-bb36-efaf14b5d999");
        assert!(Guid::parse("nope").is_none());
        assert!(Guid::parse("8361f495-f918-4793-bb36-efaf14b5d99é").is_none());
    }

    #[test]
    fn listing_skips_junk() {
        let text = b"\r\r\nMaster.strings.bank - Generated GUIDs\r\r\n\
            event:/music/rain, 8361f495-f918-4793-bb36-efaf14b5d999\r\r\n\
            bus:/, zzz\r\r\nrandom, line\r\r\n";
        let map = parse_listing(text);
        assert_eq!(map.len(), 1);
        assert_eq!(map[&Guid::parse("8361f495-f918-4793-bb36-efaf14b5d999").unwrap()], "event:/music/rain");
    }
}

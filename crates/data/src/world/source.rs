//! Small helpers the `world` modules share: finding resource files, reading JSON, name hashes
//! and turning `CamelCase` ids into words.

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// What [`fnv1a`] gives for an empty name. The game stores it where a slot holds nothing.
pub const EMPTY_HASH: u32 = 0x811c_9dc5;

/// 32-bit FNV-1a, the hash the game uses to refer to outfits and constellation nodes by name.
pub fn fnv1a(name: &str) -> u32 {
    name.bytes().fold(EMPTY_HASH, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// `data/assets/initial/Data/Resources`: the JSON and Lua tables.
pub fn resources_dir(root: &Path) -> PathBuf {
    crate::game::install::assets_dir(root).join("initial/Data/Resources")
}

/// Reads a JSON list. Entries that do not fit `T` are dropped one by one, so a single odd row in a
/// future patch does not lose the table. Fails when the file is missing or is not a list.
pub fn read_list<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    let bytes = crate::files::read(path).with_context(|| format!("cannot read {}", file_label(path)))?;
    parse_list(&bytes).with_context(|| format!("cannot parse {}", file_label(path)))
}

pub fn parse_list<T: DeserializeOwned>(bytes: &[u8]) -> Result<Vec<T>> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    // The whole list at once is several times faster than going through `Value`.
    if let Ok(all) = serde_json::from_slice::<Vec<T>>(bytes) {
        return Ok(all);
    }
    let rows: Vec<serde_json::Value> = serde_json::from_slice(bytes)?;
    Ok(rows.into_iter().filter_map(|r| serde_json::from_value(r).ok()).collect())
}

fn file_label(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Splits an id into words: `BirthdayOreo_02` gives `Birthday Oreo 02`, `AP17Crab` gives `AP17 Crab`.
pub fn words(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    let mut out = String::with_capacity(id.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == ' ' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| chars.get(p)).copied().unwrap_or(' ');
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        let starts_word = c.is_uppercase()
            && (prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next.is_lowercase()));
        if starts_word && !out.ends_with(' ') && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
    }
    out.trim_end().to_string()
}

/// [`words`] in sentence case: `distantStormForTemple` gives `Distant storm for temple`.
pub fn sentence(id: &str) -> String {
    let mut out = String::new();
    for (i, word) in words(id).split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let keep = word.len() > 1 && word.chars().all(|c| c.is_uppercase() || c.is_ascii_digit());
        if keep {
            out.push_str(word);
        } else if i == 0 {
            let mut chars = word.chars();
            out.extend(chars.next().into_iter().flat_map(char::to_uppercase));
            out.push_str(&chars.as_str().to_lowercase());
        } else {
            out.push_str(&word.to_lowercase());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_published_vectors() {
        assert_eq!(fnv1a(""), EMPTY_HASH);
        assert_eq!(fnv1a("a"), 0xe40c_292c);
        assert_eq!(fnv1a("foobar"), 0xbf9c_f968);
    }

    #[test]
    fn ids_become_words() {
        assert_eq!(words("BirthdayOreo_02"), "Birthday Oreo 02");
        assert_eq!(words("AP17Crab"), "AP17 Crab");
        assert_eq!(words("__x"), "x");
        assert_eq!(sentence("distantStormForTemple"), "Distant storm for temple");
        assert_eq!(sentence("AP18FetchStart"), "AP18 fetch start");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn odd_rows_are_dropped_not_fatal() {
        #[derive(serde::Deserialize, Debug, PartialEq)]
        struct Row {
            name: String,
        }
        let rows: Vec<Row> = parse_list(b"\xef\xbb\xbf[{\"name\":\"a\"},{\"name\":5},{\"name\":\"b\"}]").unwrap();
        assert_eq!(rows.len(), 2);
        assert!(parse_list::<Row>(b"{}").is_err());
        assert!(parse_list::<Row>(b"").is_err());
    }
}

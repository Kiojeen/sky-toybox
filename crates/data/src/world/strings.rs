//! The game's own words, from `data/Strings/<language>.lproj/Localizable.strings`. The Android
//! version shows the same files, made by [`super::arsc`].
//!
//! The files are Apple string tables: UTF-8, one `"key" = "value";` per entry, `/* */` comments,
//! backslash escapes. English is the folder `Base.lproj`. Values carry light markup (`<b>`,
//! `<2>..</2>`, `<candle/>`, `{{1}}`) that [`Strings::plain`] removes.
//!
//! Spirits, seasons, realms and many levels have direct names. Outfit items mostly do not: the
//! shop receives those from a server. [`Strings::item_name`] therefore only answers where a shop
//! pack is clearly named after the item; see `World::worn_by` for a second way to describe one.

use super::places::Landmark;
use super::source::words;
use crate::kid::catalog::OutfitSlot;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Folder name of the English table.
pub const ENGLISH: &str = "Base";
/// What a language's table is called.
pub(crate) const FILE: &str = "Localizable.strings";
const SHOP: &str = "commerce_item_name_";
const CONSUMABLE: &str = "consumable_name_";

/// One language with English behind it.
#[derive(Clone, Debug, Default)]
pub struct Strings {
    /// Folder name without `.lproj`, e.g. `Base`, `de`, `zh-Hans`.
    pub language: String,
    table: HashMap<String, String>,
    english: HashMap<String, String>,
    /// Shop and consumable keys by their name with the underscores removed.
    shop: HashMap<String, String>,
    consumables: HashMap<String, String>,
    /// Title key of each level, from the map table.
    level_keys: HashMap<String, String>,
}

/// Languages the install has, English first, then by folder name.
pub fn languages(root: &Path) -> Vec<String> {
    let mut found: Vec<String> = crate::files::read_dir(strings_dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| crate::files::is_file(e.path().join(FILE)))
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".lproj")?.to_string()))
        .collect();
    found.sort_by_key(|l| (l != ENGLISH, l.clone()));
    found
}

/// What a language calls itself, for a picker.
pub fn language_label(folder: &str) -> &str {
    match folder {
        ENGLISH => "English",
        "de" => "Deutsch",
        "es" => "Español",
        "fr" => "Français",
        "id" => "Bahasa Indonesia",
        "it" => "Italiano",
        "ja" => "日本語",
        "ko" => "한국어",
        "pt" => "Português",
        "ru" => "Русский",
        "th" => "ไทย",
        "vi" => "Tiếng Việt",
        "zh-Hans" => "简体中文",
        "zh-Hant" => "繁體中文",
        other => other,
    }
}

fn strings_dir(root: &Path) -> PathBuf {
    let assets = crate::game::install::assets_dir(root);
    assets.parent().unwrap_or(root).join("Strings")
}

fn read_table(root: &Path, language: &str) -> Result<HashMap<String, String>> {
    let path = strings_dir(root).join(format!("{language}.lproj")).join(FILE);
    let bytes = crate::files::read(&path).with_context(|| format!("no string table for {language}"))?;
    Ok(parse_table(&decode_text(&bytes)))
}

/// Apple's tools also write UTF-16 tables, so a byte order mark is honoured.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |decode: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| decode([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, ..] => utf16(u16::from_le_bytes),
        [0xfe, 0xff, ..] => utf16(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).into_owned(),
    }
}

/// Reads every complete `"key" = "value";` entry. Text that fits no entry is stepped over, so a
/// damaged line costs that line only.
pub fn parse_table(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::with_capacity(text.len() / 80);
    let mut rest = text;
    while let Some(at) = rest.find(['"', '/']) {
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.find("*/").map_or("", |end| &comment[end + 2..]);
            continue;
        }
        if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
            continue;
        }
        let Some((key, after_key)) = quoted(rest) else {
            rest = &rest[1..];
            continue;
        };
        let value = after_key.trim_start().strip_prefix('=').map(str::trim_start).and_then(quoted);
        let Some((value, after)) = value else {
            rest = after_key;
            continue;
        };
        out.insert(key, value);
        rest = after;
    }
    out
}

/// A quoted string at the start of `s`, unescaped, and what follows it. Values may span lines.
fn quoted(s: &str) -> Option<(String, &str)> {
    let body = s.strip_prefix('"')?;
    let bytes = body.as_bytes();
    let mut end = 0;
    let mut escaped = false;
    while *bytes.get(end)? != b'"' {
        if bytes[end] == b'\\' {
            escaped = true;
            end += 1;
        }
        end += 1;
    }
    let raw = body.get(..end)?;
    let text = if escaped { unescape(raw) } else { raw.to_string() };
    Some((text, &body[end + 1..]))
}

fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') | None => {}
            Some('U' | 'u') => {
                let hex: String = chars.clone().take(4).collect();
                if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(ch);
                    chars.nth(3);
                }
            }
            Some(other) => out.push(other),
        }
    }
    out
}

/// Removes `<tag>` markup and tidies the spaces it leaves. A `<` that opens no tag stays.
pub fn strip_markup(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let is_tag = tail[1..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '/');
        match tail.find('>') {
            Some(end) if is_tag => rest = &tail[end + 1..],
            _ => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    let lines: Vec<String> = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    lines.join("\n").trim().to_string()
}

/// The text inside the first `<2>..</2>`, which the game uses to mark the subject of a sentence.
fn highlighted(value: &str) -> Option<&str> {
    let (_, rest) = value.split_once("<2>")?;
    rest.split_once("</2>").map(|(s, _)| s.trim())
}

impl Strings {
    /// Loads `language` with English behind it. Fails only when neither table can be read.
    pub fn load(root: &Path, language: &str) -> Result<Self> {
        let english = read_table(root, ENGLISH);
        let table = if language == ENGLISH { Ok(HashMap::new()) } else { read_table(root, language) };
        match (english, table) {
            (Err(e), Err(_)) => Err(e),
            (Err(e), Ok(t)) if t.is_empty() => Err(e),
            (english, table) => {
                let language = if table.is_ok() { language } else { ENGLISH };
                Ok(Self::from_tables(language, table.unwrap_or_default(), english.unwrap_or_default()))
            }
        }
    }

    pub fn from_tables(language: &str, table: HashMap<String, String>, english: HashMap<String, String>) -> Self {
        let squashed = |prefix: &str| -> HashMap<String, String> {
            let keys = english.keys().chain(table.keys());
            keys.filter_map(|k| Some((squash(k.strip_prefix(prefix)?), k.clone()))).collect()
        };
        let (shop, consumables) = (squashed(SHOP), squashed(CONSUMABLE));
        Strings { language: language.to_string(), table, english, shop, consumables, level_keys: HashMap::new() }
    }

    /// Lets [`Strings::level_name`] use the titles the map shows.
    pub fn set_landmarks(&mut self, landmarks: &[Landmark]) {
        for mark in landmarks {
            if self.get(&mark.title_key).is_none() {
                continue;
            }
            // The landmark named after the level speaks for the whole of it.
            let main = mark.id.eq_ignore_ascii_case(&mark.level);
            let key = mark.level.to_ascii_lowercase();
            if main || !self.level_keys.contains_key(&key) {
                self.level_keys.insert(key, mark.title_key.clone());
            }
        }
    }

    pub fn len(&self) -> usize {
        self.table.len().max(self.english.len())
    }

    pub fn is_empty(&self) -> bool {
        self.table.is_empty() && self.english.is_empty()
    }

    /// The stored value, markup included. Falls back to English.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.table.get(key).or_else(|| self.english.get(key)).map(String::as_str)
    }

    /// The value without markup. `None` when the key is missing or nothing is left.
    pub fn plain(&self, key: &str) -> Option<String> {
        self.get(key).map(strip_markup).filter(|s| !s.is_empty())
    }

    /// Every text whose key starts with `prefix`, without markup, in the order of the keys.
    pub fn starting(&self, prefix: &str) -> Vec<(String, String)> {
        let mut keys: Vec<&String> = self.english.keys().chain(self.table.keys()).filter(|k| k.starts_with(prefix)).collect();
        keys.sort();
        keys.dedup();
        keys.into_iter().filter_map(|k| Some((k.clone(), self.plain(k)?))).collect()
    }

    /// Name of a spirit, guide or shopkeeper by its `NpcDefs` name: `bellyscratch` is
    /// "Chill Sunbather". The same key names the spirit's collectible and constellation star.
    pub fn spirit_name(&self, npc: &str) -> Option<String> {
        self.plain(&format!("name_{npc}"))
    }

    /// Name of a season (`season_07`) or event edition (`mischief_25`).
    pub fn season_name(&self, key: &str) -> Option<String> {
        if let Some(n) = key.strip_prefix("season_") {
            return self.plain(&format!("name_season_{n}"));
        }
        let (event, year) = split_event(key);
        let board = match event.as_str() {
            "anniv" => "skyfest",
            "tot" => "competition",
            "ribbon" => "twinribbon",
            other => other,
        };
        let name = self.plain(&format!("eventboard_name_{board}"))?;
        Some(year.map_or(name.clone(), |y| format!("{name} {y}")))
    }

    /// Title of a level by its folder name, as the map and loading screens show it.
    pub fn level_name(&self, level: &str) -> Option<String> {
        let id = level.to_ascii_lowercase();
        // `name_` keys cover realms: the level `Dawn` is the whole isle, not its landmark.
        self.plain(&format!("name_{id}"))
            .or_else(|| self.level_keys.get(&id).and_then(|k| self.plain(k)))
            .or_else(|| self.plain(&format!("title_{id}_01")))
    }

    /// Name of a shared action such as `doublefive`. Solo emotes and stances have none in the
    /// files; the spirit that teaches them is the best description there is.
    pub fn emote_name(&self, collectible: &str) -> Option<String> {
        let key = format!("accept_{collectible}");
        self.get(&key).and_then(highlighted).map(strip_markup).filter(|s| !s.is_empty())
    }

    /// The game's heading for a group of emotes: `dance` is "Dance".
    pub fn emote_category(&self, key: &str) -> Option<String> {
        self.plain(&format!("emote_category_{key}"))
    }

    /// Name of an outfit piece, e.g. `CharSkyKid_Wing_FortuneDragon`, where the shop sells a pack
    /// named after it.
    pub fn item_name(&self, outfit: &str) -> Option<String> {
        if let Some(direct) = self.plain(&format!("outfit_name_{}", tail_key(outfit))) {
            return Some(direct);
        }
        let (slot, rest) = split_outfit(outfit)?;
        let key = shop_words(slot)
            .iter()
            .find_map(|word| self.shop.get(&format!("{rest}{word}")))
            .or_else(|| self.shop.get(rest.trim_end_matches(|c: char| c.is_ascii_digit())))?;
        let value = self.get(key)?;
        // "Returning Item." and the like come first in their own markup.
        let value = match value.trim_start().strip_prefix("<2>").and_then(|r| r.split_once("</2>")) {
            Some((note, name)) if note.trim_end().ends_with('.') && !name.trim().is_empty() => name,
            _ => value,
        };
        let name = strip_markup(value);
        // A bundle's name says nothing about the one piece.
        let bundle = self.english.get(key).is_some_and(|v| ["Pack", "Bundle"].iter().any(|w| v.contains(w)));
        (!bundle && !name.is_empty()).then_some(name)
    }

    /// Name of a placeable prop by its `PlaceableDefs` name, or by its outfit name.
    pub fn prop_name(&self, prop: &str) -> Option<String> {
        let id = prop.strip_prefix("CharSkyKid_Prop_").unwrap_or(prop);
        self.item_name(&format!("CharSkyKid_Prop_{id}"))
            .or_else(|| self.consumables.get(&squash(id)).and_then(|k| self.plain(k)))
    }
}

/// `mischief_25` gives (`mischief`, 2025).
pub(super) fn split_event(key: &str) -> (String, Option<u32>) {
    let key = key.trim_matches('_');
    let (name, year) = match key.rsplit_once('_') {
        Some((name, yy)) if yy.len() == 2 => match yy.parse::<u32>() {
            Ok(y) => (name, Some(2000 + y)),
            Err(_) => (key, None),
        },
        _ => (key, None),
    };
    (name.to_ascii_lowercase(), year)
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| *c != '_').flat_map(char::to_lowercase).collect()
}

/// `CharSkyKid_Hat_Birthday_Hat_03` gives `hat_birthday_hat_03`, and drops the slot if repeated.
fn tail_key(outfit: &str) -> String {
    let rest = outfit.strip_prefix("CharSkyKid_").unwrap_or(outfit);
    let rest = rest.split_once('_').map_or(rest, |(_, r)| r);
    words(rest).replace(' ', "_").to_ascii_lowercase()
}

/// Slot and squashed name of `CharSkyKid_<Slot>_<Name>_<NN>`, without the number.
fn split_outfit(outfit: &str) -> Option<(OutfitSlot, String)> {
    let (slot, name) = outfit.strip_prefix("CharSkyKid_")?.split_once('_')?;
    let slot = OutfitSlot::from_type_str(&slot.to_ascii_lowercase())?;
    let name = match name.rsplit_once('_') {
        Some((n, digits)) if digits.chars().all(|c| c.is_ascii_digit()) => n,
        _ => name,
    };
    let name = squash(name);
    (name.len() > 3).then_some((slot, name))
}

/// Words a shop key may add for the slot: `fortune_dragoncape` is the `wing` `FortuneDragon`.
fn shop_words(slot: OutfitSlot) -> &'static [&'static str] {
    match slot {
        OutfitSlot::Wing => &["", "cape", "wing", "wings", "shawl", "stole", "poncho"],
        OutfitSlot::Hat => &["", "hat", "cap"],
        OutfitSlot::Hair => &["", "hair", "wig"],
        OutfitSlot::Body => &["", "dress", "outfit", "suit"],
        OutfitSlot::Mask => &["", "mask"],
        OutfitSlot::Face => &["", "glasses"],
        OutfitSlot::Neck => &["", "necklace", "scarf"],
        OutfitSlot::Horn => &["", "earring", "earrings", "horns", "horn"],
        OutfitSlot::Feet => &["", "shoes", "boots"],
        OutfitSlot::Prop => &["", "prop"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[(&str, &str)]) -> HashMap<String, String> {
        rows.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn parses_entries_comments_and_escapes() {
        let t = parse_table(
            "/* \"not\" = \"this\"; */\r\n// nor \"this\" = \"one\";\r\n\"a\" = \"one \\\"two\\\"\\nthree\";\r\n\
             \"broken\" \"b\"=\"x\";\n\"c\" = \"caf\\U00e9\";\n\"open\" = \"never",
        );
        assert_eq!(t["a"], "one \"two\"\nthree");
        assert_eq!(t["b"], "x");
        assert_eq!(t["c"], "café");
        assert_eq!(t.len(), 3);
        assert!(parse_table("").is_empty());
        assert!(parse_table("\"\\").is_empty());
    }

    #[test]
    fn reads_utf16_tables() {
        let mut le = vec![0xff, 0xfe];
        le.extend("\"k\" = \"ü\";".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(parse_table(&decode_text(&le))["k"], "ü");
        assert_eq!(decode_text(&[0xfe, 0xff]), "");
    }

    #[test]
    fn markup_is_removed() {
        assert_eq!(strip_markup("Offer <candle/> to <2>a  friend</2>"), "Offer to a friend");
        assert_eq!(strip_markup("1 < 2 and <3"), "1 < 2 and <3");
        assert_eq!(strip_markup("<b></b>"), "");
    }

    #[test]
    fn falls_back_to_english() {
        let s = Strings::from_tables(
            "xx",
            table(&[("name_hop", "Hüpfer")]),
            table(&[("name_hop", "Hopper"), ("name_run", "<b>Runner</b>")]),
        );
        assert_eq!(s.spirit_name("hop").as_deref(), Some("Hüpfer"));
        assert_eq!(s.spirit_name("run").as_deref(), Some("Runner"));
        assert_eq!(s.spirit_name("sit"), None);
    }

    #[test]
    fn names_by_kind() {
        let mut s = Strings::from_tables(
            ENGLISH,
            HashMap::new(),
            table(&[
                ("name_season_07", "Season of Testing"),
                ("eventboard_name_mischief", "Days of Pranks"),
                ("accept_fistbump", "Unlock <2>Fist Bump</2>?"),
                ("accept_tier", "Upgrade?"),
                ("commerce_item_name_test_dragoncape", "<2>Back again.</2>Dragon Stole"),
                ("commerce_item_name_test_box", "Box Pack"),
                ("consumable_name_glow_worm", "Glow worm"),
                ("title_hill_01", "Old Hill"),
                ("title_top_01", "The Top"),
                ("outfit_name_party_hat_03", "Party Hat"),
            ]),
        );
        s.set_landmarks(&[
            Landmark { id: "Top".into(), level: "Peak".into(), title_key: "title_top_01".into(), ..Default::default() },
            Landmark { id: "Gone".into(), level: "Gone".into(), title_key: "nothing".into(), ..Default::default() },
        ]);
        assert_eq!(s.season_name("season_07").as_deref(), Some("Season of Testing"));
        assert_eq!(s.season_name("mischief_25").as_deref(), Some("Days of Pranks 2025"));
        assert_eq!(s.season_name("other_25"), None);
        assert_eq!(s.emote_name("fistbump").as_deref(), Some("Fist Bump"));
        assert_eq!(s.emote_name("tier"), None);
        assert_eq!(s.item_name("CharSkyKid_Wing_TestDragon").as_deref(), Some("Dragon Stole"));
        assert_eq!(s.item_name("CharSkyKid_Hat_TestDragon"), None);
        assert_eq!(s.item_name("CharSkyKid_Prop_TestBox_01"), None);
        assert_eq!(s.item_name("CharSkyKid_Hat_PartyHat_03").as_deref(), Some("Party Hat"));
        assert_eq!(s.prop_name("GlowWorm").as_deref(), Some("Glow worm"));
        assert_eq!(s.level_name("Hill").as_deref(), Some("Old Hill"));
        assert_eq!(s.level_name("Peak").as_deref(), Some("The Top"));
        assert_eq!(s.level_name("Gone"), None);
    }

    #[test]
    fn event_keys() {
        assert_eq!(split_event("_style_26"), ("style".into(), Some(2026)));
        assert_eq!(split_event("TwinRibbon"), ("twinribbon".into(), None));
        assert_eq!(split_event("mischief_"), ("mischief".into(), None));
    }
}

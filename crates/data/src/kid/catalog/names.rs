//! Names of seasons and pieces as a person would write them.

use super::*;

/// Season names for when the game's string tables cannot be read;
/// `world::strings::Strings::season_name` is the first choice.
pub fn humanize_season(s: &str) -> String {
    if s.is_empty() {
        return "Base / Realm".to_string();
    }
    match s {
        "season_01" => "Season 1".into(),
        "season_02" => "Gratitude".into(),
        "season_03" => "Lightseekers".into(),
        "season_04" => "Belonging".into(),
        "season_05" => "Rhythm".into(),
        "season_06" => "Enchantment".into(),
        "season_07" => "Sanctuary".into(),
        "season_08" => "Prophecy".into(),
        "season_09" => "Dreams".into(),
        "season_10" => "Assembly".into(),
        "season_11" => "The Little Prince".into(),
        "season_12" => "Flight".into(),
        "season_13" => "Abyss".into(),
        "season_14" => "Performance".into(),
        "season_15" => "Shattering".into(),
        "season_16" => "Aurora".into(),
        "season_17" => "Remembrance".into(),
        "season_18" => "Passage".into(),
        "season_19" => "Moments".into(),
        "season_20" => "Revival".into(),
        "season_21" => "Nine-Colored Deer".into(),
        "season_22" => "Nesting".into(),
        "season_23" => "Duets".into(),
        "season_24" => "Moomin".into(),
        "season_25" => "Radiance".into(),
        "season_26" => "Blue Bird".into(),
        "season_27" => "Two Embers".into(),
        "season_28" => "Migration".into(),
        "season_29" => "Season 29".into(),
        "season_30" => "Season 30".into(),
        "season_31" => "Season 31".into(),
        "season_32" => "Season 32".into(),
        other => {
            if let Some((ev, yr)) = other.split_once('_') {
                let ev_name = match ev {
                    "bloom" => "Days of Bloom",
                    "feast" => "Days of Feast",
                    "fortune" => "Days of Fortune",
                    "mischief" => "Days of Mischief",
                    "love" => "Days of Love",
                    "nature" => "Days of Nature",
                    "sunlight" => "Days of Sunlight",
                    "moonlight" => "Days of Moonlight",
                    "anniv" => "Anniversary",
                    "color" => "Days of Color",
                    "rainbow" => "Days of Rainbow",
                    "style" => "Days of Style",
                    "music" => "Days of Music",
                    "summer" => "Days of Summer",
                    "treasure" => "Days of Treasure",
                    "camping" => "Days of Camping",
                    "ivory" => "Ivory",
                    "sanrio" => "Cinnamoroll",
                    "tot" => "Tournament of Triumph",
                    _ => ev,
                };
                if yr.is_empty() {
                    ev_name.to_string()
                } else {
                    format!("{ev_name} '{yr}")
                }
            } else {
                other.to_string()
            }
        }
    }
}

/// Sort key placing Base / Realm first, then chronological Sky Seasons, then Days/Events.
pub fn season_sort_key(raw_season: &str, label: &str) -> (u8, u32, String) {
    if raw_season.is_empty() {
        return (0, 0, label.to_string());
    }
    if let Some(num_str) = raw_season.strip_prefix("season_")
        && let Ok(n) = num_str.parse::<u32>() {
            return (1, n, label.to_string());
        }
    (2, 0, label.to_ascii_lowercase())
}

pub(super) fn humanize_outfit_name(raw_name: &str, slot: OutfitSlot) -> String {
    let mut s = raw_name
        .strip_prefix("CharSkyKid_")
        .unwrap_or(raw_name);
    let slot_prefixes = [
        "Body_", "Wing_", "Hair_", "Hat_", "Mask_", "Face_", "Horn_", "Neck_", "Feet_", "Prop_",
    ];
    for p in slot_prefixes {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest;
            break;
        }
    }
    if s == "None" {
        return format!("None ({})", slot.label());
    }
    // Strip leading APxx season tag if present
    if let Some(rest) = s.strip_prefix("AP")
        && rest.len() > 2 && rest.as_bytes()[0].is_ascii_digit() && rest.as_bytes()[1].is_ascii_digit() {
            s = &rest[2..];
        }
    s = s.trim_start_matches('_');

    // Insert spaces at CamelCase / underscore boundaries
    let mut out = String::with_capacity(s.len() + 8);
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            continue;
        }
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if (prev.is_lowercase() || (prev.is_uppercase() && next_lower) || prev.is_ascii_digit())
                && !out.ends_with(' ') {
                    out.push(' ');
                }
        }
        out.push(c);
    }
    out.trim().to_string()
}

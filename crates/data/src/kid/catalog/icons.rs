//! Pictures of emotes and stances, found by name.

use super::*;

/// Maps a real animation clip to the expression icon the game uses for it.
#[derive(Clone, Debug)]
pub struct EmoteIconIndex {
    /// Longest token first. Token must begin a word in the clip name.
    keys: Vec<(String, String)>,
}

#[derive(Deserialize)]
struct RawCollectible {
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    params: String,
    #[serde(default, rename = "type")]
    kind: String,
}

impl EmoteIconIndex {
    pub(super) fn load(path: &Path, regions: &HashMap<String, IconRegion>) -> Self {
        let mut map: HashMap<String, String> = HashMap::new();
        let Ok(text) = crate::files::read_to_string(path) else {
            return Self { keys: Vec::new() };
        };
        let Ok(rows) = serde_json::from_str::<Vec<RawCollectible>>(&text) else {
            return Self { keys: Vec::new() };
        };
        for row in rows {
            if row.kind == "attitude" || row.icon.is_empty() {
                continue;
            }
            let Some(region) = resolve_icon_region(&row.icon, regions) else {
                continue;
            };
            for key in [alnum_lower(&row.name), strip_emote_suffix(&alnum_lower(&row.params))] {
                if key.len() >= 3 && !key.chars().all(|c| c.is_ascii_digit()) {
                    map.entry(key).or_insert_with(|| region.clone());
                }
            }
        }
        let mut keys: Vec<(String, String)> = map.into_iter().collect();
        keys.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
        Self { keys }
    }

    /// Stance and friend-action clips use their real icons. Unmatched clips return none
    /// instead of a substring guess (that turned stands into handstands and sits into confetti).
    pub fn resolve(&self, anim_name: &str, display_name: &str) -> Option<String> {
        if let Some(icon) = stance_or_sit_icon(anim_name) {
            return Some(icon.to_string());
        }
        let clip = alnum_lower(anim_name);
        if let Some(icon) = self.match_keys(&clip) {
            return Some(icon);
        }
        let display = alnum_lower(display_name);
        if display != clip {
            self.match_keys(&display)
        } else {
            None
        }
    }

    fn match_keys(&self, hay: &str) -> Option<String> {
        if let Some(icon) = self.find_key(hay) {
            return Some(icon);
        }
        if let Some(rest) = hay.strip_prefix("offer")
            && rest.len() >= 3 {
                return self.find_key(rest);
            }
        None
    }

    fn find_key(&self, hay: &str) -> Option<String> {
        self.keys
            .iter()
            .find(|(key, _)| key_at_token_start(hay, key))
            .map(|(_, icon)| icon.clone())
    }
}

fn resolve_icon_region(icon: &str, regions: &HashMap<String, IconRegion>) -> Option<String> {
    if regions.contains_key(icon) {
        return Some(icon.to_string());
    }
    let stem = icon.strip_suffix("Anim")?;
    let frame = format!("{stem}0");
    regions.contains_key(&frame).then_some(frame)
}

fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn strip_emote_suffix(s: &str) -> String {
    s.strip_suffix("emote").filter(|rest| rest.len() >= 3).unwrap_or(s).to_string()
}

fn key_at_token_start(hay: &str, key: &str) -> bool {
    if key.len() < 3 || hay.len() < key.len() {
        return false;
    }
    let bytes = hay.as_bytes();
    let mut start = 0;
    while let Some(rel) = hay[start..].find(key) {
        let i = start + rel;
        let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if before_ok {
            return true;
        }
        start = i + 1;
    }
    false
}

/// Standing attitudes use `UiEmoteStance*`. Neutral sit / kneel / lie use the three sit frames.
fn stance_or_sit_icon(anim_name: &str) -> Option<&'static str> {
    let n = anim_name.to_ascii_lowercase();
    let pose = n.contains("idlestand")
        || n.contains("idlesit")
        || n.contains("idlesquat")
        || n.contains("idlesleep")
        || n.starts_with("sleep")
        || n == "idle";
    if pose {
        let attitude = if n.contains("handsout") {
            Some("UiEmoteStanceWide")
        } else if n.contains("tough") {
            Some("UiEmoteStanceHero")
        } else if n.contains("sneak") {
            Some("UiEmoteStanceSneak")
        } else if n.contains("proud") {
            Some("UiEmoteStanceCrossArm")
        } else if n.contains("solemn") {
            Some("UiEmoteStanceSolemn")
        } else if n.contains("sass") {
            Some("UiEmoteStanceSassy")
        } else if n.contains("lazy") {
            Some("UiEmoteStanceLazyCool")
        } else if n.contains("wise") || n.contains("think") {
            Some("UiEmoteStanceWise")
        } else if n.contains("timid") || n.contains("nervous") {
            Some("UiEmoteStanceTimid")
        } else if n.contains("nerdy") {
            Some("UiEmoteStanceNerdy")
        } else if n.contains("injur") {
            Some("UiEmoteStanceInjured")
        } else if n.contains("sad") || n.contains("weak") {
            Some("UiEmoteStanceSad")
        } else if n.contains("guard") {
            Some("UiEmoteStanceGuard")
        } else if n.contains("idlestand") || n == "idle" {
            Some("UiEmoteStanceDefault")
        } else {
            None
        };
        if let Some(icon) = attitude {
            return Some(icon);
        }
    }
    if n.contains("idlesleep") || n.starts_with("sleep") {
        return Some("UiEmoteSit2");
    }
    if n.contains("idlesquat") || n.contains("kneel") {
        return Some("UiEmoteSit0");
    }
    if n.contains("idlesit") || n == "sit" || n.starts_with("sit") || n.starts_with("gosit") {
        return Some("UiEmoteSit1");
    }
    None
}

pub(super) fn extract_nth_quoted_after(s: &str, marker: &str, skip: usize) -> Option<String> {
    let idx = s.find(marker)? + marker.len();
    let mut rest = &s[idx..];
    for i in 0..=skip {
        let q1 = rest.find('"')? + 1;
        let q2 = rest[q1..].find('"')?;
        let val = &rest[q1..q1 + q2];
        if i == skip {
            return Some(val.to_string());
        }
        rest = &rest[q1 + q2 + 1..];
    }
    None
}

pub(super) fn extract_field_quoted(s: &str, field: &str) -> Option<String> {
    let idx = s.find(field)?;
    let rest = &s[idx + field.len()..];
    let eq = rest.find('=')?;
    let after_eq = &rest[eq + 1..];
    let q1 = after_eq.find('"')? + 1;
    let q2 = after_eq[q1..].find('"')?;
    Some(after_eq[q1..q1 + q2].to_string())
}

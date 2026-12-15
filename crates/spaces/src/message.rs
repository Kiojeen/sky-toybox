//! Messages left for other players, and the questions the game puts at its shrines.

use anyhow::Result;
use data::world::source::{read_list, resources_dir};
use data::world::strings::Strings;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What carries the words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Paper {
    #[default]
    Boat,
    Candle,
    Stone,
    Lantern,
    Crane,
    Gondola,
    Lotus,
    Rose,
}

impl Paper {
    pub const ALL: [Paper; 8] =
        [Self::Boat, Self::Candle, Self::Stone, Self::Lantern, Self::Crane, Self::Gondola, Self::Lotus, Self::Rose];

    pub fn label(self) -> &'static str {
        match self {
            Self::Boat => "Boat",
            Self::Candle => "Candle",
            Self::Stone => "Stone",
            Self::Lantern => "Lantern",
            Self::Crane => "Crane",
            Self::Gondola => "Gondola",
            Self::Lotus => "Lotus",
            Self::Rose => "Rose",
        }
    }

    /// Where the game takes it.
    pub fn place(self) -> &'static str {
        match self {
            Self::Boat | Self::Gondola | Self::Lotus => "Floats on water. One for each area; a new one takes the place of the old.",
            Self::Candle => "Stands at a message shrine. One for each shrine.",
            Self::Stone => "Stands on the ground where messages are allowed.",
            Self::Lantern | Self::Crane | Self::Rose => "Works like a boat with another look. One for each area.",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub id: u64,
    pub paper: Paper,
    pub text: String,
    /// Folder name of the level it is meant for; empty while undecided.
    pub level: String,
    /// The question it answers.
    pub prompt: String,
}

/// How long a text is, in the ways a game may count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Length {
    pub letters: usize,
    pub words: usize,
    pub lines: usize,
    pub bytes: usize,
}

pub fn length(text: &str) -> Length {
    let t = text.trim();
    Length { letters: t.chars().count(), words: t.split_whitespace().count(), lines: t.lines().count(), bytes: t.len() }
}

impl Message {
    /// "Boat: the first words…", for lists.
    pub fn title(&self) -> String {
        let first = self.text.trim().lines().next().unwrap_or_default();
        if first.is_empty() {
            return format!("Empty {}", self.paper.label().to_lowercase());
        }
        let mut t: String = first.chars().take(40).collect();
        if first.chars().count() > 40 {
            t = format!("{}…", t.trim_end());
        }
        t
    }
}

/// What a subject of the game's is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// Asked at a message shrine.
    Message,
    /// The theme of a memory shrine.
    Memory,
    /// The theme of a building shrine.
    Space,
}

/// A question or theme the game puts up, to start from.
#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub about: About,
    pub text: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Raw {
    pool_type: String,
    prompt: String,
}

pub fn load_prompts(root: &Path, strings: &Strings) -> Result<Vec<Prompt>> {
    let raw: Vec<Raw> = read_list(&resources_dir(root).join("SocialFeedPrompts.json"))?;
    let about = |pool: &str| if pool.starts_with("Recording") { About::Memory } else { About::Space };
    let themes = raw.into_iter().filter_map(|r| Some(Prompt { about: about(&r.pool_type), text: strings.plain(&r.prompt)? }));
    let questions = strings
        .starting("meditation_shrine_")
        .into_iter()
        // Some belong to quests that begin at a shrine, or ask whether to wait for the day.
        .filter(|(key, text)| text.ends_with('?') && !key.contains("_fetch_") && !key.contains("_dawn_to_"))
        .map(|(_, text)| Prompt { about: About::Message, text });
    // Shrines share some of their themes.
    let mut out: Vec<Prompt> = Vec::new();
    for p in themes.chain(questions) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_titles() {
        let l = length("  Hello wörld\nagain ");
        assert_eq!(l, Length { letters: 17, words: 3, lines: 2, bytes: 18 });
        assert_eq!(length("   "), Length { letters: 0, words: 0, lines: 0, bytes: 0 });
        let m = Message { text: "a".repeat(60), ..Message::default() };
        assert_eq!(m.title().chars().count(), 41);
        assert_eq!(Message::default().title(), "Empty boat");
    }

    #[test]
    fn the_install_has_questions() {
        let Some(root) = data::testing::game_root("the_install_has_questions") else { return };
        let strings = Strings::load(&root, "Base").unwrap();
        let p = load_prompts(&root, &strings).unwrap();
        for about in [About::Message, About::Memory, About::Space] {
            assert!(p.iter().filter(|p| p.about == about).count() > 8, "{about:?}");
        }
    }
}

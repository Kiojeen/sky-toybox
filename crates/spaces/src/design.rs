//! Our own file for sharing a design with another player. Plain JSON, described in
//! `docs/spaces.md`. It holds what was made and never who made it or any account.

use crate::memory::Memory;
use crate::message::Message;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "toybox-design";
pub const VERSION: u32 = 1;
/// Ending of the files, so that they are told from other JSON at a glance.
pub const ENDING: &str = "design.json";
const MAX_TEXT: usize = 20_000;

/// A shared space, a memory or a message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub format: String,
    pub version: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Folder name of the level it was made for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub level: String,
    /// Name of the shared space there, for a space.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    /// Items, measured in level units from the middle of the place along the level's axes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<DesignItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
    /// The level point the steps of a memory are measured from; their places are in tenths of a
    /// level unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesignItem {
    /// The item's name in the game.
    pub item: String,
    pub at: [f32; 3],
    /// Quaternion x, y, z, w.
    #[serde(default = "no_turn")]
    pub turn: [f32; 4],
    #[serde(default = "ones", skip_serializing_if = "is_ones")]
    pub stretch: [f32; 3],
    /// A name the maker gave it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

fn no_turn() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn ones() -> [f32; 3] {
    [1.0; 3]
}

fn is_ones(v: &[f32; 3]) -> bool {
    *v == [1.0; 3]
}

impl Design {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            title: title.into(),
            notes: String::new(),
            level: String::new(),
            space: String::new(),
            items: Vec::new(),
            memory: None,
            from: None,
            message: None,
        }
    }

    /// Whether some JSON text is one of these files, without reading all of it.
    pub fn is_one(text: &str) -> bool {
        #[derive(Deserialize)]
        struct Head {
            format: String,
        }
        serde_json::from_str::<Head>(text).is_ok_and(|h| h.format == FORMAT)
    }

    pub fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() <= crate::layout::MAX_BYTES, "the file is too large for a design");
        if !Self::is_one(text) {
            bail!("this is not a design from Sky Toybox");
        }
        let mut d: Self = serde_json::from_str(text).context("the design is damaged")?;
        ensure!(d.version <= VERSION, "the design was made by a newer Sky Toybox");
        ensure!(d.items.len() <= crate::layout::MAX_ITEMS, "the design has too many items");
        for (i, it) in d.items.iter_mut().enumerate() {
            let fine = !it.item.is_empty()
                && it.item.len() <= 160
                && it.at.iter().all(|v| v.is_finite() && v.abs() < 1.0e5)
                && it.turn.iter().all(|v| v.is_finite())
                && it.stretch.iter().all(|v| v.is_finite() && *v > 0.0 && *v <= 1000.0);
            ensure!(fine, "item {} of the design is damaged", i + 1);
            it.turn = crate::layout::whole(it.turn).to_array();
            cut(&mut it.name, 120);
            cut(&mut it.group, 120);
        }
        cut(&mut d.title, 200);
        cut(&mut d.notes, MAX_TEXT);
        if let Some(m) = &mut d.memory {
            m.repair();
        }
        d.from = d.from.filter(|p| p.iter().all(|v| v.is_finite() && v.abs() < 1.0e6));
        if let Some(m) = &mut d.message {
            cut(&mut m.text, MAX_TEXT);
            cut(&mut m.prompt, 500);
            cut(&mut m.level, 120);
        }
        Ok(d)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// Shortens text from a file to `most` characters.
pub(crate) fn cut(s: &mut String, most: usize) {
    if let Some((i, _)) = s.char_indices().nth(most) {
        s.truncate(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn designs_round_trip() {
        let mut d = Design::new("Tea corner");
        d.level = "Some_Level".into();
        d.space = "some_stage".into();
        d.items.push(DesignItem {
            item: "Item_Chair".into(),
            at: [1.0, 0.0, -2.5],
            turn: no_turn(),
            stretch: ones(),
            name: String::new(),
            group: "Corner".into(),
            locked: true,
            hidden: false,
        });
        let text = d.to_text();
        assert!(Design::is_one(&text) && !text.contains("stretch") && !text.contains("hidden"));
        assert_eq!(Design::parse(&text).unwrap(), d);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(!Design::is_one(r#"{"name":"x","scenes":[]}"#) && Design::parse("{}").is_err());
        let with = |rest: &str| format!(r#"{{"format":"toybox-design","version":1,"title":"a",{rest}}}"#);
        assert!(Design::parse(&with(r#""items":[]"#)).is_ok());
        assert!(Design::parse(&with(r#""items":[{"item":"","at":[0,0,0]}]"#)).is_err());
        assert!(Design::parse(&with(r#""items":[{"item":"a","at":[0,0]}]"#)).is_err());
        assert!(Design::parse(&with(r#""items":[{"item":"a","at":[0,0,1e9]}]"#)).is_err());
        assert!(Design::parse(r#"{"format":"toybox-design","version":99,"title":"a"}"#).is_err());
    }
}

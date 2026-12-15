//! What the Textures section remembers about the user.

use serde::{Deserialize, Serialize};
use sky_data::game::texture::atlas::pack::PackOptions;
use sky_data::game::texture::atlas::pixels::DetectOptions;
use sky_data::game::texture::atlas::sheet::SpriteExport;
use sky_data::game::texture::save;
use std::path::{Path, PathBuf};

/// How many textures "Recent" keeps.
const RECENT: usize = 40;

/// Tile width in points.
pub const TILE: std::ops::RangeInclusive<f32> = 88.0..=220.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TexturePrefs {
    /// Item keys (`tex:Stem`, `sprite:Name`).
    pub favourites: Vec<String>,
    /// Newest first.
    pub recent: Vec<String>,
    pub list: bool,
    pub tile: f32,
    pub name_template: String,
    pub pixel_grid: bool,
    pub checker: bool,
    pub atlas: AtlasPrefs,
}

impl Default for TexturePrefs {
    fn default() -> Self {
        Self {
            favourites: Vec::new(),
            recent: Vec::new(),
            list: false,
            tile: 128.0,
            name_template: save::DEFAULT_TEMPLATE.into(),
            pixel_grid: true,
            checker: true,
            atlas: AtlasPrefs::default(),
        }
    }
}

impl TexturePrefs {
    pub fn is_favourite(&self, key: &str) -> bool {
        self.favourites.iter().any(|k| k == key)
    }

    pub fn toggle_favourite(&mut self, key: &str) {
        if let Some(i) = self.favourites.iter().position(|k| k == key) {
            self.favourites.remove(i);
        } else {
            self.favourites.push(key.to_owned());
        }
    }

    pub fn push_recent(&mut self, key: &str) {
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_owned());
        self.recent.truncate(RECENT);
    }
}

/// What sprites are shown on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Backdrop {
    #[default]
    Checker,
    Dark,
    Light,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SpriteSort {
    /// As in the Lua file.
    #[default]
    File,
    Name,
    /// Rows of the sheet, left to right.
    Position,
    Size,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AtlasPrefs {
    pub backdrop: Backdrop,
    pub custom: [u8; 3],
    pub outlines: bool,
    pub names: bool,
    /// Show sprites multiplied by their Lua colour.
    pub tints: bool,
    pub grid: bool,
    /// Keep edited edges on whole pixels.
    pub snap: bool,
    /// Show positions as UVs instead of pixels.
    pub uv: bool,
    pub sort: SpriteSort,
    pub export: SpriteExport,
    pub pack: PackOptions,
    pub detect: DetectOptions,
    /// Project files, newest first.
    pub recent: Vec<PathBuf>,
}

impl Default for AtlasPrefs {
    fn default() -> Self {
        Self {
            backdrop: Backdrop::Checker,
            custom: [70, 110, 150],
            outlines: true,
            names: false,
            tints: true,
            grid: true,
            snap: true,
            uv: false,
            sort: SpriteSort::File,
            export: SpriteExport::default(),
            pack: PackOptions::default(),
            detect: DetectOptions::default(),
            recent: Vec::new(),
        }
    }
}

impl AtlasPrefs {
    pub fn push_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favourites_toggle_and_recent_is_bounded() {
        let mut p = TexturePrefs::default();
        p.toggle_favourite("a");
        assert!(p.is_favourite("a"));
        p.toggle_favourite("a");
        assert!(!p.is_favourite("a"));
        for i in 0..60 {
            p.push_recent(&format!("k{i}"));
        }
        p.push_recent("k30");
        assert_eq!((p.recent.len(), p.recent[0].as_str()), (RECENT, "k30"));
        let old: TexturePrefs = serde_json::from_str(r#"{"list":true,"gone":1}"#).unwrap();
        assert!(old.list && old.checker);
    }
}

//! What the Music section remembers about the user.

use super::files::Format;
use audio::bank::wav::WavFormat;
use music::midi::{Map, Wanted};
use music::sheet::Grid;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What is written on the pad's keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Labels {
    /// The computer key that plays it.
    #[default]
    Keys,
    /// Its pitch, such as C4.
    Notes,
    /// Row and column, as note text has them: A1 to C5.
    Places,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicPrefs {
    pub labels: Labels,
    /// Bars counted before a recording.
    pub count_in: u8,
    pub click: bool,
    /// A recording takes the place of what the layer had there.
    pub replace: bool,
    /// Pull recorded notes to this grid.
    pub tidy: Grid,
    /// The timeline's grid.
    pub grid: Grid,
    pub device: Wanted,
    pub map: Map,
    pub format: Format,
    /// The last sheet that was open.
    pub last: Option<PathBuf>,
    /// The sheet picture is on white paper.
    pub white: bool,
    /// The sheet picture shows every layer, not only the selected one.
    pub every_layer: bool,
    pub quality: WavFormat,
}

impl Default for MusicPrefs {
    fn default() -> Self {
        Self {
            labels: Labels::Keys,
            count_in: 1,
            click: true,
            replace: false,
            tidy: Grid::Free,
            grid: Grid::Quarter,
            device: Wanted::Any,
            map: Map::default(),
            format: Format::Studio,
            last: None,
            white: true,
            every_layer: true,
            quality: WavFormat::Pcm16,
        }
    }
}

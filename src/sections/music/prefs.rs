//! What the Music section remembers about the user.

use super::files::{Format, ScoreFile};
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
    /// Notation has a staff for every layer, not one pair for two hands.
    pub each_staff: bool,
    /// The kind of file staff notation is exported as.
    pub score_file: ScoreFile,
    pub quality: WavFormat,
    /// What is sent to the game.
    pub game: super::game::GamePrefs,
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
            each_staff: false,
            score_file: ScoreFile::Pdf,
            quality: WavFormat::Pcm16,
            game: super::game::GamePrefs::default(),
        }
    }
}

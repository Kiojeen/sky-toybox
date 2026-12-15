//! What the Audio section remembers about the user.

use serde::{Deserialize, Serialize};
use sky_audio::bank::wav::WavFormat;
use sky_audio::dsp::{FxSettings, Preset};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioPrefs {
    /// A sound plays as soon as it is picked.
    pub autoplay: bool,
    /// Go round at the loop points, the selection or the ends.
    pub looping: bool,
    /// The list shows the game's own names.
    pub file_names: bool,
    /// The user's own presets.
    pub presets: Vec<Preset>,
    pub fx: FxSettings,
    /// What the effects started from; see [`super::effects`].
    pub preset: String,
    pub export: ExportPrefs,
}

impl Default for AudioPrefs {
    fn default() -> Self {
        Self {
            autoplay: true,
            looping: false,
            file_names: false,
            presets: Vec::new(),
            fx: FxSettings::default(),
            preset: String::new(),
            export: ExportPrefs::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportPrefs {
    pub format: WavFormat,
    /// Through the effects of the Effects panel.
    pub effects: bool,
    /// Write loop points where the sound has them.
    pub loops: bool,
    /// Let echoes and reverb ring out after the end.
    pub tail: bool,
}

impl Default for ExportPrefs {
    fn default() -> Self {
        Self { format: WavFormat::Pcm16, effects: true, loops: true, tail: true }
    }
}

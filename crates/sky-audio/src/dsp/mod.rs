//! Audio processing: the effects chain, the playback engine and analysis.
//!
//! * [`settings`]: effect parameters and presets (all `Copy`).
//! * [`chain`]: the effects, in order: pitch, EQ, filter, distortion,
//!   bitcrusher, chorus/flanger, tremolo, echo, reverb, stereo, gain.
//! * [`engine`]: source reading at any speed/direction, level and fades, the
//!   chain, effect tails; used live and for offline rendering.
//! * [`analysis`]: FFT, spectrum, spectrogram, waveform peaks.

pub mod analysis;
pub mod chain;
pub mod engine;
pub mod filters;
pub mod pitch;
pub mod reverb;
pub mod settings;

#[cfg(test)]
mod tests;

pub use engine::{Engine, render_offline, render_with};
pub use settings::{FxSettings, Preset, builtin_presets};

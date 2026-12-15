//! Effect settings and presets. Everything is `Copy` so a whole chain's
//! settings can be handed to the audio thread without allocating.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speed {
    pub on: bool,
    /// Playback rate: 0.5 = half speed and an octave down.
    pub rate: f32,
    pub reverse: bool,
}

impl Default for Speed {
    fn default() -> Self {
        Self { on: false, rate: 1.0, reverse: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pitch {
    pub on: bool,
    pub semitones: f32,
    /// Grain length in milliseconds (longer: smoother, more echo-y).
    pub grain_ms: f32,
    pub mix: f32,
}

impl Default for Pitch {
    fn default() -> Self {
        Self { on: false, semitones: 0.0, grain_ms: 60.0, mix: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub on: bool,
    pub low: Band,
    pub mids: [Band; 3],
    pub high: Band,
}

impl Default for Band {
    fn default() -> Self {
        Self { freq: 1000.0, gain_db: 0.0, q: 1.0 }
    }
}

impl Default for Eq {
    fn default() -> Self {
        Self {
            on: false,
            low: Band { freq: 120.0, gain_db: 0.0, q: 0.707 },
            mids: [
                Band { freq: 400.0, gain_db: 0.0, q: 1.0 },
                Band { freq: 1500.0, gain_db: 0.0, q: 1.0 },
                Band { freq: 4000.0, gain_db: 0.0, q: 1.0 },
            ],
            high: Band { freq: 8000.0, gain_db: 0.0, q: 0.707 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::enum_variant_names)]
pub enum FilterKind {
    LowPass,
    HighPass,
    BandPass,
}

impl FilterKind {
    pub const ALL: [FilterKind; 3] = [Self::LowPass, Self::HighPass, Self::BandPass];
    pub fn label(self) -> &'static str {
        match self {
            Self::LowPass => "Low-pass",
            Self::HighPass => "High-pass",
            Self::BandPass => "Band-pass",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub on: bool,
    pub kind: FilterKind,
    pub cutoff: f32,
    /// Q: 0.707 is flat, higher rings at the cutoff.
    pub resonance: f32,
    /// 24 dB/octave instead of 12.
    pub steep: bool,
}

impl Default for Filter {
    fn default() -> Self {
        Self { on: false, kind: FilterKind::LowPass, cutoff: 2000.0, resonance: 0.707, steep: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistMode {
    Soft,
    Hard,
    Fold,
}

impl DistMode {
    pub const ALL: [DistMode; 3] = [Self::Soft, Self::Hard, Self::Fold];
    pub fn label(self) -> &'static str {
        match self {
            Self::Soft => "Warm",
            Self::Hard => "Hard clip",
            Self::Fold => "Fold",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Distortion {
    pub on: bool,
    pub mode: DistMode,
    pub drive_db: f32,
    /// Low-pass after the shaper, Hz.
    pub tone: f32,
    pub mix: f32,
}

impl Default for Distortion {
    fn default() -> Self {
        Self { on: false, mode: DistMode::Soft, drive_db: 12.0, tone: 8000.0, mix: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crusher {
    pub on: bool,
    pub bits: f32,
    /// Hold each sample this many output samples (1 = off).
    pub downsample: f32,
    pub mix: f32,
}

impl Default for Crusher {
    fn default() -> Self {
        Self { on: false, bits: 8.0, downsample: 4.0, mix: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chorus {
    pub on: bool,
    /// Flanger: short delay and feedback instead of a chorus.
    pub flanger: bool,
    pub rate_hz: f32,
    pub depth_ms: f32,
    pub delay_ms: f32,
    pub feedback: f32,
    pub mix: f32,
}

impl Default for Chorus {
    fn default() -> Self {
        Self { on: false, flanger: false, rate_hz: 0.8, depth_ms: 4.0, delay_ms: 18.0, feedback: 0.0, mix: 0.5 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tremolo {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub square: bool,
}

impl Default for Tremolo {
    fn default() -> Self {
        Self { on: false, rate_hz: 5.0, depth: 0.6, square: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delay {
    pub on: bool,
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
    pub ping_pong: bool,
    /// Echoes lose highs above this, Hz.
    pub damp_hz: f32,
}

impl Default for Delay {
    fn default() -> Self {
        Self { on: false, time_ms: 350.0, feedback: 0.45, mix: 0.35, ping_pong: false, damp_hz: 6000.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reverb {
    pub on: bool,
    /// 0..1: small room to huge hall.
    pub room: f32,
    /// 0..1: bright to dark.
    pub damping: f32,
    pub width: f32,
    pub mix: f32,
    pub predelay_ms: f32,
}

impl Default for Reverb {
    fn default() -> Self {
        Self { on: false, room: 0.7, damping: 0.4, width: 1.0, mix: 0.3, predelay_ms: 20.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stereo {
    pub on: bool,
    /// 0 = mono, 1 = as is, 2 = extra wide.
    pub width: f32,
    /// -1 left .. 1 right.
    pub pan: f32,
}

impl Default for Stereo {
    fn default() -> Self {
        Self { on: false, width: 1.0, pan: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    pub on: bool,
    /// Scale the source so its peak is at -1 dBFS.
    pub normalize: bool,
    pub fade_in_s: f32,
    pub fade_out_s: f32,
    pub gain_db: f32,
}

impl Default for Level {
    fn default() -> Self {
        Self { on: false, normalize: false, fade_in_s: 0.0, fade_out_s: 0.0, gain_db: 0.0 }
    }
}

/// The whole effects chain, in processing order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FxSettings {
    pub speed: Speed,
    pub pitch: Pitch,
    pub eq: Eq,
    pub filter: Filter,
    pub distortion: Distortion,
    pub crusher: Crusher,
    pub chorus: Chorus,
    pub tremolo: Tremolo,
    pub delay: Delay,
    pub reverb: Reverb,
    pub stereo: Stereo,
    pub level: Level,
}

impl FxSettings {
    /// True when nothing is switched on.
    pub fn is_clean(&self) -> bool {
        !(self.speed.on
            || self.pitch.on
            || self.eq.on
            || self.filter.on
            || self.distortion.on
            || self.crusher.on
            || self.chorus.on
            || self.tremolo.on
            || self.delay.on
            || self.reverb.on
            || self.stereo.on
            || self.level.on)
    }

    /// Effective playback rate and direction.
    pub fn rate(&self) -> f32 {
        if self.speed.on { self.speed.rate.clamp(0.1, 8.0) } else { 1.0 }
    }

    pub fn reversed(&self) -> bool {
        self.speed.on && self.speed.reverse
    }

    /// Short summary of what's switched on, for labels.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.speed.on {
            parts.push(format!("{:.2}×{}", self.speed.rate, if self.speed.reverse { " reversed" } else { "" }));
        }
        let on = [
            (self.pitch.on, "pitch"),
            (self.eq.on, "EQ"),
            (self.filter.on, "filter"),
            (self.distortion.on, "drive"),
            (self.crusher.on, "crush"),
            (self.chorus.on, if self.chorus.flanger { "flanger" } else { "chorus" }),
            (self.tremolo.on, "tremolo"),
            (self.delay.on, "echo"),
            (self.reverb.on, "reverb"),
            (self.stereo.on, "stereo"),
            (self.level.on, "level"),
        ];
        parts.extend(on.iter().filter(|(o, _)| *o).map(|(_, n)| n.to_string()));
        if parts.is_empty() { "no effects".into() } else { parts.join(", ") }
    }
}

/// A named set of settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub settings: FxSettings,
}

/// The built-in presets, in menu order.
pub fn builtin_presets() -> Vec<Preset> {
    let p = |name: &str, f: &dyn Fn(&mut FxSettings)| {
        let mut s = FxSettings::default();
        f(&mut s);
        Preset { name: name.to_string(), settings: s }
    };
    vec![
        p("Clean", &|_| {}),
        p("Cave", &|s| {
            s.reverb = Reverb { on: true, room: 0.88, damping: 0.25, width: 1.0, mix: 0.45, predelay_ms: 35.0 };
            s.delay = Delay { on: true, time_ms: 220.0, feedback: 0.3, mix: 0.18, ping_pong: true, damp_hz: 3500.0 };
            s.eq.on = true;
            s.eq.low.gain_db = 3.0;
            s.eq.high.gain_db = -4.0;
        }),
        p("Underwater", &|s| {
            s.filter = Filter { on: true, kind: FilterKind::LowPass, cutoff: 550.0, resonance: 2.5, steep: true };
            s.chorus = Chorus { on: true, flanger: false, rate_hz: 0.35, depth_ms: 6.0, delay_ms: 22.0, feedback: 0.2, mix: 0.6 };
            s.reverb = Reverb { on: true, room: 0.6, damping: 0.8, width: 0.8, mix: 0.35, predelay_ms: 10.0 };
            s.pitch = Pitch { on: true, semitones: -1.0, grain_ms: 80.0, mix: 1.0 };
        }),
        p("Radio", &|s| {
            s.filter = Filter { on: true, kind: FilterKind::BandPass, cutoff: 1600.0, resonance: 0.9, steep: true };
            s.distortion = Distortion { on: true, mode: DistMode::Soft, drive_db: 14.0, tone: 4500.0, mix: 0.8 };
            s.crusher = Crusher { on: true, bits: 10.0, downsample: 2.0, mix: 0.5 };
            s.stereo = Stereo { on: true, width: 0.0, pan: 0.0 };
            s.level = Level { on: true, normalize: true, gain_db: -2.0, ..Level::default() };
        }),
        p("Spirit echo", &|s| {
            s.delay = Delay { on: true, time_ms: 420.0, feedback: 0.62, mix: 0.42, ping_pong: true, damp_hz: 2800.0 };
            s.reverb = Reverb { on: true, room: 0.92, damping: 0.5, width: 1.0, mix: 0.5, predelay_ms: 60.0 };
            s.chorus = Chorus { on: true, flanger: false, rate_hz: 0.25, depth_ms: 5.0, delay_ms: 20.0, feedback: 0.0, mix: 0.4 };
            s.eq.on = true;
            s.eq.low.gain_db = -6.0;
            s.eq.high.gain_db = 3.0;
        }),
        p("Chipmunk", &|s| {
            s.pitch = Pitch { on: true, semitones: 9.0, grain_ms: 40.0, mix: 1.0 };
            s.speed = Speed { on: true, rate: 1.12, reverse: false };
        }),
        p("Giant", &|s| {
            s.pitch = Pitch { on: true, semitones: -9.0, grain_ms: 90.0, mix: 1.0 };
            s.eq.on = true;
            s.eq.low.gain_db = 4.0;
            s.reverb = Reverb { on: true, room: 0.75, damping: 0.6, width: 1.0, mix: 0.25, predelay_ms: 30.0 };
        }),
        p("Slowed + reverb", &|s| {
            s.speed = Speed { on: true, rate: 0.82, reverse: false };
            s.reverb = Reverb { on: true, room: 0.9, damping: 0.45, width: 1.0, mix: 0.4, predelay_ms: 40.0 };
            s.eq.on = true;
            s.eq.low.gain_db = 2.5;
            s.eq.high.gain_db = -3.0;
        }),
        p("Nightcore", &|s| {
            s.speed = Speed { on: true, rate: 1.25, reverse: false };
            s.eq.on = true;
            s.eq.high.gain_db = 2.0;
        }),
        p("Lo-fi", &|s| {
            s.crusher = Crusher { on: true, bits: 9.0, downsample: 3.0, mix: 0.7 };
            s.filter = Filter { on: true, kind: FilterKind::LowPass, cutoff: 3800.0, resonance: 0.8, steep: false };
            s.chorus = Chorus { on: true, flanger: false, rate_hz: 0.6, depth_ms: 3.0, delay_ms: 15.0, feedback: 0.0, mix: 0.35 };
            s.speed = Speed { on: true, rate: 0.94, reverse: false };
            s.eq.on = true;
            s.eq.low.gain_db = 3.0;
        }),
        p("Concert hall", &|s| {
            s.reverb = Reverb { on: true, room: 0.82, damping: 0.35, width: 1.0, mix: 0.32, predelay_ms: 28.0 };
            s.stereo = Stereo { on: true, width: 1.25, pan: 0.0 };
            s.eq.on = true;
            s.eq.mids[2].gain_db = 1.5;
        }),
        p("Telephone", &|s| {
            s.filter = Filter { on: true, kind: FilterKind::BandPass, cutoff: 1800.0, resonance: 1.4, steep: true };
            s.distortion = Distortion { on: true, mode: DistMode::Hard, drive_db: 9.0, tone: 3400.0, mix: 0.6 };
            s.stereo = Stereo { on: true, width: 0.0, pan: 0.0 };
        }),
        p("Dream", &|s| {
            s.chorus = Chorus { on: true, flanger: false, rate_hz: 0.4, depth_ms: 7.0, delay_ms: 25.0, feedback: 0.15, mix: 0.5 };
            s.reverb = Reverb { on: true, room: 0.95, damping: 0.3, width: 1.0, mix: 0.55, predelay_ms: 50.0 };
            s.speed = Speed { on: true, rate: 0.9, reverse: false };
        }),
        p("Jet flanger", &|s| {
            s.chorus = Chorus { on: true, flanger: true, rate_hz: 0.2, depth_ms: 3.0, delay_ms: 2.0, feedback: 0.7, mix: 0.5 };
        }),
        p("Robot", &|s| {
            s.tremolo = Tremolo { on: true, rate_hz: 55.0, depth: 0.9, square: true };
            s.crusher = Crusher { on: true, bits: 6.0, downsample: 1.0, mix: 0.4 };
            s.chorus = Chorus { on: true, flanger: true, rate_hz: 0.1, depth_ms: 0.5, delay_ms: 6.0, feedback: 0.6, mix: 0.5 };
        }),
        p("Backwards", &|s| {
            s.speed = Speed { on: true, rate: 1.0, reverse: true };
            s.reverb = Reverb { on: true, room: 0.8, damping: 0.4, width: 1.0, mix: 0.3, predelay_ms: 20.0 };
        }),
    ]
}

pub fn builtin(name: &str) -> Option<FxSettings> {
    builtin_presets().into_iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_distinct_and_round_trip() {
        let all = builtin_presets();
        assert!(all.len() >= 12);
        assert!(all[0].settings.is_clean());
        for p in &all[1..] {
            assert!(!p.settings.is_clean(), "{}", p.name);
            let json = serde_json::to_string(&p.settings).unwrap();
            assert_eq!(serde_json::from_str::<FxSettings>(&json).unwrap(), p.settings);
        }
        assert!(builtin("slowed + REVERB").is_some());
        // Old or partial settings still load.
        let s: FxSettings = serde_json::from_str(r#"{"reverb":{"on":true}}"#).unwrap();
        assert!(s.reverb.on && s.reverb.room > 0.0);
    }
}

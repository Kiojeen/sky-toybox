//! What a film is made of. Plain data: the project saves it, the timeline edits it, and
//! [`crate::eval`] turns a moment of it into a picture's worth of instructions.
//!
//! Times are seconds. Times inside a shot count from the shot's own start, so reordering shots
//! or changing one's length never touches the others. Positions are studio units.

use crate::camera::CameraTrack;
use serde::{Deserialize, Serialize};
use data::kid::wind::WindSettings;
use data::level_look::LevelLook;
use data::look::{LightRig, LightingPreset, RenderStyle};
use std::path::PathBuf;

/// Shortest shot the timeline allows.
pub const MIN_SHOT: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Aspect {
    #[default]
    Wide,
    Scope,
    Square,
    Portrait,
    Classic,
}

impl Aspect {
    pub const ALL: [Aspect; 5] = [Self::Wide, Self::Scope, Self::Square, Self::Portrait, Self::Classic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Wide => "16:9",
            Self::Scope => "2.39:1",
            Self::Square => "1:1",
            Self::Portrait => "9:16",
            Self::Classic => "4:3",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Wide => "Widescreen",
            Self::Scope => "Cinema scope",
            Self::Square => "Square, for feeds",
            Self::Portrait => "Upright, for phones",
            Self::Classic => "Old television",
        }
    }

    pub fn ratio(self) -> f32 {
        match self {
            Self::Wide => 16.0 / 9.0,
            Self::Scope => 2.39,
            Self::Square => 1.0,
            Self::Portrait => 9.0 / 16.0,
            Self::Classic => 4.0 / 3.0,
        }
    }

    /// Frame size whose shorter side is `short` pixels, even in both directions (H.264 stores
    /// colour at half size).
    pub fn pixels(self, short: u32) -> [u32; 2] {
        let even = |x: f32| ((x / 2.0).round() as u32 * 2).max(2);
        let (r, s) = (self.ratio(), short as f32);
        match self {
            // Scope keeps the width of the 16:9 frame of that name, as players expect.
            Self::Scope => [even(s * 16.0 / 9.0), even(s * 16.0 / 9.0 / r)],
            _ if r >= 1.0 => [even(s * r), even(s)],
            _ => [even(s), even(s / r)],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Film {
    pub aspect: Aspect,
    pub fps: u32,
    pub shots: Vec<Shot>,
    pub sounds: Vec<SoundTrack>,
    pub titles: Vec<Title>,
    /// Fade up from black at the start and down at the end, in seconds.
    pub open: f32,
    pub close: f32,
    /// The next shot, clip or title id.
    pub next_id: u64,
}

impl Default for Film {
    fn default() -> Self {
        Self {
            aspect: Aspect::Wide,
            fps: 30,
            shots: Vec::new(),
            sounds: Vec::new(),
            titles: Vec::new(),
            open: 0.0,
            close: 0.0,
            next_id: 1,
        }
    }
}

impl Film {
    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn is_empty(&self) -> bool {
        self.shots.is_empty()
    }

    pub fn shot(&self, id: u64) -> Option<&Shot> {
        self.shots.iter().find(|s| s.id == id)
    }

    pub fn shot_mut(&mut self, id: u64) -> Option<&mut Shot> {
        self.shots.iter_mut().find(|s| s.id == id)
    }
}

/// How a shot takes over from the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum Join {
    #[default]
    Cut,
    /// Both shots run at once for this long while one dissolves into the other.
    Crossfade(f32),
    /// Through black (or white): half the time going down, half coming up.
    FadeBlack(f32),
    FadeWhite(f32),
}

impl Join {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Crossfade(_) => "Crossfade",
            Self::FadeBlack(_) => "Through black",
            Self::FadeWhite(_) => "Through white",
        }
    }

    pub fn secs(self) -> f32 {
        match self {
            Self::Cut => 0.0,
            Self::Crossfade(s) | Self::FadeBlack(s) | Self::FadeWhite(s) => s.max(0.0),
        }
    }

    pub fn with_secs(self, secs: f32) -> Self {
        match self {
            Self::Cut => Self::Cut,
            Self::Crossfade(_) => Self::Crossfade(secs),
            Self::FadeBlack(_) => Self::FadeBlack(secs),
            Self::FadeWhite(_) => Self::FadeWhite(secs),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub id: u64,
    pub name: String,
    /// The project scene this shot is filmed in.
    pub scene: u64,
    pub secs: f32,
    #[serde(default)]
    pub join: Join,
    #[serde(default)]
    pub camera: CameraTrack,
    /// What each kid does here. Kids without a role stand as they do in the scene.
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub look: ShotLook,
}

impl Shot {
    pub fn role(&self, kid: u64) -> Option<&Role> {
        self.roles.iter().find(|r| r.kid == kid)
    }

    pub fn role_mut(&mut self, kid: u64) -> &mut Role {
        let i = self.roles.iter().position(|r| r.kid == kid).unwrap_or_else(|| {
            self.roles.push(Role::new(kid));
            self.roles.len() - 1
        });
        &mut self.roles[i]
    }
}

/// Look settings a shot changes; `None` keeps the scene's.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShotLook {
    pub style: Option<RenderStyle>,
    pub lighting: Option<LightingPreset>,
    pub rig: Option<LightRig>,
    /// Light of the level; what the level shows stays as in the scene.
    pub level: Option<LevelLook>,
    pub wind: Option<WindSettings>,
    pub grade: Grade,
}

/// Colour finishing, applied to the whole frame after everything else. All zero does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Grade {
    /// Stops, -2 to 2.
    pub exposure: f32,
    /// -1 to 1.
    pub contrast: f32,
    /// -1 (grey) to 1.
    pub saturation: f32,
    /// -1 (cool) to 1 (warm).
    pub warmth: f32,
    /// 0 to 1.
    pub vignette: f32,
    pub grain: f32,
}

impl Grade {
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    /// Between two looks, for a crossfade.
    pub fn mix(self, o: Grade, t: f32) -> Grade {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Grade {
            exposure: l(self.exposure, o.exposure),
            contrast: l(self.contrast, o.contrast),
            saturation: l(self.saturation, o.saturation),
            warmth: l(self.warmth, o.warmth),
            vignette: l(self.vignette, o.vignette),
            grain: l(self.grain, o.grain),
        }
    }
}

/// One kid's part in a shot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub kid: u64,
    /// Not in this shot.
    #[serde(default)]
    pub hidden: bool,
    /// Emotes, in start order. The last one started plays.
    #[serde(default)]
    pub acts: Vec<Act>,
    /// Where the kid walks. One mark places the kid; two or more make a path.
    #[serde(default)]
    pub path: Vec<Mark>,
    /// Play walking, running and standing clips from the path's speed when no emote does.
    #[serde(default = "yes")]
    pub walk: bool,
    /// Studio units a second that marks added to the path are laid apart at; `None` takes the
    /// pace the Film section is set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace: Option<f32>,
}

fn yes() -> bool {
    true
}

impl Role {
    pub fn new(kid: u64) -> Self {
        Self { kid, hidden: false, acts: Vec::new(), path: Vec::new(), walk: true, pace: None }
    }
}

/// A clip by name: names repeat across packs, so both are needed.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ClipRef {
    pub pack: String,
    pub name: String,
}

/// An emote on a kid's track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Act {
    pub id: u64,
    pub start: f32,
    pub secs: f32,
    /// What the timeline shows.
    pub label: String,
    /// Clips played one after the other: an intro, then its body. The last one repeats while
    /// `looping`, or holds its final pose.
    pub clips: Vec<ClipRef>,
    #[serde(default = "one")]
    pub speed: f32,
    #[serde(default = "yes")]
    pub looping: bool,
    /// Seconds of the emote already over when the act starts, left by a cut.
    #[serde(default)]
    pub trim: f32,
    /// The particle effects of the clip are shown; off for the odd levels of an emote.
    #[serde(default = "yes")]
    pub effects: bool,
}

fn one() -> f32 {
    1.0
}

/// A point on a kid's path.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub t: f32,
    pub pos: [f32; 3],
    /// Facing here; `None` faces along the path.
    #[serde(default)]
    pub yaw_deg: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundTrack {
    pub name: String,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub mute: bool,
    /// How far this track gives way while the others sound, 0 to 1. 0 leaves it alone; a
    /// track that ducks never makes the others duck.
    #[serde(default)]
    pub duck: f32,
    #[serde(default)]
    pub clips: Vec<SoundClip>,
}

impl SoundTrack {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), volume: 1.0, mute: false, duck: 0.0, clips: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SoundSource {
    /// A sound in one of the game's banks.
    Game { bank: String, name: String },
    /// A sound file of the user's own.
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundClip {
    pub id: u64,
    /// Film time.
    pub start: f32,
    /// Seconds cut off the sound's beginning.
    #[serde(default)]
    pub trim: f32,
    pub secs: f32,
    pub label: String,
    pub source: SoundSource,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub fade_in: f32,
    #[serde(default)]
    pub fade_out: f32,
    /// Start again when the sound runs out before the clip does.
    #[serde(default)]
    pub looping: bool,
    /// Effects over the whole sound, as the Audio section stores them (`FxSettings` in
    /// `audio`). `start`, `trim` and `secs` count what is heard after them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<serde_json::Value>,
}

impl SoundClip {
    /// Loudness `t` seconds into the clip, with equal-power fades.
    pub fn gain_at(&self, t: f32) -> f32 {
        if t < 0.0 || t > self.secs {
            return 0.0;
        }
        let up = if self.fade_in > 0.0 { (t / self.fade_in).min(1.0) } else { 1.0 };
        let down = if self.fade_out > 0.0 { ((self.secs - t) / self.fade_out).clamp(0.0, 1.0) } else { 1.0 };
        self.volume.max(0.0) * (up.min(down) * std::f32::consts::FRAC_PI_2).sin()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TitlePlace {
    #[default]
    Centre,
    LowerThird,
    /// A caption at the bottom, on a soft dark band.
    Caption,
    Top,
}

impl TitlePlace {
    pub const ALL: [TitlePlace; 4] = [Self::Centre, Self::LowerThird, Self::Caption, Self::Top];

    pub fn label(self) -> &'static str {
        match self {
            Self::Centre => "Title",
            Self::LowerThird => "Lower third",
            Self::Caption => "Caption",
            Self::Top => "Top",
        }
    }
}

/// How the letters of a title are set against the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TitleStyle {
    /// A soft shadow under the letters; captions sit on a band instead.
    #[default]
    Shadow,
    /// Letters alone, for pictures that are dark where the title goes.
    Plain,
    /// A dark edge round each letter, for busy pictures.
    Outline,
    /// The letters on a dark band across the frame, whatever the place.
    Band,
    /// Letters in a soft glow of their own colour.
    Glow,
}

impl TitleStyle {
    pub const ALL: [TitleStyle; 5] = [Self::Shadow, Self::Plain, Self::Outline, Self::Band, Self::Glow];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shadow => "Shadow",
            Self::Plain => "Plain",
            Self::Outline => "Outline",
            Self::Band => "Band",
            Self::Glow => "Glow",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Shadow => "A soft shadow under the letters",
            Self::Plain => "Letters alone",
            Self::Outline => "A dark edge round each letter, for busy pictures",
            Self::Band => "On a dark band across the frame",
            Self::Glow => "A glow in the colour of the letters",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Title {
    pub id: u64,
    /// Film time.
    pub start: f32,
    pub secs: f32,
    pub text: String,
    /// Smaller second line.
    #[serde(default)]
    pub under: String,
    #[serde(default)]
    pub place: TitlePlace,
    #[serde(default)]
    pub style: TitleStyle,
    /// Letter height as a share of the frame's shorter side.
    pub size: f32,
    pub color: [f32; 3],
    /// Fade in and out, seconds each.
    pub fade: f32,
}

impl Title {
    pub fn new(id: u64, start: f32) -> Self {
        Self {
            id,
            start,
            secs: 3.0,
            text: "Title".into(),
            under: String::new(),
            place: TitlePlace::Centre,
            style: TitleStyle::Shadow,
            size: 0.085,
            color: [1.0, 0.98, 0.94],
            fade: 0.5,
        }
    }

    pub fn alpha_at(&self, film_t: f32) -> f32 {
        let t = film_t - self.start;
        if t < 0.0 || t > self.secs {
            return 0.0;
        }
        let f = self.fade.clamp(0.0, self.secs * 0.5);
        if f <= 0.0 { 1.0 } else { (t / f).min((self.secs - t) / f).clamp(0.0, 1.0) }
    }
}

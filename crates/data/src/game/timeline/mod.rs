//! A level's timelines: cut scenes, spirits coming in, gates lighting up, and the like.
//!
//! A `Timeline` object has a length and a list of time nodes: at a time, set something off. What it
//! sets off is a step of the level (a camera, an emote, a sound) or a group of them, which may go on
//! through `Clump`, `Delay`, `Enable` and `IfEnabled` as scheduled events do (`super::events`). Here
//! the whole tree is laid flat into steps in time order, each with what it does as far as it is
//! understood; the rest is kept as [`What::Other`] so that it can be counted. `docs/timelines.md`.

mod camera;
mod cast;
mod name;
mod read;
#[cfg(test)]
mod tests;
mod words;

pub use camera::{CameraAt, Shot};
pub use cast::{Character, characters};
pub use name::readable;
pub use read::{CLASSES, read};
pub use words::{Anchor, Look, Placed, Style, Words};

use crate::world::camera_spots::CameraSpot;
use glam::{Mat4, Vec3};

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Index of the `Timeline` object in the level's file.
    pub node: usize,
    /// The game's name for it (`debugName`); may be empty.
    pub id: String,
    /// A name a person can read, made from `id`.
    pub name: String,
    /// Seconds.
    pub secs: f32,
    pub looping: bool,
    /// The game plays it as a cut scene (`timelinePreset` 1) rather than as a sequence of the level.
    pub cutscene: bool,
    pub skippable: bool,
    /// The player cannot move while it plays.
    pub holds_player: bool,
    /// The player's kid is hidden while it plays.
    pub hides_player: bool,
    /// Through black or white at the start and at the end.
    pub fade_in: Option<Fade>,
    pub fade_out: Option<Fade>,
    /// In time order; steps of one time keep the order of the file.
    pub steps: Vec<Step>,
}

/// A fade of the whole picture, in seconds: down to the colour, held, and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    pub down: f32,
    pub hold: f32,
    pub up: f32,
    /// `kFade_White`; otherwise black.
    pub white: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Seconds from the start of the timeline.
    pub at: f32,
    pub what: What,
}

/// Who a step moves or animates.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Who {
    /// The player's own kid.
    Player,
    /// One of the level's characters, by its object in the file and its `NpcDefs` name where the
    /// level gives one (`""` otherwise).
    Npc { node: usize, def: String },
}

/// A place to go to, in the level's metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub pos: Vec3,
    /// Facing there, radians about the vertical with 0 along -Z, when the place says.
    pub yaw: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    Stand,
    Sit,
    Sleep,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// The camera goes to the game's key frames and holds there or moves through them.
    Camera(Camera),
    /// Objects of the level (indices into `Level::objects`) switched on, or off.
    Show { objects: Vec<usize>, on: bool },
    /// Areas of the level (indices into `Level::env_zones`) that get their light, or lose it.
    Light { areas: Vec<usize>, on: bool },
    /// An emote of the game by its name (`wave`) and level, 1 and up. One that repeats goes on for
    /// `hold` seconds, 0 being the game's own choice.
    Emote { who: Who, name: String, level: u8, speed: f32, mirror: bool, hold: f32 },
    /// A clip of a kid's or character's animations by name.
    Anim { who: Who, clip: String, speed: f32, mirror: bool },
    Stance { who: Who, stance: Stance },
    /// Goes to a place: at once when `secs` is 0, else walking or gliding there.
    Move { who: Who, to: Place, secs: f32 },
    /// Turns to face something.
    Turn { who: Who, toward: Vec3 },
    /// Objects of the level carried to a place over `secs` seconds (`TransformObject`): to its
    /// position, turn and size as `takes` says, slowing at the start and the end as `ease` says.
    Carry { objects: Vec<usize>, to: Mat4, secs: f32, takes: [bool; 3], ease: [bool; 2] },
    /// Objects of the level carried along a rail of points over `secs` seconds.
    Rail { objects: Vec<usize>, points: Vec<Vec3>, secs: f32 },
    /// One of the level's characters comes or goes.
    Appear { who: Who, on: bool },
    /// Things of the level the app does not draw (particles, birds, lights, markers), switched on or
    /// off, `count` of one class at a time.
    Switch { class: String, count: usize, on: bool },
    /// A sound event by the last part of its FMOD path, or a music cue; music with no event stops
    /// the music. Music comes in over `fade` seconds, and what played before goes over `cut`.
    Sound { event: String, music: bool, volume: f32, fade: f32, cut: f32 },
    /// Words on the screen or over a character.
    Text(Words),
    /// A character is made into another (`Npc_SetDef`): the `NpcDefs` name it wears from then on.
    Dress { who: Who, def: String },
    /// A node this reader does not follow, by its index in the file.
    Other(usize),
}

/// A camera of the game's: one key frame, or several to travel through.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub keys: Vec<CameraSpot>,
    /// Seconds it lasts; 0 is until another camera takes over or the timeline ends.
    pub secs: f32,
    /// Seconds to blend in from the camera before, and back out to the player's at the end; 0 cuts.
    pub blend_in: f32,
    pub blend_out: f32,
    /// Ends the cameras before it; otherwise they come back when it is over.
    pub kill_prior: bool,
    /// Keeps turning to the player, or to a place of the level.
    pub look_at_player: bool,
    pub look_at: Option<Vec3>,
    /// Travels along these points of a rail, the key frame's turn kept, instead of through the keys.
    pub rail: Vec<Vec3>,
}

impl What {
    /// Whether this is a step the app can follow on the stage; the others are listed only.
    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Other(_))
    }

    /// The player is the one it moves or animates.
    pub fn by_player(&self) -> bool {
        matches!(
            self,
            Self::Emote { who: Who::Player, .. }
                | Self::Anim { who: Who::Player, .. }
                | Self::Stance { who: Who::Player, .. }
                | Self::Move { who: Who::Player, .. }
                | Self::Turn { who: Who::Player, .. }
                | Self::Appear { who: Who::Player, .. }
                | Self::Dress { who: Who::Player, .. }
        )
    }
}

/// What a timeline holds, counted, for its row in a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    pub cameras: usize,
    pub shown: usize,
    pub emotes: usize,
    pub npc: usize,
    pub moves: usize,
    pub sounds: usize,
    /// Music started; stops are not counted.
    pub music: usize,
    pub texts: usize,
    /// Things switched that the app does not draw.
    pub unseen: usize,
    pub other: usize,
}

impl Timeline {
    pub fn holds(&self) -> Holds {
        let mut h = Holds::default();
        for s in &self.steps {
            match &s.what {
                What::Camera(_) => h.cameras += 1,
                What::Show { .. } | What::Light { .. } => h.shown += 1,
                w @ (What::Emote { .. } | What::Anim { .. }) if w.by_player() => h.emotes += 1,
                What::Emote { .. } | What::Anim { .. } | What::Stance { .. } | What::Turn { .. } | What::Appear { .. } | What::Dress { .. } => h.npc += 1,
                w @ What::Move { .. } if !w.by_player() => h.npc += 1,
                What::Move { .. } | What::Carry { .. } | What::Rail { .. } => h.moves += 1,
                What::Sound { music: true, event, .. } => h.music += usize::from(!event.is_empty()),
                What::Sound { .. } => h.sounds += 1,
                What::Text(_) => h.texts += 1,
                What::Switch { .. } => h.unseen += 1,
                What::Other(_) => h.other += 1,
            }
        }
        h
    }

    /// Something to see: a camera of its own, or things that come and go.
    pub fn is_worth_watching(&self) -> bool {
        let h = self.holds();
        h.cameras > 0 || h.shown > 0 || h.emotes > 0
    }

    /// The steps that have happened by `t`.
    pub fn until(&self, t: f32) -> impl Iterator<Item = &Step> {
        self.steps.iter().take_while(move |s| s.at <= t)
    }

    /// Which of `objects` the timeline has switched on or off by `t`, the last word counting, as
    /// (object, on).
    pub fn shown_at(&self, t: f32) -> Vec<(usize, bool)> {
        let mut last = std::collections::BTreeMap::new();
        for s in self.until(t) {
            if let What::Show { objects, on } = &s.what {
                for o in objects {
                    last.insert(*o, *on);
                }
            }
        }
        last.into_iter().collect()
    }

    /// Which areas have been lit or darkened by `t`, as (area, lit).
    pub fn lit_at(&self, t: f32) -> Vec<(usize, bool)> {
        let mut last = std::collections::BTreeMap::new();
        for s in self.until(t) {
            if let What::Light { areas, on } = &s.what {
                for a in areas {
                    last.insert(*a, *on);
                }
            }
        }
        last.into_iter().collect()
    }

    /// How much of the picture the fades cover at `t`, 0 to 1, and whether it is white.
    pub fn fade_at(&self, t: f32) -> (f32, bool) {
        let cover = |f: &Fade, from: f32| -> f32 {
            let u = t - from;
            if u < 0.0 {
                0.0
            } else if u < f.down {
                u / f.down.max(1e-3)
            } else if u < f.down + f.hold {
                1.0
            } else if u < f.down + f.hold + f.up {
                1.0 - (u - f.down - f.hold) / f.up.max(1e-3)
            } else {
                0.0
            }
        };
        // The fade at the start comes up out of the colour; the one at the end goes down into it.
        let start = self.fade_in.map(|f| (cover(&Fade { down: 0.0, ..f }, 0.0), f.white));
        let end = self.fade_out.map(|f| (cover(&Fade { up: 0.0, hold: f.hold.max(1e-3), ..f }, self.secs - f.down), f.white));
        [start, end].into_iter().flatten().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, false))
    }
}

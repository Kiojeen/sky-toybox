//! What the user chose in Live.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How often the running game is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pace {
    Paused,
    /// Enough to see who is there and what changes.
    #[default]
    Calm,
    /// People and creatures are seen moving.
    Smooth,
}

impl Pace {
    pub const ALL: [(Self, &'static str); 3] = [(Self::Paused, "Paused"), (Self::Calm, "Calm"), (Self::Smooth, "Smooth")];

    /// Time from one look to the next.
    pub fn every(self) -> Option<Duration> {
        match self {
            Self::Paused => None,
            Self::Calm => Some(Duration::from_millis(500)),
            Self::Smooth => Some(Duration::from_millis(100)),
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Paused => "Nothing is asked of the game. The last moment stays.",
            Self::Calm => "The game is looked at twice a second.",
            Self::Smooth => "The game is looked at ten times a second, so people are seen moving.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LivePrefs {
    /// Go along when the game opens another level.
    pub follow: bool,
    pub pace: Pace,
    /// Leave out what the game does not draw right now.
    pub only_drawn: bool,
    pub people: bool,
    pub creatures: bool,
    pub effects: bool,
    pub things: bool,
    /// Where the player's kid, the others and the game's camera are.
    pub marks: bool,
    pub fog: bool,
    /// Light as the game has it now, not as the level starts.
    pub game_light: bool,
    /// Draw less often and less finely while the game runs: both share one graphics card.
    pub gentle: bool,
    /// Metres per second.
    pub speed: f32,
    /// Vertical opening in degrees.
    pub fov: f32,
}

impl Default for LivePrefs {
    fn default() -> Self {
        Self {
            follow: true,
            pace: Pace::default(),
            only_drawn: false,
            people: true,
            creatures: true,
            effects: true,
            things: true,
            marks: true,
            fog: true,
            game_light: true,
            gentle: true,
            speed: 8.0,
            fov: 55.0,
        }
    }
}

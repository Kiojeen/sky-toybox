//! What the Spaces section remembers about the user. Never anything about an account.

use serde::{Deserialize, Serialize};
use spaces::Origin;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Spaces,
    Memories,
    Messages,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpacesPrefs {
    pub mode: Mode,
    /// Items the user has in the game, by the game's names. Marked by hand or learnt from a space
    /// of theirs.
    pub mine: BTreeSet<String>,
    /// Lists only show those.
    pub only_mine: bool,
    /// Moves go in the steps of the game's grid.
    pub snap: bool,
    /// Even light on items and the kid while building, whatever the level does.
    pub work_light: bool,
    /// Points of places the user raised in the game, by [`key`].
    pub limits: BTreeMap<String, u32>,
    /// What the game measures from, where a layout of the user's showed it.
    pub origins: BTreeMap<String, Origin>,
    /// The user has read what posting may lead to.
    pub warned: bool,
}

impl Default for SpacesPrefs {
    fn default() -> Self {
        Self {
            mode: Mode::Spaces,
            mine: BTreeSet::new(),
            only_mine: false,
            snap: true,
            work_light: true,
            limits: BTreeMap::new(),
            origins: BTreeMap::new(),
            warned: false,
        }
    }
}

/// Names a place in the maps above and in the names of backups.
pub fn key(place: &spaces::Place) -> String {
    format!("{}.{}", place.level, place.stage)
}

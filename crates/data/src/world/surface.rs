//! What a kid walks on, as far as footsteps and dust care.
//!
//! The game's footstep sounds are named for the ground they were recorded on and the gait:
//! `fs_<ground>_wk`, `fs_<ground>_rn` and `fs_<ground>_ld` for walking, running and landing,
//! with `_wet` for a wet one. The grounds are told apart here by those short codes, and a level's
//! meshes by words in their names. Neither is a table the game ships, so both are best guesses and
//! a wrong one only makes a step sound like another ground.

/// A kind of ground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Surface {
    /// Plain earth, and what is not known.
    #[default]
    Earth,
    Grass,
    Sand,
    Snow,
    Ice,
    Rock,
    Wood,
    Metal,
    /// Clouds underfoot, as at the start of the game and in the Skyway.
    Cloud,
    Mud,
    /// Shallow water.
    Water,
    /// Dark, deep water.
    DeepWater,
    Tile,
    /// Carpet, canvas and other cloth.
    Cloth,
}

impl Surface {
    pub const ALL: [Surface; 14] = [
        Self::Earth,
        Self::Grass,
        Self::Sand,
        Self::Snow,
        Self::Ice,
        Self::Rock,
        Self::Wood,
        Self::Metal,
        Self::Cloud,
        Self::Mud,
        Self::Water,
        Self::DeepWater,
        Self::Tile,
        Self::Cloth,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Earth => "earth",
            Self::Grass => "grass",
            Self::Sand => "sand",
            Self::Snow => "snow",
            Self::Ice => "ice",
            Self::Rock => "rock",
            Self::Wood => "wood",
            Self::Metal => "metal",
            Self::Cloud => "cloud",
            Self::Mud => "mud",
            Self::Water => "water",
            Self::DeepWater => "deep water",
            Self::Tile => "tile",
            Self::Cloth => "cloth",
        }
    }

    /// The codes of the game's footstep sounds for it, such as `sd` in `fs_sd_wk01-3`.
    pub fn sound_codes(self) -> &'static [&'static str] {
        match self {
            Self::Earth => &["bn", "hd"],
            Self::Grass => &["gr"],
            Self::Sand => &["sd"],
            Self::Snow => &["sn"],
            Self::Ice => &["glc"],
            Self::Rock => &["rk"],
            Self::Wood => &["wd", "tree"],
            Self::Metal => &["mt"],
            Self::Cloud => &["cl"],
            Self::Mud => &["mud"],
            Self::Water => &["wt"],
            Self::DeepWater => &["dw"],
            Self::Tile => &["cer"],
            Self::Cloth => &["canvas"],
        }
    }

    /// The ground a sound named like `fs_sd_wk01-3` was made for, and what it is for.
    pub fn of_sound(name: &str) -> Option<(Surface, Step)> {
        let parts = name.to_ascii_lowercase();
        let mut it = parts.strip_prefix("fs_")?.split('_');
        let code = it.next()?;
        let surface = Self::ALL.into_iter().find(|s| s.sound_codes().contains(&code))?;
        let step = it.filter_map(Step::of_code).next().unwrap_or(Step::Walk);
        Some((surface, step))
    }

    /// The ground a mesh or texture name suggests, by the words in it.
    pub fn of_name(name: &str) -> Option<Surface> {
        let n = name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        // Order matters: "snowrock" is snow, "sandstone" is sand.
        Some(if has(&["snow"]) {
            Self::Snow
        } else if has(&["glacier", "ice", "frozen", "frost"]) {
            Self::Ice
        } else if has(&["sand", "dune", "desert"]) {
            Self::Sand
        } else if has(&["mud", "swamp", "bog"]) {
            Self::Mud
        } else if has(&["water", "pond", "lake", "river", "sea", "ocean", "shallows"]) {
            Self::Water
        } else if has(&["cloud"]) {
            Self::Cloud
        } else if has(&["grass", "meadow", "lawn", "moss", "turf"]) {
            Self::Grass
        } else if has(&["wood", "plank", "log", "bridge", "deck", "boardwalk"]) {
            Self::Wood
        } else if has(&["metal", "iron", "steel", "grate", "pipe"]) {
            Self::Metal
        } else if has(&["tile", "ceramic", "marble"]) {
            Self::Tile
        } else if has(&["carpet", "canvas", "cloth", "fabric", "rug"]) {
            Self::Cloth
        } else if has(&["rock", "cliff", "stone", "boulder", "cave", "brick", "ruin"]) {
            Self::Rock
        } else if has(&["dirt", "path", "road", "earth", "soil", "ground", "terrain"]) {
            Self::Earth
        } else {
            return None;
        })
    }

    /// The ground most of a level is, from the game's folder name for it.
    pub fn of_level(level: &str) -> Surface {
        let n = level.to_ascii_lowercase();
        let starts = |p: &[&str]| p.iter().any(|p| n.starts_with(p));
        if starts(&["prairie", "day"]) {
            Self::Grass
        } else if starts(&["dusk", "nightdesert", "night_infinitedesert"]) {
            Self::Sand
        } else if starts(&["rain"]) {
            Self::Mud
        } else if starts(&["storm", "orbit", "dawncave", "night_jarcave"]) {
            Self::Rock
        } else if starts(&["skyway", "candlespace", "dawn", "mainstreetflying"]) {
            Self::Cloud
        } else if starts(&["mainstreet"]) {
            Self::Tile
        } else {
            Self::Earth
        }
    }
}

/// What a footstep sound is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Walk,
    Run,
    Land,
    /// Pushing off the ground.
    Off,
}

impl Step {
    fn of_code(code: &str) -> Option<Step> {
        let code = code.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
        Some(match code {
            "wk" => Step::Walk,
            "rn" => Step::Run,
            "ld" => Step::Land,
            "of" => Step::Off,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_told_by_their_codes() {
        assert_eq!(Surface::of_sound("fs_sd_wk01-3"), Some((Surface::Sand, Step::Walk)));
        assert_eq!(Surface::of_sound("FS_GLC_RN02-4"), Some((Surface::Ice, Step::Run)));
        assert_eq!(Surface::of_sound("fs_gr_ld_wet01-2"), Some((Surface::Grass, Step::Land)));
        assert_eq!(Surface::of_sound("fs_mt_of01-5"), Some((Surface::Metal, Step::Off)));
        assert_eq!(Surface::of_sound("fs_tree_wk_02"), Some((Surface::Wood, Step::Walk)));
        assert_eq!(Surface::of_sound("fs_canvas_wk_04"), Some((Surface::Cloth, Step::Walk)));
        assert_eq!(Surface::of_sound("flapLocal03"), None);
        assert_eq!(Surface::of_sound("fs_xx_wk01"), None);
        assert_eq!(Surface::of_sound(""), None);
    }

    #[test]
    fn names_suggest_grounds() {
        assert_eq!(Surface::of_name("TerrainSnowRock01"), Some(Surface::Snow));
        assert_eq!(Surface::of_name("sandstone_pillar"), Some(Surface::Sand));
        assert_eq!(Surface::of_name("WoodPlankSh"), Some(Surface::Wood));
        assert_eq!(Surface::of_name("Lamp01"), None);
        assert_eq!(Surface::of_level("Prairie_Village"), Surface::Grass);
        assert_eq!(Surface::of_level("DuskMid"), Surface::Sand);
        assert_eq!(Surface::of_level("Unknown"), Surface::Earth);
    }

    #[test]
    fn every_ground_has_a_code_and_a_label() {
        for s in Surface::ALL {
            assert!(!s.sound_codes().is_empty() && !s.label().is_empty());
            let code = s.sound_codes()[0];
            assert_eq!(Surface::of_sound(&format!("fs_{code}_wk01-1")).map(|(s, _)| s), Some(s));
        }
    }
}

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
        } else if has(&["glacier", "frozen", "frost", "skating"]) || has_word(name, "ice") {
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
        } else if has(&["metal", "iron", "steel", "grate", "pipe", "gold"]) {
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

    /// The ground the game's terrain material `id` is drawn as, which is how it tells ice from
    /// snow: the glacier material (22) is the ice, the snow material (35) the snow. The other
    /// materials are known by the texture they are drawn with, or by their kind.
    pub fn of_terrain(id: u8) -> Surface {
        use crate::game::terrain::{TerrainKind, builtin};
        let def = builtin(id);
        match def.kind {
            TerrainKind::Sand => Self::Sand,
            TerrainKind::Snow => Self::Snow,
            TerrainKind::Grass => Self::Grass,
            TerrainKind::Cloud => Self::Cloud,
            TerrainKind::Rock => Self::of_name(def.top).unwrap_or(Self::Rock),
        }
    }

    /// The ground of a map part the stage names `terrain:<level>:<material>`.
    pub fn of_terrain_part(name: &str) -> Option<Surface> {
        let rest = name.strip_prefix("terrain:")?;
        rest.rsplit(':').next()?.parse::<u8>().ok().map(Self::of_terrain)
    }

    /// Whether a kid slides on it instead of walking: only ice.
    pub fn slippery(self) -> bool {
        self == Self::Ice
    }

    /// The ground a looping slide recording was made for, such as `SlideBase_glc_lp03` (glacier,
    /// which is ice) or `SlideBase_gr_wet_lp02`, and whether it is a wet one. The game also has
    /// loops named `paint` and `surf`, which no ground here stands for.
    pub fn of_slide_sound(name: &str) -> Option<(Surface, bool)> {
        let lower = name.to_ascii_lowercase();
        let mut it = lower.strip_prefix("slidebase_")?.split('_');
        let code = it.next()?;
        let surface = Self::ALL.into_iter().find(|s| s.sound_codes().contains(&code))?;
        Some((surface, it.any(|p| p == "wet")))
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

/// Whether `word` is a word of `name`, where words are split at anything that is not a letter
/// or digit and at a capital after a small letter. "SunsetYetiParkBridgeCIce_01" has the word
/// "ice"; "Office", "Device" and "Notice" do not.
fn has_word(name: &str, word: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur).to_ascii_lowercase());
            }
            continue;
        }
        // A capital starts a word after a small letter, and in a run of capitals when the next
        // letter is small ("CIce" is "C" and "Ice").
        let before = i.checked_sub(1).map(|j| chars[j]);
        let after = chars.get(i + 1).copied();
        let starts = c.is_uppercase()
            && (before.is_some_and(char::is_lowercase) || (before.is_some_and(char::is_uppercase) && after.is_some_and(char::is_lowercase)));
        if starts && !cur.is_empty() {
            words.push(std::mem::take(&mut cur).to_ascii_lowercase());
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        words.push(cur.to_ascii_lowercase());
    }
    words.iter().any(|w| w == word)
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
    fn ice_is_a_word_and_not_the_end_of_office() {
        // Names are given as the game gives them, with capitals; a lower-case copy has no words.
        assert_eq!(Surface::of_name("TrialPlatformIce_01"), Some(Surface::Ice));
        assert_eq!(Surface::of_name("SunsetYetiParkBridgeCIce_01"), Some(Surface::Ice));
        assert_eq!(Surface::of_name("GlacierSh"), Some(Surface::Ice));
        assert_eq!(Surface::of_name("SunsetSkatingRinkCenter_02"), Some(Surface::Ice));
        for not_ice in ["SpTGCOffice_Desk", "AP29_Device_Teleport", "AP21NoticeDeer", "Prop_Service", "Juice"] {
            assert_ne!(Surface::of_name(not_ice), Some(Surface::Ice), "{not_ice}");
        }
        assert_eq!(Surface::of_name("DoFeast_SnowBlock_Ice"), Some(Surface::Snow));
    }

    #[test]
    fn terrain_materials_say_ice_from_snow() {
        assert_eq!(Surface::of_terrain(22), Surface::Ice);
        assert_eq!(Surface::of_terrain(35), Surface::Snow);
        assert_eq!(Surface::of_terrain(33), Surface::Sand);
        assert_eq!(Surface::of_terrain(7), Surface::Wood);
        assert_eq!(Surface::of_terrain(1), Surface::Rock);
        assert_eq!(Surface::of_terrain_part("terrain:Dusk_CrabField:22"), Some(Surface::Ice));
        assert_eq!(Surface::of_terrain_part("terrain:Dusk:35"), Some(Surface::Snow));
        assert_eq!(Surface::of_terrain_part("clouds:Dusk"), None);
        assert_eq!(Surface::of_terrain_part("terrain:Dusk:x"), None);
        assert!(Surface::Ice.slippery() && !Surface::Snow.slippery());
    }

    #[test]
    fn slide_recordings_are_told_by_ground() {
        assert_eq!(Surface::of_slide_sound("SlideBase_glc_lp03"), Some((Surface::Ice, false)));
        assert_eq!(Surface::of_slide_sound("SlideBase_gr_wet_lp02"), Some((Surface::Grass, true)));
        assert_eq!(Surface::of_slide_sound("SlideBase_sn_lp02"), Some((Surface::Snow, false)));
        assert_eq!(Surface::of_slide_sound("SlideBase_paint_lp_01"), None);
        assert_eq!(Surface::of_slide_sound("fs_glc_wk01-1"), None);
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

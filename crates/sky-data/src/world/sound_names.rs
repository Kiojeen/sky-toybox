//! Sound events by name: what they are, whether they loop, and which clips and levels use them.
//!
//! `MasterBankGold.strings.bank` in the Switch folder is a plain text list, one `path, guid` per
//! line. Clips and levels refer to an event by the last part of its path. `SoundDefs.lua` only
//! lists bank files. The game has no display names for sounds, so labels are made from the path.

use super::anim_list::AnimPackInfo;
use super::source::sentence;
use crate::game::install::assets_dir;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct SoundInfo {
    /// `event:/sound/Avatar/Emote/clap`.
    pub path: String,
    /// Readable form of the last part: `distantStormLP` is "Distant storm".
    pub label: String,
    pub category: SoundCategory,
    /// Folder under the category, readable; empty when there is none.
    pub group: String,
    /// The name says it repeats until stopped.
    pub loops: bool,
}

impl SoundInfo {
    /// The part clips and levels use.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SoundCategory {
    Avatar,
    Creatures,
    Environment,
    Objects,
    Effects,
    Interface,
    /// Sound of cut scenes.
    CutScenes,
    /// Music that follows what happens.
    Music,
    /// Music of cut scenes.
    CutSceneMusic,
    SheetMusic,
    Stingers,
    Other,
}

impl SoundCategory {
    pub const ALL: [SoundCategory; 12] = [
        Self::Avatar,
        Self::Creatures,
        Self::Environment,
        Self::Objects,
        Self::Effects,
        Self::Interface,
        Self::CutScenes,
        Self::Music,
        Self::CutSceneMusic,
        Self::SheetMusic,
        Self::Stingers,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Avatar => "Kids and spirits",
            Self::Creatures => "Creatures",
            Self::Environment => "Environment",
            Self::Objects => "Objects",
            Self::Effects => "Effects",
            Self::Interface => "Interface",
            Self::CutScenes => "Cut scenes",
            Self::Music => "Music",
            Self::CutSceneMusic => "Cut scene music",
            Self::SheetMusic => "Sheet music",
            Self::Stingers => "Stingers",
            Self::Other => "Other",
        }
    }

    fn from_path(path: &str) -> Self {
        let rest = path.strip_prefix("event:/").unwrap_or(path).to_ascii_lowercase();
        let mut parts = rest.split('/');
        match (parts.next().unwrap_or(""), parts.next().unwrap_or("")) {
            ("sound", "avatar") => Self::Avatar,
            ("sound", "critters") => Self::Creatures,
            ("sound", "environment") => Self::Environment,
            ("sound", "objects") => Self::Objects,
            ("sound", "effects") => Self::Effects,
            ("sound", "ui") => Self::Interface,
            ("sound", "cinematic") => Self::CutScenes,
            ("music", "cinematics") => Self::CutSceneMusic,
            ("music", "sheets") => Self::SheetMusic,
            ("music", "stingers") => Self::Stingers,
            ("music", _) => Self::Music,
            _ => Self::Other,
        }
    }
}

/// A sound placed in or started by a level.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelSound {
    /// Event name, as [`SoundInfo::name`].
    pub event: String,
    pub source: SoundSource,
    /// How many objects of the level use it this way.
    pub count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SoundSource {
    /// Plays from a place in the level.
    Placed,
    Music,
    /// Started by a script or cut scene.
    Triggered,
}

#[derive(Clone, Debug, Default)]
pub struct SoundNames {
    /// In path order.
    pub sounds: Vec<SoundInfo>,
    /// Lower-case event name to index.
    by_name: HashMap<String, usize>,
    /// Lower-case level folder to what it uses.
    by_level: HashMap<String, Vec<LevelSound>>,
    /// Lower-case clip name to event names.
    by_clip: BTreeMap<String, Vec<String>>,
}

/// Finds and reads the text listing.
pub fn load_listing(root: &Path) -> Result<Vec<SoundInfo>> {
    let fmod = assets_dir(root).join("initial/Data/Audio/Fmod");
    let mut names = Vec::new();
    let folders = std::fs::read_dir(&fmod).context("no FMOD folder")?;
    for folder in folders.flatten().map(|e| e.path()) {
        let files = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
        names.extend(files.chain([folder]).filter(|p| p.to_string_lossy().ends_with(".strings.bank")));
    }
    names.sort();
    for path in names {
        // The other banks of this name are FMOD's binary form, which `sky-audio` reads.
        let sounds = std::fs::read(path).ok().and_then(|b| String::from_utf8(b).ok()).map(|t| parse_listing(&t));
        if let Some(sounds) = sounds.filter(|s| !s.is_empty()) {
            return Ok(sounds);
        }
    }
    bail!("no readable list of sound events")
}

pub fn parse_listing(text: &str) -> Vec<SoundInfo> {
    let mut out: Vec<SoundInfo> = text
        .lines()
        .filter_map(|l| l.trim().rsplit_once(", "))
        .filter(|(path, _)| path.starts_with("event:/"))
        .map(|(path, _)| describe(path))
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

fn describe(path: &str) -> SoundInfo {
    let parts: Vec<&str> = path.trim_start_matches("event:/").split('/').collect();
    let leaf = parts.last().copied().unwrap_or(path);
    let (stem, loops) = split_loop(leaf);
    SoundInfo {
        path: path.to_string(),
        label: sentence(stem),
        category: SoundCategory::from_path(path),
        group: if parts.len() > 3 { sentence(parts[2]) } else { String::new() },
        loops,
    }
}

/// `windLP` and `wind_Loop` repeat. Returns the name without the ending.
fn split_loop(leaf: &str) -> (&str, bool) {
    for end in ["LP", "_lp", "_Lp", "Loop", "_loop"] {
        if let Some(stem) = leaf.strip_suffix(end) {
            let stem = stem.trim_end_matches('_');
            return (if stem.is_empty() { leaf } else { stem }, true);
        }
    }
    (leaf, false)
}

impl SoundNames {
    pub fn new(sounds: Vec<SoundInfo>, packs: &[AnimPackInfo], levels: HashMap<String, Vec<LevelSound>>) -> Self {
        let by_name = sounds.iter().enumerate().map(|(i, s)| (s.name().to_ascii_lowercase(), i)).collect();
        let mut by_clip: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for clip in packs.iter().flat_map(|p| &p.clips).filter(|c| !c.sounds.is_empty()) {
            let events = by_clip.entry(clip.name.to_ascii_lowercase()).or_default();
            for s in &clip.sounds {
                if !events.contains(&s.event) {
                    events.push(s.event.clone());
                }
            }
        }
        let by_level = levels.into_iter().map(|(l, s)| (l.to_ascii_lowercase(), s)).collect();
        Self { sounds, by_name, by_level, by_clip }
    }

    /// The event a clip or level means. Case does not matter.
    pub fn find(&self, name: &str) -> Option<&SoundInfo> {
        self.by_name.get(&name.to_ascii_lowercase()).map(|&i| &self.sounds[i])
    }

    /// Events a clip triggers, by clip name.
    pub fn in_clip(&self, clip: &str) -> &[String] {
        self.by_clip.get(&clip.to_ascii_lowercase()).map_or(&[], Vec::as_slice)
    }

    /// Sounds and music of a level, most used first.
    pub fn in_level(&self, level: &str) -> &[LevelSound] {
        self.by_level.get(&level.to_ascii_lowercase()).map_or(&[], Vec::as_slice)
    }

    /// Clips that trigger an event.
    pub fn clips_using(&self, event: &str) -> Vec<&str> {
        let uses = self.by_clip.iter().filter(|(_, e)| e.iter().any(|e| e.eq_ignore_ascii_case(event)));
        uses.map(|(clip, _)| clip.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::anim_list;
    use super::*;

    const LIST: &str = "Master.bank - Generated GUIDs\n\n\
        event:/sound/Critters/Crab/crabWalkLP, 00000000-0000-0000-0000-000000000001\r\n\
        event:/music/sheets/sheet_01, 00000000-0000-0000-0000-000000000002\n\
        event:/sound/Avatar/wave_swish, 00000000-0000-0000-0000-000000000003\n\
        bus:/Reverb, 00000000-0000-0000-0000-000000000004\nrubbish";

    #[test]
    fn describes_events() {
        let sounds = parse_listing(LIST);
        assert_eq!(sounds.len(), 3);
        let crab = sounds.iter().find(|s| s.name() == "crabWalkLP").unwrap();
        assert_eq!((crab.label.as_str(), crab.group.as_str()), ("Crab walk", "Crab"));
        assert_eq!((crab.category, crab.loops), (SoundCategory::Creatures, true));
        assert_eq!(sounds[0].category, SoundCategory::SheetMusic);
        assert_eq!(split_loop("LP"), ("LP", true));
        assert_eq!(split_loop("gulp"), ("gulp", false));
    }

    #[test]
    fn links_clips_and_levels() {
        let packs = anim_list::parse(&anim_list::tests::sample("P", "waveLoopLv1", "Wave_Swish")).unwrap();
        let used = LevelSound { event: "crabWalkLP".into(), source: SoundSource::Placed, count: 3 };
        let names = SoundNames::new(parse_listing(LIST), &packs, [("Hill".to_string(), vec![used])].into());
        assert_eq!(names.find("WAVE_swish").unwrap().label, "Wave swish");
        assert_eq!(names.in_clip("WaveLoopLv1"), ["Wave_Swish"]);
        assert_eq!(names.in_level("hill")[0].count, 3);
        assert!(names.in_level("nowhere").is_empty());
        assert_eq!(names.clips_using("wave_swish"), ["waveloopLv1".to_ascii_lowercase()]);
    }
}

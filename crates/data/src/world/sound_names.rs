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
    /// For music: a cue that starts by itself when the level opens, rather than waiting for a
    /// script, a quest or a place to be reached.
    pub auto: bool,
    /// For music: the loudness the level asks for, 0 to 1.
    pub volume: f32,
    /// For music: seconds the level takes to fade it in.
    pub fade: f32,
}

impl LevelSound {
    pub fn new(event: &str, source: SoundSource, count: usize) -> Self {
        Self { event: event.to_string(), source, count, auto: false, volume: 1.0, fade: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SoundSource {
    /// Plays from a place in the level.
    Placed,
    Music,
    /// Started by a script or cut scene.
    Triggered,
}

/// What a music cue of a level is for, from where the game files it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrackKind {
    /// The music of a place: it carries on for as long as you stay.
    Theme,
    /// Music of a quest, a gift or a race.
    Quest,
    /// A short sting when something happens.
    Stinger,
    /// Belongs to a cut scene.
    CutScene,
}

impl TrackKind {
    fn of(path: &str) -> Option<Self> {
        let rest = path.strip_prefix("event:/")?;
        let mut parts = rest.split('/');
        if !parts.next()?.eq_ignore_ascii_case("music") {
            return None;
        }
        Some(match parts.next()?.to_ascii_lowercase().as_str() {
            "parameterized" => Self::Theme,
            "stingers" => Self::Stinger,
            "cinematics" => Self::CutScene,
            "sheets" => return None,
            _ => Self::Quest,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Quest => "Quest",
            Self::Stinger => "Sting",
            Self::CutScene => "Cut scene",
        }
    }
}

/// A piece of music a level asks for, resolved to an event of the sound banks.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelTrack {
    /// Full event path, as [`SoundInfo::path`].
    pub path: String,
    pub label: String,
    pub kind: TrackKind,
    /// The level starts it by itself when it opens.
    pub auto: bool,
    pub count: usize,
    /// 0 to 1.
    pub volume: f32,
    /// Seconds to fade in.
    pub fade: f32,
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
    let folders = crate::files::read_dir(&fmod).context("no FMOD folder")?;
    for folder in folders.flatten().map(|e| e.path()) {
        let files = crate::files::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
        names.extend(files.chain([folder]).filter(|p| p.to_string_lossy().ends_with(".strings.bank")));
    }
    names.sort();
    for path in names {
        // The other banks of this name are FMOD's binary form, which `audio` reads.
        let sounds = crate::files::read(path).ok().and_then(|b| String::from_utf8(b).ok()).map(|t| parse_listing(&t));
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

    /// The music a level asks for that the sound banks have an event for, best choice first: cues
    /// that start by themselves, then other themes (most used first, those filed under the level's own
    /// realm before the rest), then quest music, stings and cut scene music. Only a theme or an
    /// automatic cue is something to leave playing: see [`LevelTrack::is_ambient`].
    pub fn level_music(&self, level: &str) -> Vec<LevelTrack> {
        // `Prairie_Cave` is of the Prairie, and the banks file its music under `Prairie`.
        let realm = format!("/{}/", level.split('_').next().unwrap_or(level).to_ascii_lowercase());
        let mut tracks: Vec<LevelTrack> = Vec::new();
        for used in self.in_level(level).iter().filter(|u| u.source == SoundSource::Music) {
            let Some(info) = self.find(&used.event) else { continue };
            // `null` is how a level says that the music should stop.
            if info.name().eq_ignore_ascii_case("null") {
                continue;
            }
            let Some(kind) = TrackKind::of(&info.path) else { continue };
            if tracks.iter().any(|t| t.path == info.path) {
                continue;
            }
            tracks.push(LevelTrack {
                path: info.path.clone(),
                label: info.label.clone(),
                kind,
                auto: used.auto,
                count: used.count,
                volume: used.volume,
                fade: used.fade,
            });
        }
        let of_realm = |t: &LevelTrack| t.path.to_ascii_lowercase().contains(&realm);
        tracks.sort_by(|a, b| {
            let rank = |t: &LevelTrack| (!(t.auto && t.kind == TrackKind::Theme), t.kind);
            rank(a).cmp(&rank(b)).then(b.count.cmp(&a.count)).then(of_realm(b).cmp(&of_realm(a))).then_with(|| a.path.cmp(&b.path))
        });
        tracks
    }

    /// Clips that trigger an event.
    pub fn clips_using(&self, event: &str) -> Vec<&str> {
        let uses = self.by_clip.iter().filter(|(_, e)| e.iter().any(|e| e.eq_ignore_ascii_case(event)));
        uses.map(|(clip, _)| clip.as_str()).collect()
    }
}

impl LevelTrack {
    /// Music that goes with being in the level, rather than with one thing that happens in it.
    pub fn is_ambient(&self) -> bool {
        self.kind == TrackKind::Theme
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
        let used = LevelSound::new("crabWalkLP", SoundSource::Placed, 3);
        let names = SoundNames::new(parse_listing(LIST), &packs, [("Hill".to_string(), vec![used])].into());
        assert_eq!(names.find("WAVE_swish").unwrap().label, "Wave swish");
        assert_eq!(names.in_clip("WaveLoopLv1"), ["Wave_Swish"]);
        assert_eq!(names.in_level("hill")[0].count, 3);
        assert!(names.in_level("nowhere").is_empty());
        assert_eq!(names.clips_using("wave_swish"), ["waveloopLv1".to_ascii_lowercase()]);
    }

    #[test]
    fn a_level_picks_its_own_theme_first() {
        let list = "event:/music/parameterized/Hill/hilltop, 0\nevent:/music/parameterized/Hill/valley, 0\n\
            event:/music/parameterized/Hill/dawn, 0\nevent:/music/quests/chase, 0\nevent:/music/stingers/ping, 0\n\
            event:/music/cinematics/intro, 0\nevent:/music/sheets/song, 0";
        let music = |e: &str, count, auto| {
            let mut m = LevelSound::new(e, SoundSource::Music, count);
            m.auto = auto;
            m
        };
        let used = vec![
            music("intro", 1, false),
            music("chase", 5, false),
            music("ping", 9, false),
            music("valley", 2, false),
            music("hilltop", 2, false),
            music("missing", 4, false),
            music("song", 4, false),
        ];
        let names = SoundNames::new(parse_listing(list), &[], [("Hill".to_string(), used.clone())].into());
        let tracks = names.level_music("hill");
        let order: Vec<&str> = tracks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(order, ["Hilltop", "Valley", "Chase", "Ping", "Intro"]);
        let mut with_auto = used;
        with_auto.push(music("dawn", 1, true));
        let names = SoundNames::new(parse_listing(list), &[], [("Hill".to_string(), with_auto)].into());
        let tracks = names.level_music("Hill");
        assert_eq!((tracks[0].label.as_str(), tracks[0].auto), ("Dawn", true));
        assert!(tracks[0].is_ambient() && !tracks.last().unwrap().is_ambient());
        assert!(names.level_music("nowhere").is_empty());
    }
}

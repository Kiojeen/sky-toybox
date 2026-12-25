//! What the game knows about itself beyond single files: names, seasons, spirits, creatures,
//! camera positions, constellations and sounds, joined up.
//!
//! [`World::load`] reads everything at once on several threads. Nothing here fails as a whole: a
//! missing or changed file leaves its part empty and adds a line to [`World::warnings`].
//!
//! * [`strings`]: the game's string tables and the names of things.
//! * [`seasons`], [`spirits`], [`creatures`], [`constellations`], [`camera_spots`],
//!   [`sound_names`]: one list each.
//! * [`places`], [`outfits`], [`anim_list`], [`levels`]: the tables behind them.
//! * [`vertex_motion`]: how creatures without a skeleton move.

pub mod anim_list;
pub mod arsc;
pub mod camera_spots;
pub mod constellations;
pub mod creatures;
pub mod levels;
pub mod outfits;
pub mod places;
pub mod seasons;
pub mod sound_names;
pub mod source;
pub mod spirits;
pub mod strings;
pub mod surface;
pub mod tgcl_scan;
pub mod vertex_motion;

#[cfg(test)]
mod install_tests;

use crate::game::install::{assets_dir, discover_levels};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// Levels take most of the time; more threads than this do not help.
const MAX_THREADS: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct World {
    pub strings: strings::Strings,
    pub landmarks: Vec<places::Landmark>,
    pub outfits: outfits::OutfitIndex,
    pub seasons: Vec<seasons::Season>,
    pub spirits: Vec<spirits::Spirit>,
    pub creatures: Vec<creatures::Creature>,
    pub constellations: Vec<constellations::Constellation>,
    pub camera_spots: Vec<camera_spots::CameraSpot>,
    pub sounds: sound_names::SoundNames,
    /// Every animation pack with its clips and the sounds they trigger.
    pub anim_packs: Vec<anim_list::AnimPackInfo>,
    /// What could not be read.
    pub warnings: Vec<String>,
    pub load_time: Duration,
}

impl World {
    /// Reads the install at `game_root` with English names.
    pub fn load(game_root: &Path) -> World {
        Self::load_language(game_root, strings::ENGLISH)
    }

    pub fn load_language(game_root: &Path, language: &str) -> World {
        let start = Instant::now();
        let res = &source::resources_dir(game_root);
        let assets = &assets_dir(game_root);
        let threads = std::thread::available_parallelism().map_or(4, usize::from).min(MAX_THREADS);

        let mut w = World::default();
        let mut warnings = Vec::new();
        std::thread::scope(|s| {
            let level_facts = s.spawn(|| levels::collect_all(&discover_levels(assets), threads));
            let text = s.spawn(|| strings::Strings::load(game_root, language));
            let outfit_defs = s.spawn(|| outfits::OutfitIndex::load_outfits(res));
            let npcs = s.spawn(|| spirits::load_npcs(res));
            let anims = s.spawn(|| -> Result<_> {
                let path = assets.join("initial/Data/Meshes/Bin/AnimationList.dat");
                anim_list::parse(&crate::files::read(path).context("cannot read AnimationList.dat")?)
            });
            let listing = s.spawn(|| sound_names::load_listing(game_root));
            let small = s.spawn(|| {
                (
                    outfits::OutfitIndex::load_props(res),
                    spirits::load_collectibles(res),
                    constellations::load(res),
                    places::load(res),
                )
            });
            let accents = s.spawn(|| -> HashMap<u32, [u8; 3]> {
                // Gaps are fine; numbers past the newest season simply have no file.
                (1..100).filter_map(|n| Some((n, seasons::load_accent(game_root, n)?))).collect()
            });

            let mut warn = |e: anyhow::Error| warnings.push(format!("{e:#}"));
            let (props, collectibles, maps, places) = join(small.join()).unwrap_or_else(|e| {
                warn(e);
                (Ok(Vec::new()), Ok(Vec::new()), Ok(Vec::new()), Ok(Vec::new()))
            });
            w.landmarks = take(places, &mut warn);
            w.constellations = take(maps, &mut warn);
            let collectibles = take(collectibles, &mut warn);
            w.strings = take(join(text.join()).and_then(|r| r), &mut warn);
            w.strings.set_landmarks(&w.landmarks);
            let outfit_defs = take(join(outfit_defs.join()).and_then(|r| r), &mut warn);
            w.outfits = outfits::OutfitIndex::new(outfit_defs, take(props, &mut warn));
            let npcs = take(join(npcs.join()).and_then(|r| r), &mut warn);
            w.anim_packs = take(join(anims.join()).and_then(|r| r), &mut warn);
            let listing = take(join(listing.join()).and_then(|r| r), &mut warn);
            let accents = take(join(accents.join()), &mut warn);
            let (facts, level_warnings) = take(join(level_facts.join()), &mut warn);
            warnings.extend(level_warnings);
            if facts.is_empty() {
                warnings.push("no levels found".to_string());
            }
            w.join_parts(assets, &npcs, &collectibles, listing, &accents, facts);
        });
        w.warnings = warnings;
        w.load_time = start.elapsed();
        w
    }

    fn join_parts(
        &mut self,
        assets: &Path,
        npcs: &[spirits::RawNpc],
        collectibles: &[spirits::Collectible],
        listing: Vec<sound_names::SoundInfo>,
        accents: &HashMap<u32, [u8; 3]>,
        facts: Vec<levels::LevelFacts>,
    ) {
        let mut seen_in: HashMap<String, Vec<String>> = HashMap::new();
        let mut level_sounds = HashMap::new();
        let mut sightings = Vec::new();
        for f in facts {
            for npc in f.npcs {
                seen_in.entry(npc).or_default().push(f.level.clone());
            }
            self.camera_spots.extend(f.cameras);
            sightings.extend(f.creatures);
            level_sounds.insert(f.level, f.sounds);
        }
        self.spirits = spirits::build(npcs, collectibles, &self.outfits, &self.constellations, &self.strings, &seen_in);
        self.seasons = seasons::build(&self.outfits, &self.spirits, &self.constellations, &self.strings);
        for s in &mut self.seasons {
            s.accent = s.number.and_then(|n| accents.get(&n)).copied();
        }
        self.creatures = creatures::build(assets, &self.anim_packs, &sightings);
        self.sounds = sound_names::SoundNames::new(listing, &self.anim_packs, level_sounds);
        self.name_spots();
    }

    /// Orders the spots by level and kind and gives each a label.
    fn name_spots(&mut self) {
        self.camera_spots.sort_by(|a, b| (&a.level, a.kind, &a.subject).cmp(&(&b.level, b.kind, &b.subject)));
        let titles: HashMap<&str, &str> =
            self.landmarks.iter().map(|l| (l.id.as_str(), l.title_key.as_str())).collect();
        let mut nth = 0;
        for i in 0..self.camera_spots.len() {
            let (before, rest) = self.camera_spots.split_at_mut(i);
            let spot = &mut rest[0];
            let same = before
                .last()
                .is_some_and(|p| (&p.level, p.kind, &p.subject) == (&spot.level, spot.kind, &spot.subject));
            nth = if same { nth + 1 } else { 1 };
            spot.name(&self.strings, &titles, nth);
        }
    }

    pub fn spirit(&self, id: &str) -> Option<&spirits::Spirit> {
        self.spirits.iter().find(|s| s.id == id)
    }

    pub fn season(&self, key: &str) -> Option<&seasons::Season> {
        self.seasons.iter().find(|s| s.key == key)
    }

    pub fn creature(&self, mesh: &str) -> Option<&creatures::Creature> {
        self.creatures.iter().find(|c| c.mesh == mesh)
    }

    /// Every emote a spirit teaches, named or not, once each: the game's list of emotes.
    pub fn emote_lessons(&self) -> Vec<&spirits::Lesson> {
        let mut out: Vec<&spirits::Lesson> = Vec::new();
        for l in self.spirits.iter().filter_map(|s| s.teaches.as_ref()).filter(|l| l.kind == spirits::LessonKind::Emote) {
            if !out.iter().any(|o| o.id == l.id) {
                out.push(l);
            }
        }
        out
    }

    /// The sounds a clip plays, with the frame of the clip each starts at. The pack is tried first, since
    /// the same name may be in two.
    pub fn clip_sounds(&self, pack: &str, clip: &str) -> &[anim_list::ClipSound] {
        let in_packs = |only: bool| self.anim_packs.iter().filter(move |p| !only || p.name == pack).find_map(|p| p.clips.iter().find(|c| c.name == clip));
        in_packs(true).or_else(|| in_packs(false)).map_or(&[], |c| c.sounds.as_slice())
    }

    /// Clips that play an emote, action or stance, with the pack each is in.
    pub fn clips_of<'a>(&'a self, lesson: &spirits::Lesson) -> Vec<(&'a str, &'a anim_list::ClipInfo)> {
        let clips = self.anim_packs.iter().flat_map(|p| p.clips.iter().map(|c| (p.name.as_str(), c)));
        clips.filter(|(_, c)| lesson.uses_clip(&c.name)).collect()
    }

    /// Sounds of an emote, action, stance or call, at every level.
    pub fn sounds_of(&self, lesson: &spirits::Lesson) -> Vec<&sound_names::SoundInfo> {
        let mut out: Vec<&sound_names::SoundInfo> = Vec::new();
        let events = self.clips_of(lesson).into_iter().flat_map(|(_, c)| c.sounds.iter().map(|s| s.event.clone()));
        for sound in lesson.call_event().into_iter().chain(events).filter_map(|e| self.sounds.find(&e)) {
            if !out.iter().any(|s| s.path == sound.path) {
                out.push(sound);
            }
        }
        out
    }

    /// Camera spots of a level, best establishing shots first.
    pub fn spots_in<'a>(&'a self, level: &'a str) -> impl Iterator<Item = &'a camera_spots::CameraSpot> {
        self.camera_spots.iter().filter(move |s| s.level.eq_ignore_ascii_case(level))
    }

    /// Named spirits that wear an outfit piece. The game has no name for most pieces, but
    /// "worn by Chill Sunbather" says what players would look for.
    pub fn worn_by(&self, outfit: &str) -> Vec<&spirits::Spirit> {
        let wears = |s: &spirits::Spirit| s.outfit.iter().any(|(_, o)| o == outfit);
        let shown = |s: &spirits::Spirit| s.named && !matches!(s.role, spirits::Role::Staff | spirits::Role::Test);
        self.spirits.iter().filter(|s| shown(s) && wears(s)).collect()
    }
}

fn join<T>(result: std::thread::Result<T>) -> Result<T> {
    result.map_err(|_| anyhow::anyhow!("a loading thread stopped unexpectedly"))
}

fn take<T: Default>(result: Result<T>, warn: &mut impl FnMut(anyhow::Error)) -> T {
    result.unwrap_or_else(|e| {
        warn(e);
        T::default()
    })
}

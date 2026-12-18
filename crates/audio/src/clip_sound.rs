//! The sounds an animation clip plays, found among the game's banks.
//!
//! `AnimationList.dat` gives each clip a list of sound events: a frame of the clip and the last part
//! of an FMOD event path (`anim_shrug`). The banks link events to the sounds they play, so an event
//! is looked up here by that name. Where an event has several takes the first playable one is used,
//! so a clip sounds the same every time it plays.

use crate::bank::AudioIndex;
use data::world::anim_list::{Audience, ClipSound};
use std::collections::HashMap;

/// Which sounds play for each event name.
#[derive(Default)]
pub struct EventSounds {
    /// By lower-case last part of the event path.
    by_event: HashMap<String, Vec<usize>>,
    /// Each sound's place among the sounds of the banks of its name, for [`AudioIndex::find`].
    rank: Vec<u32>,
}

/// A sound to start `frame` frames into a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    /// Clips count 30 frames a second, from 0.
    pub frame: u32,
    /// Index into [`AudioIndex::sounds`].
    pub sound: usize,
    /// 1 is the sound at its own loudness.
    pub gain: f32,
}

/// What became of a clip's sounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cues {
    pub cues: Vec<Cue>,
    /// Events the clip names that no sound of the banks plays.
    pub missing: Vec<String>,
}

impl EventSounds {
    pub fn new(index: &AudioIndex) -> Self {
        let mut made = Self::from_links((0..index.sounds.len()).filter(|&i| index.sounds[i].playable()).map(|i| (i, index.event_names(i).into_iter().map(str::to_owned).collect::<Vec<_>>())));
        let mut counted: HashMap<String, u32> = HashMap::new();
        made.rank = index
            .sounds
            .iter()
            .map(|s| {
                let n = counted.entry(index.groups[s.group].name.to_ascii_lowercase()).or_default();
                *n += 1;
                *n - 1
            })
            .collect();
        made
    }

    /// What [`AudioIndex::find`] takes as the sound's name to find exactly this one: `#n`.
    pub fn key(&self, sound: usize) -> String {
        format!("#{}", self.rank.get(sound).copied().unwrap_or(0))
    }

    /// From each sound and the event paths that play it.
    pub fn from_links(links: impl IntoIterator<Item = (usize, Vec<String>)>) -> Self {
        let mut by_event: HashMap<String, Vec<usize>> = HashMap::new();
        for (sound, events) in links {
            for e in events {
                let leaf = e.rsplit('/').next().unwrap_or(&e).to_ascii_lowercase();
                let at = by_event.entry(leaf).or_default();
                if !at.contains(&sound) {
                    at.push(sound);
                }
            }
        }
        Self { by_event, rank: Vec::new() }
    }

    /// The sound an event plays.
    pub fn find(&self, event: &str) -> Option<usize> {
        self.by_event.get(&event.to_ascii_lowercase())?.first().copied()
    }

    pub fn len(&self) -> usize {
        self.by_event.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_event.is_empty()
    }
}

/// The sounds of a clip, as the player of it hears them. A clip often names an event three times for
/// the three audiences (the player, the others, everyone), which would play it on top of itself,
/// so each event at each frame is taken once: the player's own version first. `sounds` frames count
/// from the clip's start, as the file has them.
pub fn cues(sounds: &[ClipSound], names: &EventSounds) -> Cues {
    let mut out = Cues::default();
    let mut seen: Vec<(u32, &str)> = Vec::new();
    // The player's version of each moment before the others'.
    let mut order: Vec<&ClipSound> = sounds.iter().collect();
    order.sort_by_key(|s| match s.heard_by {
        Audience::Player => 0,
        Audience::Everyone => 1,
        Audience::Others => 2,
    });
    for s in order {
        if seen.iter().any(|(f, e)| *f == s.frame && e.eq_ignore_ascii_case(&s.event)) {
            continue;
        }
        seen.push((s.frame, &s.event));
        match names.find(&s.event) {
            Some(sound) => out.cues.push(Cue { frame: s.frame, sound, gain: s.volume.filter(|v| *v > 0.0).map_or(1.0, |v| v.min(1.0)) }),
            None if !out.missing.iter().any(|m| m.eq_ignore_ascii_case(&s.event)) => out.missing.push(s.event.clone()),
            None => {}
        }
    }
    out.cues.sort_by_key(|c| c.frame);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(frame: u32, event: &str, by: Audience) -> ClipSound {
        ClipSound { frame, event: event.into(), min_dist: 1.0, max_dist: 9.0, heard_by: by, volume: None }
    }

    #[test]
    fn events_are_found_by_the_last_part_of_their_path() {
        let names = EventSounds::from_links([(7, vec!["event:/sound/Avatar/Emote/anim_Shrug".to_owned()]), (9, vec!["event:/sound/Avatar/Emote/anim_Shrug".to_owned()])]);
        assert_eq!(names.find("ANIM_shrug"), Some(7), "the first take, whatever the case");
        assert_eq!(names.find("anim_nod"), None);
    }

    #[test]
    fn three_audiences_of_one_event_play_once() {
        let names = EventSounds::from_links([(3, vec!["event:/a/anim_clap".to_owned()]), (4, vec!["event:/a/anim_clapLv3".to_owned()])]);
        let list = [
            sound(5, "anim_clap", Audience::Others),
            sound(5, "anim_clap", Audience::Player),
            sound(5, "anim_clap", Audience::Everyone),
            sound(20, "anim_clapLv3", Audience::Everyone),
            sound(22, "anim_gone", Audience::Everyone),
            sound(24, "anim_gone", Audience::Player),
        ];
        let got = cues(&list, &names);
        assert_eq!(got.cues.iter().map(|c| (c.frame, c.sound)).collect::<Vec<_>>(), [(5, 3), (20, 4)]);
        assert_eq!(got.missing, ["anim_gone"], "named once however often the clip asks for it");
    }

    /// How many of the game's emotes have their sounds in the banks. Prints the ones that do not.
    #[test]
    fn the_sounds_of_the_games_emotes_are_found() {
        use data::game::Progress;
        let Some(root) = data::testing::game_root("the_sounds_of_the_games_emotes_are_found") else { return };
        let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Progress::default()).unwrap();
        let world = data::world::World::load(&root);
        let names = EventSounds::new(&index);
        let (mut with_sound, mut found, mut whole) = (0, 0, 0);
        let mut lost: Vec<String> = Vec::new();
        let mut silent: Vec<String> = Vec::new();
        let lessons = world.emote_lessons();
        for l in &lessons {
            let clips = world.clips_of(l);
            let events: Vec<&ClipSound> = clips.iter().flat_map(|(_, c)| &c.sounds).collect();
            if events.is_empty() {
                silent.push(l.id.clone());
                continue;
            }
            with_sound += 1;
            let got = cues(&events.iter().map(|s| (*s).clone()).collect::<Vec<_>>(), &names);
            if !got.cues.is_empty() {
                found += 1;
            }
            if got.missing.is_empty() {
                whole += 1;
            } else {
                lost.push(format!("{} ({})", l.id, got.missing.join(", ")));
            }
        }
        eprintln!("{} emotes, {with_sound} name sounds, {found} have at least one found, {whole} have all of them", lessons.len());
        eprintln!("no sound events: {}", silent.join(", "));
        eprintln!("some sounds not found: {}", lost.join("; "));
        assert!(with_sound > 0 && found * 10 >= with_sound * 8, "most emotes with sounds find them");
    }
}


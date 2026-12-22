//! The music a timeline starts, found in the game's banks as Level music finds a level's
//! (`docs/level-music.md`): the cue is the last part of an event under `event:/music/`, and of the
//! recordings that event plays the longest is the piece itself.

use audio::bank::AudioIndex;
use audio::clip_sound::EventSounds;
use data::world::sound_names::{SoundInfo, SoundNames};
use film::{SoundClip, SoundSource};

/// Seconds music cut off by the end of the timeline takes to go.
const TAIL: f32 = 1.0;

/// The event a music cue of a timeline means. Some cues are spelt differently from their event:
/// `ap09intro` is filed as `ap9intro`, and `ap10intro` as `ap10intro3D`, the one event whose name
/// starts with it.
pub fn event<'a>(names: &'a SoundNames, cue: &str) -> Option<&'a SoundInfo> {
    let music = |i: &&SoundInfo| i.path.get(..13).is_some_and(|p| p.eq_ignore_ascii_case("event:/music/"));
    let lower = cue.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let short = season_digits(&lower);
    if let Some(i) = names.find(&lower).filter(music).or_else(|| names.find(&short).filter(music)) {
        return Some(i);
    }
    let mut starting = names.sounds.iter().filter(music).filter(|i| i.name().to_ascii_lowercase().starts_with(&short));
    match (starting.next(), starting.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// The cue as a clip of the film's music, from `at` to the end of the timeline at most, and the
/// event it plays.
#[allow(clippy::too_many_arguments)]
pub fn clip(names: &SoundNames, sounds: &EventSounds, index: &AudioIndex, cue: &str, at: f32, volume: f32, fade: f32, end: f32) -> Option<(SoundClip, String)> {
    let info = event(names, cue)?;
    let &s = index.sounds_of(&info.path).first()?;
    let sound = index.sounds.get(s)?;
    let bank = index.groups.get(sound.group)?.name.clone();
    let long = sound.info.duration_secs() as f32;
    let secs = long.min((end - at).max(0.5));
    let clip = SoundClip {
        id: 0,
        start: at,
        trim: 0.0,
        secs,
        label: info.label.clone(),
        source: SoundSource::Game { bank, name: sounds.key(s) },
        volume: volume.clamp(0.0, 2.0),
        fade_in: fade.min(secs * 0.5),
        fade_out: if secs < long - 0.05 { TAIL.min(secs * 0.5) } else { 0.0 },
        looping: false,
        effects: None,
    };
    Some((clip, info.path.clone()))
}

/// `ap09` and `ap9` are the same season: zeros after `ap` are dropped.
pub fn season_digits(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("ap") {
        out.push_str(&rest[..i + 2]);
        rest = rest[i + 2..].trim_start_matches('0');
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::world::sound_names::parse_listing;

    #[test]
    fn cues_are_found_under_other_spellings() {
        let list = "event:/music/cinematics/ap9intro, 1\nevent:/music/cinematics/ap10intro3D, 2\nevent:/music/cinematics/ap2finale, 3\n\
            event:/music/cinematics/ap18intropart1, 4\nevent:/music/cinematics/ap18intropart2, 5\nevent:/sound/ap2finaleboom, 6";
        let names = SoundNames::new(parse_listing(list), &[], Default::default());
        let path = |cue: &str| event(&names, cue).map(|i| i.path.as_str());
        assert_eq!(path("ap2finale"), Some("event:/music/cinematics/ap2finale"));
        assert_eq!(path("AP09intro"), Some("event:/music/cinematics/ap9intro"));
        assert_eq!(path("ap10intro"), Some("event:/music/cinematics/ap10intro3D"));
        assert_eq!(path("ap18intro"), None, "two events start so: neither is guessed");
        assert_eq!(path("ap15intro"), None);
        assert_eq!(path(""), None);
        assert_eq!(season_digits("questap06"), "questap6");
        assert_eq!(season_digits("ap10_intro"), "ap10_intro");
    }
}

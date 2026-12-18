//! Ducking: a track that turns down while the others sound, as music does under a voice.

use crate::model::{Film, SoundTrack};

/// How long before a lead sound begins the track starts to give way, in seconds.
pub const ATTACK: f32 = 0.3;
/// How long it takes to come back up once the lead sounds are over.
pub const RELEASE: f32 = 0.8;
/// Leads closer together than this are one stretch, so the track does not pump between words.
pub const BRIDGE: f32 = 0.6;
/// A track that ducks never goes quieter than this share of itself.
const FLOOR: f32 = 0.05;

/// A stretch of the film where a ducking track is turned down. Times are film seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dip {
    pub from: f32,
    pub to: f32,
    /// Loudness inside, as a share of the track's own.
    pub gain: f32,
    pub attack: f32,
    pub release: f32,
}

impl SoundTrack {
    /// Whether the track gives way to others.
    pub fn ducks(&self) -> bool {
        self.duck > 0.0
    }

    /// Loudness inside a dip, as a share of the track's own.
    pub fn ducked_gain(&self) -> f32 {
        (1.0 - self.duck.clamp(0.0, 1.0)).max(FLOOR)
    }
}

impl Film {
    /// Where track `n` is turned down. See [`dips`].
    pub fn dips(&self, n: usize) -> Vec<Dip> {
        dips(&self.sounds, n)
    }
}

/// Where track `n` of `tracks` is turned down: wherever a track that does not duck has a sound
/// going. Muted tracks and silent ones lead nothing.
pub fn dips(tracks: &[SoundTrack], n: usize) -> Vec<Dip> {
    let Some(track) = tracks.get(n).filter(|t| t.ducks()) else { return Vec::new() };
    let mut spans: Vec<(f32, f32)> = tracks
        .iter()
        .enumerate()
        .filter(|(i, t)| *i != n && !t.mute && !t.ducks() && t.volume > 0.0)
        .flat_map(|(_, t)| t.clips.iter().filter(|c| c.volume > 0.0 && c.secs > 0.0).map(|c| (c.start, c.start + c.secs)))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (from, to) in spans {
        match merged.last_mut() {
            Some(last) if from <= last.1 + BRIDGE => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    let gain = track.ducked_gain();
    merged.into_iter().map(|(from, to)| Dip { from, to, gain, attack: ATTACK, release: RELEASE }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SoundClip, SoundSource};

    fn clip(id: u64, start: f32, secs: f32) -> SoundClip {
        SoundClip {
            id,
            start,
            trim: 0.0,
            secs,
            label: String::new(),
            source: SoundSource::File("a.wav".into()),
            volume: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looping: false,
            effects: None,
        }
    }

    fn film() -> Film {
        let mut music = SoundTrack::new("Music");
        music.duck = 0.7;
        music.clips.push(clip(1, 0.0, 30.0));
        let mut voice = SoundTrack::new("Voice");
        voice.clips = vec![clip(2, 4.0, 2.0), clip(3, 6.3, 1.0), clip(4, 12.0, 3.0)];
        Film { sounds: vec![music, voice], ..Film::default() }
    }

    #[test]
    fn a_track_gives_way_under_the_others_and_not_otherwise() {
        let f = film();
        let dips = f.dips(0);
        // The two lines close together are one stretch; the third is its own.
        assert_eq!(dips.iter().map(|d| (d.from, d.to)).collect::<Vec<_>>(), [(4.0, 7.3), (12.0, 15.0)]);
        assert!((dips[0].gain - 0.3).abs() < 1e-5);
        assert!(f.dips(1).is_empty(), "the voice does not duck");
        assert!(f.dips(9).is_empty());
    }

    #[test]
    fn muted_and_ducking_tracks_lead_nothing() {
        let mut f = film();
        f.sounds[1].mute = true;
        assert!(f.dips(0).is_empty());
        f.sounds[1].mute = false;
        // Two tracks that duck do not turn each other down.
        f.sounds[1].duck = 0.5;
        assert!(f.dips(0).is_empty() && f.dips(1).is_empty());
        f.sounds[1].duck = 0.0;
        f.sounds[0].duck = 0.0;
        assert!(f.dips(0).is_empty(), "off means off");
        // Full ducking still leaves a trace of the track.
        f.sounds[0].duck = 1.0;
        assert!(f.dips(0)[0].gain > 0.0);
    }

    #[test]
    fn old_films_have_no_ducking() {
        let t: SoundTrack = serde_json::from_str(r#"{"name":"Music","clips":[]}"#).unwrap();
        assert_eq!((t.duck, t.volume), (0.0, 1.0));
    }
}

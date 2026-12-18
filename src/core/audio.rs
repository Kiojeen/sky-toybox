//! Sound for the whole app: the one output and the decoded sounds, shared by Audio and Film,
//! and what turns a film's sound tracks into a mix. See `docs/sound-mixing.md`.

use super::jobs::{self, Job, Jobs};
use anyhow::Result;
use audio::bank::AudioIndex;
use audio::dsp::FxSettings;
use audio::mix::{Clip, Dip, Mix};
use audio::{Player, Pool, Sound, Source, Want};
use data::game::Progress;
use film::model::SoundTrack;
use film::{Film, SoundClip, SoundSource};
use std::sync::Arc;

pub struct Audio {
    pub player: Player,
    pub pool: Arc<Pool>,
    /// The player's mix is the sounds of an emote in the Avatar section, not the film's.
    pub emote_mix: std::sync::atomic::AtomicBool,
    /// What the panel of levels and the agent see of the level's music, and ask of it.
    pub level_music: super::level_music::Link,
}

impl Default for Audio {
    fn default() -> Self {
        // Tests keep time but never open a sound card.
        let player = if cfg!(test) { Player::silent() } else { Player::new() };
        Self { player, pool: Arc::default(), emote_mix: Default::default(), level_music: Default::default() }
    }
}

/// A sound on its way to the film: what it is, and the part and effects chosen in Audio.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundPick {
    pub source: SoundSource,
    pub label: String,
    /// Where it starts and how long it lasts, in seconds of what is heard after the effects.
    pub trim: f32,
    pub secs: f32,
    pub looping: bool,
    /// `FxSettings` as JSON, as [`SoundClip::effects`] has it.
    pub effects: Option<serde_json::Value>,
}

impl SoundPick {
    pub fn clip(&self, id: u64, start: f32) -> SoundClip {
        SoundClip {
            id,
            start,
            trim: self.trim,
            secs: self.secs,
            label: self.label.clone(),
            source: self.source.clone(),
            volume: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looping: self.looping,
            effects: self.effects.clone(),
        }
    }
}

pub fn source(s: &SoundSource) -> Source {
    match s {
        SoundSource::Game { bank, name } => Source::Game { bank: bank.clone(), name: name.clone() },
        SoundSource::File(path) => Source::File(path.clone()),
    }
}

/// What has to be decoded to hear `clip`.
pub fn want(clip: &SoundClip) -> Want {
    // Effects this version cannot read are left off rather than losing the clip.
    let fx = clip.effects.as_ref().and_then(|v| serde_json::from_value::<FxSettings>(v.clone()).ok());
    Want { source: source(&clip.source), fx, looping: clip.looping }
}

/// `clip` as the mixer takes it, on a track of this loudness that gives way in these places.
pub fn place(clip: &SoundClip, track: f32, dips: &[film::Dip], sound: &Sound) -> Clip {
    Clip {
        dips: dips
            .iter()
            .map(|d| Dip { from: f64::from(d.from), to: f64::from(d.to), gain: d.gain, attack: f64::from(d.attack), release: f64::from(d.release) })
            .collect(),
        pcm: Arc::clone(&sound.pcm),
        start: f64::from(clip.start),
        trim: f64::from(clip.trim),
        secs: f64::from(clip.secs),
        gain: clip.volume * track,
        fade_in: f64::from(clip.fade_in),
        fade_out: f64::from(clip.fade_out),
        looping: clip.looping,
        loop_points: sound.loop_points,
    }
}

/// The clips that can be heard, with their track's loudness and where the track gives way.
fn heard(tracks: &[SoundTrack]) -> impl Iterator<Item = (&SoundClip, f32, Vec<film::Dip>)> {
    tracks.iter().enumerate().filter(|(_, t)| !t.mute).flat_map(move |(n, t)| {
        let dips = film::duck::dips(tracks, n);
        t.clips.iter().map(move |c| (c, t.volume, dips.clone()))
    })
}

/// Decodes everything and mixes it, for an export. Also says which sounds could not be used.
/// Runs on a worker.
pub fn load_film(film: &Film, pool: &Pool, index: Option<&AudioIndex>, progress: &Progress) -> Result<(Mix, Vec<String>)> {
    let (mut clips, mut bad) = (Vec::new(), Vec::new());
    for (clip, volume, dips) in heard(&film.sounds) {
        match pool.load(&want(clip), index, progress) {
            Ok(s) => clips.push(place(clip, volume, &dips, &s)),
            Err(e) => {
                progress.check_cancelled()?;
                bad.push(format!("{}: {e:#}", clip.label));
            }
        }
    }
    Ok((Mix::new(clips), bad))
}

/// Keeps the sounds of the open film decoded and the player's mix up to date.
#[derive(Default)]
pub struct FilmSound {
    /// The tracks the mix was made from.
    seen: Vec<SoundTrack>,
    /// Every sound of the film, so a long film never falls out of the [`Pool`].
    kept: Vec<(Want, Result<Arc<Sound>, String>)>,
    job: Option<Job<(Want, Result<Arc<Sound>, String>)>>,
    made: bool,
}

impl FilmSound {
    /// Call every frame while the film is open. Decodes what is missing, one sound after
    /// another, and gives the player a new mix when a clip changed or a sound arrived. True
    /// when it did.
    pub fn follow(&mut self, film: &Film, audio: &Audio, index: Option<&Arc<AudioIndex>>, jobs: &mut Jobs, ctx: &egui::Context) -> bool {
        let mut new = !self.made || self.seen != film.sounds;
        if new {
            self.seen.clone_from(&film.sounds);
            let used: Vec<Want> = film.sounds.iter().flat_map(|t| &t.clips).map(want).collect();
            self.kept.retain(|(w, _)| used.contains(w));
        }
        if let Some(Ok(done)) = jobs::take(&mut self.job) {
            self.kept.push(done);
            new = true;
        }
        if self.job.is_none() {
            let next = self.seen.iter().flat_map(|t| &t.clips).find(|c| {
                // The game's sounds wait for the list of them.
                (index.is_some() || matches!(c.source, SoundSource::File(_))) && !self.kept.iter().any(|(w, _)| *w == want(c))
            });
            if let Some(c) = next {
                let (w, pool, index) = (want(c), Arc::clone(&audio.pool), index.cloned());
                self.job = Some(Job::start(jobs, ctx, format!("Reading {}", c.label), move |p| {
                    let sound = pool.load(&w, index.as_deref(), p).map_err(|e| format!("{e:#}"));
                    Ok((w, sound))
                }));
            }
        }
        if new {
            let clips = heard(&self.seen).filter_map(|(c, v, d)| Some(place(c, v, &d, self.sound(c)?)));
            audio.player.mix.set(Arc::new(Mix::new(clips)));
            self.made = true;
        }
        new
    }

    /// Has the player's mix made again at the next [`follow`](Self::follow), for after something
    /// else used it.
    pub fn invalidate(&mut self) {
        self.made = false;
    }

    fn get(&self, clip: &SoundClip) -> Option<&Result<Arc<Sound>, String>> {
        let w = want(clip);
        self.kept.iter().find(|(k, _)| *k == w).map(|(_, s)| s)
    }

    /// The clip's sound once it is decoded, with [`Sound::peaks`] to draw it from.
    pub fn sound(&self, clip: &SoundClip) -> Option<&Arc<Sound>> {
        self.get(clip)?.as_ref().ok()
    }

    /// Why the clip stays silent.
    pub fn problem(&self, clip: &SoundClip) -> Option<&str> {
        self.get(clip)?.as_ref().err().map(String::as_str)
    }

    /// Tries sounds that failed again, for after a file was put back.
    pub fn retry(&mut self) {
        self.kept.retain(|(_, s)| s.is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::bank::Pcm;
    use audio::bank::wav::{self, WavFormat};
    use audio::dsp::settings::Speed;

    #[test]
    fn a_film_is_heard_as_it_is_written() {
        let dir = std::env::temp_dir().join(format!("film-sound-{}", std::process::id()));
        let path = dir.join("flat.wav");
        wav::write(&path, &Pcm::new(48_000, 1, vec![0.5; 48_000]), WavFormat::Float32, None).unwrap();
        let pick = SoundPick { source: SoundSource::File(path), label: "flat".into(), trim: 0.0, secs: 1.0, looping: false, effects: None };
        let mut film = Film::default();
        let mut track = SoundTrack::new("Music");
        track.volume = 0.5;
        track.clips.push(pick.clip(1, 0.25));
        let fx = FxSettings { speed: Speed { on: true, rate: 2.0, reverse: false }, ..FxSettings::default() };
        track.clips.push(SoundClip { secs: 0.5, effects: serde_json::to_value(fx).ok(), ..pick.clip(2, 2.0) });
        track.clips.push(SoundClip { source: SoundSource::File(dir.join("gone.wav")), ..pick.clip(3, 0.0) });
        film.sounds = vec![track.clone(), SoundTrack { mute: true, ..track }];

        let (audio, mut jobs, ctx) = (Audio::default(), Jobs::default(), egui::Context::default());
        let (mix, bad) = load_film(&film, &audio.pool, None, &Progress::default()).unwrap();
        assert_eq!(bad.len(), 1, "{bad:?}");
        assert!(bad[0].starts_with("flat: gone.wav"));
        let at = |t: f64| mix.render_secs(t, t + 0.001)[0];
        assert_eq!([at(0.1), at(0.25), at(1.2), at(1.3)], [0.0, 0.25, 0.25, 0.0]);
        assert!((at(2.25) - 0.25).abs() < 1e-3);
        assert_eq!((at(2.6), mix.secs()), (0.0, 2.5));

        let mut live = FilmSound::default();
        while live.kept.len() < 3 {
            live.follow(&film, &audio, None, &mut jobs, &ctx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let clips = &film.sounds[0].clips;
        assert!(live.sound(&clips[0]).is_some() && live.problem(&clips[2]).is_some());
        assert!((live.sound(&clips[1]).unwrap().peaks.secs() - 0.5).abs() < 0.01);
        assert!(!live.follow(&film, &audio, None, &mut jobs, &ctx), "nothing changed");
        film.sounds[0].clips.truncate(1);
        assert!(live.follow(&film, &audio, None, &mut jobs, &ctx));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn music_gives_way_under_a_voice() {
        let dir = std::env::temp_dir().join(format!("film-duck-{}", std::process::id()));
        let path = dir.join("flat.wav");
        wav::write(&path, &Pcm::new(48_000, 1, vec![0.4; 48_000 * 6]), WavFormat::Float32, None).unwrap();
        let pick = SoundPick { source: SoundSource::File(path), label: "flat".into(), trim: 0.0, secs: 6.0, looping: false, effects: None };
        let mut music = SoundTrack::new("Music");
        music.duck = 0.75;
        music.clips.push(pick.clip(1, 0.0));
        let mut voice = SoundTrack::new("Voice");
        voice.clips.push(SoundClip { secs: 1.0, ..pick.clip(2, 2.0) });
        let film = Film { sounds: vec![music, voice], ..Film::default() };
        let audio = Audio::default();
        let (mix, bad) = load_film(&film, &audio.pool, None, &Progress::default()).unwrap();
        assert!(bad.is_empty(), "{bad:?}");
        let at = |t: f64| mix.render_secs(t, t + 0.001)[0];
        assert!((at(0.5) - 0.4).abs() < 1e-3, "alone, the music is as loud as it is");
        assert!((at(2.5) - (0.4 * 0.25 + 0.4)).abs() < 1e-3, "under the voice it is a quarter of that: {}", at(2.5));
        assert!(at(1.9) < 0.4 + 0.4 * 0.99 && at(1.9) > 0.1, "it is already on its way down before the voice");
        assert!((at(5.5) - 0.4).abs() < 1e-3, "and it is back afterwards");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

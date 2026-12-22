//! The sounds of an emote, heard as it plays.
//!
//! Each clip of the game lists sound events by frame (see `audio::clip_sound`). Here they are laid
//! on a timeline as the clips of an emote follow each other, as film sound clips so the same decoding
//! and mixing as the film's serves them.

use super::Cx;
use super::audio::{Audio, FilmSound};
use audio::bank::AudioIndex;
use audio::clip_sound::{EventSounds, cues};
use film::model::SoundTrack;
use film::{ClipRef, Film, SoundClip, SoundSource};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// What an emote sounds like: its clips' sounds on a timeline, and the events that no sound was
/// found for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmoteTimeline {
    pub clips: Vec<SoundClip>,
    /// Events named by the clips that no sound of the banks plays.
    pub missing: Vec<String>,
}

/// The sounds of `clips` played one after the other, each `lens` frames long, at `speed`, as clips of a
/// film that starts with the emote. `start` is seconds into the emote at which the timeline is
/// begun; with `passes` the last clip is gone through that many times, as a looping emote does.
pub fn timeline(world: &data::world::World, names: &EventSounds, index: &AudioIndex, clips: &[ClipRef], lens: &[f32], speed: f32, passes: u32) -> EmoteTimeline {
    let rate = data::kid::anim::CLIP_RATE * speed.max(0.05);
    let mut out = EmoteTimeline::default();
    let mut offset = 0.0;
    for (k, clip) in clips.iter().enumerate() {
        let len = lens.get(k).copied().unwrap_or(0.0);
        let got = cues(world.clip_sounds(&clip.pack, &clip.name), names);
        for m in got.missing {
            if !out.missing.contains(&m) {
                out.missing.push(m);
            }
        }
        // The last clip of a repeating emote goes round again and again.
        let again = if k + 1 == clips.len() { passes.max(1) } else { 1 };
        for pass in 0..again {
            let from = offset + len * pass as f32;
            for c in got.cues.iter().filter(|c| (c.frame as f32) <= len) {
                let (Some(s), Some(g)) = (index.sounds.get(c.sound), index.groups.get(index.sounds.get(c.sound).map_or(0, |s| s.group))) else { continue };
                out.clips.push(SoundClip {
                    id: out.clips.len() as u64 + 1,
                    start: (from + c.frame as f32) / rate,
                    trim: 0.0,
                    secs: s.info.duration_secs() as f32,
                    label: s.info.name.clone(),
                    source: SoundSource::Game { bank: g.name.clone(), name: names.key(c.sound) },
                    volume: c.gain,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    looping: false,
                    effects: None,
                });
            }
        }
        offset += len;
    }
    out
}

/// Plays the selected kid's emote sounds in time with it. One lives with the Avatar section.
#[derive(Default)]
pub struct EmoteSound {
    names: Option<(usize, Arc<EventSounds>)>,
    /// Only the sounds of the emote, for the film's mixer.
    film: Film,
    sound: FilmSound,
    /// The emote the timeline was made for: clips, speed in thousandths, and whether it repeats.
    made: Option<(Vec<ClipRef>, u32, bool)>,
    /// Seconds one round of the emote takes.
    total: f32,
    started: bool,
}

impl EmoteSound {
    /// Call every frame the emote is on show.
    pub fn follow(&mut self, cx: &mut Cx, stage: &mut crate::stage::Stage) {
        let Cx { session, lib, prefs, audio, jobs, ctx, .. } = cx;
        let (Some(world), Some(index)) = (lib.world.clone(), lib.sounds.clone()) else { return };
        let Some(kid) = session.project.kid() else { return };
        let play = &kid.play;
        if !prefs.emote_sounds || play.clips.is_empty() || play.paused.is_some() {
            self.hush(audio);
            return;
        }
        let key = (play.clips.clone(), (play.speed * 1000.0) as u32, play.looping);
        if self.made.as_ref() != Some(&key) {
            let at = Arc::as_ptr(&index) as usize;
            if self.names.as_ref().is_none_or(|(p, _)| *p != at) {
                self.names = Some((at, Arc::new(EventSounds::new(&index))));
            }
            let names = self.names.as_ref().map(|(_, n)| n.clone()).unwrap_or_default();
            let lens = crate::stage::clips::lengths(&play.clips, play.looping, lib);
            // One round: a repeating emote starts its last clip again when the round is over, and
            // the sounds are started again with it.
            let t = timeline(&world, &names, &index, &play.clips, &lens, play.speed, 1);
            let mut track = SoundTrack::new("Emote");
            track.clips = t.clips;
            self.film = Film::default();
            self.film.sounds = vec![track];
            self.total = crate::stage::clips::emote_secs(&play.clips, play.looping, play.speed, lib);
            self.made = Some(key);
            self.started = false;
        }
        let changed = self.sound.follow(&self.film, audio, Some(&index), jobs, ctx);
        audio.emote_mix.store(true, Ordering::Relaxed);
        let (place, _) = stage.progress(kid, lib);
        let at = f64::from(place * self.total);
        let mix = &audio.player.mix;
        let done = !play.looping && place > 0.995;
        // The mix runs by the sound card's clock and the emote by the frames'; they part when it goes round.
        let off = (mix.position() - at).abs() > 0.25;
        if !done && (!self.started || changed || !mix.is_playing() || off) {
            mix.play(at, f64::from(self.total) + 4.0);
            self.started = true;
        }
    }

    /// Leaves the player's mix to something else for now, and makes the emote's again when it
    /// is next heard.
    pub fn give_way(&mut self) {
        self.started = false;
        self.made = None;
        self.sound.invalidate();
    }

    /// Stops what this has started.
    fn hush(&mut self, audio: &Audio) {
        if audio.emote_mix.swap(false, Ordering::Relaxed) {
            audio.player.mix.pause();
        }
        self.started = false;
    }
}

/// The emotes of a film's acts as a track of sounds, placed on the film's timeline; `None` when no act
/// has any. An act plays its clips from where its trim leaves it, at its speed, for as long as it
/// lasts, and a repeating one goes round until then.
pub fn film_track(film: &Film, world: &data::world::World, names: &EventSounds, index: &AudioIndex, lib: &mut super::Library) -> Option<SoundTrack> {
    let starts = film.starts();
    let mut track = SoundTrack::new("Emote sounds");
    for (si, shot) in film.shots.iter().enumerate() {
        let start = starts.get(si).copied().unwrap_or(0.0);
        for role in shot.roles.iter().filter(|r| !r.hidden) {
            for act in role.acts.iter().filter(|a| !a.clips.is_empty()) {
                let lens = crate::stage::clips::lengths(&act.clips, act.looping, lib);
                let last = lens.last().copied().unwrap_or(0.0);
                let speed = act.speed.max(0.05);
                // Frames of the emote the act gets through, counted from its first clip.
                let frames = (act.secs + act.trim) * speed * data::kid::anim::CLIP_RATE;
                let before: f32 = lens.iter().sum::<f32>() - last;
                let passes = if act.looping && last > 0.5 { (((frames - before) / last).ceil().max(1.0) as u32 + 1).min(400) } else { 1 };
                for mut c in timeline(world, names, index, &act.clips, &lens, 1.0, passes).clips {
                    // `c.start` is seconds of the emote at its own pace.
                    let at = act.start - act.trim + c.start / speed;
                    if at < act.start - 1e-3 || at >= act.start + act.secs || at >= shot.secs {
                        continue;
                    }
                    c.id = track.clips.len() as u64 + 1;
                    c.start = start + at;
                    track.clips.push(c);
                }
            }
        }
    }
    (!track.clips.is_empty()).then_some(track)
}

/// `film` with the sounds of its emotes added, for hearing it or saving it.
pub fn with_emote_sounds(film: &Film, lib: &mut super::Library) -> Film {
    let mut out = film.clone();
    let (Some(world), Some(index)) = (lib.world.clone(), lib.sounds.clone()) else { return out };
    if let Some(t) = film_track(film, &world, &EventSounds::new(&index), &index, lib) {
        out.sounds.push(t);
    }
    out
}

/// The film as it is heard in the Film section: its own sounds and those of its emotes, made again
/// only when either changed.
#[derive(Default)]
pub struct FilmEmotes {
    heard: Film,
    /// What `heard` was made from: the sound tracks, each act with where its shot is, and whether
    /// emote sounds are on and the game's sounds are known.
    key: Option<(Vec<SoundTrack>, Vec<(f32, f32, film::Act)>, bool, bool)>,
}

impl FilmEmotes {
    pub fn film(&mut self, film: &Film, on: bool, lib: &mut super::Library) -> &Film {
        let starts = film.starts();
        let acts: Vec<(f32, f32, film::Act)> = if on {
            let mut all = Vec::new();
            for (i, s) in film.shots.iter().enumerate() {
                let at = starts.get(i).copied().unwrap_or(0.0);
                all.extend(s.roles.iter().filter(|r| !r.hidden).flat_map(|r| &r.acts).map(|a| (at, s.secs, a.clone())));
            }
            all
        } else {
            Vec::new()
        };
        let known = lib.sounds.is_some() && lib.world.is_some();
        let same = self.key.as_ref().is_some_and(|(s, a, o, k)| *s == film.sounds && *a == acts && *o == on && *k == known);
        if !same {
            self.heard = if on { with_emote_sounds(film, lib) } else { film.clone() };
            self.key = Some((film.sounds.clone(), acts, on, known));
        }
        &self.heard
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::world::World;

    #[test]
    fn the_sounds_of_an_emote_land_on_its_timeline_and_are_found_again() {
        let Some(root) = data::testing::game_root("the_sounds_of_an_emote_land_on_its_timeline") else { return };
        let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Default::default()).unwrap();
        let world = World::load(&root);
        let names = EventSounds::new(&index);
        let lessons = world.emote_lessons();
        let lesson = lessons.iter().find(|l| l.id == "shrug").expect("the shrug emote");
        let (pack, clip) = world.clips_of(lesson).into_iter().find(|(_, c)| !c.sounds.is_empty()).expect("a clip with sounds");
        let frames = (clip.last - clip.first + 1) as f32;
        let refs = [ClipRef { pack: pack.to_owned(), name: clip.name.clone() }];
        let once = timeline(&world, &names, &index, &refs, &[frames], 1.0, 1);
        assert!(!once.clips.is_empty(), "a clip that lists sounds has them");
        assert!(once.clips.iter().all(|c| c.start >= 0.0 && c.start <= frames / 30.0 + 1e-3));
        // Each is found again by the bank and name the film's mixer will look for.
        for c in &once.clips {
            let SoundSource::Game { bank, name } = &c.source else { panic!("game sounds only") };
            let found = index.find(bank, name).expect("the key finds a sound");
            assert_eq!(index.sounds[found].info.name, c.label);
        }
        // At twice the pace everything comes in half the time.
        let fast = timeline(&world, &names, &index, &refs, &[frames], 2.0, 1);
        assert_eq!(fast.clips.len(), once.clips.len());
        for (a, b) in once.clips.iter().zip(&fast.clips) {
            assert!((a.start - b.start * 2.0).abs() < 1e-4);
        }
        // A repeating emote's last clip comes round again after one length.
        let twice = timeline(&world, &names, &index, &refs, &[frames], 1.0, 2);
        assert_eq!(twice.clips.len(), once.clips.len() * 2);
        let (first, second) = (once.clips[0].start, twice.clips.iter().find(|c| c.start > frames / 30.0).map(|c| c.start - frames / 30.0));
        assert!(second.is_some_and(|s| s >= 0.0 && (s - first).abs() < 1e-3 || s > first));
    }
}

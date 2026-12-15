//! The open sound: decoding it, playing it, and the changes made to it.

use super::names::Names;
use crate::core::jobs::{Job, Jobs};
use crate::core::{Cx, SoundPick};
use anyhow::Result;
use sky_audio::bank::{AudioIndex, Pcm};
use sky_audio::dsp::{FxSettings, render_with};
use sky_audio::mix::span_after;
use sky_audio::{Player, Sound, Source, Want};
use sky_data::game::Progress;
use sky_film::SoundSource;
use std::path::PathBuf;
use std::sync::Arc;

/// What can be opened.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// An index into `AudioIndex::sounds`.
    Game(usize),
    File(PathBuf),
}

/// How many steps back an edited sound keeps. A long piece of music takes 50 MB a step.
const STEPS: usize = 12;

pub struct Open {
    pub item: Item,
    /// Where it comes from, for the film.
    pub source: SoundSource,
    pub title: String,
    /// The name files get, without an ending.
    pub file_stem: String,
    /// As it is now.
    pub sound: Arc<Sound>,
    /// What it was before each change, oldest first, and what the change was.
    before: Vec<(Arc<Sound>, String)>,
    /// Changes taken back, the one to do again next last.
    after: Vec<(Arc<Sound>, String)>,
    /// Changes made since it was opened, including those too old to take back.
    pub changes: usize,
}

impl Open {
    pub fn frames(&self) -> f64 {
        self.sound.pcm.frames() as f64
    }

    pub fn rate(&self) -> f64 {
        f64::from(self.sound.pcm.sample_rate.max(1))
    }

    pub fn secs(&self) -> f64 {
        self.frames() / self.rate()
    }

    pub fn loop_points(&self) -> Option<(f64, f64)> {
        self.sound.loop_points.map(|(a, b)| (f64::from(a), f64::from(b)))
    }

    /// What undo and redo would do.
    pub fn history(&self) -> [Option<String>; 2] {
        [&self.before, &self.after].map(|l| l.last().map(|(_, what)| what.clone()))
    }
}

/// A part of the sound, in frames.
pub type Part = (f64, f64);

struct Wanted {
    item: Item,
    source: Source,
    title: String,
    file_stem: String,
    play: bool,
}

#[derive(Default, PartialEq)]
struct Sent {
    fx: FxSettings,
    bypass: bool,
    region: Option<Part>,
    looping: Option<Part>,
}

#[derive(Default)]
pub struct Deck {
    pub open: Option<Open>,
    /// Counts sounds and changes, for what is drawn from them.
    pub serial: u64,
    /// The selected part.
    pub part: Option<Part>,
    /// Hear the sound without effects.
    pub bypass: bool,
    /// Another section is on screen: the sound plays to its end and then stops.
    pub away: bool,
    wanted: Option<Wanted>,
    reading: Option<(Wanted, Job<Arc<Sound>>)>,
    applying: Option<Job<(Arc<Sound>, Option<Part>)>>,
    /// Why the sound that was asked for last cannot be opened.
    pub problem: Option<(Item, String)>,
    /// Reading a sound takes a blink, so it does not show in the status bar.
    quiet: Jobs,
    sent: Option<Sent>,
}

impl Deck {
    /// Opens a sound of the game as soon as it is decoded.
    pub fn open_game(&mut self, index: &AudioIndex, names: &Names, i: usize, play: bool) {
        let s = &index.sounds[i];
        let bank = &index.groups[s.group].name;
        self.want(Wanted {
            item: Item::Game(i),
            source: Source::Game { bank: bank.clone(), name: names.sounds[i].key.clone() },
            title: names.sounds[i].title.clone(),
            file_stem: s.info.name.clone(),
            play,
        });
    }

    pub fn open_file(&mut self, path: PathBuf, play: bool) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.want(Wanted { item: Item::File(path.clone()), source: Source::File(path), title: name.clone(), file_stem: name, play });
    }

    fn want(&mut self, w: Wanted) {
        self.problem = None;
        self.wanted = Some(w);
    }

    /// The item that is open or about to be.
    pub fn item(&self) -> Option<&Item> {
        let next = self.wanted.as_ref().or(self.reading.as_ref().map(|r| &r.0)).map(|w| &w.item);
        next.or(self.problem.as_ref().map(|p| &p.0)).or(self.open.as_ref().map(|o| &o.item))
    }

    /// A sound is being read that is not open yet.
    pub fn is_reading(&self) -> bool {
        self.wanted.is_some() || self.reading.is_some()
    }

    pub fn is_applying(&self) -> bool {
        self.applying.is_some()
    }

    /// Takes in what workers have finished and starts what is asked for. Every frame, also while
    /// another section is on screen.
    pub fn work(&mut self, cx: &mut Cx) {
        if let Some((_, job)) = &self.reading
            && let Some(done) = job.poll()
            && let Some((w, _)) = self.reading.take()
        {
            // When the user is two sounds further along, this one is skipped.
            if self.wanted.is_none() {
                match done {
                    Ok(sound) => self.take(w, sound, &cx.audio.player),
                    Err(e) => {
                        self.close(&cx.audio.player);
                        self.problem = Some((w.item, format!("{e:#}")));
                    }
                }
            }
        }
        if self.reading.is_none()
            && let Some(w) = self.wanted.take()
        {
            let want = Want::plain(w.source.clone());
            if let Some(sound) = cx.audio.pool.ready(&want) {
                self.take(w, sound, &cx.audio.player);
            } else {
                let (pool, index) = (Arc::clone(&cx.audio.pool), cx.lib.sounds.clone());
                let job = Job::start(&mut self.quiet, cx.ctx, "Reading a sound", move |p| pool.load(&want, index.as_deref(), p));
                self.reading = Some((w, job));
            }
        }
        if let Some(job) = &self.applying
            && let Some(done) = job.poll()
        {
            self.applying = None;
            match done {
                Ok((sound, part)) => {
                    let what = std::mem::take(&mut cx.prefs.audio.fx).summary();
                    self.put(sound, what.clone(), &cx.audio.player);
                    self.part = part;
                    cx.prefs.audio.preset.clear();
                    cx.notes.info(format!("Applied {what}. The effects are off again, so nothing is heard twice"));
                }
                Err(e) if e.to_string() == "cancelled" => {}
                Err(e) => cx.notes.error(format!("The effects were not applied: {e:#}")),
            }
        }
    }

    fn take(&mut self, w: Wanted, sound: Arc<Sound>, player: &Player) {
        let again = self.open.as_ref().is_some_and(|o| o.item == w.item && Arc::ptr_eq(&o.sound, &sound));
        if !again {
            let source = match &w.source {
                Source::Game { bank, name } => SoundSource::Game { bank: bank.clone(), name: name.clone() },
                Source::File(path) => SoundSource::File(path.clone()),
            };
            player.sound.load(Some(Arc::clone(&sound.pcm)));
            self.open = Some(Open { item: w.item, source, title: w.title, file_stem: w.file_stem, sound, before: Vec::new(), after: Vec::new(), changes: 0 });
            self.part = None;
            self.applying = None;
            self.serial += 1;
            self.sent = None;
        }
        if w.play {
            self.play_start(player);
        }
    }

    fn close(&mut self, player: &Player) {
        if self.open.take().is_some() {
            player.sound.load(None);
            self.part = None;
            self.applying = None;
            self.serial += 1;
            self.sent = None;
        }
    }

    // ---- playing ----

    /// Tells the player what changed: effects, the part to play and where to go round.
    pub fn sync(&mut self, player: &Player, fx: &FxSettings, looping: bool) {
        let Some(o) = &self.open else { return };
        let round = (looping && !self.away).then(|| self.part.or(o.loop_points()).unwrap_or((0.0, o.frames())));
        let now = Sent { fx: *fx, bypass: self.bypass, region: self.part, looping: round };
        let was = self.sent.as_ref();
        if was.is_none_or(|s| s.fx != now.fx) {
            player.sound.set_fx(&now.fx);
        }
        if was.is_none_or(|s| s.bypass != now.bypass) {
            player.sound.set_bypass(now.bypass);
        }
        if was.is_none_or(|s| s.region != now.region) {
            player.sound.set_region(now.region);
        }
        if was.is_none_or(|s| s.looping != now.looping) {
            player.sound.set_loop(now.looping);
        }
        self.sent = Some(now);
    }

    fn play_start(&self, player: &Player) {
        player.sound.seek(self.part.map_or(0.0, |p| p.0));
        player.sound.play();
    }

    /// Plays from the playhead, or pauses.
    pub fn toggle(&self, player: &Player) {
        if self.open.is_none() {
            return;
        }
        if player.sound.is_playing() { player.sound.pause() } else { player.sound.play() }
    }

    /// A sound still being read does not start on its own later.
    pub fn hush(&mut self) {
        for w in self.wanted.iter_mut().chain(self.reading.as_mut().map(|r| &mut r.0)) {
            w.play = false;
        }
    }

    // ---- changing ----

    /// The selected frames, when they make up at least one.
    pub fn part_frames(&self) -> Option<(usize, usize)> {
        let n = self.open.as_ref()?.sound.pcm.frames();
        self.part.map(|(a, b)| (a.max(0.0) as usize, (b as usize).min(n))).filter(|(a, b)| a < b)
    }

    /// Works `fx` into the selected part, or the whole sound.
    pub fn apply(&mut self, cx: &mut Cx) {
        let fx = cx.prefs.audio.fx;
        let Some(o) = self.open.as_ref().filter(|_| !fx.is_clean() && self.applying.is_none()) else { return };
        let (sound, part, tail) = (Arc::clone(&o.sound), self.part_frames(), cx.prefs.audio.export.tail);
        let label = format!("Applying {}", fx.summary());
        let job = Job::start(cx.jobs, cx.ctx, label, move |p| {
            let (pcm, part) = baked(&sound.pcm, &fx, part, tail, p)?;
            // Loop points still mean the same place when nothing moved.
            let loops = sound.loop_points.filter(|_| pcm.frames() == sound.pcm.frames());
            Ok((Arc::new(Sound::new(Arc::new(pcm), loops)), part.map(|(a, b)| (a as f64, b as f64))))
        });
        self.applying = Some(job);
    }

    fn put(&mut self, sound: Arc<Sound>, what: String, player: &Player) {
        let Some(o) = &mut self.open else { return };
        player.sound.replace(Arc::clone(&sound.pcm));
        o.before.push((std::mem::replace(&mut o.sound, sound), what));
        o.after.clear();
        if o.before.len() > STEPS {
            o.before.remove(0);
        }
        o.changes += 1;
        self.serial += 1;
    }

    /// Takes back the last change, or does it again.
    pub fn step(&mut self, redo: bool, player: &Player) {
        let Some(o) = &mut self.open else { return };
        let (from, to) = if redo { (&mut o.after, &mut o.before) } else { (&mut o.before, &mut o.after) };
        let Some((sound, what)) = from.pop() else { return };
        player.sound.replace(Arc::clone(&sound.pcm));
        to.push((std::mem::replace(&mut o.sound, sound), what));
        o.changes = if redo { o.changes + 1 } else { o.changes - 1 };
        self.part = None;
        self.serial += 1;
    }

    /// What is heard now, for the film: the selected part with the effects that are on.
    pub fn pick(&self, fx: &FxSettings, looping: bool) -> Option<SoundPick> {
        let o = self.open.as_ref()?;
        let n = o.sound.pcm.frames();
        let (a, b) = self.part_frames().unwrap_or((0, n));
        let (trim, secs) = span_after(&o.sound.pcm, a, b, fx);
        Some(SoundPick {
            source: o.source.clone(),
            label: o.title.clone(),
            trim: trim as f32,
            secs: secs as f32,
            looping,
            effects: (!fx.is_clean()).then(|| serde_json::to_value(fx).ok()).flatten(),
        })
    }
}

/// `pcm` with effects worked into `part` (or all of it), and where that part ends up. In stereo,
/// since echoes and panning need it.
fn baked(pcm: &Arc<Pcm>, fx: &FxSettings, part: Option<(usize, usize)>, tail: bool, progress: &Progress) -> Result<(Pcm, Option<(usize, usize)>)> {
    let n = pcm.frames();
    let (a, b) = part.unwrap_or((0, n));
    // Inside a sound the ringing out would push the rest along.
    let done = render_with(pcm, fx, Some((a, b)), tail && part.is_none(), progress)?;
    let ch = usize::from(pcm.channels.max(1));
    let mut out = Vec::with_capacity((a + done.frames() + n - b) * 2);
    let stereo = |from: usize, to: usize, out: &mut Vec<f32>| {
        for f in pcm.samples[from * ch..to * ch].chunks_exact(ch) {
            out.extend([f[0], f[usize::from(ch > 1)]]);
        }
    };
    stereo(0, a, &mut out);
    out.extend_from_slice(&done.samples);
    stereo(b, n, &mut out);
    Ok((Pcm::new(pcm.sample_rate, 2, out), part.map(|_| (a, a + done.frames()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_audio::dsp::settings::{Level, Speed};

    #[test]
    fn effects_are_worked_into_the_part_only() {
        let pcm = Arc::new(Pcm::new(8000, 1, (0..8000).map(|i| if i < 4000 { 0.25 } else { 0.5 }).collect()));
        let p = Progress::default();
        let fx = FxSettings { level: Level { on: true, gain_db: 6.0206, ..Level::default() }, ..FxSettings::default() };
        let (out, part) = baked(&pcm, &fx, Some((2000, 4000)), true, &p).unwrap();
        assert_eq!((out.frames(), out.channels, part), (8000, 2, Some((2000, 4000))));
        let at = |f: usize| [out.samples[f * 2], out.samples[f * 2 + 1]];
        assert_eq!((at(1990), at(4010)), ([0.25; 2], [0.5; 2]));
        assert!((at(3000)[0] - 0.5).abs() < 1e-3, "{:?}", at(3000));
        // Twice as fast: the part shrinks and what follows moves up.
        let fx = FxSettings { speed: Speed { on: true, rate: 2.0, reverse: false }, ..FxSettings::default() };
        let (out, part) = baked(&pcm, &fx, Some((2000, 4000)), true, &p).unwrap();
        let (a, b) = part.unwrap();
        assert!(a == 2000 && b.abs_diff(3000) <= 1 && out.frames().abs_diff(7000) <= 1);
        p.request_cancel();
        assert!(baked(&pcm, &fx, None, true, &p).is_err());
    }
}

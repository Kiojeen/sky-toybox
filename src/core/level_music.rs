//! The music of the level on the stage, played the way the game does: it comes in when the level
//! opens, goes round while you stay, and fades out when you leave. See `docs/level-music.md`.
//!
//! The level says which tracks it asks for ([`data::world::sound_names::LevelTrack`]); this
//! picks one, reads it from the sound banks on a worker and hands it to the player's background
//! lane ([`audio::player::BedDeck`]). Anything else that makes sound ducks it.

use super::cx::{Cx, Section};
use super::jobs::Job;
use anyhow::{Context, bail};
use audio::bank::{AudioIndex, Pcm};
use data::world::sound_names::{LevelTrack, TrackKind};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Seconds the old track takes to go out before another comes in.
const SWAP: f64 = 0.6;
/// Seconds after the level is left that the decoded track is kept, so a quick return is instant.
const KEEP: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelMusicPrefs {
    /// Play the level's own music while a level is open.
    pub on: bool,
    /// 0 to 1, under the app's volume.
    pub volume: f32,
}

impl Default for LevelMusicPrefs {
    fn default() -> Self {
        Self { on: true, volume: 0.6 }
    }
}

/// What the panel and the agent may ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    /// The track at this place in [`View::tracks`].
    Pick(usize),
    Play,
    Pause,
}

/// How the music stands, for whoever shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// The option is off, or the app is muted.
    #[default]
    Off,
    /// No level is open, or this section does not play it.
    Idle,
    /// The level asks for no music of its own.
    Silent,
    Loading,
    Playing,
    /// Something else is heard, so it waits quietly.
    Ducked,
    /// The user paused it.
    Paused,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub level: Option<String>,
    pub tracks: Vec<TrackView>,
    /// Which of `tracks` is chosen.
    pub chosen: Option<usize>,
    pub state: State,
    /// Why it failed, when it did.
    pub problem: Option<String>,
    /// Seconds into the track and how long it is, when it is on.
    pub at: Option<(f64, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackView {
    pub label: String,
    pub kind: TrackKind,
    /// The level starts it by itself.
    pub auto: bool,
}

impl View {
    #[cfg(test)]
    pub fn track(&self) -> Option<&TrackView> {
        self.tracks.get(self.chosen?)
    }
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Idle => "No level open",
            Self::Silent => "No theme to play here",
            Self::Loading => "Reading the music",
            Self::Playing => "Playing",
            Self::Ducked => "Waiting while something else plays",
            Self::Paused => "Paused",
            Self::Failed => "Could not be played",
        }
    }
}

/// The meeting place of the controller and everything that shows or steers it. It lives in
/// [`super::Audio`], which every section can reach.
#[derive(Default)]
pub struct Link {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    view: View,
    orders: Vec<Order>,
}

impl Link {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(&self) -> View {
        self.lock().view.clone()
    }

    pub fn order(&self, order: Order) {
        self.lock().orders.push(order);
    }
}

#[derive(Default)]
pub struct LevelMusic {
    level: Option<String>,
    /// The level's tracks are listed for this level, which waits for the game's names.
    listed: bool,
    tracks: Vec<LevelTrack>,
    chosen: Option<usize>,
    paused: bool,
    reading: Option<(String, Job<Arc<Pcm>>)>,
    ready: Option<(String, Arc<Pcm>)>,
    /// What the player's background lane holds.
    on_bed: Option<String>,
    /// When the old track is gone and a new one can come in.
    swap_at: f64,
    /// When the level was left.
    left_at: Option<f64>,
    sent_level: f32,
    sent_duck: bool,
    failed: Option<(String, String)>,
}

/// What the app knows this frame.
pub struct Input {
    pub section: Section,
    /// A deck, a film or a sheet is sounding.
    pub busy: bool,
    /// Something plays music of its own in its place, as a level's cut scene does: the game's
    /// music stops for it, so this fades out until it is over.
    pub quiet: bool,
}

/// Sections that show a level and let the user look around in it.
fn shows_levels(s: Section) -> bool {
    matches!(s, Section::Avatar | Section::World | Section::Animate)
}

impl LevelMusic {
    /// Once a frame.
    pub fn update(&mut self, cx: &mut Cx, input: &Input) {
        let level = cx.session.project.scene().level.as_ref().map(|l| l.id.clone());
        for order in std::mem::take(&mut cx.audio.level_music.lock().orders) {
            self.take(order);
        }
        if self.level != level {
            (self.level, self.listed, self.tracks, self.chosen, self.paused) = (level, false, Vec::new(), None, false);
        }
        if !self.listed
            && let (Some(id), Some(world)) = (&self.level, &cx.lib.world)
        {
            self.tracks = world.sounds.level_music(id);
            self.chosen = self.tracks.iter().position(LevelTrack::is_ambient);
            self.listed = true;
        }
        let prefs = cx.prefs.level_music;
        let heard = prefs.on && cx.prefs.volume > 0.0;
        let here = self.level.is_some() && shows_levels(input.section);
        let track = self.chosen.and_then(|i| self.tracks.get(i)).cloned();
        let play = heard && here && !self.paused && !input.quiet && track.is_some();
        let (audio, now) = (cx.audio, cx.now);
        let bed = &audio.player.bed;
        // A track that failed is tried again when the user picks it once more.
        if self.failed.as_ref().is_some_and(|(p, _)| Some(p) != track.as_ref().map(|t| &t.path)) {
            self.failed = None;
        }
        self.read(cx, track.as_ref(), play);
        match (&track, play) {
            (Some(t), true) => {
                if self.on_bed.as_deref() == Some(&t.path) {
                    if !bed.is_playing() {
                        bed.play(t.fade.max(1.5));
                    }
                } else {
                    if bed.is_playing() {
                        bed.pause(SWAP as f32);
                        self.swap_at = now + SWAP + 0.05;
                    }
                    if now >= self.swap_at
                        && let Some((p, pcm)) = self.ready.as_ref().filter(|(p, _)| *p == t.path)
                    {
                        bed.load(Some(Arc::clone(pcm)));
                        self.sent_level = -1.0;
                        self.on_bed = Some(p.clone());
                        bed.play(t.fade.max(1.5));
                    }
                }
                self.left_at = None;
            }
            _ => {
                if bed.is_playing() {
                    bed.pause(1.0);
                }
                // Let go of the track when the level is left or the option is off, not when the
                // user only paused or looked at another section.
                if (self.level.is_none() || !prefs.on) && self.on_bed.is_some() {
                    let since = *self.left_at.get_or_insert(now);
                    if now - since > KEEP {
                        bed.load(None);
                        (self.on_bed, self.ready, self.left_at) = (None, None, None);
                    }
                }
            }
        }
        let level = track.as_ref().map_or(1.0, |t| t.volume) * prefs.volume;
        if (level - self.sent_level).abs() > 1e-3 {
            bed.set_level(level);
            self.sent_level = level;
        }
        if input.busy != self.sent_duck {
            bed.duck(input.busy);
            self.sent_duck = input.busy;
        }
        let state = self.state(heard, here, input.busy || input.quiet, bed.is_playing());
        let at = self.ready.as_ref().filter(|(r, _)| self.on_bed.as_ref() == Some(r)).map(|(_, pcm)| (bed.position(), pcm.duration_secs()));
        let view = View {
            level: self.level.clone(),
            tracks: self.tracks.iter().map(|t| TrackView { label: t.label.clone(), kind: t.kind, auto: t.auto }).collect(),
            chosen: self.chosen,
            state,
            problem: self.failed.as_ref().map(|(_, e)| e.clone()),
            at: at.filter(|_| state != State::Off),
        };
        let mut link = audio.level_music.lock();
        if link.view != view {
            link.view = view;
        }
        if matches!(state, State::Playing | State::Ducked | State::Loading) {
            // The position moves, so the panel needs a frame now and then.
            cx.ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Pick(i) if i < self.tracks.len() => (self.chosen, self.paused) = (Some(i), false),
            Order::Pick(_) => {}
            Order::Play => self.paused = false,
            Order::Pause => self.paused = true,
        }
    }

    fn state(&self, heard: bool, here: bool, busy: bool, playing: bool) -> State {
        let track = self.chosen.and_then(|i| self.tracks.get(i));
        if !heard {
            State::Off
        } else if !here {
            State::Idle
        } else if !self.listed {
            State::Loading
        } else if track.is_none() {
            State::Silent
        } else if self.failed.is_some() {
            State::Failed
        } else if self.paused {
            State::Paused
        } else if self.on_bed.as_deref() != track.map(|t| t.path.as_str()) {
            State::Loading
        } else if busy {
            State::Ducked
        } else if playing {
            State::Playing
        } else {
            State::Loading
        }
    }

    /// Starts reading the chosen track, and takes the result in.
    fn read(&mut self, cx: &mut Cx, track: Option<&LevelTrack>, play: bool) {
        if let Some(out) = self.reading.as_ref().map(|(p, j)| (p.clone(), j.poll())) {
            match out {
                (path, Some(Ok(pcm))) => {
                    self.reading = None;
                    self.ready = Some((path, pcm));
                }
                (path, Some(Err(e))) => {
                    self.reading = None;
                    self.failed = Some((path, format!("{e:#}")));
                }
                (path, None) if track.is_none_or(|t| t.path != path) => {
                    if let Some((_, j)) = self.reading.take() {
                        j.cancel();
                    }
                }
                _ => {}
            }
        }
        let Some(t) = track.filter(|_| play) else { return };
        if self.reading.is_some() || self.ready.as_ref().is_some_and(|(p, _)| *p == t.path) || self.failed.as_ref().is_some_and(|(p, _)| *p == t.path) {
            return;
        }
        let Some(index) = cx.lib.sounds.clone() else { return };
        let (path, label) = (t.path.clone(), t.label.clone());
        let job = Job::start(cx.jobs, cx.ctx, format!("Reading the music: {label}"), {
            let path = path.clone();
            move |p| decode(&index, &path, p)
        });
        self.reading = Some((path, job));
    }
}

/// The longest sound of the event, decoded.
fn decode(index: &AudioIndex, event: &str, progress: &data::game::Progress) -> anyhow::Result<Arc<Pcm>> {
    let Some(&sound) = index.sounds_of(event).first() else { bail!("the sound banks have no recording for {event}") };
    progress.check_cancelled()?;
    let pcm = index.decode(sound).context("the music cannot be read")?;
    if pcm.frames() < 64 {
        bail!("the recording is empty");
    }
    Ok(Arc::new(pcm))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn music(paths: &[(&str, TrackKind)]) -> LevelMusic {
        let tracks = paths.iter().map(|(p, kind)| LevelTrack { path: p.to_string(), label: p.to_string(), kind: *kind, auto: false, count: 1, volume: 1.0, fade: 1.0 }).collect();
        LevelMusic { level: Some("Hill".into()), listed: true, tracks, chosen: Some(0), ..Default::default() }
    }

    #[test]
    fn orders_pick_pause_and_play() {
        let mut m = music(&[("a", TrackKind::Theme), ("b", TrackKind::Quest)]);
        m.take(Order::Pause);
        assert!(m.paused);
        m.take(Order::Pick(1));
        assert_eq!((m.chosen, m.paused), (Some(1), false), "picking a track plays it");
        m.take(Order::Pick(7));
        assert_eq!(m.chosen, Some(1), "a place that is not in the list is ignored");
    }

    #[test]
    fn says_why_nothing_is_heard() {
        let mut m = music(&[("a", TrackKind::Theme)]);
        assert_eq!(m.state(false, true, false, false), State::Off);
        assert_eq!(m.state(true, false, false, false), State::Idle);
        assert_eq!(m.state(true, true, false, false), State::Loading, "not on the player yet");
        m.on_bed = Some("a".into());
        assert_eq!(m.state(true, true, false, true), State::Playing);
        assert_eq!(m.state(true, true, true, true), State::Ducked);
        m.paused = true;
        assert_eq!(m.state(true, true, false, false), State::Paused);
        m.paused = false;
        m.failed = Some(("a".into(), "no".into()));
        assert_eq!(m.state(true, true, false, false), State::Failed);
        m.failed = None;
        m.chosen = None;
        assert_eq!(m.state(true, true, false, false), State::Silent);
    }

    #[test]
    fn the_preference_is_kept_and_older_files_get_the_default() {
        let p: LevelMusicPrefs = serde_json::from_str("{}").unwrap();
        assert!(p.on && p.volume > 0.0 && p.volume < 1.0);
        let q: LevelMusicPrefs = serde_json::from_str(&serde_json::to_string(&LevelMusicPrefs { on: false, volume: 0.25 }).unwrap()).unwrap();
        assert_eq!((q.on, q.volume), (false, 0.25));
        assert!(!shows_levels(Section::Film) && !shows_levels(Section::Music) && shows_levels(Section::World));
    }

    /// The music of a level is read from the banks and goes round on the player.
    #[test]
    fn a_levels_theme_is_decoded_and_played() {
        let Some(root) = data::testing::game_root("a_levels_theme_is_decoded_and_played") else { return };
        let world = data::world::World::load(&root);
        let tracks = world.sounds.level_music("Prairie_Cave");
        let theme = tracks.iter().find(|t| t.is_ambient()).expect("the cave has a theme");
        let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Default::default()).unwrap();
        let pcm = decode(&index, &theme.path, &Default::default()).unwrap();
        assert!(pcm.duration_secs() > 30.0 && pcm.channels >= 1, "{}", pcm.duration_secs());
        let player = audio::Player::silent();
        player.bed.load(Some(pcm));
        player.bed.set_level(0.5);
        player.bed.play(0.1);
        let start = std::time::Instant::now();
        while player.bed.position() < 0.5 && start.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(player.bed.position() >= 0.5 && player.bed.is_playing());
        assert!(decode(&index, "event:/music/none/such", &Default::default()).is_err());
    }

    /// Counts what the game gives each level, so that a change of the lists shows.
    #[test]
    fn every_levels_theme_has_a_recording() {
        let Some(root) = data::testing::game_root("every_levels_theme_has_a_recording") else { return };
        let world = data::world::World::load(&root);
        let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Default::default()).unwrap();
        let install = data::game::install::GameInstall::open(&root).unwrap();
        let (mut themed, mut recorded, mut lost) = (0, 0, Vec::new());
        for level in &install.levels {
            let tracks = world.sounds.level_music(&level.id);
            let Some(theme) = tracks.iter().find(|t| t.is_ambient()) else { continue };
            themed += 1;
            if index.sounds_of(&theme.path).is_empty() {
                lost.push(format!("{} ({})", level.id, theme.label));
            } else {
                recorded += 1;
            }
        }
        eprintln!("{recorded} of {themed} levels with a theme have a recording; without: {lost:?}");
        assert!(themed >= 80 && recorded == themed, "{lost:?}");
    }

    /// The app as a user has it: open a level, hear its music, switch it off, mute, leave.
    #[test]
    fn the_open_level_plays_its_music_and_obeys_the_options() {
        use super::super::Action;
        let Some(mut w) = crate::dev::Window::open("level music in the app", [1280.0, 800.0]) else { return };
        w.settle();
        let view = |w: &crate::dev::Window| w.app.audio.level_music.view();
        let until = |w: &mut crate::dev::Window, what: &str, f: &dyn Fn(&crate::dev::Window) -> bool| {
            let start = std::time::Instant::now();
            while !f(w) {
                w.frame();
                std::thread::sleep(std::time::Duration::from_millis(5));
                assert!(start.elapsed().as_secs() < 90, "{what}: {:?}", view(w));
            }
        };
        w.app.actions.push(Action::Go(Section::World));
        w.frames(3);
        assert_eq!(view(&w).state, State::Idle, "no level, no music");
        w.app.actions.push(Action::UseLevel("Prairie_Cave".into()));
        until(&mut w, "the theme plays", &|w| view(w).state == State::Playing);
        let v = view(&w);
        assert_eq!(v.track().map(|t| t.label.as_str()), Some("Dayhub"));
        assert!(v.track().is_some_and(|t| t.auto) && w.app.audio.player.bed.is_playing());
        // What the list of levels shows, kept as a picture when asked to (it shows game content).
        w.tab("Levels");
        w.frames(6);
        if std::env::var_os("TOYBOX_SHOT_DIR").is_some() {
            w.shot("level-music");
        }
        let at = w.app.audio.player.bed.position();
        std::thread::sleep(std::time::Duration::from_millis(600));
        w.frames(2);
        assert!(w.app.audio.player.bed.position() > at, "it goes on");

        // Something else plays: the music waits, and comes back.
        w.app.audio.player.sound.load(Some(Arc::new(Pcm::new(48_000, 1, vec![0.1; 48_000 * 3]))));
        w.app.audio.player.sound.play();
        until(&mut w, "it ducks", &|w| view(w).state == State::Ducked);
        w.app.audio.player.sound.stop();
        until(&mut w, "it returns", &|w| view(w).state == State::Playing);

        // The user pauses it, and picks another of the level's tracks.
        w.app.audio.level_music.order(Order::Pause);
        until(&mut w, "it pauses", &|w| view(w).state == State::Paused && !w.app.audio.player.bed.is_playing());
        let other = view(&w).tracks.iter().position(|t| t.label != "Dayhub" && t.kind == TrackKind::Theme).expect("the cave has another theme");
        w.app.audio.level_music.order(Order::Pick(other));
        until(&mut w, "the other plays", &|w| view(w).state == State::Playing && view(w).chosen == Some(other));

        // Off, muted and on again.
        w.app.prefs.level_music.on = false;
        until(&mut w, "it is off", &|w| view(w).state == State::Off && !w.app.audio.player.bed.is_playing());
        w.app.prefs.level_music.on = true;
        w.app.prefs.volume = 0.0;
        until(&mut w, "it is muted", &|w| view(w).state == State::Off);
        w.app.prefs.volume = 0.8;
        until(&mut w, "it plays again", &|w| view(w).state == State::Playing);

        // Another section, and no level.
        w.app.actions.push(Action::Go(Section::Film));
        until(&mut w, "the film has no level music", &|w| view(w).state == State::Idle && !w.app.audio.player.bed.is_playing());
        w.app.actions.push(Action::Go(Section::World));
        until(&mut w, "back in the world", &|w| view(w).state == State::Playing);
        w.app.session.project.scene_mut().level = None;
        until(&mut w, "the level is left", &|w| view(w).state == State::Idle && !w.app.audio.player.bed.is_playing());
    }
}

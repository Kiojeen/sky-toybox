//! Play in the game: the app presses the keys of the pad, in time, so that the user's character
//! plays the sheet. How it works and what it needs is in `docs/autoplay.md`; this is the part that
//! holds the state of the panel and runs the threads of `music::autoplay`.

use super::Room;
use crate::core::{Cx, DIRS};
use egui::{Key, Modifiers};
use music::autoplay::schedule::{SPEED, TAP};
use music::autoplay::{Calibration, Checking, Keymap, Learn, Learning, Part, Plan, Playing, Probe, ScreenWatch, Settings, Sight, State, Why};
use music::{BEAT, Pad, Sheet};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Where the sheet is sent from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum From {
    /// The playhead, or the start when it is at the end.
    #[default]
    Playhead,
    Beginning,
    /// The start of the part to go round in, or the start when there is none.
    Loop,
}

/// Seconds that can be given to bring the game forward.
pub const COUNTS: [u32; 3] = [3, 5, 10];
/// Seconds before each of the two pictures of learning.
pub const LEARN_SECS: u32 = 5;

/// What is remembered of the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamePrefs {
    pub keys: Keymap,
    /// 1 is the sheet's tempo.
    pub speed: f32,
    /// Milliseconds a key is down for a note that is not held.
    pub tap_ms: u32,
    /// Seconds before the first key.
    pub count_in: u32,
    pub from: From,
    /// Stop while the instrument is not on the screen.
    pub watch: bool,
    /// The small window that stays above the game.
    pub window: bool,
}

impl Default for GamePrefs {
    fn default() -> Self {
        Self { keys: Keymap::default(), speed: 1.0, tap_ms: 45, count_in: 5, from: From::Playhead, watch: true, window: false }
    }
}

impl GamePrefs {
    pub fn settle(&mut self) {
        self.keys.settle();
        self.speed = if self.speed.is_finite() { self.speed.clamp(*SPEED.start(), *SPEED.end()) } else { 1.0 };
        self.tap_ms = self.tap_ms.clamp(*TAP.start(), *TAP.end());
        if !COUNTS.contains(&self.count_in) {
            self.count_in = 5;
        }
    }
}

/// How the panel and the small window stand.
pub struct Game {
    /// Which layers are sent, by their place in the sheet.
    pub chosen: Vec<bool>,
    /// The sheet's layers the choice was made for, to see that another sheet was opened.
    sheet_layers: usize,
    pub playing: Option<Playing>,
    pub learning: Option<(Learning, Pad)>,
    pub checking: Option<Checking>,
    /// What was learnt, by the number of keys. Read from the user's folder when first needed.
    pub(super) cals: HashMap<usize, Calibration>,
    pub(super) cals_read: bool,
    pub support: Option<input::Support>,
    /// What the user should read: a refusal, an error, or the result of learning.
    pub said: Option<(bool, String)>,
    /// A key of a pad that waits for the computer key to give it.
    pub rebinding: Option<(Pad, usize)>,
    /// The pad whose keys are shown, until one is chosen.
    pub pad_tab: Option<Pad>,
    /// A window of the small kind has the keyboard.
    pub window_focus: Arc<AtomicBool>,
    /// Where the small window was last, to open it there again.
    pub window_at: Arc<Mutex<Option<egui::Pos2>>>,
    /// How the last run ended.
    pub ended: Option<State>,
    /// What the small window shows of the sheet.
    pub view: Arc<View>,
    /// How the system is reached. The real ones, unless a test puts others.
    pub open_keys: Opener<Box<dyn input::KeySender>>,
    pub open_look: Opener<Box<dyn input::Look>>,
}

pub type Opener<T> = Arc<dyn Fn() -> Result<T, input::Fault> + Send + Sync>;

/// What the small window needs to know about the sheet, which it cannot reach.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub layers: String,
    pub bpm: f32,
    pub bar: u32,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            chosen: Vec::new(),
            sheet_layers: 0,
            playing: None,
            learning: None,
            checking: None,
            cals: HashMap::new(),
            cals_read: false,
            support: None,
            said: None,
            rebinding: None,
            pad_tab: None,
            window_focus: Arc::new(AtomicBool::new(false)),
            window_at: Arc::new(Mutex::new(None)),
            ended: None,
            view: Arc::new(View::default()),
            open_keys: Arc::new(input::keys),
            open_look: Arc::new(input::look),
        }
    }
}

impl Game {
    pub fn running(&self) -> bool {
        self.playing.is_some()
    }

    pub fn busy(&self) -> bool {
        self.learning.is_some() || self.checking.is_some()
    }

    pub fn support(&mut self) -> &input::Support {
        self.support.get_or_insert_with(input::support)
    }

    pub fn calibration(&mut self, pad: Pad) -> Option<&Calibration> {
        if !self.cals_read {
            self.cals_read = true;
            for p in [Pad::Fifteen, Pad::Eight, Pad::Four] {
                if let Some(c) = read_calibration(p) {
                    self.cals.insert(p.keys(), c);
                }
            }
        }
        self.cals.get(&pad.keys())
    }

    pub fn learnt(&mut self, pad: Pad) -> bool {
        self.calibration(pad).is_some()
    }

    pub fn say(&mut self, bad: bool, text: impl Into<String>) {
        self.said = Some((bad, text.into()));
    }

    pub fn stop(&mut self) {
        if let Some(p) = &self.playing {
            p.stop();
        }
    }
}

fn calibration_path(pad: Pad) -> PathBuf {
    DIRS.data_dir().join("autoplay").join(format!("keys-{}.json", pad.keys()))
}

/// What was learnt for a pad before, if it can be read and is whole.
fn read_calibration(pad: Pad) -> Option<Calibration> {
    let path = calibration_path(pad);
    if path.metadata().ok()?.len() > 1 << 20 {
        return None;
    }
    let c: Calibration = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    c.check(pad).ok()?;
    Some(c)
}

fn write_calibration(pad: Pad, c: &Calibration) -> Result<(), String> {
    let path = calibration_path(pad);
    std::fs::create_dir_all(path.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    std::fs::write(path, serde_json::to_string(c).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// A key of the computer as the place it names on the keyboard, if it is one that can be sent.
pub fn to_input(k: Key) -> Option<input::Key> {
    Some(match k {
        Key::OpenBracket => input::Key::LeftBracket,
        Key::CloseBracket => input::Key::RightBracket,
        Key::Semicolon => input::Key::Semicolon,
        Key::Comma => input::Key::Comma,
        Key::Period => input::Key::Period,
        Key::Slash => input::Key::Slash,
        Key::Quote => input::Key::Quote,
        Key::Backslash => input::Key::Backslash,
        Key::Minus => input::Key::Minus,
        Key::Equals => input::Key::Equals,
        Key::Backtick => input::Key::Backtick,
        other => input::Key::from_name(other.name())?,
    })
}

/// A state in words, for the panel and for the small window.
pub fn describe(state: &State) -> String {
    match state {
        State::CountIn { left } => format!("Starting in {}. Click the game window now", left.as_secs() + 1),
        State::Playing => "Playing".into(),
        State::Held { why, started } => match (why, started) {
            (Why::ByHand, _) => "Paused".into(),
            (Why::AppHasFocus, false) => "Waiting: click the game window, which has to have the keyboard".into(),
            (Why::AppHasFocus, true) => "Paused: click the game window, which has to have the keyboard".into(),
            (Why::NotShown, false) => "Waiting for the instrument to be shown".into(),
            (Why::NotShown, true) => "Paused: the instrument is not shown".into(),
            (Why::Covered, false) => "Waiting: something covers the instrument".into(),
            (Why::Covered, true) => "Paused: something covers the instrument".into(),
            (Why::NoPicture(why), _) => format!("Paused: the screen cannot be seen ({why})"),
        },
        State::Done => "Done: the sheet ended".into(),
        State::Stopped => "Stopped".into(),
        State::Failed(why) => format!("Stopped: {why}"),
    }
}

/// "Bar 5, 0:42" for a place in a sheet.
pub fn place(tick: f64, bpm: f32, bar: u32) -> String {
    let secs = (tick / f64::from(BEAT) * 60.0 / f64::from(bpm.max(1.0))).max(0.0);
    let bars = (tick / f64::from(bar.max(1))).max(0.0) as u32 + 1;
    format!("Bar {bars}, {}:{:02}", secs as u32 / 60, secs as u32 % 60)
}

impl Room {
    /// Keeps the choice of layers in step with the sheet.
    pub fn game_sync(&mut self) {
        let n = self.desk.sheet().layers.len();
        if self.game.chosen.len() != n || self.game.sheet_layers != n {
            self.game.chosen = vec![false; n];
            self.game.chosen[self.desk.layer.min(n - 1)] = true;
            self.game.sheet_layers = n;
        }
    }

    pub fn chosen_layers(&self) -> Vec<usize> {
        // A layer may have been removed since the choice was made, before it is brought in step.
        let n = self.desk.sheet().layers.len();
        self.game.chosen.iter().enumerate().filter(|(i, c)| **c && *i < n).map(|(i, _)| i).collect()
    }

    /// The layers to send with their instruments, and the pad they share.
    fn game_parts(&self) -> Result<(Vec<Part>, Pad), String> {
        let layers = self.chosen_layers();
        if layers.is_empty() {
            return Err("Choose at least one layer to send".into());
        }
        if self.stand.all.is_none() {
            return Err("The instruments are still being read".into());
        }
        let sheet = self.desk.sheet();
        let parts: Vec<Part> = layers
            .iter()
            .map(|&layer| {
                let instrument = self.stand.instrument(&sheet.layers[layer].instrument);
                Part { layer, pad: instrument.map_or(Pad::Fifteen, |i| i.pad), sustains: instrument.is_some_and(|i| i.sustain) }
            })
            .collect();
        let pad = parts[0].pad;
        if parts.iter().any(|p| p.pad != pad) {
            return Err("These layers have instruments with different keys, and the game shows one instrument at a time. Choose layers of one kind".into());
        }
        Ok((parts, pad))
    }

    /// For the tests: the parts and pad, or why not.
    #[cfg(test)]
    pub fn game_parts_for_test(&self) -> Result<Pad, String> {
        self.game_parts().map(|p| p.1)
    }

    /// The tick to begin at.
    pub fn game_from(&self, cx: &Cx) -> u32 {
        let sheet = self.desk.sheet();
        let at = match cx.prefs.music.game.from {
            From::Beginning => 0.0,
            From::Playhead => self.stand.position().max(0.0),
            From::Loop => self.stand.round.map_or(0.0, |r| f64::from(r.0)),
        };
        if at >= f64::from(sheet.end()) { 0 } else { at as u32 }
    }

    /// Why it cannot be started, in a sentence; `Ok` with the pad when it can.
    pub fn game_ready(&mut self, cx: &Cx) -> Result<Pad, String> {
        let (_, pad) = self.game_parts()?;
        if let Some(why) = self.game.support().keys.clone() {
            return Err(why);
        }
        if cx.prefs.music.game.watch && self.game.support().screen.is_none() && !self.game.learnt(pad) {
            return Err(format!("Learn the instrument first, so that it can pause when it is not shown, or turn that off. This instrument has {} keys", pad.keys()));
        }
        Ok(pad)
    }

    pub fn game_start(&mut self, cx: &mut Cx) {
        self.game.said = None;
        self.game.ended = None;
        let pad = match self.game_ready(cx) {
            Ok(p) => p,
            Err(why) => return self.game.say(true, why),
        };
        let Ok((parts, _)) = self.game_parts() else { return };
        let prefs = cx.prefs.music.game.clone();
        let schedule = music::autoplay::Schedule::build(self.desk.sheet(), &parts, &prefs.keys, Plan { tap_ms: prefs.tap_ms, speed: prefs.speed, from: self.game_from(cx) });
        if schedule.is_empty() {
            return self.game.say(true, "There are no notes to send from here in the chosen layers");
        }
        let keys = match (self.game.open_keys)() {
            Ok(k) => k,
            Err(f) => return self.game.say(true, f.0),
        };
        let watching = prefs.watch && self.game.support().screen.is_none();
        let watch = if watching { self.game.calibration(pad).cloned().and_then(|c| Probe::new(&c, pad).ok()).and_then(|p| Some(ScreenWatch::new((self.game.open_look)().ok()?, p))) } else { None };
        if watching && watch.is_none() {
            return self.game.say(true, "The screen could not be opened for looking at");
        }
        // One thing at a time is heard, and nothing of the app's own is played meanwhile.
        self.stop(cx);
        let sheet = self.desk.sheet();
        let names: Vec<String> = parts.iter().map(|p| self.layer_name(p.layer)).collect();
        self.game.view = Arc::new(View { layers: names.join(", "), bpm: sheet.bpm, bar: sheet.bar() });
        let set = Settings { count_in: Duration::from_secs(u64::from(prefs.count_in)), ..Settings::default() };
        let play = Playing::start(schedule, keys, watch, set);
        super::remote::publish(Some((play.control(), Arc::clone(&self.game.view))));
        self.game.playing = Some(play);
        // Where the app's own window has the keyboard now, the count in is the time to leave it.
        cx.ctx.request_repaint();
    }

    /// The roll, the score and the pages follow the marker, for the app's own playing and for a run
    /// in the game.
    pub fn moving(&self) -> bool {
        self.stand.is_playing() || self.game.playing.is_some()
    }

    pub fn game_stop(&mut self) {
        self.game.stop();
    }

    pub fn game_learn(&mut self, cx: &mut Cx, pad: Pad) {
        self.game.said = None;
        match (self.game.open_look)() {
            Ok(look) => self.game.learning = Some((Learning::start(look, pad, LEARN_SECS), pad)),
            Err(f) => self.game.say(true, f.0),
        }
        cx.ctx.request_repaint();
    }

    /// Looks once, to see what was learnt at work.
    pub fn game_check(&mut self, cx: &mut Cx, pad: Pad) {
        self.game.said = None;
        let probe = self.game.calibration(pad).cloned().and_then(|c| Probe::new(&c, pad).ok());
        match (probe, (self.game.open_look)()) {
            (Some(p), Ok(look)) => self.game.checking = Some(Checking::start(look, p)),
            (None, _) => self.game.say(true, "Learn the instrument first"),
            (_, Err(f)) => self.game.say(true, f.0),
        }
        cx.ctx.request_repaint();
    }

    /// Once a frame: the keyboard, what finished, and whether the app's windows have the keyboard.
    pub fn game_tick(&mut self, cx: &mut Cx) {
        self.game_sync();
        let ctx = cx.ctx;
        cx.prefs.music.game.settle();
        let Some(play) = &self.game.playing else {
            self.game.window_focus.store(false, Ordering::Relaxed);
            return self.game_learning(cx);
        };
        // Escape stops it, as long as a window of the app has the keyboard.
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            play.stop();
        }
        let focused = ctx.input(|i| i.focused) || self.game.window_focus.load(Ordering::Relaxed);
        play.focus(focused);
        let status = play.status();
        // The marker of the position goes along with what is sent, as it does with the app's own
        // playing. A run that was stopped leaves it where it stopped.
        if status.tick.is_finite() && (status.tick - self.stand.position()).abs() >= 0.5 {
            self.stand.seek(status.tick);
        }
        if status.state.is_over() || play.is_over() {
            self.game.ended = Some(status.state.clone());
            if let State::Failed(why) = &status.state {
                self.game.said = Some((true, why.clone()));
            }
            self.game.playing = None;
            super::remote::publish(None);
        }
        // The state is read often enough to count down and to follow the position.
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    /// Learning, and a single look, as they come to an end.
    fn game_learning(&mut self, cx: &mut Cx) {
        if let Some((l, pad)) = &self.game.learning {
            let pad = *pad;
            match l.state() {
                Learn::Done(c) => {
                    let saved = write_calibration(pad, &c);
                    self.game.cals.insert(pad.keys(), c);
                    self.game.learning = None;
                    match saved {
                        Ok(()) => self.game.say(false, format!("Learnt the {} keys. Use Check now to try it", pad.keys())),
                        Err(e) => self.game.say(true, format!("Learnt the keys, but they could not be kept for next time: {e}")),
                    }
                }
                Learn::Failed(why) => {
                    self.game.learning = None;
                    self.game.say(true, why);
                }
                Learn::Cancelled => self.game.learning = None,
                Learn::Counting { .. } | Learn::Working => cx.ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        if let Some(c) = &self.game.checking {
            match c.result() {
                Some(Ok(sight)) => {
                    self.game.checking = None;
                    let (bad, text) = match sight {
                        Sight::Shown => (false, "The instrument is shown"),
                        Sight::Partly => (true, "Part of the instrument is covered"),
                        Sight::Hidden => (true, "The instrument is not shown"),
                    };
                    self.game.say(bad, text);
                }
                Some(Err(why)) => {
                    self.game.checking = None;
                    self.game.say(true, why);
                }
                None => cx.ctx.request_repaint_after(Duration::from_millis(50)),
            }
        }
    }

    /// Sets the key of a pad that waits for a computer key.
    pub fn game_rebind(&mut self, cx: &mut Cx) {
        let Some((pad, key)) = self.game.rebinding else { return };
        let ctx = cx.ctx;
        let pressed = ctx.input_mut(|i| {
            let hit = i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, .. } => Some(*key),
                _ => None,
            });
            // The key is the user's choice and nothing else acts on it.
            i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            hit
        });
        match pressed {
            Some(Key::Escape) => self.game.rebinding = None,
            Some(k) => match to_input(k) {
                Some(to) => {
                    cx.prefs.music.game.keys.set(pad, key, to);
                    self.game.rebinding = None;
                }
                None => self.game.say(true, "That key cannot be sent. Use a letter, a digit or a sign"),
            },
            None => {}
        }
    }
}

/// Whether a sheet has anything to send in these layers from a tick, to say so before starting.
pub fn notes_from(sheet: &Sheet, layers: &[usize], from: u32) -> usize {
    layers.iter().filter_map(|l| sheet.layers.get(*l)).map(|l| l.notes.iter().filter(|n| n.start >= from).count()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computer_keys_become_places_and_others_do_not() {
        assert_eq!(to_input(Key::Y), Some(input::Key::Y));
        assert_eq!(to_input(Key::Semicolon), Some(input::Key::Semicolon));
        assert_eq!(to_input(Key::Num5), Some(input::Key::Digit5));
        assert_eq!(to_input(Key::Slash), Some(input::Key::Slash));
        assert_eq!(to_input(Key::OpenBracket), Some(input::Key::LeftBracket));
        assert_eq!((to_input(Key::Enter), to_input(Key::F1), to_input(Key::Space), to_input(Key::ArrowUp)), (None, None, None, None));
        // Every key that can be sent can be chosen on the keyboard of the app, too.
        for k in egui::Key::ALL {
            if let Some(i) = to_input(*k) {
                assert!(input::Key::ALL.contains(&i));
            }
        }
    }

    #[test]
    fn places_and_states_are_told_in_words() {
        assert_eq!(place(0.0, 120.0, 3840), "Bar 1, 0:00");
        assert_eq!(place(f64::from(BEAT * 4 * 5 + 10), 120.0, BEAT * 4), "Bar 6, 0:10");
        assert_eq!(describe(&State::Held { why: Why::NotShown, started: true }), "Paused: the instrument is not shown");
        assert_eq!(describe(&State::Held { why: Why::NotShown, started: false }), "Waiting for the instrument to be shown");
        assert!(describe(&State::CountIn { left: Duration::from_millis(2400) }).starts_with("Starting in 3"));
    }

    #[test]
    fn settings_from_a_file_are_brought_into_range() {
        let mut p: GamePrefs = serde_json::from_str(r#"{"speed":99,"tap_ms":1,"count_in":4}"#).unwrap();
        p.settle();
        assert_eq!((p.speed, p.tap_ms, p.count_in), (2.0, 20, 5));
        assert!(p.watch && !p.window, "off by default, and the pause is on once there is anything to pause for");
    }
}

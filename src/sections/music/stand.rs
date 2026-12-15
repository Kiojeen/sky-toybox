//! Everything that sounds: the install's instruments, their recordings as they are needed, and
//! the transport with recording and practice.

use super::desk::Desk;
use crate::core::Cx;
use crate::core::jobs::{self, Job, Jobs};
use music::engine::HANDS;
use music::practice::{Lesson, Struck};
use music::record::{Finish, Take};
use music::sheet::{Grid, Picked, Sheet};
use music::{BEAT, Band, Instrument, Instruments, Loaded, Pad};
use std::collections::HashMap;
use std::sync::Arc;

/// Recordings kept in memory while nothing uses them, in bytes.
const KEEP: usize = 160 << 20;

/// What playing does with the layer that is selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Practice {
    /// It plays like the others.
    #[default]
    Listen,
    /// The user plays it, and the sheet goes on at its speed.
    Follow,
    /// The user plays it, and the sheet waits for every key.
    Wait,
}

#[derive(Default)]
pub enum Mode {
    #[default]
    Still,
    Playing,
    Recording(Take),
    Practising(Lesson),
}

/// What the engine was told last.
#[derive(Clone, Default, PartialEq)]
struct Told {
    sheet: Option<((u64, u64), Option<usize>)>,
    tonic: Option<u8>,
    level: Option<f32>,
    speed: f32,
    round: Option<(u32, u32)>,
    click: bool,
    gate: Option<u32>,
}

/// What the instruments were read from: the list of sounds, and whether the names were there.
type Built = (usize, bool);

#[derive(Default)]
pub struct Stand {
    pub all: Option<Arc<Instruments>>,
    reading: Option<(Built, Job<Instruments>)>,
    built: Option<Built>,
    /// Why there are none.
    pub problem: Option<String>,
    quiet: Jobs,
    kits: HashMap<String, Arc<Loaded>>,
    loading: Option<(String, Job<Arc<Loaded>>)>,
    pub failed: HashMap<String, String>,
    pub band: Option<Band>,
    told: Told,
    pub mode: Mode,
    pub practice: Practice,
    /// Ticks to go round in.
    pub round: Option<(u32, u32)>,
    pub looping: bool,
    /// 1 is the sheet's own tempo.
    pub speed: f32,
    /// Where playing began, to go back to at the end.
    began: f64,
    /// The position a frame ago.
    pub before: f64,
    /// The last practice, shown until the next begins.
    pub last: Option<Lesson>,
}

impl Stand {
    pub fn new() -> Self {
        Self { speed: 1.0, ..Self::default() }
    }

    /// Reads the instruments when the sounds are there, and again when their names are.
    pub fn read(&mut self, cx: &mut Cx) {
        if let Some((built, job)) = &self.reading
            && let Some(done) = job.poll()
        {
            match done {
                Ok(all) => {
                    if self.built.is_some_and(|b| b.0 != built.0) {
                        self.kits.clear();
                    }
                    (self.all, self.problem) = (Some(Arc::new(all)), None);
                }
                Err(e) => self.problem = Some(format!("{e:#}")),
            }
            self.built = Some(*built);
            self.reading = None;
        }
        if let (Some(index), Some(root)) = (&cx.lib.sounds, &cx.lib.root) {
            let now: Built = (Arc::as_ptr(index) as usize, cx.lib.world.is_some());
            if self.reading.is_none() && self.built != Some(now) {
                let (index, root, world) = (Arc::clone(index), root.clone(), cx.lib.world.clone());
                self.reading = Some((now, Job::start(&mut self.quiet, cx.ctx, "Reading the instruments", move |_| Instruments::read(&root, index, world.as_deref()))));
            }
        }
    }

    /// Reads the instruments, and loads what `sheet` needs. Every frame.
    pub fn work(&mut self, cx: &mut Cx, sheet: &Sheet) {
        if self.band.is_none() {
            self.band = Some(Band::new(&cx.audio.player));
            self.told = Told { speed: 1.0, ..Told::default() };
        }
        self.read(cx);
        if let Some((id, job)) = self.loading.take() {
            let mut job = Some(job);
            match jobs::take(&mut job) {
                Some(Ok(kit)) => {
                    self.kits.insert(id, kit);
                }
                Some(Err(e)) => {
                    self.failed.insert(id, format!("{e:#}"));
                }
                None => self.loading = job.map(|j| (id, j)),
            }
        }
        let Some(all) = &self.all else { return };
        let used: Vec<&str> = sheet.layers.iter().map(|l| present(all, &l.instrument)).collect();
        if self.loading.is_none()
            && let Some(id) = used.iter().find(|id| !self.kits.contains_key(**id) && !self.failed.contains_key(**id))
        {
            let (all, id) = (Arc::clone(all), (*id).to_owned());
            let name = all.get(&id).map_or_else(|| id.clone(), |i| i.title.clone());
            let wanted = id.clone();
            self.loading = Some((id, Job::start(&mut self.quiet, cx.ctx, format!("Reading {name}"), move |p| all.load(&wanted, p))));
        }
        let mut bytes: usize = self.kits.values().map(|k| k.bytes()).sum();
        if bytes > KEEP {
            self.kits.retain(|id, k| {
                let keep = bytes <= KEEP || used.contains(&id.as_str());
                if !keep {
                    bytes -= k.bytes();
                }
                keep
            });
        }
    }

    /// Whether an instrument's recordings are still on their way.
    pub fn is_loading(&self, id: &str) -> bool {
        self.all.as_ref().is_some_and(|all| {
            let id = present(all, id);
            !self.kits.contains_key(id) && !self.failed.contains_key(id)
        })
    }

    /// The instrument of a layer, or the one that stands in for it.
    pub fn instrument(&self, id: &str) -> Option<&Instrument> {
        let all = self.all.as_ref()?;
        all.get(present(all, id))
    }

    /// How many keys a layer's instrument has, and how they lie.
    pub fn pad(&self, id: &str) -> Pad {
        self.instrument(id).map_or(Pad::Fifteen, |i| i.pad)
    }

    /// Recordings by what layers call their instruments, for writing a file. `None` while some
    /// are missing.
    pub fn kits(&self, sheet: &Sheet) -> Option<HashMap<String, Arc<Loaded>>> {
        let all = self.all.as_ref()?;
        sheet.layers.iter().map(|l| Some((l.instrument.clone(), Arc::clone(self.kits.get(present(all, &l.instrument))?)))).collect()
    }

    // ---- the transport ----

    pub fn is_playing(&self) -> bool {
        !matches!(self.mode, Mode::Still)
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.mode, Mode::Recording(_))
    }

    /// The lesson that runs.
    pub fn lesson(&self) -> Option<&Lesson> {
        if let Mode::Practising(l) = &self.mode { Some(l) } else { None }
    }

    pub fn position(&self) -> f64 {
        self.band.as_ref().map_or(0.0, Band::position)
    }

    /// The stretch to go round in, when that is on.
    pub fn around(&self, sheet: &Sheet) -> Option<(u32, u32)> {
        self.looping.then(|| self.round.unwrap_or((0, sheet.whole())))
    }

    /// Where to play from: where it stands, or the start when that is the end.
    fn start(&self, sheet: &Sheet) -> f64 {
        let at = self.position().max(0.0);
        match self.around(sheet) {
            Some((a, b)) if at < f64::from(a) || at >= f64::from(b) - 1.0 => f64::from(a),
            None if at >= f64::from(sheet.whole()) - 1.0 => 0.0,
            _ => at,
        }
    }

    pub fn play(&mut self, desk: &Desk, click: bool) {
        let sheet = Arc::clone(desk.sheet());
        let from = self.start(&sheet);
        let mut lead = 0.0;
        self.mode = match self.practice {
            Practice::Listen => Mode::Playing,
            how => {
                let range = self.around(&sheet);
                let mut l = Lesson::new(desk.now(), range, how == Practice::Wait);
                l.begin(from);
                if how == Practice::Follow {
                    // Time to get the hands there.
                    lead = f64::from(sheet.bar());
                }
                self.last = None;
                Mode::Practising(l)
            }
        };
        self.began = from;
        self.before = from;
        // The gate first, or the engine would run past the first chord.
        self.tell(desk, click, false);
        if let Some(b) = &mut self.band {
            b.play(from, lead, false);
        }
    }

    pub fn record(&mut self, desk: &Desk, count_in: u8) {
        let sheet = Arc::clone(desk.sheet());
        let at = self.position().max(0.0);
        let from = self.around(&sheet).filter(|(a, b)| at < f64::from(*a) || at >= f64::from(*b)).map_or(at, |(a, _)| f64::from(a));
        let round = self.around(&sheet).map(|r| f64::from(r.1));
        self.mode = Mode::Recording(Take::new(from, round));
        self.began = from;
        self.before = from;
        if let Some(b) = &mut self.band {
            b.play(from, f64::from(sheet.bar()) * f64::from(count_in), true);
        }
    }

    /// Stops and returns the notes that were recorded, if it was recording.
    pub fn stop(&mut self, desk: &mut Desk, how: Finish) -> Option<Picked> {
        let at = self.position();
        let mode = std::mem::take(&mut self.mode);
        if let Some(b) = &mut self.band {
            let to = if matches!(mode, Mode::Recording(_)) { self.began } else { at };
            b.stop(Some(to.max(0.0)));
        }
        match mode {
            Mode::Recording(take) if !take.is_empty() => {
                let layer = desk.layer;
                Some(desk.edit("recording", |s| take.put(at, s, layer, how)))
            }
            Mode::Practising(l) => {
                self.last = Some(l);
                None
            }
            _ => None,
        }
    }

    /// Back to where playing began.
    pub fn rewind(&mut self) {
        self.seek(self.began);
    }

    pub fn seek(&mut self, to: f64) {
        let to = to.max(0.0);
        self.before = to;
        let playing = self.is_playing();
        if let Mode::Practising(l) = &mut self.mode {
            l.begin(to);
            let gate = l.gate();
            if let Some(b) = &self.band {
                b.set_gate(gate);
            }
            self.told.gate = gate;
        }
        if let Some(b) = &mut self.band {
            if playing { b.play(to, 0.0, false) } else { b.stop(Some(to)) }
        }
    }

    /// Follows the engine: ends what has ended, goes round, and tells the lesson and the take
    /// where the sheet is. Every frame, after [`Self::work`].
    pub fn follow(&mut self, desk: &Desk) {
        let Some(band) = &self.band else { return };
        let at = band.position();
        let second = desk.sheet().ticks(1.0) * f64::from(self.speed);
        let back = at < self.before - f64::from(BEAT) / 2.0;
        match &mut self.mode {
            Mode::Still => {}
            Mode::Recording(take) => take.heard(at),
            Mode::Practising(l) => {
                if back && let Some((a, _)) = self.round.filter(|_| self.looping).or(self.looping.then_some((0, 0))) {
                    l.again(f64::from(a));
                }
                l.heard(at, second);
            }
            Mode::Playing => {}
        }
        self.before = at;
        if self.is_playing() && !self.is_recording() && self.band.as_ref().is_some_and(|b| !b.is_playing()) {
            if let Mode::Practising(l) = std::mem::take(&mut self.mode) {
                self.last = Some(l);
            }
            self.mode = Mode::Still;
            let to = self.began;
            if let Some(b) = &mut self.band {
                b.stop(Some(to));
            }
            self.before = to;
        }
    }

    /// Hands the engine whatever changed since it was last told.
    pub fn tell(&mut self, desk: &Desk, click: bool, replace: bool) {
        let sheet = Arc::clone(desk.sheet());
        let kits: Vec<Option<Arc<Loaded>>> = match &self.all {
            Some(all) => sheet.layers.iter().map(|l| self.kits.get(present(all, &l.instrument)).cloned()).collect(),
            None => Vec::new(),
        };
        let by_hand = match &self.mode {
            Mode::Practising(_) => Some(desk.layer),
            // What will be replaced is not heard while it is played anew.
            Mode::Recording(_) if replace => Some(desk.layer),
            _ => None,
        };
        let round = self.around(&sheet);
        let gate = self.lesson().and_then(Lesson::gate);
        let (speed, practising) = (self.speed, self.lesson().is_some());
        let Some(band) = &mut self.band else { return };
        for (n, k) in kits.iter().enumerate() {
            band.set_kit(n, k.as_ref());
        }
        if let Some(k) = kits.get(desk.layer) {
            band.set_kit(HANDS, k.as_ref());
        }
        let told = &mut self.told;
        if told.sheet != Some((desk.version(), by_hand)) {
            band.set_sheet(&sheet, by_hand);
            told.sheet = Some((desk.version(), by_hand));
        }
        if told.tonic != Some(sheet.tonic) {
            band.set_tonic(sheet.tonic);
            told.tonic = Some(sheet.tonic);
        }
        let level = desk.now().volume;
        if told.level != Some(level) {
            band.set_hands_level(level);
            told.level = Some(level);
        }
        if told.speed != speed {
            band.set_speed(speed);
            told.speed = speed;
        }
        if told.round != round {
            band.set_loop(round);
            told.round = round;
        }
        // The click is for recording and for playing along; the sheet alone keeps its own time.
        let click = click && (matches!(self.mode, Mode::Recording(_)) || practising);
        if told.click != click {
            band.set_click(click);
            told.click = click;
        }
        if told.gate != gate {
            band.set_gate(gate);
            told.gate = gate;
        }
    }

    /// A key that was pressed by hand at a moment of the player's clock. Says whether a lesson
    /// wanted it.
    pub fn pressed(&mut self, desk: &Desk, key: u8, loud: u8, when: u64) -> Option<Struck> {
        let at = self.band.as_ref()?.position_at(when);
        let second = desk.sheet().ticks(1.0) * f64::from(self.speed);
        match &mut self.mode {
            Mode::Recording(take) => {
                take.press(key, loud, at);
                None
            }
            Mode::Practising(l) => Some(l.press(key, at, second)),
            _ => None,
        }
    }

    pub fn released(&mut self, key: u8, when: u64) {
        let Some(at) = self.band.as_ref().map(|b| b.position_at(when)) else { return };
        if let Mode::Recording(take) = &mut self.mode {
            take.release(key, at);
        }
    }
}

/// How the settings say a recording is taken over.
pub fn finish(tidy: Grid, replace: bool, sheet: &Sheet) -> Finish {
    Finish { step: tidy.ticks(sheet.bar()), replace }
}

/// The sound itself, or a piano for one that this install does not have.
fn present<'a>(all: &'a Instruments, id: &'a str) -> &'a str {
    if all.get(id).is_some() { id } else { all.get("Piano").or(all.list.first()).map_or(id, |i| &i.id) }
}

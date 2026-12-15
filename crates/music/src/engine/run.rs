//! The part that runs in the audio callback.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use audio::player::{Live, Mark};

use super::limit::{AHEAD, Limiter};
use super::{HANDS, News, QUEUE, SLOTS, Score};
use crate::instrument::Loaded;
use crate::sheet::{BEAT, FULL, MOST_LAYERS};
use crate::voice::{Cause, Voice};

/// Notes that can sound together.
const VOICES: usize = 128;
/// Seconds in which the sheet fades when it is stopped: quick, but not cut.
const STOP: f64 = 0.06;

pub(super) enum Ask {
    Kit(usize, Option<Arc<Loaded>>),
    Score(Arc<Score>),
    Press { key: u8, loud: u8 },
    Release { key: u8 },
    Pedal(bool),
    Lift,
    Tonic(usize),
    HandsLevel(f32),
    Speed(f64),
    Loop(Option<(f64, f64)>),
    Click(bool),
    Gate(Option<f64>),
    Play { from: f64, lead: f64, on: bool, serial: u32 },
    Stop { at: f64, serial: u32 },
    Hush,
}

/// The metronome: a short tone, higher on the first beat of a bar.
struct Tick {
    /// Frames since it began; beyond its length it is silent.
    age: f32,
    first: bool,
}

impl Tick {
    const SECS: f32 = 0.05;

    fn add(&mut self, out: &mut [[f32; 2]], rate: f32) {
        for f in out {
            let t = self.age / rate;
            if t >= Self::SECS {
                return;
            }
            let hz = if self.first { 1_760.0 } else { 1_175.0 };
            // Starts over a millisecond, so that it is a tone and not a crack.
            let v = (t * hz * TAU).sin() * (-t * 90.0).exp() * (t * 1_000.0).min(1.0) * 0.3;
            f[0] += v;
            f[1] += v;
            self.age += 1.0;
        }
    }

    fn silent(&self, rate: f32) -> bool {
        self.age / rate >= Self::SECS
    }
}

struct Transport {
    playing: bool,
    serial: u32,
    /// The position is `from` and `gone` frames at `pace` ticks each, so that it does not drift.
    from: f64,
    gone: u64,
    pace: f64,
    speed: f64,
    /// Notes before this are not played: what comes before it is the count-in.
    begin: f64,
    /// Go on after the sheet's end.
    on: bool,
    round: Option<(f64, f64)>,
    gate: Option<f64>,
    /// The next hit, and the next beat to click on.
    next: usize,
    beat: i64,
    click: bool,
    /// Where it last jumped to.
    jumped: f64,
}

impl Transport {
    fn at(&self) -> f64 {
        self.from + self.gone as f64 * self.pace
    }

    fn place(&mut self, at: f64) {
        (self.from, self.gone) = (at, 0);
    }
}

pub(super) struct Engine {
    rx: Receiver<Ask>,
    news: Arc<News>,
    rate: f64,
    kits: [Option<Arc<Loaded>>; SLOTS],
    levels: [f32; SLOTS],
    voices: Vec<Voice>,
    score: Option<Arc<Score>>,
    /// Musical key of the hands. The sheet's own is in the score.
    tonic: usize,
    pedal: bool,
    /// Counts strikes, to take an instrument's recordings in turn.
    turn: usize,
    go: Transport,
    tick: Tick,
    limiter: Limiter,
}

impl Engine {
    pub fn new(now: u64) -> (Self, SyncSender<Ask>, Arc<News>) {
        let (tx, rx) = sync_channel(QUEUE);
        let news = Arc::new(News::default());
        news.clock.write(Mark { heard: now, ..Mark::default() });
        let go = Transport {
            playing: false,
            serial: 0,
            from: 0.0,
            gone: 0,
            pace: 0.0,
            speed: 1.0,
            begin: 0.0,
            on: false,
            round: None,
            gate: None,
            next: 0,
            beat: 0,
            click: false,
            jumped: 0.0,
        };
        let engine = Self {
            rx,
            news: Arc::clone(&news),
            rate: 48_000.0,
            kits: std::array::from_fn(|_| None),
            levels: [1.0; SLOTS],
            voices: (0..VOICES).map(|_| Voice::FREE).collect(),
            score: None,
            tonic: 0,
            pedal: false,
            turn: 0,
            go,
            tick: Tick { age: f32::MAX, first: false },
            limiter: Limiter::new(),
        };
        (engine, tx, news)
    }

    fn asks(&mut self) {
        while let Ok(a) = self.rx.try_recv() {
            match a {
                Ask::Kit(slot, kit) => {
                    if let Some(k) = self.kits.get_mut(slot) {
                        *k = kit;
                    }
                }
                Ask::Score(s) => self.take_score(s),
                Ask::Press { key, loud } => self.strike(HANDS, key, loud, None),
                Ask::Release { key } => {
                    let (pedal, rate) = (self.pedal, self.rate);
                    for v in self.by_hand().filter(|v| v.cause.key == key && v.held() && !v.rings()) {
                        if pedal { v.pedalled = true } else { v.release(rate) }
                    }
                }
                Ask::Pedal(down) => {
                    self.pedal = down;
                    let rate = self.rate;
                    if !down {
                        self.by_hand().filter(|v| v.pedalled && v.held()).for_each(|v| v.release(rate));
                    }
                }
                Ask::Lift => {
                    self.pedal = false;
                    let rate = self.rate;
                    self.by_hand().filter(|v| v.held() && !v.rings()).for_each(|v| v.release(rate));
                }
                Ask::Tonic(t) => self.tonic = t,
                Ask::HandsLevel(l) => {
                    self.levels[HANDS] = l;
                    self.trim();
                }
                Ask::Speed(s) => {
                    self.go.speed = s;
                    self.set_pace();
                }
                Ask::Loop(r) => self.go.round = r,
                Ask::Click(on) => self.go.click = on,
                Ask::Gate(g) => self.go.gate = g,
                Ask::Play { from, lead, on, serial } => {
                    self.hush_sheet();
                    self.go.playing = self.score.is_some();
                    (self.go.serial, self.go.on, self.go.begin) = (serial, on, from);
                    self.jump(from - lead);
                    if !self.go.playing {
                        self.news.ended.store(serial, Ordering::Release);
                    }
                }
                Ask::Stop { at, serial } => {
                    self.hush_sheet();
                    (self.go.playing, self.go.serial) = (false, serial);
                    self.jump(at);
                }
                Ask::Hush => {
                    let rate = self.rate;
                    self.voices.iter_mut().for_each(|v| v.hush(rate, STOP));
                }
            }
        }
    }

    fn by_hand(&mut self) -> impl Iterator<Item = &mut Voice> {
        self.voices.iter_mut().filter(|v| !v.free() && v.cause.slot == HANDS)
    }

    fn hush_sheet(&mut self) {
        let rate = self.rate;
        self.voices.iter_mut().filter(|v| v.cause.slot != HANDS).for_each(|v| v.hush(rate, STOP));
    }

    fn take_score(&mut self, s: Arc<Score>) {
        self.levels[..MOST_LAYERS].copy_from_slice(&s.levels);
        self.score = Some(s);
        self.trim();
        self.set_pace();
        self.find_next(self.go.at());
    }

    fn set_pace(&mut self) {
        let at = self.go.at();
        let bpm = self.score.as_ref().map_or(120.0, |s| s.bpm);
        self.go.place(at);
        self.go.pace = bpm / 60.0 * f64::from(BEAT) * self.go.speed / self.rate;
    }

    /// Sets the next hit and beat for a position whose own hits have still to sound.
    fn find_next(&mut self, at: f64) {
        // What was due until now lies at least half a frame back; see `due`.
        let slack = self.go.pace * 0.5;
        let from = at.max(self.go.begin);
        self.go.next = self.score.as_ref().map_or(0, |s| s.hits.partition_point(|h| f64::from(h.tick) < from - slack));
        self.go.beat = ((at - slack) / f64::from(BEAT)).ceil() as i64;
    }

    fn jump(&mut self, to: f64) {
        self.go.place(to);
        self.go.jumped = to;
        self.find_next(to);
    }

    /// Every voice at the level its layer and its age among its key's sounds give it.
    fn trim(&mut self) {
        for v in self.voices.iter_mut().filter(|v| !v.free()) {
            v.settle_level(self.levels[v.cause.slot]);
        }
    }

    fn strike(&mut self, slot: usize, key: u8, loud: u8, ends: Option<f64>) {
        let Some(kit) = self.kits.get(slot).cloned().flatten() else { return };
        let tonic = if slot == HANDS { self.tonic } else { self.score.as_ref().map_or(0, |s| s.tonic) };
        let rate = self.rate;
        for v in self.voices.iter_mut().filter(|v| !v.free() && v.cause.slot == slot && v.cause.key == key) {
            // The key cannot be down twice.
            if v.held() && !v.rings() {
                v.release(rate);
            }
            v.count = v.count.saturating_add(1);
            v.settle_level(self.levels[slot]);
        }
        self.turn = self.turn.wrapping_add(1);
        // How loud a struck key is heard to be goes with about this power.
        let loud = (f32::from(loud.min(FULL)) / f32::from(FULL)).powf(1.6);
        for s in kit.strikes(usize::from(key), tonic) {
            let (sample, gain) = s.takes[self.turn % s.takes.len()];
            let place = self.voices.iter().position(Voice::free).unwrap_or_else(|| {
                let quiet = |a: &(usize, &Voice), b: &(usize, &Voice)| a.1.loudness(rate).total_cmp(&b.1.loudness(rate));
                self.voices.iter().enumerate().min_by(quiet).map_or(0, |(i, _)| i)
            });
            let v = &mut self.voices[place];
            v.start(&kit, sample, s.semitones, gain * loud, rate, Cause { slot, key, ends });
            v.begin_at(self.levels[slot]);
        }
    }

    /// Does what is due at the position and returns the frames until something is again.
    fn due(&mut self) -> usize {
        let Some(score) = self.score.clone() else {
            self.go.playing = false;
            return usize::MAX;
        };
        // Half a frame: what falls between two frames sounds on the nearer one.
        let slack = self.go.pace * 0.5;
        let mut at = self.go.at();
        if let Some((a, b)) = self.go.round
            && at >= b - slack
            && self.go.jumped < b - slack
        {
            let rate = self.rate;
            self.voices.iter_mut().filter(|v| v.cause.ends.is_some() && v.held() && !v.rings()).for_each(|v| v.release(rate));
            at = a + (at - b).max(0.0);
            self.go.begin = self.go.begin.min(a);
            self.jump(at);
        }
        if !self.go.on && at >= score.end - slack {
            self.go.playing = false;
            self.go.place(score.end);
            let rate = self.rate;
            self.voices.iter_mut().filter(|v| v.cause.ends.is_some() && v.held() && !v.rings()).for_each(|v| v.release(rate));
            self.news.ended.store(self.go.serial, Ordering::Release);
            return usize::MAX;
        }
        if self.go.gate.is_some_and(|g| at >= g - slack) {
            // Stands still until the right key is played.
            self.go.place(self.go.gate.unwrap_or(at));
            return usize::MAX;
        }
        let rate = self.rate;
        let mut then = f64::INFINITY;
        for v in self.voices.iter_mut().filter(|v| v.held() && !v.rings()) {
            let Some(e) = v.cause.ends else { continue };
            if at >= e - slack { v.release(rate) } else { then = then.min(e) }
        }
        while let Some(h) = score.hits.get(self.go.next) {
            if f64::from(h.tick) > at + slack {
                then = then.min(f64::from(h.tick));
                break;
            }
            self.go.next += 1;
            if self.levels[usize::from(h.slot)] > 0.0 {
                self.strike(usize::from(h.slot), h.key, h.loud, Some(f64::from(h.end)));
                then = then.min(f64::from(h.end));
            }
        }
        while self.go.beat as f64 * f64::from(BEAT) <= at + slack {
            if self.go.click || at < self.go.begin - slack {
                self.tick = Tick { age: 0.0, first: self.go.beat.rem_euclid(score.beats_per_bar) == 0 };
            }
            self.go.beat += 1;
        }
        then = then.min(self.go.beat as f64 * f64::from(BEAT));
        let ends = [self.go.round.map(|r| r.1).filter(|b| self.go.jumped < *b), self.go.gate, (!self.go.on).then_some(score.end)];
        for e in ends.into_iter().flatten().filter(|e| *e > at) {
            then = then.min(e);
        }
        ((then - at) / self.go.pace).round().max(1.0) as usize
    }

    /// Stands at the gate.
    fn waits(&self) -> bool {
        self.go.playing && self.go.gate.is_some_and(|g| self.go.at() >= g)
    }
}

impl Live for Engine {
    fn set_rate(&mut self, rate: u32) {
        let rate = f64::from(rate.max(1));
        self.voices.iter_mut().for_each(|v| v.change_rate(self.rate / rate));
        self.rate = rate;
        self.set_pace();
    }

    fn settle(&mut self) {
        self.asks();
        self.tell(None);
    }

    fn add(&mut self, out: &mut [[f32; 2]], heard: u64) {
        self.asks();
        self.tell(Some(heard));
        const PIECE: usize = 256;
        let mut piece = [[0.0f32; 2]; PIECE];
        let mut done = 0;
        while done < out.len() {
            let due = if self.go.playing { self.due() } else { usize::MAX };
            let n = due.min(PIECE).min(out.len() - done);
            let buf = &mut piece[..n];
            buf.fill([0.0; 2]);
            for v in self.voices.iter_mut().filter(|v| !v.free()) {
                v.add(buf, self.rate);
            }
            self.tick.add(buf, self.rate as f32);
            self.limiter.run(buf);
            for (o, b) in out[done..].iter_mut().zip(&*buf) {
                o[0] += b[0];
                o[1] += b[1];
            }
            if self.go.playing && !self.waits() {
                self.go.gone += n as u64;
            }
            done += n;
        }
    }

    fn sounding(&self) -> bool {
        self.go.playing || !self.limiter.empty() || !self.tick.silent(self.rate as f32) || self.voices.iter().any(|v| !v.free())
    }
}

impl Engine {
    /// Publishes where the sheet is: the next frame made is heard at `heard`, plus what the
    /// limiter holds back.
    fn tell(&mut self, heard: Option<u64>) {
        let late = (AHEAD as f64 / self.rate * 1e9) as u64;
        let pos = self.go.at();
        let moving = heard.is_some() && self.go.playing && !self.waits();
        let end = self.score.as_ref().map_or(0.0, |s| s.end);
        let mut hi = if self.go.on { f64::INFINITY } else { end };
        for e in [self.go.round.map(|r| r.1).filter(|b| self.go.jumped < *b), self.go.gate].into_iter().flatten() {
            hi = hi.min(e);
        }
        self.news.clock.write(Mark {
            serial: self.go.serial,
            pos,
            heard: heard.unwrap_or(0) + late,
            speed: if moving { self.go.pace * self.rate } else { 0.0 },
            lo: self.go.jumped.min(pos),
            hi: hi.max(pos),
        });
    }
}

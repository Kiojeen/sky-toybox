//! The part that runs in the audio callback: a handful of one-shot voices and a bed of wind.
//! Nothing here allocates, locks or frees.

use super::QUEUE;
use crate::bank::Pcm;
use crate::player::Live;
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

/// Sounds that can play together.
const VOICES: usize = 24;
/// Pieces of recordings that make up the wind at once. Two overlap by half.
const GRAINS: usize = 3;
/// Seconds of one piece of wind.
const GRAIN_SECS: f32 = 1.1;

pub(super) struct Shot {
    pub pcm: Arc<Pcm>,
    pub gain: f32,
    /// Speed of playback: 1 as recorded.
    pub pitch: f32,
    /// -1 left, 1 right.
    pub pan: f32,
}

pub(super) enum Ask {
    Play(Shot),
    Wind { level: f32, bright: f32 },
    /// The loop of a slide, which plays while `level` is above nothing.
    Slide { pcm: Option<Arc<Pcm>>, level: f32, pitch: f32 },
    Hush,
}

#[derive(Default)]
struct Voice {
    pcm: Option<Arc<Pcm>>,
    /// Frame of the recording, and how far it moves each output frame.
    at: f64,
    step: f64,
    left: f32,
    right: f32,
}

#[derive(Default)]
struct Grain {
    pcm: Option<Arc<Pcm>>,
    at: f64,
    step: f64,
    /// Frames played, and how many it lasts, in output frames.
    age: usize,
    len: usize,
}

pub(super) struct Engine {
    rx: Receiver<Ask>,
    spent: SyncSender<Arc<Pcm>>,
    rate: f32,
    voices: [Voice; VOICES],
    winds: Vec<Arc<Pcm>>,
    grains: [Grain; GRAINS],
    /// Output frames until the next piece of wind starts, and which one is next.
    next_grain: usize,
    pick: usize,
    level: f32,
    want_level: f32,
    bright: f32,
    want_bright: f32,
    /// Low-pass memory of the wind, left and right.
    lp: [f32; 2],
    rng: u32,
    /// The slide's loop, where it is in it, and how loud it is and should be.
    slide: Option<Arc<Pcm>>,
    slide_at: f64,
    slide_pitch: f32,
    slide_level: f32,
    slide_want: f32,
}

impl Engine {
    pub fn new(winds: Vec<Arc<Pcm>>) -> (Self, SyncSender<Ask>, Receiver<Arc<Pcm>>) {
        let (tx, rx) = sync_channel(QUEUE);
        let (spent_tx, spent) = sync_channel(QUEUE * 2);
        let engine = Self {
            rx,
            spent: spent_tx,
            rate: 48_000.0,
            voices: Default::default(),
            winds,
            grains: Default::default(),
            next_grain: 0,
            pick: 0,
            level: 0.0,
            want_level: 0.0,
            bright: 0.0,
            want_bright: 0.0,
            lp: [0.0; 2],
            rng: 0x9e37_79b9,
            slide: None,
            slide_at: 0.0,
            slide_pitch: 1.0,
            slide_level: 0.0,
            slide_want: 0.0,
        };
        (engine, tx, spent)
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn asks(&mut self) {
        while let Ok(ask) = self.rx.try_recv() {
            match ask {
                Ask::Play(shot) => self.start(shot),
                Ask::Wind { level, bright } => (self.want_level, self.want_bright) = (level, bright),
                Ask::Slide { pcm, level, pitch } => {
                    let same = match (&pcm, &self.slide) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        (None, None) => true,
                        _ => false,
                    };
                    if !same
                        && let Some(old) = self.slide.take()
                        && let Err(TrySendError::Full(p) | TrySendError::Disconnected(p)) = self.spent.try_send(old)
                    {
                        std::mem::forget(p);
                    }
                    if !same {
                        self.slide = pcm;
                        self.slide_at = 0.0;
                    }
                    self.slide_want = if level.is_finite() { level.clamp(0.0, 1.3) } else { 0.0 };
                    self.slide_pitch = if pitch.is_finite() { pitch.clamp(0.5, 2.0) } else { 1.0 };
                }
                Ask::Hush => {
                    for v in &mut self.voices {
                        Self::finish(&self.spent, v);
                    }
                    self.want_level = 0.0;
                    self.slide_want = 0.0;
                }
            }
        }
    }

    /// Hands a recording back to the app to free.
    fn finish(spent: &SyncSender<Arc<Pcm>>, v: &mut Voice) {
        if let Some(p) = v.pcm.take()
            && let Err(TrySendError::Full(p) | TrySendError::Disconnected(p)) = spent.try_send(p)
        {
            // No room to hand it back: keeping it alive is better than freeing it here.
            std::mem::forget(p);
        }
    }

    fn start(&mut self, shot: Shot) {
        // The quietest voice that is playing gives way when all are taken.
        let slot = self.voices.iter().position(|v| v.pcm.is_none()).unwrap_or_else(|| {
            let mut best = (0, f32::MAX);
            for (i, v) in self.voices.iter().enumerate() {
                let loud = v.left.max(v.right);
                if loud < best.1 {
                    best = (i, loud);
                }
            }
            Self::finish(&self.spent, &mut self.voices[best.0]);
            best.0
        });
        let rate = f64::from(shot.pcm.sample_rate.max(1)) / f64::from(self.rate);
        // A constant-power pan law.
        let angle = (shot.pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
        let v = &mut self.voices[slot];
        *v = Voice { at: 0.0, step: rate * f64::from(shot.pitch.clamp(0.5, 2.0)), left: shot.gain * angle.cos(), right: shot.gain * angle.sin(), pcm: Some(shot.pcm) };
    }

    /// Starts a piece of wind: a stretch of a recording that rises and falls in loudness, so that
    /// the pieces run into each other.
    fn start_grain(&mut self) {
        if self.winds.is_empty() {
            return;
        }
        self.pick = (self.pick + 1 + (self.rand() * 3.0) as usize) % self.winds.len();
        let pcm = Arc::clone(&self.winds[self.pick]);
        let rate = f64::from(pcm.sample_rate.max(1)) / f64::from(self.rate);
        let len = (GRAIN_SECS * self.rate) as usize;
        let room = (pcm.frames() as f64 - len as f64 * rate).max(0.0);
        let at = f64::from(self.rand()) * room;
        let slot = self.grains.iter().position(|g| g.pcm.is_none()).unwrap_or(0);
        if let Some(old) = self.grains[slot].pcm.take() {
            // A piece is replaced only when all are busy, which the timing prevents.
            std::mem::forget(old);
        }
        self.grains[slot] = Grain { pcm: Some(pcm), at, step: rate, age: 0, len };
    }
}

/// A sample at a fractional frame, one channel, by linear interpolation.
#[inline]
fn tap(pcm: &Pcm, at: f64, channel: usize) -> f32 {
    let ch = usize::from(pcm.channels.max(1));
    let i = at as usize;
    let f = (at - i as f64) as f32;
    let get = |frame: usize| pcm.samples.get(frame * ch + channel.min(ch - 1)).copied().unwrap_or(0.0);
    let (a, b) = (get(i), get(i + 1));
    a + (b - a) * f
}

impl Live for Engine {
    fn set_rate(&mut self, rate: u32) {
        self.rate = rate.max(1) as f32;
    }

    fn settle(&mut self) {
        self.asks();
    }

    fn add(&mut self, out: &mut [[f32; 2]], _heard: u64) {
        self.asks();
        let rate = self.rate;
        for frame in out.iter_mut() {
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for v in &mut self.voices {
                let Some(pcm) = &v.pcm else { continue };
                if v.at as usize + 1 >= pcm.frames() {
                    Self::finish(&self.spent, v);
                    continue;
                }
                let a = tap(pcm, v.at, 0);
                let b = if pcm.channels > 1 { tap(pcm, v.at, 1) } else { a };
                l += a * v.left;
                r += b * v.right;
                v.at += v.step;
            }
            // The wind eases toward what is asked, a quarter of a second to follow.
            let k = 1.0 / (0.25 * rate);
            self.level += (self.want_level - self.level) * k;
            self.bright += (self.want_bright - self.bright) * k;
            if self.level > 0.001 || self.grains.iter().any(|g| g.pcm.is_some()) {
                if self.next_grain == 0 && self.want_level > 0.0 {
                    self.start_grain();
                    self.next_grain = (GRAIN_SECS * rate * 0.5) as usize;
                }
                self.next_grain = self.next_grain.saturating_sub(1);
                let (mut wl, mut wr) = (0.0f32, 0.0f32);
                for g in &mut self.grains {
                    let Some(pcm) = &g.pcm else { continue };
                    if g.age >= g.len || g.at as usize + 1 >= pcm.frames() {
                        if let Some(p) = g.pcm.take() {
                            // The kit keeps its recordings alive, so this is never the last handle.
                            drop(p);
                        }
                        continue;
                    }
                    let w = (g.age as f32 / g.len as f32 * PI).sin().powi(2);
                    wl += tap(pcm, g.at, 0) * w;
                    wr += tap(pcm, g.at, 1) * w;
                    g.at += g.step;
                    g.age += 1;
                }
                // Brighter as it gets faster: a one-pole filter that opens up.
                let cut = 0.04 + 0.9 * self.bright * self.bright;
                self.lp[0] += (wl - self.lp[0]) * cut;
                self.lp[1] += (wr - self.lp[1]) * cut;
                let gain = self.level * self.level * 0.55;
                l += self.lp[0] * gain;
                r += self.lp[1] * gain;
            } else {
                self.lp = [0.0; 2];
            }
            // The slide eases in and out over a fifth of a second, and its loop goes round.
            let k = 1.0 / (0.2 * rate);
            self.slide_level += (self.slide_want - self.slide_level) * k;
            if let (Some(pcm), true) = (&self.slide, self.slide_level > 0.002) {
                let frames = pcm.frames() as f64;
                if frames > 2.0 {
                    if self.slide_at + 1.0 >= frames {
                        self.slide_at -= frames - 1.0;
                    }
                    let a = tap(pcm, self.slide_at, 0);
                    let b = if pcm.channels > 1 { tap(pcm, self.slide_at, 1) } else { a };
                    let step = f64::from(pcm.sample_rate.max(1)) / f64::from(rate) * f64::from(self.slide_pitch);
                    let g = self.slide_level.min(1.0) * 0.45;
                    l += a * g;
                    r += b * g;
                    self.slide_at += step;
                }
            }
            // Soft ceiling, so that many steps at once do not clip.
            frame[0] += soft(l);
            frame[1] += soft(r);
        }
    }

    fn sounding(&self) -> bool {
        self.level > 0.001 || self.want_level > 0.0 || self.slide_want > 0.0 || self.slide_level > 0.002 || self.voices.iter().any(|v| v.pcm.is_some()) || self.grains.iter().any(|g| g.pcm.is_some())
    }
}

/// Close to the input while small, and never past 1.
#[inline]
fn soft(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.6 { x } else { x.signum() * (0.6 + (1.0 - 0.6) * ((a - 0.6) / 0.4 * FRAC_PI_2).tanh().min(1.0) * 0.999) }
}

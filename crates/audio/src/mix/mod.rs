//! Mixing a film's sounds: clips on a timeline to 48 kHz stereo.
//!
//! A [`Mix`] is immutable. Any range of it can be asked for, in blocks of any size and in any
//! order, and the samples are always the same, so what plays is what gets exported.
//!
//! * A clip starts on the output frame nearest to its start time.
//! * Other sample rates go through a windowed sinc ([`crate::resample`]); 48 kHz sounds are
//!   copied untouched.
//! * Effects are worked out beforehand ([`processed`]), since echoes depend on what came before.
//! * A look-ahead limiter keeps the sum under full scale and leaves quieter mixes bit for bit.

mod fx;
pub mod limiter;
#[cfg(test)]
mod tests;

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use crate::bank::Pcm;
use crate::downmix::Downmix;
use crate::resample::Kernel;

pub use fx::{Processed, processed, span_after};
use limiter::{CELL, CONTEXT, Limiter};

/// Sample rate of every mix.
pub const RATE: u32 = 48_000;
/// Sounds above this rate are damaged files, not sounds.
pub const MAX_RATE: u32 = 768_000;
/// Most frames worked on at once.
pub const BLOCK: usize = 512;

/// One sound on the timeline. Times are in seconds.
#[derive(Clone, Debug)]
pub struct Clip {
    pub pcm: Arc<Pcm>,
    /// When it starts on the timeline.
    pub start: f64,
    /// How much of the sound's beginning is skipped.
    pub trim: f64,
    /// How long it stays on the timeline. A sound that is shorter ends in silence.
    pub secs: f64,
    pub gain: f32,
    /// Equal-power fades, inside `secs`.
    pub fade_in: f64,
    pub fade_out: f64,
    /// Start again when the sound runs out.
    pub looping: bool,
    /// Source frames to go round when looping; the whole sound when `None`.
    pub loop_points: Option<(u32, u32)>,
    /// Stretches of the film where the clip is turned down.
    pub dips: Vec<Dip>,
}

/// A stretch of the film where a clip gives way to another sound: it eases down before `from`,
/// stays down until `to` and eases back up over `release`. Times are film seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dip {
    pub from: f64,
    pub to: f64,
    /// Loudness inside, as a share of the clip's own (0 to 1).
    pub gain: f32,
    pub attack: f64,
    pub release: f64,
}

impl Dip {
    /// How much of its loudness a clip keeps `t` seconds into the film.
    pub fn at(&self, t: f64) -> f32 {
        let down = if t < self.from {
            if self.attack > 0.0 { ((t - (self.from - self.attack)) / self.attack).clamp(0.0, 1.0) } else { 0.0 }
        } else if t <= self.to {
            1.0
        } else if self.release > 0.0 {
            1.0 - ((t - self.to) / self.release).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let eased = (down * down * (3.0 - 2.0 * down)) as f32;
        1.0 - (1.0 - self.gain.clamp(0.0, 1.0)) * eased
    }
}

impl Clip {
    /// The whole of `pcm`, once, starting at `start`.
    pub fn new(pcm: Arc<Pcm>, start: f64) -> Self {
        let secs = pcm.duration_secs();
        Self { pcm, start, trim: 0.0, secs, gain: 1.0, fade_in: 0.0, fade_out: 0.0, looping: false, loop_points: None, dips: Vec::new() }
    }
}

/// A clip in whole frames, ready to read.
struct Placed {
    pcm: Arc<Pcm>,
    down: Downmix,
    /// First output frame, and how many.
    start: i64,
    frames: i64,
    /// First source frame.
    trim: i64,
    looped: Option<(i64, i64)>,
    gain: f64,
    /// Output frames.
    fade_in: f64,
    fade_out: f64,
    /// `None` for sounds that are already at [`RATE`].
    kernel: Option<Arc<Kernel>>,
    /// In film seconds, as given.
    dips: Vec<Dip>,
}

/// Seconds to frames, safe for any number in a file.
fn frames(secs: f64) -> i64 {
    // A day; longer times only come from damaged files.
    (if secs.is_finite() { secs } else { 0.0 }.clamp(-86_400.0, 86_400.0) * f64::from(RATE)).round() as i64
}

impl Placed {
    fn new(c: Clip) -> Option<Self> {
        let have = c.pcm.frames() as i64;
        let sr = c.pcm.sample_rate;
        let len = frames(c.secs);
        if have == 0 || !(1..=MAX_RATE).contains(&sr) || len <= 0 || !c.gain.is_finite() || c.gain <= 0.0 {
            return None;
        }
        let trim = (c.trim.clamp(0.0, 86_400.0) * f64::from(sr)).round() as i64;
        let looped = c.looping.then(|| match c.loop_points {
            Some((a, b)) if a < b && i64::from(a) < have => (i64::from(a), i64::from(b).min(have)),
            _ => (0, have),
        });
        Some(Self {
            down: Downmix::new(c.pcm.channels),
            start: frames(c.start),
            frames: len,
            trim,
            looped,
            gain: f64::from(c.gain),
            fade_in: frames(c.fade_in).max(0) as f64,
            fade_out: frames(c.fade_out).max(0) as f64,
            kernel: (sr != RATE).then(|| Kernel::get(sr, RATE)),
            dips: c.dips.into_iter().filter(|d| d.from.is_finite() && d.to.is_finite() && d.attack.is_finite() && d.release.is_finite()).collect(),
            pcm: c.pcm,
        })
    }

    /// Source frame `j`, counted on through every repeat.
    #[inline]
    fn source(&self, j: i64) -> [f32; 2] {
        let j = match self.looped {
            Some((a, b)) if j >= b => a + (j - a) % (b - a),
            _ => j,
        };
        if j < 0 { [0.0; 2] } else { self.down.frame(&self.pcm.samples, j as usize) }
    }

    /// Loudness `k` frames into the clip, with the film model's equal-power fades.
    #[inline]
    fn gain_at(&self, k: i64) -> f32 {
        let k = k as f64;
        let up = if self.fade_in > 0.0 { (k / self.fade_in).min(1.0) } else { 1.0 };
        let down = if self.fade_out > 0.0 { ((self.frames as f64 - k) / self.fade_out).min(1.0) } else { 1.0 };
        let fade = up.min(down);
        let gain = (if fade >= 1.0 { self.gain } else { self.gain * (fade * FRAC_PI_2).sin() }) as f32;
        if self.dips.is_empty() {
            return gain;
        }
        let t = (self.start as f64 + k) / f64::from(RATE);
        gain * self.dips.iter().map(|d| d.at(t)).fold(1.0, f32::min)
    }

    /// Adds the clip's part of `start..start + out.len()`. `scratch` has room for the source
    /// frames of one block.
    fn add(&self, start: i64, out: &mut [[f32; 2]], scratch: &mut Vec<[f32; 2]>) {
        let from = self.start.max(start);
        let to = (self.start + self.frames).min(start + out.len() as i64);
        if from >= to {
            return;
        }
        let out = &mut out[(from - start) as usize..(to - start) as usize];
        let first = from - self.start;
        let Some(kernel) = &self.kernel else {
            for (n, o) in out.iter_mut().enumerate() {
                let k = first + n as i64;
                let (s, g) = (self.source(self.trim + k), self.gain_at(k));
                o[0] += s[0] * g;
                o[1] += s[1] * g;
            }
            return;
        };
        // Frame `k` sits at `trim + k * rate / RATE`, kept as a fraction of whole numbers so no
        // error builds up.
        let (rate, half) = (i64::from(self.pcm.sample_rate), kernel.half() as i64);
        let place = |k: i64| (self.trim + k * rate / i64::from(RATE), (k * rate % i64::from(RATE)) as f64 / f64::from(RATE));
        // Pieces whose source frames fit the scratch space.
        let piece = ((scratch.capacity() as i64 - 2 * half - 2) * i64::from(RATE) / rate).clamp(1, BLOCK as i64) as usize;
        for (n, part) in out.chunks_mut(piece).enumerate() {
            let k0 = first + (n * piece) as i64;
            let lo = place(k0).0 + 1 - half;
            let hi = place(k0 + part.len() as i64 - 1).0 + half;
            scratch.clear();
            scratch.extend((lo..=hi).map(|j| self.source(j)));
            for (m, o) in part.iter_mut().enumerate() {
                let k = k0 + m as i64;
                let (i, f) = place(k);
                let at = (i + 1 - half - lo) as usize;
                let (s, g) = (kernel.read(f, &scratch[at..at + 2 * half as usize]), self.gain_at(k));
                o[0] += s[0] * g;
                o[1] += s[1] * g;
            }
        }
    }
}

/// Everything that sounds in a film.
#[derive(Default)]
pub struct Mix {
    clips: Vec<Placed>,
    end: i64,
}

impl Mix {
    /// Clips that cannot sound (empty, silent or without length) are left out.
    pub fn new(clips: impl IntoIterator<Item = Clip>) -> Self {
        let clips: Vec<Placed> = clips.into_iter().filter_map(Placed::new).collect();
        Self {
            end: clips.iter().map(|c| c.start + c.frames).max().unwrap_or(0).max(0),
            clips,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    /// When the last clip ends, in seconds.
    pub fn secs(&self) -> f64 {
        self.end as f64 / f64::from(RATE)
    }

    /// The sum of the clips before the limiter, replacing `out`.
    fn sum(&self, start: i64, out: &mut [[f32; 2]], scratch: &mut Vec<[f32; 2]>) {
        out.fill([0.0; 2]);
        for c in &self.clips {
            c.add(start, out, scratch);
        }
    }

    /// Stereo frames `start..start + out.len()` of the film, counted at [`RATE`] from time 0.
    /// For reading one block after another a [`Reader`] is quicker and gives the same.
    pub fn render(&self, start: i64, out: &mut [[f32; 2]]) {
        Reader::new().read(self, start, out);
    }

    /// Interleaved stereo for `from..to` seconds, as an encoder wants it.
    pub fn render_secs(&self, from: f64, to: f64) -> Vec<f32> {
        let (a, b) = (frames(from), frames(to));
        let mut out = vec![[0.0; 2]; (b - a).max(0) as usize];
        self.render(a, &mut out);
        out.into_flattened()
    }
}

/// Blocks plus the limiter's context, in frames.
const RAW: usize = BLOCK + (2 * CONTEXT as usize + 3) * CELL as usize;
/// Room for resampling: a block at the highest ratio and the longest kernel.
const SCRATCH: usize = BLOCK * 2 + 1024;

/// Reads a mix block after block, keeping what the limiter needs of the last one. Allocates
/// only when made, so it can live in the audio callback.
pub struct Reader {
    raw: Vec<[f32; 2]>,
    /// The frames `raw` holds.
    held: std::ops::Range<i64>,
    scratch: Vec<[f32; 2]>,
    limiter: Limiter,
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    pub fn new() -> Self {
        Self {
            raw: vec![[0.0; 2]; RAW],
            held: 0..0,
            scratch: Vec::with_capacity(SCRATCH),
            limiter: Limiter::new(RAW / CELL as usize),
        }
    }

    /// Forgets what is kept. Needed before reading from another mix.
    pub fn reset(&mut self) {
        self.held = 0..0;
    }

    pub fn read(&mut self, mix: &Mix, start: i64, out: &mut [[f32; 2]]) {
        for (n, part) in out.chunks_mut(BLOCK).enumerate() {
            self.block(mix, start + (n * BLOCK) as i64, part);
        }
    }

    fn block(&mut self, mix: &Mix, start: i64, out: &mut [[f32; 2]]) {
        let first = start.div_euclid(CELL);
        let last = (start + out.len() as i64 - 1).div_euclid(CELL);
        let need = (first - CONTEXT) * CELL..(last + 2 + CONTEXT) * CELL;
        let len = (need.end - need.start) as usize;
        // Keep the overlap when reading on; anything else starts over.
        let keep = if self.held.start <= need.start && need.start < self.held.end && self.held.end <= need.end {
            let (a, b) = ((need.start - self.held.start) as usize, (self.held.end - self.held.start) as usize);
            self.raw.copy_within(a..b, 0);
            b - a
        } else {
            0
        };
        let new = need.start + keep as i64;
        // Clips sum in pieces of one block, the most the scratch space is made for.
        for (n, part) in self.raw[keep..len].chunks_mut(BLOCK).enumerate() {
            mix.sum(new + (n * BLOCK) as i64, part, &mut self.scratch);
        }
        self.held = need;
        self.limiter.run(&self.raw[..len], (start - first * CELL) as usize, out);
    }
}

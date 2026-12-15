//! Playback engine shared by the audio thread and offline rendering: reads the
//! source at any speed or direction (cubic interpolation, which also converts
//! the sample rate), applies level/fades, runs the effects chain and lets
//! echoes and reverb ring out after the end.

use std::sync::Arc;

use anyhow::Result;
use sky_data::game::Progress;

use crate::bank::Pcm;
use crate::downmix::Downmix;

use super::chain::Chain;
use super::filters::db_to_gain;
use super::settings::FxSettings;

/// Longest effect tail after the source ends, seconds.
pub const MAX_TAIL_S: f32 = 6.0;
/// Frames processed per chain call.
pub const BLOCK: usize = 512;

pub struct Engine {
    sr: f32,
    chain: Chain,
    settings: FxSettings,
    bypass: bool,
    source: Option<Arc<Pcm>>,
    down: Downmix,
    peak: f32,
    pos: f64,
    playing: bool,
    /// Play only these source frames (a selection).
    region: Option<(f64, f64)>,
    /// Loop these source frames.
    looping: Option<(f64, f64)>,
    /// Frames of tail left once the source has ended (`None` while reading it).
    tail_left: Option<usize>,
    quiet_blocks: u32,
}

impl Engine {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sr: sample_rate.max(1000.0),
            chain: Chain::new(sample_rate),
            settings: FxSettings::default(),
            bypass: false,
            source: None,
            down: Downmix::new(2),
            peak: 1.0,
            pos: 0.0,
            playing: false,
            region: None,
            looping: None,
            tail_left: None,
            quiet_blocks: 0,
        }
    }

    /// Moves to another output rate, keeping everything but the echoes. Allocates.
    pub fn set_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(1000.0);
        if sr != self.sr {
            self.sr = sr;
            self.chain = Chain::new(sr);
            self.chain.set(&self.settings);
        }
    }

    /// Swaps the source; returns the previous one (drop it off the audio thread).
    pub fn set_source(&mut self, pcm: Option<Arc<Pcm>>, peak: f32) -> Option<Arc<Pcm>> {
        self.playing = false;
        self.pos = 0.0;
        self.region = None;
        self.looping = None;
        self.tail_left = None;
        self.peak = peak.max(1e-6);
        self.chain.reset();
        self.down = Downmix::new(pcm.as_ref().map_or(2, |p| p.channels));
        std::mem::replace(&mut self.source, pcm)
    }

    /// Replaces the source keeping the position (an edit of the same sound).
    pub fn replace_source(&mut self, pcm: Arc<Pcm>, peak: f32) -> Option<Arc<Pcm>> {
        self.peak = peak.max(1e-6);
        let frames = pcm.frames() as f64;
        self.pos = self.pos.min(frames);
        self.down = Downmix::new(pcm.channels);
        self.source.replace(pcm)
    }

    pub fn set_settings(&mut self, s: &FxSettings) {
        self.settings = *s;
        self.chain.set(s);
    }

    pub fn set_bypass(&mut self, bypass: bool) {
        if bypass != self.bypass {
            self.chain.reset();
        }
        self.bypass = bypass;
    }

    pub fn set_region(&mut self, region: Option<(f64, f64)>) {
        self.region = region.filter(|(a, b)| b > a);
    }

    pub fn set_loop(&mut self, looping: Option<(f64, f64)>) {
        self.looping = looping.filter(|(a, b)| b - a >= 1.0);
    }

    pub fn position(&self) -> f64 {
        self.pos
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Source frames per second the position moves at, negative when reversed, and 0 when it
    /// stands still.
    pub fn velocity(&self) -> f64 {
        let Some(src) = self.source.as_ref().filter(|_| self.playing && self.tail_left.is_none()) else { return 0.0 };
        let rate = if self.bypass { 1.0 } else { f64::from(self.settings.rate()) };
        f64::from(src.sample_rate) * if self.reversed() { -rate } else { rate }
    }

    /// The source frames the position stays between as long as nothing is changed.
    pub fn span(&self) -> (f64, f64) {
        let (start, end) = self.bounds();
        match self.looping {
            Some((a, b)) if self.reversed() => (a, if self.pos > b { end } else { b }),
            Some((a, b)) => (if self.pos < a { start } else { a }, b),
            None => (start, end),
        }
    }

    fn frames(&self) -> f64 {
        self.source.as_ref().map_or(0.0, |s| s.frames() as f64)
    }

    fn bounds(&self) -> (f64, f64) {
        let n = self.frames();
        match self.region {
            Some((a, b)) => (a.clamp(0.0, n), b.clamp(0.0, n)),
            None => (0.0, n),
        }
    }

    fn reversed(&self) -> bool {
        !self.bypass && self.settings.reversed()
    }

    pub fn play(&mut self) {
        if self.source.is_none() {
            return;
        }
        let (start, end) = self.bounds();
        let rev = self.reversed();
        // From the top when at (or past) the end, or outside the region.
        if (!rev && (self.pos >= end - 1.0 || self.pos < start)) || (rev && (self.pos <= start || self.pos > end)) {
            self.pos = if rev { end - 1.0 } else { start };
        }
        if self.tail_left.is_some() {
            self.tail_left = None;
        }
        self.playing = true;
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.tail_left = None;
        self.pos = if self.reversed() { self.bounds().1 - 1.0 } else { self.bounds().0 };
        self.chain.reset();
    }

    pub fn seek(&mut self, frame: f64) {
        self.pos = frame.clamp(0.0, self.frames());
        self.tail_left = None;
    }

    /// Cubic (Catmull-Rom) read of frame position `p`.
    #[inline]
    fn read(src: &Pcm, down: Downmix, p: f64) -> [f32; 2] {
        let n = src.frames();
        if n == 0 {
            return [0.0; 2];
        }
        let i = p.floor();
        let t = (p - i) as f32;
        let i = i as i64;
        let at = |k: i64| down.frame(&src.samples, k.clamp(0, n as i64 - 1) as usize);
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let mut out = [0.0; 2];
        for k in 0..2 {
            let (p0, p1, p2, p3) = (a[k], b[k], c[k], d[k]);
            out[k] = p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
        }
        out
    }

    /// Fills `out` with the next frames; silence when stopped. Returns the
    /// index in `out` where the source ended, if it did during this call.
    pub fn render(&mut self, out: &mut [[f32; 2]]) -> Option<usize> {
        let mut ended = None;
        for (n, block) in out.chunks_mut(BLOCK).enumerate() {
            if let Some(at) = self.render_block(block) {
                ended = Some(n * BLOCK + at);
            }
        }
        ended
    }

    /// True when effects that ring on after the input stops are active.
    fn rings(&self) -> bool {
        let s = &self.settings;
        !self.bypass && (s.delay.on || s.reverb.on || s.chorus.on || s.pitch.on)
    }

    fn render_block(&mut self, out: &mut [[f32; 2]]) -> Option<usize> {
        let Some(src) = self.source.clone().filter(|_| self.playing) else {
            out.iter_mut().for_each(|f| *f = [0.0; 2]);
            return None;
        };
        let fx = !self.bypass;
        let s = self.settings;
        if let Some(left) = self.tail_left {
            // Source done: feed silence while the effects ring out.
            out.iter_mut().for_each(|f| *f = [0.0; 2]);
            self.chain.process(out);
            let peak = out.iter().fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
            self.quiet_blocks = if peak < 1e-4 { self.quiet_blocks + 1 } else { 0 };
            let left = left.saturating_sub(out.len());
            self.tail_left = Some(left);
            if left == 0 || self.quiet_blocks >= 4 {
                self.finish();
            }
            return None;
        }
        let src_sr = src.sample_rate.max(1) as f64;
        let rate = if fx { f64::from(s.rate()) } else { 1.0 };
        let rev = self.reversed();
        let step = src_sr / f64::from(self.sr) * rate * if rev { -1.0 } else { 1.0 };
        let (start, end) = self.bounds();
        let level = fx && s.level.on;
        let norm = if level && s.level.normalize { db_to_gain(-1.0) / self.peak } else { 1.0 };
        let fade_in = if level { f64::from(s.level.fade_in_s.max(0.0)) * src_sr } else { 0.0 };
        let fade_out = if level { f64::from(s.level.fade_out_s.max(0.0)) * src_sr } else { 0.0 };
        let looping = self.looping.map(|(a, b)| (a.max(0.0), b.min(self.frames()))).filter(|(a, b)| b - a >= 1.0);

        let mut ended_at = None;
        for (i, f) in out.iter_mut().enumerate() {
            if ended_at.is_some() {
                *f = [0.0; 2];
                continue;
            }
            if let Some((a, b)) = looping {
                if !rev && self.pos >= b {
                    self.pos = a + (self.pos - b) % (b - a);
                } else if rev && self.pos < a {
                    self.pos = b - (a - self.pos) % (b - a);
                }
            } else if (!rev && self.pos >= end) || (rev && self.pos < start) {
                ended_at = Some(i);
                *f = [0.0; 2];
                continue;
            }
            let mut v = Self::read(&src, self.down, self.pos);
            let mut g = norm;
            if fade_in > 0.0 || fade_out > 0.0 {
                let (from_start, to_end) = if rev { (end - self.pos, self.pos - start) } else { (self.pos - start, end - self.pos) };
                if fade_in > 0.0 && from_start < fade_in {
                    g *= (from_start / fade_in).clamp(0.0, 1.0) as f32;
                }
                if fade_out > 0.0 && to_end < fade_out {
                    g *= (to_end / fade_out).clamp(0.0, 1.0) as f32;
                }
            }
            v[0] *= g;
            v[1] *= g;
            *f = v;
            self.pos += step;
        }
        if fx {
            self.chain.process(out);
        }
        if let Some(at) = ended_at {
            if self.rings() {
                self.tail_left = Some((MAX_TAIL_S * self.sr) as usize);
                self.quiet_blocks = 0;
            } else {
                out[at..].iter_mut().for_each(|f| *f = [0.0; 2]);
                self.finish();
            }
        }
        ended_at
    }

    /// Stops at the end; the next play starts from the top.
    fn finish(&mut self) {
        self.playing = false;
        self.tail_left = None;
        let (start, end) = self.bounds();
        self.pos = if self.reversed() { start } else { end };
    }
}

/// Renders `pcm` (or frames `region` of it) through the effects at the source's
/// sample rate, like playback would. `tail` lets echoes and reverb ring out.
pub fn render_offline(pcm: &Arc<Pcm>, settings: &FxSettings, region: Option<(usize, usize)>, tail: bool) -> Pcm {
    // Only a cancelled `Progress` makes this fail.
    render_with(pcm, settings, region, tail, &Progress::default()).unwrap_or_default()
}

/// [`render_offline`] that can be cancelled.
pub fn render_with(pcm: &Arc<Pcm>, settings: &FxSettings, region: Option<(usize, usize)>, tail: bool, progress: &Progress) -> Result<Pcm> {
    let sr = pcm.sample_rate.max(1);
    let mut e = Engine::new(sr as f32);
    e.set_source(Some(Arc::clone(pcm)), pcm.peak());
    e.set_settings(settings);
    e.set_region(region.map(|(a, b)| (a as f64, b as f64)));
    e.play();
    let len = region.map_or(pcm.frames(), |(a, b)| b.min(pcm.frames()).saturating_sub(a)) as f64;
    let expected = (len / f64::from(settings.rate())) as usize;
    let cap = expected + 1024 + (MAX_TAIL_S as usize + 1) * sr as usize;
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(expected + 1024);
    let mut block = vec![[0.0f32; 2]; 4096];
    while e.is_playing() && out.len() < cap {
        progress.check_cancelled()?;
        let ended = e.render(&mut block);
        match ended {
            Some(at) if !tail => {
                out.extend_from_slice(&block[..at]);
                break;
            }
            _ => out.extend_from_slice(&block),
        }
    }
    // The tail ends in silence; drop it.
    while out.len() > expected && out.last().is_some_and(|f| f[0].abs() < 1e-5 && f[1].abs() < 1e-5) {
        out.pop();
    }
    Ok(Pcm::new(sr, 2, out.into_flattened()))
}

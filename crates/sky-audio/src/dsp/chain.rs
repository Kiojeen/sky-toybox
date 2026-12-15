//! The effects chain: every effect's state, allocated once for a sample rate,
//! so [`Chain::set`] and [`Chain::process`] never allocate (safe on the audio thread).

use std::f32::consts::{PI, TAU};

use super::filters::{Biquad, Coefs, OnePole, Shape, db_to_gain};
use super::pitch::PitchShifter;
use super::reverb::Freeverb;
use super::settings::{DistMode, FilterKind, FxSettings};

/// Longest echo, seconds.
pub const MAX_DELAY_S: f32 = 2.0;
/// Longest chorus/flanger delay (base + depth), seconds.
const MAX_CHORUS_S: f32 = 0.06;

/// A stereo delay line with fractional reads.
struct DelayLine {
    buf: Vec<[f32; 2]>,
    pos: usize,
}

impl DelayLine {
    fn new(len: usize) -> Self {
        Self { buf: vec![[0.0; 2]; len.max(4)], pos: 0 }
    }

    #[inline]
    fn push(&mut self, f: [f32; 2]) {
        self.buf[self.pos] = f;
        self.pos = (self.pos + 1) % self.buf.len();
    }

    /// Sample `delay` frames before the last pushed one (channel `ch`).
    #[inline]
    fn read(&self, ch: usize, delay: f32) -> f32 {
        let n = self.buf.len() as f32;
        let delay = delay.clamp(1.0, n - 2.0);
        let pos = self.pos as f32 - 1.0 - delay;
        let pos = if pos < 0.0 { pos + n } else { pos };
        let i = pos as usize % self.buf.len();
        let t = pos.fract();
        let a = self.buf[i][ch];
        let b = self.buf[(i + 1) % self.buf.len()][ch];
        a + (b - a) * t
    }

    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|f| *f = [0.0; 2]);
    }
}

pub struct Chain {
    sr: f32,
    s: FxSettings,
    pitch: PitchShifter,
    eq: [Biquad; 5],
    filter: [Biquad; 2],
    dist_tone: OnePole,
    crush_hold: [f32; 2],
    crush_phase: f32,
    chorus: DelayLine,
    chorus_phase: f32,
    chorus_fb: [f32; 2],
    trem_phase: f32,
    delay: DelayLine,
    delay_damp: OnePole,
    reverb: Freeverb,
}

impl Chain {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(1000.0);
        let mut c = Self {
            sr,
            s: FxSettings::default(),
            pitch: PitchShifter::new(sr),
            eq: [Biquad::default(); 5],
            filter: [Biquad::default(); 2],
            dist_tone: OnePole::default(),
            crush_hold: [0.0; 2],
            crush_phase: 0.0,
            chorus: DelayLine::new((sr * MAX_CHORUS_S) as usize + 4),
            chorus_phase: 0.0,
            chorus_fb: [0.0; 2],
            trem_phase: 0.0,
            delay: DelayLine::new((sr * MAX_DELAY_S) as usize + 4),
            delay_damp: OnePole::default(),
            reverb: Freeverb::new(sr),
        };
        c.set(&FxSettings::default());
        c
    }

    /// Takes new settings (recomputes coefficients; never allocates).
    pub fn set(&mut self, s: &FxSettings) {
        let sr = self.sr;
        // Switching an effect on starts it from silence rather than stale state.
        if s.delay.on && !self.s.delay.on {
            self.delay.clear();
        }
        if s.reverb.on && !self.s.reverb.on {
            self.reverb.reset();
        }
        if s.chorus.on && !self.s.chorus.on {
            self.chorus.clear();
            self.chorus_fb = [0.0; 2];
        }
        if s.pitch.on && !self.s.pitch.on {
            self.pitch.reset();
        }
        if s.filter.on && !self.s.filter.on {
            self.filter.iter_mut().for_each(Biquad::reset);
        }
        if s.eq.on && !self.s.eq.on {
            self.eq.iter_mut().for_each(Biquad::reset);
        }
        self.s = *s;
        self.pitch.set(sr, s.pitch.semitones, s.pitch.grain_ms);
        let e = &s.eq;
        self.eq[0].c = Coefs::new(Shape::LowShelf, sr, e.low.freq, e.low.q, e.low.gain_db);
        for i in 0..3 {
            self.eq[i + 1].c = Coefs::new(Shape::Peak, sr, e.mids[i].freq, e.mids[i].q, e.mids[i].gain_db);
        }
        self.eq[4].c = Coefs::new(Shape::HighShelf, sr, e.high.freq, e.high.q, e.high.gain_db);
        let shape = match s.filter.kind {
            FilterKind::LowPass => Shape::LowPass,
            FilterKind::HighPass => Shape::HighPass,
            FilterKind::BandPass => Shape::BandPass,
        };
        let q = s.filter.resonance.clamp(0.1, 30.0);
        // Two cascaded stages: keep the resonance on one so it doesn't square.
        self.filter[0].c = Coefs::new(shape, sr, s.filter.cutoff, q, 0.0);
        self.filter[1].c = Coefs::new(shape, sr, s.filter.cutoff, if s.filter.steep { 0.707 } else { q }, 0.0);
        self.dist_tone.set(sr, s.distortion.tone);
        self.delay_damp.set(sr, s.delay.damp_hz);
        let r = &s.reverb;
        self.reverb.set(sr, r.room, r.damping, r.width, r.mix, r.predelay_ms);
    }

    /// Clears every effect's memory (tails, delay lines).
    pub fn reset(&mut self) {
        self.pitch.reset();
        self.eq.iter_mut().for_each(Biquad::reset);
        self.filter.iter_mut().for_each(Biquad::reset);
        self.dist_tone.reset();
        self.chorus.clear();
        self.chorus_fb = [0.0; 2];
        self.delay.clear();
        self.delay_damp.reset();
        self.reverb.reset();
    }

    /// Runs the chain over stereo frames in place.
    pub fn process(&mut self, buf: &mut [[f32; 2]]) {
        let s = self.s;
        let sr = self.sr;
        if s.pitch.on && s.pitch.semitones.abs() > 0.01 {
            self.pitch.process(buf, s.pitch.mix.clamp(0.0, 1.0));
        }
        if s.eq.on {
            for b in &mut self.eq {
                b.process(buf);
            }
        }
        if s.filter.on {
            self.filter[0].process(buf);
            if s.filter.steep {
                self.filter[1].process(buf);
            }
        }
        if s.distortion.on {
            let d = &s.distortion;
            let drive = db_to_gain(d.drive_db.clamp(0.0, 48.0));
            // Keep loudness roughly level as drive goes up.
            let makeup = 1.0 / drive.sqrt();
            let mix = d.mix.clamp(0.0, 1.0);
            for f in buf.iter_mut() {
                for ch in 0..2 {
                    let x = f[ch] * drive;
                    let y = match d.mode {
                        DistMode::Soft => x.tanh(),
                        DistMode::Hard => x.clamp(-1.0, 1.0),
                        DistMode::Fold => (x * PI * 0.5).sin(),
                    };
                    let y = self.dist_tone.run(ch, y) * makeup.max(0.25);
                    f[ch] += (y - f[ch]) * mix;
                }
            }
        }
        if s.crusher.on {
            let c = &s.crusher;
            let levels = 2f32.powf(c.bits.clamp(1.0, 24.0) - 1.0);
            let hold = 1.0 / c.downsample.clamp(1.0, 64.0);
            let mix = c.mix.clamp(0.0, 1.0);
            for f in buf.iter_mut() {
                self.crush_phase += hold;
                if self.crush_phase >= 1.0 {
                    self.crush_phase -= 1.0;
                    self.crush_hold = [(f[0] * levels).round() / levels, (f[1] * levels).round() / levels];
                }
                for ch in 0..2 {
                    f[ch] += (self.crush_hold[ch] - f[ch]) * mix;
                }
            }
        }
        if s.chorus.on {
            let c = &s.chorus;
            let base = (c.delay_ms.clamp(0.5, 40.0) / 1000.0) * sr;
            let depth = (c.depth_ms.clamp(0.0, 15.0) / 1000.0) * sr;
            let inc = c.rate_hz.clamp(0.01, 20.0) / sr;
            let fb = c.feedback.clamp(-0.95, 0.95);
            let mix = c.mix.clamp(0.0, 1.0);
            for f in buf.iter_mut() {
                self.chorus_phase = (self.chorus_phase + inc) % 1.0;
                let input = [f[0] + self.chorus_fb[0] * fb, f[1] + self.chorus_fb[1] * fb];
                self.chorus.push(input);
                for ch in 0..2 {
                    // Right channel's LFO a quarter turn later for width.
                    let lfo = (TAU * (self.chorus_phase + ch as f32 * 0.25)).sin() * 0.5 + 0.5;
                    let wet = self.chorus.read(ch, base + depth * lfo);
                    self.chorus_fb[ch] = wet;
                    f[ch] += (wet - f[ch]) * mix * if c.flanger { 1.0 } else { 0.7 };
                }
            }
        }
        if s.tremolo.on {
            let t = &s.tremolo;
            let inc = t.rate_hz.clamp(0.05, 200.0) / sr;
            let depth = t.depth.clamp(0.0, 1.0);
            for f in buf.iter_mut() {
                self.trem_phase = (self.trem_phase + inc) % 1.0;
                let lfo = if t.square {
                    if self.trem_phase < 0.5 { 1.0 } else { 0.0 }
                } else {
                    0.5 + 0.5 * (TAU * self.trem_phase).cos()
                };
                let g = 1.0 - depth * (1.0 - lfo);
                f[0] *= g;
                f[1] *= g;
            }
        }
        if s.delay.on {
            let d = &s.delay;
            let time = (d.time_ms.clamp(1.0, MAX_DELAY_S * 1000.0) / 1000.0) * sr;
            let fb = d.feedback.clamp(0.0, 0.95);
            let mix = d.mix.clamp(0.0, 1.0);
            for f in buf.iter_mut() {
                let e = [self.delay.read(0, time - 1.0), self.delay.read(1, time - 1.0)];
                let e = [self.delay_damp.run(0, e[0]), self.delay_damp.run(1, e[1])];
                let into = if d.ping_pong {
                    // Echoes bounce between the speakers; input enters on the left.
                    [(f[0] + f[1]) * 0.5 + e[1] * fb, e[0] * fb]
                } else {
                    [f[0] + e[0] * fb, f[1] + e[1] * fb]
                };
                self.delay.push(into);
                f[0] += e[0] * mix;
                f[1] += e[1] * mix;
            }
        }
        if s.reverb.on {
            self.reverb.process(buf);
        }
        if s.stereo.on {
            let w = s.stereo.width.clamp(0.0, 3.0);
            let pan = s.stereo.pan.clamp(-1.0, 1.0);
            let (gl, gr) = (((1.0 - pan) * PI / 4.0).sin() * 2f32.sqrt(), ((1.0 + pan) * PI / 4.0).sin() * 2f32.sqrt());
            for f in buf.iter_mut() {
                let m = (f[0] + f[1]) * 0.5;
                let sd = (f[0] - f[1]) * 0.5 * w;
                f[0] = (m + sd) * gl.min(1.0);
                f[1] = (m - sd) * gr.min(1.0);
            }
        }
        if s.level.on && s.level.gain_db != 0.0 {
            let g = db_to_gain(s.level.gain_db.clamp(-48.0, 24.0));
            for f in buf.iter_mut() {
                f[0] *= g;
                f[1] *= g;
            }
        }
    }
}

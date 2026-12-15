//! Real-time pitch shifting without changing length: two read heads sweep
//! through a short delay line at the shifted rate, each faded in and out with a
//! Hann window half a grain apart so their gains always sum to one (the
//! "rotating tape head" granular shifter).

use std::f32::consts::PI;

/// Longest grain, seconds.
pub const MAX_GRAIN_S: f32 = 0.2;

pub struct PitchShifter {
    buf: Vec<[f32; 2]>,
    write: usize,
    phase: f32,
    ratio: f32,
    grain: f32,
}

impl PitchShifter {
    pub fn new(sr: f32) -> Self {
        let len = (sr * MAX_GRAIN_S * 2.0) as usize + 8;
        Self { buf: vec![[0.0; 2]; len.next_power_of_two()], write: 0, phase: 0.0, ratio: 1.0, grain: 0.05 * sr }
    }

    pub fn set(&mut self, sr: f32, semitones: f32, grain_ms: f32) {
        self.ratio = 2f32.powf(semitones.clamp(-36.0, 36.0) / 12.0);
        self.grain = (grain_ms.clamp(10.0, MAX_GRAIN_S * 1000.0) / 1000.0 * sr).max(16.0);
    }

    pub fn reset(&mut self) {
        self.buf.iter_mut().for_each(|f| *f = [0.0; 2]);
        self.phase = 0.0;
    }

    #[inline]
    fn read(&self, delay: f32) -> [f32; 2] {
        let mask = self.buf.len() - 1;
        // Masked so the float keeps its precision however long playback runs.
        let pos = (self.write & mask) as f32 - delay;
        let i = pos.floor();
        let t = pos - i;
        let i = (i as isize).rem_euclid(self.buf.len() as isize) as usize;
        let a = self.buf[i & mask];
        let b = self.buf[(i + 1) & mask];
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    pub fn process(&mut self, frames: &mut [[f32; 2]], mix: f32) {
        let mask = self.buf.len() - 1;
        let step = (1.0 - self.ratio) / self.grain;
        for f in frames {
            self.buf[self.write & mask] = *f;
            // Delay sweeps 0..grain (pitch down: growing delay; up: shrinking).
            self.phase = (self.phase + step).rem_euclid(1.0);
            let p2 = (self.phase + 0.5) % 1.0;
            let w1 = 0.5 - 0.5 * (2.0 * PI * self.phase).cos();
            let w2 = 1.0 - w1;
            let a = self.read(self.phase * self.grain + 2.0);
            let b = self.read(p2 * self.grain + 2.0);
            let wet = [a[0] * w1 + b[0] * w2, a[1] * w1 + b[1] * w2];
            f[0] += (wet[0] - f[0]) * mix;
            f[1] += (wet[1] - f[1]) * mix;
            self.write = self.write.wrapping_add(1);
        }
    }
}

//! Freeverb-style reverb (Jezar's public-domain design): eight damped
//! feedback combs in parallel, then four allpasses, per channel, with the right
//! channel's delays slightly longer for width; plus a pre-delay.

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
const FIXED_GAIN: f32 = 0.015;
/// Longest pre-delay, seconds.
pub const MAX_PREDELAY_S: f32 = 0.25;

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    #[inline]
    fn run(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.pos];
        self.store = y * (1.0 - damp) + self.store * damp;
        self.buf[self.pos] = x + self.store * feedback;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        y
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        self.buf[self.pos] = x + b * 0.5;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        b - x
    }
}

pub struct Freeverb {
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    pre: Vec<[f32; 2]>,
    pre_pos: usize,
    pre_len: usize,
    feedback: f32,
    damp: f32,
    wet1: f32,
    wet2: f32,
    dry: f32,
}

impl Freeverb {
    pub fn new(sr: f32) -> Self {
        let scale = sr / 44100.0;
        let len = |n: usize, extra: usize| (((n + extra) as f32 * scale) as usize).max(1);
        let combs = [0, SPREAD].map(|s| COMBS.iter().map(|&n| Comb { buf: vec![0.0; len(n, s)], pos: 0, store: 0.0 }).collect());
        let allpasses = [0, SPREAD].map(|s| ALLPASSES.iter().map(|&n| Allpass { buf: vec![0.0; len(n, s)], pos: 0 }).collect());
        Self {
            combs,
            allpasses,
            pre: vec![[0.0; 2]; (sr * MAX_PREDELAY_S) as usize + 2],
            pre_pos: 0,
            pre_len: 1,
            feedback: 0.84,
            damp: 0.2,
            wet1: 1.0,
            wet2: 0.0,
            dry: 1.0,
        }
    }

    pub fn set(&mut self, sr: f32, room: f32, damping: f32, width: f32, mix: f32, predelay_ms: f32) {
        self.feedback = room.clamp(0.0, 1.0) * 0.28 + 0.7;
        self.damp = damping.clamp(0.0, 1.0) * 0.4;
        let wet = mix.clamp(0.0, 1.0) * 3.0;
        let width = width.clamp(0.0, 1.0);
        self.wet1 = wet * (width / 2.0 + 0.5);
        self.wet2 = wet * ((1.0 - width) / 2.0);
        self.dry = 1.0 - mix.clamp(0.0, 1.0) * 0.5;
        self.pre_len = ((predelay_ms.max(0.0) / 1000.0 * sr) as usize).clamp(1, self.pre.len() - 1);
    }

    pub fn reset(&mut self) {
        for side in self.combs.iter_mut() {
            for c in side {
                c.buf.iter_mut().for_each(|v| *v = 0.0);
                c.store = 0.0;
            }
        }
        for side in self.allpasses.iter_mut() {
            for a in side {
                a.buf.iter_mut().for_each(|v| *v = 0.0);
            }
        }
        self.pre.iter_mut().for_each(|v| *v = [0.0; 2]);
    }

    pub fn process(&mut self, frames: &mut [[f32; 2]]) {
        let n = self.pre.len();
        for f in frames {
            self.pre[self.pre_pos] = *f;
            let read = (self.pre_pos + n - self.pre_len) % n;
            self.pre_pos = (self.pre_pos + 1) % n;
            let delayed = self.pre[read];
            let input = (delayed[0] + delayed[1]) * FIXED_GAIN;
            let mut out = [0.0f32; 2];
            for (ch, o) in out.iter_mut().enumerate() {
                let mut acc = 0.0;
                for c in &mut self.combs[ch] {
                    acc += c.run(input, self.feedback, self.damp);
                }
                for a in &mut self.allpasses[ch] {
                    acc = a.run(acc);
                }
                *o = acc;
            }
            let l = out[0] * self.wet1 + out[1] * self.wet2;
            let r = out[1] * self.wet1 + out[0] * self.wet2;
            f[0] = f[0] * self.dry + l;
            f[1] = f[1] * self.dry + r;
        }
    }
}

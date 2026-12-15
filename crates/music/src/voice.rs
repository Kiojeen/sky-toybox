//! One sounding note: a recording read at some speed, with a start, a hold and an end.

use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

use audio::bank::Pcm;

use crate::instrument::Loaded;

/// Source frames read for one frame of output.
const TAPS: usize = 16;
/// Frames of silence, or of what follows in a loop, around a sample, so that reading never has
/// to look where it is.
const PAD: usize = TAPS / 2;
/// Positions between two frames with weights of their own.
const PHASES: usize = 512;
/// Seconds in which a looped sound's end blends into its start: a bow that turns round.
const SEAM: f64 = 0.02;
/// Seconds for a change of level that has no time of its own.
const GLIDE: f64 = 0.008;

/// Weights of a short windowed sinc. Nothing the instruments ask for is read much faster than
/// it was recorded, so one cut-off will do.
fn weights() -> &'static [[f32; TAPS]] {
    static ROWS: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    ROWS.get_or_init(|| {
        (0..=PHASES)
            .map(|p| {
                let f = p as f64 / PHASES as f64;
                let row: [f64; TAPS] = std::array::from_fn(|k| {
                    let x = k as f64 - (PAD as f64 - 1.0) - f;
                    let u = x / PAD as f64;
                    let sinc = if x == 0.0 { 1.0 } else { (PI * x * 0.92).sin() / (PI * x * 0.92) };
                    // Blackman: the first side lobe is some 58 dB down.
                    let window = if u.abs() >= 1.0 { 0.0 } else { 0.42 + 0.5 * (PI * u).cos() + 0.08 * (2.0 * PI * u).cos() };
                    sinc * window
                });
                let sum: f64 = row.iter().sum();
                row.map(|w| (w / sum) as f32)
            })
            .collect()
    })
}

/// A recording, ready to be read at any speed.
pub struct Sample {
    /// 16 bits are what the game stores. One or two channels, with [`PAD`] frames on both ends.
    data: Vec<i16>,
    stereo: bool,
    rate: f64,
    /// Where the sound ends, and where it goes on from there when it is held for ever.
    end: f64,
    back: Option<f64>,
}

impl Sample {
    pub fn new(pcm: &Pcm, looped: bool) -> Self {
        let channels = usize::from(pcm.channels.max(1));
        let stereo = channels > 1;
        let mut frames: Vec<[f32; 2]> = pcm.samples.chunks_exact(channels).map(|f| [f[0], if stereo { f[1] } else { f[0] }]).collect();
        let rate = f64::from(pcm.sample_rate.max(1));
        let seam = ((rate * SEAM) as usize).min(frames.len() / 4);
        let around = looped && seam > PAD;
        if around {
            let from = frames.len() - seam;
            for i in 0..seam {
                let t = (i as f32 + 0.5) / seam as f32;
                let start = frames[i];
                let f = &mut frames[from + i];
                for c in 0..2 {
                    f[c] = f[c] * (1.0 - t).sqrt() + start[c] * t.sqrt();
                }
            }
        }
        if !around {
            // Recordings die away by themselves; this is for one that was cut short.
            let n = ((rate * 0.003) as usize).min(frames.len());
            for (i, f) in frames.iter_mut().rev().take(n).enumerate() {
                *f = f.map(|v| v * i as f32 / n as f32);
            }
        }
        let after: Vec<[f32; 2]> = if around { frames[seam..seam + PAD].to_vec() } else { vec![[0.0; 2]; PAD] };
        let whole = std::iter::repeat_n([0.0; 2], PAD).chain(frames.iter().copied()).chain(after);
        let int = |v: f32| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        let data = if stereo { whole.flat_map(|f| [int(f[0]), int(f[1])]).collect() } else { whole.map(|f| int(f[0])).collect() };
        Self { data, stereo, rate, end: frames.len() as f64, back: around.then_some(seam as f64) }
    }

    pub fn secs(&self) -> f64 {
        self.end / self.rate
    }

    pub fn bytes(&self) -> usize {
        size_of_val(&self.data[..])
    }

    /// The value `at` frames after the start, which is before [`Sample::end`].
    #[inline]
    fn read(&self, rows: &[[f32; TAPS]], at: f64) -> [f32; 2] {
        let i = at as usize;
        let p = (at - i as f64) * PHASES as f64;
        let n = (p as usize).min(PHASES - 1);
        let t = (p - n as f64) as f32;
        let (a, b) = (&rows[n], &rows[n + 1]);
        // Frame i of the sound is at i + PAD, and has PAD - 1 of the taps before it.
        let from = i + 1;
        let mut sum = [0.0f32; 2];
        if self.stereo {
            let Some(src) = self.data.get(from * 2..(from + TAPS) * 2) else { return sum };
            for k in 0..TAPS {
                let w = a[k] + (b[k] - a[k]) * t;
                sum[0] += f32::from(src[k * 2]) * w;
                sum[1] += f32::from(src[k * 2 + 1]) * w;
            }
            return sum.map(|v| v / 32767.0);
        }
        let Some(src) = self.data.get(from..from + TAPS) else { return sum };
        for k in 0..TAPS {
            sum[0] += f32::from(src[k]) * (a[k] + (b[k] - a[k]) * t);
        }
        // One channel goes to both sides at half the power each.
        [sum[0] / 32767.0 * std::f32::consts::FRAC_1_SQRT_2; 2]
    }
}

/// Where a voice is in its life.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    On,
    /// Let go this many frames ago, from this level, for this many frames.
    Off { gone: f64, from: f32, over: f64 },
}

/// What a voice was started for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cause {
    /// The layer, or the hands.
    pub slot: usize,
    pub key: u8,
    /// Tick at which a sheet lets it go; `None` for hands.
    pub ends: Option<f64>,
}

/// A place for a sounding note. There are a fixed number of them, so that nothing is made while
/// playing.
pub struct Voice {
    /// What it plays; `None` is a free place. The last handle is never here: see
    /// [`crate::engine::Band`], which keeps one as long as a voice has it.
    kit: Option<Arc<Loaded>>,
    sample: usize,
    at: f64,
    step: f64,
    gain: f32,
    /// The level on its way to what it should be, for changes while it sounds.
    trim: f32,
    trim_to: f32,
    age: f64,
    phase: Phase,
    pub cause: Cause,
    /// 1 for the newest of its key; see [`audio::bank::Patch::fade`].
    pub count: u8,
    /// The pedal holds it although the key is up.
    pub pedalled: bool,
}

impl Voice {
    pub const FREE: Self = Self {
        kit: None,
        sample: 0,
        at: 0.0,
        step: 0.0,
        gain: 0.0,
        trim: 1.0,
        trim_to: 1.0,
        age: 0.0,
        phase: Phase::On,
        cause: Cause { slot: 0, key: 0, ends: None },
        count: 1,
        pedalled: false,
    };

    pub fn free(&self) -> bool {
        self.kit.is_none()
    }

    /// Sounds and has not been let go.
    pub fn held(&self) -> bool {
        !self.free() && self.phase == Phase::On
    }

    /// Keeps ringing when its key goes up.
    pub fn rings(&self) -> bool {
        self.kit.as_ref().is_some_and(|k| !k.sustain)
    }

    pub fn start(&mut self, kit: &Arc<Loaded>, sample: usize, semitones: f32, gain: f32, rate: f64, cause: Cause) {
        let Some(s) = kit.samples.get(sample) else { return };
        let step = s.rate / rate * f64::from(semitones / 12.0).exp2();
        *self = Self { kit: Some(Arc::clone(kit)), sample, at: 0.0, step, gain, cause, ..Self::FREE };
    }

    /// Lets go: the sound ends in the instrument's own time.
    pub fn release(&mut self, rate: f64) {
        let Some(kit) = &self.kit else { return };
        let over = f64::from(kit.envelope.release).max(GLIDE) * rate;
        self.phase = Phase::Off { gone: 0.0, from: self.level(rate), over };
    }

    /// Ends within `secs`, whatever the instrument.
    pub fn hush(&mut self, rate: f64, secs: f64) {
        let over = secs.max(GLIDE) * rate;
        let sooner = match self.phase {
            Phase::On => true,
            Phase::Off { gone, over: own, .. } => own - gone > over,
        };
        if !self.free() && sooner {
            self.phase = Phase::Off { gone: 0.0, from: self.level(rate), over };
        }
    }

    /// The level its layer has and, below that, the one that so many newer notes of its key leave
    /// it. It glides there.
    pub fn settle_level(&mut self, layer: f32) {
        let fades = self.kit.as_ref().map_or([1.0; 5], |k| k.fades);
        self.trim_to = layer * fades[usize::from(self.count.clamp(1, 5)) - 1];
    }

    /// The same for a note that begins: it has the level from its first frame.
    pub fn begin_at(&mut self, layer: f32) {
        self.settle_level(layer);
        self.trim = self.trim_to;
    }

    /// Carries on at another rate of output, `by` being the old over the new.
    pub fn change_rate(&mut self, by: f64) {
        self.step *= by;
        self.age /= by;
        if let Phase::Off { gone, over, .. } = &mut self.phase {
            *gone /= by;
            *over /= by;
        }
    }

    /// How loud it is now, for choosing which one to give up.
    pub fn loudness(&self, rate: f64) -> f32 {
        if self.free() { 0.0 } else { self.level(rate) * self.gain * self.trim }
    }

    fn level(&self, rate: f64) -> f32 {
        match self.phase {
            Phase::On => {
                let attack = self.kit.as_ref().map_or(0.0, |k| f64::from(k.envelope.attack)) * rate;
                if self.age >= attack { 1.0 } else { (self.age / attack) as f32 }
            }
            Phase::Off { gone, from, over } => {
                let bend = self.kit.as_ref().map_or(0.0, |k| k.envelope.bend);
                let left = (1.0 - gone / over).max(0.0) as f32;
                // Squared is about how a sound dies away; the bend makes it leave sooner or later.
                from * left.powf(2.0 * (1.0 - bend))
            }
        }
    }

    /// Adds the next frames.
    pub fn add(&mut self, out: &mut [[f32; 2]], rate: f64) {
        /// Frames between two looks at the envelope.
        const PIECE: usize = 16;
        let Some(kit) = self.kit.take() else { return };
        let s = &kit.samples[self.sample];
        let rows = weights();
        let glide = (1.0 / (GLIDE * rate)) as f32;
        let mut alive = true;
        // The kit has to be back for `level`.
        self.kit = Some(Arc::clone(&kit));
        for piece in out.chunks_mut(PIECE) {
            let n = piece.len() as f64;
            let a = self.level(rate) * self.trim;
            self.age += n;
            if let Phase::Off { gone, .. } = &mut self.phase {
                *gone += n;
            }
            let far = glide * piece.len() as f32;
            self.trim += (self.trim_to - self.trim).clamp(-far, far);
            let b = self.level(rate) * self.trim;
            let slope = (b - a) / piece.len() as f32;
            for (i, f) in piece.iter_mut().enumerate() {
                if self.at >= s.end {
                    match s.back {
                        Some(back) => self.at = back + (self.at - s.end),
                        None => {
                            alive = false;
                            break;
                        }
                    }
                }
                let v = s.read(rows, self.at);
                let g = (a + slope * i as f32) * self.gain;
                f[0] += v[0] * g;
                f[1] += v[1] * g;
                self.at += self.step;
            }
            let silent = matches!(self.phase, Phase::Off { gone, over, .. } if gone >= over) || (self.trim == 0.0 && self.trim_to == 0.0);
            if !alive || silent {
                self.kit = None;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instrument::tests::kit;

    fn tone(secs: f32, hz: f32) -> Pcm {
        Pcm::new(32_000, 2, (0..(secs * 32_000.0) as usize).flat_map(|i| [(i as f32 / 32_000.0 * hz * std::f32::consts::TAU).sin() * 0.5; 2]).collect())
    }

    #[test]
    fn a_recording_is_read_cleanly_at_another_rate() {
        let s = Sample::new(&tone(0.5, 1_000.0), false);
        let mut worst = 0.0f32;
        for n in 2_000..20_000 {
            let secs = f64::from(n) / 48_000.0;
            let want = (secs * 1_000.0 * std::f64::consts::TAU).sin() as f32 * 0.5;
            worst = worst.max((s.read(weights(), secs * 32_000.0)[0] - want).abs());
        }
        // 0.5 is full scale here: 60 dB below it.
        assert!(worst < 0.0005, "{worst}");
        assert!((s.secs() - 0.5).abs() < 1e-9 && s.bytes() > 64_000);
    }

    #[test]
    fn a_held_loop_has_no_click_and_ends_when_let_go() {
        // 440.5 Hz does not fit its own length, so the seam would click.
        let kit = kit(&[tone(0.3, 440.5)], true, true);
        let mut v = Voice::FREE;
        v.start(&kit, 0, 0.0, 1.0, 48_000.0, Cause { slot: 0, key: 0, ends: None });
        let mut out = vec![[0.0f32; 2]; 48_000];
        for b in out.chunks_mut(333) {
            v.add(b, 48_000.0);
        }
        assert!(v.held(), "a second of a 0.3 s sound");
        let steep = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(steep < 0.05, "{steep}: a 440 Hz sine of 0.5 moves 0.029 a frame");
        v.release(48_000.0);
        let mut tail = vec![[0.0f32; 2]; 48_000];
        v.add(&mut tail, 48_000.0);
        assert!(v.free());
        let last = tail.iter().rposition(|f| f[0].abs() > 1e-5).unwrap();
        // The test kit's release is 100 ms.
        assert!((4_000..4_800).contains(&last), "{last}");
        assert!(tail.windows(2).all(|w| (w[1][0] - w[0][0]).abs() < 0.05));
    }
}

//! Sample rate conversion with a windowed sinc, as a pure function of position, so any part of
//! a sound can be read in any order and comes out the same.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

/// Positions between two source frames that have their own row of weights; rows in between are
/// interpolated, which keeps the error near -100 dB.
const PHASES: usize = 512;
/// Source frames on each side of a position when the rate does not go down.
const HALF: usize = 32;
/// Highest source-to-output ratio with full anti-aliasing (384 kHz into 48 kHz).
const MAX_RATIO: f64 = 8.0;
/// Where the pass band ends, as a share of the lower Nyquist frequency. The window's slope is
/// about 0.18 wide, so this puts its stop band at that Nyquist.
const CUTOFF: f64 = 0.91;
/// Kaiser window shape for about 90 dB of stop band.
const BETA: f64 = 8.96;

/// Weights for one pair of rates.
pub struct Kernel {
    half: usize,
    /// `PHASES + 1` rows of `2 * half` weights.
    rows: Vec<f32>,
}

/// The zeroth order modified Bessel function, which the Kaiser window is made of.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

impl Kernel {
    /// The kernel for reading a `from` Hz sound at `to` Hz. Kernels are made once and shared.
    pub fn get(from: u32, to: u32) -> Arc<Self> {
        static MADE: OnceLock<Mutex<HashMap<u64, Arc<Kernel>>>> = OnceLock::new();
        let ratio = (f64::from(from.max(1)) / f64::from(to.max(1))).clamp(1.0, MAX_RATIO);
        let mut made = MADE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(made.entry(ratio.to_bits()).or_insert_with(|| Arc::new(Self::new(ratio))))
    }

    fn new(ratio: f64) -> Self {
        // Even, so that `read` can take four frames at a time.
        let half = ((HALF as f64 * ratio).ceil() as usize).next_multiple_of(2);
        let cut = CUTOFF / ratio;
        let norm = bessel_i0(BETA);
        let mut rows = Vec::with_capacity((PHASES + 1) * half * 2);
        let mut row = vec![0.0f64; half * 2];
        for p in 0..=PHASES {
            let f = p as f64 / PHASES as f64;
            for (k, w) in row.iter_mut().enumerate() {
                let x = k as f64 - (half as f64 - 1.0) - f;
                let u = x / half as f64;
                let window = if u.abs() >= 1.0 { 0.0 } else { bessel_i0(BETA * (1.0 - u * u).sqrt()) / norm };
                let sinc = if x == 0.0 { 1.0 } else { (PI * x * cut).sin() / (PI * x * cut) };
                *w = cut * sinc * window;
            }
            // Every row passes a constant unchanged.
            let sum: f64 = row.iter().sum();
            rows.extend(row.iter().map(|w| (w / sum) as f32));
        }
        Self { half, rows }
    }

    /// Frames read before and after a position: a read at `i + f` covers
    /// `i + 1 - half ..= i + half`.
    pub fn half(&self) -> usize {
        self.half
    }

    /// The value `f` (0..1) after the middle of `around`, which holds `2 * half` frames and has
    /// frame `i` at index `half - 1`.
    #[inline]
    pub fn read(&self, f: f64, around: &[[f32; 2]]) -> [f32; 2] {
        let taps = self.half * 2;
        let at = f.clamp(0.0, 1.0) * PHASES as f64;
        let p = (at as usize).min(PHASES - 1);
        let t = (at - p as f64) as f32;
        let a = &self.rows[p * taps..(p + 1) * taps];
        let b = &self.rows[(p + 1) * taps..(p + 2) * taps];
        // Sums in groups of four frames, which the compiler turns into vector code.
        let mut sum = [[0.0f32; 4]; 2];
        for ((s, a), b) in around.as_chunks::<4>().0.iter().zip(a.as_chunks::<4>().0).zip(b.as_chunks::<4>().0) {
            for k in 0..4 {
                let w = a[k] + (b[k] - a[k]) * t;
                sum[0][k] += s[k][0] * w;
                sum[1][k] += s[k][1] * w;
            }
        }
        sum.map(|s| (s[0] + s[1]) + (s[2] + s[3]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_pass_a_constant_and_stay_whole() {
        for (from, to) in [(44100, 48000), (48000, 48000), (96000, 48000), (22050, 48000), (4_000_000, 48000)] {
            let k = Kernel::get(from, to);
            assert_eq!(k.half * 2 % 4, 0, "rows divide into groups of four");
            let ones = vec![[1.0f32, -0.5]; k.half * 2];
            for f in [0.0, 0.1, 0.4999, 0.75, 1.0] {
                let v = k.read(f, &ones);
                assert!((v[0] - 1.0).abs() < 1e-5 && (v[1] + 0.5).abs() < 1e-5, "{from} {f} {v:?}");
            }
        }
        assert!(Arc::ptr_eq(&Kernel::get(44100, 48000), &Kernel::get(32000, 48000)), "going up always uses the same one");
    }
}

//! FFT, spectra, spectrograms and waveform peak summaries for drawing.

use std::f32::consts::PI;

use crate::bank::Pcm;

/// In-place iterative radix-2 FFT. `re.len()` must be a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

pub fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos()).collect()
}

/// Magnitude spectrum (n/2 bins, linear amplitude normalised so a full-scale
/// sine reads about 1) of `x` with a Hann window. `x.len()` must be a power of two.
pub fn magnitude_spectrum(x: &[f32], window: &[f32]) -> Vec<f32> {
    let n = x.len();
    let mut re: Vec<f32> = x.iter().zip(window).map(|(a, w)| a * w).collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let scale = 4.0 / n as f32;
    (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() * scale).collect()
}

/// Frequency of the strongest bin (parabolic interpolation), Hz.
#[cfg(test)]
pub fn dominant_frequency(x: &[f32], sr: f32) -> f32 {
    // Largest power of two that fits.
    let n = if x.len().is_power_of_two() { x.len() } else { x.len().next_power_of_two() / 2 };
    if n < 4 {
        return 0.0;
    }
    let spec = magnitude_spectrum(&x[..n], &hann(n));
    let (k, _) = spec.iter().enumerate().skip(1).fold((1, 0.0f32), |(bk, bv), (k, &v)| if v > bv { (k, v) } else { (bk, bv) });
    let (a, b, c) = (spec[k - 1], spec[k], *spec.get(k + 1).unwrap_or(&0.0));
    let denom = a - 2.0 * b + c;
    let off = if denom.abs() > 1e-12 { 0.5 * (a - c) / denom } else { 0.0 };
    (k as f32 + off) * sr / n as f32
}

/// What a stretch of one channel looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub min: f32,
    pub max: f32,
    pub rms: f32,
}

/// A summary bucket; `power` is the sum of squares.
#[derive(Clone, Copy)]
struct Bucket {
    min: f32,
    max: f32,
    power: f32,
}

impl Bucket {
    const EMPTY: Self = Self { min: f32::MAX, max: f32::MIN, power: 0.0 };

    fn join(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max), power: self.power + o.power }
    }

    fn span(self, frames: usize) -> Span {
        if self.min > self.max {
            return Span::default();
        }
        Span { min: self.min, max: self.max, rms: (self.power / frames.max(1) as f32).sqrt() }
    }
}

/// Lowest, highest and mean level of a sound at several zoom levels, for drawing it without
/// its samples. Covers the first two channels.
pub struct Peaks {
    pub channels: usize,
    pub frames: usize,
    pub sample_rate: u32,
    /// `levels[l][channel]` holds one bucket per `BASE << l` frames.
    levels: Vec<Vec<Vec<Bucket>>>,
}

/// Frames in a bucket of the finest level.
const BASE: usize = 64;

impl Peaks {
    pub fn new(pcm: &Pcm) -> Self {
        let ch = usize::from(pcm.channels.max(1));
        let shown = ch.min(2);
        let frames = pcm.frames();
        let level0: Vec<Vec<Bucket>> = (0..shown)
            .map(|c| {
                pcm.samples[..frames * ch]
                    .chunks(BASE * ch)
                    .map(|b| b.iter().skip(c).step_by(ch).fold(Bucket::EMPTY, |o, &v| o.join(Bucket { min: v, max: v, power: v * v })))
                    .collect()
            })
            .collect();
        let mut levels = vec![level0];
        while levels.last().is_some_and(|l| l[0].len() > 1) {
            let prev = &levels[levels.len() - 1];
            let next = prev.iter().map(|v| v.chunks(2).map(|p| p.iter().fold(Bucket::EMPTY, |o, b| o.join(*b))).collect()).collect();
            levels.push(next);
        }
        Self { channels: shown, frames, sample_rate: pcm.sample_rate, levels }
    }

    pub fn secs(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }

    /// The largest absolute sample over the shown channels.
    pub fn peak(&self) -> f32 {
        self.levels.last().into_iter().flatten().flatten().fold(0.0f32, |m, b| if b.min > b.max { m } else { m.max(b.min.abs()).max(b.max.abs()) })
    }

    /// Channel `c` over frames `a..b`, from the summary alone: ends are rounded outwards to at
    /// most half the span, and to 64 frames at the finest.
    pub fn summary(&self, c: usize, a: usize, b: usize) -> Span {
        let b = b.min(self.frames);
        if a >= b || self.channels == 0 {
            return Span::default();
        }
        let mut l = 0;
        while l + 1 < self.levels.len() && (BASE << (l + 1)) * 2 <= b - a {
            l += 1;
        }
        let size = BASE << l;
        let lv = &self.levels[l][c.min(self.channels - 1)];
        let (i0, i1) = (a / size, b.div_ceil(size).min(lv.len()));
        lv[i0..i1].iter().fold(Bucket::EMPTY, |o, k| o.join(*k)).span((i1 * size).min(self.frames) - i0 * size)
    }

    /// [`Peaks::summary`], but exact for spans too short for the summary.
    pub fn range(&self, pcm: &Pcm, c: usize, a: usize, b: usize) -> Span {
        let b = b.min(self.frames);
        if a >= b || b - a >= BASE * 2 {
            return self.summary(c, a, b);
        }
        let ch = usize::from(pcm.channels.max(1));
        let c = c.min(ch - 1);
        (a..b).filter_map(|i| pcm.samples.get(i * ch + c)).fold(Bucket::EMPTY, |o, &v| o.join(Bucket { min: v, max: v, power: v * v })).span(b - a)
    }
}

/// A spectrogram image: `width` columns over the whole sound, `height` rows on a
/// log-frequency axis from 30 Hz to Nyquist (row 0 = top = highest), values 0..1
/// (0 is 84 dB below the loudest cell).
pub struct Spectrogram {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

pub fn spectrogram(pcm: &Pcm, width: usize, height: usize) -> Spectrogram {
    const N: usize = 2048;
    let frames = pcm.frames();
    let ch = usize::from(pcm.channels.max(1));
    let width = width.max(1);
    let window = hann(N);
    let sr = pcm.sample_rate.max(1) as f32;
    let fmin = 30.0f32;
    let fmax = sr / 2.0;
    // Which FFT bins each row covers, and where its middle is. Low rows are narrower than a bin:
    // they blend the two around them, or they would show as steps.
    let rows: Vec<(usize, usize, f32)> = (0..height)
        .map(|r| {
            let t0 = 1.0 - (r + 1) as f32 / height as f32;
            let t1 = 1.0 - r as f32 / height as f32;
            let f0 = fmin * (fmax / fmin).powf(t0);
            let f1 = fmin * (fmax / fmin).powf(t1);
            let b0 = ((f0 / sr * N as f32) as usize).clamp(1, N / 2 - 1);
            let b1 = ((f1 / sr * N as f32).ceil() as usize).clamp(b0 + 1, N / 2);
            let narrow = (f1 - f0) / sr * N as f32;
            let at = if narrow < 1.0 { ((f0 + f1) * 0.5 / sr * N as f32).clamp(1.0, (N / 2 - 1) as f32) } else { 0.0 };
            (b0, b1, at)
        })
        .collect();
    let mut data = vec![0.0f32; width * height];
    let mut buf = vec![0.0f32; N];
    for col in 0..width {
        let center = (col as f64 + 0.5) / width as f64 * frames as f64;
        let start = center as i64 - N as i64 / 2;
        for (i, b) in buf.iter_mut().enumerate() {
            let f = start + i as i64;
            *b = if f >= 0 && (f as usize) < frames {
                let k = f as usize * ch;
                pcm.samples[k..k + ch.min(2)].iter().sum::<f32>() / ch.min(2) as f32
            } else {
                0.0
            };
        }
        let spec = magnitude_spectrum(&buf, &window);
        let db = |m: f32| 20.0 * m.max(1e-9).log10();
        for (r, &(b0, b1, at)) in rows.iter().enumerate() {
            data[r * width + col] = if at > 0.0 {
                let b = at as usize;
                let next = db(spec[(b + 1).min(spec.len() - 1)]);
                db(spec[b]) + (next - db(spec[b])) * at.fract()
            } else {
                db(spec[b0..b1].iter().fold(0.0f32, |a, &v| a.max(v)))
            };
        }
    }
    // Relative to the loudest cell, so quiet sounds still show: an 84 dB range → 0..1.
    let top = data.iter().copied().fold(-180.0f32, f32::max);
    for v in &mut data {
        *v = ((*v - top + 84.0) / 84.0).clamp(0.0, 1.0);
    }
    Spectrogram { width, height, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_sine() {
        let sr = 48000.0;
        let x: Vec<f32> = (0..4096).map(|i| (2.0 * PI * 1000.0 * i as f32 / sr).sin()).collect();
        let f = dominant_frequency(&x, sr);
        assert!((f - 1000.0).abs() < 3.0, "{f}");
        let spec = magnitude_spectrum(&x[..2048], &hann(2048));
        let peak = spec.iter().fold(0.0f32, |a, &b| a.max(b));
        assert!((peak - 1.0).abs() < 0.2, "{peak}");
    }

    #[test]
    fn peaks_match_brute_force() {
        let samples: Vec<f32> = (0..50_000).map(|i| ((i as f32) * 0.001).sin() * (i % 7) as f32 / 7.0).collect();
        let pcm = Pcm::new(48000, 1, samples);
        let p = Peaks::new(&pcm);
        for (a, b) in [(0, 10), (100, 5000), (1234, 49_999), (0, 50_000), (49_990, 60_000)] {
            let s = p.range(&pcm, 0, a, b);
            let (lo, hi) = (s.min, s.max);
            let b = b.min(50_000);
            let exact = pcm.samples[a..b].iter().fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
            // Coarse levels may include up to one bucket outside the range.
            assert!(lo <= exact.0 + 1e-6 && hi >= exact.1 - 1e-6, "{a}..{b}");
        }
        let whole = p.summary(0, 0, 50_000);
        assert!((whole.rms - pcm.rms()).abs() < 1e-3, "{} {}", whole.rms, pcm.rms());
        assert_eq!(p.peak(), pcm.peak());
        assert_eq!(p.summary(0, 60_000, 70_000), Span::default());
        assert_eq!(Peaks::new(&Pcm::default()).summary(0, 0, 10), Span::default());
        let s = spectrogram(&pcm, 64, 32);
        assert_eq!(s.data.len(), 64 * 32);
        assert!(s.data.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}

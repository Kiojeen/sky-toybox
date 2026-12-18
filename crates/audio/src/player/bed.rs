//! A track that goes round behind everything else: the music of the place the app shows.
//!
//! It is its own lane next to the decks, so a film or a sound in the Audio section can play over
//! it and neither cuts the other. It runs in the audio callback: nothing here allocates.

use std::sync::Arc;

use crate::bank::Pcm;

/// Seconds the end of a track is blended into its start, so that going round has no seam. Tracks
/// of the game are cut for a story, not for looping, and most end in a long tail.
const BLEND_S: f64 = 2.0;
/// Seconds the bed takes to go quiet or come back when something plays over it.
const DUCK_S: f32 = 0.4;
/// Below this it is taken as silent.
const SILENT: f32 = 1e-4;

pub(super) struct Bed {
    pcm: Option<Arc<Pcm>>,
    /// Where the next frame is read, in frames of the track.
    pos: f64,
    /// Asked to play, whether or not something is on top of it.
    want: bool,
    ducked: bool,
    level: f32,
    gain: f32,
    /// Seconds a change of the gain takes from silent to `level`: what the last order asked for.
    fade: f32,
    /// The device's rate.
    rate: f32,
}

impl Bed {
    pub fn new() -> Self {
        Self { pcm: None, pos: 0.0, want: false, ducked: false, level: 1.0, gain: 0.0, fade: 1.0, rate: 48_000.0 }
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
    }

    /// Puts a track in at its start and silent. The old one is given back to be freed elsewhere.
    pub fn load(&mut self, pcm: Option<Arc<Pcm>>) -> Option<Arc<Pcm>> {
        self.pos = 0.0;
        self.gain = 0.0;
        std::mem::replace(&mut self.pcm, pcm)
    }

    pub fn play(&mut self, on: bool, fade: f32) {
        self.want = on;
        self.fade = fade.clamp(0.0, 60.0);
    }

    pub fn set_level(&mut self, level: f32) {
        self.level = level.clamp(0.0, 1.0);
    }

    pub fn duck(&mut self, on: bool) {
        self.ducked = on;
        self.fade = DUCK_S;
    }

    /// Seconds into the track.
    pub fn seconds(&self) -> f64 {
        self.pcm.as_ref().map_or(0.0, |p| self.pos / f64::from(p.sample_rate.max(1)))
    }

    pub fn seek(&mut self, secs: f64) {
        if let Some(p) = &self.pcm {
            self.pos = (secs * f64::from(p.sample_rate)).clamp(0.0, p.frames().saturating_sub(1) as f64);
        }
    }

    /// Making sound, or still fading one out.
    pub fn sounding(&self) -> bool {
        self.pcm.is_some() && (self.gain > SILENT || self.open())
    }

    fn open(&self) -> bool {
        self.want && !self.ducked && self.level > 0.0
    }

    /// Adds the next frames to `out`.
    pub fn add(&mut self, out: &mut [[f32; 2]]) {
        let Some(pcm) = self.pcm.as_deref().filter(|p| p.frames() >= 64 && p.sample_rate > 0) else { return };
        let target = if self.open() { self.level } else { 0.0 };
        let step = if self.fade <= 0.0 { 1.0 } else { 1.0 / (self.fade * self.rate) };
        let ratio = f64::from(pcm.sample_rate) / f64::from(self.rate);
        let frames = pcm.frames() as f64;
        let blend = (BLEND_S * f64::from(pcm.sample_rate)).min(frames / 4.0).floor();
        for o in out {
            if self.gain <= SILENT && target == 0.0 {
                // Paused: the track keeps its place.
                self.gain = 0.0;
                break;
            }
            self.gain = if self.gain < target { (self.gain + step * self.level.max(0.05)).min(target) } else { (self.gain - step * self.level.max(0.05)).max(target) };
            let mut s = sample(pcm, self.pos);
            if self.pos >= frames - blend {
                let t = ((self.pos - (frames - blend)) / blend) as f32;
                let head = sample(pcm, self.pos - (frames - blend));
                let (a, b) = ((t * std::f32::consts::FRAC_PI_2).cos(), (t * std::f32::consts::FRAC_PI_2).sin());
                s = [s[0] * a + head[0] * b, s[1] * a + head[1] * b];
            }
            o[0] += s[0] * self.gain;
            o[1] += s[1] * self.gain;
            self.pos += ratio;
            if self.pos >= frames {
                self.pos -= frames - blend;
            }
        }
    }
}

/// Catmull-Rom between the frames around `at`, as stereo.
fn sample(pcm: &Pcm, at: f64) -> [f32; 2] {
    let n = pcm.frames() as i64;
    let i = at.floor() as i64;
    let t = (at - i as f64) as f32;
    let tap = |k: i64| -> [f32; 2] {
        let k = k.clamp(0, n - 1) as usize;
        let c = usize::from(pcm.channels.max(1));
        let l = pcm.samples.get(k * c).copied().unwrap_or(0.0);
        [l, if c > 1 { pcm.samples.get(k * c + 1).copied().unwrap_or(l) } else { l }]
    };
    let (p0, p1, p2, p3) = (tap(i - 1), tap(i), tap(i + 1), tap(i + 2));
    let mut out = [0.0; 2];
    for c in 0..2 {
        out[c] = p1[c] + 0.5 * t * (p2[c] - p0[c] + t * (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c] + t * (3.0 * (p1[c] - p2[c]) + p3[c] - p0[c])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(secs: f32, rate: u32) -> Arc<Pcm> {
        Arc::new(Pcm::new(rate, 1, (0..(secs * rate as f32) as usize).map(|i| (i as f32 * 0.05).sin() * 0.5).collect()))
    }

    fn run(bed: &mut Bed, frames: usize) -> Vec<f32> {
        let mut out = vec![[0.0; 2]; frames];
        bed.add(&mut out);
        out.iter().map(|f| f[0]).collect()
    }

    #[test]
    fn fades_in_goes_round_and_keeps_its_place_when_paused() {
        let mut bed = Bed::new();
        bed.set_rate(48_000);
        bed.load(Some(tone(5.0, 32_000)));
        assert!(!bed.sounding());
        bed.play(true, 1.0);
        assert!(bed.sounding());
        let first = run(&mut bed, 4_800);
        assert!(first[0].abs() < 0.01 && first.iter().map(|v| v.abs()).fold(0.0, f32::max) < 0.1, "starts from silence");
        run(&mut bed, 48_000);
        let loud = run(&mut bed, 4_800).iter().map(|v| v.abs()).fold(0.0, f32::max);
        assert!(loud > 0.4, "{loud}");
        // Longer than the track: it goes round.
        let long = run(&mut bed, 48_000 * 12);
        assert!(long.iter().all(|v| v.is_finite() && v.abs() <= 0.75));
        assert!(bed.seconds() < 5.0);
        bed.play(false, 0.5);
        run(&mut bed, 48_000);
        assert!(!bed.sounding());
        let at = bed.seconds();
        assert!(run(&mut bed, 4_800).iter().all(|v| *v == 0.0));
        assert_eq!(bed.seconds(), at, "waits where it stopped");
    }

    #[test]
    fn ducking_is_quick_and_comes_back() {
        let mut bed = Bed::new();
        bed.set_rate(48_000);
        bed.load(Some(tone(10.0, 48_000)));
        bed.play(true, 0.0);
        run(&mut bed, 4_800);
        bed.duck(true);
        run(&mut bed, 48_000 / 2);
        assert!(!bed.sounding());
        bed.duck(false);
        run(&mut bed, 48_000);
        let loud = run(&mut bed, 4_800).iter().map(|v| v.abs()).fold(0.0, f32::max);
        assert!(loud > 0.4);
    }

    #[test]
    fn the_seam_of_a_loop_has_no_jump() {
        let mut bed = Bed::new();
        bed.set_rate(48_000);
        bed.load(Some(tone(6.0, 48_000)));
        bed.play(true, 0.0);
        let out = run(&mut bed, 48_000 * 14);
        let steepest = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(steepest < 0.1, "{steepest}");
    }

    #[test]
    fn short_or_missing_tracks_stay_silent() {
        let mut bed = Bed::new();
        bed.set_rate(48_000);
        bed.play(true, 0.0);
        assert!(!bed.sounding());
        assert!(run(&mut bed, 100).iter().all(|v| *v == 0.0));
        bed.load(Some(Arc::new(Pcm::new(48_000, 2, vec![0.5; 20]))));
        assert!(run(&mut bed, 100).iter().all(|v| *v == 0.0));
    }
}

//! Keeps many notes at once from clipping.

use audio::mix::limiter::gain_for;

/// Frames the sound is held back so that the gain can be down before a peak arrives: 1.3 ms at
/// 48 kHz.
pub const AHEAD: usize = 64;
/// Share of the missing gain that comes back every frame: about a tenth of a second.
const BACK: f32 = 0.000_25;

/// A delay of [`AHEAD`] frames with a gain that follows the peaks in it. Quiet sound passes as
/// it is, only later.
pub struct Limiter {
    held: [[f32; 2]; AHEAD],
    gains: [f32; AHEAD],
    /// Sum of `gains`, kept up to date and made anew once a round, so that it cannot drift.
    sum: f32,
    at: usize,
    gain: f32,
    /// Frames since the gain last went down.
    since: usize,
    /// Frames until everything that went in has come out.
    inside: usize,
}

impl Limiter {
    pub fn new() -> Self {
        Self { held: [[0.0; 2]; AHEAD], gains: [1.0; AHEAD], sum: AHEAD as f32, at: 0, gain: 1.0, since: 0, inside: 0 }
    }

    pub fn empty(&self) -> bool {
        self.inside == 0
    }

    pub fn run(&mut self, out: &mut [[f32; 2]]) {
        for f in out {
            let need = gain_for(f[0].abs().max(f[1].abs()));
            // A peak that is only a little lower than the last one has to keep the gain down too,
            // or it would have come back too far by the time that peak leaves.
            let near = self.gain + (1.0 - self.gain) * BACK * AHEAD as f32;
            if need <= near && need < 1.0 {
                self.gain = self.gain.min(need);
                self.since = 0;
            } else {
                self.since += 1;
                // The peak that asked for this gain has to leave first.
                if self.since >= AHEAD {
                    self.gain = need.min(self.gain + (1.0 - self.gain) * BACK);
                }
            }
            self.inside = if *f == [0.0; 2] { self.inside.saturating_sub(1) } else { AHEAD };
            let late = std::mem::replace(&mut self.held[self.at], *f);
            self.sum += self.gain - self.gains[self.at];
            self.gains[self.at] = self.gain;
            self.at = (self.at + 1) % AHEAD;
            if self.at == 0 {
                self.sum = self.gains.iter().sum();
            }
            let g = (self.sum / AHEAD as f32).min(1.0);
            *f = late.map(|v| v * g);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_sound_is_only_late() {
        let mut l = Limiter::new();
        let sound: Vec<[f32; 2]> = (0..1_000).map(|i| [(i as f32 * 0.05).sin() * 0.6; 2]).collect();
        let mut out = sound.clone();
        l.run(&mut out);
        assert!(out[AHEAD..].iter().zip(&sound).all(|(a, b)| (a[0] - b[0]).abs() < 1e-6));
        assert!(!l.empty());
        l.run(&mut [[0.0; 2]; AHEAD]);
        assert!(l.empty());
    }

    #[test]
    fn nothing_passes_full_scale() {
        let mut l = Limiter::new();
        let mut seed = 1u32;
        let mut out: Vec<[f32; 2]> = (0..60_000)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let burst = if i / 5_000 % 2 == 0 { 6.0 } else { 0.3 };
                [(i as f32 * 0.03).sin() * burst + (seed >> 8) as f32 / 2e7; 2]
            })
            .collect();
        l.run(&mut out);
        let peak = out.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
        assert!(peak < 1.0 && peak > 0.9, "{peak}");
    }
}

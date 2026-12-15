//! Biquad filters (RBJ audio EQ cookbook), one-pole smoothers and helpers.

use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    LowPass,
    HighPass,
    BandPass,
    Peak,
    LowShelf,
    HighShelf,
}

/// Normalised biquad coefficients.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Default for Coefs {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

impl Coefs {
    /// `freq` in Hz, `q` > 0, `gain_db` for peak/shelf shapes.
    pub fn new(shape: Shape, sr: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let freq = freq.clamp(10.0, sr * 0.49);
        let q = q.max(0.05);
        let w0 = 2.0 * PI * freq / sr;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a = 10f32.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::LowPass => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Shape::HighPass => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Shape::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Shape::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            Shape::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            Shape::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// How much louder a tone of `freq` gets, as a factor. For drawing curves.
    pub fn magnitude(&self, sr: f32, freq: f32) -> f32 {
        let w = 2.0 * PI * freq / sr;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-20)).sqrt()
    }
}

/// Stereo biquad, transposed direct form II.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    pub c: Coefs,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Biquad {
    #[inline]
    pub fn run(&mut self, ch: usize, x: f32) -> f32 {
        let c = &self.c;
        let y = c.b0 * x + self.z1[ch];
        self.z1[ch] = c.b1 * x - c.a1 * y + self.z2[ch];
        self.z2[ch] = c.b2 * x - c.a2 * y;
        // Flush denormals and recover from blow-ups.
        if !y.is_finite() {
            self.reset();
            return 0.0;
        }
        y
    }

    pub fn process(&mut self, buf: &mut [[f32; 2]]) {
        for f in buf {
            f[0] = self.run(0, f[0]);
            f[1] = self.run(1, f[1]);
        }
    }

    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }
}

/// One-pole low-pass (for tone controls and damping).
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePole {
    a: f32,
    z: [f32; 2],
}

impl OnePole {
    pub fn set(&mut self, sr: f32, freq: f32) {
        self.a = (-2.0 * PI * freq.clamp(10.0, sr * 0.49) / sr).exp();
    }

    #[inline]
    pub fn run(&mut self, ch: usize, x: f32) -> f32 {
        self.z[ch] = x * (1.0 - self.a) + self.z[ch] * self.a;
        self.z[ch]
    }

    pub fn reset(&mut self) {
        self.z = [0.0; 2];
    }
}

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[cfg(test)]
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookbook_responses() {
        let sr = 48000.0;
        let lp = Coefs::new(Shape::LowPass, sr, 1000.0, 0.707, 0.0);
        assert!((lp.magnitude(sr, 50.0) - 1.0).abs() < 0.01);
        assert!((gain_to_db(lp.magnitude(sr, 1000.0)) + 3.0).abs() < 0.2);
        assert!(lp.magnitude(sr, 10000.0) < 0.02);
        let hp = Coefs::new(Shape::HighPass, sr, 1000.0, 0.707, 0.0);
        assert!(hp.magnitude(sr, 50.0) < 0.01);
        let peak = Coefs::new(Shape::Peak, sr, 2000.0, 1.0, 6.0);
        assert!((gain_to_db(peak.magnitude(sr, 2000.0)) - 6.0).abs() < 0.1);
        let shelf = Coefs::new(Shape::LowShelf, sr, 200.0, 0.707, -12.0);
        assert!((gain_to_db(shelf.magnitude(sr, 20.0)) + 12.0).abs() < 0.5);
        assert!(gain_to_db(shelf.magnitude(sr, 10000.0)).abs() < 0.2);
    }
}

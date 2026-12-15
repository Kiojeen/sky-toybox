//! Keeps the sum of the clips below full scale.
//!
//! The gain at a moment depends only on the sound within 40 ms of it, never on what was asked
//! for before, so every range of a film comes out the same however it is cut into blocks.

/// Frames that share one gain value; the gain moves in a straight line between cells.
pub const CELL: i64 = 32;
/// Cells the limiter looks ahead and back (20 ms).
const REACH: i64 = 30;
/// Cells of context a gain needs on each side.
pub const CONTEXT: i64 = 2 * REACH - 1;
/// Sound below this passes untouched.
const KNEE: f32 = 0.708;
/// Nothing gets louder than this (-0.1 dB), so 16-bit and lossy encoders keep headroom.
pub const CEILING: f32 = 0.988;

/// Where the curve really ends. Averaging some sixty gains in `f32` can round up by a few parts
/// in ten million, which must not pass the ceiling.
const AIM: f32 = CEILING * (1.0 - 4e-6);

/// Gain that brings a peak under the ceiling along a soft curve.
pub fn gain_for(peak: f32) -> f32 {
    if peak <= KNEE {
        return 1.0;
    }
    let room = AIM - KNEE;
    (KNEE + room * ((peak - KNEE) / room).tanh()) / peak
}

/// Weights of the moving average that rounds off the gain: a raised cosine over `2 * REACH - 1`
/// cells.
pub struct Limiter {
    weights: Vec<f32>,
    need: Vec<f32>,
    env: Vec<f32>,
}

impl Limiter {
    /// `cells` is the most cells one call can span, context included.
    pub fn new(cells: usize) -> Self {
        let n = (2 * REACH - 1) as usize;
        let w: Vec<f64> = (0..n).map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * (i + 1) as f64 / (n + 1) as f64).cos()).collect();
        let sum: f64 = w.iter().sum();
        Self {
            weights: w.iter().map(|w| (w / sum) as f32).collect(),
            need: Vec::with_capacity(cells),
            env: Vec::with_capacity(cells),
        }
    }

    /// Writes `out`, the frames from `skip` on inside the cells that start `CONTEXT` cells into
    /// `raw`. `raw` covers those cells, one more, and `CONTEXT` on each side.
    pub fn run(&mut self, raw: &[[f32; 2]], skip: usize, out: &mut [[f32; 2]]) {
        let cell = CELL as usize;
        let reach = REACH as usize;
        self.need.clear();
        self.need.extend(raw.chunks_exact(cell).map(|c| gain_for(c.iter().fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs())))));
        let first = CONTEXT as usize * cell + skip;
        out.copy_from_slice(&raw[first..first + out.len()]);
        if self.need.iter().all(|g| *g == 1.0) {
            return;
        }
        // The lowest gain within reach of each cell.
        self.env.clear();
        self.env.extend((reach..self.need.len() - reach).map(|i| self.need[i - reach..=i + reach].iter().fold(1.0f32, |m, g| m.min(*g))));
        let smooth = |i: usize| {
            let w = &self.env[i..i + self.weights.len()];
            // Exactly one where nothing is near, whatever else this block holds.
            if w.iter().all(|g| *g == 1.0) { 1.0 } else { w.iter().zip(&self.weights).map(|(g, w)| g * w).sum() }
        };
        let (mut at, mut ends) = (usize::MAX, [1.0f32; 2]);
        for (n, f) in out.iter_mut().enumerate() {
            let pos = skip + n;
            let c = pos / cell;
            if c != at {
                ends = if at != usize::MAX && c == at + 1 { [ends[1], smooth(c + 1)] } else { [smooth(c), smooth(c + 1)] };
                at = c;
            }
            let g = ends[0] + (ends[1] - ends[0]) * ((pos % cell) as f32 / cell as f32);
            f[0] *= g;
            f[1] *= g;
        }
    }
}

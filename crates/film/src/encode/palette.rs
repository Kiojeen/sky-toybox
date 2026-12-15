//! Reduces a picture to 255 colours for GIF, and mixes those colours in a fixed pattern to
//! stand in for the ones between them.
//!
//! The pattern depends only on a pixel's colour and place, so still parts of a film stay still.
//! Error-diffusing dithers crawl from frame to frame and make much larger files.

/// Colours in a palette. The 256th index means "leave this pixel as it is".
pub(super) const COLOURS: usize = 255;
pub(super) const CLEAR: u8 = 255;

/// The eye is most sensitive to green and least to blue.
const WEIGHTS: [i32; 3] = [3, 6, 2];

/// Colours are counted in cells of 5 bits a channel.
const CELLS: usize = 1 << 15;
/// Mixes are worked out for cells of 6 bits a channel.
const MIX_CELLS: usize = 1 << 18;
/// Pixels in the repeating pattern, 4×4.
const MIX: usize = 16;
/// Share of the error passed on while building a mix. Below 1 trades a little accuracy for
/// less visible grain.
const CARRY: i32 = 12; // sixteenths

/// Order in which the 16 places of the pattern fill up (Bayer's matrix).
const PATTERN: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

struct Cell {
    mean: [i32; 3],
    count: u64,
}

/// A palette laid out for a fast search of the nearest colour.
struct Palette {
    colours: Vec<[u8; 3]>,
    planes: [[i32; 256]; 3],
}

impl Palette {
    fn new(colours: Vec<[u8; 3]>) -> Self {
        // Unused places hold a colour too far away to be picked.
        let mut planes = [[4096; 256]; 3];
        for (i, c) in colours.iter().enumerate().take(COLOURS) {
            for k in 0..3 {
                planes[k][i] = i32::from(c[k]);
            }
        }
        Self { colours, planes }
    }

    /// Index of the nearest colour and its weighted squared distance.
    fn nearest(&self, c: [i32; 3]) -> (u8, i32) {
        let mut d = [0i32; 256];
        for k in 0..3 {
            for (d, p) in d.iter_mut().zip(&self.planes[k]) {
                *d += (p - c[k]) * (p - c[k]) * WEIGHTS[k];
            }
        }
        let least = d.iter().copied().fold(i32::MAX, i32::min);
        let at = d.iter().position(|&x| x == least).unwrap_or(0);
        (at as u8, least)
    }
}

/// Carries the palette from frame to frame, replacing it only when the picture has moved on.
/// Changing it on every frame would make flat areas shimmer.
pub(super) struct Quantiser {
    palette: Palette,
    /// Mean error when the palette was made; `None` before the first.
    fitted: Option<f64>,
    /// For each colour cell, the palette colours that mix to it, dark to light.
    /// `CLEAR` in the first place marks a cell not worked out yet.
    mixes: Vec<[u8; MIX]>,
}

impl Quantiser {
    pub fn new() -> Self {
        Self {
            palette: Palette::new(vec![[0; 3]]),
            fitted: None,
            mixes: vec![[CLEAR; MIX]; MIX_CELLS],
        }
    }

    pub fn colours(&self) -> &[[u8; 3]] {
        &self.palette.colours
    }

    /// Makes sure the palette suits this picture.
    pub fn look_at(&mut self, rgba: &[u8]) {
        let cells = count(rgba);
        if cells.is_empty() {
            return;
        }
        if let Some(fitted) = self.fitted {
            let (mean, missed) = self.error(&cells);
            // `missed` catches a small new object that barely moves the mean.
            if mean <= fitted * 1.5 + 12.0 && missed < 0.002 {
                return;
            }
        }
        self.palette = Palette::new(refine(&cells, choose(&cells)));
        self.fitted = Some(self.error(&cells).0);
        self.mixes.fill([CLEAR; MIX]);
    }

    /// Mean squared error, and the share of pixels whose colour the palette lacks.
    fn error(&self, cells: &[Cell]) -> (f64, f64) {
        /// Weighted squared distance of about 24 steps in every channel.
        const FAR: i32 = 24 * 24 * 11;
        let (mut sum, mut far, mut total) = (0.0, 0, 0);
        for cell in cells {
            let d = self.palette.nearest(cell.mean).1;
            sum += f64::from(d) * cell.count as f64;
            far += if d > FAR { cell.count } else { 0 };
            total += cell.count;
        }
        (sum / total as f64, far as f64 / total as f64)
    }

    /// The palette index for a pixel of this colour at this place.
    #[inline]
    pub fn index(&mut self, px: &[u8], x: usize, y: usize) -> u8 {
        // The two lowest bits are also spread over a pattern, turned so it does not line up
        // with the other one; otherwise slow gradients would show the cells as steps.
        let nudge = PATTERN[x & 3][(y + 1) & 3] >> 2;
        let c = [px[0], px[1], px[2]].map(|v| usize::from(v.saturating_add(nudge) >> 2));
        let cell = c[0] << 12 | c[1] << 6 | c[2];
        if self.mixes[cell][0] == CLEAR {
            self.mixes[cell] = self.mix(c.map(|v| (v << 2 | v >> 4) as i32));
        }
        self.mixes[cell][usize::from(PATTERN[y & 3][x & 3])]
    }

    /// Sixteen palette colours whose average comes close to `want` (after Joel Yliluoma and
    /// Thomas Knoll): each pick makes up for the error of those before it.
    fn mix(&self, want: [i32; 3]) -> [u8; MIX] {
        let mut picks = [0; MIX];
        let mut owed = [0; 3];
        for pick in &mut picks {
            let aim = [0, 1, 2].map(|k| (want[k] + owed[k] * CARRY / 16).clamp(-128, 383));
            *pick = self.palette.nearest(aim).0;
            let got = self.palette.colours[usize::from(*pick)];
            for k in 0..3 {
                owed[k] += want[k] - i32::from(got[k]);
            }
        }
        picks.sort_by_key(|&i| (light(self.palette.colours[usize::from(i)]), i));
        picks
    }
}

fn light(c: [u8; 3]) -> u32 {
    u32::from(c[0]) * 3 + u32::from(c[1]) * 6 + u32::from(c[2])
}

/// Counts colours, leaving out see-through pixels.
fn count(rgba: &[u8]) -> Vec<Cell> {
    let mut sums = vec![[0u64; 4]; CELLS];
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128) {
        let at = usize::from(p[0] >> 3) << 10 | usize::from(p[1] >> 3) << 5 | usize::from(p[2] >> 3);
        let s = &mut sums[at];
        s[0] += u64::from(p[0]);
        s[1] += u64::from(p[1]);
        s[2] += u64::from(p[2]);
        s[3] += 1;
    }
    sums.into_iter()
        .filter(|s| s[3] > 0)
        .map(|s| Cell { mean: [0, 1, 2].map(|k| ((s[k] + s[3] / 2) / s[3]) as i32), count: s[3] })
        .collect()
}

/// A set of colours, its weighted spread along the widest channel, and that channel.
struct Bin<'a> {
    cells: Vec<&'a Cell>,
    mean: [f64; 3],
    spread: f64,
    axis: usize,
}

impl<'a> Bin<'a> {
    fn new(cells: Vec<&'a Cell>) -> Self {
        let mut n = 0.0;
        let (mut sum, mut squares) = ([0.0; 3], [0.0; 3]);
        for c in &cells {
            let count = c.count as f64;
            n += count;
            for k in 0..3 {
                let v = f64::from(c.mean[k]);
                sum[k] += v * count;
                squares[k] += v * v * count;
            }
        }
        let mean = sum.map(|s| s / n);
        let spreads = [0, 1, 2].map(|k| (squares[k] - sum[k] * mean[k]) * f64::from(WEIGHTS[k]));
        let axis = (0..3).fold(0, |best, k| if spreads[k] > spreads[best] { k } else { best });
        Self { spread: if cells.len() > 1 { spreads[axis] } else { 0.0 }, cells, mean, axis }
    }
}

/// Splits the colours, always where the spread is largest, until there are enough bins.
fn choose(cells: &[Cell]) -> Vec<[u8; 3]> {
    let mut bins = vec![Bin::new(cells.iter().collect())];
    while bins.len() < COLOURS {
        let widest = (0..bins.len()).fold(0, |b, i| if bins[i].spread > bins[b].spread { i } else { b });
        if bins[widest].spread <= 0.0 {
            break;
        }
        let Bin { cells, mean, axis, .. } = bins.swap_remove(widest);
        let (low, high): (Vec<&Cell>, Vec<&Cell>) =
            cells.into_iter().partition(|c| f64::from(c.mean[axis]) <= mean[axis]);
        // The mean lies strictly between two different values, so neither half is empty.
        bins.push(Bin::new(low));
        bins.push(Bin::new(high));
    }
    bins.iter().map(|b| b.mean.map(|v| v.round() as u8)).collect()
}

/// Moves each colour to the middle of the pixels that use it, twice.
fn refine(cells: &[Cell], mut colours: Vec<[u8; 3]>) -> Vec<[u8; 3]> {
    for _ in 0..2 {
        let palette = Palette::new(colours);
        let mut sums = vec![[0i64; 4]; palette.colours.len()];
        for cell in cells {
            let s = &mut sums[usize::from(palette.nearest(cell.mean).0)];
            let count = cell.count as i64;
            for (sum, &v) in s.iter_mut().zip(&cell.mean) {
                *sum += i64::from(v) * count;
            }
            s[3] += count;
        }
        colours = palette.colours;
        for (c, s) in colours.iter_mut().zip(&sums) {
            if s[3] > 0 {
                *c = [0, 1, 2].map(|k| ((s[k] + s[3] / 2) / s[3]) as u8);
            }
        }
    }
    colours
}

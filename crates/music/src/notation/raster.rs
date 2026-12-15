//! Filled outlines as coverage, for the screen and for pictures.

use super::glyph::{Glyph, SPACE, Seg};

/// Sample rows to a pixel.
const ROWS: u32 = 8;
/// Straight pieces a curve is drawn with.
const STEPS: u32 = 12;

/// A closed outline of one or more contours, in pixels.
#[derive(Clone, Debug, Default)]
pub struct Outline {
    edges: Vec<[f32; 4]>,
    start: (f32, f32),
    at: (f32, f32),
}

impl Outline {
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = (x, y);
        self.at = (x, y);
    }

    pub fn line_to(&mut self, x: f32, y: f32) {
        self.edges.push([self.at.0, self.at.1, x, y]);
        self.at = (x, y);
    }

    pub fn curve_to(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32)) {
        let from = self.at;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let mix = |p: f32, q: f32, r: f32, s: f32| u * u * u * p + 3.0 * u * u * t * q + 3.0 * u * t * t * r + t * t * t * s;
            self.line_to(mix(from.0, a.0, b.0, c.0), mix(from.1, a.1, b.1, c.1));
        }
    }

    pub fn close(&mut self) {
        if self.at != self.start {
            self.line_to(self.start.0, self.start.1);
        }
    }

    /// How much of every pixel of a `w` by `h` picture is inside, by the nonzero rule.
    pub fn coverage(&mut self, w: usize, h: usize) -> Vec<u8> {
        self.close();
        let mut out = vec![0.0f32; w * h];
        let mut cuts: Vec<(f32, i32)> = Vec::new();
        for row in 0..h {
            for sub in 0..ROWS {
                let y = row as f32 + (sub as f32 + 0.5) / ROWS as f32;
                cuts.clear();
                for &[x0, y0, x1, y1] in &self.edges {
                    if (y0 <= y && y < y1) || (y1 <= y && y < y0) {
                        cuts.push((x0 + (x1 - x0) * (y - y0) / (y1 - y0), if y1 > y0 { 1 } else { -1 }));
                    }
                }
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (mut inside, mut from) = (0, 0.0);
                for &(x, turn) in &cuts {
                    if inside == 0 {
                        from = x;
                    }
                    inside += turn;
                    if inside == 0 {
                        span(&mut out[row * w..(row + 1) * w], from, x);
                    }
                }
            }
        }
        out.into_iter().map(|v| (v / ROWS as f32 * 255.0).round().clamp(0.0, 255.0) as u8).collect()
    }
}

/// Adds a stretch of one sample row, with the parts of the pixels at its ends.
fn span(row: &mut [f32], from: f32, to: f32) {
    let (from, to) = (from.max(0.0), to.min(row.len() as f32));
    if to <= from {
        return;
    }
    let (a, b) = (from as usize, (to as usize).min(row.len() - 1));
    if a == b {
        row[a] += to - from;
        return;
    }
    row[a] += a as f32 + 1.0 - from;
    for v in &mut row[a + 1..b] {
        *v += 1.0;
    }
    row[b] += to - b as f32;
}

/// A symbol as a picture of how much of each pixel it covers.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    /// Pixels from the symbol's origin to the picture's top left corner.
    pub left: i32,
    pub top: i32,
    pub cover: Vec<u8>,
}

/// A symbol with `sx` by `sy` pixels to a staff space.
pub fn mask(glyph: &Glyph, sx: f32, sy: f32) -> Mask {
    let (kx, ky) = (sx / SPACE, sy / SPACE);
    let [l, t, r, b] = glyph.bounds.map(f32::from);
    let (left, top) = ((l * kx).floor() as i32 - 1, (t * ky).floor() as i32 - 1);
    // No symbol of a page is anywhere near this large.
    let size = |from: i32, to: f32| ((to.ceil() as i32 + 1 - from).max(1) as usize).min(2048);
    let (w, h) = (size(left, r * kx), size(top, b * ky));
    let to = |x: i16, y: i16| (f32::from(x) * kx - left as f32, f32::from(y) * ky - top as f32);
    let mut o = Outline::default();
    for seg in glyph.path {
        match *seg {
            Seg::M(x, y) => {
                let p = to(x, y);
                o.move_to(p.0, p.1);
            }
            Seg::L(x, y) => {
                let p = to(x, y);
                o.line_to(p.0, p.1);
            }
            Seg::C(a, b, c, d, x, y) => o.curve_to(to(a, b), to(c, d), to(x, y)),
            Seg::Z => o.close(),
        }
    }
    Mask { w, h, left, top, cover: o.coverage(w, h) }
}

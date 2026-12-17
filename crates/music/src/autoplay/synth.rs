//! Pictures made by the tests: a scene, and keys drawn on it as the game draws them. They are made
//! of numbers and of nothing from the game.

use crate::{Face, Pad};
use input::Frame;

/// Numbers that are always the same, for pictures that are always the same.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as u32 % n.max(1)
    }
}

/// Something like a game scene: a slope of colour, speckle, and blocks of other colours.
pub(crate) fn scene(w: u32, h: u32, seed: u64) -> Frame {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (a, b) = ([60 + rng.below(100) as i32, 60 + rng.below(100) as i32, 60 + rng.below(100) as i32], [60 + rng.below(140) as i32, 60 + rng.below(140) as i32, 60 + rng.below(140) as i32]);
    let mut f = Frame::filled(w, h, [0; 3]);
    for y in 0..h {
        for x in 0..w {
            let t = (x + y) as f32 / (w + h) as f32;
            let mut px = [0u8; 3];
            for c in 0..3 {
                px[c] = ((a[c] as f32 + (b[c] - a[c]) as f32 * t) as i32 + rng.below(13) as i32 - 6).clamp(0, 255) as u8;
            }
            f.put(x, y, px);
        }
    }
    for _ in 0..30 {
        let (bw, bh, bx, by) = (8 + rng.below(50), 8 + rng.below(50), rng.below(w), rng.below(h));
        let ink = [rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8];
        block(&mut f, bx, by, bw, bh, ink);
    }
    f
}

pub(crate) fn block(f: &mut Frame, x: u32, y: u32, w: u32, h: u32, ink: [u8; 3]) {
    for yy in y..(y + h).min(f.height) {
        for xx in x..(x + w).min(f.width) {
            f.put(xx, yy, ink);
        }
    }
}

fn blend(f: &mut Frame, x: i32, y: i32, ink: [u8; 3], alpha: f32) {
    if x >= 0 && y >= 0 {
        let old = f.at(x as u32, y as u32);
        f.put(x as u32, y as u32, [0, 1, 2].map(|c| (f32::from(old[c]) * (1.0 - alpha) + f32::from(ink[c]) * alpha) as u8));
    }
}

/// The keys of a pad as the game draws them: translucent circles, diamonds, or both, with a line
/// round them. `at` is the middle of the first key and `pitch` the distance between keys.
pub(crate) fn keys(f: &mut Frame, pad: Pad, at: (i32, i32), pitch: i32, r: i32, ink: [u8; 3]) {
    for key in 0..pad.keys() {
        let (row, col) = pad.place(key);
        let (cx, cy) = (at.0 + col as i32 * pitch, at.1 + row as i32 * pitch);
        let face = pad.face(key);
        for dy in -(2 * r)..=2 * r {
            for dx in -(2 * r)..=2 * r {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                let diamond = (dx.abs() + dy.abs()) as f32;
                let (inside, line) = match face {
                    Face::Circle => (d < r as f32, (d - r as f32).abs() < 1.5),
                    Face::Diamond => (diamond < r as f32 * 1.3, (diamond - r as f32 * 1.3).abs() < 1.5),
                    Face::Both => (diamond < r as f32 * 1.3, (d - r as f32 * 0.74).abs() < 1.5 || (diamond - r as f32 * 1.3).abs() < 1.5),
                };
                if line {
                    blend(f, cx + dx, cy + dy, ink, 0.9);
                } else if inside {
                    blend(f, cx + dx, cy + dy, ink, 0.3);
                }
            }
        }
    }
}

pub(crate) const WHITE: [u8; 3] = [255, 255, 255];
pub(crate) const AT: (i32, i32) = (150, 100);
/// Between the middles of keys. The game leaves room between them, as the app's own pad does.
pub(crate) const PITCH: i32 = 80;
pub(crate) const COLUMN: u32 = PITCH as u32;

pub(crate) fn pair(pad: Pad, seed: u64) -> (Frame, Frame) {
    let hidden = scene(640, 360, seed);
    let mut shown = hidden.clone();
    keys(&mut shown, pad, AT, PITCH, 24, WHITE);
    (shown, hidden)
}


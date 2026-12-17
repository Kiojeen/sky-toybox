//! Whether the instrument's keys are on the screen.
//!
//! The method is deliberately plain and learns the game's look from the user instead of knowing it.
//! In **learning** the user shows the instrument and the app takes a picture, then the user hides it
//! and the app takes another. What changed between them is the keys: shapes that lie in rows and
//! columns. Each one is kept as the set of its pixels, with how much brighter or darker than its
//! surroundings it was.
//!
//! **Looking** takes a picture of just the area around the keys and asks of each key whether those
//! pixels still stand out from their surroundings in the same way: their mean differs by at least
//! a third as much as it did, and most of them are on the same side. The scene behind may be anything,
//! as the test is against the pixels right next to the key. When two thirds of the keys
//! pass, the instrument is shown; when a fifth or fewer do, it is not; in between something covers
//! a part of it.
//!
//! What it cannot tell: another picture that happens to have the same shapes at the same places,
//! and a game window that moved or changed size since learning. Both are why the user can learn
//! again at any time, and why the first is very unlikely.

use crate::Pad;
use input::{Area, Frame};
use serde::{Deserialize, Serialize};

/// Least change of a colour between the two pictures for a pixel to count as part of a key.
const CHANGE: u8 = 24;
/// Pixels apart that two changed pixels may be to belong to the same key.
const JOIN: usize = 3;
/// Smallest a key may be, in pixels across.
const SMALLEST: usize = 10;
/// How far from a key the pixels lie that it is compared with: from the near to the far edge.
const NEAR: usize = 3;
const FAR: usize = 7;
/// Least difference in brightness of a key from its surroundings, on a scale to 255, to be learnt.
const FAINTEST: f32 = 8.0;
/// A key is there when it differs from its surroundings by this share of what it did when learnt
/// (white over a bright scene is fainter than over a dark one),
/// and by at least this much.
const SHARE: f32 = 0.3;
const LEAST: f32 = 5.0;
/// ... and this share of its pixels stand out by a quarter of what it did.
const MOST_SIDE: f32 = 0.6;
const QUARTER: f32 = 0.25;
/// The share of keys that shows the instrument, and the share at or under which it is gone. In
/// pictures made to be hard, a scene without keys passes at most 2 of 15 keys and one with them
/// at least 11.
const SHOWN: (usize, usize) = (2, 3);
const GONE: (usize, usize) = (1, 5);
/// Widest and tallest a key is taken to be.
const LARGEST: usize = 400;

/// What a look found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Shown,
    /// Some keys are there and others not: something is in front of them.
    Partly,
    Hidden,
}

/// A key, remembered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Top left, in pixels of the desktop picture.
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
    /// The pixels that belong to the key, row by row, four to a digit.
    pub mask: String,
    /// How much brighter the key was than its surroundings; below 0 when it was darker.
    pub contrast: f32,
}

/// The keys of one instrument and where they lie on the screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    /// Size of the picture they were learnt from, to see that the screen is still the same.
    pub screen: (u32, u32),
    /// In the order of the pad's keys.
    pub cells: Vec<Cell>,
}

impl Calibration {
    /// Whether this is for a pad of that kind and holds nothing that would break reading it.
    pub fn check(&self, pad: Pad) -> Result<(), String> {
        if self.cells.len() != pad.keys() {
            return Err(format!("It was learnt for {} keys", self.cells.len()));
        }
        for c in &self.cells {
            let (w, h) = (usize::from(c.w), usize::from(c.h));
            if w == 0 || h == 0 || w > LARGEST || h > LARGEST || c.mask.len() != (w * h).div_ceil(4) || !c.mask.bytes().all(|b| b.is_ascii_hexdigit()) || !c.contrast.is_finite() {
                return Err("It is damaged".into());
            }
        }
        Ok(())
    }

    /// Where the keys are, with room around them: what a look needs a picture of.
    pub fn area(&self) -> Area {
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for c in &self.cells {
            x0 = x0.min(c.x);
            y0 = y0.min(c.y);
            x1 = x1.max(c.x + i32::from(c.w));
            y1 = y1.max(c.y + i32::from(c.h));
        }
        if x0 > x1 {
            return Area::default();
        }
        let m = FAR as i32 + 1;
        let (x0, y0) = ((x0 - m).max(0), (y0 - m).max(0));
        Area::new(x0, y0, (x1 + m - x0) as u32, (y1 + m - y0) as u32)
    }
}

// ---- grids of yes and no ----

#[derive(Clone)]
struct Grid {
    w: usize,
    h: usize,
    on: Vec<bool>,
}

impl Grid {
    fn new(w: usize, h: usize) -> Self {
        Self { w, h, on: vec![false; w * h] }
    }

    fn get(&self, x: usize, y: usize) -> bool {
        self.on[y * self.w + x]
    }

    /// Everything within `r` pixels in a square, in two passes with running sums.
    fn grow(&self, r: usize) -> Grid {
        let (w, h) = (self.w, self.h);
        let mut rows = Grid::new(w, h);
        let mut sum = vec![0u32; w.max(h) + 1];
        for y in 0..h {
            for x in 0..w {
                sum[x + 1] = sum[x] + u32::from(self.on[y * w + x]);
            }
            for x in 0..w {
                rows.on[y * w + x] = sum[(x + r + 1).min(w)] > sum[x.saturating_sub(r)];
            }
        }
        let mut out = Grid::new(w, h);
        for x in 0..w {
            for y in 0..h {
                sum[y + 1] = sum[y] + u32::from(rows.on[y * w + x]);
            }
            for y in 0..h {
                out.on[y * w + x] = sum[(y + r + 1).min(h)] > sum[y.saturating_sub(r)];
            }
        }
        out
    }

    /// Without pixels that have fewer than two neighbours: dust, which a screen is full of.
    fn without_dust(&self) -> Grid {
        let mut out = Grid::new(self.w, self.h);
        for y in 0..self.h {
            for x in 0..self.w {
                if !self.get(x, y) {
                    continue;
                }
                let mut n = 0;
                for yy in y.saturating_sub(1)..(y + 2).min(self.h) {
                    for xx in x.saturating_sub(1)..(x + 2).min(self.w) {
                        n += usize::from((xx, yy) != (x, y) && self.get(xx, yy));
                    }
                }
                out.on[y * self.w + x] = n >= 2;
            }
        }
        out
    }

    /// The boxes round the groups of connected pixels, each from its first to its last pixel.
    fn blobs(&self) -> Vec<[usize; 4]> {
        let mut seen = vec![false; self.on.len()];
        let mut out = Vec::new();
        let mut stack = Vec::new();
        for start in 0..self.on.len() {
            if !self.on[start] || seen[start] {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
            seen[start] = true;
            stack.push(start);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % self.w, i / self.w);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                let near = [(x > 0).then(|| i - 1), (x + 1 < self.w).then(|| i + 1), (y > 0).then(|| i - self.w), (y + 1 < self.h).then(|| i + self.w)];
                for j in near.into_iter().flatten() {
                    if self.on[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
            out.push([x0, y0, x1, y1]);
        }
        out
    }
}

fn encode(bits: &[bool]) -> String {
    bits.chunks(4).map(|c| char::from_digit(c.iter().enumerate().fold(0, |n, (i, b)| n | (u32::from(*b) << i)), 16).unwrap_or('0')).collect()
}

fn decode(text: &str, n: usize) -> Vec<bool> {
    let mut out: Vec<bool> = text.bytes().flat_map(|b| { let d = (b as char).to_digit(16).unwrap_or(0); (0..4).map(move |i| d >> i & 1 == 1) }).collect();
    out.resize(n, false);
    out
}

// ---- learning ----

/// What the keys of an instrument look like, from a picture with them and one without.
///
/// `pad` is the instrument that is shown. The error is a sentence for the user.
pub fn learn(shown: &Frame, hidden: &Frame, pad: Pad) -> Result<Calibration, String> {
    if (shown.width, shown.height, shown.x, shown.y) != (hidden.width, hidden.height, hidden.x, hidden.y) {
        return Err("The two pictures are not of the same part of the screen".into());
    }
    let (w, h) = (shown.width as usize, shown.height as usize);
    let mut changed = Grid::new(w, h);
    for (i, (a, b)) in shown.rgba.chunks_exact(4).zip(hidden.rgba.chunks_exact(4)).enumerate() {
        changed.on[i] = (0..3).any(|c| a[c].abs_diff(b[c]) > CHANGE);
    }
    let pixels = changed.without_dust();
    let found: Vec<[usize; 4]> = pixels.grow(JOIN).blobs();
    // Growing made each box larger by as much on every side.
    let mut boxes: Vec<[usize; 4]> = found.iter().map(|b| [b[0] + JOIN, b[1] + JOIN, (b[2].saturating_sub(JOIN)).max(b[0] + JOIN), (b[3].saturating_sub(JOIN)).max(b[1] + JOIN)]).collect();
    boxes.retain(|b| b[2] >= b[0] + SMALLEST && b[3] >= b[1] + SMALLEST && b[2] - b[0] < (w / 2).min(LARGEST) && b[3] - b[1] < (h / 2).min(LARGEST));
    if boxes.is_empty() {
        return Err("Nothing changed between the pictures. Show the instrument in the first and hide it in the second".into());
    }
    let size = |f: fn(&[usize; 4]) -> usize| {
        let mut v: Vec<usize> = boxes.iter().map(f).collect();
        v.sort_unstable();
        v[v.len() / 2]
    };
    let (mw, mh) = (size(|b| b[2] - b[0]) as f32, size(|b| b[3] - b[1]) as f32);
    boxes.retain(|b| {
        let (bw, bh) = ((b[2] - b[0]) as f32, (b[3] - b[1]) as f32);
        (0.6..=1.6).contains(&(bw / mw)) && (0.6..=1.6).contains(&(bh / mh))
    });
    let keys = pad.keys();
    if boxes.len() != keys {
        return Err(format!("Found {} shapes where the instrument has {keys} keys. Keep everything else on the screen still between the pictures", boxes.len()));
    }

    // Rows from the top, then each row from the left.
    let centre = |b: &[usize; 4]| ((b[0] + b[2]) as f32 / 2.0, (b[1] + b[3]) as f32 / 2.0);
    boxes.sort_by(|a, b| centre(a).1.total_cmp(&centre(b).1));
    let columns = pad.columns();
    let mut rows: Vec<Vec<[usize; 4]>> = boxes.chunks(columns).map(<[_]>::to_vec).collect();
    for r in &mut rows {
        r.sort_by(|a, b| centre(a).0.total_cmp(&centre(b).0));
    }
    let spread = |v: Vec<f32>| v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min);
    let tidy = rows.iter().all(|r| spread(r.iter().map(|b| centre(b).1).collect()) <= 0.4 * mh)
        && rows.windows(2).all(|p| p[1].iter().map(|b| centre(b).1).fold(f32::MAX, f32::min) - p[0].iter().map(|b| centre(b).1).fold(f32::MIN, f32::max) >= 0.8 * mh)
        && (0..columns).all(|c| spread(rows.iter().map(|r| centre(&r[c]).0).collect()) <= 0.4 * mw);
    if !tidy {
        return Err("The shapes that changed do not lie in rows and columns like the keys".into());
    }

    let mut cells = Vec::with_capacity(keys);
    for b in rows.iter().flatten() {
        let (x0, y0) = (b[0].saturating_sub(1), b[1].saturating_sub(1));
        let (x1, y1) = ((b[2] + 1).min(w - 1), (b[3] + 1).min(h - 1));
        let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
        let mut bits = Vec::with_capacity(cw * ch);
        for y in y0..=y1 {
            for x in x0..=x1 {
                bits.push(pixels.get(x, y));
            }
        }
        cells.push(Cell { x: shown.x + x0 as i32, y: shown.y + y0 as i32, w: cw as u16, h: ch as u16, mask: encode(&bits), contrast: 0.0 });
    }
    let mut cal = Calibration { screen: (shown.x as u32 + shown.width, shown.y as u32 + shown.height), cells };
    // How they stood out of what is around them.
    let probe = Probe::build(&cal)?;
    for (cell, p) in cal.cells.iter_mut().zip(&probe.cells) {
        let (glyph, ring) = p.means(shown).ok_or("The keys are too close to the edge of the picture")?;
        cell.contrast = glyph - ring;
        if cell.contrast.abs() < FAINTEST {
            return Err("The keys hardly differ from what is behind them. Check that the first picture had the instrument and the second did not, or try where the scene behind is calmer".into());
        }
    }
    cal.check(pad)?;
    Ok(cal)
}

// ---- looking ----

struct Mark {
    /// Pixels of the key, in the desktop picture.
    glyph: Vec<(i32, i32)>,
    /// And those a little way off it.
    ring: Vec<(i32, i32)>,
    contrast: f32,
}

impl Mark {
    /// Mean brightness of the key and of its surroundings; `None` where the picture does not cover
    /// them.
    fn means(&self, f: &Frame) -> Option<(f32, f32)> {
        let mean = |points: &[(i32, i32)]| {
            let (mut sum, mut n) = (0.0, 0usize);
            for &(x, y) in points {
                let (fx, fy) = (x - f.x, y - f.y);
                if fx >= 0 && fy >= 0 && (fx as u32) < f.width && (fy as u32) < f.height {
                    sum += f.luma(fx as u32, fy as u32);
                    n += 1;
                }
            }
            // Missing more than half means the picture is of something else.
            (n * 2 >= points.len() && n > 0).then(|| sum / n as f32)
        };
        Some((mean(&self.glyph)?, mean(&self.ring)?))
    }

    fn there(&self, f: &Frame) -> bool {
        let Some((glyph, ring)) = self.means(f) else { return false };
        let c = glyph - ring;
        let sign = self.contrast.signum();
        if c * sign < (self.contrast.abs() * SHARE).max(LEAST) {
            return false;
        }
        let bar = self.contrast.abs() * QUARTER;
        let (mut on, mut n) = (0usize, 0usize);
        for &(x, y) in &self.glyph {
            let (fx, fy) = (x - f.x, y - f.y);
            if fx >= 0 && fy >= 0 && (fx as u32) < f.width && (fy as u32) < f.height {
                n += 1;
                on += usize::from((f.luma(fx as u32, fy as u32) - ring) * sign > bar);
            }
        }
        n > 0 && on as f32 >= MOST_SIDE * n as f32
    }
}

/// What a look found, key by key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub there: Vec<bool>,
    pub sight: Sight,
}

/// The keys of an instrument, made ready to be looked for in pictures.
pub struct Probe {
    cells: Vec<Mark>,
    area: Area,
}

impl Probe {
    pub fn new(cal: &Calibration, pad: Pad) -> Result<Probe, String> {
        cal.check(pad)?;
        Probe::build(cal)
    }

    fn build(cal: &Calibration) -> Result<Probe, String> {
        let mut cells = Vec::with_capacity(cal.cells.len());
        for c in &cal.cells {
            let (w, h) = (usize::from(c.w), usize::from(c.h));
            if w == 0 || h == 0 || w > LARGEST || h > LARGEST {
                return Err("It is damaged".into());
            }
            let bits = decode(&c.mask, w * h);
            // The key in a field with room round it for the surroundings.
            let (fw, fh) = (w + 2 * FAR, h + 2 * FAR);
            let mut field = Grid::new(fw, fh);
            for y in 0..h {
                for x in 0..w {
                    field.on[(y + FAR) * fw + x + FAR] = bits[y * w + x];
                }
            }
            let (near, far) = (field.grow(NEAR), field.grow(FAR));
            let at = |x: usize, y: usize| (c.x + x as i32 - FAR as i32, c.y + y as i32 - FAR as i32);
            let mut glyph = Vec::new();
            let mut ring = Vec::new();
            for y in 0..fh {
                for x in 0..fw {
                    let i = y * fw + x;
                    if field.on[i] {
                        glyph.push(at(x, y));
                    } else if far.on[i] && !near.on[i] {
                        ring.push(at(x, y));
                    }
                }
            }
            if glyph.is_empty() || ring.is_empty() {
                return Err("It is damaged".into());
            }
            cells.push(Mark { glyph, ring, contrast: c.contrast });
        }
        Ok(Probe { cells, area: cal.area() })
    }

    /// The part of the screen a look needs.
    pub fn area(&self) -> Area {
        self.area
    }

    pub fn look(&self, frame: &Frame) -> Reading {
        let there: Vec<bool> = self.cells.iter().map(|c| c.there(frame)).collect();
        let (n, total) = (there.iter().filter(|b| **b).count(), there.len());
        let sight = if n * SHOWN.1 >= total * SHOWN.0 {
            Sight::Shown
        } else if n * GONE.1 <= total * GONE.0 {
            Sight::Hidden
        } else {
            Sight::Partly
        };
        Reading { there, sight }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoplay::synth::*;

    fn learnt(pad: Pad) -> Probe {
        let (shown, hidden) = pair(pad, 1);
        Probe::new(&learn(&shown, &hidden, pad).unwrap(), pad).unwrap()
    }

    #[test]
    fn learning_finds_the_keys_where_they_are() {
        let (shown, mut hidden) = pair(Pad::Fifteen, 1);
        // Something small moved between the pictures, as a bird does.
        block(&mut hidden, 500, 300, 14, 6, [255, 0, 0]);
        let cal = learn(&shown, &hidden, Pad::Fifteen).unwrap();
        assert_eq!(cal.cells.len(), 15);
        for (key, c) in cal.cells.iter().enumerate() {
            let (row, col) = Pad::Fifteen.place(key);
            let middle = (c.x + i32::from(c.w) / 2, c.y + i32::from(c.h) / 2);
            let want = (AT.0 + col as i32 * PITCH, AT.1 + row as i32 * PITCH);
            assert!((middle.0 - want.0).abs() <= 3 && (middle.1 - want.1).abs() <= 3, "key {key} at {middle:?}, not {want:?}");
            assert!(c.contrast > FAINTEST, "{}", c.contrast);
        }
        let a = cal.area();
        assert!(a.x < 150 - 24 && a.y < 100 - 24 && a.w > 280 && a.h > 140, "{a:?}");
    }

    #[test]
    fn the_instrument_is_seen_in_other_scenes_and_not_when_it_is_gone() {
        let probe = learnt(Pad::Fifteen);
        for seed in 2..30 {
            let (shown, hidden) = pair(Pad::Fifteen, seed);
            // A look is of the area only, as the app takes it.
            let part = |f: &Frame| f.crop(probe.area()).unwrap();
            assert_eq!(probe.look(&part(&shown)).sight, Sight::Shown, "scene {seed}");
            assert_eq!(probe.look(&part(&hidden)).sight, Sight::Hidden, "scene {seed}");
        }
    }

    #[test]
    fn a_cover_over_some_keys_is_not_the_whole_instrument() {
        let probe = learnt(Pad::Fifteen);
        let (mut shown, _) = pair(Pad::Fifteen, 5);
        assert_eq!(probe.look(&shown).sight, Sight::Shown);
        // A window over the last column, then over the last two, then over everything.
        block(&mut shown, 150 + 4 * COLUMN - 40, 0, 80, 360, [30, 30, 30]);
        let one = probe.look(&shown);
        assert_eq!(one.sight, Sight::Shown, "three of fifteen is not enough to stop");
        assert!((10..=12).contains(&one.there.iter().filter(|b| **b).count()));
        block(&mut shown, 150 + 3 * COLUMN - 40, 0, 80, 360, [30, 30, 30]);
        let two = probe.look(&shown);
        assert_eq!(two.sight, Sight::Partly);
        assert!((7..=9).contains(&two.there.iter().filter(|b| **b).count()));
        block(&mut shown, 0, 80, 640, 200, [30, 30, 30]);
        assert_eq!(probe.look(&shown).sight, Sight::Hidden);
    }

    #[test]
    fn keys_somewhere_else_or_of_another_look_are_not_taken_for_them() {
        let probe = learnt(Pad::Fifteen);
        let mut moved = scene(640, 360, 7);
        keys(&mut moved, Pad::Fifteen, (AT.0 + 37, AT.1 + 19), PITCH, 24, WHITE);
        assert_ne!(probe.look(&moved).sight, Sight::Shown, "the window moved");
        let mut smaller = scene(640, 360, 7);
        keys(&mut smaller, Pad::Fifteen, AT, 60, 20, WHITE);
        assert_ne!(probe.look(&smaller).sight, Sight::Shown, "the window is another size");
        // Dark keys where bright ones were.
        let mut dark = scene(640, 360, 7);
        keys(&mut dark, Pad::Fifteen, AT, PITCH, 24, [0, 0, 0]);
        assert_ne!(probe.look(&dark).sight, Sight::Shown);
    }

    #[test]
    fn scenes_without_the_instrument_are_never_taken_for_it() {
        let probe = learnt(Pad::Fifteen);
        for seed in 100..400 {
            let r = probe.look(&scene(640, 360, seed));
            assert_eq!(r.sight, Sight::Hidden, "scene {seed}");
            assert!(r.there.iter().filter(|b| **b).count() <= 3, "scene {seed}");
        }
        // Flat pictures, a bright and a dark one.
        for v in [0, 255] {
            assert_eq!(probe.look(&Frame::filled(640, 360, [v; 3])).sight, Sight::Hidden);
        }
        // A picture that does not reach the keys at all.
        assert_eq!(probe.look(&Frame::filled(50, 50, [9; 3])).sight, Sight::Hidden);
    }

    #[test]
    fn dark_keys_on_a_bright_scene_and_other_pads_are_learnt_too() {
        let mut hidden = Frame::filled(640, 360, [230, 225, 215]);
        block(&mut hidden, 0, 0, 640, 40, [200, 210, 240]);
        let mut shown = hidden.clone();
        keys(&mut shown, Pad::Eight, AT, PITCH, 26, [20, 20, 40]);
        let cal = learn(&shown, &hidden, Pad::Eight).unwrap();
        assert_eq!(cal.cells.len(), 8);
        assert!(cal.cells.iter().all(|c| c.contrast < -FAINTEST), "darker than their surroundings");
        let probe = Probe::new(&cal, Pad::Eight).unwrap();
        assert_eq!(probe.look(&shown).sight, Sight::Shown);
        assert_eq!(probe.look(&hidden).sight, Sight::Hidden);
        // What was learnt for eight keys does not serve for fifteen.
        assert!(Probe::new(&cal, Pad::Fifteen).is_err());
    }

    #[test]
    fn pictures_that_cannot_be_learnt_from_say_why() {
        let (shown, hidden) = pair(Pad::Fifteen, 1);
        assert!(learn(&shown, &shown, Pad::Fifteen).unwrap_err().contains("Nothing changed"));
        assert!(learn(&shown, &hidden.crop(Area::new(0, 0, 600, 300)).unwrap(), Pad::Fifteen).unwrap_err().contains("same part"));
        // Eight keys shown, fifteen wanted; and the other way round.
        let (eight, hidden8) = pair(Pad::Eight, 1);
        assert!(learn(&eight, &hidden8, Pad::Fifteen).unwrap_err().contains("8 shapes"));
        assert!(learn(&shown, &hidden, Pad::Eight).unwrap_err().contains("15 shapes"));
        // Keys that barely show.
        let mut faint = hidden.clone();
        keys(&mut faint, Pad::Fifteen, AT, PITCH, 24, [128, 128, 128]);
        let gentle = scene(640, 360, 1);
        let mut quiet = gentle.clone();
        for p in quiet.rgba.chunks_exact_mut(4) {
            p[..3].copy_from_slice(&[100, 100, 100]);
        }
        let mut quiet_shown = quiet.clone();
        keys(&mut quiet_shown, Pad::Fifteen, AT, PITCH, 24, [112, 112, 112]);
        assert!(learn(&quiet_shown, &quiet, Pad::Fifteen).is_err());
    }

    #[test]
    fn what_is_learnt_is_kept_in_a_file_and_a_damaged_file_is_refused() {
        let (shown, hidden) = pair(Pad::Fifteen, 1);
        let cal = learn(&shown, &hidden, Pad::Fifteen).unwrap();
        let text = serde_json::to_string(&cal).unwrap();
        assert!(text.len() < 40_000, "{} bytes", text.len());
        let back: Calibration = serde_json::from_str(&text).unwrap();
        assert_eq!(back, cal);
        assert!(back.check(Pad::Fifteen).is_ok() && back.check(Pad::Eight).is_err());
        let mut bad = back.clone();
        bad.cells[3].mask.pop();
        assert!(bad.check(Pad::Fifteen).is_err() && Probe::new(&bad, Pad::Fifteen).is_err());
        let mut huge = back.clone();
        huge.cells[0].w = 60_000;
        assert!(huge.check(Pad::Fifteen).is_err());
        let mut odd = back;
        odd.cells[0].mask = "zz".repeat(odd.cells[0].mask.len() / 2);
        assert!(odd.check(Pad::Fifteen).is_err());
    }
}

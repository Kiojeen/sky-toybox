//! Pixel work on atlas sheets and sprites: turning a stored sheet into plain
//! straight-alpha RGBA, tinting, trimming, padding, finding sprites by their
//! alpha and the space no sprite uses.
//!
//! The game stores atlases three ways, and a crop only looks right once they are
//! made the same (see [`AlphaKind`]). Everything after [`to_straight`] works on
//! straight alpha, which is also what PNG holds.

use serde::{Deserialize, Serialize};

use super::PixelRect;
use crate::game::texture::Header;
use crate::game::texture::defs::ImageDef;

/// How a sheet stores colour and alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlphaKind {
    /// Colour and alpha are independent (PNG, the particle atlases).
    #[default]
    Straight,
    /// Colour was multiplied by alpha as stored (`UiColorAtlas1`).
    Premultiplied,
    /// Colour was multiplied by alpha in linear light, then stored as sRGB: what
    /// Kram writes for the game's BC7 sRGB interface atlases. White at half
    /// alpha is stored as 188, not 128.
    PremultipliedLinear,
    /// One channel: a white shape with the value as alpha (`UIPackedAtlas*`).
    Mask,
}

impl AlphaKind {
    pub const ALL: [AlphaKind; 4] =
        [AlphaKind::Straight, AlphaKind::Premultiplied, AlphaKind::PremultipliedLinear, AlphaKind::Mask];

    pub fn label(self) -> &'static str {
        match self {
            AlphaKind::Straight => "Straight",
            AlphaKind::Premultiplied => "Premultiplied",
            AlphaKind::PremultipliedLinear => "Premultiplied (linear)",
            AlphaKind::Mask => "One-channel mask",
        }
    }

    /// From the file's format and Kram note, and `isPremul` in `ImageDefs.lua`.
    pub fn detect(header: &Header, def: Option<&ImageDef>) -> AlphaKind {
        if header.format.is_some_and(|f| f.is_single_channel()) {
            AlphaKind::Mask
        } else if header.premultiplied() || (header.kram_channels().is_none() && def.is_some_and(|d| d.is_premultiplied())) {
            if header.srgb { AlphaKind::PremultipliedLinear } else { AlphaKind::Premultiplied }
        } else {
            AlphaKind::Straight
        }
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Converts stored pixels to straight alpha in place.
pub fn to_straight(rgba: &mut [u8], kind: AlphaKind) {
    match kind {
        AlphaKind::Straight => {}
        AlphaKind::Premultiplied => super::super::channels::unpremultiply(rgba),
        AlphaKind::PremultipliedLinear => {
            // One table of every (colour, alpha) pair: sheets have millions of pixels.
            let lin: Vec<f32> = (0..256).map(|v| srgb_to_linear(v as f32 / 255.0)).collect();
            let mut table = vec![0u8; 256 * 256];
            for a in 1..256usize {
                for c in 0..256usize {
                    let v = (lin[c] * 255.0 / a as f32).min(1.0);
                    table[a * 256 + c] = (linear_to_srgb(v) * 255.0 + 0.5) as u8;
                }
            }
            for p in rgba.as_chunks_mut::<4>().0 {
                let row = p[3] as usize * 256;
                for c in &mut p[..3] {
                    *c = table[row + *c as usize];
                }
            }
        }
        AlphaKind::Mask => {
            for p in rgba.as_chunks_mut::<4>().0 {
                *p = [255, 255, 255, p[0]];
            }
        }
    }
}

/// Gives fully transparent pixels the colour of the nearest visible ones, so
/// smoothing a sprite never pulls black in from its surroundings. Alpha and
/// visible pixels are untouched.
pub fn bleed_transparent(rgba: &mut [u8], width: u32, height: u32) {
    let (w, h) = (width as usize, height as usize);
    if rgba.len() < w * h * 4 {
        return;
    }
    let mut known: Vec<bool> = (0..w * h).map(|i| rgba[i * 4 + 3] != 0).collect();
    let around = |i: usize, f: &mut dyn FnMut(usize)| {
        let (x, y) = (i % w, i / w);
        for ny in y.saturating_sub(1)..(y + 2).min(h) {
            for nx in x.saturating_sub(1)..(x + 2).min(w) {
                if (nx, ny) != (x, y) {
                    f(ny * w + nx);
                }
            }
        }
    };
    let mut queued = known.clone();
    let mut edge = Vec::new();
    for i in (0..w * h).filter(|&i| known[i]) {
        around(i, &mut |n| {
            if !queued[n] {
                queued[n] = true;
                edge.push(n);
            }
        });
    }
    while !edge.is_empty() {
        let mut filled = Vec::with_capacity(edge.len());
        for &i in &edge {
            let (mut sum, mut n) = ([0u32; 3], 0u32);
            around(i, &mut |k| {
                if known[k] {
                    for c in 0..3 {
                        sum[c] += rgba[k * 4 + c] as u32;
                    }
                    n += 1;
                }
            });
            filled.push(sum.map(|s| ((s + n / 2) / n.max(1)) as u8));
        }
        for (&i, c) in edge.iter().zip(&filled) {
            rgba[i * 4..i * 4 + 3].copy_from_slice(c);
            known[i] = true;
        }
        let mut next = Vec::new();
        for &i in &edge {
            around(i, &mut |n| {
                if !queued[n] {
                    queued[n] = true;
                    next.push(n);
                }
            });
        }
        edge = next;
    }
}

/// Multiplies the colour by `tint` (0..1), as the game does with a region's `color`.
pub fn tint(rgba: &mut [u8], tint: [f32; 3]) {
    let k = tint.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
    for p in rgba.as_chunks_mut::<4>().0 {
        for c in 0..3 {
            p[c] = ((p[c] as u32 * k[c] + 127) / 255) as u8;
        }
    }
}

/// The smallest rectangle holding every pixel with alpha above `threshold`.
pub fn content_rect(rgba: &[u8], width: u32, height: u32, threshold: u8) -> Option<PixelRect> {
    let w = width as usize;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
    for (y, row) in rgba.chunks_exact((w * 4).max(4)).take(height as usize).enumerate() {
        let alpha = |x: usize| row[x * 4 + 3] > threshold;
        let Some(first) = (0..w).find(|&x| alpha(x)) else { continue };
        let last = (first..w).rfind(|&x| alpha(x)).unwrap_or(first);
        (x0, x1) = (x0.min(first), x1.max(last + 1));
        (y0, y1) = (y0.min(y), y + 1);
    }
    (x0 < x1).then(|| PixelRect { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

/// Puts the image on a larger canvas at `(left, top)`. The added border is
/// transparent, or repeats the edge pixels when `repeat`.
pub fn place_on(rgba: &[u8], w: u32, h: u32, canvas: (u32, u32), left: u32, top: u32, repeat: bool) -> Vec<u8> {
    let mut out = vec![0u8; canvas.0 as usize * canvas.1 as usize * 4];
    blit(&mut out, canvas, rgba, (w, h), (left, top), if repeat { u32::MAX } else { 0 });
    out
}

/// Copies an image into a sheet at `at`, repeating its edge pixels `extrude`
/// pixels outwards. Parts outside the sheet are skipped.
pub fn blit(sheet: &mut [u8], size: (u32, u32), rgba: &[u8], (w, h): (u32, u32), at: (u32, u32), extrude: u32) {
    if w == 0 || h == 0 || rgba.len() < w as usize * h as usize * 4 {
        return;
    }
    let range = |pos: u32, len: u32, max: u32| pos.saturating_sub(extrude)..pos.saturating_add(len).saturating_add(extrude).min(max);
    for dy in range(at.1, h, size.1) {
        let sy = (dy as i64 - at.1 as i64).clamp(0, h as i64 - 1) as usize;
        for dx in range(at.0, w, size.0) {
            let sx = (dx as i64 - at.0 as i64).clamp(0, w as i64 - 1) as usize;
            let s = (sy * w as usize + sx) * 4;
            let d = (dy as usize * size.0 as usize + dx as usize) * 4;
            if let (Some(src), Some(dst)) = (rgba.get(s..s + 4), sheet.get_mut(d..d + 4)) {
                dst.copy_from_slice(src);
            }
        }
    }
}

// --- Finding sprites ----------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectOptions {
    /// Pixels with alpha above this are part of a sprite.
    pub threshold: u8,
    /// Parts up to this many pixels apart belong to one sprite.
    pub gap: u32,
    /// Sprites with both sides smaller than this are dust.
    pub min_size: u32,
    /// Transparent border kept around each sprite.
    pub margin: u32,
}

impl Default for DetectOptions {
    fn default() -> Self {
        Self { threshold: 8, gap: 1, min_size: 4, margin: 0 }
    }
}

fn overlap(a: &PixelRect, b: &PixelRect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn union(a: &PixelRect, b: &PixelRect) -> PixelRect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    PixelRect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

/// Finds sprites as islands of visible pixels, top-left to bottom-right. Pixels
/// inside `skip` (sprites that already have a region) are ignored.
pub fn detect_sprites(rgba: &[u8], width: u32, height: u32, opts: &DetectOptions, skip: &[PixelRect]) -> Vec<PixelRect> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return Vec::new();
    }
    let mut on: Vec<bool> = rgba.as_chunks::<4>().0[..w * h].iter().map(|p| p[3] > opts.threshold).collect();
    for s in skip {
        for y in s.y.min(height)..(s.y.saturating_add(s.h)).min(height) {
            let row = y as usize * w;
            on[row + s.x.min(width) as usize..row + s.x.saturating_add(s.w).min(width) as usize].fill(false);
        }
    }
    // Runs of visible pixels per row, joined with runs of the rows just above.
    struct Run {
        x0: usize,
        x1: usize,
        y: usize,
    }
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let gap = opts.gap.min(256) as usize;
    let mut runs: Vec<Run> = Vec::new();
    let mut row_start = vec![0usize; h + 1];
    for y in 0..h {
        row_start[y] = runs.len();
        let row = &on[y * w..(y + 1) * w];
        let mut x = 0;
        while x < w {
            if !row[x] {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && row[x] {
                x += 1;
            }
            match runs.last_mut() {
                Some(r) if r.y == y && x0 - r.x1 <= gap => r.x1 = x,
                _ => runs.push(Run { x0, x1: x, y }),
            }
        }
    }
    row_start[h] = runs.len();
    let mut parent: Vec<usize> = (0..runs.len()).collect();
    for i in 0..runs.len() {
        let r = &runs[i];
        for y in r.y.saturating_sub(gap + 1)..r.y {
            let above = row_start[y]..row_start[y + 1];
            // Runs of a row are ordered: start at the first that can reach this one.
            let from = above.start + runs[above.clone()].partition_point(|a| a.x1 + gap < r.x0);
            for (k, a) in runs.iter().enumerate().take(above.end).skip(from) {
                if a.x0 > r.x1 + gap {
                    break;
                }
                let (a, b) = (root(&mut parent, i), root(&mut parent, k));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut boxes: std::collections::BTreeMap<usize, PixelRect> = Default::default();
    for (i, r) in runs.iter().enumerate() {
        let rect = PixelRect { x: r.x0 as u32, y: r.y as u32, w: (r.x1 - r.x0) as u32, h: 1 };
        let k = root(&mut parent, i);
        boxes.entry(k).and_modify(|b| *b = union(b, &rect)).or_insert(rect);
    }
    let mut out: Vec<PixelRect> = boxes.into_values().filter(|b| b.w >= opts.min_size || b.h >= opts.min_size).collect();
    // A dot inside a ring, or interlocking shapes: one sprite.
    let mut merged = true;
    while merged {
        merged = false;
        let mut kept: Vec<PixelRect> = Vec::with_capacity(out.len());
        for b in out {
            match kept.iter_mut().find(|k| overlap(k, &b)) {
                Some(k) => {
                    *k = union(k, &b);
                    merged = true;
                }
                None => kept.push(b),
            }
        }
        out = kept;
    }
    for b in &mut out {
        let m = opts.margin;
        let (x1, y1) = ((b.x + b.w + m).min(width), (b.y + b.h + m).min(height));
        (b.x, b.y) = (b.x.saturating_sub(m), b.y.saturating_sub(m));
        (b.w, b.h) = (x1 - b.x, y1 - b.y);
    }
    reading_order(&mut out);
    out
}

/// Sorts rectangles in rows, left to right.
pub fn reading_order(rects: &mut Vec<PixelRect>) {
    rects.sort_by_key(|r| (r.y, r.x));
    let mut out: Vec<PixelRect> = Vec::with_capacity(rects.len());
    let mut rest = std::mem::take(rects);
    while let Some(first) = rest.first().copied() {
        // Everything starting above the middle of the first one shares its row.
        let limit = first.y + first.h / 2;
        let (mut row, later): (Vec<_>, Vec<_>) = rest.into_iter().partition(|r| r.y <= limit);
        row.sort_by_key(|r| (r.x, r.y));
        out.append(&mut row);
        rest = later;
    }
    *rects = out;
}

// --- Unused space -------------------------------------------------------------

/// The parts of a `width` x `height` sheet that no rectangle covers, as
/// rectangles that do not overlap.
pub fn unused_rects(width: u32, height: u32, used: &[PixelRect]) -> Vec<PixelRect> {
    let mut ys: Vec<u32> = used.iter().flat_map(|r| [r.y, r.y.saturating_add(r.h)]).chain([0, height]).map(|y| y.min(height)).collect();
    ys.sort_unstable();
    ys.dedup();
    let mut out: Vec<PixelRect> = Vec::new();
    // Free spans of the previous strip, to grow downwards when they repeat.
    let mut open: Vec<usize> = Vec::new();
    for s in ys.windows(2) {
        let (y0, y1) = (s[0], s[1]);
        let mut spans: Vec<(u32, u32)> =
            used.iter().filter(|r| r.y < y1 && r.y.saturating_add(r.h) > y0 && r.w > 0).map(|r| (r.x.min(width), r.x.saturating_add(r.w).min(width))).collect();
        spans.sort_unstable();
        let mut now = Vec::new();
        let mut x = 0;
        for (a, b) in spans.into_iter().chain([(width, width)]) {
            if a > x {
                let prev = open.iter().copied().find(|&i| out[i].x == x && out[i].w == a - x && out[i].y + out[i].h == y0);
                now.push(match prev {
                    Some(i) => {
                        out[i].h += y1 - y0;
                        i
                    }
                    None => {
                        out.push(PixelRect { x, y: y0, w: a - x, h: y1 - y0 });
                        out.len() - 1
                    }
                });
            }
            x = x.max(b);
        }
        open = now;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u32, y: u32, w: u32, h: u32) -> PixelRect {
        PixelRect { x, y, w, h }
    }

    #[test]
    fn white_edges_stay_white() {
        // White at every alpha, stored the three ways the game stores it.
        for a in 1..=255u8 {
            let f = a as f32 / 255.0;
            let lin = (linear_to_srgb(f) * 255.0 + 0.5) as u8;
            let mut px = vec![lin, lin, lin, a];
            to_straight(&mut px, AlphaKind::PremultipliedLinear);
            assert!(px[0] >= 250 || a < 4, "alpha {a}: {px:?}");
            assert_eq!(px[3], a);
            let mut px = vec![a, a, a, a];
            to_straight(&mut px, AlphaKind::Premultiplied);
            assert_eq!(px, [255, 255, 255, a]);
            let mut px = vec![a, 0, 0, 255];
            to_straight(&mut px, AlphaKind::Mask);
            assert_eq!(px, [255, 255, 255, a]);
        }
        // Half-transparent mid grey keeps its colour.
        let stored = (linear_to_srgb(srgb_to_linear(0.5) * 0.5) * 255.0 + 0.5) as u8;
        let mut px = vec![stored, stored, stored, 128];
        to_straight(&mut px, AlphaKind::PremultipliedLinear);
        assert!(px[0].abs_diff(128) <= 1, "{px:?}");
        let mut px = vec![0, 0, 0, 0, 9, 8, 7, 6];
        to_straight(&mut px, AlphaKind::Straight);
        assert_eq!(px, [0, 0, 0, 0, 9, 8, 7, 6]);
    }

    #[test]
    fn bleeding_fills_only_transparent_pixels() {
        let mut px = vec![0u8; 5 * 3 * 4];
        px[(5 + 2) * 4..(5 + 2) * 4 + 4].copy_from_slice(&[200, 100, 50, 10]);
        bleed_transparent(&mut px, 5, 3);
        for (i, p) in px.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(p[..3], [200, 100, 50], "pixel {i}");
            assert_eq!(p[3], if i == 7 { 10 } else { 0 });
        }
        let mut empty = vec![0u8; 16];
        bleed_transparent(&mut empty, 2, 2);
        assert_eq!(empty, vec![0; 16]);
    }

    #[test]
    fn tint_trim_and_place() {
        let mut px = vec![255, 128, 10, 77];
        tint(&mut px, [1.0, 0.5, 0.0]);
        assert_eq!(px, [255, 64, 0, 77]);
        let mut img = vec![0u8; 6 * 5 * 4];
        for (x, y) in [(2, 1), (4, 3)] {
            img[(y * 6 + x) * 4 + 3] = 255;
        }
        assert_eq!(content_rect(&img, 6, 5, 0), Some(rect(2, 1, 3, 3)));
        assert_eq!(content_rect(&img, 6, 5, 255), None);
        let out = place_on(&[1, 2, 3, 4], 1, 1, (3, 2), 1, 0, false);
        assert_eq!(out[4..8], [1, 2, 3, 4]);
        assert_eq!(out.iter().filter(|&&b| b != 0).count(), 4);
        let out = place_on(&[1, 2, 3, 4], 1, 1, (3, 2), 1, 0, true);
        assert_eq!(out, [1, 2, 3, 4].repeat(6));
    }

    fn paint(img: &mut [u8], w: u32, r: PixelRect) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                img[((y * w + x) * 4 + 3) as usize] = 255;
            }
        }
    }

    #[test]
    fn finds_islands() {
        let (w, h) = (64, 48);
        let mut img = vec![0u8; w as usize * h as usize * 4];
        let want = [rect(2, 3, 10, 12), rect(30, 1, 8, 20), rect(5, 30, 20, 10), rect(50, 28, 14, 20)];
        for r in want {
            paint(&mut img, w, r);
        }
        paint(&mut img, w, rect(60, 5, 1, 1)); // dust
        assert_eq!(detect_sprites(&img, w, h, &DetectOptions::default(), &[]), want);
        // Two parts 3 px apart join only with a larger gap.
        let mut img = vec![0u8; w as usize * h as usize * 4];
        paint(&mut img, w, rect(4, 4, 6, 6));
        paint(&mut img, w, rect(13, 4, 6, 6));
        paint(&mut img, w, rect(4, 13, 6, 6));
        assert_eq!(detect_sprites(&img, w, h, &DetectOptions { gap: 2, ..Default::default() }, &[]).len(), 3);
        let one = detect_sprites(&img, w, h, &DetectOptions { gap: 3, margin: 1, ..Default::default() }, &[]);
        assert_eq!(one, [rect(3, 3, 17, 17)]);
        // Existing regions are left alone.
        assert_eq!(detect_sprites(&img, w, h, &DetectOptions::default(), &[rect(0, 0, 11, 11)]).len(), 2);
        assert!(detect_sprites(&img, 64, 999, &DetectOptions::default(), &[]).is_empty());
    }

    #[test]
    fn unused_space_is_exact() {
        let used = [rect(0, 0, 4, 4), rect(6, 2, 4, 6), rect(8, 0, 20, 3)];
        let free = unused_rects(10, 10, &used);
        let mut grid = [[0u8; 10]; 10];
        for r in free.iter() {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    grid[y as usize][x as usize] += 1;
                }
            }
        }
        for y in 0..10 {
            for x in 0..10 {
                let covered = used.iter().any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
                assert_eq!(grid[y as usize][x as usize], u8::from(!covered), "{x},{y}");
            }
        }
        assert_eq!(unused_rects(8, 8, &[]), [rect(0, 0, 8, 8)]);
        assert!(unused_rects(8, 8, &[rect(0, 0, 8, 8)]).is_empty());
    }
}

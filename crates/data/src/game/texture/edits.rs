//! Non-destructive edits applied on export (and previewed live): crop,
//! rotate/flip, resize, blur/sharpen, levels, brightness/contrast,
//! hue/saturation, colourise (like the game's dye tint), alpha from luminance
//! and background removal. Everything works on straight-alpha RGBA8.

use serde::{Deserialize, Serialize};

/// A straight-alpha RGBA8 image.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

impl Rgba {
    pub fn new(width: u32, height: u32, px: Vec<u8>) -> Self {
        debug_assert_eq!(px.len(), width as usize * height as usize * 4);
        Self { width, height, px }
    }

    /// The pixel at (x, y), `None` outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        (x < self.width && y < self.height).then(|| self.get(x, y))
    }

    fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.px.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]]).unwrap_or([0; 4])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ResizeFilter {
    Nearest,
    Bilinear,
    #[default]
    Lanczos3,
}

impl ResizeFilter {
    pub const ALL: [ResizeFilter; 3] = [ResizeFilter::Nearest, ResizeFilter::Bilinear, ResizeFilter::Lanczos3];
    pub fn label(self) -> &'static str {
        match self {
            ResizeFilter::Nearest => "Nearest",
            ResizeFilter::Bilinear => "Bilinear",
            ResizeFilter::Lanczos3 => "Lanczos",
        }
    }
}

/// Every adjustment, all off by default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edits {
    /// `[x, y, w, h]` in source pixels.
    pub crop: Option<[u32; 4]>,
    /// Quarter turns clockwise.
    pub rotate: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    pub resize: Option<[u32; 2]>,
    pub filter: ResizeFilter,
    /// Gaussian-ish blur radius in pixels.
    pub blur: f32,
    /// Unsharp-mask amount (0..3).
    pub sharpen: f32,
    /// Levels: input black/white points, midtone gamma, output black/white (0..1).
    pub in_black: f32,
    pub in_white: f32,
    pub midtones: f32,
    pub out_black: f32,
    pub out_white: f32,
    /// -1..1.
    pub brightness: f32,
    /// -1..1.
    pub contrast: f32,
    /// Degrees, -180..180.
    pub hue: f32,
    /// -1..1 (−1 = grey).
    pub saturation: f32,
    /// Colourise: tint colour (sRGB) and strength 0..1.
    pub tint: [u8; 3],
    pub tint_strength: f32,
    pub alpha_from_luma: bool,
    /// Make pixels close to `key_color` transparent.
    pub remove_bg: bool,
    pub key_color: [u8; 3],
    /// 0..1 distance below which pixels are cleared.
    pub key_tolerance: f32,
    /// 0..1 soft edge above the tolerance.
    pub key_softness: f32,
    pub invert: bool,
}

impl Default for Edits {
    fn default() -> Self {
        Self {
            crop: None,
            rotate: 0,
            flip_h: false,
            flip_v: false,
            resize: None,
            filter: ResizeFilter::Lanczos3,
            blur: 0.0,
            sharpen: 0.0,
            in_black: 0.0,
            in_white: 1.0,
            midtones: 1.0,
            out_black: 0.0,
            out_white: 1.0,
            brightness: 0.0,
            contrast: 0.0,
            hue: 0.0,
            saturation: 0.0,
            tint: [255, 196, 120],
            tint_strength: 0.0,
            alpha_from_luma: false,
            remove_bg: false,
            key_color: [0, 0, 0],
            key_tolerance: 0.1,
            key_softness: 0.05,
            invert: false,
        }
    }
}

impl Edits {
    pub fn is_identity(&self) -> bool {
        let d = Edits { tint: self.tint, key_color: self.key_color, filter: self.filter, ..Edits::default() };
        let mut s = self.clone();
        s.key_tolerance = d.key_tolerance;
        s.key_softness = d.key_softness;
        if !s.remove_bg {
            s.key_color = d.key_color;
        }
        s == d
    }

    fn colour_active(&self) -> bool {
        self.in_black != 0.0
            || self.in_white != 1.0
            || self.midtones != 1.0
            || self.out_black != 0.0
            || self.out_white != 1.0
            || self.brightness != 0.0
            || self.contrast != 0.0
            || self.hue != 0.0
            || self.saturation != 0.0
            || self.tint_strength > 0.0
            || self.invert
    }

    /// Output size for a `w` x `h` input.
    pub fn output_size(&self, w: u32, h: u32) -> (u32, u32) {
        let (mut w, mut h) = match self.crop {
            Some([x, y, cw, ch]) => (cw.min(w.saturating_sub(x)).max(1), ch.min(h.saturating_sub(y)).max(1)),
            None => (w, h),
        };
        if self.rotate % 2 == 1 {
            std::mem::swap(&mut w, &mut h);
        }
        match self.resize {
            Some([rw, rh]) => (rw.clamp(1, 16384), rh.clamp(1, 16384)),
            None => (w, h),
        }
    }
}

/// Applies `e` to `img`.
pub fn apply(img: &Rgba, e: &Edits) -> Rgba {
    let mut out = img.clone();
    if let Some([x, y, w, h]) = e.crop {
        out = crop(&out, x, y, w, h);
    }
    if !e.rotate.is_multiple_of(4) {
        out = rotate(&out, e.rotate % 4);
    }
    if e.flip_h || e.flip_v {
        out = flip(&out, e.flip_h, e.flip_v);
    }
    if let Some([w, h]) = e.resize
        && (w, h) != (out.width, out.height)
    {
        out = resize(&out, w.clamp(1, 16384), h.clamp(1, 16384), e.filter);
    }
    if e.blur > 0.05 {
        out = blur(&out, e.blur);
    }
    if e.sharpen > 0.0 {
        out = sharpen(&out, e.sharpen);
    }
    if e.colour_active() {
        colour(&mut out, e);
    }
    if e.alpha_from_luma {
        for p in out.px.as_chunks_mut::<4>().0 {
            p[3] = crate::game::texture::channels::luma(*p);
        }
    }
    if e.remove_bg {
        remove_background(&mut out, e.key_color, e.key_tolerance, e.key_softness);
    }
    out
}

pub fn crop(img: &Rgba, x: u32, y: u32, w: u32, h: u32) -> Rgba {
    let x = x.min(img.width.saturating_sub(1));
    let y = y.min(img.height.saturating_sub(1));
    let w = w.min(img.width - x).max(1);
    let h = h.min(img.height - y).max(1);
    Rgba::new(w, h, crate::game::texture::channels::crop(&img.px, img.width, img.height, x, y, w, h))
}

/// Quarter turns clockwise.
pub fn rotate(img: &Rgba, quarters: u8) -> Rgba {
    let (w, h) = (img.width, img.height);
    let (nw, nh) = if quarters % 2 == 1 { (h, w) } else { (w, h) };
    let mut px = vec![0u8; img.px.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match quarters % 4 {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (w - 1 - y, x),
                _ => (x, y),
            };
            let d = (y as usize * nw as usize + x as usize) * 4;
            px[d..d + 4].copy_from_slice(&img.get(sx, sy));
        }
    }
    Rgba::new(nw, nh, px)
}

pub fn flip(img: &Rgba, h: bool, v: bool) -> Rgba {
    let mut px = vec![0u8; img.px.len()];
    for y in 0..img.height {
        for x in 0..img.width {
            let sx = if h { img.width - 1 - x } else { x };
            let sy = if v { img.height - 1 - y } else { y };
            let d = (y as usize * img.width as usize + x as usize) * 4;
            px[d..d + 4].copy_from_slice(&img.get(sx, sy));
        }
    }
    Rgba::new(img.width, img.height, px)
}

fn lanczos(x: f32) -> f32 {
    const A: f32 = 3.0;
    let x = x.abs();
    if x < 1e-6 {
        1.0
    } else if x < A {
        let px = std::f32::consts::PI * x;
        A * px.sin() * (px / A).sin() / (px * px)
    } else {
        0.0
    }
}

/// One axis of a separable resize: weights per output sample.
fn weights(src: u32, dst: u32, filter: ResizeFilter) -> Vec<(usize, Vec<f32>)> {
    let scale = src as f32 / dst as f32;
    let (support, kernel): (f32, fn(f32) -> f32) = match filter {
        ResizeFilter::Nearest => (0.5, |_| 1.0),
        ResizeFilter::Bilinear => (1.0, |x: f32| (1.0 - x.abs()).max(0.0)),
        ResizeFilter::Lanczos3 => (3.0, lanczos),
    };
    // Widen the kernel when shrinking so it averages instead of aliasing.
    let fscale = scale.max(1.0);
    (0..dst)
        .map(|i| {
            let center = (i as f32 + 0.5) * scale;
            if filter == ResizeFilter::Nearest {
                let s = (center.floor() as i64).clamp(0, src as i64 - 1) as usize;
                return (s, vec![1.0]);
            }
            let radius = support * fscale;
            let start = ((center - radius).floor() as i64).max(0) as usize;
            let end = ((center + radius).ceil() as i64).min(src as i64) as usize;
            let mut w: Vec<f32> = (start..end).map(|s| kernel((s as f32 + 0.5 - center) / fscale)).collect();
            let sum: f32 = w.iter().sum();
            if sum.abs() > 1e-6 {
                w.iter_mut().for_each(|v| *v /= sum);
            }
            (start, w)
        })
        .collect()
}

/// Resizes with premultiplied-alpha filtering (no dark fringes on cut-outs).
pub fn resize(img: &Rgba, w: u32, h: u32, filter: ResizeFilter) -> Rgba {
    let (sw, sh) = (img.width as usize, img.height as usize);
    // Premultiplied float source.
    let src: Vec<[f32; 4]> = img
        .px
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
        })
        .collect();
    let wx = weights(img.width, w, filter);
    let wy = weights(img.height, h, filter);
    let mut tmp = vec![[0f32; 4]; w as usize * sh];
    for y in 0..sh {
        for (x, (start, ws)) in wx.iter().enumerate() {
            let mut acc = [0f32; 4];
            for (k, wt) in ws.iter().enumerate() {
                let s = src[y * sw + start + k];
                for c in 0..4 {
                    acc[c] += s[c] * wt;
                }
            }
            tmp[y * w as usize + x] = acc;
        }
    }
    let mut px = vec![0u8; w as usize * h as usize * 4];
    for (y, (start, ws)) in wy.iter().enumerate() {
        for x in 0..w as usize {
            let mut acc = [0f32; 4];
            for (k, wt) in ws.iter().enumerate() {
                let s = tmp[(start + k) * w as usize + x];
                for c in 0..4 {
                    acc[c] += s[c] * wt;
                }
            }
            let a = acc[3].clamp(0.0, 255.0);
            let d = (y * w as usize + x) * 4;
            for c in 0..3 {
                let v = if a > 0.01 { acc[c] / (a / 255.0) } else { 0.0 };
                px[d + c] = v.round().clamp(0.0, 255.0) as u8;
            }
            px[d + 3] = a.round() as u8;
        }
    }
    Rgba::new(w, h, px)
}

/// Three box passes per axis approximate a Gaussian of `radius`.
pub fn blur(img: &Rgba, radius: f32) -> Rgba {
    let r = (radius * 0.58).round().max(1.0) as usize;
    let (w, h) = (img.width as usize, img.height as usize);
    let mut buf: Vec<[f32; 4]> = img
        .px
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let a = p[3] as f32 / 255.0;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]
        })
        .collect();
    let mut line = Vec::new();
    for _ in 0..3 {
        // Horizontal.
        for y in 0..h {
            line.clear();
            line.extend_from_slice(&buf[y * w..y * w + w]);
            box_line(&line, r, |x, v| buf[y * w + x] = v);
        }
        // Vertical.
        for x in 0..w {
            line.clear();
            line.extend((0..h).map(|y| buf[y * w + x]));
            box_line(&line, r, |y, v| buf[y * w + x] = v);
        }
    }
    let px = buf
        .iter()
        .flat_map(|p| {
            let a = p[3].clamp(0.0, 255.0);
            let un = |c: f32| if a > 0.01 { (c / (a / 255.0)).round().clamp(0.0, 255.0) as u8 } else { 0 };
            [un(p[0]), un(p[1]), un(p[2]), a.round() as u8]
        })
        .collect();
    Rgba::new(img.width, img.height, px)
}

fn box_line(line: &[[f32; 4]], r: usize, mut put: impl FnMut(usize, [f32; 4])) {
    let n = line.len();
    if n == 0 {
        return;
    }
    let at = |i: i64| line[i.clamp(0, n as i64 - 1) as usize];
    let mut acc = [0f32; 4];
    for i in -(r as i64)..=(r as i64) {
        let p = at(i);
        for c in 0..4 {
            acc[c] += p[c];
        }
    }
    let k = 1.0 / (2 * r + 1) as f32;
    for i in 0..n {
        put(i, acc.map(|v| v * k));
        let (add, sub) = (at(i as i64 + r as i64 + 1), at(i as i64 - r as i64));
        for c in 0..4 {
            acc[c] += add[c] - sub[c];
        }
    }
}

/// Unsharp mask: `img + amount * (img - blur(img))` on colour; alpha unchanged.
pub fn sharpen(img: &Rgba, amount: f32) -> Rgba {
    let soft = blur(img, 1.5);
    let px = img
        .px
        .iter()
        .zip(&soft.px)
        .enumerate()
        .map(|(i, (&a, &b))| {
            if i % 4 == 3 {
                a
            } else {
                (a as f32 + amount * (a as f32 - b as f32)).round().clamp(0.0, 255.0) as u8
            }
        })
        .collect();
    Rgba::new(img.width, img.height, px)
}

pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max > 0.0 { d / max } else { 0.0 }, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    (r + m, g + m, b + m)
}

fn colour(img: &mut Rgba, e: &Edits) {
    let in_range = (e.in_white - e.in_black).max(1e-3);
    let gamma = 1.0 / e.midtones.clamp(0.1, 10.0);
    let contrast = (1.0 + e.contrast).max(0.0).powf(2.0);
    let sat = 1.0 + e.saturation;
    let tint = e.tint.map(|c| c as f32 / 255.0);
    // Per-value lookup for the per-channel steps (levels, brightness, contrast, invert).
    let lut: [f32; 256] = std::array::from_fn(|i| {
        let mut v = i as f32 / 255.0;
        v = ((v - e.in_black) / in_range).clamp(0.0, 1.0).powf(gamma);
        v = e.out_black + v * (e.out_white - e.out_black);
        v += e.brightness * 0.5;
        v = (v - 0.5) * contrast + 0.5;
        if e.invert {
            v = 1.0 - v;
        }
        v.clamp(0.0, 1.0)
    });
    let hsv = e.hue != 0.0 || e.saturation != 0.0;
    for p in img.px.as_chunks_mut::<4>().0 {
        let (mut r, mut g, mut b) = (lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]);
        if hsv {
            let (h, s, v) = rgb_to_hsv(r, g, b);
            (r, g, b) = hsv_to_rgb(h + e.hue, (s * sat).clamp(0.0, 1.0), v);
        }
        if e.tint_strength > 0.0 {
            // The game's dye: a grey mask multiplied by the dye colour.
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let t = e.tint_strength.clamp(0.0, 1.0);
            r += (l * tint[0] - r) * t;
            g += (l * tint[1] - g) * t;
            b += (l * tint[2] - b) * t;
        }
        p[0] = (r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        p[1] = (g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        p[2] = (b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }
}

pub fn remove_background(img: &mut Rgba, key: [u8; 3], tolerance: f32, softness: f32) {
    let k = key.map(|c| c as f32 / 255.0);
    for p in img.px.as_chunks_mut::<4>().0 {
        let d = ((p[0] as f32 / 255.0 - k[0]).powi(2) + (p[1] as f32 / 255.0 - k[1]).powi(2) + (p[2] as f32 / 255.0 - k[2]).powi(2))
            .sqrt()
            / 3f32.sqrt();
        let keep = if d <= tolerance {
            0.0
        } else if softness <= 1e-4 || d >= tolerance + softness {
            1.0
        } else {
            (d - tolerance) / softness
        };
        p[3] = (p[3] as f32 * keep).round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: u32, h: u32) -> Rgba {
        Rgba::new(w, h, (0..w * h).flat_map(|i| [(i * 10) as u8, 100, 200, 255]).collect())
    }

    #[test]
    fn identity_is_identity() {
        let a = img(5, 3);
        let e = Edits::default();
        assert!(e.is_identity());
        assert_eq!(apply(&a, &e), a);
        let e2 = Edits { key_color: [9, 9, 9], tint: [1, 2, 3], ..Edits::default() };
        assert!(e2.is_identity());
    }

    #[test]
    fn geometry() {
        let a = img(3, 2);
        let r = rotate(&a, 1);
        assert_eq!((r.width, r.height), (2, 3));
        assert_eq!(rotate(&rotate(&r, 2), 1), a);
        assert_eq!(flip(&flip(&a, true, true), true, true), a);
        let c = crop(&a, 1, 0, 10, 10);
        assert_eq!((c.width, c.height), (2, 2));
        let e = Edits { crop: Some([0, 0, 2, 1]), rotate: 1, resize: Some([4, 8]), ..Edits::default() };
        assert_eq!(e.output_size(3, 2), (4, 8));
        let out = apply(&a, &e);
        assert_eq!((out.width, out.height), (4, 8));
    }

    #[test]
    fn resize_filters_keep_flat_colour() {
        let flat = Rgba::new(8, 8, [40u8, 80, 120, 255].repeat(64));
        for f in ResizeFilter::ALL {
            for (w, h) in [(3, 5), (16, 16), (1, 1)] {
                let r = resize(&flat, w, h, f);
                assert_eq!(r.px.len(), (w * h * 4) as usize);
                for p in r.px.as_chunks::<4>().0 {
                    assert!(p[0].abs_diff(40) <= 1 && p[3] == 255, "{f:?} {p:?}");
                }
            }
        }
        let b = blur(&flat, 4.0);
        assert!(b.px.as_chunks::<4>().0.iter().all(|p| p[1].abs_diff(80) <= 1));
        let s = sharpen(&flat, 2.0);
        assert_eq!(s, flat);
    }

    #[test]
    fn colour_ops() {
        let (h, s, v) = rgb_to_hsv(1.0, 0.5, 0.0);
        let (r, g, b) = hsv_to_rgb(h, s, v);
        assert!((r - 1.0).abs() < 1e-5 && (g - 0.5).abs() < 1e-5 && b.abs() < 1e-5);
        let mut a = Rgba::new(1, 1, vec![255, 0, 0, 255]);
        colour(&mut a, &Edits { hue: 120.0, ..Edits::default() });
        assert_eq!(a.px, vec![0, 255, 0, 255]);
        let mut grey = Rgba::new(1, 1, vec![200, 50, 50, 255]);
        colour(&mut grey, &Edits { saturation: -1.0, ..Edits::default() });
        assert_eq!(grey.px[0], grey.px[1]);
        let mut inv = Rgba::new(1, 1, vec![0, 255, 10, 7]);
        colour(&mut inv, &Edits { invert: true, ..Edits::default() });
        assert_eq!(inv.px, vec![255, 0, 245, 7]);
        let mut white = Rgba::new(1, 1, vec![255, 255, 255, 255]);
        colour(&mut white, &Edits { tint: [255, 0, 0], tint_strength: 1.0, ..Edits::default() });
        assert_eq!(white.px, vec![255, 0, 0, 255]);
        let mut lv = Rgba::new(1, 1, vec![128, 128, 128, 255]);
        colour(&mut lv, &Edits { in_black: 0.5, ..Edits::default() });
        assert!(lv.px[0] <= 2);
    }

    #[test]
    fn alpha_tools() {
        let mut a = Rgba::new(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]);
        remove_background(&mut a, [0, 0, 0], 0.1, 0.0);
        assert_eq!(a.px[3], 0);
        assert_eq!(a.px[7], 255);
        let out = apply(&Rgba::new(1, 1, vec![255, 255, 255, 10]), &Edits { alpha_from_luma: true, ..Edits::default() });
        assert_eq!(out.px[3], 255);
    }
}

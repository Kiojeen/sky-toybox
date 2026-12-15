//! Per-channel work on RGBA8 pixels: swizzles, extraction and packing, normal
//! map Z reconstruction, statistics/histograms and the heuristics that tell
//! normal maps and masks apart from colour textures.
//!
//! Every function takes `rgba` as tightly packed RGBA8 rows and tolerates a
//! short buffer (missing pixels read as zero) instead of panicking.

/// One colour channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    R,
    G,
    B,
    A,
}

impl Channel {
    pub const ALL: [Channel; 4] = [Channel::R, Channel::G, Channel::B, Channel::A];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        ["R", "G", "B", "A"][self as usize]
    }

    /// `R`, `g`, `alpha`... (case-insensitive, first letter or full name).
    pub fn parse(s: &str) -> Option<Channel> {
        Some(match s.to_ascii_lowercase().as_str() {
            "r" | "red" => Channel::R,
            "g" | "green" => Channel::G,
            "b" | "blue" => Channel::B,
            "a" | "alpha" => Channel::A,
            _ => return None,
        })
    }
}

/// Where an output channel of a [`swizzle`] / [`pack`] comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Channel(Channel),
    /// 255 - channel.
    Inverted(Channel),
    /// Rec. 709 luma of RGB.
    Luma,
    Zero,
    One,
}

impl Source {
    pub fn label(self) -> String {
        match self {
            Source::Channel(c) => c.label().to_string(),
            Source::Inverted(c) => format!("1-{}", c.label()),
            Source::Luma => "Luma".into(),
            Source::Zero => "0".into(),
            Source::One => "1".into(),
        }
    }

    fn read(self, p: [u8; 4]) -> u8 {
        match self {
            Source::Channel(c) => p[c.index()],
            Source::Inverted(c) => 255 - p[c.index()],
            Source::Luma => luma(p),
            Source::Zero => 0,
            Source::One => 255,
        }
    }
}

/// Rec. 709 luma of an RGBA8 pixel's RGB (on the stored values).
pub fn luma(p: [u8; 4]) -> u8 {
    (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32 + 0.5).min(255.0) as u8
}

fn pixels(rgba: &[u8]) -> &[[u8; 4]] {
    rgba.as_chunks::<4>().0
}

/// Rearranges channels: output channel `i` reads `map[i]`.
pub fn swizzle(rgba: &[u8], map: [Source; 4]) -> Vec<u8> {
    pixels(rgba).iter().flat_map(|&p| map.map(|s| s.read(p))).collect()
}

/// A grey, opaque RGBA image of one channel.
pub fn extract(rgba: &[u8], ch: Channel) -> Vec<u8> {
    pixels(rgba).iter().flat_map(|p| {
        let v = p[ch.index()];
        [v, v, v, 255]
    }).collect()
}

/// One byte per pixel of one channel.
pub fn extract_plane(rgba: &[u8], ch: Channel) -> Vec<u8> {
    pixels(rgba).iter().map(|p| p[ch.index()]).collect()
}

/// Builds an RGBA image from up to four inputs: `inputs[i]` = (that image's RGBA,
/// which of its values to take) for output channel `i`; `None` gives `fill[i]`.
/// Inputs must all have `pixel_count` pixels; shorter ones read as zero.
pub fn pack(pixel_count: usize, inputs: [Option<(&[u8], Source)>; 4], fill: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixel_count * 4);
    for i in 0..pixel_count {
        for (c, input) in inputs.iter().enumerate() {
            out.push(match input {
                Some((src, s)) => {
                    let p = src.get(i * 4..i * 4 + 4).map(|p| [p[0], p[1], p[2], p[3]]).unwrap_or([0; 4]);
                    s.read(p)
                }
                None => fill[c],
            });
        }
    }
    out
}

/// Unpacks a tangent-space normal from two stored 0..255 values.
pub fn normal_from_rg(r: u8, g: u8) -> [f32; 3] {
    let x = r as f32 / 127.5 - 1.0;
    let y = g as f32 / 127.5 - 1.0;
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    [x, y, z]
}

/// BC5 / two-channel normal maps store only X and Y: rebuilds Z = sqrt(1 - x² - y²)
/// into blue (alpha 255). Other channels are left as stored.
pub fn reconstruct_normal_z(rgba: &[u8]) -> Vec<u8> {
    pixels(rgba)
        .iter()
        .flat_map(|p| {
            let [_, _, z] = normal_from_rg(p[0], p[1]);
            [p[0], p[1], (z * 127.5 + 127.5 + 0.5).min(255.0) as u8, 255]
        })
        .collect()
}

/// The same for signed float data (-1..1): returns 0..1 encoded RGBA8.
pub fn reconstruct_normal_z_f32(rgba: &[f32]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let (x, y) = (p[0].clamp(-1.0, 1.0), p[1].clamp(-1.0, 1.0));
            let z = (1.0 - x * x - y * y).max(0.0).sqrt();
            let e = |v: f32| ((v * 0.5 + 0.5) * 255.0 + 0.5) as u8;
            [e(x), e(y), e(z), 255]
        })
        .collect()
}

/// Lambert-shaded preview of a normal map lit from `light` (need not be unit length).
pub fn shade_normals(rgba: &[u8], light: [f32; 3], ambient: f32) -> Vec<u8> {
    let len = (light[0] * light[0] + light[1] * light[1] + light[2] * light[2]).sqrt().max(1e-6);
    let l = light.map(|v| v / len);
    pixels(rgba)
        .iter()
        .flat_map(|p| {
            let n = normal_from_rg(p[0], p[1]);
            let d = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
            let v = ((ambient + (1.0 - ambient) * d).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            [v, v, v, 255]
        })
        .collect()
}

pub fn premultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
}

pub fn unpremultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a == 0 {
            continue;
        }
        for c in &mut p[..3] {
            *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
}

/// Copies the `w` x `h` rectangle at `(x, y)` out of a `width`-wide image; parts
/// outside the source read as transparent black.
pub fn crop(rgba: &[u8], width: u32, height: u32, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for row in 0..h {
        let sy = y as u64 + row as u64;
        if sy >= height as u64 {
            break;
        }
        let x_end = (x as u64 + w as u64).min(width as u64);
        if x as u64 >= x_end {
            continue;
        }
        let n = (x_end - x as u64) as usize * 4;
        let s = (sy as usize * width as usize + x as usize) * 4;
        let d = row as usize * w as usize * 4;
        if let (Some(src), Some(dst)) = (rgba.get(s..s + n), out.get_mut(d..d + n)) {
            dst.copy_from_slice(src);
        }
    }
    out
}

/// Per-channel statistics and 256-bin histograms of an RGBA8 image.
#[derive(Clone, Debug)]
pub struct ChannelStats {
    pub pixels: u64,
    pub min: [u8; 4],
    pub max: [u8; 4],
    /// 0..1.
    pub mean: [f32; 4],
    pub histogram: [[u32; 256]; 4],
    /// R = G = B (within 2) everywhere.
    pub grey: bool,
    /// G = B = 0 everywhere (one-channel data decoded as `(r, 0, 0, 255)`).
    pub red_only: bool,
    /// Share of pixels whose (r, g) is a valid unit-normal XY (x² + y² <= 1.05).
    pub unit_xy_share: f32,
    /// Distinct alpha values seen (capped at 3: 1 = constant, 2 = cut-out, 3 = smooth).
    pub alpha_levels: u8,
}

impl ChannelStats {
    pub fn compute(rgba: &[u8]) -> ChannelStats {
        let px = pixels(rgba);
        let mut histogram = [[0u32; 256]; 4];
        let mut grey = true;
        let mut red_only = true;
        let mut unit = 0u64;
        for p in px {
            for c in 0..4 {
                histogram[c][p[c] as usize] += 1;
            }
            if grey && (p[0].abs_diff(p[1]) > 2 || p[0].abs_diff(p[2]) > 2) {
                grey = false;
            }
            if red_only && (p[1] != 0 || p[2] != 0) {
                red_only = false;
            }
            let [x, y, _] = normal_from_rg(p[0], p[1]);
            if x * x + y * y <= 1.05 {
                unit += 1;
            }
        }
        let n = px.len() as u64;
        let mut min = [0u8; 4];
        let mut max = [0u8; 4];
        let mut mean = [0f32; 4];
        for c in 0..4 {
            let h = &histogram[c];
            min[c] = h.iter().position(|&v| v > 0).unwrap_or(0) as u8;
            max[c] = h.iter().rposition(|&v| v > 0).unwrap_or(0) as u8;
            let sum: u64 = h.iter().enumerate().map(|(v, &k)| v as u64 * k as u64).sum();
            mean[c] = if n == 0 { 0.0 } else { sum as f32 / n as f32 / 255.0 };
        }
        let alpha_levels = histogram[3].iter().filter(|&&k| k > 0).count().min(3) as u8;
        ChannelStats {
            pixels: n,
            min,
            max,
            mean,
            histogram,
            grey: grey && n > 0,
            red_only: red_only && n > 0,
            unit_xy_share: if n == 0 { 0.0 } else { unit as f32 / n as f32 },
            alpha_levels,
        }
    }

    /// Some pixel is not fully opaque.
    pub fn has_alpha(&self) -> bool {
        self.pixels > 0 && self.min[3] < 255
    }

    /// Only fully transparent and fully opaque alpha (cut-outs).
    pub fn alpha_is_binary(&self) -> bool {
        self.has_alpha() && self.histogram[3][1..255].iter().all(|&k| k == 0)
    }

    /// Channel `c` holds one value everywhere.
    pub fn is_constant(&self, c: Channel) -> bool {
        self.min[c.index()] == self.max[c.index()]
    }

    /// Looks like a tangent-space normal map in RG: X and Y centred on 0.5, nearly
    /// every pixel a valid unit vector, and not flat grey.
    pub fn looks_like_normal_map(&self) -> bool {
        let centred = |c: usize| (self.mean[c] - 0.5).abs() < 0.12;
        let varies = self.max[0].saturating_sub(self.min[0]) > 8 || self.max[1].saturating_sub(self.min[1]) > 8;
        centred(0) && centred(1) && self.unit_xy_share > 0.97 && varies && !self.grey
    }

    /// Looks like a mask: one channel, or grey RGB.
    pub fn looks_like_mask(&self) -> bool {
        self.red_only || self.grey
    }
}

/// Hints from a texture's name alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NameHints {
    pub normal: bool,
    pub mask: bool,
    pub ramp: bool,
    pub noise: bool,
    pub atlas: bool,
}

impl NameHints {
    pub fn from_name(name: &str) -> NameHints {
        let l = name.to_ascii_lowercase();
        // Sky's `...Sh` maps hold normal XY plus occlusion/roughness.
        let sh = name.ends_with("Sh") || name.contains("Sh_") || name.contains("Sh2");
        NameHints {
            normal: sh
                || l.contains("normal")
                || l.contains("nortex")
                || l.contains("vatnorm")
                || l.ends_with("_n")
                || l.contains("_nrm")
                || l.ends_with("nrm"),
            mask: l.contains("mask") || l.ends_with("_att") || l.contains("sdf") || l.contains("alpha"),
            ramp: l.contains("ramp") || l.contains("grad"),
            noise: (l.contains("noise") || l.contains("caustic") || l.contains("threedee")) && !l.contains("normal"),
            atlas: l.contains("atlas"),
        }
    }
}

/// What a texture most likely holds, from its name, its `ImageDefs` flag and (when
/// decoded) its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Content {
    Color,
    NormalMap,
    Mask,
}

impl Content {
    pub fn label(self) -> &'static str {
        match self {
            Content::Color => "Colour",
            Content::NormalMap => "Normal map",
            Content::Mask => "Mask / data",
        }
    }
}

/// Combines the hints: an explicit `isNormal` definition or a single-channel format
/// decide outright; then pixel statistics; then the name.
pub fn classify(
    name: &str,
    single_channel_format: bool,
    def_is_normal: Option<bool>,
    stats: Option<&ChannelStats>,
) -> Content {
    if def_is_normal == Some(true) {
        return Content::NormalMap;
    }
    if single_channel_format {
        return Content::Mask;
    }
    let hints = NameHints::from_name(name);
    if hints.noise && !hints.normal {
        // Noise is centred on 0.5 too, but it is data, not a normal.
        return Content::Mask;
    }
    if let Some(s) = stats {
        if s.looks_like_normal_map() && (hints.normal || !s.has_alpha()) && !hints.ramp {
            return Content::NormalMap;
        }
        if s.looks_like_mask() && !s.has_alpha() {
            return Content::Mask;
        }
        if hints.mask && s.looks_like_mask() {
            return Content::Mask;
        }
        return Content::Color;
    }
    if hints.normal {
        Content::NormalMap
    } else if hints.mask || hints.noise {
        Content::Mask
    } else {
        Content::Color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swizzle_extract_pack() {
        let px = vec![10, 20, 30, 40, 50, 60, 70, 80];
        assert_eq!(
            swizzle(&px, [Source::Channel(Channel::B), Source::Channel(Channel::G), Source::Channel(Channel::R), Source::One]),
            vec![30, 20, 10, 255, 70, 60, 50, 255]
        );
        assert_eq!(extract(&px, Channel::A), vec![40, 40, 40, 255, 80, 80, 80, 255]);
        assert_eq!(extract_plane(&px, Channel::G), vec![20, 60]);
        let packed = pack(2, [Some((&px, Source::Channel(Channel::A))), None, Some((&px, Source::Inverted(Channel::R))), None], [0, 7, 0, 255]);
        assert_eq!(packed, vec![40, 7, 245, 255, 80, 7, 205, 255]);
        // Short input reads as zero.
        let short = pack(3, [Some((&px, Source::Channel(Channel::R))), None, None, None], [0; 4]);
        assert_eq!(short[8], 0);
        assert_eq!(Channel::parse("Alpha"), Some(Channel::A));
        assert_eq!(swizzle(&[1, 2, 3], [Source::Zero; 4]), Vec::<u8>::new());
    }

    #[test]
    fn normal_z_reconstruction() {
        // Flat normal (0.5, 0.5) -> z = 1.
        let n = reconstruct_normal_z(&[128, 128, 0, 0]);
        assert_eq!(n[3], 255);
        assert!(n[2] >= 254, "{n:?}");
        // Pointing along +X: z ~ 0.
        let n = reconstruct_normal_z(&[255, 128, 0, 255]);
        assert!(n[2] <= 130, "{n:?}");
        let f = reconstruct_normal_z_f32(&[0.0, 0.0, 0.0, 0.0]);
        assert!(f[2] >= 254);
        let lit = shade_normals(&[128, 128, 0, 255], [0.0, 0.0, 1.0], 0.0);
        assert_eq!(lit[0], 255);
    }

    #[test]
    fn stats_and_classification() {
        let grey = vec![100u8, 100, 100, 255].repeat(16);
        let s = ChannelStats::compute(&grey);
        assert!(s.grey && !s.has_alpha() && s.looks_like_mask());
        assert_eq!(classify("Foo", false, None, Some(&s)), Content::Mask);

        let mut normal = Vec::new();
        for i in 0..64u32 {
            let x = 128 + (i % 8) as i32 * 6 - 21;
            let y = 128 - (i / 8) as i32 * 6 + 21;
            normal.extend_from_slice(&[x as u8, y as u8, 230, 255]);
        }
        let s = ChannelStats::compute(&normal);
        assert!(s.looks_like_normal_map(), "{:?}", s.mean);
        assert_eq!(classify("RockSh", false, None, Some(&s)), Content::NormalMap);
        assert_eq!(classify("Anything", true, None, None), Content::Mask);
        assert_eq!(classify("Thing", false, Some(true), None), Content::NormalMap);
        assert_eq!(classify("CliffSh", false, None, None), Content::NormalMap);
        assert_eq!(classify("Pattern", false, None, None), Content::Color);

        let cut = [0u8, 0, 0, 0, 0, 0, 0, 255].repeat(4);
        let s = ChannelStats::compute(&cut);
        assert!(s.alpha_is_binary() && s.alpha_levels == 2);
        let empty = ChannelStats::compute(&[]);
        assert!(!empty.has_alpha() && !empty.grey);
        // Near-white images must not overflow the range checks.
        let bright = [250u8, 252, 255, 255, 255, 251, 250, 255].repeat(8);
        let s = ChannelStats::compute(&bright);
        assert!(!s.looks_like_normal_map());
        let _ = classify("Bright", false, None, Some(&s));
    }

    #[test]
    fn crop_and_premultiply() {
        // 3x2 image, pixel value = index.
        let img: Vec<u8> = (0..6u8).flat_map(|i| [i, i, i, 255]).collect();
        let c = crop(&img, 3, 2, 1, 0, 2, 2);
        assert_eq!(c.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![1, 2, 4, 5]);
        // Out of bounds reads as transparent.
        let c = crop(&img, 3, 2, 2, 1, 3, 3);
        assert_eq!(c.len(), 36);
        assert_eq!(&c[..4], &[5, 5, 5, 255]);
        assert_eq!(&c[4..8], &[0, 0, 0, 0]);
        let c = crop(&img, 3, 2, 99, 99, 1, 1);
        assert_eq!(c, vec![0; 4]);

        let mut p = vec![200, 100, 50, 128];
        premultiply(&mut p);
        assert_eq!(p, vec![100, 50, 25, 128]);
        unpremultiply(&mut p);
        assert!(p[0].abs_diff(200) <= 2);
    }
}

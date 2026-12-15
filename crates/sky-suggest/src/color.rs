//! Perceptual colour helpers: OKLab / OKLCH, pair harmony and palette naming.
//!
//! Everything works on sRGB in `[0, 1]`. OKLab keeps hue steps and lightness steps
//! comparable, so "how far apart are these two colours" means the same thing for a
//! dark navy cape as for pastel pink pants.

/// A colour in OKLab with its OKLCH polar form cached.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
    /// Chroma, `0` for greys and roughly `0.32` for the most vivid sRGB colours.
    pub c: f32,
    /// Hue angle in degrees, `0..360`.
    pub h: f32,
}

impl Lab {
    pub fn from_rgb(rgb: [f32; 3]) -> Self {
        let lin = |c: f32| {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (lin(rgb[0]), lin(rgb[1]), lin(rgb[2]));
        let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b;
        let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
        let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
        let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
        let ll = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Self::from_lab(ll, a, bb)
    }

    pub fn from_lab(l: f32, a: f32, b: f32) -> Self {
        let c = (a * a + b * b).sqrt();
        let h = b.atan2(a).to_degrees().rem_euclid(360.0);
        Self { l, a, b, c, h }
    }

    pub fn to_rgb(self) -> [f32; 3] {
        let l_ = self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b;
        let m_ = self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b;
        let s_ = self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b;
        let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
        let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
        let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s;
        let b = -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s;
        let enc = |c: f32| {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };
        [enc(r), enc(g), enc(b)]
    }

    /// Euclidean OKLab distance (ΔE-ok). `0.02` is barely visible, `0.1` is clearly different.
    pub fn dist(self, o: Lab) -> f32 {
        let (dl, da, db) = (self.l - o.l, self.a - o.a, self.b - o.b);
        (dl * dl + da * da + db * db).sqrt()
    }

    /// Straight OKLab blend, `t = 0` keeps `self`.
    pub fn mix(self, o: Lab, t: f32) -> Lab {
        Lab::from_lab(
            self.l + (o.l - self.l) * t,
            self.a + (o.a - self.a) * t,
            self.b + (o.b - self.b) * t,
        )
    }

    /// `0` for a grey, `1` once the colour reads clearly as a hue.
    pub fn colorfulness(self) -> f32 {
        smoothstep(0.025, 0.075, self.c)
    }

    pub fn is_neutral(self) -> bool {
        self.c < 0.045
    }
}

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Shortest angle between two hues, `0..=180`.
pub fn hue_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).abs().rem_euclid(360.0);
    d.min(360.0 - d)
}

fn bump(x: f32, center: f32, width: f32) -> f32 {
    let t = (x - center) / width;
    (-0.5 * t * t).exp()
}

/// How well two hues sit together, from colour-wheel schemes: same/analogous best,
/// then complementary, split-complementary and triadic. The 50–100° band in between
/// (e.g. green next to orange) is the classic clash and scores lowest.
pub fn hue_scheme_fit(dh: f32) -> f32 {
    static LUT: std::sync::OnceLock<[f32; 181]> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| hue_scheme_fit_exact(i as f32)));
    let x = dh.clamp(0.0, 180.0);
    let i = (x as usize).min(179);
    let t = x - i as f32;
    lut[i] + (lut[i + 1] - lut[i]) * t
}

fn hue_scheme_fit_exact(dh: f32) -> f32 {
    // OKLCH hue steps are uneven: blue to teal is ~45° yet reads as neighbours, while
    // orange to green (~85°) is the clash. Flat top to 20°, then a soft fall-off.
    let analogous = if dh <= 20.0 { 1.0 } else { bump(dh, 20.0, 28.0) };
    let complementary = 0.94 * bump(dh, 180.0, 22.0);
    let split = 0.88 * bump(dh, 150.0, 12.0);
    let triadic = 0.85 * bump(dh, 120.0, 12.0);
    analogous.max(complementary).max(split).max(triadic).max(0.28)
}

/// Harmony of two colours in `[0, 1]`.
///
/// Neutrals (low chroma) go with anything; chromatic pairs follow [`hue_scheme_fit`];
/// two loud colours that aren't on a scheme vibrate and lose more; two chromatic colours
/// at the same lightness with different hues read muddy.
pub fn pair_harmony(a: Lab, b: Lab) -> f32 {
    let ca = a.colorfulness();
    let cb = b.colorfulness();
    let chromatic = ca * cb;
    // At least one neutral: tonal contrast is the only thing to judge.
    let dl = (a.l - b.l).abs();
    let neutral_score = if ca < 0.5 && cb < 0.5 {
        0.80 + 0.12 * smoothstep(0.08, 0.3, dl)
    } else {
        0.88
    };
    if chromatic < 1e-3 {
        return neutral_score;
    }
    let dh = hue_diff(a.h, b.h);
    let mut hue = hue_scheme_fit(dh);
    // Two saturated colours off-scheme clash harder.
    let loud = smoothstep(0.10, 0.18, a.c.min(b.c));
    if dh > 35.0 {
        hue *= 1.0 - 0.25 * loud * (1.0 - hue);
    }
    // A pastel next to a neon of a different hue looks unplanned.
    let chroma_gap = (a.c - b.c).abs();
    if dh > 30.0 {
        hue *= 1.0 - 0.6 * smoothstep(0.08, 0.2, chroma_gap) * 0.3;
    }
    // Different hues at the same lightness blur together.
    if dh > 25.0 && dl < 0.05 {
        hue *= 0.9;
    }
    neutral_score * (1.0 - chromatic) + hue * chromatic
}

/// Plain-English hue name for an OKLCH colour.
pub fn hue_name(c: Lab) -> &'static str {
    if c.is_neutral() {
        return if c.l > 0.82 {
            "white"
        } else if c.l > 0.6 {
            "silver"
        } else if c.l > 0.35 {
            "grey"
        } else {
            "black"
        };
    }
    let h = c.h;
    if (35.0..100.0).contains(&h) && c.l < 0.55 {
        return "brown";
    }
    match h {
        h if !(15.0..330.0).contains(&h) => "pink",
        h if h < 45.0 => "red",
        h if h < 75.0 => "orange",
        h if h < 120.0 => {
            if c.l < 0.75 {
                "gold"
            } else {
                "yellow"
            }
        }
        h if h < 170.0 => "green",
        h if h < 220.0 => "teal",
        h if h < 285.0 => "blue",
        _ => "purple",
    }
}

/// "a" or "an" for a word.
pub fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
}

/// Plural for a hue name ("blues", "browns").
pub fn plural(name: &str) -> String {
    match name {
        "gold" => "golds".into(),
        "black" => "blacks".into(),
        n => format!("{n}s"),
    }
}

/// The circular mean of hues, weighted.
pub fn mean_hue(hues: &[(f32, f32)]) -> f32 {
    let (mut x, mut y) = (0.0f32, 0.0f32);
    for &(h, w) in hues {
        x += h.to_radians().cos() * w;
        y += h.to_radians().sin() * w;
    }
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklab_roundtrip_and_reference_values() {
        let white = Lab::from_rgb([1.0, 1.0, 1.0]);
        assert!((white.l - 1.0).abs() < 1e-3 && white.c < 1e-3);
        let red = Lab::from_rgb([1.0, 0.0, 0.0]);
        assert!((red.l - 0.628).abs() < 0.01 && (red.h - 29.2).abs() < 1.0);
        let blue = Lab::from_rgb([0.0, 0.0, 1.0]);
        assert!((blue.h - 264.0).abs() < 1.5);
        for rgb in [[0.2, 0.5, 0.7], [0.9, 0.1, 0.4], [0.5, 0.5, 0.5]] {
            let back = Lab::from_rgb(rgb).to_rgb();
            for i in 0..3 {
                assert!((back[i] - rgb[i]).abs() < 2e-3, "{rgb:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn harmony_prefers_schemes_over_clashes() {
        let blue = Lab::from_rgb([0.2, 0.35, 0.8]);
        let teal = Lab::from_rgb([0.15, 0.55, 0.7]);
        assert!((hue_diff(blue.h, teal.h) - 45.0).abs() < 10.0);
        let orange = Lab::from_rgb([0.9, 0.5, 0.15]);
        let green = Lab::from_rgb([0.2, 0.7, 0.2]);
        let grey = Lab::from_rgb([0.5, 0.5, 0.52]);
        let navy = Lab::from_rgb([0.15, 0.2, 0.5]);
        let analogous = pair_harmony(blue, navy);
        let neighbours = pair_harmony(blue, teal);
        let complementary = pair_harmony(blue, orange);
        let clash = pair_harmony(orange, green);
        assert!(analogous > complementary, "{analogous} {complementary}");
        assert!(complementary > clash, "{complementary} {clash}");
        assert!(neighbours > clash + 0.2, "{neighbours} {clash}");
        assert!(pair_harmony(grey, orange) > clash);
        assert_eq!(hue_name(blue), "blue");
        assert_eq!(hue_name(grey), "grey");
        assert_eq!(hue_name(Lab::from_rgb([0.45, 0.3, 0.15])), "brown");
    }
}

//! A line of text as filled outlines, with the capital letter height as the unit: from a font
//! file, or from a small built-in alphabet of strokes when there is none.

use glam::Vec2;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

pub struct Line {
    /// Closed loops; a point is inside when they wind around it.
    pub loops: Vec<Vec<Vec2>>,
    /// The inked box, with the baseline at 0.
    pub lo: Vec2,
    pub hi: Vec2,
    /// Characters drawn as an empty box because no shape exists for them.
    pub missing: String,
}

/// Collects font outlines as point loops.
struct Pen {
    loops: Vec<Vec<Vec2>>,
    scale: f32,
    at: Vec2,
}

impl Pen {
    fn map(&self, x: f32, y: f32) -> Vec2 {
        self.at + Vec2::new(x, y) * self.scale
    }

    fn curve(&mut self, n: usize, f: impl Fn(Vec2, f32) -> Vec2) {
        if let Some(l) = self.loops.last_mut()
            && let Some(&from) = l.last()
        {
            l.extend((1..=n).map(|i| f(from, i as f32 / n as f32)));
        }
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        self.loops.push(vec![p]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        if let Some(l) = self.loops.last_mut() {
            l.push(p);
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (b, c) = (self.map(x1, y1), self.map(x, y));
        self.curve(6, |a, t| a.lerp(b, t).lerp(b.lerp(c, t), t));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (b, c, d) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        self.curve(8, |a, t| {
            let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
        });
    }

    fn close(&mut self) {}
}

/// Lays out `text`. `spacing` is extra room between letters and `embolden` how far every stroke is
/// widened on each side, both in letter heights.
pub fn line(text: &str, font: Option<&[u8]>, spacing: f32, embolden: f32) -> Line {
    let text: Vec<char> = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control()).take(200).collect();
    let face = font.and_then(|f| Face::parse(f, 0).ok());
    let mut missing = String::new();
    let mut loops: Vec<Vec<Vec2>> = Vec::new();
    let mut x = 0.0;
    let cap = face.as_ref().map(cap_height).unwrap_or(1.0);
    let mut before: Option<GlyphId> = None;
    for c in text {
        let glyph = face.as_ref().and_then(|f| f.glyph_index(c));
        if let (Some(f), Some(g)) = (&face, glyph) {
            if let Some(b) = before {
                x += kerning(f, b, g) / cap;
            }
            let mut pen = Pen { loops: Vec::new(), scale: 1.0 / cap, at: Vec2::new(x, 0.0) };
            f.outline_glyph(g, &mut pen);
            let mut made: Vec<Vec<Vec2>> = pen.loops.into_iter().map(clean).filter(|l| l.len() > 2).collect();
            widen(&mut made, embolden);
            loops.append(&mut made);
            x += f.glyph_hor_advance(g).unwrap_or(0) as f32 / cap + spacing;
            before = Some(g);
            continue;
        }
        before = None;
        let (strokes, width) = match builtin(c) {
            Some(s) => s,
            None => {
                missing.push(c);
                (vec![vec![Vec2::ZERO, Vec2::new(0.5, 0.0), Vec2::new(0.5, 1.0), Vec2::new(0.0, 1.0), Vec2::ZERO]], 0.5)
            }
        };
        let r = 0.075 + embolden;
        for s in strokes {
            for k in 0..s.len().max(2) - 1 {
                let (a, b) = (s[k], s[(k + 1).min(s.len() - 1)]);
                loops.push(stadium(a + Vec2::new(x + r, 0.0), b + Vec2::new(x + r, 0.0), r));
            }
        }
        x += width + 2.0 * r + 0.16 + spacing;
    }
    let (lo, hi) = loops
        .iter()
        .flatten()
        .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    Line { loops, lo, hi, missing }
}

fn cap_height(face: &Face) -> f32 {
    let h = face
        .glyph_index('H')
        .and_then(|g| face.glyph_bounding_box(g))
        .map(|b| b.y_max as f32)
        .or(face.capital_height().map(|h| h as f32))
        .unwrap_or(0.0);
    if h > 1.0 { h } else { face.units_per_em() as f32 * 0.7 }
}

/// Pair adjustment from the old `kern` table or from OpenType positioning, in font units.
fn kerning(face: &Face, a: GlyphId, b: GlyphId) -> f32 {
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
    if let Some(gpos) = face.tables().gpos {
        for feature in gpos.features {
            if feature.tag != ttf_parser::Tag::from_bytes(b"kern") {
                continue;
            }
            for lookup in feature.lookup_indices.into_iter().filter_map(|i| gpos.lookups.get(i)) {
                for sub in lookup.subtables.into_iter::<PositioningSubtable>() {
                    let PositioningSubtable::Pair(pair) = sub else { continue };
                    let Some(i) = pair.coverage().get(a) else { continue };
                    let value = match pair {
                        PairAdjustment::Format1 { sets, .. } => sets.get(i).and_then(|s| s.get(b)),
                        PairAdjustment::Format2 { classes, matrix, .. } => matrix.get((classes.0.get(a), classes.1.get(b))),
                    };
                    if let Some((first, _)) = value {
                        return first.x_advance as f32;
                    }
                }
            }
        }
    }
    if let Some(kern) = face.tables().kern {
        for sub in kern.subtables {
            if sub.horizontal && !sub.variable && let Some(v) = sub.glyphs_kerning(a, b) {
                return v as f32;
            }
        }
    }
    0.0
}

fn clean(mut l: Vec<Vec2>) -> Vec<Vec2> {
    l.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
    while l.len() > 1 && l[0].distance_squared(l[l.len() - 1]) < 1e-8 {
        l.pop();
    }
    l
}

/// Moves outlines away from the ink by `d`; the ink's side follows from the glyph as a whole.
fn widen(loops: &mut [Vec<Vec2>], d: f32) {
    let area = |l: &[Vec2]| (0..l.len()).map(|i| l[i].perp_dot(l[(i + 1) % l.len()])).sum::<f32>();
    let total: f32 = loops.iter().map(|l| area(l)).sum();
    if d <= 0.0 || total == 0.0 {
        return;
    }
    for l in loops {
        let n = l.len();
        let side = |a: Vec2, b: Vec2| {
            let t = (b - a).normalize_or_zero() * total.signum();
            Vec2::new(t.y, -t.x)
        };
        *l = (0..n)
            .map(|i| {
                let (a, b) = (side(l[(i + n - 1) % n], l[i]), side(l[i], l[(i + 1) % n]));
                let m = (a + b).normalize_or(a);
                l[i] + m * (d / m.dot(a).max(0.6))
            })
            .collect();
    }
}

/// A line with round ends.
fn stadium(a: Vec2, b: Vec2, r: f32) -> Vec<Vec2> {
    let dir = (b - a).normalize_or(Vec2::X) * r;
    let mut out = Vec::new();
    for (c, from) in [(b, -Vec2::new(-dir.y, dir.x)), (a, Vec2::new(-dir.y, dir.x))] {
        for k in 0..=6 {
            out.push(c + Vec2::from_angle(k as f32 / 6.0 * std::f32::consts::PI).rotate(from));
        }
    }
    out
}

/// Strokes of the built-in alphabet on a 4 × 6 grid: digits are `xy` points, spaces lift the pen.
/// Small letters use the capitals.
fn builtin(c: char) -> Option<(Vec<Vec<Vec2>>, f32)> {
    let c = c.to_uppercase().next().unwrap_or(c);
    let (strokes, width) = match c {
        ' ' => ("", 2),
        'A' => ("002640 1232", 4),
        'B' => ("0006264543330333 33424130 3000", 4),
        'C' => ("4536160501103041", 4),
        'D' => ("0006264442412000", 4),
        'E' => ("46060040 0333", 4),
        'F' => ("460600 0333", 4),
        'G' => ("4536160501103041434323", 4),
        'H' => ("0006 4640 0343", 4),
        'I' => ("0006", 0),
        'J' => ("3631201001", 3),
        'K' => ("0006 4602 1340", 4),
        'L' => ("060030", 3),
        'M' => ("0006234640", 4),
        'N' => ("00064046", 4),
        'O' => ("1030414536160501 0110", 4),
        'P' => ("00063645443303", 4),
        'Q' => ("1030414536160501 0110 2240", 4),
        'R' => ("00063645443303 2340", 4),
        'S' => ("453616050433424130100110", 4),
        'T' => ("0646 2620", 4),
        'U' => ("060110304146", 4),
        'V' => ("062046", 4),
        'W' => ("0610243046", 4),
        'X' => ("0046 0640", 4),
        'Y' => ("062346 2320", 4),
        'Z' => ("06460040", 4),
        '0' => ("1030414536160501 0110 0145", 4),
        '1' => ("042620 0040", 4),
        '2' => ("051636454300 0040", 4),
        '3' => ("05163645443313 3342413010 1001", 4),
        '4' => ("30360141", 4),
        '5' => ("460604344341301001", 4),
        '6' => ("361603011030414233 3303", 4),
        '7' => ("064610", 4),
        '8' => ("1333444536160504 0413 1302011030414233", 4),
        '9' => ("1030414536160504133343", 4),
        '.' | '•' | '·' => ("0000", 0),
        ',' | ';' => ("1001 1010", 1),
        '!' => ("0602 0000", 0),
        '?' => ("051636454423 2220 2020", 4),
        '-' | '–' | '—' => ("0333", 3),
        '_' => ("0040", 4),
        '+' => ("0343 2125", 4),
        '\'' | '’' | '`' => ("0604", 0),
        '"' => ("0604 2624", 2),
        ':' => ("0000 0404", 0),
        '/' => ("0046", 4),
        '(' => ("26152111 1120", 2),
        ')' => ("06151100", 1),
        '&' => ("402436251501102042", 4),
        '#' => ("1016 3036 0242 0444", 4),
        '*' => ("2123 0143 4103", 4),
        '♥' | '❤' => ("200346453624160503", 4),
        _ => return None,
    };
    let point = |d: &[u8]| Vec2::new((d[0] - b'0') as f32, (d[1] - b'0') as f32) / 6.0 * Vec2::new(0.95, 1.0);
    let lines = strokes
        .split(' ')
        .map(|s| s.as_bytes().as_chunks::<2>().0.iter().map(|d| point(d)).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect();
    Some((lines, width as f32 / 6.0 * 0.95))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(l: &Line) -> f32 {
        let mut d = crate::plane::Drawing::default();
        for r in &l.loops {
            d.outline(&r.iter().map(|p| *p * 10.0).collect::<Vec<_>>(), 2);
        }
        let f = d.triangulate().unwrap();
        (0..f.tris.len())
            .filter(|t| f.wind[*t][2] != 0)
            .map(|t| {
                let [a, b, c] = f.tris[t].map(|i| f.place(i));
                (b - a).perp_dot(c - a) / 2.0
            })
            .sum()
    }

    #[test]
    fn builtin_alphabet_covers_names() {
        let l = line("Sky Kid 0123456789 éx", None, 0.0, 0.0);
        assert_eq!(l.missing, "É".to_lowercase());
        assert!(l.lo.y < 0.0 && l.hi.y > 1.0 && l.hi.y < 1.2);
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,!?-_+'\":/()&#*".chars() {
            let l = line(&c.to_string(), None, 0.0, 0.0);
            assert!(l.missing.is_empty() && filled(&l) > 0.5, "{c}");
        }
    }
}

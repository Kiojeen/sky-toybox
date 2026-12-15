//! Stand outlines: closed counter-clockwise loops around the origin, starting at the back, seen
//! from above with the front at -Y. The widest size is `size`.

use glam::Vec2;
use std::f32::consts::{PI, TAU};

use crate::settings::StandShape;

/// `rim_text` turns corners away from the front, where the letters go. `inset` is how far the
/// outline will be moved inwards later; corners are rounded at least that much so it can be.
pub fn outline(shape: StandShape, size: f32, seed: u32, rim_text: bool, inset: f32) -> Vec<Vec2> {
    let r = size / 2.0;
    let round = |share: f32| (size * share).max(inset * 1.05 + 0.3);
    let polar = |a: f32, d: f32| Vec2::new(-a.sin(), a.cos()) * d;
    let ring = match shape {
        StandShape::Round | StandShape::None => (0..160).map(|i| polar(i as f32 / 160.0 * TAU, r)).collect(),
        StandShape::RoundedSquare => {
            let h = r * 0.92;
            rounded(&[Vec2::new(h, h), Vec2::new(-h, h), Vec2::new(-h, -h), Vec2::new(h, -h)], |_| round(0.16))
        }
        StandShape::Hexagon => {
            let p: Vec<Vec2> = (0..6).map(|i| polar((i as f32 + 0.5) / 6.0 * TAU, r)).collect();
            rounded(&p, |_| round(0.05))
        }
        StandShape::Star => {
            // Tips on the axes; turned by half a step, the front is one of the four hollows.
            let turn = if rim_text { PI / 4.0 } else { 0.0 };
            let p: Vec<Vec2> = (0..8)
                .map(|i| polar(i as f32 / 8.0 * TAU + turn, if i % 2 == 0 { r * 1.06 } else { r * 0.56 }))
                .collect();
            rounded(&p, |i| if i % 2 == 0 { round(0.035) } else { size * 0.3 })
        }
        StandShape::Diamond => {
            let (w, d) = (r, r * 0.8);
            if rim_text {
                // The front corner is cut to a facet, like a gem.
                let f = w * 0.5;
                let y = -d * 0.72;
                let p = [Vec2::new(0.0, d), Vec2::new(-w, 0.0), Vec2::new(-f, y), Vec2::new(f, y), Vec2::new(w, 0.0)];
                rounded(&p, |_| round(0.04))
            } else {
                rounded(&[Vec2::new(0.0, d), Vec2::new(-w, 0.0), Vec2::new(0.0, -d), Vec2::new(w, 0.0)], |_| round(0.04))
            }
        }
        StandShape::Cloud => cloud(r, seed, rim_text, polar),
        StandShape::Stone => stone(r, seed, rim_text, round(0.03), polar),
    };
    // Started in the middle of the back, so the seam of a wrapped text is never in sight.
    let mut ring = tidy(ring);
    let n = ring.len();
    let back = (0..n)
        .filter(|&i| ring[i].x > 0.0 && ring[(i + 1) % n].x <= 0.0)
        .map(|i| (i, ring[i].lerp(ring[(i + 1) % n], ring[i].x / (ring[i].x - ring[(i + 1) % n].x))))
        .max_by(|a, b| a.1.y.total_cmp(&b.1.y));
    if let Some((i, middle)) = back {
        ring.rotate_left((i + 1) % n);
        if ring[0].distance(middle) > 0.05 && ring[n - 1].distance(middle) > 0.05 {
            ring.insert(0, middle);
        }
    }
    ring
}

/// Repeatable random number from 0 to 1.
pub fn noise(seed: u32, i: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

/// Puffs around a wide oval. Seen from the middle each direction meets the farthest puff.
fn cloud(r: f32, seed: u32, rim_text: bool, polar: impl Fn(f32, f32) -> Vec2) -> Vec<Vec2> {
    let n = 8;
    let mut puffs: Vec<(Vec2, f32)> = (0..n)
        .map(|i| {
            let a = (i as f32 + 0.5 + 0.35 * (noise(seed, i) - 0.5)) / n as f32 * TAU;
            let d = polar(a, r * 0.62) * Vec2::new(1.0, 0.8);
            (d, r * (0.31 + 0.1 * noise(seed, i + 50)))
        })
        .collect();
    if rim_text {
        // One broad puff in front carries the name.
        puffs.retain(|p| !(p.0.y < 0.0 && p.0.x.abs() < r * 0.4));
        puffs.push((Vec2::new(0.0, r * 0.12), r * 0.92));
    }
    let samples = 360;
    let mut ring: Vec<Vec2> = (0..samples)
        .map(|i| {
            let a = i as f32 / samples as f32 * TAU;
            let dir = polar(a, 1.0);
            let far = puffs
                .iter()
                .filter_map(|(c, rad)| {
                    let along = c.dot(dir);
                    let off = rad * rad - (c.length_squared() - along * along);
                    (off >= 0.0).then(|| along + off.sqrt())
                })
                .fold(r * 0.45, f32::max);
            dir * far
        })
        .collect();
    let wide = ring.iter().map(|p| p.x.abs()).fold(0.0, f32::max);
    ring.iter_mut().for_each(|p| *p *= r / wide);
    ring
}

/// A rough polygon with uneven sides.
fn stone(r: f32, seed: u32, rim_text: bool, round: f32, polar: impl Fn(f32, f32) -> Vec2) -> Vec<Vec2> {
    let n = 13;
    let mut at: Vec<(f32, f32)> = (0..n)
        .map(|i| ((i as f32 + 0.6 * (noise(seed, i) - 0.5)) / n as f32 * TAU, 0.84 + 0.16 * noise(seed, i + 90)))
        .collect();
    if rim_text {
        // A smooth face in front.
        at.retain(|p| (p.0 - PI).abs() > 1.1);
        at.extend((0..9).map(|i| (PI + (i as f32 / 8.0 - 0.5) * 1.7, 0.94)));
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let p: Vec<Vec2> = at.iter().map(|(a, d)| polar(*a, r * d) * Vec2::new(1.0, 0.93)).collect();
    rounded(&p, |_| round)
}

/// Replaces corners by arcs, shortened where the sides are too short for them.
fn rounded(p: &[Vec2], radius: impl Fn(usize) -> f32) -> Vec<Vec2> {
    let n = p.len();
    let mut out = Vec::new();
    for i in 0..n {
        let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        let (u, v) = ((a - b).normalize_or_zero(), (c - b).normalize_or_zero());
        let turn = PI - u.angle_to(v).abs();
        if turn < 0.02 {
            out.push(b);
            continue;
        }
        let half = (PI - turn) / 2.0;
        let room = 0.48 * (a - b).length().min((c - b).length());
        let r = radius(i).min(room * half.tan());
        let reach = r / half.tan();
        let centre = b + (u + v).normalize_or_zero() * (r / half.sin());
        let (from, to) = (b + u * reach - centre, b + v * reach - centre);
        let sweep = from.angle_to(to);
        let steps = (sweep.abs() / 0.12).ceil().max(2.0) as usize;
        for k in 0..=steps {
            out.push(centre + Vec2::from_angle(sweep * k as f32 / steps as f32).rotate(from));
        }
    }
    out
}

/// Drops points that (nearly) coincide.
fn tidy(ring: Vec<Vec2>) -> Vec<Vec2> {
    let mut out: Vec<Vec2> = Vec::with_capacity(ring.len());
    for p in ring {
        if out.last().is_none_or(|q| q.distance(p) > 0.02) {
            out.push(p);
        }
    }
    while out.len() > 3 && out[0].distance(out[out.len() - 1]) <= 0.02 {
        out.pop();
    }
    out
}

/// Outward directions at each point, long enough that moving by them keeps sides parallel.
pub fn normals(ring: &[Vec2]) -> Vec<Vec2> {
    let n = ring.len();
    let side = |a: Vec2, b: Vec2| {
        let d = (b - a).normalize_or_zero();
        Vec2::new(d.y, -d.x)
    };
    (0..n)
        .map(|i| {
            let (a, b) = (side(ring[(i + n - 1) % n], ring[i]), side(ring[i], ring[(i + 1) % n]));
            let m = (a + b).normalize_or(a);
            m / m.dot(a).max(0.5)
        })
        .collect()
}

/// The loop moved inwards by `d`, point for point.
pub fn inset(ring: &[Vec2], normals: &[Vec2], d: f32) -> Vec<Vec2> {
    ring.iter().zip(normals).map(|(p, n)| *p - *n * d).collect()
}

/// Extra outward bulge and extra edge wear of the stone at each point, 0 to 1, the same for all
/// points of one corner so that its sides stay flat. The smooth front for rim text has none.
pub fn rough(ring: &[Vec2], seed: u32, rim_text: bool) -> Vec<Vec2> {
    let r = ring.iter().map(|p| p.length()).fold(0.0, f32::max);
    // Corners are runs of closely spaced points.
    let mut corner = 0;
    let mut out = Vec::with_capacity(ring.len());
    for (i, p) in ring.iter().enumerate() {
        if i > 0 && p.distance(ring[i - 1]) > r * 0.08 {
            corner += 1;
        }
        let smooth = rim_text && p.y < 0.0 && p.x.abs() < r * 0.7;
        out.push(if smooth { Vec2::ZERO } else { Vec2::new(noise(seed, 200 + corner), noise(seed, 300 + corner)) });
    }
    out
}

/// Distance from `p` to the loop, positive inside.
pub fn depth(ring: &[Vec2], p: Vec2) -> f32 {
    let n = ring.len();
    let mut best = f32::MAX;
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        best = best.min(p.distance(a + ab * t));
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * ab.x {
            inside = !inside;
        }
    }
    if inside { best } else { -best }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_are_simple_loops() {
        for shape in StandShape::ALL {
            for text in [false, true] {
                for seed in 1..6 {
                    let ring = outline(shape, 50.0, seed, text, 3.0);
                    let area = |r: &[Vec2]| (0..r.len()).map(|i| r[i].perp_dot(r[(i + 1) % r.len()])).sum::<f32>() / 2.0;
                    let a = area(&ring);
                    assert!(a > 700.0 && a < 2500.0, "{shape:?} {a}");
                    assert!(ring[0].y > 5.0 && ring[0].x.abs() < 8.0, "{shape:?} starts at {}", ring[0]);
                    let wide = ring.iter().map(|p| p.length()).fold(0.0, f32::max);
                    assert!((19.0..30.0).contains(&wide), "{shape:?} {wide}");
                    // Moved inwards, the loop must not cross itself: every triangle winds once.
                    for d in [0.0, 3.0] {
                        let mut draw = crate::plane::Drawing::default();
                        draw.outline(&inset(&ring, &normals(&ring), d), 0);
                        let f = draw.triangulate().unwrap();
                        assert!(f.wind.iter().all(|w| w[0] == 0 || w[0] == 1), "{shape:?} text {text} seed {seed} inset {d}");
                    }
                }
            }
        }
    }
}

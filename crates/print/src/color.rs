//! Colour arithmetic and the reduction to a few filament colours.

use std::collections::HashMap;

use crate::mesh::{Groups, TriMesh};

/// CIE Lab (D65) of an sRGB colour; distances in it match what the eye sees.
pub fn lab(c: [u8; 3]) -> [f32; 3] {
    let lin = c.map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let x = (0.4124 * lin[0] + 0.3576 * lin[1] + 0.1805 * lin[2]) / 0.95047;
    let y = 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
    let z = (0.0193 * lin[0] + 0.1192 * lin[1] + 0.9505 * lin[2]) / 1.08883;
    let f = |t: f32| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    [116.0 * f(y) - 16.0, 500.0 * (f(x) - f(y)), 200.0 * (f(y) - f(z))]
}

pub fn difference(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// Colours closer than this (Lab) count as one painted area.
const SAME: f32 = 12.0;

/// Cleans up painted areas too small or too thin for a print: each takes the colour of the area it
/// shares most of its border with. `least` is an area in mm².
pub fn tidy(mesh: &TriMesh, colors: &mut [[u8; 3]], least: f32) {
    let near = mesh.neighbours();
    let areas: Vec<f32> = (0..colors.len()).map(|t| mesh.cross(t).length() * 0.5).collect();
    for _ in 0..4 {
        let labs: Vec<[f32; 3]> = colors.iter().map(|c| lab(*c)).collect();
        let mut g = Groups::new(colors.len());
        for (t, n) in near.iter().enumerate() {
            for &o in n {
                if (o as usize) > t && difference(labs[t], labs[o as usize]) < SAME {
                    g.join(t as u32, o);
                }
            }
        }
        let root: Vec<u32> = (0..colors.len() as u32).map(|t| g.find(t)).collect();
        let mut size = vec![0.0f32; colors.len()];
        let mut rim = vec![0.0f32; colors.len()];
        for (t, r) in root.iter().enumerate() {
            size[*r as usize] += areas[t];
        }
        // Border length towards each neighbouring area.
        let mut shared: HashMap<(u32, u32), (f32, u32)> = HashMap::new();
        for (t, n) in near.iter().enumerate() {
            for k in 0..3 {
                let o = root[n[k] as usize];
                if o == root[t] {
                    continue;
                }
                let tri = mesh.triangles[t];
                let len = mesh.positions[tri[k] as usize].distance(mesh.positions[tri[(k + 1) % 3] as usize]);
                rim[root[t] as usize] += len;
                let s = shared.entry((root[t], o)).or_insert((0.0, n[k]));
                s.0 += len;
            }
        }
        let small = |r: u32| {
            let (a, l) = (size[r as usize], rim[r as usize]);
            // Width of a strip with this area and border.
            a < least || (l > 0.0 && 2.0 * a / l < 0.3 && a < 40.0 * least)
        };
        let mut best: HashMap<u32, (f32, u32)> = HashMap::new();
        for (&(r, o), &(len, from)) in &shared {
            if small(r) && size[o as usize] > size[r as usize] {
                let b = best.entry(r).or_insert((0.0, from));
                if len > b.0 || (len == b.0 && from < b.1) {
                    *b = (len, from);
                }
            }
        }
        if best.is_empty() {
            break;
        }
        let old = colors.to_vec();
        for (t, c) in colors.iter_mut().enumerate() {
            if let Some((_, from)) = best.get(&root[t]) {
                *c = old[*from as usize];
            }
        }
    }
    straighten(&near, colors);
}

/// Takes the teeth out of painted edges: a triangle that sticks out into another colour, with two
/// neighbours of that colour, joins them.
fn straighten(near: &[[u32; 3]], colors: &mut [[u8; 3]]) {
    let mut labs: Vec<[f32; 3]> = colors.iter().map(|c| lab(*c)).collect();
    for _ in 0..3 {
        let mut change = Vec::new();
        for (t, n) in near.iter().enumerate() {
            let off = n.map(|i| difference(labs[i as usize], labs[t]) > SAME);
            for k in 0..3 {
                let (a, b) = (n[k], n[(k + 1) % 3]);
                if off[k] && off[(k + 1) % 3] && !off[(k + 2) % 3] && difference(labs[a as usize], labs[b as usize]) < SAME {
                    change.push((t, a as usize));
                    break;
                }
            }
        }
        for (t, from) in change {
            colors[t] = colors[from];
            labs[t] = labs[from];
        }
    }
}

/// Filament colours found by [`reduce`] and which one each triangle gets.
#[derive(Clone, Debug, Default)]
pub struct Palette {
    /// sRGB, largest painted area first.
    pub colors: Vec<[u8; 3]>,
    /// Share of the surface, 0 to 1.
    pub shares: Vec<f32>,
    pub index: Vec<u8>,
}

/// Sorts the triangles into at most `count` colours by how the eye groups them (k-means in Lab,
/// weighted by area), then cleans up specks.
pub fn reduce(mesh: &TriMesh, count: usize) -> Palette {
    let count = count.clamp(1, 16);
    let mut bins: HashMap<[u8; 3], (f32, [f64; 3])> = HashMap::new();
    let areas: Vec<f32> = (0..mesh.triangles.len()).map(|t| mesh.cross(t).length() * 0.5).collect();
    for (c, a) in mesh.colors.iter().zip(&areas) {
        let e = bins.entry(c.map(|v| v >> 3)).or_default();
        e.0 += a;
        (0..3).for_each(|k| e.1[k] += (c[k] as f32 * a) as f64);
    }
    let mut points: Vec<([f32; 3], f32)> = bins
        .values()
        .filter(|b| b.0 > 0.0)
        .map(|b| (lab(b.1.map(|v| (v / b.0 as f64).round() as u8)), b.0))
        .collect();
    points.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0[0].total_cmp(&b.0[0])).then(a.0[1].total_cmp(&b.0[1])).then(a.0[2].total_cmp(&b.0[2])));
    if points.is_empty() {
        return Palette::default();
    }
    // Start from the largest area, then always the colour worst served so far. The root keeps a
    // small bright detail (an eye, a gem) in the running against large plain areas.
    let mut centres = vec![points[0].0];
    while centres.len() < count {
        let far = |p: &[f32; 3]| centres.iter().map(|c| difference(*c, *p)).fold(f32::MAX, f32::min);
        let Some(next) = points.iter().max_by(|a, b| (far(&a.0) * a.1.powf(0.25)).total_cmp(&(far(&b.0) * b.1.powf(0.25)))) else { break };
        if far(&next.0) < 3.0 {
            break;
        }
        centres.push(next.0);
    }
    let nearest = |centres: &[[f32; 3]], p: [f32; 3]| {
        (0..centres.len()).min_by(|&a, &b| difference(centres[a], p).total_cmp(&difference(centres[b], p))).unwrap_or(0)
    };
    for _ in 0..24 {
        let mut sum = vec![([0.0f32; 3], 0.0f32); centres.len()];
        for (p, w) in &points {
            let s = &mut sum[nearest(&centres, *p)];
            let w = w.sqrt();
            (0..3).for_each(|k| s.0[k] += p[k] * w);
            s.1 += w;
        }
        for (c, s) in centres.iter_mut().zip(&sum) {
            if s.1 > 0.0 {
                *c = s.0.map(|v| v / s.1);
            }
        }
    }
    let mut flat: Vec<[u8; 3]> = centres.iter().map(|c| from_lab(*c)).collect();
    flat.dedup();
    let labs: Vec<[f32; 3]> = flat.iter().map(|c| lab(*c)).collect();
    let mut colors: Vec<[u8; 3]> = mesh.colors.iter().map(|c| flat[nearest(&labs, lab(*c))]).collect();
    tidy(mesh, &mut colors, 0.8);
    let mut share = vec![0.0f32; flat.len()];
    let find = |c: &[u8; 3]| flat.iter().position(|f| f == c).unwrap_or(0);
    for (c, a) in colors.iter().zip(&areas) {
        share[find(c)] += a;
    }
    let total: f32 = share.iter().sum::<f32>().max(1e-9);
    let mut order: Vec<usize> = (0..flat.len()).filter(|i| share[*i] > 0.0).collect();
    order.sort_by(|&a, &b| share[b].total_cmp(&share[a]));
    let mut rank = vec![0u8; flat.len()];
    order.iter().enumerate().for_each(|(r, &i)| rank[i] = r as u8);
    Palette {
        colors: order.iter().map(|&i| flat[i]).collect(),
        shares: order.iter().map(|&i| share[i] / total).collect(),
        index: colors.iter().map(|c| rank[find(c)]).collect(),
    }
}

fn from_lab(c: [f32; 3]) -> [u8; 3] {
    let y = (c[0] + 16.0) / 116.0;
    let f = |t: f32| if t > 0.206_897 { t * t * t } else { (t - 16.0 / 116.0) / 7.787 };
    let (x, y, z) = (f(y + c[1] / 500.0) * 0.95047, f(y), f(y - c[2] / 200.0) * 1.08883);
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ]
    .map(|v| (crate::source::linear_to_srgb(v) * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn lab_round_trip() {
        for c in [[0, 0, 0], [255, 255, 255], [200, 30, 90], [12, 140, 250]] {
            let back = from_lab(lab(c));
            assert!((0..3).all(|k| (back[k] as i32 - c[k] as i32).abs() <= 2), "{c:?} {back:?}");
        }
    }

    #[test]
    fn palette_keeps_distinct_colours() {
        let mut m = TriMesh::default();
        for i in 0..6 {
            let mut c = TriMesh::cuboid(Vec3::splat(i as f32 * 20.0), Vec3::splat(i as f32 * 20.0 + 10.0));
            let shade = [[250, 10, 10], [240, 20, 20], [10, 10, 240], [20, 15, 235], [240, 240, 240], [236, 240, 238]][i];
            c.colors.fill(shade);
            m.append(&c);
        }
        let p = reduce(&m, 3);
        assert_eq!(p.colors.len(), 3);
        assert_eq!(p.index[0], p.index[12]);
        assert_ne!(p.index[0], p.index[24]);
        assert!((p.shares.iter().sum::<f32>() - 1.0).abs() < 1e-3);
        assert!(reduce(&m, 8).colors.len() <= 8);
    }
}

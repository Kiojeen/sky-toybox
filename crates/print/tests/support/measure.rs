//! How far one mesh lies from another, for judging what simplifying and the grid cost.
#![allow(dead_code)]

use glam::Vec3;
use print::TriMesh;
use std::collections::HashMap;

/// Triangles in a hash grid, for nearest-distance queries.
pub struct Surface<'a> {
    mesh: &'a TriMesh,
    cell: f32,
    grid: HashMap<[i32; 3], Vec<u32>>,
}

impl<'a> Surface<'a> {
    pub fn new(mesh: &'a TriMesh, cell: f32) -> Self {
        let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for t in 0..mesh.triangles.len() {
            let c = mesh.corners(t);
            let lo = c[0].min(c[1]).min(c[2]);
            let hi = c[0].max(c[1]).max(c[2]);
            let (a, b) = ((lo / cell).floor().as_ivec3(), (hi / cell).floor().as_ivec3());
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        grid.entry([x, y, z]).or_default().push(t as u32);
                    }
                }
            }
        }
        Self { mesh, cell, grid }
    }

    /// Distance from `p` to the surface if it is within two cells, otherwise `None`.
    pub fn distance(&self, p: Vec3) -> Option<f32> {
        let at = (p / self.cell).floor().as_ivec3();
        let mut best = f32::MAX;
        for z in at.z - 2..=at.z + 2 {
            for y in at.y - 2..=at.y + 2 {
                for x in at.x - 2..=at.x + 2 {
                    for &t in self.grid.get(&[x, y, z]).into_iter().flatten() {
                        let [a, b, c] = self.mesh.corners(t as usize);
                        best = best.min(closest(p, a, b, c).distance(p));
                    }
                }
            }
        }
        (best < self.cell * 2.0).then_some(best)
    }
}

/// Closest point of a triangle (Ericson, Real-Time Collision Detection).
fn closest(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Sorted distances (mm) from every vertex of `from` to the surface of `to`; vertices farther than
/// two cells away are left out and counted in the second value.
pub fn vertex_distances(from: &TriMesh, to: &TriMesh) -> (Vec<f32>, usize) {
    let surface = Surface::new(to, 0.4);
    let mut far = 0;
    let mut out: Vec<f32> = from
        .positions
        .iter()
        .filter_map(|p| {
            let d = surface.distance(*p);
            far += d.is_none() as usize;
            d
        })
        .collect();
    out.sort_by(f32::total_cmp);
    (out, far)
}

/// The share (0 to 1) of a sorted list at or below which that fraction of the values lie.
pub fn at(v: &[f32], share: f32) -> f32 {
    v.get(((v.len().max(1) - 1) as f32 * share) as usize).copied().unwrap_or(0.0)
}

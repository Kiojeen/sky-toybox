//! A bounding-volume tree over one part's triangles: nearest point, rays and winding numbers.

use glam::Vec3;

const LEAF: usize = 4;

struct Node {
    lo: Vec3,
    hi: Vec3,
    /// Leaves: first triangle in `order` and how many. Inner nodes: `count == 0`, the left child
    /// is the next node and `first` is the right one.
    first: u32,
    count: u32,
    /// Largest growth of any vertex below (see [`Near`]).
    grow: f32,
    /// Area-weighted centre, summed area vector and reach: far away the triangles act as one
    /// dipole (the fast winding number of Barill et al. 2018).
    centre: Vec3,
    area: Vec3,
    reach: f32,
}

pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
    /// Corners in `order` order, for locality.
    corners: Vec<[Vec3; 3]>,
    grow: Vec<[f32; 3]>,
}

/// The triangle whose grown surface is nearest: `value` is the distance minus the growth there.
#[derive(Clone, Copy, Debug)]
pub struct Near {
    pub value: f32,
    pub distance: f32,
    pub point: Vec3,
    pub tri: u32,
    pub bary: [f32; 3],
}

/// Nearest point of a triangle as barycentric weights (Ericson, Real-Time Collision Detection).
pub fn closest_bary(p: Vec3, [a, b, c]: [Vec3; 3]) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 && d1 - d3 > 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 && d2 - d6 > 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 && (d4 - d3) + (d5 - d6) > 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-30 {
        return [1.0, 0.0, 0.0];
    }
    let (v, w) = (vb / sum, vc / sum);
    [1.0 - v - w, v, w]
}

pub fn mix3(b: [f32; 3], [x, y, z]: [Vec3; 3]) -> Vec3 {
    x * b[0] + y * b[1] + z * b[2]
}

/// Signed solid angle of a triangle over the full sphere (Van Oosterom and Strackee).
fn solid_angle(p: Vec3, [a, b, c]: [Vec3; 3]) -> f32 {
    let (a, b, c) = (a - p, b - p, c - p);
    let (la, lb, lc) = (a.length(), b.length(), c.length());
    let det = a.dot(b.cross(c));
    let div = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    det.atan2(div) / std::f32::consts::TAU
}

fn box_distance_sq(p: Vec3, lo: Vec3, hi: Vec3) -> f32 {
    (p - p.clamp(lo, hi)).length_squared()
}

impl Bvh {
    /// `grow` is how far each vertex's surface is pushed out, for [`Bvh::nearest`].
    pub fn build(points: &[Vec3], tris: &[[u32; 3]], grow: &[f32]) -> Self {
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let centres: Vec<Vec3> =
            tris.iter().map(|t| t.iter().map(|&i| points[i as usize]).sum::<Vec3>() / 3.0).collect();
        let mut tree = Bvh { nodes: Vec::with_capacity(tris.len() / 2 + 1), order: Vec::new(), corners: Vec::new(), grow: Vec::new() };
        if !tris.is_empty() {
            tree.split(points, tris, grow, &centres, &mut order, 0);
        }
        tree.corners = order.iter().map(|&t| tris[t as usize].map(|i| points[i as usize])).collect();
        tree.grow = order.iter().map(|&t| tris[t as usize].map(|i| grow.get(i as usize).copied().unwrap_or(0.0))).collect();
        tree.order = order;
        tree
    }

    fn split(&mut self, points: &[Vec3], tris: &[[u32; 3]], grow: &[f32], centres: &[Vec3], ids: &mut [u32], base: u32) {
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut clo, mut chi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut area, mut centre, mut total, mut most) = (Vec3::ZERO, Vec3::ZERO, 0.0f32, 0.0f32);
        for &t in ids.iter() {
            let idx = tris[t as usize];
            let [a, b, c] = idx.map(|i| points[i as usize]);
            lo = lo.min(a).min(b).min(c);
            hi = hi.max(a).max(b).max(c);
            let m = centres[t as usize];
            clo = clo.min(m);
            chi = chi.max(m);
            let n = (b - a).cross(c - a) * 0.5;
            let w = n.length();
            area += n;
            centre += m * w;
            total += w;
            for i in idx {
                most = most.max(grow.get(i as usize).copied().unwrap_or(0.0));
            }
        }
        let centre = if total > 0.0 { centre / total } else { (lo + hi) * 0.5 };
        let reach = ((hi - centre).max(centre - lo)).length();
        let me = self.nodes.len();
        self.nodes.push(Node { lo, hi, first: base, count: ids.len() as u32, grow: most, centre, area, reach });
        if ids.len() <= LEAF {
            return;
        }
        let ext = chi - clo;
        let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
        let mid = ids.len() / 2;
        ids.select_nth_unstable_by(mid, |&a, &b| centres[a as usize][axis].total_cmp(&centres[b as usize][axis]));
        let (left, right) = ids.split_at_mut(mid);
        self.split(points, tris, grow, centres, left, base);
        let second = self.nodes.len() as u32;
        self.split(points, tris, grow, centres, right, base + mid as u32);
        self.nodes[me].count = 0;
        self.nodes[me].first = second;
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.nodes.first().map(|n| (n.lo, n.hi)).unwrap_or((Vec3::ZERO, Vec3::ZERO))
    }

    /// The surface point with the smallest distance minus growth, if that is below `limit`.
    pub fn nearest(&self, p: Vec3, limit: f32) -> Option<Near> {
        self.nearest_facing(p, limit, Vec3::ZERO)
    }

    /// The same among triangles that do not face against `dir`.
    pub fn nearest_facing(&self, p: Vec3, limit: f32, dir: Vec3) -> Option<Near> {
        let mut best: Option<Near> = None;
        let mut bound = limit;
        if self.nodes.is_empty() {
            return None;
        }
        let mut stack = [(0u32, 0.0f32); 64];
        let mut top = 1;
        stack[0] = (0, box_distance_sq(p, self.nodes[0].lo, self.nodes[0].hi).sqrt() - self.nodes[0].grow);
        while top > 0 {
            top -= 1;
            let (ni, at_least) = stack[top];
            if at_least >= bound {
                continue;
            }
            let n = &self.nodes[ni as usize];
            if n.count > 0 {
                for k in n.first as usize..(n.first + n.count) as usize {
                    let bary = closest_bary(p, self.corners[k]);
                    let point = mix3(bary, self.corners[k]);
                    let distance = point.distance(p);
                    let g = self.grow[k];
                    let value = distance - (g[0] * bary[0] + g[1] * bary[1] + g[2] * bary[2]);
                    let [a, b, c] = self.corners[k];
                    if value < bound && (dir == Vec3::ZERO || (b - a).cross(c - a).dot(dir) > 0.0) {
                        bound = value;
                        best = Some(Near { value, distance, point, tri: self.order[k], bary });
                    }
                }
                continue;
            }
            let (l, r) = (ni + 1, n.first);
            let d = |i: u32| {
                let c = &self.nodes[i as usize];
                box_distance_sq(p, c.lo, c.hi).sqrt() - c.grow
            };
            let (dl, dr) = (d(l), d(r));
            let (near, far) = if dl <= dr { ((l, dl), (r, dr)) } else { ((r, dr), (l, dl)) };
            if top + 2 <= stack.len() {
                stack[top] = far;
                stack[top + 1] = near;
                top += 2;
            }
        }
        best
    }

    /// How many times the surface wraps around `p`: 1 inside a closed part, 0 outside.
    pub fn winding(&self, p: Vec3) -> f32 {
        if self.nodes.is_empty() {
            return 0.0;
        }
        let mut sum = 0.0;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let ni = stack[top];
            let n = &self.nodes[ni as usize];
            let to = n.centre - p;
            let d2 = to.length_squared();
            let far = 2.3 * n.reach;
            if d2 > far * far {
                sum += n.area.dot(to) / (d2 * d2.sqrt() * 2.0 * std::f32::consts::TAU);
            } else if n.count > 0 {
                for k in n.first as usize..(n.first + n.count) as usize {
                    sum += solid_angle(p, self.corners[k]);
                }
            } else if top + 2 <= stack.len() {
                stack[top] = ni + 1;
                stack[top + 1] = n.first;
                top += 2;
            }
        }
        sum
    }

    /// Distance to the first triangle along a unit ray, and which one.
    pub fn ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<(f32, u32)> {
        if self.nodes.is_empty() {
            return None;
        }
        // A zero component would make 0 × infinity below.
        let safe = |v: f32| if v.abs() < 1e-9 { 1e-9 } else { v };
        let inv = Vec3::new(safe(dir.x), safe(dir.y), safe(dir.z)).recip();
        let mut best = None;
        let mut reach = max;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let ni = stack[top];
            let n = &self.nodes[ni as usize];
            let (t0, t1) = ((n.lo - origin) * inv, (n.hi - origin) * inv);
            let enter = t0.min(t1).max_element();
            let exit = t0.max(t1).min_element();
            if exit < enter.max(0.0) || enter > reach {
                continue;
            }
            if n.count > 0 {
                for k in n.first as usize..(n.first + n.count) as usize {
                    if let Some(t) = ray_triangle(origin, dir, self.corners[k])
                        && t < reach
                    {
                        reach = t;
                        best = Some((t, self.order[k]));
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = ni + 1;
                stack[top + 1] = n.first;
                top += 2;
            }
        }
        best
    }
}

fn ray_triangle(o: Vec3, d: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (b - a, c - a);
    let h = d.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = (o - a) / det;
    let u = s.dot(h);
    let q = s.cross(e1);
    let v = d.dot(q);
    if u < 0.0 || v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q);
    (t > 0.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_queries() {
        let m = crate::mesh::TriMesh::cuboid(Vec3::splat(-1.0), Vec3::splat(1.0));
        let t = Bvh::build(&m.positions, &m.triangles, &[]);
        assert!((t.winding(Vec3::splat(0.2)) - 1.0).abs() < 1e-3);
        assert!(t.winding(Vec3::splat(2.0)).abs() < 2e-2);
        let n = t.nearest(Vec3::new(0.1, 0.2, 3.0), f32::MAX).unwrap();
        assert!((n.distance - 2.0).abs() < 1e-5);
        assert!(t.nearest(Vec3::new(0.1, 0.2, 3.0), 1.0).is_none());
        let (d, _) = t.ray(Vec3::new(0.1, 0.2, 3.0), Vec3::NEG_Z, 10.0).unwrap();
        assert!((d - 2.0).abs() < 1e-5);
    }
}

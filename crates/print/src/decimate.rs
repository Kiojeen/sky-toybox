//! Fewer triangles where the surface is flat and evenly coloured (quadric error metrics, Garland
//! and Heckbert 1997), never at the cost of a closed two-sided surface.

use glam::{DVec3, Vec3};
use data::game::progress::Progress;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::color::lab;
use crate::extract::Surface;
use crate::mesh::TriMesh;
use crate::par;

/// Symmetric 4×4 matrix: squared distance to a set of planes, weighted by area.
#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn plane(n: DVec3, d: f64, w: f64) -> Self {
        Self([n.x * n.x, n.x * n.y, n.x * n.z, n.x * d, n.y * n.y, n.y * n.z, n.y * d, n.z * n.z, n.z * d, d * d].map(|v| v * w))
    }

    fn add(&mut self, o: &Self) {
        for (a, b) in self.0.iter_mut().zip(o.0) {
            *a += b;
        }
    }

    fn at(&self, p: DVec3) -> f64 {
        let q = &self.0;
        q[0] * p.x * p.x
            + 2.0 * (q[1] * p.x * p.y + q[2] * p.x * p.z + q[3] * p.x)
            + q[4] * p.y * p.y
            + 2.0 * (q[5] * p.y * p.z + q[6] * p.y)
            + q[7] * p.z * p.z
            + 2.0 * q[8] * p.z
            + q[9]
    }

    fn lowest(&self) -> Option<DVec3> {
        let q = &self.0;
        let m = glam::DMat3::from_cols(
            DVec3::new(q[0], q[1], q[2]),
            DVec3::new(q[1], q[4], q[5]),
            DVec3::new(q[2], q[5], q[7]),
        );
        let size = q[0] + q[4] + q[7];
        // Flat or cylindrical spots have no single lowest point.
        if m.determinant().abs() < 1e-4 * size * size * size {
            return None;
        }
        Some(m.inverse() * -DVec3::new(q[3], q[6], q[8]))
    }
}

struct Candidate {
    cost: f32,
    a: u32,
    b: u32,
    stamp: u32,
    to: Vec3,
}

impl PartialEq for Candidate {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Candidate {}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Candidate {
    /// The heap gives the largest first, so the cheapest candidate counts as largest. Ties are
    /// broken by vertex number to make runs repeatable.
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then(o.a.cmp(&self.a)).then(o.b.cmp(&self.b))
    }
}

struct Work {
    points: Vec<Vec3>,
    labs: Vec<[f32; 3]>,
    colors: Vec<[u8; 3]>,
    quadrics: Vec<Quadric>,
    tris: Vec<[u32; 3]>,
    alive: Vec<bool>,
    around: Vec<Vec<u32>>,
    stamp: Vec<u32>,
    color_weight: f32,
    /// Vertices that must stay: the seams between slices simplified in parallel.
    locked: Vec<bool>,
}

/// Below this a surface is simplified in one go.
const SLICE: usize = 40_000;

/// How far to simplify: as far as the error allows, but to at least `cap` triangles and not below
/// `floor`. Equal numbers give that exact count.
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub floor: usize,
    pub cap: usize,
}

impl Goal {
    pub fn exactly(n: usize) -> Self {
        Self { floor: n, cap: n }
    }

    /// Fewest triangles that keep the error small, but never more than `cap`.
    pub fn within(cap: usize) -> Self {
        Self { floor: 1000, cap }
    }

    /// The share of the work a slice with `share` of the triangles takes.
    fn part(self, share: f64) -> Self {
        Self { floor: (self.floor as f64 * share) as usize, cap: (self.cap as f64 * share) as usize }
    }
}

/// Simplifies until every further step would move the surface more than `max_error` mm, or the
/// goal is reached; goes on past the error only while there are more triangles than the cap.
/// `color_weight` (mm of error per unit of Lab difference) keeps painted edges such as eyes in
/// place.
pub fn simplify(surface: Surface, goal: Goal, max_error: f32, color_weight: f32, progress: &Progress) -> anyhow::Result<Surface> {
    let total = surface.mesh.triangles.len();
    if total <= goal.floor {
        return Ok(surface);
    }
    // First horizontal slices side by side, with their seams fixed, down to a little above the
    // goal; then the whole in one go, which also thins out the seams.
    let rough = Goal { floor: goal.floor, cap: goal.cap + goal.cap / 3 };
    let slices = total.div_ceil(SLICE);
    let mut surface = surface;
    if slices > 2 && total > rough.floor + SLICE * 2 {
        let mesh = &surface.mesh;
        let height = |t: usize| mesh.triangles[t].iter().map(|&i| mesh.positions[i as usize].z).sum::<f32>();
        let mut order: Vec<u32> = (0..total as u32).collect();
        order.sort_by(|&a, &b| height(a as usize).total_cmp(&height(b as usize)));
        let mut owner = vec![u32::MAX; mesh.positions.len()];
        let mut seam = vec![false; mesh.positions.len()];
        let lists: Vec<&[u32]> = order.chunks(total.div_ceil(slices)).collect();
        for (s, list) in lists.iter().enumerate() {
            for &t in *list {
                for i in mesh.triangles[t as usize] {
                    let o = &mut owner[i as usize];
                    if *o == u32::MAX {
                        *o = s as u32;
                    } else if *o != s as u32 {
                        seam[i as usize] = true;
                    }
                }
            }
        }
        progress.set_stage("Simplifying", lists.len() * 2);
        let quiet = Progress::default();
        let parts = par::map(lists.len(), 1, progress, |s| {
            let list = lists[s];
            let mut ids: Vec<u32> = list.iter().flat_map(|&t| mesh.triangles[t as usize]).collect();
            ids.sort_unstable();
            ids.dedup();
            let find = |i: u32| ids.binary_search(&i).unwrap_or(0) as u32;
            let part = Surface {
                mesh: TriMesh {
                    positions: ids.iter().map(|&i| mesh.positions[i as usize]).collect(),
                    triangles: list.iter().map(|&t| mesh.triangles[t as usize].map(find)).collect(),
                    ..Default::default()
                },
                vertex_colors: ids.iter().map(|&i| surface.vertex_colors[i as usize]).collect(),
            };
            let locked: Vec<bool> = ids.iter().map(|&i| seam[i as usize]).collect();
            let goal = rough.part(list.len() as f64 / total as f64);
            let (out, names) = reduce(part, locked, goal, max_error, color_weight, &quiet, progress)?;
            // Vertices keep their old number so the seams join again.
            anyhow::Ok((out, names.into_iter().map(|i| ids[i as usize]).collect::<Vec<u32>>()))
        })?;
        let mut joined = Surface { mesh: TriMesh::default(), vertex_colors: Vec::new() };
        let mut number = vec![u32::MAX; mesh.positions.len()];
        for part in parts {
            let (part, names) = part?;
            let map: Vec<u32> = names
                .iter()
                .enumerate()
                .map(|(i, &old)| {
                    let n = &mut number[old as usize];
                    if *n == u32::MAX {
                        *n = joined.mesh.positions.len() as u32;
                        joined.mesh.positions.push(part.mesh.positions[i]);
                        joined.vertex_colors.push(part.vertex_colors[i]);
                    }
                    *n
                })
                .collect();
            for t in &part.mesh.triangles {
                joined.mesh.push(t.map(|i| map[i as usize]), [200; 3], Default::default());
            }
        }
        surface = joined;
    }
    let left = surface.mesh.triangles.len();
    if left > goal.floor {
        progress.set_stage("Simplifying", left - goal.floor);
        let locked = vec![false; surface.mesh.positions.len()];
        surface = reduce(surface, locked, goal, max_error, color_weight, progress, progress)?.0;
    }
    Ok(surface)
}

/// One sequential run. Also returns, for each vertex left, its number in the input.
fn reduce(
    surface: Surface,
    locked: Vec<bool>,
    goal: Goal,
    max_error: f32,
    color_weight: f32,
    progress: &Progress,
    cancel: &Progress,
) -> anyhow::Result<(Surface, Vec<u32>)> {
    let Surface { mesh, vertex_colors } = surface;
    let (start, list) = mesh.vertex_triangles();
    let n = mesh.positions.len();
    let mut quadrics = vec![Quadric::default(); n];
    for t in 0..mesh.triangles.len() {
        let c = mesh.cross(t).as_dvec3();
        let area = c.length() * 0.5;
        if area < 1e-12 {
            continue;
        }
        let normal = c.normalize();
        let d = -normal.dot(mesh.positions[mesh.triangles[t][0] as usize].as_dvec3());
        let q = Quadric::plane(normal, d, area);
        for i in mesh.triangles[t] {
            quadrics[i as usize].add(&q);
        }
    }
    let mut w = Work {
        labs: vertex_colors.iter().map(|c| lab(*c)).collect(),
        colors: vertex_colors,
        quadrics,
        alive: vec![true; mesh.triangles.len()],
        around: (0..n).map(|v| list[start[v] as usize..start[v + 1] as usize].to_vec()).collect(),
        stamp: vec![0; n],
        points: mesh.positions,
        tris: mesh.triangles,
        color_weight,
        locked,
    };
    let mut first = Vec::with_capacity(w.tris.len() * 3 / 2);
    for t in &w.tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a < b && w.movable(a, b) {
                first.push(w.candidate(a, b));
            }
        }
    }
    let mut heap = BinaryHeap::from(first);
    let mut left = w.tris.len();
    let limit = max_error * max_error;
    let mut near = Vec::new();
    let mut ticks = 0u32;
    while left > goal.floor {
        let Some(c) = heap.pop() else { break };
        if c.cost > limit && left <= goal.cap {
            break;
        }
        if w.stamp[c.a as usize].wrapping_add(w.stamp[c.b as usize]) != c.stamp
            || w.around[c.a as usize].is_empty()
            || w.around[c.b as usize].is_empty()
        {
            continue;
        }
        ticks += 1;
        if ticks.is_multiple_of(4096) {
            cancel.check_cancelled()?;
        }
        if !w.allowed(&c, &mut near) {
            continue;
        }
        left -= 2;
        progress.step();
        progress.step();
        w.collapse(&c);
        // `near` still holds the ring of the pair; it is now the ring of `a`.
        for &v in &near {
            if w.movable(c.a, v) {
                heap.push(w.candidate(c.a.min(v), c.a.max(v)));
            }
        }
    }
    let mut out = TriMesh::default();
    let mut colors = Vec::new();
    let mut names = Vec::new();
    let mut map = vec![u32::MAX; w.points.len()];
    for (t, tri) in w.tris.iter().enumerate() {
        if !w.alive[t] {
            continue;
        }
        let tri = tri.map(|i| {
            let m = &mut map[i as usize];
            if *m == u32::MAX {
                *m = out.positions.len() as u32;
                out.positions.push(w.points[i as usize]);
                colors.push(w.colors[i as usize]);
                names.push(i);
            }
            *m
        });
        out.push(tri, [200; 3], Default::default());
    }
    Ok((Surface { mesh: out, vertex_colors: colors }, names))
}

impl Work {
    fn movable(&self, a: u32, b: u32) -> bool {
        !self.locked[a as usize] && !self.locked[b as usize]
    }

    fn candidate(&self, a: u32, b: u32) -> Candidate {
        let mut q = self.quadrics[a as usize];
        q.add(&self.quadrics[b as usize]);
        let (pa, pb) = (self.points[a as usize], self.points[b as usize]);
        let mid = (pa + pb) * 0.5;
        let len2 = pa.distance_squared(pb);
        let best = q.lowest().map(|p| p.as_vec3()).filter(|p| p.is_finite() && p.distance_squared(mid) < len2);
        let mut to = mid;
        let mut cost = f64::MAX;
        for p in [best, Some(mid), Some(pa), Some(pb)].into_iter().flatten() {
            let c = q.at(p.as_dvec3());
            if c < cost {
                cost = c;
                to = p;
            }
            if best.is_some() {
                break;
            }
        }
        // Mean squared distance: the quadric is weighted by area.
        let (la, lb) = (self.labs[a as usize], self.labs[b as usize]);
        let dc = (0..3).map(|k| (la[k] - lb[k]).powi(2)).sum::<f32>();
        // The small length term spends the budget on well-shaped triangles where all is flat.
        let cost = cost.max(0.0) as f32 * 3.0 / len2.max(1e-6).max(self.ring_area(a, b))
            + dc * self.color_weight * self.color_weight * len2
            + len2 * 1e-6;
        Candidate { cost, a, b, stamp: self.stamp[a as usize].wrapping_add(self.stamp[b as usize]), to }
    }

    /// Area that went into both quadrics, for turning their sum back into a mean.
    fn ring_area(&self, a: u32, b: u32) -> f32 {
        let trace = |v: u32| {
            let q = &self.quadrics[v as usize].0;
            (q[0] + q[4] + q[7]) as f32
        };
        trace(a) + trace(b)
    }

    /// Whether joining the pair keeps the surface two-sided and does not fold it. Fills `near`
    /// with every vertex next to either end.
    fn allowed(&self, c: &Candidate, near: &mut Vec<u32>) -> bool {
        near.clear();
        let ring = |v: u32, near: &mut Vec<u32>, from: usize| {
            for &t in &self.around[v as usize] {
                for i in self.tris[t as usize] {
                    if i != c.a && i != c.b && !near[from..].contains(&i) {
                        near.push(i);
                    }
                }
            }
        };
        ring(c.a, near, 0);
        let first = near.len();
        ring(c.b, near, first);
        let total = near.len();
        // Link condition: an inner edge shares exactly the two vertices opposite it.
        let mut k = first;
        while k < near.len() {
            if near[..first].contains(&near[k]) {
                near.swap_remove(k);
            } else {
                k += 1;
            }
        }
        if total - near.len() != 2 || near.len() < 4 {
            return false;
        }
        for (v, other) in [(c.a, c.b), (c.b, c.a)] {
            for &t in &self.around[v as usize] {
                let tri = self.tris[t as usize];
                if tri.contains(&other) {
                    continue;
                }
                let old = tri.map(|i| self.points[i as usize]);
                let new = tri.map(|i| if i == v { c.to } else { self.points[i as usize] });
                let n0 = (old[1] - old[0]).cross(old[2] - old[0]);
                let e = [new[1] - new[0], new[2] - new[1], new[0] - new[2]];
                let n1 = e[0].cross(-e[2]);
                let (l0, l1) = (n0.length(), n1.length());
                // Turned over, or squeezed to a needle.
                let longest = e.iter().map(|v| v.length_squared()).fold(0.0, f32::max);
                if l1 < 0.02 * longest || (l0 > 1e-9 && n0.dot(n1) < 0.3 * l0 * l1) {
                    return false;
                }
            }
        }
        true
    }

    fn collapse(&mut self, c: &Candidate) {
        let (a, b) = (c.a as usize, c.b as usize);
        // The colour of the nearer end, so painted edges do not smear.
        if self.points[b].distance_squared(c.to) < self.points[a].distance_squared(c.to) {
            self.colors[a] = self.colors[b];
            self.labs[a] = self.labs[b];
        }
        self.points[a] = c.to;
        let q = self.quadrics[b];
        self.quadrics[a].add(&q);
        let from_b = std::mem::take(&mut self.around[b]);
        for t in from_b {
            let tri = &mut self.tris[t as usize];
            if tri.contains(&c.a) {
                self.alive[t as usize] = false;
                for i in *tri {
                    if i != c.b {
                        self.around[i as usize].retain(|&x| x != t);
                    }
                }
            } else {
                for i in tri.iter_mut() {
                    if *i == c.b {
                        *i = c.a;
                    }
                }
                self.around[a].push(t);
            }
        }
        // `a` moved: candidates computed before are out of date.
        self.stamp[a] = self.stamp[a].wrapping_add(0x9E37);
        self.stamp[b] = self.stamp[b].wrapping_add(0x5BD1);
    }
}

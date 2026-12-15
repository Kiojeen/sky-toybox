//! Flat drawings turned into triangles: closed outlines go in (cross-sections, stand outlines,
//! letters), overlaps are resolved, and every triangle comes out knowing which outlines it lies in.
//!
//! Coordinates are whole numbers of 1/65536 mm, so every side test is exact and nothing can fall
//! through a rounding gap. The triangulation is constrained Delaunay (Sloan 1993).

use glam::Vec2;
use std::collections::HashMap;

/// Grid steps per millimetre.
const UNIT: f64 = 65536.0;
/// Kinds of outline that are told apart.
pub const SETS: usize = 3;
const NONE: u32 = u32::MAX;

type P = [i64; 2];

fn orient(a: P, b: P, c: P) -> i64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether `d` lies inside the circle through the counter-clockwise triangle `abc`.
fn in_circle(a: P, b: P, c: P, d: P) -> bool {
    let r = |p: P| {
        let (x, y) = ((p[0] - d[0]) as i128, (p[1] - d[1]) as i128);
        (x, y, x * x + y * y)
    };
    let ((ax, ay, a2), (bx, by, b2), (cx, cy, c2)) = (r(a), r(b), r(c));
    ax * (by * c2 - b2 * cy) - ay * (bx * c2 - b2 * cx) + a2 * (bx * cy - by * cx) > 0
}

#[derive(Clone, Copy)]
struct Segment {
    a: u32,
    b: u32,
    /// Outline kind, or `SETS` for a line that only has to appear as edges.
    set: u8,
    /// The line as it was drawn.
    drawn: u32,
}

#[derive(Default)]
pub struct Drawing {
    points: Vec<P>,
    ids: HashMap<P, u32>,
    segments: Vec<Segment>,
    lines: u32,
}

pub struct Flat {
    points: Vec<P>,
    pub tris: Vec<[u32; 3]>,
    /// For each triangle how many times each kind of outline runs around it.
    pub wind: Vec<[i32; SETS]>,
    /// Across each triangle's edge `k → k + 1`, or `u32::MAX` outside.
    pub across: Vec<[u32; 3]>,
    /// The points of every drawn line from its start to its end, in drawing order.
    chains: Vec<Vec<u32>>,
}

impl Drawing {
    pub fn point(&mut self, p: Vec2) -> u32 {
        self.add([(p.x as f64 * UNIT).round() as i64, (p.y as f64 * UNIT).round() as i64])
    }

    fn add(&mut self, q: P) -> u32 {
        *self.ids.entry(q).or_insert_with(|| {
            self.points.push(q);
            self.points.len() as u32 - 1
        })
    }

    /// A line of an outline with the filled side on its left. Returns its number for
    /// [`Flat::chain`].
    pub fn line(&mut self, a: u32, b: u32, set: usize) -> u32 {
        self.segments.push(Segment { a, b, set: set as u8, drawn: self.lines });
        self.lines += 1;
        self.lines - 1
    }

    /// A line that must become triangle edges but bounds nothing.
    pub fn fence(&mut self, a: u32, b: u32) -> u32 {
        self.line(a, b, SETS)
    }

    pub fn outline(&mut self, points: &[Vec2], set: usize) -> Vec<u32> {
        let ids: Vec<u32> = points.iter().map(|p| self.point(*p)).collect();
        (0..ids.len()).map(|i| self.line(ids[i], ids[(i + 1) % ids.len()], set)).collect()
    }

    /// Ends of all lines drawn so far.
    pub fn line_points(&self) -> Vec<Vec2> {
        self.segments.iter().map(|s| to_mm(self.points[s.a as usize])).collect()
    }

    /// Splits lines where they cross, touch or overlap, until none does.
    fn untangle(&mut self) -> anyhow::Result<()> {
        for _ in 0..40 {
            self.segments.retain(|s| s.a != s.b);
            if !self.split_once() {
                return Ok(());
            }
        }
        anyhow::bail!("The outlines could not be joined")
    }

    fn split_once(&mut self) -> bool {
        let n = self.segments.len();
        if n == 0 {
            return false;
        }
        let total: f64 = self
            .segments
            .iter()
            .map(|s| {
                let (a, b) = (self.points[s.a as usize], self.points[s.b as usize]);
                ((a[0] - b[0]).abs() + (a[1] - b[1]).abs()) as f64
            })
            .sum();
        let side = ((total / n as f64) * 1.5).max(64.0) as i64;
        let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        for (i, s) in self.segments.iter().enumerate() {
            let (a, b) = (self.points[s.a as usize], self.points[s.b as usize]);
            for x in a[0].min(b[0]).div_euclid(side)..=a[0].max(b[0]).div_euclid(side) {
                for y in a[1].min(b[1]).div_euclid(side)..=a[1].max(b[1]).div_euclid(side) {
                    grid.entry((x, y)).or_default().push(i as u32);
                }
            }
        }
        let mut pairs: Vec<(u32, u32)> = grid
            .values()
            .flat_map(|v| v.iter().enumerate().flat_map(move |(k, &i)| v[k + 1..].iter().map(move |&j| (i.min(j), i.max(j)))))
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        let mut cuts: HashMap<u32, Vec<u32>> = HashMap::new();
        for (i, j) in pairs {
            let (s, t) = (self.segments[i as usize], self.segments[j as usize]);
            let [a, b, c, d] = [s.a, s.b, t.a, t.b].map(|v| self.points[v as usize]);
            let (o1, o2, o3, o4) = (orient(a, b, c), orient(a, b, d), orient(c, d, a), orient(c, d, b));
            let mut touched = false;
            // An end of one on the inside of the other.
            for (o, v, p, (q, r), line) in
                [(o1, t.a, c, (a, b), i), (o2, t.b, d, (a, b), i), (o3, s.a, a, (c, d), j), (o4, s.b, b, (c, d), j)]
            {
                if o == 0 && p != q && p != r && between(q, r, p) {
                    cuts.entry(line).or_default().push(v);
                    touched = true;
                }
            }
            if touched || (o1 > 0) == (o2 > 0) || (o3 > 0) == (o4 > 0) || o1 == 0 || o2 == 0 || o3 == 0 || o4 == 0 {
                continue;
            }
            let k = o1 as f64 / (o1 as f64 - o2 as f64);
            let x = [c[0] + ((d[0] - c[0]) as f64 * k).round() as i64, c[1] + ((d[1] - c[1]) as f64 * k).round() as i64];
            let v = self.add(x);
            for (line, ends) in [(i, [s.a, s.b]), (j, [t.a, t.b])] {
                if !ends.contains(&v) {
                    cuts.entry(line).or_default().push(v);
                }
            }
        }
        if cuts.is_empty() {
            return false;
        }
        let old = std::mem::take(&mut self.segments);
        for (i, s) in old.into_iter().enumerate() {
            let Some(mut at) = cuts.remove(&(i as u32)) else {
                self.segments.push(s);
                continue;
            };
            let a = self.points[s.a as usize];
            let far = |v: &u32| {
                let p = self.points[*v as usize];
                ((p[0] - a[0]) as i128).pow(2) + ((p[1] - a[1]) as i128).pow(2)
            };
            at.sort_by_key(far);
            at.dedup();
            at.push(s.b);
            let mut from = s.a;
            for to in at {
                self.segments.push(Segment { a: from, b: to, ..s });
                from = to;
            }
        }
        true
    }

    pub fn triangulate(mut self) -> anyhow::Result<Flat> {
        self.untangle()?;
        anyhow::ensure!(self.segments.len() >= 3, "The outline is empty");
        let mut mesh = Delaunay::new(&self.points);
        let mut used: Vec<u32> = self.segments.iter().flat_map(|s| [s.a, s.b]).collect();
        used.sort_unstable();
        used.dedup();
        // Neighbouring points one after another keep the search for each short: strips, walked to
        // and fro.
        let side = ((mesh.size as f64) / (used.len() as f64).sqrt()).max(1.0) as i64;
        used.sort_by_key(|&i| {
            let p = self.points[i as usize];
            let strip = p[1].div_euclid(side);
            (strip, if strip & 1 == 0 { p[0] } else { -p[0] })
        });
        for i in used {
            mesh.insert(i)?;
        }
        let mut walls: HashMap<(u32, u32), [i32; SETS]> = HashMap::new();
        for s in &self.segments {
            let (key, sign) = if s.a < s.b { ((s.a, s.b), 1) } else { ((s.b, s.a), -1) };
            let w = walls.entry(key).or_default();
            if (s.set as usize) < SETS {
                w[s.set as usize] += sign;
            }
        }
        let mut list: Vec<(u32, u32)> = walls.keys().copied().collect();
        list.sort_unstable();
        for (a, b) in list {
            mesh.force(a, b, &walls)?;
        }

        // Windings spread from the outside in, changing at every outline crossed.
        let n = mesh.tris.len();
        let mut wind: Vec<Option<[i32; SETS]>> = vec![None; n];
        let first = self.points.len() as u32;
        let mut stack = Vec::new();
        for t in 0..n {
            if mesh.tris[t].iter().all(|&v| v >= first) || mesh.across[t].contains(&NONE) {
                wind[t] = Some([0; SETS]);
                stack.push(t);
            }
        }
        while let Some(t) = stack.pop() {
            let here = wind[t].unwrap();
            for k in 0..3 {
                let o = mesh.across[t][k] as usize;
                if o == NONE as usize || wind[o].is_some() {
                    continue;
                }
                let (u, v) = (mesh.tris[t][k], mesh.tris[t][(k + 1) % 3]);
                let mut there = here;
                if let Some(w) = walls.get(&(u.min(v), u.max(v))) {
                    for (x, d) in there.iter_mut().zip(w) {
                        *x -= if u < v { *d } else { -*d };
                    }
                }
                wind[o] = Some(there);
                stack.push(o);
            }
        }
        let mut number = vec![NONE; n];
        let mut tris = Vec::new();
        let mut winds = Vec::new();
        for t in 0..n {
            if mesh.tris[t].iter().all(|&v| v < first) {
                number[t] = tris.len() as u32;
                tris.push(mesh.tris[t]);
                winds.push(wind[t].unwrap_or([0; SETS]));
            }
        }
        let across = (0..n)
            .filter(|t| number[*t] != NONE)
            .map(|t| mesh.across[t].map(|o| if o == NONE { NONE } else { number[o as usize] }))
            .collect();
        let mut chains: Vec<Vec<u32>> = vec![Vec::new(); self.lines as usize];
        for s in &self.segments {
            // Pieces of one line stay in order while it is split.
            let c = &mut chains[s.drawn as usize];
            if c.is_empty() {
                c.push(s.a);
            }
            c.push(s.b);
        }
        Ok(Flat { points: self.points, tris, wind: winds, across, chains })
    }
}

impl Flat {
    pub fn place(&self, i: u32) -> Vec2 {
        to_mm(self.points[i as usize])
    }

    /// The points along a drawn line; empty when it was too short to exist.
    pub fn chain(&self, line: u32) -> &[u32] {
        &self.chains[line as usize]
    }
}

fn to_mm(p: P) -> Vec2 {
    Vec2::new((p[0] as f64 / UNIT) as f32, (p[1] as f64 / UNIT) as f32)
}

fn between(a: P, b: P, p: P) -> bool {
    p[0] >= a[0].min(b[0]) && p[0] <= a[0].max(b[0]) && p[1] >= a[1].min(b[1]) && p[1] <= a[1].max(b[1])
}

struct Delaunay {
    points: Vec<P>,
    size: i64,
    /// Counter-clockwise.
    tris: Vec<[u32; 3]>,
    /// Neighbour across the edge from corner `k` to `k + 1`.
    across: Vec<[u32; 3]>,
    /// Some triangle at each point.
    at: Vec<u32>,
    last: u32,
}

impl Delaunay {
    fn new(points: &[P]) -> Self {
        let lo = [0, 1].map(|k| points.iter().map(|p| p[k]).min().unwrap_or(0));
        let hi = [0, 1].map(|k| points.iter().map(|p| p[k]).max().unwrap_or(0));
        let size = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1024);
        let (cx, cy) = ((lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2);
        let n = points.len() as u32;
        let mut points = points.to_vec();
        points.extend([[cx - 20 * size, cy - 12 * size], [cx + 20 * size, cy - 12 * size], [cx, cy + 22 * size]]);
        let mut at = vec![NONE; points.len()];
        at[n as usize..].fill(0);
        Self { points, size, tris: vec![[n, n + 1, n + 2]], across: vec![[NONE; 3]], at, last: 0 }
    }

    fn p(&self, i: u32) -> P {
        self.points[i as usize]
    }

    fn set(&mut self, t: u32, tri: [u32; 3], across: [u32; 3]) {
        self.tris[t as usize] = tri;
        self.across[t as usize] = across;
        for v in tri {
            self.at[v as usize] = t;
        }
    }

    /// Tells `of` that its neighbour `old` is now `new`.
    fn relink(&mut self, of: u32, old: u32, new: u32) {
        if of != NONE {
            for x in &mut self.across[of as usize] {
                if *x == old {
                    *x = new;
                    return;
                }
            }
        }
    }

    fn new_tri(&mut self) -> u32 {
        self.tris.push([0; 3]);
        self.across.push([NONE; 3]);
        self.tris.len() as u32 - 1
    }

    fn insert(&mut self, v: u32) -> anyhow::Result<()> {
        let p = self.p(v);
        let mut t = self.last;
        let mut steps = 0;
        let mut turn = 0;
        'walk: loop {
            steps += 1;
            anyhow::ensure!(steps < 4 * self.tris.len() + 100, "The outline could not be filled");
            let tri = self.tris[t as usize];
            turn = (turn + 1) % 3;
            for i in 0..3 {
                let k = (i + turn) % 3;
                if orient(self.p(tri[k]), self.p(tri[(k + 1) % 3]), p) < 0 {
                    t = self.across[t as usize][k];
                    anyhow::ensure!(t != NONE, "The outline could not be filled");
                    continue 'walk;
                }
            }
            break;
        }
        let tri = self.tris[t as usize];
        let n = self.across[t as usize];
        let on = (0..3).find(|&k| orient(self.p(tri[k]), self.p(tri[(k + 1) % 3]), p) == 0);
        let mut check = Vec::new();
        if let Some(k) = on {
            // On an edge: both triangles at it become two.
            let (a, b, c) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            let (nab, nbc, nca) = (n[k], n[(k + 1) % 3], n[(k + 2) % 3]);
            let t2 = self.new_tri();
            if nab == NONE {
                anyhow::bail!("The outline could not be filled");
            }
            let o = nab;
            let ko = self.across[o as usize].iter().position(|&x| x == t).unwrap_or(0);
            let otri = self.tris[o as usize];
            let d = otri[(ko + 2) % 3];
            // In the other triangle the edge runs b → a.
            let (nad, ndb) = (self.across[o as usize][(ko + 1) % 3], self.across[o as usize][(ko + 2) % 3]);
            let o2 = self.new_tri();
            self.set(t, [a, v, c], [o2, t2, nca]);
            self.set(t2, [v, b, c], [o, nbc, t]);
            self.relink(nbc, t, t2);
            self.set(o, [b, v, d], [t2, o2, ndb]);
            self.set(o2, [v, a, d], [t, nad, o]);
            self.relink(nad, o, o2);
            check.extend([(t, 2), (t2, 1), (o, 2), (o2, 1)]);
        } else {
            let [a, b, c] = tri;
            let (t2, t3) = (self.new_tri(), self.new_tri());
            self.set(t, [a, b, v], [n[0], t2, t3]);
            self.set(t2, [b, c, v], [n[1], t3, t]);
            self.set(t3, [c, a, v], [n[2], t, t2]);
            self.relink(n[1], t, t2);
            self.relink(n[2], t, t3);
            check.extend([(t, 0), (t2, 0), (t3, 0)]);
        }
        self.last = t;
        while let Some((t, k)) = check.pop() {
            let o = self.across[t as usize][k];
            if o == NONE {
                continue;
            }
            let ko = self.across[o as usize].iter().position(|&x| x == t).unwrap_or(0);
            let d = self.tris[o as usize][(ko + 2) % 3];
            let [a, b, c] = self.tris[t as usize].map(|i| self.p(i));
            if in_circle(a, b, c, self.p(d)) {
                self.flip(t, k, o, ko);
                // After the flip both hold `v`; the edges opposite it are to be looked at.
                for x in [t, o] {
                    if let Some(i) = self.tris[x as usize].iter().position(|&i| i == v) {
                        check.push((x, (i + 1) % 3));
                    }
                }
            }
        }
        Ok(())
    }

    /// Swaps the edge shared by `t` (its edge `k`) and `o` (its edge `ko`) for the other diagonal.
    fn flip(&mut self, t: u32, k: usize, o: u32, ko: usize) {
        let (tt, nt) = (self.tris[t as usize], self.across[t as usize]);
        let (to, no) = (self.tris[o as usize], self.across[o as usize]);
        let (a, b, c) = (tt[k], tt[(k + 1) % 3], tt[(k + 2) % 3]);
        let d = to[(ko + 2) % 3];
        let (nbc, nca) = (nt[(k + 1) % 3], nt[(k + 2) % 3]);
        let (nad, ndb) = (no[(ko + 1) % 3], no[(ko + 2) % 3]);
        self.set(t, [a, d, c], [nad, o, nca]);
        self.set(o, [d, b, c], [ndb, nbc, t]);
        self.relink(nad, o, t);
        self.relink(nbc, t, o);
    }

    /// The triangle and edge number of `a → b`, if they are joined.
    fn edge(&self, a: u32, b: u32) -> Option<(u32, usize)> {
        let start = self.at[a as usize];
        let mut t = start;
        loop {
            let tri = self.tris[t as usize];
            let i = tri.iter().position(|&v| v == a)?;
            if tri[(i + 1) % 3] == b {
                return Some((t, i));
            }
            // Counter-clockwise around `a`.
            t = self.across[t as usize][(i + 2) % 3];
            if t == start || t == NONE {
                return None;
            }
        }
    }

    /// Makes `a – b` an edge by swapping the ones it crosses.
    fn force(&mut self, a: u32, b: u32, walls: &HashMap<(u32, u32), [i32; SETS]>) -> anyhow::Result<()> {
        if self.edge(a, b).is_some() || self.edge(b, a).is_some() {
            return Ok(());
        }
        let (pa, pb) = (self.p(a), self.p(b));
        let crosses = |s: &Self, u: u32, v: u32| {
            if [u, v].iter().any(|x| *x == a || *x == b) {
                return false;
            }
            let (pu, pv) = (s.p(u), s.p(v));
            (orient(pa, pb, pu) > 0) != (orient(pa, pb, pv) > 0) && (orient(pu, pv, pa) > 0) != (orient(pu, pv, pb) > 0)
        };
        // The first crossed edge is opposite `a` in the triangle the line leaves through.
        let mut queue = std::collections::VecDeque::new();
        let start = self.at[a as usize];
        let mut t = start;
        let mut found = None;
        loop {
            let tri = self.tris[t as usize];
            let Some(i) = tri.iter().position(|&v| v == a) else { break };
            let (u, v) = (tri[(i + 1) % 3], tri[(i + 2) % 3]);
            if orient(pa, pb, self.p(u)) < 0 && orient(pa, pb, self.p(v)) > 0 {
                found = Some((t, u, v));
                break;
            }
            t = self.across[t as usize][(i + 2) % 3];
            if t == start || t == NONE {
                break;
            }
        }
        let Some((mut t, mut u, mut v)) = found else { anyhow::bail!("The outline could not be filled") };
        for _ in 0..self.tris.len() + 1 {
            queue.push_back((u, v));
            let i = self.tris[t as usize].iter().position(|&x| x == u).unwrap_or(0);
            let o = self.across[t as usize][i];
            anyhow::ensure!(o != NONE, "The outline could not be filled");
            let w = self.tris[o as usize].into_iter().find(|x| *x != u && *x != v).unwrap_or(b);
            if w == b {
                break;
            }
            t = o;
            // `u` stays on the right of the line, `v` on its left; both seen from inside `t`.
            if orient(pa, pb, self.p(w)) > 0 {
                v = w;
            } else {
                u = w;
            }
        }
        let mut made = Vec::new();
        let mut tries = 0;
        let most = 60 * (queue.len() + 4) * (queue.len() + 4);
        while let Some((u, v)) = queue.pop_front() {
            tries += 1;
            anyhow::ensure!(tries < most, "The outline could not be filled");
            let Some((t, k)) = self.edge(u, v) else { continue };
            anyhow::ensure!(!walls.contains_key(&(u.min(v), u.max(v))), "Two outlines cross");
            let o = self.across[t as usize][k];
            let ko = self.across[o as usize].iter().position(|&x| x == t).unwrap_or(0);
            let c = self.tris[t as usize][(k + 2) % 3];
            let d = self.tris[o as usize][(ko + 2) % 3];
            // Only a convex pair can be swapped; otherwise its turn comes later.
            let convex = orient(self.p(c), self.p(d), self.p(u)) != 0
                && orient(self.p(c), self.p(d), self.p(v)) != 0
                && (orient(self.p(c), self.p(d), self.p(u)) > 0) != (orient(self.p(c), self.p(d), self.p(v)) > 0);
            if !convex {
                queue.push_back((u, v));
                continue;
            }
            self.flip(t, k, o, ko);
            if crosses(self, c, d) {
                queue.push_back((c, d));
            } else {
                made.push((c, d));
            }
        }
        // The new edges beside the line may be improved.
        for _ in 0..4 {
            let mut changed = false;
            for e in made.iter_mut() {
                let (u, v) = *e;
                if (u.min(v), u.max(v)) == (a.min(b), a.max(b)) || walls.contains_key(&(u.min(v), u.max(v))) {
                    continue;
                }
                let Some((t, k)) = self.edge(u, v) else { continue };
                let o = self.across[t as usize][k];
                if o == NONE {
                    continue;
                }
                let ko = self.across[o as usize].iter().position(|&x| x == t).unwrap_or(0);
                let c = self.tris[t as usize][(k + 2) % 3];
                let d = self.tris[o as usize][(ko + 2) % 3];
                if in_circle(self.p(u), self.p(v), self.p(c), self.p(d)) {
                    self.flip(t, k, o, ko);
                    *e = (c, d);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(f: &Flat, pick: impl Fn(&[i32; SETS]) -> bool) -> f32 {
        f.tris
            .iter()
            .zip(&f.wind)
            .filter(|(_, w)| pick(w))
            .map(|(t, _)| {
                let [a, b, c] = t.map(|i| f.place(i));
                let s = (b - a).perp_dot(c - a) / 2.0;
                assert!(s >= 0.0);
                s
            })
            .sum()
    }

    fn square(x: f32, y: f32, s: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)]
    }

    #[test]
    fn overlapping_outlines_are_told_apart() {
        let mut d = Drawing::default();
        d.outline(&square(0.0, 0.0, 10.0), 0);
        d.outline(&square(5.0, 5.0, 10.0), 1);
        let mut hole = square(1.0, 1.0, 2.0);
        hole.reverse();
        d.outline(&hole, 0);
        let f = d.triangulate().unwrap();
        assert!((area(&f, |w| w[0] > 0) - 96.0).abs() < 1e-3);
        assert!((area(&f, |w| w[1] > 0) - 100.0).abs() < 1e-3);
        assert!((area(&f, |w| w[0] > 0 && w[1] > 0) - 25.0).abs() < 1e-3);
        // The first line of the second square crosses the first square's right side.
        assert!(f.chains.iter().any(|c| c.len() == 3));
    }

    /// Many random overlapping outlines: the pieces always add up.
    #[test]
    fn random_outlines_fill() {
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        for round in 0..60 {
            let mut d = Drawing::default();
            let mut want = 0.0;
            for _ in 0..1 + round % 7 {
                let (cx, cy, r) = (next() * 20.0, next() * 20.0, 1.0 + next() * 8.0);
                let n = 3 + (next() * 40.0) as usize;
                let ring: Vec<Vec2> = (0..n)
                    .map(|i| {
                        let a = i as f32 / n as f32 * std::f32::consts::TAU;
                        // Coarse steps make shared points and overlapping lines common.
                        (Vec2::new(cx + r * a.cos(), cy + r * a.sin()) * 2.0).round() / 2.0
                    })
                    .collect();
                want += (0..n).map(|i| ring[i].perp_dot(ring[(i + 1) % n])).sum::<f32>() / 2.0;
                d.outline(&ring, 0);
            }
            let Ok(f) = d.triangulate() else {
                assert!(want.abs() < 1e-3, "round {round}");
                continue;
            };
            let got: f32 = f
                .tris
                .iter()
                .zip(&f.wind)
                .map(|(t, w)| {
                    let [a, b, c] = t.map(|i| f.place(i));
                    (b - a).perp_dot(c - a) / 2.0 * w[0] as f32
                })
                .sum();
            assert!((got - want).abs() < 0.02, "round {round}: {got} {want}");
        }
    }
}

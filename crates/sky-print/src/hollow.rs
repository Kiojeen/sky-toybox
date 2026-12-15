//! The space inside a hollow figure: everything deeper than the wall, plus round drain holes.

use glam::{IVec3, Vec3};
use sky_data::game::progress::Progress;

use crate::field::Field;
use crate::mesh::Groups;
use crate::note::Note;
use crate::par;
use crate::settings::HollowSettings;
use crate::shape::Strut;

/// A cavity smaller than this (mm³) saves nothing and only traps resin.
const LEAST: f32 = 60.0;

pub struct Cavity {
    origin: Vec3,
    cell: f32,
    dims: IVec3,
    /// Signed distance to the cavity's wall at each point, negative inside it.
    d: Vec<f32>,
    tubes: Vec<Strut>,
}

impl Cavity {
    fn at(&self, p: IVec3) -> f32 {
        let p = p.clamp(IVec3::ZERO, self.dims - 1);
        self.d[(p.x + self.dims.x * (p.y + self.dims.y * p.z)) as usize]
    }

    fn room(&self, p: Vec3) -> f32 {
        let q = (p - self.origin) / self.cell;
        let i = q.floor().as_ivec3();
        let f = q - i.as_vec3();
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let row = |y: i32, z: i32| mix(self.at(i + IVec3::new(0, y, z)), self.at(i + IVec3::new(1, y, z)), f.x);
        mix(mix(row(0, 0), row(1, 0), f.y), mix(row(0, 1), row(1, 1), f.y), f.z)
    }

    /// Signed distance (about) and its direction; negative in the cavity and its drains.
    pub fn eval(&self, p: Vec3) -> (f32, Vec3) {
        let d = self.room(p);
        let mut best = (d, Vec3::ZERO);
        for t in &self.tubes {
            let v = t.eval(p);
            if v.0 < best.0 {
                best = v;
            }
        }
        if best.1 == Vec3::ZERO {
            let e = self.cell * 0.5;
            let g = |a: Vec3| self.room(p + a * e) - self.room(p - a * e);
            best.1 = Vec3::new(g(Vec3::X), g(Vec3::Y), g(Vec3::Z)).normalize_or_zero();
        }
        best
    }

    /// `None` (with a note) when no part is thick enough.
    pub fn build(field: &Field, s: &HollowSettings, ground: f32, notes: &mut Vec<Note>, progress: &Progress) -> anyhow::Result<Option<Cavity>> {
        let size = (field.dims * crate::field::SIDE).as_vec3() * field.cell;
        let cell = (s.wall / 4.0).max(size.max_element() / 260.0).max(field.cell);
        let dims = (size / cell).ceil().as_ivec3() + 1;
        let n = (dims.x * dims.y * dims.z) as usize;
        progress.set_stage("Hollowing", dims.z as usize + 3);

        // Squared distance to the nearest empty point, one axis after another (Felzenszwalb and
        // Huttenlocher 2012).
        let layer = (dims.x * dims.y) as usize;
        let rows = par::map(dims.z as usize, 2, progress, |z| {
            (0..layer)
                .map(|i| {
                    let p = IVec3::new(i as i32 % dims.x, i as i32 / dims.x, z as i32).as_vec3() * cell;
                    let solid = field.origin.z + p.z > ground && field.solid((p / field.cell).round().as_ivec3());
                    if solid { f32::MAX } else { 0.0 }
                })
                .collect::<Vec<f32>>()
        })?;
        let mut far: Vec<f32> = rows.into_iter().flatten().collect();
        debug_assert_eq!(far.len(), n);
        for axis in 0..3 {
            let stride = [1, dims.x, dims.x * dims.y][axis] as usize;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let len = dims[axis] as usize;
            let lines = (dims[u] * dims[v]) as usize;
            let du = dims[u] as usize;
            let su = [1, dims.x, dims.x * dims.y][u] as usize;
            let sv = [1, dims.x, dims.x * dims.y][v] as usize;
            let source = &far;
            let made = par::map(lines, 512, progress, |l| {
                let start = (l % du) * su + (l / du) * sv;
                let line: Vec<f32> = (0..len).map(|i| source[start + i * stride]).collect();
                nearest_squared(&line)
            })?;
            for (l, line) in made.into_iter().enumerate() {
                let start = (l % du) * su + (l / du) * sv;
                for (i, x) in line.into_iter().enumerate() {
                    far[start + i * stride] = x;
                }
            }
        }
        let mut d: Vec<f32> = far.into_iter().map(|x| s.wall - x.min(1e12).sqrt() * cell).collect();

        // Separate rooms; crumbs are filled in again.
        let at = |x: i32, y: i32, z: i32| (x + dims.x * (y + dims.y * z)) as usize;
        let mut g = Groups::new(n);
        for z in 1..dims.z {
            for y in 1..dims.y {
                for x in 1..dims.x {
                    let i = at(x, y, z);
                    if d[i] < 0.0 {
                        for j in [at(x - 1, y, z), at(x, y - 1, z), at(x, y, z - 1)] {
                            if d[j] < 0.0 {
                                g.join(i as u32, j as u32);
                            }
                        }
                    }
                }
            }
        }
        let mut rooms: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
        for i in 0..n as u32 {
            if d[i as usize] < 0.0 {
                rooms.entry(g.find(i)).or_default().push(i);
            }
        }
        let mut rooms: Vec<Vec<u32>> = rooms.into_values().collect();
        rooms.sort_by_key(|r| (std::cmp::Reverse(r.len()), r[0]));
        let keep = rooms.iter().take_while(|r| r.len() as f32 * cell.powi(3) > LEAST).count();
        for r in rooms.drain(keep..) {
            for i in r {
                d[i as usize] = 0.05 * s.wall;
            }
        }
        if rooms.is_empty() {
            notes.push(Note::NotHollowed);
            return Ok(None);
        }
        smooth(&mut d, dims);
        let place = |i: u32| {
            let i = i as i32;
            field.origin + IVec3::new(i % dims.x, i / dims.x % dims.y, i / (dims.x * dims.y)).as_vec3() * cell
        };

        // One hole per room at least, or resin stays in it; the rest vent the largest from above.
        let mut tubes = Vec::new();
        let mut missed = 0;
        let holes = if s.drain_holes == 0 { 0 } else { (s.drain_holes as usize).max(rooms.len()).min(8) };
        let r = s.drain_diameter / 2.0;
        for h in 0..holes {
            let room = &rooms[if h < rooms.len() { h } else { 0 }];
            let z = room.iter().map(|&i| place(i).z);
            let (lo, hi) = z.fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
            let wanted = if h == 0 {
                ground + s.drain_height
            } else if h < rooms.len() {
                lo + r
            } else {
                // From the top down, evenly.
                hi - r - (hi - lo) * (h - rooms.len()) as f32 / (holes - rooms.len() + 1) as f32
            };
            let wanted = wanted.clamp(lo.min(hi - r), hi);
            // The most roomy point near that height.
            let best = room
                .iter()
                .map(|&i| (place(i), d[i as usize]))
                .min_by(|a, b| ((a.0.z - wanted).abs() + a.1 * 0.5).total_cmp(&((b.0.z - wanted).abs() + b.1 * 0.5)));
            let Some((from, _)) = best else { continue };
            // Straight back until nothing but air follows.
            let end = field.origin.y + size.y;
            let mut last = None;
            let mut y = from.y;
            while y < end {
                let p = Vec3::new(from.x, y, from.z);
                if field.solid(((p - field.origin) / field.cell).round().as_ivec3()) {
                    last = Some(y);
                }
                y += field.cell;
            }
            match last {
                Some(y) => tubes.push(Strut { a: from, b: Vec3::new(from.x, y + r + 1.0, from.z), ra: r, rb: r }),
                None => missed += 1,
            }
        }
        if missed > 0 {
            notes.push(Note::DrainHoleMissed { count: missed });
        }
        Ok(Some(Cavity { origin: field.origin, cell, dims, d, tubes }))
    }
}

/// Lower envelope of the parabolas rising from each entry.
fn nearest_squared(f: &[f32]) -> Vec<f32> {
    let n = f.len();
    let mut out = vec![f32::MAX; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    let mut k: Option<usize> = None;
    for q in 0..n {
        if f[q] >= f32::MAX {
            continue;
        }
        loop {
            let Some(top) = k else {
                k = Some(0);
                v[0] = q;
                z[0] = f32::NEG_INFINITY;
                z[1] = f32::INFINITY;
                break;
            };
            let p = v[top];
            let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q - p) as f32);
            if s <= z[top] {
                k = top.checked_sub(1);
                continue;
            }
            k = Some(top + 1);
            v[top + 1] = q;
            z[top + 1] = s;
            z[top + 2] = f32::INFINITY;
            break;
        }
    }
    if k.is_some() {
        let mut j = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[j + 1] < q as f32 {
                j += 1;
            }
            let dx = q as f32 - v[j] as f32;
            *o = dx * dx + f[v[j]];
        }
    }
    out
}

/// Two passes of a small blur along each axis take the grid's steps out of the wall.
fn smooth(d: &mut [f32], dims: IVec3) {
    for _ in 0..2 {
        for stride in [1, dims.x as usize, (dims.x * dims.y) as usize] {
            let old = d.to_vec();
            for i in stride..d.len() - stride {
                d[i] = 0.5 * old[i] + 0.25 * (old[i - stride] + old[i + stride]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_transform_is_exact() {
        let m = f32::MAX;
        assert_eq!(nearest_squared(&[0.0, m, m, m, 0.0, m]), [0.0, 1.0, 4.0, 1.0, 0.0, 1.0]);
        assert_eq!(nearest_squared(&[m, 4.0, m, 0.0]), [5.0, 4.0, 1.0, 0.0]);
        assert_eq!(nearest_squared(&[m, m]), [m, m]);
    }
}

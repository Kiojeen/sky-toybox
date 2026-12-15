//! Cutting a closed mesh along a horizontal plane so that the two sides, and whatever is put
//! against the cut, share exactly the same points.

use glam::{Vec2, Vec3};
use std::collections::HashMap;

use crate::mesh::{Region, TriMesh};
use crate::plane::{Drawing, Flat};

/// Outline kinds used in drawings.
pub const FIGURE: usize = 0;
pub const STAND: usize = 1;
pub const INK: usize = 2;

/// Points this close to the plane are moved off it, so no triangle is cut at a corner.
const CLEAR: f32 = 0.004;

#[derive(Clone, Copy)]
enum Corner {
    Old(u32),
    /// A point of the drawing on the plane.
    Cut(u32),
}

/// What is left of a cut triangle on one side.
struct Piece {
    corners: [Corner; 4],
    count: usize,
    /// Number of the drawn line between the two cut corners, and whether the piece runs along it
    /// backwards.
    line: u32,
    backwards: bool,
    tri: u32,
}

pub struct Slice {
    height: f32,
    above: Vec<u32>,
    below: Vec<u32>,
    upper: Vec<Piece>,
    lower: Vec<Piece>,
}

/// Whether the cut meets the mesh, and its section as point loops are up to the caller: the
/// section goes into `drawing` as [`FIGURE`] outlines, solid on the left.
pub fn slice(mesh: &TriMesh, height: f32, drawing: &mut Drawing) -> Slice {
    let z = |i: u32| {
        let d = mesh.positions[i as usize].z - height;
        if d.abs() < CLEAR { if d < 0.0 { -CLEAR } else { CLEAR } } else { d }
    };
    let mut points: HashMap<(u32, u32), u32> = HashMap::new();
    let mut out = Slice { height, above: Vec::new(), below: Vec::new(), upper: Vec::new(), lower: Vec::new() };
    for (t, tri) in mesh.triangles.iter().enumerate() {
        let up = tri.map(|i| z(i) > 0.0);
        let count = up.iter().filter(|u| **u).count();
        if count == 3 {
            out.above.push(t as u32);
            continue;
        }
        if count == 0 {
            out.below.push(t as u32);
            continue;
        }
        // Turned so that corner 0 is alone on its side.
        let k = (0..3).find(|&k| up[k] != up[(k + 1) % 3] && up[k] != up[(k + 2) % 3]).unwrap_or(0);
        let [a, b, c] = [tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]];
        let mut cut = |u: u32, v: u32| {
            let key = (u.min(v), u.max(v));
            *points.entry(key).or_insert_with(|| {
                let (p, q) = (mesh.positions[key.0 as usize], mesh.positions[key.1 as usize]);
                let (zp, zq) = (z(key.0), z(key.1));
                drawing.point(p.lerp(q, zp / (zp - zq)).truncate())
            })
        };
        let (p, q) = (cut(a, b), cut(a, c));
        // Along the cut the upper side runs with the solid on its left.
        let lone_up = up[k];
        let line = if lone_up { drawing.line(p, q, FIGURE) } else { drawing.line(q, p, FIGURE) };
        let lone = Piece {
            corners: [Corner::Old(a), Corner::Cut(p), Corner::Cut(q), Corner::Cut(q)],
            count: 3,
            line,
            backwards: !lone_up,
            tri: t as u32,
        };
        let pair = Piece {
            corners: [Corner::Old(b), Corner::Old(c), Corner::Cut(q), Corner::Cut(p)],
            count: 4,
            line,
            backwards: lone_up,
            tri: t as u32,
        };
        if lone_up {
            out.upper.push(lone);
            out.lower.push(pair);
        } else {
            out.upper.push(pair);
            out.lower.push(lone);
        }
    }
    out
}

/// Points of a mesh under construction that lie in a drawing, by drawing point and level.
pub struct Builder {
    pub mesh: TriMesh,
    flat: HashMap<(u32, u8), u32>,
}

impl Builder {
    pub fn new() -> Self {
        Self { mesh: TriMesh::default(), flat: HashMap::new() }
    }

    /// Starts another drawing; the mesh stays.
    pub fn next_drawing(&mut self) {
        self.flat.clear();
    }

    pub fn add(&mut self, p: Vec3) -> u32 {
        self.mesh.positions.push(p);
        self.mesh.positions.len() as u32 - 1
    }

    /// The vertex for a drawing point on a level, made by `place` the first time.
    pub fn at(&mut self, id: u32, level: u8, place: impl FnOnce() -> Vec3) -> u32 {
        if let Some(&v) = self.flat.get(&(id, level)) {
            return v;
        }
        let v = self.add(place());
        self.flat.insert((id, level), v);
        v
    }

    pub fn bind(&mut self, id: u32, level: u8, vertex: u32) {
        self.flat.insert((id, level), vertex);
    }

    pub fn tri(&mut self, t: [u32; 3], color: [u8; 3], region: Region) {
        if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
            self.mesh.push(t, color, region);
        }
    }

    /// Adds one side of a sliced mesh; its cut edge uses level 0 of the drawing.
    pub fn side(&mut self, mesh: &TriMesh, slice: &Slice, flat: &Flat, upper: bool) {
        let mut map = vec![u32::MAX; mesh.positions.len()];
        let (whole, pieces) = if upper { (&slice.above, &slice.upper) } else { (&slice.below, &slice.lower) };
        let paint = |t: u32| {
            (
                mesh.colors.get(t as usize).copied().unwrap_or([200; 3]),
                mesh.regions.get(t as usize).copied().unwrap_or_default(),
            )
        };
        let mut old = |b: &mut Self, i: u32| {
            if map[i as usize] == u32::MAX {
                let mut p = mesh.positions[i as usize];
                // The side a point near the plane was counted on is the side it goes to.
                if (p.z - slice.height).abs() < CLEAR {
                    p.z = slice.height + if upper { CLEAR } else { -CLEAR };
                }
                map[i as usize] = b.add(p);
            }
            map[i as usize]
        };
        for &t in whole {
            let tri = mesh.triangles[t as usize].map(|i| old(self, i));
            let (c, r) = paint(t);
            self.tri(tri, c, r);
        }
        for p in pieces {
            let mut ring = Vec::with_capacity(8);
            let chain = flat.chain(p.line);
            let mut passed = false;
            for c in &p.corners[..p.count] {
                match *c {
                    Corner::Old(i) => ring.push(old(self, i)),
                    Corner::Cut(i) => {
                        if passed {
                            continue;
                        }
                        passed = true;
                        let mut add = |i: u32| ring.push(self.at(i, 0, || flat.place(i).extend(slice.height)));
                        if chain.is_empty() {
                            add(i);
                        } else if p.backwards {
                            chain.iter().rev().for_each(|i| add(*i));
                        } else {
                            chain.iter().for_each(|i| add(*i));
                        }
                    }
                }
            }
            let (c, r) = paint(p.tri);
            for k in 1..ring.len().max(2) - 1 {
                self.tri([ring[0], ring[k], ring[k + 1]], c, r);
            }
        }
    }
}

/// How one kind of area in a drawing becomes surface.
#[derive(Clone, Copy, PartialEq)]
pub struct Face {
    pub level: u8,
    /// Facing up (or, on a wrapped wall, outwards).
    pub up: bool,
    pub color: [u8; 3],
    pub region: Region,
}

/// Emits the faces `pick` chooses and, between neighbours on different levels, the steps joining
/// them. `place` puts a drawing point on a level.
pub fn emit(b: &mut Builder, flat: &Flat, pick: impl Fn(&[i32; crate::plane::SETS]) -> Option<Face>, place: impl Fn(Vec2, u8) -> Vec3) {
    let faces: Vec<Option<Face>> = flat.wind.iter().map(pick).collect();
    for (t, face) in faces.iter().enumerate() {
        let Some(f) = face else { continue };
        let ids = flat.tris[t];
        let v = ids.map(|i| b.at(i, f.level, || place(flat.place(i), f.level)));
        b.tri(if f.up { v } else { [v[0], v[2], v[1]] }, f.color, f.region);
        // A step is made once, by the side with the higher level number.
        for k in 0..3 {
            let o = flat.across[t][k];
            let Some(Some(g)) = faces.get(o as usize) else { continue };
            if g.level >= f.level || g.up != f.up {
                continue;
            }
            let (i, j) = (ids[k], ids[(k + 1) % 3]);
            let lo = [i, j].map(|i| b.at(i, g.level, || place(flat.place(i), g.level)));
            let hi = [i, j].map(|i| b.at(i, f.level, || place(flat.place(i), f.level)));
            let (a, c) = ([lo[0], lo[1], hi[1]], [lo[0], hi[1], hi[0]]);
            for q in [a, c] {
                b.tri(if f.up { q } else { [q[0], q[2], q[1]] }, f.color, f.region);
            }
        }
    }
}

/// Total area of the triangles `pick` accepts.
pub fn area(flat: &Flat, pick: impl Fn(&[i32; crate::plane::SETS]) -> bool) -> f32 {
    flat.tris
        .iter()
        .zip(&flat.wind)
        .filter(|(_, w)| pick(w))
        .map(|(t, _)| {
            let [a, b, c] = t.map(|i| flat.place(i));
            (b - a).perp_dot(c - a) / 2.0
        })
        .sum()
}

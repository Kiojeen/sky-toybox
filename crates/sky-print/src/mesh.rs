//! The triangle mesh everything here passes around, and the proof that it is a closed solid.

use glam::{DVec3, Vec3};
use std::collections::HashMap;

/// What a triangle belongs to, for colouring and for the app's highlighting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Region {
    #[default]
    Figure,
    Stand,
    Text,
    /// Faces made by cutting the figure apart, pegs and sockets.
    Joint,
}

/// Millimetres, Z up, counter-clockwise triangles seen from outside.
#[derive(Clone, Debug, Default)]
pub struct TriMesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// sRGB, one per triangle.
    pub colors: Vec<[u8; 3]>,
    /// One per triangle.
    pub regions: Vec<Region>,
}

/// Edge and vertex counts of a mesh. A printable solid has none of the bad ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Topology {
    pub vertices: usize,
    pub triangles: usize,
    pub edges: usize,
    /// Edges with one triangle: holes.
    pub open_edges: usize,
    /// Edges with more than two triangles.
    pub crowded_edges: usize,
    /// Edges whose two triangles disagree about which side is out.
    pub flipped_edges: usize,
    /// Vertices where separate fans of triangles meet in one point.
    pub pinched_vertices: usize,
    /// Triangles naming a vertex twice.
    pub degenerate: usize,
    /// Separate closed surfaces (a hollow body has an outer and an inner one).
    pub shells: usize,
}

impl Topology {
    pub fn is_manifold(&self) -> bool {
        self.triangles > 0
            && self.open_edges == 0
            && self.crowded_edges == 0
            && self.flipped_edges == 0
            && self.pinched_vertices == 0
            && self.degenerate == 0
    }
}

/// Union by path halving; used for shells, islands and colour regions.
pub struct Groups(Vec<u32>);

impl Groups {
    pub fn new(n: usize) -> Self {
        Self((0..n as u32).collect())
    }

    pub fn find(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            self.0[i as usize] = self.0[self.0[i as usize] as usize];
            i = self.0[i as usize];
        }
        i
    }

    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        // The smaller index stays the root, so results do not depend on visiting order.
        if a != b {
            self.0[a.max(b) as usize] = a.min(b);
        }
    }
}

impl TriMesh {
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    pub fn corners(&self, t: usize) -> [Vec3; 3] {
        self.triangles[t].map(|i| self.positions[i as usize])
    }

    /// Twice the area along the outward normal.
    pub fn cross(&self, t: usize) -> Vec3 {
        let [a, b, c] = self.corners(t);
        (b - a).cross(c - a)
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.positions
            .iter()
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)))
    }

    pub fn push(&mut self, tri: [u32; 3], color: [u8; 3], region: Region) {
        self.triangles.push(tri);
        self.colors.push(color);
        self.regions.push(region);
    }

    pub fn append(&mut self, other: &TriMesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.triangles.extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
        self.colors.extend_from_slice(&other.colors);
        self.regions.extend_from_slice(&other.regions);
    }

    /// Area-weighted vertex normals.
    pub fn vertex_normals(&self) -> Vec<Vec3> {
        let mut n = vec![Vec3::ZERO; self.positions.len()];
        for t in 0..self.triangles.len() {
            let c = self.cross(t);
            for i in self.triangles[t] {
                n[i as usize] += c;
            }
        }
        for v in &mut n {
            *v = v.normalize_or_zero();
        }
        n
    }

    /// Enclosed volume (mm³) and its centre.
    pub fn volume_and_centre(&self) -> (f64, DVec3) {
        // Measured from a nearby origin, so the sum keeps its digits.
        let origin = self.positions.first().copied().unwrap_or_default().as_dvec3();
        let (mut vol, mut centre) = (0.0f64, DVec3::ZERO);
        for t in 0..self.triangles.len() {
            let [a, b, c] = self.corners(t).map(|p| p.as_dvec3() - origin);
            let v = a.dot(b.cross(c)) / 6.0;
            vol += v;
            centre += (a + b + c) * (v / 4.0);
        }
        if vol.abs() > 1e-12 { (vol, origin + centre / vol) } else { (vol, origin) }
    }

    /// The shell each triangle belongs to, numbered from 0 in order of appearance.
    pub fn shells(&self) -> (Vec<u32>, usize) {
        let mut g = Groups::new(self.positions.len());
        for t in &self.triangles {
            g.join(t[0], t[1]);
            g.join(t[1], t[2]);
        }
        let mut names = HashMap::new();
        let ids = self
            .triangles
            .iter()
            .map(|t| {
                let next = names.len() as u32;
                *names.entry(g.find(t[0])).or_insert(next)
            })
            .collect();
        (ids, names.len())
    }

    /// Only the triangles `keep` accepts, with unused vertices dropped.
    pub fn filtered(&self, keep: impl Fn(usize) -> bool) -> TriMesh {
        let mut out = TriMesh::default();
        let mut map = vec![u32::MAX; self.positions.len()];
        for (t, tri) in self.triangles.iter().enumerate() {
            if !keep(t) {
                continue;
            }
            let tri = tri.map(|i| {
                let m = &mut map[i as usize];
                if *m == u32::MAX {
                    *m = out.positions.len() as u32;
                    out.positions.push(self.positions[i as usize]);
                }
                *m
            });
            out.push(tri, self.colors.get(t).copied().unwrap_or([200; 3]), self.regions.get(t).copied().unwrap_or_default());
        }
        out
    }

    pub fn topology(&self) -> Topology {
        let mut out = Topology { vertices: self.positions.len(), triangles: self.triangles.len(), ..Default::default() };
        // Directed edges, sorted so that both directions of one edge are neighbours.
        let mut edges: Vec<(u32, u32, bool)> = Vec::with_capacity(self.triangles.len() * 3);
        for t in &self.triangles {
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                out.degenerate += 1;
                continue;
            }
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                edges.push((a.min(b), a.max(b), a < b));
            }
        }
        edges.sort_unstable();
        for run in edges.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            out.edges += 1;
            match run.len() {
                1 => out.open_edges += 1,
                2 if run[0].2 == run[1].2 => out.flipped_edges += 1,
                2 => {}
                _ => out.crowded_edges += 1,
            }
        }
        // One fan per vertex: walking the opposite edges must visit every triangle at it.
        let (start, incident) = self.vertex_triangles();
        let mut link: Vec<(u32, u32)> = Vec::new();
        for v in 0..self.positions.len() {
            let tris = &incident[start[v] as usize..start[v + 1] as usize];
            if tris.is_empty() {
                continue;
            }
            link.clear();
            for &t in tris {
                let tri = self.triangles[t as usize];
                let k = tri.iter().position(|&i| i == v as u32).unwrap_or(0);
                link.push((tri[(k + 1) % 3], tri[(k + 2) % 3]));
            }
            let first = link[0].0;
            let mut at = link[0].1;
            let mut seen = 1;
            while at != first && seen <= link.len() {
                match link.iter().find(|l| l.0 == at) {
                    Some(l) => at = l.1,
                    None => break,
                }
                seen += 1;
            }
            if at == first && seen != link.len() {
                out.pinched_vertices += 1;
            }
        }
        out.shells = self.shells().1;
        out
    }

    /// For each vertex the triangles around it, as offsets into one list.
    pub fn vertex_triangles(&self) -> (Vec<u32>, Vec<u32>) {
        let mut start = vec![0u32; self.positions.len() + 1];
        for t in &self.triangles {
            for &i in t {
                start[i as usize + 1] += 1;
            }
        }
        for i in 1..start.len() {
            start[i] += start[i - 1];
        }
        let mut fill = start.clone();
        let mut list = vec![0u32; self.triangles.len() * 3];
        for (t, tri) in self.triangles.iter().enumerate() {
            for &i in tri {
                list[fill[i as usize] as usize] = t as u32;
                fill[i as usize] += 1;
            }
        }
        (start, list)
    }

    /// For each triangle the three across its edges (itself where an edge has no partner).
    pub fn neighbours(&self) -> Vec<[u32; 3]> {
        let mut edges: Vec<(u32, u32, u32, u8)> = Vec::with_capacity(self.triangles.len() * 3);
        for (t, tri) in self.triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                edges.push((a.min(b), a.max(b), t as u32, k as u8));
            }
        }
        edges.sort_unstable();
        let mut out: Vec<[u32; 3]> = (0..self.triangles.len() as u32).map(|t| [t; 3]).collect();
        for run in edges.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            if let [x, y] = run {
                out[x.2 as usize][x.3 as usize] = y.2;
                out[y.2 as usize][y.3 as usize] = x.2;
            }
        }
        out
    }

    /// STL has no indices: readers join vertices that lie on the same spot. This moves such
    /// twins a few micrometres apart, inwards, so a closed mesh stays closed after that.
    pub fn separate_twins(&mut self) -> usize {
        let mut moved = 0;
        for round in 0..8 {
            let mut seen: HashMap<[u32; 3], u32> = HashMap::with_capacity(self.positions.len());
            let mut twins = Vec::new();
            for (i, p) in self.positions.iter_mut().enumerate() {
                // Minus zero and zero are one place.
                *p += Vec3::ZERO;
                if seen.insert(p.to_array().map(f32::to_bits), i as u32).is_some() {
                    twins.push(i);
                }
            }
            if twins.is_empty() {
                break;
            }
            let normals = self.vertex_normals();
            for (k, i) in twins.into_iter().enumerate() {
                let spread = 0.002 * (1.0 + round as f32 + (k % 5) as f32 * 0.37);
                self.positions[i] -= normals[i].normalize_or(Vec3::Z) * spread;
                moved += 1;
            }
        }
        moved
    }

    pub fn cuboid(lo: Vec3, hi: Vec3) -> TriMesh {
        let mut m = TriMesh::default();
        for i in 0..8 {
            m.positions.push(Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            ));
        }
        for q in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
            m.push([q[0], q[1], q[2]], [200; 3], Region::Figure);
            m.push([q[0], q[2], q[3]], [200; 3], Region::Figure);
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topology_sees_every_fault() {
        let cube = TriMesh::cuboid(Vec3::ZERO, Vec3::ONE);
        let t = cube.topology();
        assert!(t.is_manifold(), "{t:?}");
        assert_eq!(t.shells, 1);
        assert!((cube.volume_and_centre().0 - 1.0).abs() < 1e-9);
        assert_eq!(cube.filtered(|t| t != 3).topology().open_edges, 3);
        let mut flipped = cube.clone();
        flipped.triangles[0].swap(0, 1);
        assert!(flipped.topology().flipped_edges > 0);
        // Two cubes sharing one corner vertex.
        let mut two = cube.clone();
        two.append(&TriMesh::cuboid(Vec3::ONE, Vec3::splat(2.0)));
        assert!(two.topology().is_manifold());
        assert_eq!(two.topology().shells, 2);
        let mut welded = two.clone();
        for tri in &mut welded.triangles {
            for i in tri {
                if *i == 8 {
                    *i = 7;
                }
            }
        }
        assert_eq!(welded.topology().pinched_vertices, 1);
        assert_eq!(two.separate_twins(), 1);
        assert_ne!(two.positions[7], two.positions[8]);
    }
}

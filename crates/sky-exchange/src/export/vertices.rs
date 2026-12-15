//! Copying, cutting and splitting the vertices of a mesh with everything that belongs to them.

use crate::scene::ExportMesh;
use glam::Vec3;
use std::collections::HashMap;

/// Every per-vertex list of a mesh, taken out so vertices can be copied and blended. Lists that
/// do not match the vertex count stay empty.
#[derive(Default)]
pub(super) struct Vertices {
    pub(super) positions: Vec<[f32; 3]>,
    pub(super) normals: Vec<[f32; 3]>,
    pub(super) uvs: Vec<[f32; 2]>,
    pub(super) uv1: Vec<[f32; 2]>,
    pub(super) uv2: Vec<[f32; 2]>,
    pub(super) ao: Vec<f32>,
    pub(super) joints: Vec<[u16; 4]>,
    pub(super) weights: Vec<[f32; 4]>,
}

impl Vertices {
    pub(super) fn take(mesh: &mut ExportMesh) -> Self {
        fn full<T>(v: &mut Vec<T>, n: usize) -> Vec<T> {
            let v = std::mem::take(v);
            if v.len() == n { v } else { Vec::new() }
        }
        let n = mesh.positions.len();
        let mut v = Self {
            positions: std::mem::take(&mut mesh.positions),
            normals: full(&mut mesh.normals, n),
            uvs: full(&mut mesh.uvs, n),
            uv1: mesh.dye.as_mut().map(|d| full(&mut d.uv1, n)).unwrap_or_default(),
            uv2: full(&mut mesh.surface.uv2, n),
            ao: full(&mut mesh.surface.ao, n),
            joints: full(&mut mesh.joints, n),
            weights: full(&mut mesh.weights, n),
        };
        if v.joints.is_empty() || v.weights.is_empty() {
            v.joints.clear();
            v.weights.clear();
        }
        v
    }

    pub(super) fn put_back(self, mesh: &mut ExportMesh) {
        mesh.positions = self.positions;
        mesh.normals = self.normals;
        mesh.uvs = self.uvs;
        if let Some(d) = &mut mesh.dye {
            d.uv1 = self.uv1;
        }
        mesh.surface.uv2 = self.uv2;
        mesh.surface.ao = self.ao;
        mesh.joints = self.joints;
        mesh.weights = self.weights;
    }

    /// Adds a copy of `from`'s vertex `i` with texture coordinates `uv`; returns its index.
    pub(super) fn push(&mut self, from: &Self, i: usize, uv: [f32; 2]) -> u32 {
        fn copy<T: Copy>(to: &mut Vec<T>, from: &[T], i: usize) {
            to.extend(from.get(i).copied());
        }
        copy(&mut self.positions, &from.positions, i);
        copy(&mut self.normals, &from.normals, i);
        self.uvs.push(uv);
        copy(&mut self.uv1, &from.uv1, i);
        copy(&mut self.uv2, &from.uv2, i);
        copy(&mut self.ao, &from.ao, i);
        copy(&mut self.joints, &from.joints, i);
        copy(&mut self.weights, &from.weights, i);
        (self.positions.len() - 1) as u32
    }

    /// Adds the point `t` of the way along the edge `a`-`b`; returns its index. It follows the
    /// bones of the nearer end.
    pub(super) fn push_between(&mut self, a: usize, b: usize, t: f32) -> u32 {
        fn mix<const N: usize>(v: &mut Vec<[f32; N]>, a: usize, b: usize, t: f32) {
            if let (Some(p), Some(q)) = (v.get(a).copied(), v.get(b).copied()) {
                v.push(std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t));
            }
        }
        let near = if t < 0.5 { a } else { b };
        mix(&mut self.positions, a, b, t);
        mix(&mut self.normals, a, b, t);
        if let Some(n) = self.normals.last_mut() {
            *n = Vec3::from(*n).normalize_or(Vec3::Y).to_array();
        }
        mix(&mut self.uvs, a, b, t);
        mix(&mut self.uv1, a, b, t);
        mix(&mut self.uv2, a, b, t);
        if let (Some(p), Some(q)) = (self.ao.get(a).copied(), self.ao.get(b).copied()) {
            self.ao.push(p + (q - p) * t);
        }
        self.joints.extend(self.joints.get(near).copied());
        self.weights.extend(self.weights.get(near).copied());
        (self.positions.len() - 1) as u32
    }
}

/// Splits every triangle into four at the middles of its sides.
pub(super) fn quarter_triangles(mesh: &mut ExportMesh) {
    let indices = std::mem::take(&mut mesh.indices);
    let mut v = Vertices::take(mesh);
    let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
    for &[a, b, c] in indices.as_chunks::<3>().0 {
        let mut middle = |p: u32, q: u32| {
            *middles.entry((p.min(q), p.max(q))).or_insert_with(|| v.push_between(p.min(q) as usize, p.max(q) as usize, 0.5))
        };
        let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
        mesh.indices.extend([a, ab, ca, ab, b, bc, ca, bc, c, ab, bc, ca]);
    }
    v.put_back(mesh);
}

//! Made-up shapes with known answers, shared by the tests that need no game.
#![allow(dead_code)]

use glam::{Vec3, vec3};
use exchange::ExportAlpha;
use exchange::scene::{ExportMesh, ExportSceneData};
use print::*;

pub fn mesh(name: &str, positions: Vec<Vec3>, indices: Vec<u32>, color: [f32; 4]) -> ExportMesh {
    ExportMesh {
        name: name.into(),
        normals: Vec::new(),
        uvs: vec![[0.5; 2]; positions.len()],
        positions: positions.iter().map(|p| p.to_array()).collect(),
        indices,
        base_color_rgba: color,
        diffuse_tex_name: String::new(),
        diffuse_rgba: None,
        skeleton: None,
        joints: Vec::new(),
        weights: Vec::new(),
        alpha: ExportAlpha::Opaque,
        dye: None,
        surface: Default::default(),
    }
}

pub fn scene(meshes: Vec<ExportMesh>) -> ExportSceneData {
    ExportSceneData { meshes, ..Default::default() }
}

/// Scene space: Y up.
pub fn cuboid(name: &str, lo: Vec3, hi: Vec3, inward: bool) -> ExportMesh {
    let p = (0..8).map(|i| vec3([lo.x, hi.x][i & 1], [lo.y, hi.y][i >> 1 & 1], [lo.z, hi.z][i >> 2])).collect();
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let mut t: Vec<u32> = quads.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]).collect();
    if inward {
        t.reverse();
    }
    mesh(name, p, t, [0.8, 0.2, 0.2, 1.0])
}

pub fn sphere(r: f32) -> ExportMesh {
    let (n, m) = (48u32, 24u32);
    let mut p = vec![Vec3::Y * r];
    for j in 1..m {
        let (s, c) = (j as f32 / m as f32 * std::f32::consts::PI).sin_cos();
        p.extend((0..n).map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            vec3(s * a.cos(), c, s * a.sin()) * r
        }));
    }
    p.push(Vec3::NEG_Y * r);
    let at = |j: u32, i: u32| if j == 0 { 0 } else if j == m { 1 + (m - 1) * n } else { 1 + (j - 1) * n + i % n };
    let mut t = Vec::new();
    for j in 0..m {
        for i in 0..n {
            let (a, b, c, d) = (at(j, i), at(j, i + 1), at(j + 1, i + 1), at(j + 1, i));
            if j > 0 {
                t.extend([a, b, c]);
            }
            if j < m - 1 {
                t.extend([a, c, d]);
            }
        }
    }
    mesh("Ball", p, t, [0.2, 0.2, 0.9, 1.0])
}

/// No stand, a very shallow cut, no finishing surprises: comparable with the original volume.
pub fn plain(height: f32) -> PrintSettings {
    let mut s = PrintSettings { height, detail: Detail::Draft, ..Default::default() };
    s.stand.shape = StandShape::None;
    s.stand.sink = 0.0;
    s.post.mode = PostMode::Off;
    s
}

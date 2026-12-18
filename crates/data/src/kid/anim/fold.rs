//! Whether a prop's clip folds its mesh cleanly.
//!
//! The yellow-and-black piano is the blue one exported again with a different skin: its lever,
//! stand and most of the lid are welded into the body and weighted to the body bone, so the clip
//! that folds the blue piano flat leaves most of the yellow one standing and tears the faces that
//! join the parts that do move.

use super::*;
use crate::game::mesh::GameMesh;
use crate::kid::pose::skin_custom_vertices;

/// Edges shorter than this at rest are left out of [`fold_stretch`]: the ratio of two tiny
/// lengths says nothing.
const MIN_EDGE: f32 = 0.1;

/// A fold that keeps a mesh whole stretches no edge to more than this many times its length.
pub const MAX_FOLD_STRETCH: f32 = 2.0;

/// Longest any edge (of at least [`MIN_EDGE`] at rest) gets, as a multiple of its length at rest,
/// when `mesh` is posed with `skin`. A rigid or well weighted fold stays near 1; blended weights
/// on bones that move apart tear the mesh and give a large number.
pub fn fold_stretch(mesh: &GameMesh, skin: &[Mat4]) -> f32 {
    let (posed, _) = skin_custom_vertices(mesh, &mesh.positions, &mesh.normals, skin);
    let mut worst = 1.0f32;
    for tri in mesh.indices.chunks_exact(3) {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (i, j) = (tri[a] as usize, tri[b] as usize);
            let (Some(&p), Some(&q)) = (mesh.positions.get(i), mesh.positions.get(j)) else { continue };
            let rest = p.distance(q);
            if rest >= MIN_EDGE {
                worst = worst.max(posed[i].distance(posed[j]) / rest);
            }
        }
    }
    worst
}

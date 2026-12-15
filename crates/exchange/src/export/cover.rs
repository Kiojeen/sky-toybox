//! Worn pieces that hide others: hair cut away under a hat, and hair pushed in under horns,
//! glasses and masks, which the app settles in the depth test.

use super::vertices::{Vertices, quarter_triangles};
use crate::scene::ExportMesh;
use glam::Vec3;
use std::collections::HashMap;

/// Cuts away what the app's shader discards along the clip planes (hair under a hat) and bakes
/// the soft shadow it draws beside the cut into the occlusion.
pub(super) fn cut_by_clip_planes(mesh: &mut ExportMesh) {
    let Some(clip) = mesh.surface.clip.take().filter(|c| !c.planes.is_empty()) else {
        return;
    };
    let mut indices = std::mem::take(&mut mesh.indices);
    let mut v = Vertices::take(mesh);
    for plane in &clip.planes {
        let mut kept = Vec::with_capacity(indices.len());
        // New vertices on cut edges, shared by the triangles on both sides.
        let mut on_edge: HashMap<(u32, u32), u32> = HashMap::new();
        for t in indices.as_chunks::<3>().0 {
            let out = t.map(|i| plane.outside(Vec3::from(v.positions[i as usize])) > 0.0);
            if out == [true; 3] {
                kept.extend_from_slice(t);
                continue;
            }
            let mut poly: Vec<u32> = Vec::with_capacity(4);
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if out[k] {
                    poly.push(a);
                }
                if out[k] != out[(k + 1) % 3] {
                    let (lo, hi) = (a.min(b), a.max(b));
                    poly.push(*on_edge.entry((lo, hi)).or_insert_with(|| {
                        let (p, q) = (Vec3::from(v.positions[lo as usize]), Vec3::from(v.positions[hi as usize]));
                        let lo_out = plane.outside(p) > 0.0;
                        let (mut t0, mut t1) = (0.0f32, 1.0f32);
                        for _ in 0..12 {
                            let mid = (t0 + t1) * 0.5;
                            if (plane.outside(p.lerp(q, mid)) > 0.0) == lo_out { t0 = mid } else { t1 = mid }
                        }
                        v.push_between(lo as usize, hi as usize, (t0 + t1) * 0.5)
                    }));
                }
            }
            for k in 2..poly.len() {
                kept.extend([poly[0], poly[k - 1], poly[k]]);
            }
        }
        indices = kept;
    }
    for (ao, p) in v.ao.iter_mut().zip(&v.positions) {
        // The shader multiplies `mix(0.68, 1, ao)` by this shadow.
        let shadow = clip.shadow(Vec3::from(*p));
        *ao = ((0.68 + 0.32 * ao.clamp(0.0, 1.0)) * shadow - 0.68) / 0.32;
    }
    v.put_back(mesh);
    mesh.indices = indices;
}

/// Distance along `dir` at which a ray from `from` crosses triangle `t`, if it does.
pub(super) fn ray_hit(from: Vec3, dir: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    // Most triangles are nowhere near the ray.
    let (to, size) = (t[0] - from, (t[1] - t[0]).length_squared().max((t[2] - t[0]).length_squared()));
    if to.cross(dir).length_squared() > size {
        return None;
    }
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let s = from - t[0];
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let w = dir.dot(q) / det;
    let d = e2.dot(q) / det;
    (u >= 0.0 && w >= 0.0 && u + w <= 1.0 && d > 0.0).then_some(d)
}

/// How far under an accessory's surface a covered vertex is put (scene units).
pub(super) const TUCK_MARGIN: f32 = 0.03;

/// Masks are only lifted to win over the skin they sit on; hair falls over them as modelled.
pub(super) const TUCK_LIFT: f32 = 0.2;

/// The app draws hats, horns and glasses with their depth pulled toward the eye
/// ([`ExportSurface::lift`]), so hair lying just over them stays hidden. No file format has
/// that, so the hair is pushed in under the accessory instead, but never into the head. Sleeves
/// of a raised arm and other parts close by stay as they are.
pub(super) fn tuck_under_accessories(meshes: &mut [ExportMesh]) {
    let mut order: Vec<usize> = (0..meshes.len()).filter(|&i| meshes[i].surface.lift > TUCK_LIFT).collect();
    order.sort_by(|&a, &b| meshes[b].surface.lift.total_cmp(&meshes[a].surface.lift));
    for a in order {
        for b in 0..meshes.len() {
            let (over, under) = (&meshes[a].surface, &meshes[b].surface);
            if !under.hair || under.owner.is_none() || under.owner != over.owner {
                continue;
            }
            if tuck_depths(meshes, a, b).iter().all(|d| *d <= 0.0) && !spans_without_corners(&meshes[b], &meshes[a]) {
                continue;
            }
            // Hair is made of big triangles: finer ones keep the dent under the accessory only.
            let levels = match meshes[b].indices.len() / 3 {
                0..800 => 2,
                800..4000 => 1,
                _ => 0,
            };
            for _ in 0..levels {
                quarter_triangles(&mut meshes[b]);
            }
            let push = tuck_depths(meshes, a, b);
            let mesh = &mut meshes[b];
            // Corners that share a place move together, or the surface would tear.
            let key = |p: &[f32; 3]| (Vec3::from(*p) * 512.0).round().as_ivec3();
            let mut moves: HashMap<glam::IVec3, (f32, Vec3)> = HashMap::new();
            for (i, d) in push.iter().enumerate().filter(|(_, d)| **d > 0.0) {
                let m = moves.entry(key(&mesh.positions[i])).or_insert((0.0, Vec3::ZERO));
                m.0 = m.0.max(*d);
                m.1 += Vec3::from(mesh.normals[i]).normalize_or_zero();
            }
            for p in &mut mesh.positions {
                if let Some((d, n)) = moves.get(&key(p)) {
                    *p = (Vec3::from(*p) - n.normalize_or_zero() * *d).to_array();
                }
            }
        }
    }
}

/// Whether a triangle of `m` is so big that it passes over `small` with all corners clear of it.
pub(super) fn spans_without_corners(m: &ExportMesh, small: &ExportMesh) -> bool {
    let bounds = |p: &mut dyn Iterator<Item = Vec3>| p.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let (lo, hi) = bounds(&mut small.positions.iter().map(|p| Vec3::from(*p)));
    let (lo, hi) = (lo - small.surface.lift, hi + small.surface.lift);
    m.indices.as_chunks::<3>().0.iter().any(|t| {
        let c = t.map(|i| Vec3::from(m.positions[i as usize]));
        let (tlo, thi) = bounds(&mut c.into_iter());
        tlo.cmple(hi).all() && thi.cmpge(lo).all() && !c.iter().any(|p| p.cmpge(lo).all() && p.cmple(hi).all())
    })
}

/// How far each vertex of mesh `b` has to sink to lie under accessory `a` (0 = not at all).
pub(super) fn tuck_depths(meshes: &[ExportMesh], a: usize, b: usize) -> Vec<f32> {
    let tris_of = |m: &ExportMesh| -> Vec<[Vec3; 3]> {
        m.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| Vec3::from(m.positions[i as usize]))).collect()
    };
    let under = &meshes[b];
    let lift = meshes[a].surface.lift;
    let mut push = vec![0.0f32; under.positions.len()];
    if under.normals.len() != under.positions.len() {
        return push;
    }
    let top = tris_of(&meshes[a]);
    let (lo, hi) = top.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let near = |p: Vec3| p.cmpge(lo - lift).all() && p.cmple(hi + lift).all();
    let pos: Vec<Vec3> = under.positions.iter().map(|p| Vec3::from(*p)).collect();
    if !pos.iter().any(|p| near(*p)) {
        return push;
    }
    let normal = |i: usize| Vec3::from(under.normals[i]).normalize_or_zero();
    // The head and face under it.
    let skin: Vec<[Vec3; 3]> = meshes
        .iter()
        .enumerate()
        .filter(|(i, m)| *i != a && *i != b && m.surface.owner == under.surface.owner && m.surface.lift <= TUCK_LIFT)
        .flat_map(|(_, m)| tris_of(m))
        .filter(|t| t.iter().any(|p| near(*p)))
        .collect();
    let enters = |t: &[Vec3; 3], dir: Vec3| (t[1] - t[0]).cross(t[2] - t[0]).dot(dir) < 0.0;
    // How deep a vertex may go: to the skin it lies on.
    // Cheap first test, with room for the triangle's own size ((a + b)² is at most 2a² + 2b²).
    let within = |t: &[Vec3; 3], p: Vec3| {
        let size = t[0].distance_squared(t[1]).max(t[0].distance_squared(t[2]));
        t[0].distance_squared(p) < 2.0 * (lift * 2.0 + 1.0).powi(2) + 2.0 * size
    };
    let room: Vec<f32> = (0..pos.len())
        .map(|i| {
            if !near(pos[i]) {
                return 0.0;
            }
            let hits = skin.iter().filter(|t| within(t, pos[i])).filter_map(|t| ray_hit(pos[i], -normal(i), t));
            hits.fold(f32::MAX, f32::min)
        })
        .collect();
    let sink = |d: f32, room: f32| (d + TUCK_MARGIN).min(d.midpoint(room));
    // A vertex over the accessory, with the accessory between it and the skin, goes under it
    // along its own normal. Hair hanging below a brim stays where it is.
    for (i, p) in pos.iter().enumerate().filter(|(i, p)| near(**p) && normal(*i) != Vec3::ZERO) {
        let n = normal(i);
        let into = top.iter().filter(|t| within(t, *p) && enters(t, -n)).filter_map(|t| ray_hit(*p, -n, t));
        if let Some(d) = into.filter(|d| *d < lift.min(room[i])).reduce(f32::max) {
            push[i] = sink(d, room[i]);
        }
    }
    // Thin pieces (glasses) slip between those vertices: look outward from them too.
    let mut probes: Vec<Vec3> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for p in top.iter().flat_map(|t| [t[0], t[1], t[2], (t[0] + t[1] + t[2]) / 3.0]) {
        if seen.insert((p * 512.0).round().as_ivec3()) {
            probes.push(p);
        }
    }
    for t in under.indices.as_chunks::<3>().0 {
        let c = t.map(|i| pos[i as usize]);
        if !c.iter().any(|p| near(*p)) {
            continue;
        }
        let n = t.iter().map(|&i| normal(i as usize)).sum::<Vec3>().normalize_or_zero();
        let depth = t.iter().map(|&i| room[i as usize]).fold(f32::MAX, f32::min);
        let over = probes.iter().filter(|p| within(&c, **p)).filter_map(|p| ray_hit(*p, n, &c));
        let over = over.filter(|d| *d < lift.min(depth)).reduce(f32::max);
        if let Some(d) = over {
            for &i in t {
                push[i as usize] = push[i as usize].max(sink(d, room[i as usize]));
            }
        }
    }
    push
}

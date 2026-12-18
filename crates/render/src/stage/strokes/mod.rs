//! The "Dear Van Gogh" style: real strokes of paint instead of a screen filter.
//!
//! Sky's season levels are covered in stroke ribbons, each one colour, cut to the outline of a
//! scanned brush mark and lit by its ridges. This does the same for anything on stage, with the
//! player's own copy of those brush textures (or drawn stand-ins when they are missing):
//!
//! * [`StrokeField`] scatters strokes over a worn part once, anchored to its triangles, so they
//!   ride along as the part is skinned.
//! * [`StrokePainter`] owns the pipelines. `paint_scene` covers whatever is in the frame before
//!   the kids (sets, levels, the sky); `paint_kid` draws a part's strokes over the part.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{Mat4, Vec2, Vec3};
use std::collections::HashMap;

use data::kid::catalog::OutfitSlot;

mod brush;
mod painter;

pub use painter::{SetFrame, StrokePainter};

/// Corners of one stroke's triangle strip (see `SEGMENTS` in the shader).
const STRIP: u32 = 14;
/// Strokes around the whole sky.
const SKY_STROKES: u32 = 22_000;
/// Most strokes on one worn part.
const MAX_PART_STROKES: usize = 7000;

/// One stroke as the vertex shader reads it (part space).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct KidStroke {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    n: [f32; 4],
    uv: [f32; 4],
    /// uv2 at the start and at the end.
    uv2: [f32; 4],
    /// uv0 and uv1 at the end.
    uv_end: [f32; 4],
    /// uv0 and uv1 a little to one side, to notice patterns.
    uv_side: [f32; 4],
}

/// A point on a mesh: a triangle's corners and the weights of the last two.
#[derive(Clone, Copy, Debug)]
struct SurfacePoint {
    tri: [u32; 3],
    w: Vec2,
}

impl SurfacePoint {
    fn mix<T>(&self, v: &[T]) -> Option<T>
    where
        T: Copy + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
    {
        let [a, b, c] = self.tri.map(|i| v.get(i as usize).copied());
        Some(a? * (1.0 - self.w.x - self.w.y) + b? * self.w.x + c? * self.w.y)
    }
}

#[derive(Clone, Copy, Debug)]
struct StrokeAnchor {
    start: SurfacePoint,
    end: SurfacePoint,
    width: f32,
    rnd: f32,
    ao: f32,
    uv: [f32; 4],
    uv2: [f32; 4],
    uv_end: [f32; 4],
    uv_side: [f32; 4],
    /// Part of a thin shell with another face right behind it (a lined cape): only painted when
    /// it faces the eye. Single sheets are painted on whichever side is seen.
    lined: bool,
    /// A small stroke that is only painted on patterns.
    fine: bool,
}

/// The strokes of one worn part, anchored to its triangles.
pub struct StrokeField {
    anchors: Vec<StrokeAnchor>,
    keep_glow: bool,
    /// Extra pull toward the eye, so paint on an inner layer never shows through an outer one.
    layer: f32,
    buffer: wgpu::Buffer,
    count: u32,
}

/// What a part's strokes are laid over.
pub struct PartSurface<'a> {
    pub slot: OutfitSlot,
    pub indices: &'a [u32],
    pub positions: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub uv0: &'a [Vec2],
    pub uv1: &'a [Vec2],
    pub uv2: &'a [Vec2],
    pub ao: &'a [f32],
}

/// Stroke width on a part, in studio units (a kid is about 12 tall). Small things need finer
/// paint to stay readable.
fn stroke_width(slot: OutfitSlot) -> f32 {
    match slot {
        OutfitSlot::Wing => 0.36,
        OutfitSlot::Body => 0.26,
        OutfitSlot::Hair => 0.24,
        OutfitSlot::Prop => 0.26,
        OutfitSlot::Hat | OutfitSlot::Neck | OutfitSlot::Feet => 0.17,
        OutfitSlot::Horn => 0.12,
        OutfitSlot::Mask | OutfitSlot::Face => 0.085,
    }
}

/// How far a part's strokes are drawn toward the eye, beyond what their own size needs.
fn stroke_layer(slot: OutfitSlot) -> f32 {
    match slot {
        OutfitSlot::Body | OutfitSlot::Feet => 0.0,
        OutfitSlot::Neck => 0.04,
        OutfitSlot::Wing => 0.09,
        _ => 0.03,
    }
}

/// Repeatable random number in 0..1 for `(i, k)`.
fn rand(i: usize, k: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// A smooth wandering angle over space, for strokes that curl instead of running parallel.
fn wander(p: Vec3) -> f32 {
    (p.x * 0.83 + (p.y * 0.61).sin() * 1.7).sin() + (p.y * 0.47 - p.z * 0.9 + (p.x * 0.5).cos()).sin()
}

/// Even, repeatable points over the mesh, each with its position and normal.
fn scatter(s: &PartSurface, count: usize, salt: u32) -> Vec<(SurfacePoint, Vec3, Vec3)> {
    let mut sum = 0.0f32;
    let mut areas = Vec::with_capacity(s.indices.len() / 3);
    let tris: Vec<[u32; 3]> = s
        .indices
        .chunks_exact(3)
        .map(|t| [t[0], t[1], t[2]])
        .filter(|t| t.iter().all(|&i| (i as usize) < s.positions.len() && (i as usize) < s.normals.len()))
        .collect();
    for t in &tris {
        let [a, b, c] = t.map(|i| s.positions[i as usize]);
        sum += (b - a).cross(c - a).length() * 0.5;
        areas.push(sum);
    }
    if !(sum > 1e-8) || !sum.is_finite() {
        return Vec::new();
    }
    (0..count)
        .filter_map(|i| {
            // Evenly spaced along the summed area, so no region is missed.
            let at = (i as f32 + rand(i, salt)) / count as f32 * sum;
            let k = areas.partition_point(|&a| a < at).min(tris.len() - 1);
            let (mut u, mut v) = (rand(i, salt + 1), rand(i, salt + 2));
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let sp = SurfacePoint { tri: tris[k], w: Vec2::new(u, v) };
            let n = sp.mix(s.normals)?.normalize_or_zero();
            (n != Vec3::ZERO).then_some((sp, sp.mix(s.positions)?, n))
        })
        .collect()
}

/// Which vertices have the other side of the same shell within `reach` of them.
fn lined_vertices(s: &PartSurface, reach: f32) -> Vec<bool> {
    let key = |p: Vec3| (p / reach).floor().as_ivec3().to_array();
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, p) in s.positions.iter().enumerate() {
        grid.entry(key(*p)).or_default().push(i as u32);
    }
    s.positions
        .iter()
        .zip(s.normals)
        .map(|(p, n)| {
            let k = key(*p);
            (-1..=1).any(|x| {
                (-1..=1).any(|y| {
                    (-1..=1).any(|z| {
                        grid.get(&[k[0] + x, k[1] + y, k[2] + z]).into_iter().flatten().any(|&i| {
                            let i = i as usize;
                            s.positions[i].distance_squared(*p) < reach * reach
                                && s.normals.get(i).is_some_and(|m| m.normalize_or_zero().dot(n.normalize_or_zero()) < -0.4)
                        })
                    })
                })
            })
        })
        .collect()
}

fn surface_area(s: &PartSurface) -> f32 {
    s.indices
        .chunks_exact(3)
        .filter_map(|t| {
            let p = |i: u32| s.positions.get(i as usize).copied();
            let (a, b, c) = (p(t[0])?, p(t[1])?, p(t[2])?);
            Some((b - a).cross(c - a).length() * 0.5)
        })
        .sum()
}

/// Lays strokes over a part: each starts at a scattered point and runs along the surface to the
/// scattered point nearest to where it was heading, so both ends stay on the cloth when it bends.
fn lay_strokes(s: &PartSurface) -> Vec<StrokeAnchor> {
    let mut width = stroke_width(s.slot);
    let area = surface_area(s);
    let length = |w: f32| w * 3.6;
    let mut count = (area / (width * length(width)) * 3.4).ceil() as usize;
    if count > MAX_PART_STROKES {
        // A huge cape gets broader strokes rather than gaps.
        width *= (count as f32 / MAX_PART_STROKES as f32).sqrt();
        count = MAX_PART_STROKES;
    }
    let count = count.max(24);
    let mut starts = scatter(s, count, 11);
    // Past `count` come small strokes the shader only keeps on patterns.
    starts.extend(scatter(s, count * 3 / 2, 29));
    let ends = scatter(s, count * 4, 71);
    let cell = length(width) * 0.6;
    let key = |p: Vec3| (p / cell).floor().as_ivec3().to_array();
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, (_, p, _)) in ends.iter().enumerate() {
        grid.entry(key(*p)).or_default().push(i as u32);
    }
    let at = |v: &[Vec2], sp: &SurfacePoint| sp.mix(v).unwrap_or(Vec2::ZERO);
    let has = |v: &[Vec2]| v.iter().any(|u| u.length_squared() > 1e-6);
    let (has1, has2) = (has(s.uv1), has(s.uv2));
    let lined = lined_vertices(s, width * 1.2);

    starts
        .iter()
        .enumerate()
        .filter_map(|(i, (start, p, n))| {
            let fine = i >= count;
            let w = width * (0.75 + 0.5 * rand(i, 5)) * if fine { 0.55 } else { 1.0 };
            let len = length(w) * (0.75 + 0.5 * rand(i, 6));
            // Down the body and the cloth, wandering to either side.
            let down = (Vec3::NEG_Y - *n * n.dot(Vec3::NEG_Y)).normalize_or(n.any_orthonormal_vector());
            let turn = wander(*p * 0.55) * 0.55 + (rand(i, 7) - 0.5) * 0.5;
            let dir = down * turn.cos() + n.cross(down) * turn.sin();
            let goal = *p + dir * len;
            let k = key(goal);
            let mut best: Option<(f32, u32)> = None;
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        for &e in grid.get(&[k[0] + x, k[1] + y, k[2] + z]).into_iter().flatten() {
                            let (_, q, m) = &ends[e as usize];
                            let face = m.dot(*n);
                            if face < 0.25 || (*q - *p).dot(dir) < len * 0.35 {
                                continue;
                            }
                            let miss = q.distance(goal) + (1.0 - face) * len * 0.5;
                            if best.is_none_or(|(b, _)| miss < b) {
                                best = Some((miss, e));
                            }
                        }
                    }
                }
            }
            let end = best.filter(|(miss, _)| *miss < len * 0.75).map(|(_, e)| ends[e as usize].0)?;
            // There must be surface all the way, or a stroke would span from leg to leg.
            let to = ends[best?.1 as usize].1;
            let on_surface = [0.25, 0.5, 0.75].into_iter().all(|t| {
                let mid = p.lerp(to, t);
                let k = key(mid);
                (-1..=1).any(|x| {
                    (-1..=1).any(|y| {
                        (-1..=1).any(|z| {
                            let cell = grid.get(&[k[0] + x, k[1] + y, k[2] + z]);
                            cell.into_iter().flatten().any(|&e| {
                                let (_, q, m) = &ends[e as usize];
                                m.dot(*n) > 0.1 && q.distance_squared(mid) < (width * 1.1).powi(2)
                            })
                        })
                    })
                })
            });
            if !on_surface {
                return None;
            }
            // Patterns are often separate triangles on flat patches of the texture, so a nearby
            // point of the cloth shows them where a nearby texel would not.
            let beside = *p + n.cross(dir) * width * if i % 2 == 0 { 0.9 } else { -0.9 };
            let k = key(beside);
            let side = (-1..=1)
                .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [k[0] + x, k[1] + y, k[2] + z])))
                .filter_map(|k| grid.get(&k))
                .flatten()
                .map(|&e| &ends[e as usize])
                .filter(|(_, _, m)| m.dot(*n) > 0.1)
                .min_by(|a, b| a.1.distance_squared(beside).total_cmp(&b.1.distance_squared(beside)))
                .map_or(*start, |e| e.0);
            let uvs = |sp: &SurfacePoint| {
                let uv0 = at(s.uv0, sp);
                let uv1 = if has1 { at(s.uv1, sp) } else { uv0 };
                ([uv0.x, uv0.y, uv1.x, uv1.y], if has2 { at(s.uv2, sp) } else { uv0 })
            };
            let ((uv, a), (uv_end, b)) = (uvs(start), uvs(&end));
            let lined = lined[start.tri[0] as usize];
            Some(StrokeAnchor {
                start: *start,
                end,
                width: w,
                rnd: rand(i, 8),
                ao: start.mix(s.ao).unwrap_or(1.0),
                uv,
                uv2: [a.x, a.y, b.x, b.y],
                uv_end,
                uv_side: uvs(&side).0,
                lined,
                fine,
            })
        })
        .collect()
}

impl StrokeAnchor {
    /// This stroke on the part as it is posed now.
    fn posed(&self, positions: &[Vec3], normals: &[Vec3], keep_glow: bool, layer: f32) -> Option<KidStroke> {
        let (p0, p1) = (self.start.mix(positions)?, self.end.mix(positions)?);
        let (n0, n1) = (self.start.mix(normals)?.normalize_or_zero(), self.end.mix(normals)?.normalize_or_zero());
        let n = (n0 + n1).normalize_or(n0);
        let run = p1 - p0;
        let len = run.length();
        if !(len > 1e-4) || n == Vec3::ZERO {
            return None;
        }
        // Leave and arrive along the surface, with a slight arc to one side.
        let along = |n: Vec3| (run - n * run.dot(n)).normalize_or_zero() * len;
        let arc = n.cross(run) * (self.rnd - 0.5) * 0.5;
        let v = |p: Vec3, w: f32| [p.x, p.y, p.z, w];
        Some(KidStroke {
            a: v(p0, self.width),
            b: v(along(n0) + arc, self.rnd),
            c: v(p1, f32::from(keep_glow as u8 | (self.lined as u8) << 1 | (self.fine as u8) << 2)),
            d: v(along(n1) - arc, self.ao),
            n: v(n, layer),
            uv: self.uv,
            uv2: self.uv2,
            uv_end: self.uv_end,
            uv_side: self.uv_side,
        })
    }
}

impl StrokeField {
    pub fn new(device: &wgpu::Device, s: &PartSurface) -> Self {
        let anchors = lay_strokes(s);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kid_strokes"),
            size: (anchors.len().max(1) * std::mem::size_of::<KidStroke>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { anchors, keep_glow: matches!(s.slot, OutfitSlot::Mask | OutfitSlot::Face), layer: stroke_layer(s.slot), buffer, count: 0 }
    }

    /// Moves the strokes onto the part's current shape.
    pub fn pose(&mut self, queue: &wgpu::Queue, positions: &[Vec3], normals: &[Vec3]) {
        let strokes: Vec<KidStroke> =
            self.anchors.iter().filter_map(|a| a.posed(positions, normals, self.keep_glow, self.layer)).collect();
        self.count = strokes.len() as u32;
        if !strokes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&strokes));
        }
    }
}

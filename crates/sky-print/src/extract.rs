//! The surface of the solid grid points as a triangle mesh. One vertex per grid cell on the
//! border (dual contouring, Ju et al. 2002), placed where the tangent planes of the true surface
//! meet, so creases stay sharp and round parts stay round however coarse the grid is.

use glam::{IVec3, Mat3, Vec3};
use sky_data::game::progress::Progress;

use crate::field::{Field, SIDE, corner};
use crate::mesh::{Region, TriMesh};
use crate::par;
use crate::shape::Shape;

/// The raw surface with a colour per vertex, which guides the simplification.
pub struct Surface {
    pub mesh: TriMesh,
    pub vertex_colors: Vec<[u8; 3]>,
}

/// The twelve edges of a cell as corner pairs.
const EDGES: [(usize, usize); 12] =
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

struct BrickSurface {
    /// Vertex number in this brick by local cell, `u16::MAX` for none.
    slots: Box<[u16; 512]>,
    points: Vec<Placed>,
}

/// A vertex: position, colour, and whether a filled grid point stood in for a real surface.
type Placed = (Vec3, [u8; 3], bool);

pub fn surface(field: &Field, shape: &Shape, progress: &Progress) -> anyhow::Result<Surface> {
    let n = field.bricks.len();
    progress.set_stage("Tracing the surface", par::steps(n, 32) * 2);
    let made = par::map(n, 32, progress, |bi| {
        let mut out = BrickSurface { slots: Box::new([u16::MAX; 512]), points: Vec::new() };
        for (at, solid) in field.surface_cells(bi) {
            let l = at.rem_euclid(IVec3::splat(SIDE));
            out.slots[(l.x + SIDE * (l.y + SIDE * l.z)) as usize] = out.points.len() as u16;
            out.points.push(place(field, shape, bi, at, &solid));
        }
        out
    })?;
    let mut base = Vec::with_capacity(n);
    let mut total = 0u32;
    for b in &made {
        base.push(total);
        total += b.points.len() as u32;
    }
    let mut mesh = TriMesh::default();
    let mut vertex_colors = Vec::with_capacity(total as usize);
    let mut soft = Vec::with_capacity(total as usize);
    for b in &made {
        for (p, c, s) in &b.points {
            mesh.positions.push(*p);
            vertex_colors.push(*c);
            soft.push(*s);
        }
    }
    let vertex = |cell: IVec3| -> Option<u32> {
        let (b, l) = field.brick_at(cell)?;
        let v = made[b as usize].slots[l];
        (v != u16::MAX).then(|| base[b as usize] + v as u32)
    };
    let positions = &mesh.positions;
    let faces = par::map(n, 32, progress, |bi| {
        let mut out: Vec<[u32; 3]> = Vec::new();
        let b = &field.bricks[bi];
        for k in 0..512i32 {
            let l = IVec3::new(k % SIDE, k / SIDE % SIDE, k / (SIDE * SIDE));
            let p = b.at * SIDE + l;
            let here = b.solid[k as usize];
            for axis in 0..3 {
                let e = IVec3::AXES[axis];
                let there = if l[axis] + 1 < SIDE {
                    b.solid[(k + [1, SIDE, SIDE * SIDE][axis]) as usize]
                } else {
                    field.solid(p + e)
                };
                if here == there {
                    continue;
                }
                let (u, v) = (IVec3::AXES[(axis + 1) % 3], IVec3::AXES[(axis + 2) % 3]);
                let quad = [p, p - u, p - u - v, p - v].map(&vertex);
                let [Some(a), Some(b), Some(c), Some(d)] = quad else { continue };
                let q = if here { [a, b, c, d] } else { [d, c, b, a] };
                let [pa, pb, pc, pd] = q.map(|i| positions[i as usize]);
                // The diagonal whose two triangles bend less.
                let bend = |x: [Vec3; 3], y: [Vec3; 3]| {
                    let n = |t: [Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
                    n(x).dot(n(y))
                };
                if bend([pa, pb, pc], [pa, pc, pd]) >= bend([pb, pc, pd], [pb, pd, pa]) {
                    out.push([q[0], q[1], q[2]]);
                    out.push([q[0], q[2], q[3]]);
                } else {
                    out.push([q[1], q[2], q[3]]);
                    out.push([q[1], q[3], q[0]]);
                }
            }
        }
        out
    })?;
    for tri in faces.into_iter().flatten() {
        mesh.push(tri, [200; 3], Region::Figure);
    }
    anyhow::ensure!(!mesh.is_empty(), "There is nothing to print in the scene");
    settle(&mut mesh, &mut soft, field.cell);
    Ok(Surface { mesh, vertex_colors })
}

/// Evens out creases that run inwards and the floors of filled slits. There the grid leaves teeth
/// about a cell long, and no printer reaches into such a corner anyway. Edges that stand out stay
/// as sharp as they are.
fn settle(mesh: &mut TriMesh, soft: &mut [bool], cell: f32) {
    let normals = mesh.vertex_normals();
    let mut sum = vec![(Vec3::ZERO, 0u32); soft.len()];
    for t in &mesh.triangles {
        for k in 0..3 {
            let s = &mut sum[t[k] as usize];
            s.0 += mesh.positions[t[(k + 1) % 3] as usize];
            s.1 += 1;
        }
    }
    for (i, (s, n)) in sum.iter().enumerate() {
        // How far the surroundings rise above the vertex.
        if *n > 0 && (*s / *n as f32 - mesh.positions[i]).dot(normals[i]) > 0.1 * cell {
            soft[i] = true;
        }
    }
    let mut near: Vec<(u32, u32)> = Vec::new();
    for t in &mesh.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if soft[a as usize] {
                near.push((a, b));
            }
        }
    }
    near.sort_unstable();
    for _ in 0..4 {
        let moved: Vec<(u32, Vec3)> = near
            .chunk_by(|a, b| a.0 == b.0)
            .map(|run| {
                let mean = run.iter().map(|e| mesh.positions[e.1 as usize]).sum::<Vec3>() / run.len() as f32;
                (run[0].0, mesh.positions[run[0].0 as usize].lerp(mean, 0.6))
            })
            .collect();
        for (i, p) in moved {
            mesh.positions[i as usize] = p;
        }
    }
}

/// The vertex of one cell: the point that fits the surface's tangent planes best.
fn place(field: &Field, shape: &Shape, brick: usize, at: IVec3, solid: &[bool; 8]) -> Placed {
    let b = &field.bricks[brick];
    let lo = field.point(at);
    let d: [f32; 8] = std::array::from_fn(|i| field.distance(at + corner(i)).unwrap_or(0.0));
    let mut planes: Vec<(Vec3, Vec3)> = Vec::with_capacity(8);
    let mut color = None;
    let mut soft = false;
    for (i, j) in EDGES {
        if solid[i] == solid[j] {
            continue;
        }
        let (i, o) = if solid[i] { (i, j) } else { (j, i) };
        let (pi, po) = (lo + corner(i).as_vec3() * field.cell, lo + corner(o).as_vec3() * field.cell);
        if d[i] >= 0.0 || d[o] <= 0.0 {
            // A point filled against the sign of the distance sits in a crease or a slit. The
            // true surface next to it still says where the crease runs.
            let v = shape.eval(pi, &b.parts, &b.struts);
            soft |= planes.iter().any(|p| p.1.dot(v.grad) < -0.3);
            planes.push((pi - v.grad * v.d.clamp(-field.cell, field.cell), v.grad));
            continue;
        }
        let t = (d[i] / (d[i] - d[o])).clamp(0.02, 0.98);
        let p = pi.lerp(po, t);
        let v = shape.eval(p, &b.parts, &b.struts);
        // One more step along the edge when the first guess was far off (a crease in between).
        let (p, v) = if v.d.abs() > field.cell * 0.08 {
            let (a, da, z, dz) = if v.d < 0.0 { (p, v.d, po, d[o]) } else { (pi, d[i], p, v.d) };
            let p = a.lerp(z, (da / (da - dz)).clamp(0.02, 0.98));
            (p, shape.eval(p, &b.parts, &b.struts))
        } else {
            (p, v)
        };
        planes.push((p - v.grad * v.d.clamp(-field.cell, field.cell) * 0.999, v.grad));
        if color.is_none()
            && let Some(t) = &v.touch
        {
            let part = &shape.source.parts[t.part as usize];
            color = Some(part.color(&shape.source.paints[part.paint as usize], t.tri, t.bary));
        }
    }
    let mean = planes.iter().map(|p| p.0).sum::<Vec3>() / planes.len().max(1) as f32;
    let mut ata = Mat3::ZERO;
    let mut atb = Vec3::ZERO;
    for (p, n) in &planes {
        ata += Mat3::from_cols(*n * n.x, *n * n.y, *n * n.z);
        atb += *n * n.dot(*p - mean);
    }
    // A little pull to the mean keeps flat and cylindrical spots, where the planes leave a
    // direction open, from sliding away.
    let pull = 0.02 * planes.len() as f32;
    ata += Mat3::from_diagonal(Vec3::splat(pull));
    let x = mean + ata.inverse() * atb;
    let hi = lo + field.cell;
    let x = if x.is_finite() { x.clamp(lo, hi) } else { mean.clamp(lo, hi) };
    let color = color.or_else(|| shape.source.color_at(x, Vec3::ZERO, &b.parts)).unwrap_or([200; 3]);
    (x, color, soft)
}

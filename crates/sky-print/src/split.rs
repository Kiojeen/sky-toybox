//! Cutting the finished figure into pieces that print flat and plug together.

use glam::{Mat3, Mat4, Vec2, Vec3};

use crate::bvh::Bvh;
use crate::mesh::{Region, TriMesh};
use crate::note::Note;
use crate::plane::{Drawing, Flat};
use crate::settings::SplitSettings;
use crate::slice::{Builder, FIGURE, Face, INK, emit, slice};

/// One printable object.
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    /// Lying on the bed: lowest point at z = 0, centred on the origin.
    pub mesh: TriMesh,
    /// Takes the piece to its place in the assembled figure.
    pub place: Mat4,
}

/// A plane in the assembled figure.
pub struct Cut {
    pub point: Vec3,
    pub normal: Vec3,
}

/// Solid left around a peg or socket.
const SKIN: f32 = 0.8;

/// Where one connected piece of a cross-section can take a peg.
struct Joint {
    at: Vec2,
    radius: f32,
    length: f32,
    /// The lower part does not rest on the bed by itself: both sides get a socket and the peg is
    /// printed separately, so that both cut faces can lie flat.
    loose: bool,
}

pub fn split(whole: TriMesh, cuts: &[Cut], s: &SplitSettings, notes: &mut Vec<Note>) -> anyhow::Result<Vec<Piece>> {
    let mut pieces = vec![Piece { name: "Figure".into(), mesh: whole, place: Mat4::IDENTITY }];
    let mut pins = Vec::new();
    let mut pegless = 0;
    for cut in cuts {
        let mut next = Vec::new();
        let mut met = false;
        for piece in pieces {
            let back = piece.place.inverse();
            let normal = back.transform_vector3(cut.normal).normalize_or(Vec3::Z);
            let point = back.transform_point3(cut.point);
            // Turned so that the cut is the plane z = 0.
            let turn = Mat4::from_mat3(upright(normal)) * Mat4::from_translation(-point);
            let mut turned = piece.mesh.clone();
            turned.positions.iter_mut().for_each(|p| *p = turn.transform_point3(*p));
            let place = piece.place * turn.inverse();
            let (lo, hi) = turned.bounds();
            if lo.z > -0.5 || hi.z < 0.5 {
                next.push(piece);
                continue;
            }
            met = true;
            // Points of the piece that rest on the bed, seen after turning.
            let rests = |p: Vec3| turn.inverse().transform_point3(p).z < 0.05;
            let made = part(&turned, &rests, s, &mut pins, &mut pegless, place)?;
            for (mesh, flip, stays) in made {
                let (mesh, place) = if stays {
                    (moved(&mesh, turn.inverse()), piece.place)
                } else if flip {
                    let over = Mat4::from_rotation_x(std::f32::consts::PI);
                    (moved(&mesh, over), place * over.inverse())
                } else {
                    (mesh, place)
                };
                next.push(Piece { name: String::new(), mesh, place });
            }
        }
        if !met {
            notes.push(Note::CutMissed { height_mm: cut.point.z });
        }
        pieces = next;
    }
    // Crumbs of a millimetre or two cannot be handled or glued.
    let volume = |p: &Piece| p.mesh.volume_and_centre().0 as f32;
    pieces.retain(|p| {
        let v = volume(p);
        if v < 3.0 {
            Note::Removed { name: "the figure".into(), count: 1, volume_mm3: v }.add(notes);
        }
        v >= 3.0
    });
    if pieces.len() > 1 || pegless > 0 {
        notes.push(Note::Pieces { count: pieces.len() + pins.len() });
    }
    if pegless > 0 {
        notes.push(Note::NoPeg { cuts: pegless });
    }
    let n = pieces.len();
    for (i, p) in pieces.iter_mut().enumerate() {
        p.name = if n == 1 { "Figure".into() } else { format!("Piece {}", i + 1) };
    }
    for (i, mut p) in pins.into_iter().enumerate() {
        p.name = format!("Peg {}", i + 1);
        pieces.push(p);
    }
    for p in &mut pieces {
        settle(p);
    }
    Ok(pieces)
}

/// The level within `reach` of `z` that cuts the fewest separate strands and the least area, so
/// that a neck cut goes past the tip of a braid and not through it.
pub fn quiet_level(mesh: &TriMesh, z: f32, reach: f32) -> f32 {
    let steps = 8;
    (-steps..=steps)
        .filter_map(|k| {
            let off = k as f32 / steps as f32 * reach;
            let mut d = Drawing::default();
            slice(mesh, z + off, &mut d);
            let flat = d.triangulate().ok()?;
            let parts = sections(&flat).len();
            let area = crate::slice::area(&flat, |w| w[FIGURE] > 0);
            // One more strand is worth up to a square centimetre of cut; moving costs a little.
            (parts > 0).then_some((parts as f32 * 20.0 * reach + area + off.abs(), z + off))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(z, |b| b.1)
}

/// Moves a piece onto the bed around the origin.
fn settle(p: &mut Piece) {
    let (lo, hi) = p.mesh.bounds();
    let off = Vec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, lo.z);
    for v in &mut p.mesh.positions {
        *v -= off;
        // Rounding in the turns must not lift parts of the first layer.
        if v.z.abs() < 0.003 {
            v.z = 0.0;
        }
    }
    p.mesh.separate_twins();
    for v in &mut p.mesh.positions {
        v.z = v.z.max(0.0);
    }
    p.place *= Mat4::from_translation(off);
}

fn moved(m: &TriMesh, by: Mat4) -> TriMesh {
    let mut m = m.clone();
    m.positions.iter_mut().for_each(|p| *p = by.transform_point3(*p));
    m
}

/// Rotation taking `n` to +Z; exactly the identity for level cuts.
fn upright(n: Vec3) -> Mat3 {
    if n.z > 0.999_999 {
        return Mat3::IDENTITY;
    }
    Mat3::from_quat(glam::Quat::from_rotation_arc(n, Vec3::Z))
}

/// Cuts at z = 0. Each result says whether it has to be turned over to lie on its cut face, and
/// whether it keeps the position it had on the bed.
fn part(
    mesh: &TriMesh,
    rests: &dyn Fn(Vec3) -> bool,
    s: &SplitSettings,
    pins: &mut Vec<Piece>,
    pegless: &mut usize,
    place: Mat4,
) -> anyhow::Result<Vec<(TriMesh, bool, bool)>> {
    let mut last = Vec::new();
    for attempt in 0..6 {
        let z = attempt as f32 * 0.0191;
        let mut pins_here = Vec::new();
        let mut pegless_here = 0;
        let (lower, upper) = cut_at(mesh, z, rests, s, &mut pins_here, &mut pegless_here, place)?;
        let clean = [&lower, &upper].iter().all(|m| m.is_empty() || m.topology().is_manifold());
        if !clean && attempt < 5 {
            continue;
        }
        for m in bodies(&lower) {
            let stays = m.positions.iter().any(|p| rests(*p));
            last.push((m, !stays, stays));
        }
        last.extend(bodies(&upper).into_iter().map(|m| (m, false, false)));
        pins.append(&mut pins_here);
        *pegless += pegless_here;
        break;
    }
    Ok(last)
}

fn cut_at(
    mesh: &TriMesh,
    z: f32,
    rests: &dyn Fn(Vec3) -> bool,
    s: &SplitSettings,
    pins: &mut Vec<Piece>,
    pegless: &mut usize,
    place: Mat4,
) -> anyhow::Result<(TriMesh, TriMesh)> {
    let mut d = Drawing::default();
    let cut = slice(mesh, z, &mut d);
    let flat = d.triangulate()?;
    // The lower side without pegs tells which of its parts stand on the bed.
    let mut plain = Builder::new();
    plain.side(mesh, &cut, &flat, false);
    let (shell, count) = plain.mesh.shells();
    let mut stands = vec![false; count];
    let mut at_cut: Vec<(Vec2, u32)> = Vec::new();
    for (t, tri) in plain.mesh.triangles.iter().enumerate() {
        for &i in tri {
            let p = plain.mesh.positions[i as usize];
            if rests(p) {
                stands[shell[t] as usize] = true;
            }
            if p.z == z {
                at_cut.push((p.truncate(), shell[t]));
            }
        }
    }
    let tree = Bvh::build(&mesh.positions, &mesh.triangles, &[]);
    let mut joints = Vec::new();
    for area in sections(&flat) {
        let Some((at, depth)) = roomiest(&flat, &area) else { continue };
        let owner = at_cut.iter().min_by(|a, b| a.0.distance_squared(at).total_cmp(&b.0.distance_squared(at))).map(|a| a.1);
        let loose = owner.is_some_and(|o| !stands[o as usize]);
        match fit(&tree, at, depth, z, loose, s) {
            Some(j) => joints.push(j),
            None => *pegless += 1,
        }
    }
    let color = common_color(mesh);
    let build = |upper: bool| -> anyhow::Result<TriMesh> {
        let mut d = Drawing::default();
        let cut = slice(mesh, z, &mut d);
        for j in &joints {
            let hole = upper || j.loose;
            d.outline(&key(j.at, j.radius + if hole { s.tolerance } else { 0.0 }), INK);
        }
        let flat = d.triangulate()?;
        let mut b = Builder::new();
        b.side(mesh, &cut, &flat, upper);
        // Levels from 1 up are the joints; each has its own height.
        let which = |p: Vec2| {
            (0..joints.len())
                .min_by(|&a, &b| joints[a].at.distance_squared(p).total_cmp(&joints[b].at.distance_squared(p)))
                .unwrap_or(0)
        };
        emit(
            &mut b,
            &flat,
            |w| (w[FIGURE] > 0).then_some(Face { level: (w[INK] != 0) as u8, up: !upper, color, region: Region::Joint }),
            |p, level| {
                if level == 0 || joints.is_empty() {
                    return p.extend(z);
                }
                let j = &joints[which(p)];
                let deep = if upper || j.loose { j.length + s.tolerance } else { j.length };
                // Pegs rise from the lower part, sockets go into either part.
                p.extend(if !upper && j.loose { z - deep } else { z + deep })
            },
        );
        Ok(b.mesh)
    };
    let (lower, upper) = (build(false)?, build(true)?);
    for j in joints.iter().filter(|j| j.loose) {
        let mut d = Drawing::default();
        d.outline(&key(j.at, j.radius), FIGURE);
        let flat = d.triangulate()?;
        let mut b = Builder::new();
        let face = |level, up| Face { level, up, color, region: Region::Joint };
        let length = j.length * 2.0;
        prism(&mut b, &flat, [face(0, false), face(1, true)], [0.0, length]);
        pins.push(Piece { name: String::new(), mesh: b.mesh, place: place * Mat4::from_translation(Vec3::Z * (z - j.length)) });
    }
    Ok((lower, upper))
}

/// A drawing's filled area as a solid between two heights.
fn prism(b: &mut Builder, flat: &Flat, faces: [Face; 2], z: [f32; 2]) {
    for f in faces {
        emit(b, flat, |w| (w[FIGURE] > 0).then_some(f), |p, level| p.extend(z[level as usize]));
    }
    for t in 0..flat.tris.len() {
        if flat.wind[t][FIGURE] <= 0 {
            continue;
        }
        for k in 0..3 {
            let o = flat.across[t][k];
            if flat.wind.get(o as usize).is_some_and(|w| w[FIGURE] > 0) {
                continue;
            }
            let (i, j) = (flat.tris[t][k], flat.tris[t][(k + 1) % 3]);
            let v = |b: &mut Builder, i: u32, l: u8| b.at(i, l, || flat.place(i).extend(z[l as usize]));
            let (a, c, d, e) = (v(b, i, 0), v(b, j, 0), v(b, j, 1), v(b, i, 1));
            b.tri([a, c, d], faces[1].color, faces[1].region);
            b.tri([a, d, e], faces[1].color, faces[1].region);
        }
    }
}

/// A round outline with one flat side, so the parts fit one way only.
fn key(at: Vec2, r: f32) -> Vec<Vec2> {
    let flat = 0.72 * r;
    (0..32)
        .map(|i| {
            let p = Vec2::from_angle(i as f32 / 32.0 * std::f32::consts::TAU) * r;
            at + Vec2::new(p.x, p.y.min(flat))
        })
        .collect()
}

/// Connected areas of the cross-section, as triangle lists.
fn sections(flat: &Flat) -> Vec<Vec<u32>> {
    let inside = |t: u32| flat.wind.get(t as usize).is_some_and(|w| w[FIGURE] > 0);
    let mut seen = vec![false; flat.tris.len()];
    let mut out = Vec::new();
    for t in 0..flat.tris.len() as u32 {
        if seen[t as usize] || !inside(t) {
            continue;
        }
        seen[t as usize] = true;
        let mut list = vec![t];
        let mut k = 0;
        while k < list.len() {
            for o in flat.across[list[k] as usize] {
                if inside(o) && !seen[o as usize] {
                    seen[o as usize] = true;
                    list.push(o);
                }
            }
            k += 1;
        }
        out.push(list);
    }
    out
}

/// The point of an area farthest from its border, and how far that is.
fn roomiest(flat: &Flat, area: &[u32]) -> Option<(Vec2, f32)> {
    let mut border = Vec::new();
    for &t in area {
        for k in 0..3 {
            let o = flat.across[t as usize][k];
            if flat.wind.get(o as usize).is_none_or(|w| w[FIGURE] <= 0) {
                border.push((flat.place(flat.tris[t as usize][k]), flat.place(flat.tris[t as usize][(k + 1) % 3])));
            }
        }
    }
    let depth = |p: Vec2| {
        let mut best = f32::MAX;
        let mut inside = false;
        for &(a, b) in &border {
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
            best = best.min(p.distance(a + ab * t));
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * ab.x {
                inside = !inside;
            }
        }
        if inside { best } else { -best }
    };
    let step = (area.len() / 400).max(1);
    let mut best = area
        .iter()
        .step_by(step)
        .map(|&t| {
            let p = flat.tris[t as usize].map(|i| flat.place(i));
            let c = (p[0] + p[1] + p[2]) / 3.0;
            (c, depth(c))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let mut reach = best.1.max(0.5);
    while reach > 0.05 {
        let mut better = false;
        for k in 0..8 {
            let p = best.0 + Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4) * reach;
            let d = depth(p);
            if d > best.1 {
                best = (p, d);
                better = true;
            }
        }
        if !better {
            reach *= 0.5;
        }
    }
    (best.1 > 0.0).then_some(best)
}

/// The largest peg up to the wanted size that stays inside the figure on both sides.
fn fit(tree: &Bvh, at: Vec2, depth: f32, z: f32, loose: bool, s: &SplitSettings) -> Option<Joint> {
    let mut radius = (s.peg_diameter / 2.0).min(depth - SKIN - s.tolerance);
    while radius >= 0.9 {
        let need = radius + s.tolerance + SKIN;
        // How far a tunnel of this width stays inside, in one direction.
        let free = |dir: f32| {
            let mut l = 0.5;
            while l < s.peg_length + 1.5 {
                let p = at.extend(z + dir * l);
                if tree.nearest(p, need).is_some() || tree.winding(p) < 0.5 {
                    break;
                }
                l += 0.25;
            }
            l - 0.25
        };
        let length = if loose { free(1.0).min(free(-1.0)) } else { free(1.0) };
        let length = (length - 0.3).min(s.peg_length);
        if length >= 1.5 {
            return Some(Joint { at, radius, length, loose });
        }
        radius *= 0.8;
    }
    None
}

fn common_color(mesh: &TriMesh) -> [u8; 3] {
    let mut count: std::collections::HashMap<[u8; 3], usize> = std::collections::HashMap::new();
    for c in &mesh.colors {
        *count.entry(*c).or_default() += 1;
    }
    count.into_iter().max_by_key(|c| (c.1, c.0)).map(|c| c.0).unwrap_or([200; 3])
}

/// The separate solids of a mesh; an inner surface (a cavity) stays with the solid around it.
fn bodies(mesh: &TriMesh) -> Vec<TriMesh> {
    if mesh.is_empty() {
        return Vec::new();
    }
    let (shell, count) = mesh.shells();
    if count == 1 {
        return vec![mesh.clone()];
    }
    let mut volume = vec![0.0f64; count];
    let mut point = vec![Vec3::ZERO; count];
    for (t, &s) in shell.iter().enumerate() {
        let [a, b, c] = mesh.corners(t).map(|p| p.as_dvec3());
        volume[s as usize] += a.dot(b.cross(c)) / 6.0;
        point[s as usize] = mesh.corners(t)[0];
    }
    let outer: Vec<usize> = (0..count).filter(|&i| volume[i] > 0.0).collect();
    let solids: Vec<TriMesh> = outer.iter().map(|&o| mesh.filtered(|t| shell[t] as usize == o)).collect();
    let trees: Vec<Bvh> = solids.iter().map(|m| Bvh::build(&m.positions, &m.triangles, &[])).collect();
    let mut owner: Vec<Option<usize>> = vec![None; count];
    for (k, &o) in outer.iter().enumerate() {
        owner[o] = Some(k);
    }
    for i in 0..count {
        if owner[i].is_none() {
            owner[i] = (0..outer.len()).find(|&k| trees[k].winding(point[i]) > 0.5);
        }
    }
    (0..outer.len()).map(|k| mesh.filtered(|t| owner[shell[t] as usize] == Some(k))).collect()
}

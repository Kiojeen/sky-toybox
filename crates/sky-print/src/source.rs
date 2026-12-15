//! From the posed scene to clean surfaces in print space: welded, cut-outs removed, rounded where
//! the game shades smoothly, split into connected parts that are each a solid or a sheet.

use glam::{Vec2, Vec3};
use sky_data::game::progress::Progress;
use sky_exchange::scene::{ExportMesh, ExportSceneData};
use sky_exchange::{ExportAlpha, ExportDye};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::bvh::{Bvh, mix3};
use crate::mesh::Groups;
use crate::par;

/// Below this texture alpha a see-through part is left out of the print.
const GHOST_ALPHA: f32 = 0.2;
/// Largest width or depth, in wanted heights.
const WIDEST: f32 = 1.5;
/// A part whose holes are smaller than this share of its area still has a clear inside.
const SOLID_HOLES: f32 = 0.3;

/// How one source mesh is painted.
pub struct Paint {
    pub name: String,
    texture: Option<Arc<(u32, u32, Vec<u8>)>>,
    tint: [f32; 3],
    dye: Option<ExportDye>,
}

/// One connected piece of a source mesh, in print space.
pub struct Part {
    /// Index into [`Source::paints`].
    pub paint: u32,
    pub points: Vec<Vec3>,
    pub tris: Vec<[u32; 3]>,
    /// Texture coordinates per triangle corner: diffuse, then dye mask.
    uv: Vec<[[Vec2; 2]; 3]>,
    /// Encloses a volume; otherwise it is a sheet that only gets thickened.
    pub solid: bool,
    /// Boxes around holes of a solid part; the cap over each has no triangles.
    pub holes: Vec<(Vec3, Vec3)>,
    /// How far the surface is pushed out at each vertex to reach the minimum wall.
    pub grow: Vec<f32>,
    pub bvh: Bvh,
}

pub struct Source {
    pub parts: Vec<Part>,
    pub paints: Vec<Paint>,
    /// Heights of the neck and the waist.
    pub joints: [f32; 2],
    /// The width decided the scale, not the height.
    pub by_width: bool,
    /// Names of parts with nothing to print (fully see-through glows).
    pub left_out: Vec<String>,
}

/// Scene space (Y up, facing -Z) to print space (Z up, facing -Y), unscaled.
fn to_print(p: [f32; 3]) -> Vec3 {
    Vec3::new(-p[0], p[2], p[1])
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Bilinear, wrapping texture read.
fn sample(img: &(u32, u32, Vec<u8>), uv: Vec2, linear: bool) -> [f32; 4] {
    let (w, h) = (img.0.max(1) as i64, img.1.max(1) as i64);
    if img.2.len() < (w * h * 4) as usize || !uv.is_finite() {
        return [1.0; 4];
    }
    let (x, y) = (uv.x * w as f32 - 0.5, uv.y * h as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |xi: i64, yi: i64| -> [f32; 4] {
        let o = ((yi.rem_euclid(h) * w + xi.rem_euclid(w)) * 4) as usize;
        std::array::from_fn(|k| {
            let v = img.2[o + k] as f32 / 255.0;
            if linear && k < 3 { srgb_to_linear(v) } else { v }
        })
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (texel(x0, y0), texel(x0 + 1, y0), texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
    std::array::from_fn(|k| {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bottom = c[k] + (d[k] - c[k]) * fx;
        top + (bottom - top) * fy
    })
}

impl Paint {
    /// sRGB of a surface point, as the app's shader mixes it: texture × tint, then the dyes.
    fn color(&self, uv: [Vec2; 2]) -> [u8; 3] {
        let d = self.texture.as_ref().map(|t| sample(t, uv[0], true)).unwrap_or([1.0; 4]);
        let mut rgb: [f32; 3] = std::array::from_fn(|k| d[k] * self.tint[k]);
        if let Some(dye) = &self.dye {
            let m = sample(&dye.mask, uv[1], false);
            for (color, weight) in [(dye.primary, m[0]), (dye.secondary, m[1])] {
                let w = (weight * color[3]).clamp(0.0, 1.0);
                for k in 0..3 {
                    rgb[k] += (color[k] - rgb[k]) * w;
                }
            }
        }
        rgb.map(|c| (linear_to_srgb(c) * 255.0).round() as u8)
    }

    fn alpha(&self, uv: Vec2) -> f32 {
        self.texture.as_ref().map(|t| sample(t, uv, false)[3]).unwrap_or(1.0)
    }
}

impl Part {
    pub fn color(&self, paint: &Paint, tri: u32, bary: [f32; 3]) -> [u8; 3] {
        let c = &self.uv[tri as usize];
        paint.color(std::array::from_fn(|s| c[0][s] * bary[0] + c[1][s] * bary[1] + c[2][s] * bary[2]))
    }

    pub fn corners(&self, tri: u32) -> [Vec3; 3] {
        self.tris[tri as usize].map(|i| self.points[i as usize])
    }

    pub fn face_normal(&self, tri: u32) -> Vec3 {
        let [a, b, c] = self.corners(tri);
        (b - a).cross(c - a).normalize_or_zero()
    }
}

/// A source mesh welded by position, before it is cut into parts.
struct Welded {
    points: Vec<Vec3>,
    /// Shared smooth normal, or zero where the shading has a hard edge.
    smooth: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    uv: Vec<[[Vec2; 2]; 3]>,
    /// Points on sharp folds and rims, which [`relax`] leaves alone.
    pinned: Vec<bool>,
}

/// Edges that fold by more than 60 degrees or belong to one triangle only.
fn sharp_edges(points: &[Vec3], tris: &[[u32; 3]]) -> HashSet<(u32, u32)> {
    let mut seen: HashMap<(u32, u32), (Vec3, u32)> = HashMap::new();
    let mut sharp = HashSet::new();
    for t in tris {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = (a.min(b), a.max(b));
            match seen.get_mut(&key) {
                None => {
                    seen.insert(key, (n, 1));
                }
                Some(e) => {
                    e.1 += 1;
                    if e.1 > 2 || (e.0.dot(n) < 0.5 && e.0 != Vec3::ZERO && n != Vec3::ZERO) {
                        sharp.insert(key);
                    }
                }
            }
        }
    }
    sharp.extend(seen.iter().filter(|e| e.1.1 == 1).map(|e| *e.0));
    sharp
}

/// Evens out the facets of low-polygon shapes without shrinking them (Taubin 1995).
fn relax(w: &mut Welded, rounds: usize) {
    let mut edges: Vec<(u32, u32)> = w.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (a.min(b), a.max(b))).collect();
    edges.sort_unstable();
    edges.dedup();
    for step in 0..rounds * 2 {
        let pull = if step % 2 == 0 { 0.5 } else { -0.53 };
        let mut sum = vec![(Vec3::ZERO, 0u32); w.points.len()];
        for &(a, b) in &edges {
            let (pa, pb) = (w.points[a as usize], w.points[b as usize]);
            sum[a as usize].0 += pb;
            sum[a as usize].1 += 1;
            sum[b as usize].0 += pa;
            sum[b as usize].1 += 1;
        }
        for (i, (s, n)) in sum.into_iter().enumerate() {
            if n > 0 && !w.pinned[i] {
                let p = &mut w.points[i];
                *p += (s / n as f32 - *p) * pull;
            }
        }
    }
}

fn weld(mesh: &ExportMesh, scale: f32, offset: Vec3) -> Welded {
    let n = mesh.positions.len();
    let mut ids = vec![u32::MAX; n];
    let mut seen: HashMap<[i32; 3], u32> = HashMap::new();
    let mut points = Vec::new();
    // Twins from texture seams agree to the last bit, but a pose may move them by rounding.
    let step = 0.004;
    for (i, p) in mesh.positions.iter().enumerate() {
        let q = to_print(*p) * scale + offset;
        if !q.is_finite() {
            continue;
        }
        let key = (q / step).round().to_array().map(|v| v as i32);
        ids[i] = *seen.entry(key).or_insert_with(|| {
            points.push(q);
            points.len() as u32 - 1
        });
    }
    let uv_at = |i: u32| -> [Vec2; 2] {
        let uv0 = mesh.uvs.get(i as usize).copied().unwrap_or_default();
        let uv1 = mesh.dye.as_ref().and_then(|d| d.uv1.get(i as usize).copied()).unwrap_or(uv0);
        [uv0.into(), uv1.into()]
    };
    let mut tris = Vec::new();
    let mut uv = Vec::new();
    let mut sum = vec![Vec3::ZERO; points.len()];
    let mut corners = Vec::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        if t.iter().any(|&i| i as usize >= n || ids[i as usize] == u32::MAX) {
            continue;
        }
        let w = t.map(|i| ids[i as usize]);
        if w[0] == w[1] || w[1] == w[2] || w[2] == w[0] {
            continue;
        }
        let [a, b, c] = w.map(|i| points[i as usize]);
        let face = (b - a).cross(c - a);
        for k in 0..3 {
            let shaded = mesh.normals.get(t[k] as usize).map(|n| to_print(*n).normalize_or_zero()).unwrap_or_default();
            sum[w[k] as usize] += shaded * face.length();
            corners.push((w[k], shaded, face.normalize_or_zero()));
        }
        tris.push(w);
        uv.push(t.map(uv_at));
    }
    let mut smooth: Vec<Vec3> = sum.iter().map(|s| s.normalize_or_zero()).collect();
    for (v, shaded, face) in corners {
        let s = smooth[v as usize];
        if s.dot(shaded) < 0.9 || s.dot(face) < 0.5 {
            smooth[v as usize] = Vec3::ZERO;
        }
    }
    let pinned = vec![false; points.len()];
    Welded { points, smooth, tris, uv, pinned }
}

/// Phong tessellation (Boubekeur and Alexa 2008): points pulled towards the tangent planes of the
/// corners, so round shapes lose their facets. Only the two ends decide a point on an edge, which
/// keeps neighbours joined.
fn round_point(flat: Vec3, bary: [f32; 3], p: [Vec3; 3], n: [Vec3; 3]) -> Vec3 {
    let mut pull = Vec3::ZERO;
    for k in 0..3 {
        pull -= n[k] * ((flat - p[k]).dot(n[k]) * bary[k]);
    }
    let reach = 0.08 * (p[1] - p[0]).length().max((p[2] - p[0]).length()).max((p[2] - p[1]).length());
    flat + (pull * 0.7).clamp_length_max(reach)
}

/// Splits every triangle into `n`² with shared points along the edges.
fn refine(w: &Welded, n: u32) -> Welded {
    let mut points = w.points.clone();
    let mut tris = Vec::with_capacity(w.tris.len() * (n * n) as usize);
    let mut uv = Vec::with_capacity(tris.capacity());
    let mut edge_points: HashMap<(u32, u32, u32), u32> = HashMap::new();
    let sharp = sharp_edges(&w.points, &w.tris);
    let mut pinned = vec![false; w.points.len()];
    for e in &sharp {
        pinned[e.0 as usize] = true;
        pinned[e.1 as usize] = true;
    }
    let mut grid: Vec<u32> = Vec::new();
    let at = |i: u32, j: u32| (i * (2 * n + 3 - i) / 2 + j) as usize;
    for (t, tri) in w.tris.iter().enumerate() {
        let p = tri.map(|i| w.points[i as usize]);
        let nr = tri.map(|i| w.smooth[i as usize]);
        let bary = |i: u32, j: u32| [(n - i - j) as f32 / n as f32, i as f32 / n as f32, j as f32 / n as f32];
        grid.clear();
        for i in 0..=n {
            for j in 0..=n - i {
                let k = n - i - j;
                // A point on an edge is named by its ends, lower one first.
                let edge = |a: usize, b: usize, from_a: u32| {
                    if tri[a] < tri[b] { (tri[a], tri[b], from_a) } else { (tri[b], tri[a], n - from_a) }
                };
                let b = bary(i, j);
                let make = |points: &mut Vec<Vec3>| {
                    points.push(round_point(mix3(b, p), b, p, nr));
                    points.len() as u32 - 1
                };
                let key = match (k, i, j) {
                    (_, 0, 0) => {
                        grid.push(tri[0]);
                        continue;
                    }
                    (0, _, 0) => {
                        grid.push(tri[1]);
                        continue;
                    }
                    (0, 0, _) => {
                        grid.push(tri[2]);
                        continue;
                    }
                    (_, _, 0) => edge(0, 1, i),
                    (0, _, _) => edge(1, 2, j),
                    (_, 0, _) => edge(0, 2, j),
                    _ => {
                        grid.push(make(&mut points));
                        continue;
                    }
                };
                grid.push(*edge_points.entry(key).or_insert_with(|| {
                    let id = make(&mut points);
                    pinned.resize(id as usize + 1, false);
                    pinned[id as usize] = sharp.contains(&(key.0, key.1));
                    id
                }));
            }
        }
        let c = w.uv[t];
        let uv_at = |i: u32, j: u32| -> [Vec2; 2] {
            let b = bary(i, j);
            std::array::from_fn(|s| c[0][s] * b[0] + c[1][s] * b[1] + c[2][s] * b[2])
        };
        let mut push = |a: (u32, u32), b: (u32, u32), c: (u32, u32)| {
            tris.push([a, b, c].map(|(i, j)| grid[at(i, j)]));
            uv.push([a, b, c].map(|(i, j)| uv_at(i, j)));
        };
        for i in 0..n {
            for j in 0..n - i {
                push((i, j), (i + 1, j), (i, j + 1));
                if i + j + 1 < n {
                    push((i + 1, j), (i + 1, j + 1), (i, j + 1));
                }
            }
        }
    }
    pinned.resize(points.len(), false);
    Welded { points, smooth: Vec::new(), tris, uv, pinned }
}

/// Subdivisions that bring a typical edge down to `target` mm.
fn refinement(w: &Welded, target: f32, most: u32) -> u32 {
    let mut lengths: Vec<f32> =
        w.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2])]).map(|(a, b)| w.points[a as usize].distance(w.points[b as usize])).collect();
    if lengths.is_empty() {
        return 1;
    }
    let k = lengths.len() * 3 / 4;
    let typical = *lengths.select_nth_unstable_by(k, f32::total_cmp).1;
    let room = ((240_000.0 / w.tris.len() as f32).sqrt() as u32).max(1);
    ((typical / target).ceil() as u32).clamp(1, most).min(room)
}

impl Source {
    /// `height` is the finished figure in mm, `cell` the grid cell.
    pub fn build(scene: &ExportSceneData, height: f32, cell: f32, min_wall: f32, progress: &Progress) -> anyhow::Result<Source> {
        let mut paints = Vec::new();
        let mut left_out = Vec::new();
        let mut used = Vec::new();
        for mesh in &scene.meshes {
            let paint = Paint {
                name: mesh.name.clone(),
                texture: mesh.diffuse_rgba.clone(),
                tint: std::array::from_fn(|k| mesh.base_color_rgba[k]),
                dye: mesh.dye.clone(),
            };
            let cutoff = match mesh.alpha {
                ExportAlpha::Opaque => None,
                ExportAlpha::Mask(c) => Some(c),
                ExportAlpha::Blend => Some(GHOST_ALPHA),
            };
            // Only textures with real transparency need the cut-out pass.
            let cutoff = cutoff.filter(|c| {
                paint.texture.as_ref().is_some_and(|t| t.2.as_chunks::<4>().0.iter().any(|px| (px[3] as f32) < c * 255.0))
            });
            let gone = cutoff.is_some_and(|c| mesh.uvs.iter().all(|uv| paint.alpha((*uv).into()) < c));
            if mesh.indices.len() < 3 || mesh.positions.is_empty() {
                continue;
            }
            if gone {
                left_out.push(mesh.name.clone());
                continue;
            }
            used.push((mesh, paints.len() as u32, cutoff));
            paints.push(paint);
        }
        let (lo, hi) = used
            .iter()
            .flat_map(|(m, ..)| m.indices.iter().filter_map(|&i| m.positions.get(i as usize)))
            .map(|p| to_print(*p))
            .filter(|p| p.is_finite())
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
        anyhow::ensure!(lo.is_finite() && hi.is_finite() && (hi - lo).max_element() > 1e-4, "There is nothing to print in the scene");
        // A kid flying or lying down is sized by its widest side instead, or it would come out
        // three times as big as the same kid standing.
        let tall = (hi.z - lo.z).max((hi - lo).max_element() / WIDEST);
        let by_width = tall > hi.z - lo.z;
        let scale = height / tall;
        let offset = -Vec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, lo.z) * scale;

        progress.set_stage("Reading the figure", used.len());
        let groups = par::map(used.len(), 1, progress, |i| {
            let (mesh, paint, cutoff) = used[i];
            prepare(mesh, paint, &paints[paint as usize], cutoff, scale, offset, cell, min_wall)
        })?;
        let parts: Vec<Part> = groups.into_iter().flatten().collect();
        anyhow::ensure!(!parts.is_empty(), "There is nothing to print in the scene");
        Ok(Source { parts, paints, by_width, joints: joints(scene, scale, offset.z, height), left_out })
    }

    pub fn name(&self, part: u32) -> &str {
        &self.paints[self.parts[part as usize].paint as usize].name
    }
}

/// Neck and waist heights from the armature, or from a kid's usual proportions without one.
fn joints(scene: &ExportSceneData, scale: f32, offset: f32, height: f32) -> [f32; 2] {
    let bone = |name: &str| {
        let b = scene.skeletons.first()?.bones.iter().find(|b| b.name.eq_ignore_ascii_case(name))?;
        Some(to_print(b.world_matrix.w_axis.truncate().to_array()).z * scale + offset)
    };
    let neck = match (bone("M_neckRoot"), bone("M_neckTop")) {
        (Some(a), Some(b)) => a * 0.4 + b * 0.6,
        _ => height * 0.78,
    };
    [neck, bone("M_spine").unwrap_or(height * 0.51)]
}

#[allow(clippy::too_many_arguments)]
fn prepare(
    mesh: &ExportMesh,
    paint: u32,
    look: &Paint,
    cutoff: Option<f32>,
    scale: f32,
    offset: Vec3,
    cell: f32,
    min_wall: f32,
) -> Vec<Part> {
    let welded = weld(mesh, scale, offset);
    // Cut-outs need triangles about as small as a grid cell to follow the texture's edge.
    let n = match cutoff {
        Some(_) => refinement(&welded, cell * 1.5, 12),
        None => refinement(&welded, (cell * 3.0).max(0.6), 4),
    };
    let mut fine = refine(&welded, n);
    if n > 1 {
        relax(&mut fine, n as usize * 3);
    }
    if let Some(cutoff) = cutoff {
        let keep: Vec<bool> = fine
            .uv
            .iter()
            .map(|c| look.alpha((c[0][0] + c[1][0] + c[2][0]) / 3.0) >= cutoff)
            .collect();
        let mut k = keep.iter();
        fine.tris.retain(|_| *k.next().unwrap());
        let mut k = keep.iter();
        fine.uv.retain(|_| *k.next().unwrap());
    }
    let mut groups = Groups::new(fine.points.len());
    for t in &fine.tris {
        groups.join(t[0], t[1]);
        groups.join(t[1], t[2]);
    }
    let mut by_root: HashMap<u32, usize> = HashMap::new();
    let mut lists: Vec<Vec<usize>> = Vec::new();
    for (t, tri) in fine.tris.iter().enumerate() {
        let slot = *by_root.entry(groups.find(tri[0])).or_insert_with(|| {
            lists.push(Vec::new());
            lists.len() - 1
        });
        lists[slot].push(t);
    }
    lists.into_iter().filter_map(|list| part_from(&fine, &list, paint, min_wall)).collect()
}

fn part_from(w: &Welded, list: &[usize], paint: u32, min_wall: f32) -> Option<Part> {
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut points = Vec::new();
    let mut tris = Vec::with_capacity(list.len());
    let mut uv = Vec::with_capacity(list.len());
    for &t in list {
        tris.push(w.tris[t].map(|i| {
            *map.entry(i).or_insert_with(|| {
                points.push(w.points[i as usize]);
                points.len() as u32 - 1
            })
        }));
        uv.push(w.uv[t]);
    }
    let cross = |t: &[u32; 3]| {
        let [a, b, c] = t.map(|i| points[i as usize]);
        (b - a).cross(c - a)
    };
    let area: f32 = tris.iter().map(|t| cross(t).length()).sum::<f32>() / 2.0;
    if area < 1e-6 {
        return None;
    }

    // Edges used once are the rims of holes. Each rim spans an area; small ones leave a solid.
    let mut edges: HashMap<(u32, u32), (i32, u32, u32)> = HashMap::new();
    for t in &tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).and_modify(|e| e.0 += 1).or_insert((1, a, b));
        }
    }
    let rim: Vec<(u32, u32)> = edges.values().filter(|e| e.0 == 1).map(|e| (e.1, e.2)).collect();
    let mut loops = Groups::new(points.len());
    for &(a, b) in &rim {
        loops.join(a, b);
    }
    let mut spans: HashMap<u32, (Vec3, Vec3, Vec3)> = HashMap::new();
    for &(a, b) in &rim {
        let (pa, pb) = (points[a as usize], points[b as usize]);
        let s = spans.entry(loops.find(a)).or_insert((Vec3::ZERO, Vec3::INFINITY, Vec3::NEG_INFINITY));
        s.0 += (pa - points[0]).cross(pb - points[0]) * 0.5;
        s.1 = s.1.min(pa).min(pb);
        s.2 = s.2.max(pa).max(pb);
    }
    let open: f32 = spans.values().map(|s| s.0.length()).sum();
    let volume: f32 = tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| points[i as usize] - points[0]);
            a.dot(b.cross(c)) / 6.0
        })
        .sum();
    // Doubled sheets (the same card facing both ways) enclose nothing and count as sheets.
    let solid = open < SOLID_HOLES * area && volume.abs() > 1e-4 * area.powf(1.5);
    if solid && volume < 0.0 {
        for (t, c) in tris.iter_mut().zip(&mut uv) {
            t.swap(1, 2);
            c.swap(1, 2);
        }
    }
    let holes = if solid { spans.values().map(|s| (s.1, s.2)).collect() } else { Vec::new() };

    let grow = if solid { thin_growth(&points, &tris, min_wall) } else { vec![min_wall / 2.0; points.len()] };
    let bvh = Bvh::build(&points, &tris, &grow);
    Some(Part { paint, points, tris, uv, solid, holes, grow, bvh })
}

/// Slits in cloth and gaps between strands keep at least this much air (mm) when thickened.
const SLIT: f32 = 0.5;

/// Start of a ray off its own triangle (mm).
const HAIR: f32 = 1e-4;

/// Half of what each vertex lacks to the minimum wall, measured straight through the part.
fn thin_growth(points: &[Vec3], tris: &[[u32; 3]], min_wall: f32) -> Vec<f32> {
    let bvh = Bvh::build(points, tris, &[]);
    let mut grow = vec![0.0f32; points.len()];
    let mut room = vec![f32::MAX; points.len()];
    for t in tris {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        if n == Vec3::ZERO {
            continue;
        }
        let m = (a + b + c) / 3.0;
        let lack = match bvh.ray(m - n * HAIR, -n, min_wall) {
            Some((d, _)) => (min_wall - d) / 2.0,
            // Nothing behind this face at all: a lining that ends early, or whose two layers have
            // swapped sides. It is cloth there and gets a cloth's thickness.
            None if bvh.winding(m - n * (min_wall * 0.25)) < 0.3 => min_wall / 2.0,
            None => 0.0,
        };
        if let Some((gap, _)) = bvh.ray(m + n * HAIR, n, min_wall + SLIT)
            // Between swapped layers is no slit to keep open.
            && bvh.winding(m + n * (gap * 0.5 + HAIR)) > -0.5
        {
            for &i in t {
                room[i as usize] = room[i as usize].min(((gap - SLIT) / 2.0).max(0.0));
            }
        }
        for &i in t {
            grow[i as usize] = grow[i as usize].max(lack);
        }
    }
    // Smoothed, so the thickened surface has no steps.
    for _ in 0..3 {
        let mut sum = vec![(0.0f32, 0.0f32); points.len()];
        for t in tris {
            let mean = t.iter().map(|&i| grow[i as usize]).sum::<f32>() / 3.0;
            for &i in t {
                sum[i as usize].0 += mean;
                sum[i as usize].1 += 1.0;
            }
        }
        for (g, s) in grow.iter_mut().zip(&sum) {
            if s.1 > 0.0 {
                *g = 0.5 * (*g + s.0 / s.1);
            }
        }
    }
    grow.iter().zip(room).map(|(g, r)| g.min(r)).collect()
}

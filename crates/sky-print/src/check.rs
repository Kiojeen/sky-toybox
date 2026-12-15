//! What a slicer, or a failed print, would tell you later: is it closed, does it stand, where does
//! it overhang, where is it thin, what starts in mid-air, does it fit, what does it use.

use glam::{Vec2, Vec3};
use sky_data::game::progress::Progress;

use crate::beds::{self, BEDS};
use crate::bvh::Bvh;
use crate::job::Figure;
use crate::mesh::{Topology, TriMesh};
use crate::par;

#[derive(Clone, Debug, PartialEq)]
pub struct CheckSettings {
    /// Faces leaning out more than this from upright need support, in degrees.
    pub overhang_limit: f32,
    /// Walls under this are marked thin, in mm.
    pub min_wall: f32,
    pub layer_height: f32,
    /// Share of the inside that is filled, for the filament estimate.
    pub infill: f32,
    /// Thickness of the solid skin, for the filament estimate.
    pub skin: f32,
    /// Leaves out wall thickness and islands, which take longest.
    pub quick: bool,
}

impl Default for CheckSettings {
    fn default() -> Self {
        Self { overhang_limit: 50.0, min_wall: 0.8, layer_height: 0.2, infill: 0.15, skin: 0.9, quick: false }
    }
}

/// A spot that starts printing with nothing under it.
#[derive(Clone, Copy, Debug)]
pub struct Island {
    /// Middle of its first layer, in the piece's coordinates.
    pub at: Vec3,
    pub area_mm2: f32,
}

/// Per-vertex numbers line up with `figure.pieces[i].mesh.positions`.
#[derive(Clone, Debug)]
pub struct PieceReport {
    pub name: String,
    pub topology: Topology,
    pub size: Vec3,
    pub volume_mm3: f32,
    pub area_mm2: f32,
    /// How far each vertex's surface leans out over nothing, in degrees: 0 upright or facing up,
    /// 90 a flat ceiling. Faces on the bed count as 0.
    pub overhang: Vec<f32>,
    /// Surface leaning out more than the limit.
    pub overhang_area_mm2: f32,
    /// Measured wall at each vertex in mm, capped at four times the minimum; empty after a quick
    /// check.
    pub thickness: Vec<f32>,
    /// Share of the surface that is thinner than the minimum.
    pub thin_share: f32,
    pub thinnest_mm: f32,
    pub islands: Vec<Island>,
}

#[derive(Clone, Debug)]
pub struct Balance {
    /// In the assembled figure.
    pub centre_of_mass: Vec3,
    /// Outline of everything touching the ground, counter-clockwise.
    pub footprint: Vec<Vec2>,
    /// Distance from the centre of mass to the nearest edge of the footprint; negative when it
    /// lies outside and the figure falls over.
    pub margin_mm: f32,
    /// Tilt at which it falls.
    pub tip_angle_deg: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct BedFit {
    /// Index into [`BEDS`].
    pub bed: usize,
    /// Every piece fits on its own.
    pub fits: bool,
    /// All pieces fit side by side.
    pub one_plate: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Material {
    pub volume_cm3: f32,
    /// Printed solid.
    pub solid_pla_g: f32,
    pub solid_resin_g: f32,
    /// Plastic used with the skin and infill of the settings, without supports.
    pub filament_g: f32,
    /// Metres of 1.75 mm filament.
    pub filament_m: f32,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub pieces: Vec<PieceReport>,
    pub balance: Balance,
    pub material: Material,
    pub beds: Vec<BedFit>,
}

impl Report {
    pub fn watertight(&self) -> bool {
        self.pieces.iter().all(|p| p.topology.is_manifold())
    }

    pub fn stands(&self) -> bool {
        self.balance.margin_mm > 0.0
    }
}

const PLA: f32 = 1.24;
const RESIN: f32 = 1.18;

pub fn check(figure: &Figure, s: &CheckSettings, progress: &Progress) -> anyhow::Result<Report> {
    let pieces = figure.pieces.iter().map(|p| piece(&p.name, &p.mesh, s, progress)).collect::<anyhow::Result<Vec<_>>>()?;
    let volume: f32 = pieces.iter().map(|p| p.volume_mm3).sum::<f32>() / 1000.0;
    // Skin all over, infill in what is left.
    let used: f32 = pieces
        .iter()
        .map(|p| {
            let skin = (p.area_mm2 * s.skin).min(p.volume_mm3);
            skin + (p.volume_mm3 - skin) * s.infill.clamp(0.0, 1.0)
        })
        .sum::<f32>()
        / 1000.0;
    let material = Material {
        volume_cm3: volume,
        solid_pla_g: volume * PLA,
        solid_resin_g: volume * RESIN,
        filament_g: used * PLA,
        filament_m: used * 1000.0 / (std::f32::consts::PI * 0.875 * 0.875) / 1000.0,
    };
    let sizes: Vec<Vec3> = pieces.iter().map(|p| p.size).collect();
    let beds = (0..BEDS.len())
        .map(|bed| {
            let b = &BEDS[bed];
            BedFit {
                bed,
                fits: sizes.iter().all(|z| b.holds(*z)),
                one_plate: sizes.iter().all(|z| z.z <= b.size[2]) && beds::arrange(&sizes, b.size[0], b.size[1]).is_some(),
            }
        })
        .collect();
    Ok(Report { pieces, balance: balance(&figure.assembled), material, beds })
}

fn piece(name: &str, mesh: &TriMesh, s: &CheckSettings, progress: &Progress) -> anyhow::Result<PieceReport> {
    progress.set_stage("Checking", par::steps(mesh.positions.len(), 1024) + 1);
    let topology = mesh.topology();
    let (lo, hi) = mesh.bounds();
    let n = mesh.positions.len();
    let mut overhang = vec![0.0f32; n];
    let mut weight = vec![0.0f32; n];
    let (mut area, mut over) = (0.0, 0.0);
    for t in 0..mesh.triangles.len() {
        let c = mesh.cross(t);
        let a = c.length() * 0.5;
        if a <= 0.0 {
            continue;
        }
        area += a;
        let on_bed = mesh.corners(t).iter().all(|p| p.z < 0.02);
        let lean = if on_bed { 0.0 } else { (-c.z / (2.0 * a)).clamp(0.0, 1.0).asin().to_degrees() };
        if lean > s.overhang_limit {
            over += a;
        }
        for i in mesh.triangles[t] {
            overhang[i as usize] += lean * a;
            weight[i as usize] += a;
        }
    }
    for (o, w) in overhang.iter_mut().zip(&weight) {
        *o /= w.max(1e-12);
    }
    progress.step();
    let (mut thickness, mut thin_share, mut thinnest, mut islands) = (Vec::new(), 0.0, f32::MAX, Vec::new());
    if !s.quick {
        let tree = Bvh::build(&mesh.positions, &mesh.triangles, &[]);
        let normals = mesh.vertex_normals();
        let most = s.min_wall * 4.0;
        let raw = par::map(n, 1024, progress, |i| {
            let dir = -normals[i];
            if dir == Vec3::ZERO {
                return most;
            }
            tree.ray(mesh.positions[i] + dir * 0.01, dir, most).map(|h| h.0 + 0.01).unwrap_or(most)
        })?;
        // A vertex on a sharp edge can see the next face at a hair's distance; the middle value of
        // its surroundings is what the wall really measures.
        thickness = settle(mesh, &raw);
        let thin: f32 = (0..n).filter(|&i| thickness[i] < s.min_wall).map(|i| weight[i]).sum();
        thin_share = thin / weight.iter().sum::<f32>().max(1e-9);
        thinnest = thickness.iter().copied().fold(f32::MAX, f32::min);
        islands = find_islands(mesh, s.layer_height.max(0.02), progress)?;
    }
    Ok(PieceReport {
        name: name.to_string(),
        topology,
        size: hi - lo,
        volume_mm3: mesh.volume_and_centre().0 as f32,
        area_mm2: area,
        overhang,
        overhang_area_mm2: over,
        thickness,
        thin_share,
        thinnest_mm: if thinnest == f32::MAX { 0.0 } else { thinnest },
        islands,
    })
}

/// Median over each vertex and its neighbours.
fn settle(mesh: &TriMesh, raw: &[f32]) -> Vec<f32> {
    let (start, list) = mesh.vertex_triangles();
    let mut near: Vec<f32> = Vec::new();
    (0..raw.len())
        .map(|v| {
            near.clear();
            near.push(raw[v]);
            for &t in &list[start[v] as usize..start[v + 1] as usize] {
                // One neighbour per triangle: the next corner after this one.
                let tri = mesh.triangles[t as usize];
                let k = tri.iter().position(|&i| i == v as u32).unwrap_or(0);
                near.push(raw[tri[(k + 1) % 3] as usize]);
            }
            let m = near.len() / 2;
            *near.select_nth_unstable_by(m, f32::total_cmp).1
        })
        .collect()
}

fn balance(mesh: &TriMesh) -> Balance {
    let centre = mesh.volume_and_centre().1.as_vec3();
    let touching: Vec<Vec2> = mesh.positions.iter().filter(|p| p.z < 0.05).map(|p| p.truncate()).collect();
    let footprint = hull(touching);
    let c = centre.truncate();
    let n = footprint.len();
    let margin = if n < 3 {
        -footprint.first().map(|p| p.distance(c)).unwrap_or(0.0)
    } else {
        crate::outline::depth(&footprint, c)
    };
    Balance { centre_of_mass: centre, footprint, margin_mm: margin, tip_angle_deg: margin.atan2(centre.z.max(0.1)).to_degrees() }
}

/// Convex hull, counter-clockwise (Andrew's monotone chain).
fn hull(mut p: Vec<Vec2>) -> Vec<Vec2> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let mut out: Vec<Vec2> = Vec::new();
    for pass in 0..2 {
        let base = out.len();
        for i in 0..p.len() {
            let q = if pass == 0 { p[i] } else { p[p.len() - 1 - i] };
            while out.len() >= base + 2 && (out[out.len() - 1] - out[out.len() - 2]).perp_dot(q - out[out.len() - 1]) <= 0.0 {
                out.pop();
            }
            out.push(q);
        }
        out.pop();
    }
    out
}

/// Slices the piece on a pixel grid and looks for areas that nothing below supports.
fn find_islands(mesh: &TriMesh, layer: f32, progress: &Progress) -> anyhow::Result<Vec<Island>> {
    let (lo, hi) = mesh.bounds();
    let px = ((hi - lo).truncate().max_element() / 360.0).max(0.2);
    // Off the round numbers, so columns do not run along vertical walls of the stand.
    let origin = lo.truncate() - px * Vec2::new(0.53, 0.47);
    let (w, h) = (((hi.x - lo.x) / px) as usize + 3, ((hi.y - lo.y) / px) as usize + 3);
    let layers = ((hi.z - lo.z) / layer).ceil() as usize;
    if w * h > 4_000_000 || layers > 20_000 {
        return Ok(Vec::new());
    }
    // Where each column enters and leaves the solid.
    let mut hits: Vec<Vec<(f32, i8)>> = vec![Vec::new(); w * h];
    for t in 0..mesh.triangles.len() {
        let [a, b, c] = mesh.corners(t);
        let (p, q, r) = (a.truncate(), b.truncate(), c.truncate());
        let det = (q - p).perp_dot(r - p);
        if det.abs() < 1e-9 {
            continue;
        }
        let (tlo, thi) = (p.min(q).min(r), p.max(q).max(r));
        let cell = |v: Vec2| ((v - origin) / px).ceil().max(Vec2::ZERO);
        let (from, to) = (cell(tlo), cell(thi));
        for y in from.y as usize..(to.y as usize).min(h) {
            for x in from.x as usize..(to.x as usize).min(w) {
                let s = origin + Vec2::new(x as f32, y as f32) * px;
                let u = (q - p).perp_dot(s - p) / det;
                let v = (s - p).perp_dot(r - p) / det;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    hits[y * w + x].push((a.z + (b.z - a.z) * v + (c.z - a.z) * u, if det > 0.0 { -1 } else { 1 }));
                }
            }
        }
    }
    for c in &mut hits {
        c.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let mut below = vec![true; w * h];
    let mut here = vec![false; w * h];
    let mut seen = vec![0u32; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for k in 0..layers {
        if k % 32 == 0 {
            progress.check_cancelled()?;
        }
        let z = lo.z + (k as f32 + 0.5) * layer;
        for (c, on) in hits.iter().zip(&mut here) {
            let mut inside = 0i32;
            for &(at, d) in c {
                if at > z {
                    break;
                }
                inside += d as i32;
            }
            *on = inside > 0;
        }
        for start in 0..w * h {
            // Only pixels with nothing straight below can start an island.
            if !here[start] || below[start] || seen[start] == k as u32 + 1 {
                continue;
            }
            let mut held = false;
            let (mut sum, mut count) = (Vec2::ZERO, 0usize);
            seen[start] = k as u32 + 1;
            stack.push(start);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                sum += Vec2::new(x as f32, y as f32);
                count += 1;
                held |= below[i];
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    // A pixel next to a supported one leans on it.
                    held |= below[j] && k > 0;
                    if here[j] && seen[j] != k as u32 + 1 {
                        seen[j] = k as u32 + 1;
                        stack.push(j);
                    }
                }
            }
            if !held && k > 0 {
                let m = origin + sum / count as f32 * px;
                out.push(Island { at: m.extend(lo.z + k as f32 * layer), area_mm2: count as f32 * px * px });
            }
        }
        std::mem::swap(&mut below, &mut here);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_has_an_overhang_and_a_floating_cube_is_an_island() {
        let mut m = TriMesh::cuboid(Vec3::ZERO, Vec3::new(10.0, 10.0, 5.0));
        m.append(&TriMesh::cuboid(Vec3::new(20.0, 0.0, 8.0), Vec3::new(24.0, 4.0, 10.0)));
        m.append(&TriMesh::cuboid(Vec3::new(0.0, 20.0, 0.0), Vec3::new(10.0, 20.5, 5.0)));
        let p = piece("x", &m, &CheckSettings::default(), &Progress::default()).unwrap();
        assert_eq!(p.islands.len(), 1);
        assert!((p.islands[0].at - Vec3::new(22.0, 2.0, 8.0)).length() < 0.4, "{:?}", p.islands[0]);
        assert!((p.islands[0].area_mm2 - 16.0).abs() < 2.0);
        assert!((p.overhang_area_mm2 - 16.0).abs() < 0.01);
        assert!((p.volume_mm3 - 557.0).abs() < 0.1);
        assert!((p.thinnest_mm - 0.5).abs() < 0.05, "{}", p.thinnest_mm);
        assert!(p.thin_share > 0.05 && p.thin_share < 0.5);
        let b = balance(&m);
        assert!(b.margin_mm > 0.0);
        assert_eq!(hull(vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y, Vec2::splat(0.5)]).len(), 4);
    }
}

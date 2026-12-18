//! The slow stage: the figure without its stand as one closed, simplified, coloured solid.

use glam::Vec3;
use data::game::progress::Progress;
use exchange::scene::ExportSceneData;
use std::time::Instant;

use crate::decimate;
use crate::extract::{self, Surface};
use crate::field::Field;
use crate::hollow::Cavity;
use crate::mesh::TriMesh;
use crate::note::Note;
use crate::par;
use crate::settings::{LoosePieces, PostMode, PrintSettings};
use crate::shape::{Shape, Strut};
use crate::source::Source;

/// Pieces beyond this many are confetti; the largest are kept.
const MOST_PIECES: usize = 64;

/// What simplifying can hold in memory (about 150 bytes a triangle, so a little over a gigabyte).
/// A kid at fine detail has 3.6 million.
const MOST_RAW_TRIANGLES: usize = 9_000_000;

pub struct Body {
    pub mesh: TriMesh,
    /// Height of the plane the stand's top (or the flat cut under the feet) goes through.
    pub ground: f32,
    /// Heights of the neck and the waist, for cutting there.
    pub neck: f32,
    pub waist: f32,
    pub notes: Vec<Note>,
    /// Seconds per step, for the log.
    pub timings: Vec<(&'static str, f32)>,
}

pub fn build(scene: &ExportSceneData, s: &PrintSettings, height: f32, progress: &Progress) -> anyhow::Result<Body> {
    let mut timings = Vec::new();
    let mut clock = Instant::now();
    let mut lap = |name: &'static str| {
        timings.push((name, clock.elapsed().as_secs_f32()));
        clock = Instant::now();
    };
    let cell = height / s.detail.cells();
    let source = Source::build(scene, height, cell, s.min_wall, progress)?;
    let mut notes: Vec<Note> = source.left_out.iter().map(|n| Note::LeftOut { name: n.clone() }).collect();
    lap("source");

    let mut shape = Shape { source: &source, struts: Vec::new(), blend: s.blend, band: (cell * 3.0).max(s.blend * 1.5), cavity: None };
    let mut field = Field::build(&shape, cell, progress)?;
    flood(&mut field, &shape, progress)?;
    lap("field");

    let ground = stand_up(&mut field, &mut shape, s, &mut notes, progress)?;
    join_pieces(&mut field, &mut shape, s, ground, &mut notes, progress)?;
    field.close_slits(progress)?;
    field.untangle();
    field.flood(true);
    if s.hollow.enabled {
        shape.cavity = Cavity::build(&field, &s.hollow, ground, &mut notes, progress)?;
        field.carve(&shape, progress)?;
        // No flood after this: it would fill the cavity again.
        field.untangle();
    }
    lap("pieces");

    let surface = extract::surface(&field, &shape, progress)?;
    lap("surface");
    drop(field);
    anyhow::ensure!(
        surface.mesh.triangles.len() <= MOST_RAW_TRIANGLES,
        "The figure is too large for this detail ({} million triangles before simplifying); choose a lower one",
        surface.mesh.triangles.len() / 1_000_000
    );
    // A number the user sets is kept as it is; otherwise only what the surface needs.
    let (goal, error) = match s.triangles {
        Some(n) => (decimate::Goal::exactly(n), cell * 0.5),
        None => (decimate::Goal::within(s.detail.triangle_budget()), cell * s.detail.max_error()),
    };
    let Surface { mut mesh, .. } = decimate::simplify(surface, goal, error, 0.004, progress)?;
    lap("simplify");

    mesh.colors = paint(&mesh, &source, progress)?;
    lap("colour");
    if source.by_width {
        let (lo, hi) = mesh.bounds();
        notes.insert(0, Note::SizedByWidth { height_mm: hi.z - lo.z });
    }
    let [neck, waist] = source.joints;
    Ok(Body { mesh, ground, neck, waist, notes, timings })
}

/// Floods, and adds bricks until the whole border between solid and air lies inside them.
fn flood(field: &mut Field, shape: &Shape, progress: &Progress) -> anyhow::Result<()> {
    field.flood(false);
    for _ in 0..64 {
        if field.close_borders(shape, progress)? == 0 {
            break;
        }
        field.flood(false);
    }
    Ok(())
}

/// One colour per triangle, read from the textures where its middle lies.
fn paint(mesh: &TriMesh, source: &Source, progress: &Progress) -> anyhow::Result<Vec<[u8; 3]>> {
    let n = mesh.triangles.len();
    progress.set_stage("Reading the colours", par::steps(n, 2048));
    let all: Vec<u32> = (0..source.parts.len() as u32).collect();
    let mut colors = par::map(n, 2048, progress, |t| {
        let [a, b, c] = mesh.corners(t);
        source.color_at((a + b + c) / 3.0, mesh.cross(t), &all).unwrap_or([200; 3])
    })?;
    crate::color::tidy(mesh, &mut colors, 0.35);
    Ok(colors)
}

/// Decides where the ground is, and whether a post has to carry the figure.
fn stand_up(field: &mut Field, shape: &mut Shape, s: &PrintSettings, notes: &mut Vec<Note>, progress: &Progress) -> anyhow::Result<f32> {
    let (labels, _) = field.pieces();
    let mut low = f32::MAX;
    let (mut sum, mut count) = (Vec3::ZERO, 0usize);
    field.each_solid(&labels, |_, p| {
        low = low.min(p.z);
        sum += p;
        count += 1;
    });
    anyhow::ensure!(count > 0, "Nothing in the scene is thick enough to print at this size");
    let centre = sum / count as f32;
    // Solid area (mm²) at the first few millimetres above the lowest point, one entry per layer.
    let mut layers = vec![0.0f32; (3.0 * (s.stand.sink + 1.0) / field.cell) as usize + 2];
    field.each_solid(&labels, |_, p| {
        if let Some(l) = layers.get_mut(((p.z - low) / field.cell).round() as usize) {
            *l += field.cell * field.cell;
        }
    });
    let area = |depth: f32| layers[((depth / field.cell).round() as usize).min(layers.len() - 1)];
    let size = (s.height / 100.0).powi(2);
    let contact = area(s.stand.sink);
    // Toes barely reach the ground in many poses; a little deeper they hold.
    let mut sink = s.stand.sink;
    while contact >= 7.0 * size && area(sink) < 22.0 * size && sink < s.stand.sink + 1.0 {
        sink += field.cell;
    }
    let ground = low + sink;
    let wanted = match s.post.mode {
        PostMode::Off => false,
        PostMode::On => true,
        // Less than a 3 mm disc at 100 mm: one toe, a trailing hem, a raindrop.
        PostMode::Auto => contact < 7.0 * size,
    };
    if !wanted {
        return Ok(ground);
    }
    // Under the balance point, or the nearest place that has something overhead.
    let mut columns: std::collections::HashMap<(i32, i32), f32> = std::collections::HashMap::new();
    field.each_solid(&labels, |_, p| {
        let key = (((p.x - centre.x) / field.cell).round() as i32, ((p.y - centre.y) / field.cell).round() as i32);
        let z = columns.entry(key).or_insert(f32::MAX);
        *z = z.min(p.z);
    });
    let best = columns
        .iter()
        .map(|(k, z)| {
            let off = (((k.0 * k.0 + k.1 * k.1) as f32).sqrt()) * field.cell;
            (off + 0.35 * (z - low), *k, *z)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let Some((_, key, z)) = best else { return Ok(ground) };
    let ground = if s.post.lift > 0.0 { low - s.post.lift } else { ground };
    let r = s.post.diameter / 2.0;
    let x = centre.x + key.0 as f32 * field.cell;
    let y = centre.y + key.1 as f32 * field.cell;
    // A little thinner where it enters the figure, a little wider at the foot.
    shape.struts.push(Strut { a: Vec3::new(x, y, ground - r * 1.5), b: Vec3::new(x, y, z + r * 0.5), ra: r * 1.15, rb: r * 0.75 });
    // The post may leave the grid, so the field starts again with it inside.
    *field = Field::build(shape, field.cell, progress)?;
    flood(field, shape, progress)?;
    notes.push(Note::PostAdded);
    Ok(ground)
}

/// Finds solids that touch neither the main body nor the stand and ties them on or drops them.
fn join_pieces(field: &mut Field, shape: &mut Shape, s: &PrintSettings, ground: f32, notes: &mut Vec<Note>, progress: &Progress) -> anyhow::Result<()> {
    let (labels, pieces) = field.pieces();
    if pieces.len() <= 1 {
        return Ok(());
    }
    progress.set_stage("Joining loose pieces", pieces.len());
    let n = pieces.len();
    let mut points: Vec<Vec<Vec3>> = vec![Vec::new(); n];
    let mut low = vec![f32::MAX; n];
    field.each_solid(&labels, |l, p| {
        points[l as usize - 1].push(p);
        low[l as usize - 1] = low[l as usize - 1].min(p.z);
    });
    let volume: Vec<f32> = pieces.iter().map(|p| p.0 as f32 * field.cell.powi(3)).collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| volume[b].total_cmp(&volume[a]));
    let stand = s.stand.shape != crate::settings::StandShape::None;
    let name = |i: usize| {
        let p = points[i][points[i].len() / 2];
        let mut best = (f32::MAX, 0u32);
        for k in 0..shape.source.parts.len() as u32 {
            if let Some(n) = shape.source.parts[k as usize].bvh.nearest(p, best.0) {
                best = (n.value, k);
            }
        }
        shape.source.name(best.1).to_string()
    };
    // A speck smaller than the thinnest allowed wall cannot be seen or handled.
    let speck = 0.6 * s.min_wall.powi(3);
    let mut gone = vec![false; n];
    let mut anchored = vec![order[0]];
    let mut loose = Vec::new();
    for (rank, &i) in order.iter().enumerate().skip(1) {
        // Another kid or prop standing on the same ground is held by the stand.
        if stand && low[i] <= ground - s.stand.sink * 0.3 && volume[i] > speck {
            anchored.push(i);
        } else if volume[i] < speck || s.loose == LoosePieces::Remove || rank >= MOST_PIECES {
            gone[i] = true;
            Note::Removed { name: name(i), count: 1, volume_mm3: volume[i] }.add(notes);
        } else {
            loose.push(i);
        }
    }
    // Less than a grain of salt is grid dust, not a part someone would miss.
    notes.retain(|n| !matches!(n, Note::Removed { volume_mm3, .. } if *volume_mm3 < 0.3));
    let mut struts = Vec::new();
    while !loose.is_empty() {
        progress.check_cancelled()?;
        // Nearest loose piece first, so chains of beads link up one after another.
        let mut best: Option<(f32, usize, Vec3, Vec3)> = None;
        for (k, &i) in loose.iter().enumerate() {
            for &j in &anchored {
                let (a, b) = closest_pair(&points[i], &points[j]);
                let d = a.distance(b);
                if best.as_ref().is_none_or(|x| d < x.0) {
                    best = Some((d, k, a, b));
                }
            }
        }
        let Some((d, k, a, b)) = best else { break };
        let i = loose.swap_remove(k);
        let r = (volume[i].cbrt() * 0.25).clamp(s.min_wall * 0.5, (s.height * 0.015).max(s.min_wall * 0.5));
        let dir = (b - a).normalize_or(Vec3::Z);
        struts.push(Strut { a: a - dir * r * 0.6, b: b + dir * r * 0.6, ra: r, rb: r });
        Note::Connected { name: name(i), count: 1, gap_mm: d }.add(notes);
        anchored.push(i);
        progress.step();
    }
    if gone.iter().any(|g| *g) {
        field.remove(&labels, &gone);
    }
    if !struts.is_empty() {
        let first = shape.struts.len();
        shape.struts.extend(struts);
        field.add_struts(shape, first, progress)?;
    }
    flood(field, shape, progress)
}

/// Two close points of two clouds: a coarse search, then two rounds of exact ones.
fn closest_pair(a: &[Vec3], b: &[Vec3]) -> (Vec3, Vec3) {
    let few = |v: &[Vec3], n: usize| -> Vec<Vec3> { v.iter().step_by((v.len() / n).max(1)).copied().collect() };
    let nearest = |p: Vec3, v: &[Vec3]| {
        v.iter().copied().min_by(|x, y| x.distance_squared(p).total_cmp(&y.distance_squared(p))).unwrap_or(p)
    };
    let (sa, sb) = (few(a, 200), few(b, 3000));
    let mut best = (a[0], b[0]);
    for &p in &sa {
        let q = nearest(p, &sb);
        if p.distance_squared(q) < best.0.distance_squared(best.1) {
            best = (p, q);
        }
    }
    for _ in 0..3 {
        best.1 = nearest(best.0, b);
        best.0 = nearest(best.1, a);
    }
    best
}

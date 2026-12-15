//! The quick stage: cuts the figure at the ground, and builds the stand and its text around the
//! cut so that all of it is one closed surface. Nothing here touches the grid, so flat faces and
//! letters are exact and a new stand takes milliseconds.

use glam::{Vec2, Vec3};

use crate::glyphs::{self, Line};
use crate::mesh::{Region, TriMesh};
use crate::note::Note;
use crate::outline;
use crate::plane::{Drawing, Flat};
use crate::settings::{PrintSettings, StandSettings, StandShape, TextPlace, TextSettings, TextStyle};
use crate::slice::{Builder, FIGURE, Face, INK, STAND, area, emit, slice};

/// A small chamfer around the bottom, against the first layer's bulge.
const FOOT: f32 = 0.4;
/// Air between the feet and the edge of the flat top.
const MARGIN: f32 = 2.5;

pub struct Standing {
    pub mesh: TriMesh,
    /// Where a point of the figure stage ended up: subtract this.
    pub moved: Vec3,
    pub diameter: f32,
    /// Area (mm²) over which the figure is held by the stand, or stands on the bed without one.
    pub contact: f32,
    pub notes: Vec<Note>,
}

/// Cross-section of the stand: how far in from the widest outline, and how high.
fn profile(s: &StandSettings, rim_text: bool) -> (Vec<Vec2>, usize) {
    let h = s.height;
    let foot = FOOT.min(h * 0.2);
    // A cloud is round all over.
    let soft = if s.shape == StandShape::Cloud { h * if rim_text { 0.2 } else { 0.5 } } else { 0.0 };
    let bevel = s.bevel.max(soft).min(h - foot - 0.6).max(0.0);
    let mut p = vec![Vec2::new(foot, 0.0), Vec2::new(0.0, foot)];
    // The band between these two is upright; rim text goes there.
    let band = p.len() - 1;
    if s.shape == StandShape::Stone && !rim_text {
        p.push(Vec2::new(0.0, (foot + h - bevel) / 2.0));
    }
    p.push(Vec2::new(0.0, h - bevel));
    if bevel > 0.01 {
        for k in 1..=5 {
            let a = k as f32 / 5.0 * std::f32::consts::FRAC_PI_2;
            p.push(Vec2::new(bevel * (1.0 - a.cos()), h - bevel + bevel * a.sin()));
        }
    }
    let step = s.step.clamp(-(h - 1.0).max(0.0), 20.0);
    if step.abs() > 0.05 {
        let at = bevel + s.step_inset;
        p.push(Vec2::new(at, h));
        let soft = (step.abs() * 0.4).min(0.5);
        if step > 0.0 {
            p.push(Vec2::new(at, h + step - soft));
            p.push(Vec2::new(at + soft, h + step));
        } else {
            p.push(Vec2::new(at, h + step));
        }
    }
    (p, band)
}

/// How far the stone's surface strays from its outline.
fn wear(s: &StandSettings) -> f32 {
    (s.height * 0.16).min(1.5)
}

/// `balance` is the figure's centre of mass, which the stand keeps well inside.
pub fn build(body: &TriMesh, ground: f32, balance: Vec3, s: &PrintSettings) -> anyhow::Result<Standing> {
    let mut last = None;
    // A cut that happens to graze an edge of the figure can pinch it; a hair higher it does not.
    for attempt in 0..6 {
        let out = attempt_build(body, ground + attempt as f32 * 0.0173, balance, s)?;
        let clean = out.mesh.topology().is_manifold();
        last = Some(out);
        if clean {
            break;
        }
    }
    last.ok_or_else(|| anyhow::anyhow!("The stand could not be joined"))
}

fn attempt_build(body: &TriMesh, ground: f32, balance: Vec3, s: &PrintSettings) -> anyhow::Result<Standing> {
    let mut notes = Vec::new();
    let alone = s.stand.shape == StandShape::None;
    let text = s.text.text.trim();
    let rim_text = s.text.place == TextPlace::Rim && !text.is_empty();
    let (profile, band) = profile(&s.stand, rim_text);
    let top = if alone { 0.0 } else { profile[profile.len() - 1].y };
    let mut lifted = body.clone();
    lifted.positions.iter_mut().for_each(|p| p.z += top - ground);

    // Where the feet are.
    let mut probe = Drawing::default();
    slice(&lifted, top, &mut probe);
    let feet: Vec<Vec2> = probe.line_points();
    if feet.is_empty() {
        notes.push(Note::LooseFromStand);
        anyhow::ensure!(!alone, "The figure does not reach the ground");
    }
    let font = s.text.font.0.as_deref();
    let mut ink = (!alone && !text.is_empty()).then(|| glyphs::line(text, font, s.text.spacing, 0.0));
    if let Some(l) = &ink {
        if !l.missing.is_empty() {
            let mut chars: Vec<char> = l.missing.chars().collect();
            chars.sort_unstable();
            chars.dedup();
            notes.push(Note::GlyphsMissing { chars: chars.into_iter().collect() });
        }
        if l.loops.is_empty() {
            ink = None;
        }
    }

    let (lo, hi) = lifted.bounds();
    let widest = (hi - lo).truncate().max_element();
    let plan = Plan::new(&feet, balance, widest, &profile, ink.as_ref(), s, &mut notes);
    let offset = plan.centre;
    lifted.positions.iter_mut().for_each(|p| *p -= offset.extend(0.0));

    let mut b = Builder::new();
    let mut drawing = Drawing::default();
    let cut = slice(&lifted, top, &mut drawing);
    if alone {
        let flat = drawing.triangulate()?;
        b.side(&lifted, &cut, &flat, true);
        let contact = area(&flat, |w| w[FIGURE] > 0);
        let under = Face { level: 0, up: false, color: [0; 3], region: Region::Figure };
        let from = b.mesh.triangles.len();
        emit(&mut b, &flat, |w| (w[FIGURE] > 0).then_some(under), |p, _| p.extend(0.0));
        let color = underside(&b.mesh, from);
        b.mesh.colors[from..].fill(color);
        return Ok(Standing { mesh: b.mesh, moved: offset.extend(ground), diameter: 0.0, contact, notes });
    }

    let ring = &plan.ring;
    let normals = outline::normals(ring);
    let n = ring.len();
    let mut loops: Vec<Vec<Vec2>> = profile.iter().map(|p| outline::inset(ring, &normals, p.x)).collect();
    if s.stand.shape == StandShape::Stone {
        let rough = outline::rough(ring, s.stand.seed, rim_text);
        let most = wear(&s.stand);
        for (k, l) in loops.iter_mut().enumerate() {
            for i in 0..n {
                // The middle bulges, the upper edge is worn back by uneven amounts.
                let out = if k == band + 1 && !rim_text {
                    rough[i].x * most * 1.6 - most * 0.4
                } else if k > band {
                    -rough[i].y * most * (profile[k].x / profile[profile.len() - 1].x.max(1e-3))
                } else {
                    0.0
                };
                l[i] += normals[i] * out;
            }
        }
    }
    let color = s.stand.color;
    let stand = |level, up| Face { level, up, color, region: Region::Stand };
    let letters = |level| Face { level, up: true, color: s.text.color, region: Region::Text };
    let depth = match s.text.style {
        TextStyle::Embossed => s.text.depth,
        // At least a millimetre of stand stays behind the letters.
        TextStyle::Engraved => -s.text.depth.min((s.stand.height - 1.0).max(0.2)),
    };

    // The top, with the figure's section cut out and the letters drawn in.
    let outer = drawing.outline(&loops[loops.len() - 1], STAND);
    let ends: Vec<u32> = loops[loops.len() - 1].iter().map(|p| drawing.point(*p)).collect();
    let mut on_top = 0.0;
    if let (Some(l), TextPlace::Top) = (&plan.ink, s.text.place) {
        for glyph in &l.loops {
            drawing.outline(glyph, INK);
        }
    }
    let flat = drawing.triangulate()?;
    // Letters that run into the figure or over the edge would leave a hole.
    let written = plan.ink.is_some() && s.text.place == TextPlace::Top && {
        let bad = (0..flat.tris.len()).any(|t| {
            let w = flat.wind[t];
            w[INK] != 0
                && (w[STAND] <= 0
                    || w[FIGURE] != 0
                    || flat.across[t].iter().any(|o| flat.wind.get(*o as usize).is_none_or(|w| w[STAND] <= 0 || w[FIGURE] != 0)))
        });
        if bad {
            notes.push(Note::TextLeftOut { why: "it runs into the figure" });
        }
        !bad
    };
    if written {
        on_top = depth;
    }
    b.side(&lifted, &cut, &flat, true);
    let contact = area(&flat, |w| w[FIGURE] > 0 && w[STAND] > 0);
    emit(
        &mut b,
        &flat,
        |w| match (w[STAND] > 0, w[FIGURE] > 0) {
            (true, false) if written && w[INK] != 0 => Some(letters(1)),
            (true, false) => Some(stand(0, true)),
            (false, true) => Some(Face { level: 0, up: false, color, region: Region::Figure }),
            _ => None,
        },
        |p, level| p.extend(if level == 1 { top + on_top } else { top }),
    );

    // The sides, ring by ring from the top down. The top ring's lines may have been split where
    // the figure hangs over the edge.
    let mut over: Vec<u32> = ends.iter().map(|i| b.at(*i, 0, || flat.place(*i).extend(top))).collect();
    let mut chains: Vec<Vec<u32>> =
        outer.iter().map(|l| flat.chain(*l).iter().map(|i| b.at(*i, 0, || flat.place(*i).extend(top))).collect()).collect();
    for k in (0..profile.len() - 1).rev() {
        let z = profile[k].y;
        let under: Vec<u32> = loops[k].iter().map(|p| b.add(p.extend(z))).collect();
        let wrapped = k == band && s.text.place == TextPlace::Rim && plan.ink.is_some();
        if let (true, Some(l)) = (wrapped, &plan.ink) {
            wrap(&mut b, l, &loops[k], &normals, [z, profile[k + 1].y], [&under, &over], depth, [stand(0, true), letters(1)])?;
        } else {
            for i in 0..n {
                let j = (i + 1) % n;
                let mut ring = vec![under[i], under[j]];
                ring.extend(chains[i].iter().rev());
                for m in 1..ring.len() - 1 {
                    b.tri([ring[0], ring[m], ring[m + 1]], color, Region::Stand);
                }
            }
        }
        chains = (0..n).map(|i| vec![under[i], under[(i + 1) % n]]).collect();
        over = under;
    }
    // The bottom.
    let mut drawing = Drawing::default();
    drawing.outline(&loops[0], STAND);
    let ids: Vec<u32> = loops[0].iter().map(|p| drawing.point(*p)).collect();
    let flat = drawing.triangulate()?;
    b.next_drawing();
    for (id, v) in ids.iter().zip(&over) {
        b.bind(*id, 0, *v);
    }
    emit(&mut b, &flat, |w| (w[STAND] > 0).then_some(stand(0, false)), |p, _| p.extend(0.0));

    let mut mesh = b.mesh;
    mesh.separate_twins();
    // Twins at the bottom must not leave the bed.
    for p in &mut mesh.positions {
        if p.z.abs() < 0.01 {
            p.z = 0.0;
        }
    }
    Ok(Standing { mesh, moved: Vec3::new(offset.x, offset.y, ground - top), diameter: plan.size, contact, notes })
}

/// The colour most of the figure has just above the bed, for the cut under its feet.
fn underside(mesh: &TriMesh, count: usize) -> [u8; 3] {
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for t in 0..count {
        if mesh.corners(t).iter().any(|p| p.z < 1.0) {
            (0..3).for_each(|k| sum[k] += mesh.colors[t][k] as u64);
            n += 1;
        }
    }
    sum.map(|v| (v / n.max(1)) as u8)
}

/// The upright band of the stand unrolled, with letters drawn on it and rolled up again.
#[allow(clippy::too_many_arguments)]
fn wrap(
    b: &mut Builder,
    ink: &Line,
    ring: &[Vec2],
    normals: &[Vec2],
    z: [f32; 2],
    ends: [&[u32]; 2],
    depth: f32,
    faces: [Face; 2],
) -> anyhow::Result<()> {
    let n = ring.len();
    let along = lengths(ring);
    let mut d = Drawing::default();
    // Every corner of the outline gets an upright line, so letters bend exactly with the wall.
    let mut foot = Vec::with_capacity(n + 1);
    let mut head = Vec::with_capacity(n + 1);
    for s in &along {
        foot.push(d.point(Vec2::new(*s, z[0])));
        head.push(d.point(Vec2::new(*s, z[1])));
    }
    for i in 0..n {
        d.line(foot[i], foot[i + 1], STAND);
        d.line(head[i + 1], head[i], STAND);
        if i > 0 {
            d.fence(foot[i], head[i]);
        }
    }
    d.line(foot[n], head[n], STAND);
    d.line(head[0], foot[0], STAND);
    for l in &ink.loops {
        d.outline(l, INK);
    }
    let flat: Flat = d.triangulate()?;
    b.next_drawing();
    for i in 0..=n {
        b.bind(foot[i], 0, ends[0][i % n]);
        b.bind(head[i], 0, ends[1][i % n]);
    }
    emit(
        b,
        &flat,
        |w| (w[STAND] > 0).then(|| faces[(w[INK] != 0) as usize]),
        |p, level| {
            let i = along.partition_point(|s| *s <= p.x).clamp(1, n) - 1;
            let t = (p.x - along[i]) / (along[i + 1] - along[i]).max(1e-6);
            let j = (i + 1) % n;
            let out = if level == 1 { depth } else { 0.0 };
            (ring[i].lerp(ring[j], t) + normals[i].lerp(normals[j], t) * out).extend(p.y)
        },
    );
    Ok(())
}

/// Distance along the closed loop at each point, with the full length at the end.
fn lengths(ring: &[Vec2]) -> Vec<f32> {
    let mut out = vec![0.0f32];
    for i in 0..ring.len() {
        out.push(out[i] + ring[i].distance(ring[(i + 1) % ring.len()]));
    }
    out
}

/// Size and place of the stand and its text.
struct Plan {
    ring: Vec<Vec2>,
    size: f32,
    /// Middle of the stand in the figure's coordinates.
    centre: Vec2,
    /// Letters in place: around the origin for the top, along the unrolled band for the rim.
    ink: Option<Line>,
}

impl Plan {
    #[allow(clippy::too_many_arguments)]
    fn new(feet: &[Vec2], balance: Vec3, widest: f32, profile: &[Vec2], ink: Option<&Line>, s: &PrintSettings, notes: &mut Vec<Note>) -> Plan {
        let balance = balance.truncate();
        let (lo, hi) = feet
            .iter()
            .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let (lo, hi) = if feet.is_empty() { (balance, balance) } else { (lo, hi) };
        // Between the feet, pulled towards the balance point.
        let mut centre = ((lo + hi) / 2.0).lerp(balance, 0.35);
        if s.stand.shape == StandShape::None {
            return Plan { ring: Vec::new(), size: 0.0, centre, ink: None };
        }
        let rim = s.text.place == TextPlace::Rim && ink.is_some();
        let worn = if s.stand.shape == StandShape::Stone { wear(&s.stand) } else { 0.0 };
        let flat_inset = profile.iter().map(|p| p.x).fold(0.0, f32::max) + worn;
        let top_inset = profile[profile.len() - 1].x;
        let make = |size: f32| outline::outline(s.stand.shape, size, s.stand.seed, rim, flat_inset);
        let t = &s.text;

        // Text on top needs its strip in front of the feet.
        let wanted = t.size.unwrap_or((s.height * 0.055).max(4.0));
        if let (Some(l), TextPlace::Top) = (ink, t.place) {
            let strip = (l.hi.y - l.lo.y + GAP) * wanted;
            centre.y -= strip / 2.0;
        }
        let holds = |size: f32, margin: f32| {
            let ring = make(size);
            let top = outline::inset(&ring, &outline::normals(&ring), top_inset);
            let figure = feet.iter().map(|p| outline::depth(&top, *p - centre)).fold(f32::MAX, f32::min);
            // The balance point well inside keeps it from tipping.
            figure >= margin && outline::depth(&ring, balance - centre) >= size * 0.2
        };
        let smallest = |margin: f32| {
            let (mut a, mut b) = (8.0f32, 600.0f32);
            for _ in 0..18 {
                let m = (a + b) / 2.0;
                if holds(m, margin) { b = m } else { a = m }
            }
            (b * 2.0).ceil() / 2.0
        };
        let size = match s.stand.diameter {
            Some(d) => {
                let least = smallest(0.6);
                if least > d {
                    notes.push(Note::StandGrown { diameter_mm: least });
                }
                d.max(least)
            }
            // Pleasant proportions first, then whatever the feet, the balance and the text need.
            None => {
                let mut size = smallest(MARGIN).max(s.height * 0.42).max(widest * 0.4);
                if let (Some(l), TextPlace::Top) = (ink, t.place) {
                    size = size.max(((l.hi.x - l.lo.x) * wanted * 1.25).min(s.height * 0.8));
                    // Points and lobes leave less room than a disc of the same width.
                    while size < s.height * 0.95
                        && put_on_top(l, &make(size), feet, centre, top_inset, wanted, t, s.stand.shape).is_none_or(|x| x.1 < wanted * 0.8)
                    {
                        size += 1.5;
                    }
                }
                if let (Some(l), TextPlace::Rim) = (ink, t.place) {
                    // Wide enough for letters a nozzle can draw.
                    let good = t.size.unwrap_or((s.height * 0.036).max(3.2));
                    let tallest = (profile[2].y - profile[1].y - 0.9) / (l.hi.y - l.lo.y);
                    while size < s.height * 0.65 && on_rim(l, &make(size), profile, t).is_none_or(|x| x.1 < good.min(tallest) * 0.97) {
                        size += 1.0;
                    }
                }
                size
            }
        };
        let ring = make(size);
        let ink = ink.and_then(|l| {
            let placed = match t.place {
                TextPlace::Rim => on_rim(l, &ring, profile, t),
                TextPlace::Top => put_on_top(l, &ring, feet, centre, top_inset, wanted, t, s.stand.shape),
            };
            match placed {
                Some((line, size)) => {
                    if t.size.is_some_and(|w| w > size * 1.02) {
                        notes.push(Note::TextShrunk { size_mm: size });
                    }
                    Some(line)
                }
                None => {
                    notes.push(Note::TextLeftOut { why: "there is no room for it on the stand" });
                    None
                }
            }
        });
        Plan { ring, size, centre, ink }
    }
}

/// Smallest capital letter worth printing.
const LEAST: f32 = 1.5;

/// The line at `size` mm, widened, with `to` applied to every point. Long edges are split so that
/// they can bend.
fn shape(l: &Line, size: f32, t: &TextSettings, to: impl Fn(Vec2) -> Vec2) -> Line {
    let font = t.font.0.as_deref();
    let wide = glyphs::line(t.text.trim(), font, t.spacing, t.embolden / size);
    let mid = (l.lo.x + l.hi.x) / 2.0;
    let loops = wide
        .loops
        .iter()
        .map(|r| {
            let mut out = Vec::new();
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                let n = (a.distance(b) * size / 0.8).ceil().max(1.0) as usize;
                out.extend((0..n).map(|k| to((a.lerp(b, k as f32 / n as f32) - Vec2::new(mid, 0.0)) * size)));
            }
            out
        })
        .collect();
    Line { loops, lo: l.lo * size, hi: l.hi * size, missing: String::new() }
}

/// Letters on the unrolled band, centred on the front.
fn on_rim(l: &Line, ring: &[Vec2], profile: &[Vec2], t: &TextSettings) -> Option<(Line, f32)> {
    let along = lengths(ring);
    let n = ring.len();
    let (z0, z1) = (profile[1].y, profile[2].y);
    let edge = 0.35 + t.embolden;
    let tall = (z1 - z0 - 2.0 * edge) / (l.hi.y - l.lo.y);
    // The part of the outline that can be read from the front.
    let front = (0..n)
        .filter(|&i| ring[i].x <= 0.0 && ring[(i + 1) % n].x > 0.0 && ring[i].y < 0.0)
        .max_by(|&a, &b| ring[b].y.total_cmp(&ring[a].y))?;
    let (a, b) = (ring[front], ring[(front + 1) % n]);
    let middle = along[front] + a.distance(b) * (-a.x / (b.x - a.x).max(1e-6));
    // As far to both sides as the wall still faces the front.
    let faces = |i: usize| {
        let d = (ring[(i + 1) % n] - ring[i]).normalize_or_zero();
        d.x > 0.7
    };
    let right = (front..n).take_while(|i| faces(*i)).last().map(|i| along[i + 1] - middle)?;
    let left = (0..=front).rev().take_while(|i| faces(*i)).last().map(|i| middle - along[i])?;
    let seen = (left.min(right) * 2.0 - 1.5).min(along[n] * 0.4);
    let size = tall.min(seen / (l.hi.x - l.lo.x)).min(t.size.unwrap_or(f32::MAX));
    if size < LEAST {
        return None;
    }
    let base = (z0 + z1) / 2.0 - (l.lo.y + l.hi.y) / 2.0 * size;
    Some((shape(l, size, t, |p| Vec2::new(middle + p.x, base + p.y)), size))
}

/// Air between the letters and the feet, in capital heights.
const GAP: f32 = 0.45;

/// [`on_top`] for an outline and feet that are not in place yet.
#[allow(clippy::too_many_arguments)]
fn put_on_top(
    l: &Line,
    ring: &[Vec2],
    feet: &[Vec2],
    centre: Vec2,
    inset: f32,
    wanted: f32,
    t: &TextSettings,
    shape_of: StandShape,
) -> Option<(Line, f32)> {
    // The stone's edge is worn back from where its outline says.
    let top = outline::inset(ring, &outline::normals(ring), inset);
    let feet: Vec<Vec2> = feet.iter().map(|p| *p - centre).collect();
    on_top(l, &top, &feet, wanted, t, shape_of)
}

/// Letters in front of the feet, straight or bent along the edge.
fn on_top(l: &Line, top: &[Vec2], feet: &[Vec2], wanted: f32, t: &TextSettings, shape_of: StandShape) -> Option<(Line, f32)> {
    let front = top.iter().map(|p| p.y).fold(0.0, f32::min);
    let reach = -front;
    let bent = t.curved && matches!(shape_of, StandShape::Round | StandShape::Cloud | StandShape::Stone);
    let edge = if shape_of == StandShape::Stone { 2.2 } else { 0.9 } + t.embolden;
    let mut size = wanted;
    while size >= LEAST {
        let gap = GAP * size;
        let rise = l.hi.y * size;
        let half = (l.hi.x - l.lo.x) * size / 2.0;
        // As close to the edge as the outline allows; a star only has room further in.
        let mut base = edge - l.lo.y * size;
        while half / reach.max(1.0) < 1.25 && base + rise < reach * 1.2 {
            let line = if bent {
                let r = reach - base;
                shape(l, size, t, |p| {
                    let (sin, cos) = (p.x / r).sin_cos();
                    Vec2::new(sin, -cos) * (r - p.y)
                })
            } else {
                shape(l, size, t, |p| Vec2::new(p.x, front + base + p.y))
            };
            // Compare the feet with the strip the letters take.
            let clear = feet.iter().all(|f| {
                if bent {
                    let a = f.x.atan2(-f.y);
                    f.length() < reach - base - rise - gap * 0.4 || a.abs() * f.length() > half + gap
                } else {
                    f.y > front + base + rise + gap * 0.4 || f.x.abs() > half + gap
                }
            });
            if !clear {
                break;
            }
            if line.loops.iter().flatten().all(|p| outline::depth(top, *p) > edge - 0.3) {
                return Some((line, size));
            }
            base += 0.75;
        }
        size *= 0.94;
    }
    None
}

//! The emblems down the back of a cape that has levels, held over the cloth.
//!
//! An emblem is a flat picture, so it is placed as one rigid shape and not draped over the cloth,
//! whose lumps and folds would tear it. Every frame the cape's cloth under each emblem is posed with
//! the cape's bone matrices, and from it come the middle of the emblem, the way it faces and a
//! height that clears the highest cloth under it. The five middles are then fitted with one smooth
//! curve and the facings with another, so that the emblems always make one straight ornament down
//! the middle of the back that wind and motion may bend but fur and creases may not break up.
//!
//! The cost is a few hundred skinned vertices of the cloth for the five emblems, and nothing is
//! read back from the posed cape.
use super::*;
use crate::particles::SOLID;

mod fit;
use fit::{Edge, Poly, hull_edges, tallest_over};

/// How far an emblem floats over the highest cloth under it so that it is not inside it, model
/// units. The cape is about seven units tall.
const LIFT: f32 = 0.05;
/// How far beyond the drawn shape the cloth is looked at for what the emblem has to clear.
const EDGE: f32 = 0.08;
/// How far beyond the shape the cloth is taken into account for where the emblem faces.
const REACH: f32 = 0.3;
/// The most an emblem is slid in its plane to keep it in the stripe, model units.
const MOST_SLIDE: f32 = 0.5;
/// White, as on the game's capes, whatever light the star has when it is used.
const INK: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
/// The bone index that stands for no bone: a weight on it leaves the point where it is.
const NO_BONE: u8 = u8::MAX;
/// A cape triangle is part of the back when its normal is this far along the way the back faces.
const BACK_FACING: f32 = 0.25;
/// The cloth that an emblem rests on is no more than this below the place found for it, model units:
/// not the lining a unit under it.
const BELOW: f32 = 0.6;
/// And no more than this above it: cloth over the place covers the emblem, and a cape is thick, but
/// a hood or a collar that stands up further has nothing to do with the back it is drawn on.
const ABOVE: f32 = 1.5;

/// The cape's mesh in its bind pose, as skinned.
pub(super) struct Cloth<'a> {
    pub(super) positions: &'a [Vec3],
    pub(super) bones: &'a [[u8; 4]],
    pub(super) weights: &'a [[f32; 4]],
    pub(super) indices: &'a [u32],
}

/// A point carried by the cape: where it is in the bind pose and the bones that move it.
#[derive(Clone, Copy, Debug)]
struct Pin {
    at: Vec3,
    bones: [u8; 4],
    weights: [f32; 4],
}

/// A triangle of the cloth under an emblem and which way it faces: 1 when it faces out of the cape
/// in the bind pose, -1 when it is the other side of a layer, and 0 when it stands up out of the back
/// like a wall: it is something to clear, but it says nothing of which way the back faces.
#[derive(Clone, Copy, Debug)]
struct Tri {
    corners: [u32; 3],
    facing: f32,
}

/// One part of an emblem, as drawn: its points across and up the emblem, in model units, and its
/// triangles.
#[derive(Clone, Debug)]
struct Piece {
    points: Vec<Vec2>,
    indices: Vec<u32>,
}

/// One emblem: what it is drawn from, and the cloth under it.
#[derive(Clone, Debug)]
struct Place {
    /// Its middle, on the centre line of the cape in the bind pose.
    centre: Pin,
    /// Which way up and out of the cape it faces in the bind pose.
    up: Vec3,
    normal: Vec3,
    /// How far down the stripe from the first emblem it is in the bind pose, the parameter that the
    /// curve of the stripe runs along.
    down: f32,
    pieces: Vec<Piece>,
    /// What the emblem has to clear: the outline of all its pieces.
    outline: Vec<Edge>,
    /// Whether there is cloth under it in the bind pose. A short cape, a scarf or a shawl ends before
    /// the last emblems, which would hang in the air over the kid and are not drawn.
    shown: bool,
    /// The vertices of the cloth that the emblem is over, and the triangles between them.
    cloth: Vec<Pin>,
    tris: Vec<Tri>,
}

/// Where an emblem is, with the cape posed: its middle and the directions across it (`side`), up it
/// and out of it, which are at right angles.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub(super) centre: Vec3,
    pub(super) side: Vec3,
    pub(super) up: Vec3,
    pub(super) normal: Vec3,
}

/// The emblems of one cape, from the first place down the back to the last, each in its parts from
/// the inner emblem out.
#[derive(Clone, Debug, Default)]
pub(super) struct Emblems {
    places: Vec<Place>,
}

impl Emblems {
    /// Prepares the emblems that `fx` places on a cape. The places are in the cape mesh as it is
    /// stored and `to_bind` takes that to the bind pose the cape is skinned from.
    pub(super) fn attach(fx: &[OutfitFxKind], to_bind: Mat4, cloth: &Cloth) -> Self {
        let Some((places, shapes)) = fx.iter().find_map(|f| match f {
            OutfitFxKind::CapeStars { places, shapes } => Some((places, shapes)),
            _ => None,
        }) else {
            return Self::default();
        };
        let unit: Vec<Vec2> = shapes.iter().flat_map(|s| &s.points).map(|p| Vec2::from(*p)).collect();
        let mut out: Vec<Place> = Vec::new();
        for place in places {
            let place = to_bind * *place;
            let scale = place.x_axis.truncate().length();
            // The place without the size of the picture, so that its space is in model units.
            let frame = Mat4::from_cols(
                place.x_axis.truncate().normalize_or(Vec3::X).extend(0.0),
                place.y_axis.truncate().normalize_or(Vec3::Y).extend(0.0),
                place.z_axis.truncate().normalize_or(Vec3::Z).extend(0.0),
                place.w_axis,
            );
            let points: Vec<Vec2> = unit.iter().map(|p| *p * scale).collect();
            let (lo, hi) = points.iter().fold((Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)), |(l, h), p| (l.min(*p), h.max(*p)));
            let under = Under::new(&frame, lo - REACH, hi + REACH, cloth);
            let (pins, tris) = under.footprint(cloth);
            let outline = hull_edges(&points, EDGE);
            let shown = under.covers(&outline);
            out.push(Place {
                centre: cloth.pin(frame.w_axis.truncate(), &under.shares(Vec2::ZERO)),
                up: frame.y_axis.truncate(),
                normal: frame.z_axis.truncate(),
                down: 0.0,
                pieces: shapes
                    .iter()
                    .map(|s| Piece { points: s.points.iter().map(|p| Vec2::from(*p) * scale).collect(), indices: s.indices.clone() })
                    .collect(),
                outline,
                shown,
                cloth: pins,
                tris,
            });
        }
        if let Some(first) = out.first() {
            let (top, up) = (first.centre.at, first.up);
            for place in &mut out {
                place.down = (top - place.centre.at).dot(up);
            }
        }
        Self { places: out }
    }

    /// Where every emblem is with the cape posed by `skin`.
    ///
    /// The cloth under each is posed; the middle of each is the posed point of the centre line, and
    /// its facing the way the cloth under it faces on the whole. A curve through the middles and
    /// another through the facings smooth out what the cloth's roughness does to them, and the
    /// emblems are then lifted over the highest cloth under each by a height that is also smooth.
    pub(super) fn frames(&self, skin: &[Mat4]) -> Vec<Frame> {
        let places: Vec<&Place> = self.places.iter().filter(|p| p.shown).collect();
        if places.is_empty() {
            return Vec::new();
        }
        let ts: Vec<f32> = places.iter().map(|p| p.down).collect();
        let posed: Vec<Vec<Vec3>> = places.iter().map(|p| p.cloth.iter().map(|pin| pin.posed(skin)).collect()).collect();
        let centres: Vec<Vec3> = places.iter().map(|p| p.centre.posed(skin)).collect();
        let normals: Vec<Vec3> = places
            .iter()
            .zip(&posed)
            .map(|(place, q)| {
                let sum: Vec3 = place
                    .tris
                    .iter()
                    .map(|t| {
                        let [a, b, c] = t.corners.map(|i| q[i as usize]);
                        (b - a).cross(c - a) * t.facing
                    })
                    .sum();
                // A cape with no cloth under an emblem still has the way the bones turn it.
                sum.try_normalize().unwrap_or_else(|| place.turned(place.normal, skin))
            })
            .collect();
        let middle = Poly::fit(&ts, &centres, 1);
        let facing = Poly::fit(&ts, &normals, 2);
        let mut frames: Vec<Frame> = places
            .iter()
            .enumerate()
            .map(|(k, place)| {
                let normal = facing.at(ts[k]).try_normalize().unwrap_or(normals[k]);
                // Up the stripe, which is the way back up the parameter; a single emblem has no
                // stripe, so it goes the way the bones turn it.
                let along = -middle.slope(ts[k]);
                let turned = place.turned(place.up, skin);
                let up = if places.len() > 1 && along.length_squared() > 1e-8 { along } else { turned };
                let up = if up.dot(turned) < 0.0 { -up } else { up };
                let up = (up - normal * up.dot(normal)).try_normalize().unwrap_or_else(|| normal.any_orthonormal_vector());
                Frame { centre: middle.at(ts[k]), side: up.cross(normal), up, normal }
            })
            .collect();
        // How high over the plane of each, at least, so that no cloth under it is above it. Lifting
        // along a facing that is not the stripe's moves an emblem along and across the stripe as
        // well, so it is slid back in its own plane, which does not change what it clears; the
        // plane is looked at again with the emblem where it will be, since the cloth there is not
        // quite what was under it.
        let axes = (places.len() > 1)
            .then(|| {
                let down = (-middle.slope(ts[0])).try_normalize()?;
                let out = frames.iter().map(|f| f.normal).sum::<Vec3>();
                Some((down, down.cross(out).try_normalize()?))
            })
            .flatten();
        let mut slide = vec![Vec3::ZERO; frames.len()];
        let mut lift = vec![LIFT; frames.len()];
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..2 {
            let mut high: Vec<(f32, f32)> = Vec::new();
            for (k, place) in places.iter().enumerate() {
                let (f, at) = (frames[k], frames[k].centre + slide[k]);
                let local = |p: Vec3| {
                    let d = p - at;
                    Vec3::new(d.dot(f.side), d.dot(f.up), d.dot(f.normal))
                };
                let tallest = place
                    .tris
                    .iter()
                    .filter_map(|t| {
                        let corners = t.corners.map(|i| local(posed[k][i as usize]));
                        tallest_over(corners, &place.outline, &mut a, &mut b)
                    })
                    .reduce(f32::max);
                if let Some(z) = tallest {
                    high.push((ts[k], z + LIFT));
                }
            }
            let fit = Lift::new(&high);
            for k in 0..frames.len() {
                lift[k] = fit.at(ts[k]);
                slide[k] = axes.map_or(Vec3::ZERO, |(along, across)| frames[k].slide_back(lift[k], along, across));
            }
        }
        for (k, f) in frames.iter_mut().enumerate() {
            f.centre += slide[k] + f.normal * lift[k];
        }
        frames
    }

    /// Adds the emblems a cape of this level shows, with the cape posed by `skin`. `to_world` takes
    /// the cape's space to the space the particles are drawn in.
    pub(super) fn append(
        &self,
        level: CapeLevel,
        skin: &[Mat4],
        to_world: &Mat4,
        verts: &mut Vec<ParticleVertexGpu>,
        indices: &mut Vec<u32>,
    ) {
        if level.diamonds() == 0 {
            return;
        }
        // All the emblems are placed even when fewer are shown, so that the stripe does not change
        // with the level.
        let mut frames = self.frames(skin).into_iter();
        for (n, place) in self.places.iter().enumerate().filter(|(_, p)| p.shown) {
            let Some(f) = frames.next() else {
                break;
            };
            if n >= level.diamonds() {
                break;
            }
            for piece in place.pieces.iter().take(level.pieces(n)) {
                let base = verts.len() as u32;
                verts.extend(piece.points.iter().map(|p| ParticleVertexGpu {
                    pos: to_world.transform_point3(f.centre + f.side * p.x + f.up * p.y).to_array(),
                    uv: SOLID,
                    color: INK,
                }));
                indices.extend(piece.indices.iter().map(|i| base + i));
            }
        }
    }
}

impl Frame {
    /// How far to move in the plane of the emblem, so that moving `lift` out of it as well leaves the
    /// emblem where it was along the stripe and across it, whose directions are `along` and
    /// `across`, and moves it only out of the back of the cape.
    fn slide_back(&self, lift: f32, along: Vec3, across: Vec3) -> Vec3 {
        let (a, b) = (self.up.dot(along), self.side.dot(along));
        let (c, d) = (self.up.dot(across), self.side.dot(across));
        let det = a * d - b * c;
        // An emblem turned a long way from the stripe has no good way back.
        if det.abs() < 0.3 {
            return Vec3::ZERO;
        }
        let (x, y) = (-lift * self.normal.dot(along), -lift * self.normal.dot(across));
        let slide = self.up * ((x * d - b * y) / det) + self.side * ((a * y - c * x) / det);
        if slide.length() > MOST_SLIDE { Vec3::ZERO } else { slide }
    }
}

/// How far the emblems are lifted along their facing, down the stripe: given where there is cloth
/// under an emblem, the best straight or curved fit to how high that is, and then no lower than any
/// of them. A rough cape does not put one emblem high and the next low, and none is under cloth.
struct Lift {
    fit: Poly,
    /// How far above the fit the cloth reaches at its worst, which the fit is moved up by.
    above: f32,
    any: bool,
}

impl Lift {
    /// `high` is the parameter of each emblem that has cloth under it and how high it must be.
    fn new(high: &[(f32, f32)]) -> Self {
        let (ts, zs): (Vec<f32>, Vec<Vec3>) = high.iter().map(|&(t, z)| (t, Vec3::new(z, 0.0, 0.0))).unzip();
        let fit = Poly::fit(&ts, &zs, 2);
        let above = ts.iter().zip(&zs).map(|(t, z)| z.x - fit.at(*t).x).fold(0.0f32, f32::max);
        Self { fit, above, any: !ts.is_empty() }
    }

    fn at(&self, t: f32) -> f32 {
        if self.any { self.fit.at(t).x + self.above } else { LIFT }
    }
}

impl Place {
    /// `direction` of this emblem in the bind pose, as the bones that carry its middle turn it.
    fn turned(&self, direction: Vec3, skin: &[Mat4]) -> Vec3 {
        let step = Pin { at: self.centre.at + direction, ..self.centre };
        (step.posed(skin) - self.centre.posed(skin)).try_normalize().unwrap_or(direction)
    }
}

impl Pin {
    /// Where the pin is with the cape posed by `skin`, skinned as `skin_custom_vertices` does it.
    fn posed(&self, skin: &[Mat4]) -> Vec3 {
        let (mut sum, mut total) = (Vec3::ZERO, 0.0);
        for (&bone, &w) in self.bones.iter().zip(&self.weights) {
            if w <= 0.0 {
                continue;
            }
            if bone == NO_BONE {
                sum += self.at * w;
                total += w;
            } else if let Some(m) = skin.get(bone as usize) {
                sum += m.transform_point3(self.at) * w;
                total += w;
            }
        }
        if total > 1e-4 { sum / total } else { self.at }
    }
}

/// The cloth under one emblem, in the space of the place where the emblem is put: x across it, y up
/// it and z out of the cloth, in model units.
struct Under {
    /// The vertices of the cape in this space.
    local: Vec<Vec3>,
    /// The triangles of the back that reach the emblem, with which way each faces.
    tris: Vec<Tri>,
}

impl Under {
    /// The cloth under the emblem that fills `lo` to `hi` in the place. A place is found from the
    /// cloth around it, so it may be off the cloth that is under the emblem.
    fn new(frame: &Mat4, lo: Vec2, hi: Vec2, cloth: &Cloth) -> Self {
        let into = frame.inverse();
        let local: Vec<Vec3> = cloth.positions.iter().map(|&p| into.transform_point3(p)).collect();
        let tris: Vec<Tri> = cloth
            .indices
            .chunks_exact(3)
            .filter_map(|t| {
                let corners = [t[0], t[1], t[2]];
                let [a, b, c] = corners.map(|i| local.get(i as usize).copied());
                let (a, b, c) = (a?, b?, c?);
                let z = (b - a).cross(c - a).normalize_or_zero().z;
                // A corner in the way is enough: the triangle may be big, the emblem is small.
                let near = [a, b, c].iter().any(|p| p.z > -BELOW && p.z < ABOVE);
                let facing = if z.abs() >= BACK_FACING { z.signum() } else { 0.0 };
                (near && triangle_reaches(a, b, c, lo, hi)).then_some(Tri { corners, facing })
            })
            .collect();
        Self { local, tris }
    }

    /// The cloth under the point `at` of the place: the weights of the three vertices of its
    /// triangle.
    fn shares(&self, at: Vec2) -> Vec<(usize, f32)> {
        // Of what lies under it, the cloth nearest the place, which was found on the outer layer
        // of the cloth and so is not the lining under it.
        let hit = self
            .tris
            .iter()
            .filter(|t| t.facing != 0.0)
            .filter_map(|t| {
                let [a, b, c] = t.corners.map(|i| self.local[i as usize]);
                let w = barycentric_xy(at, a, b, c)?;
                Some(((a.z * w[0] + b.z * w[1] + c.z * w[2]).abs(), t.corners, w))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        match hit {
            Some((_, corners, w)) => corners.into_iter().zip(w).map(|(i, w)| (i as usize, w)).collect(),
            // Off the edge of the cloth: it is the vertex nearest in the plane.
            None => self
                .tris
                .iter()
                .filter(|t| t.facing != 0.0)
                .flat_map(|t| t.corners)
                .min_by(|&i, &j| {
                    let d = |k: u32| self.local[k as usize].truncate().distance_squared(at);
                    d(i).total_cmp(&d(j))
                })
                .map(|i| vec![(i as usize, 1.0)])
                .unwrap_or_default(),
        }
    }

    /// Whether any of the cloth is under the outline.
    fn covers(&self, outline: &[Edge]) -> bool {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        self.tris.iter().any(|t| tallest_over(t.corners.map(|i| self.local[i as usize]), outline, &mut a, &mut b).is_some())
    }

    /// The vertices of those triangles as pins, and the triangles by them.
    fn footprint(&self, cloth: &Cloth) -> (Vec<Pin>, Vec<Tri>) {
        let mut used: HashMap<u32, u32> = HashMap::new();
        let mut pins = Vec::new();
        let tris = self
            .tris
            .iter()
            .map(|t| {
                let corners = t.corners.map(|i| {
                    *used.entry(i).or_insert_with(|| {
                        let v = i as usize;
                        pins.push(Pin {
                            at: cloth.positions[v],
                            bones: cloth.bones.get(v).copied().unwrap_or_default(),
                            weights: cloth.weights.get(v).copied().unwrap_or_default(),
                        });
                        pins.len() as u32 - 1
                    })
                });
                Tri { corners, facing: t.facing }
            })
            .collect();
        (pins, tris)
    }
}

impl Cloth<'_> {
    /// Gives a point at `at` the skin weights of cape vertices, each as much as its share says.
    fn pin(&self, at: Vec3, shares: &[(usize, f32)]) -> Pin {
        // Weights per bone, summed over the vertices; the strongest four are kept.
        let mut mix: Vec<(u8, f32)> = Vec::with_capacity(12);
        for &(i, share) in shares {
            let bones = self.bones.get(i).copied().unwrap_or_default();
            let weights = self.weights.get(i).copied().unwrap_or_default();
            for (bone, w) in bones.into_iter().zip(weights) {
                if w <= 0.0 || share <= 0.0 {
                    continue;
                }
                match mix.iter_mut().find(|m| m.0 == bone) {
                    Some(m) => m.1 += w * share,
                    None => mix.push((bone, w * share)),
                }
            }
        }
        mix.sort_by(|a, b| b.1.total_cmp(&a.1));
        mix.truncate(4);
        let total: f32 = mix.iter().map(|m| m.1).sum();
        let mut pin = Pin { at, bones: [NO_BONE; 4], weights: [0.0; 4] };
        if total > 0.0 {
            for (k, (bone, w)) in mix.into_iter().enumerate() {
                pin.bones[k] = bone;
                pin.weights[k] = w / total;
            }
        }
        pin
    }
}

/// Whether a triangle of the cloth could be under the box of the emblem.
fn triangle_reaches(a: Vec3, b: Vec3, c: Vec3, lo: Vec2, hi: Vec2) -> bool {
    let (min, max) = (a.min(b).min(c), a.max(b).max(c));
    max.x >= lo.x && min.x <= hi.x && max.y >= lo.y && min.y <= hi.y
}

/// Weights of `a`, `b` and `c` for the point of their triangle that lies at `q` in x and y.
fn barycentric_xy(q: Vec2, a: Vec3, b: Vec3, c: Vec3) -> Option<[f32; 3]> {
    let (v0, v1, v2) = ((b - a).truncate(), (c - a).truncate(), q - a.truncate());
    let den = v0.x * v1.y - v1.x * v0.y;
    if den.abs() < 1e-9 {
        return None;
    }
    let v = (v2.x * v1.y - v1.x * v2.y) / den;
    let w = (v0.x * v2.y - v2.x * v0.y) / den;
    let u = 1.0 - v - w;
    [u, v, w].iter().all(|&k| k >= -1e-4).then_some([u, v, w])
}

#[cfg(test)]
mod capes;
#[cfg(test)]
mod tests;

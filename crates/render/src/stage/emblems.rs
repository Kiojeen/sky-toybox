//! The emblems down the back of a cape that has levels, held on the cloth.
//!
//! Each point of an emblem is laid on the cape's cloth in the bind pose, a hair off it, and is
//! given the skin weights of the cape vertices of the triangle it lies on, as if it were a vertex
//! of the cape. Posing it with the same bone matrices as the cape, in the same frame, takes it
//! through every swing, fold and breeze that the cape takes; nothing is read back from the posed
//! cape and the cost is one skinned point per point of the emblems.
use super::*;
use crate::particles::SOLID;

/// How far an emblem floats off the cloth under it so that it is not inside it, model units.
/// The cape is about seven units tall.
const LIFT: f32 = 0.07;
/// White, as on the game's capes, whatever light the star has when it is used.
const INK: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
/// The bone index that stands for no bone: a weight on it leaves the point where it is.
const NO_BONE: u8 = u8::MAX;
/// A cape triangle is part of the back when its normal is this far along the way the back faces.
const BACK_FACING: f32 = 0.25;

/// The cape's mesh in its bind pose, as skinned.
pub(super) struct Cloth<'a> {
    pub(super) positions: &'a [Vec3],
    pub(super) bones: &'a [[u8; 4]],
    pub(super) weights: &'a [[f32; 4]],
    pub(super) indices: &'a [u32],
}

/// A point of an emblem: where it is in the bind pose and the bones that carry it.
#[derive(Clone, Copy, Debug)]
struct Pin {
    at: Vec3,
    bones: [u8; 4],
    weights: [f32; 4],
}

/// One part of an emblem, as drawn: the pins of its points and its triangles.
#[derive(Clone, Debug)]
struct Piece {
    pins: Vec<Pin>,
    indices: Vec<u32>,
}

/// The emblems of one cape, from the first place down the back to the last, each in its parts from
/// the inner emblem out.
#[derive(Clone, Debug, Default)]
pub(super) struct Emblems {
    places: Vec<Vec<Piece>>,
}

impl Emblems {
    /// Pins the emblems that `fx` places on a cape. The places are in the cape mesh as it is
    /// stored and `to_bind` takes that to the bind pose the cape is skinned from.
    pub(super) fn attach(fx: &[OutfitFxKind], to_bind: Mat4, cloth: &Cloth) -> Self {
        let Some((places, shapes)) = fx.iter().find_map(|f| match f {
            OutfitFxKind::CapeStars { places, shapes } => Some((places, shapes)),
            _ => None,
        }) else {
            return Self::default();
        };
        // The room the biggest part of an emblem needs.
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for p in shapes.iter().flat_map(|s| &s.points) {
            lo = lo.min(Vec2::from(*p));
            hi = hi.max(Vec2::from(*p));
        }
        let places = places
            .iter()
            .map(|place| {
                let place = to_bind * *place;
                let under = Under::new(&place, lo - 0.1, hi + 0.1, cloth);
                shapes
                    .iter()
                    .map(|shape| Piece {
                        pins: shape.points.iter().map(|p| under.pin(Vec2::from(*p), cloth)).collect(),
                        indices: shape.indices.clone(),
                    })
                    .collect()
            })
            .collect();
        Self { places }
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
        for (n, place) in self.places.iter().enumerate().take(level.diamonds()) {
            for piece in place.iter().take(level.pieces(n)) {
                let base = verts.len() as u32;
                verts.extend(piece.pins.iter().map(|pin| ParticleVertexGpu {
                    pos: to_world.transform_point3(pin.posed(skin)).to_array(),
                    uv: SOLID,
                    color: INK,
                }));
                indices.extend(piece.indices.iter().map(|i| base + i));
            }
        }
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

/// The cloth under one emblem, in the space of the place where the emblem is put: x and y across
/// it as the shape is drawn, z out of the cloth.
struct Under {
    /// The place, which takes this space to the bind pose.
    place: Mat4,
    /// The vertices of the cape in this space.
    local: Vec<Vec3>,
    /// The triangles of the back that reach the emblem.
    tris: Vec<[u32; 3]>,
}

impl Under {
    /// The cloth under the emblem that fills `lo` to `hi` in the place. A place is found from the
    /// cloth around it, so it may be off the cloth that is under the emblem.
    fn new(place: &Mat4, lo: Vec2, hi: Vec2, cloth: &Cloth) -> Self {
        let into = place.inverse();
        let local: Vec<Vec3> = cloth.positions.iter().map(|&p| into.transform_point3(p)).collect();
        let tris: Vec<[u32; 3]> = cloth
            .indices
            .chunks_exact(3)
            .filter_map(|t| {
                let t = [t[0], t[1], t[2]];
                let [a, b, c] = t.map(|i| local.get(i as usize).copied());
                let (a, b, c) = (a?, b?, c?);
                let faces = (b - a).cross(c - a).normalize_or_zero().z.abs() >= BACK_FACING;
                // The cloth the place was found on, not the lining a unit under it.
                let near = |p: Vec3| p.z.abs() < 0.6;
                // A corner in the way is enough: the triangle may be big, the emblem is small.
                (faces && [a, b, c].iter().any(|p| near(*p)) && triangle_reaches(a, b, c, lo, hi)).then_some(t)
            })
            .collect();
        Self { place: *place, local, tris }
    }

    /// Where the point `at` of the shape is on the cloth, and the weights of the cape there.
    fn pin(&self, at: Vec2, cloth: &Cloth) -> Pin {
        // Of what lies under it, the cloth nearest the place, which was found on the outer layer
        // of the cloth and so is not the lining under it.
        let hit = self
            .tris
            .iter()
            .filter_map(|&t| {
                let [a, b, c] = t.map(|i| self.local[i as usize]);
                let w = barycentric_xy(at, a, b, c)?;
                let z = a.z * w[0] + b.z * w[1] + c.z * w[2];
                Some((z.abs(), t, w, z))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let (tri, w, z) = match hit {
            Some((_, t, w, z)) => (t, w, z),
            None => {
                // Off the edge of the cloth: it is the vertex nearest in the plane.
                let nearest = self
                    .tris
                    .iter()
                    .flatten()
                    .copied()
                    .min_by(|&i, &j| {
                        let d = |k: u32| self.local[k as usize].truncate().distance_squared(at);
                        d(i).total_cmp(&d(j))
                    });
                match nearest {
                    Some(i) => ([i, i, i], [1.0, 0.0, 0.0], self.local[i as usize].z),
                    None => ([0; 3], [0.0; 3], 0.0),
                }
            }
        };
        // Out of the place, which lies along the cloth, and not out of the cloth under a lump.
        let out = (Mat3::from_mat4(self.place).inverse().transpose() * Vec3::Z).normalize_or_zero();
        let on = self.place.transform_point3(Vec3::new(at.x, at.y, z));
        cloth.pin(on + out * LIFT, &tri.map(|i| i as usize).into_iter().zip(w).collect::<Vec<_>>())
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
mod tests;

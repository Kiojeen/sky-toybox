//! The level's baked light where somebody stands, for what the level itself does not hold: kids and
//! props. The game bakes light on surfaces only, so this gathers it from the floors around.

use glam::{Mat3, Mat4, Vec3};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use data::game::terrain::TerrainKind;

use super::scene::{MeshData, ObjectData, TerrainData};

/// Side of a cell, metres. About as fine as the corners of the ground lie.
const CELL: f32 = 1.5;
/// Steps a long triangle is cut into at most, each way.
const STEPS: usize = 48;
/// A floor is at least this level (the height of its normal).
const FLOOR: f32 = 0.35;

/// Light at a place. Baked light is stored without the colours of sun and sky, which an event or a
/// zone may change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocalLight {
    /// What to multiply the sky's colour with.
    pub sky: Vec3,
    /// What to multiply the sun's colour with: sunlight that arrives in a roundabout way.
    pub sun: Vec3,
    /// How much of the sun gets here straight, 0 to 1.
    pub sunlit: f32,
    /// Strength of the level's lamps.
    pub lamps: f32,
    /// Where most of the light comes from; shorter than 1 the more sides it comes from.
    pub from: Vec3,
    /// The colour of the ground.
    pub ground: Vec3,
}

impl LocalLight {
    /// Open country: what the game gives things it has not baked.
    pub const OPEN: Self =
        Self { sky: Vec3::ONE, sun: Vec3::ZERO, sunlit: 1.0, lamps: 0.0, from: Vec3::Y, ground: Vec3::splat(0.3) };

    fn baked(l0: [u8; 4], l1: [u8; 4], l2: [u8; 4], ground: Vec3) -> Self {
        let u = |b: u8| f32::from(b) / 255.0;
        let light = Vec3::new(u(l0[0]).powi(2), u(l0[1]).powi(2), u(l0[2]).powi(2)) / u(l0[3]).max(1e-4);
        let warm = u(l1[0]);
        let dir = |b: u8| u(b) * 2.007_874 - 1.007_874;
        Self {
            sky: light * (1.0 - warm),
            sun: light * warm,
            sunlit: u(l1[1]).powi(2),
            lamps: u(l1[3]) * (f32::from(l1[2]) - 128.0).exp2(),
            from: Vec3::new(dir(l2[0]), dir(l2[1]), dir(l2[2])),
            ground,
        }
    }

    /// As the files have it for a corner of a mesh, with `share` of the light from all around.
    pub(super) fn as_baked(&self, share: f32) -> [u8; 12] {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let all = (self.sky + self.sun) * share;
        // Colours are kept as roots with what they are divided by; the lamps with a power of two.
        let most = all.max_element().max(1.0);
        let root = (all / most).max(Vec3::ZERO).map(f32::sqrt);
        let warm = self.sun.element_sum() / (self.sky + self.sun).element_sum().max(1e-6);
        let power = if self.lamps > 0.0 { self.lamps.log2().ceil().clamp(-127.0, 127.0) } else { -128.0 };
        let dir = |v: f32| b((v + 1.007_874) / 2.007_874);
        [b(root.x), b(root.y), b(root.z), b(1.0 / most), b(warm), b(self.sunlit.max(0.0).sqrt()), (power + 128.0) as u8]
            .into_iter()
            .chain([b(self.lamps * (-power.max(-127.0)).exp2()), dir(self.from.x), dir(self.from.y), dir(self.from.z), 0])
            .collect::<Vec<_>>()
            .try_into()
            .expect("twelve")
    }

    fn add(&mut self, o: &Self, w: f32) {
        self.sky += o.sky * w;
        self.sun += o.sun * w;
        self.sunlit += o.sunlit * w;
        self.lamps += o.lamps * w;
        self.from += o.from * w;
        self.ground += o.ground * w;
    }

    fn scaled(&self, f: f32) -> Self {
        let mut out = Self::default();
        out.add(self, f);
        out
    }
}

/// Cells of a block along each side. Floors run on, so a cell's neighbours are asked for next to
/// it: looking up blocks instead of cells is most of what makes filling and reading quick.
const BLOCK: i32 = 8;
/// No cell there.
const NONE: u32 = u32::MAX;

/// The places of a layer of cells in the list: a block is flat, as floors are.
type Block = [u32; (BLOCK * BLOCK) as usize];

/// The floors' light, in cells.
#[derive(Clone, Debug, Default)]
pub struct LightField {
    /// By block along x, cell along y and block along z, where its cells are in `blocks`.
    index: HashMap<[i32; 3], u32, BuildHasherDefault<Mix>>,
    blocks: Vec<Block>,
    cells: Vec<(LocalLight, f32)>,
    /// The block written last.
    last: Option<([i32; 3], u32)>,
}

/// A quick hash for places, which nobody chooses to collide.
#[derive(Clone, Copy, Debug, Default)]
struct Mix(u64);

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_i32(&mut self, v: i32) {
        self.write_u64(u64::from(v as u32));
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// The block of a cell, and its place in the block.
fn split(cell: [i32; 3]) -> ([i32; 3], usize) {
    let [x, y, z] = cell;
    ([x.div_euclid(BLOCK), y, z.div_euclid(BLOCK)], (x.rem_euclid(BLOCK) * BLOCK + z.rem_euclid(BLOCK)) as usize)
}

impl LightField {
    pub(super) fn new(terrain: Option<&TerrainData>, objects: &[ObjectData], meshes: &[MeshData], place: impl Fn(usize) -> Option<Mat4>) -> Self {
        let mut out = Self::default();
        if let Some(t) = terrain {
            let pieces = t.pieces.iter().filter(|p| place(p.object).is_some()).map(|p| (p.layer, &p.indices));
            for (layer, indices) in t.layers.iter().enumerate().map(|(i, l)| (i, &l.indices)).chain(pieces) {
                if t.layers[layer].def.kind == TerrainKind::Cloud {
                    continue;
                }
                let ground = t.layers[layer].def.color;
                for tri in indices.as_chunks::<3>().0 {
                    let Some(v) = tri.iter().map(|i| t.vertices.get(*i as usize)).collect::<Option<Vec<_>>>() else { continue };
                    let light = [v[0], v[1], v[2]].map(|v| LocalLight::baked(v.light0, v.light1, v.light2, ground));
                    out.floor([v[0], v[1], v[2]].map(|v| Vec3::from(v.position)), light);
                }
            }
        }
        for (i, o) in objects.iter().enumerate().filter(|(_, o)| o.baked && !o.terrain) {
            let Some(model) = place(i) else { continue };
            let m = &meshes[o.mesh];
            let up = Mat3::from_mat4(model).determinant().signum();
            for tri in m.indices.as_chunks::<3>().0 {
                let Some(p) = corners(tri, |i| Some(model.transform_point3(Vec3::from(m.vertices.get(i)?.position)))) else { continue };
                // Most triangles are no floor; leave those before their light is read.
                if (p[1] - p[0]).cross(p[2] - p[0]).y * up <= 0.0 {
                    continue;
                }
                let light = corners(tri, |i| {
                    let l = o.light.get(i)?;
                    Some(LocalLight::baked([l[0], l[1], l[2], l[3]], [l[4], l[5], l[6], l[7]], [l[8], l[9], l[10], l[11]], Vec3::splat(0.25)))
                });
                if let Some(light) = light {
                    out.floor(p, light);
                }
            }
        }
        out
    }

    fn cell_mut(&mut self, cell: [i32; 3]) -> &mut (LocalLight, f32) {
        let (key, place) = split(cell);
        let block = match self.last {
            Some((k, b)) if k == key => b,
            _ => {
                let blocks = &mut self.blocks;
                let b = *self.index.entry(key).or_insert_with(|| {
                    blocks.push([NONE; (BLOCK * BLOCK) as usize]);
                    blocks.len() as u32 - 1
                });
                self.last = Some((key, b));
                b
            }
        };
        let at = &mut self.blocks[block as usize][place];
        if *at == NONE {
            *at = self.cells.len() as u32;
            self.cells.push(Default::default());
        }
        &mut self.cells[*at as usize]
    }

    fn block(&self, key: [i32; 3]) -> Option<&Block> {
        self.blocks.get(*self.index.get(&key)? as usize)
    }

    /// Spreads a triangle's light over the cells it lies in, if one can stand on it.
    fn floor(&mut self, p: [Vec3; 3], light: [LocalLight; 3]) {
        let across = (p[1] - p[0]).cross(p[2] - p[0]);
        let area = across.length();
        if area < 1e-6 || across.y.abs() < FLOOR * area || !area.is_finite() {
            return;
        }
        let longest = (p[1] - p[0]).length().max((p[2] - p[0]).length()).max((p[2] - p[1]).length());
        let steps = ((longest / CELL).ceil() as usize).clamp(1, STEPS);
        let part = area / (steps * steps) as f32;
        for a in 0..steps {
            for b in 0..steps - a {
                let (u, v) = ((a as f32 + 1.0 / 3.0) / steps as f32, (b as f32 + 1.0 / 3.0) / steps as f32);
                let w = 1.0 - u - v;
                let at = p[0] * w + p[1] * u + p[2] * v;
                let mut here = light[0].scaled(w);
                here.add(&light[1], u);
                here.add(&light[2], v);
                let cell = self.cell_mut(cell_of(at));
                cell.0.add(&here, part);
                cell.1 += part;
            }
        }
    }

    /// The light on somebody who stands at `p`.
    pub fn at(&self, p: Vec3) -> LocalLight {
        let mid = cell_of(p);
        // First the ground next to the feet, then further out for somebody in the air.
        for reach in [1, 3, 8] {
            let mut sum = LocalLight::default();
            let mut weight = 0.0;
            for x in -reach..=reach {
                for y in -2 * reach..=1 {
                    let mut block: Option<([i32; 3], Option<&Block>)> = None;
                    for z in -reach..=reach {
                        let key = [mid[0] + x, mid[1] + y, mid[2] + z];
                        let (of, place) = split(key);
                        let there = match block {
                            Some((k, b)) if k == of => b,
                            _ => {
                                let b = self.block(of);
                                block = Some((of, b));
                                b
                            }
                        };
                        let Some((light, w)) = there.and_then(|b| self.cells.get(b[place] as usize)).filter(|c| c.1 > 0.0) else { continue };
                        let far = ((Vec3::new(key[0] as f32, key[1] as f32, key[2] as f32) + 0.5) * CELL - p) / (CELL * reach as f32);
                        let near = (1.0 - (far * Vec3::new(1.0, 0.5, 1.0)).length() / 1.6).max(0.0).powi(2);
                        sum.add(light, near / w);
                        weight += near;
                    }
                }
            }
            if weight > 1e-4 {
                return sum.scaled(1.0 / weight);
            }
        }
        LocalLight::OPEN
    }
}

fn corners<T>(tri: &[u32; 3], get: impl Fn(usize) -> Option<T>) -> Option<[T; 3]> {
    Some([get(tri[0] as usize)?, get(tri[1] as usize)?, get(tri[2] as usize)?])
}

fn cell_of(p: Vec3) -> [i32; 3] {
    (p / CELL).floor().as_ivec3().to_array()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_on_both_sides_of_nought_keep_apart() {
        let mut f = LightField::default();
        let places = [[-9, 0, -1], [-8, 0, -1], [-1, 0, 0], [0, 0, -8], [0, 1, 0], [7, 0, 7], [8, 0, 7]];
        for (i, c) in places.iter().enumerate() {
            f.cell_mut(*c).1 = i as f32 + 1.0;
        }
        for (i, c) in places.iter().enumerate() {
            assert_eq!(f.cell_mut(*c).1, i as f32 + 1.0);
        }
        assert_eq!(f.cells.len(), places.len());
    }

    #[test]
    fn light_survives_the_files_form() {
        let l = LocalLight { sky: Vec3::new(0.9, 1.2, 2.0), sun: Vec3::new(0.3, 0.4, 0.66), sunlit: 0.5, lamps: 3.0, from: Vec3::Y, ground: Vec3::ONE };
        let b = l.as_baked(1.0);
        let back = LocalLight::baked([b[0], b[1], b[2], b[3]], [b[4], b[5], b[6], b[7]], [b[8], b[9], b[10], b[11]], Vec3::ONE);
        assert!((back.sky - l.sky).length() < 0.06 && (back.sun - l.sun).length() < 0.04, "{back:?}");
        assert!((back.sunlit - 0.5).abs() < 0.01 && (back.lamps - 3.0).abs() < 0.02 && (back.from - l.from).length() < 0.02);
        assert_eq!(LocalLight { lamps: 0.0, ..l }.as_baked(1.0)[7], 0);
    }

    #[test]
    fn light_is_taken_from_the_floor_one_stands_on() {
        let mut f = LightField::default();
        let lit = |v: f32| LocalLight { sky: Vec3::splat(v), sunlit: v, ..LocalLight::OPEN };
        let square = |f: &mut LightField, x: f32, y: f32, l: LocalLight| {
            let p = |dx: f32, dz: f32| Vec3::new(x + dx, y, dz);
            f.floor([p(0.0, 0.0), p(0.0, 40.0), p(40.0, 0.0)], [l; 3]);
            f.floor([p(40.0, 40.0), p(40.0, 0.0), p(0.0, 40.0)], [l; 3]);
        };
        square(&mut f, 0.0, 0.0, lit(0.1));
        square(&mut f, 40.0, 0.0, lit(1.0));
        square(&mut f, 0.0, 30.0, lit(0.7));
        assert!((f.at(Vec3::new(20.0, 0.1, 20.0)).sky.x - 0.1).abs() < 1e-3);
        assert!((f.at(Vec3::new(60.0, 0.1, 20.0)).sky.x - 1.0).abs() < 1e-3);
        assert!((f.at(Vec3::new(20.0, 30.1, 20.0)).sky.x - 0.7).abs() < 1e-3, "upstairs");
        assert!((f.at(Vec3::new(20.0, 8.0, 20.0)).sky.x - 0.1).abs() < 1e-3, "flying over the ground");
        let edge = f.at(Vec3::new(40.0, 0.1, 20.0)).sky.x;
        assert!((0.3..0.8).contains(&edge), "between light and shade: {edge}");
        assert_eq!(LightField::default().at(Vec3::ZERO), LocalLight::OPEN);
        f.floor([Vec3::ZERO, Vec3::Y * 10.0, Vec3::X], [lit(50.0); 3]);
        assert!(f.at(Vec3::new(1.0, 0.1, 1.0)).sky.x < 0.2, "a wall is no floor");
    }
}

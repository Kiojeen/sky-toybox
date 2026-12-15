//! Grass blades and flowers. The level only says where they grow (see [`PlantPatch`]); single
//! plants are scattered here, cell by cell, for the ground near the camera. Every plant's place
//! comes from a hash of the triangle it stands on, so it is the same in every frame and run.

use glam::{IVec2, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

use sky_data::game::baked::TerrainVertex;
use sky_data::game::plants::{PlantKind, PlantPatch};

use super::cull::View;
use super::par;

/// Side of a cell, metres.
const CELL: f32 = 8.0;
/// Plants are drawn up to this far away, metres. The shader thins them out on the way there.
pub(super) const REACH: f32 = 64.0;
/// Cells kept on the GPU, about the number in reach twice over.
const KEPT_CELLS: usize = 700;
/// Ground steeper than this (cosine of the slope) stays bare.
const STEEPEST: f32 = 0.5;
/// How much of the ground's colour a blade takes on.
const GROUND_TINT: f32 = 0.35;
/// Plants on one cell, at most. Only a few small, very dense patches come near it.
const CELL_PLANTS: usize = 60_000;

/// `PlantIn` in `plants.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Plant {
    position: [f32; 3],
    /// Square roots of the linear colour, then the plant's rank: plants with a high rank go first
    /// when they are thinned out.
    color: [u8; 4],
    light0: [u8; 4],
    light1: [u8; 4],
    /// Length of a blade or width of a flower, metres; flowers are negative.
    size: f32,
    /// Spare keeps the stride a multiple of 16.
    grown: f32,
}

struct Cell {
    /// Triangles, as indices into [`Meadow::vertices`], with the material they are drawn in.
    triangles: Vec<([u32; 3], u8)>,
    patches: Vec<u32>,
    min: Vec3,
    max: Vec3,
}

/// The ground plants can grow on, in cells.
pub struct Meadow {
    patches: Vec<PlantPatch>,
    /// Linear colour of each terrain material plants grow on.
    ground: HashMap<u8, Vec3>,
    vertices: Vec<TerrainVertex>,
    cells: Vec<Cell>,
}

impl Meadow {
    /// `layers`: the terrain's materials, their colours and triangles. `None` when nothing grows here.
    pub fn new<'a>(
        patches: &[PlantPatch],
        vertices: &[TerrainVertex],
        layers: impl Iterator<Item = (u8, Vec3, &'a [u32])>,
    ) -> Option<Self> {
        let mut cells: HashMap<IVec2, Cell> = HashMap::new();
        let mut ground = HashMap::new();
        for (material, color, indices) in layers.filter(|l| patches.iter().any(|p| p.material == l.0)) {
            ground.insert(material, color);
            for t in indices.as_chunks::<3>().0 {
                let Some(p) = corners(vertices, t) else { continue };
                let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                let at = ((lo + hi) * (0.5 / CELL)).floor();
                let cell = cells.entry(IVec2::new(at.x as i32, at.z as i32)).or_insert_with(|| Cell {
                    triangles: Vec::new(),
                    patches: Vec::new(),
                    min: Vec3::MAX,
                    max: Vec3::MIN,
                });
                cell.triangles.push((*t, material));
                cell.min = cell.min.min(lo);
                cell.max = cell.max.max(hi);
            }
        }
        for (i, patch) in patches.iter().enumerate() {
            let (lo, hi) = patch.bounds();
            for c in cells.values_mut() {
                if c.min.cmple(hi).all() && c.max.cmpge(lo).all() && c.triangles.iter().any(|t| t.1 == patch.material) {
                    c.patches.push(i as u32);
                }
            }
        }
        let mut cells: Vec<(IVec2, Cell)> = cells.into_iter().filter(|(_, c)| !c.patches.is_empty()).collect();
        if cells.is_empty() {
            return None;
        }
        cells.sort_unstable_by_key(|(at, _)| (at.x, at.y));
        let mut cells: Vec<Cell> = cells.into_iter().map(|(_, c)| c).collect();
        // Keep only the vertices still in use.
        let mut place = vec![u32::MAX; vertices.len()];
        let mut kept = Vec::new();
        for i in cells.iter_mut().flat_map(|c| &mut c.triangles).flat_map(|t| &mut t.0) {
            let slot = &mut place[*i as usize];
            if *slot == u32::MAX {
                *slot = kept.len() as u32;
                kept.push(vertices[*i as usize]);
            }
            *i = *slot;
        }
        Some(Self { patches: patches.to_vec(), ground, vertices: kept, cells })
    }

    /// The plants of one cell, lowest rank first.
    fn grow(&self, cell: &Cell) -> Vec<Plant> {
        let mut out = Vec::new();
        for &(t, material) in &cell.triangles {
            let Some(p) = corners(&self.vertices, &t) else { continue };
            let v = t.map(|i| &self.vertices[i as usize]);
            let cross = (p[1] - p[0]).cross(p[2] - p[0]);
            let area = cross.length() * 0.5;
            if area < 1e-6 || cross.y.abs() < STEEPEST * area * 2.0 {
                continue;
            }
            let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
            let ground = self.ground.get(&material).copied().unwrap_or(Vec3::ONE);
            let weight = v.map(|v| weight_of(v, material));
            for &i in &cell.patches {
                let patch = &self.patches[i as usize];
                let (from, to) = patch.bounds();
                if patch.material != material || !(lo.cmple(to).all() && hi.cmpge(from).all()) {
                    continue;
                }
                let mut rng = Hash::new(p[0] + p[1] * 3.0 + p[2] * 7.0, i);
                let wanted = area * patch.density;
                let count = wanted as usize + usize::from(rng.next() < wanted.fract());
                for _ in 0..count {
                    let (mut a, mut b) = (rng.next(), rng.next());
                    if a + b > 1.0 {
                        (a, b) = (1.0 - a, 1.0 - b);
                    }
                    let c = 1.0 - a - b;
                    let at = p[0] * a + p[1] * b + p[2] * c;
                    let (chance, mix, size, height, rank) = (rng.next(), rng.next(), rng.next(), rng.next(), rng.next());
                    // Where the ground fades into another material, and by the patch's own noise.
                    let cover = weight[0] * a + weight[1] * b + weight[2] * c;
                    let uneven = 1.0 + patch.noisiness * (noise(at * 0.6) * 2.0 - 1.0);
                    if chance > cover.mul_add(1.6, -0.3).min(1.0) * uneven.clamp(0.0, 1.0) || !patch.contains(at) {
                        continue;
                    }
                    let blend = |f: fn(&TerrainVertex) -> [u8; 4]| {
                        let q = v.map(f);
                        std::array::from_fn(|i| (q[0][i] as f32 * a + q[1][i] as f32 * b + q[2][i] as f32 * c).round() as u8)
                    };
                    let mut color = patch.color.0.lerp(patch.color.1, mix);
                    if patch.kind == PlantKind::Blade {
                        // Some of the ground's colour lets the lawn and its blades run together.
                        color = color.lerp(ground, GROUND_TINT);
                    }
                    let color = color.min(Vec3::ONE).map(f32::sqrt) * 255.0;
                    let between = |(lo, hi): (f32, f32), t: f32| lo + (hi - lo) * t;
                    let (size, lift) = match patch.kind {
                        // Blades have one length everywhere, a little shorter for some.
                        PlantKind::Blade => (0.08 + 0.02 * size, 0.0),
                        PlantKind::Flower => (-between(patch.size, size).max(0.01), between(patch.height, height)),
                    };
                    out.push(Plant {
                        position: (at + Vec3::Y * lift * patch.grown).to_array(),
                        color: [color.x as u8, color.y as u8, color.z as u8, (rank * 255.0) as u8],
                        light0: blend(|v| v.light0),
                        light1: blend(|v| v.light1),
                        size,
                        grown: patch.grown,
                    });
                }
            }
        }
        out.sort_by_key(|p| p.color[3]);
        out.truncate(CELL_PLANTS);
        out
    }
}

fn corners(vertices: &[TerrainVertex], t: &[u32; 3]) -> Option<[Vec3; 3]> {
    let at = |i: u32| vertices.get(i as usize).map(|v| Vec3::from(v.position)).filter(|p| p.is_finite());
    Some([at(t[0])?, at(t[1])?, at(t[2])?])
}

/// How much of `material` shows at a vertex, 0 to 1. Vertices without weights have one material.
fn weight_of(v: &TerrainVertex, material: u8) -> f32 {
    if v.material_weights == [0; 4] {
        return 1.0;
    }
    let sum: u32 = v.material_ids.iter().zip(v.material_weights).filter(|(id, _)| **id == material).map(|(_, w)| w as u32).sum();
    sum as f32 / 255.0
}

/// Numbers from 0 to 1 that depend on a place only (SplitMix64).
struct Hash(u64);

impl Hash {
    fn new(p: Vec3, salt: u32) -> Self {
        let mix = |h: u64, v: u32| (h ^ v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
        Self([p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), salt].into_iter().fold(0x51_7C_C1_B7, mix))
    }

    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Smooth noise over the ground, 0 to 1, with bumps one unit apart.
fn noise(p: Vec3) -> f32 {
    let (x, z) = (p.x.floor(), p.z.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fz) = (s(p.x - x), s(p.z - z));
    let at = |dx: f32, dz: f32| Hash::new(Vec3::new(x + dx, 0.0, z + dz), 7).next();
    let near = at(0.0, 0.0) * (1.0 - fx) + at(1.0, 0.0) * fx;
    let far = at(0.0, 1.0) * (1.0 - fx) + at(1.0, 1.0) * fx;
    near * (1.0 - fz) + far * fz
}

/// The share of plants still drawn at a distance. Matches `keep` in `plants.wgsl`.
fn keep(distance: f32) -> f32 {
    let t = ((distance - 12.0) / (REACH - 12.0)).clamp(0.0, 1.0);
    (1.0 - t).powi(2)
}

struct GrownCell {
    buffer: wgpu::Buffer,
    ranks: Vec<u8>,
    used: u64,
}

/// The cells grown so far, on the GPU.
pub(super) struct GpuMeadow {
    meadow: Arc<Meadow>,
    /// `None`: nothing grows there after all.
    grown: HashMap<usize, Option<GrownCell>>,
    frame: u64,
    visible: Vec<(usize, u32)>,
}

impl GpuMeadow {
    pub fn new(meadow: Arc<Meadow>) -> Self {
        Self { meadow, grown: HashMap::new(), frame: 0, visible: Vec::new() }
    }

    /// Works out what to draw for a view, growing the cells that came into reach.
    pub fn prepare(&mut self, device: &wgpu::Device, eye: Vec3, view: &View) {
        self.frame += 1;
        let near: Vec<(usize, f32)> = self
            .meadow
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| (i, eye.clamp(c.min, c.max).distance(eye)))
            .filter(|&(i, d)| d < REACH && view.intersects(self.meadow.cells[i].min - 0.3, self.meadow.cells[i].max + 0.3))
            .collect();
        let new: Vec<usize> = near.iter().map(|n| n.0).filter(|i| !self.grown.contains_key(i)).collect();
        let meadow = &self.meadow;
        let plants = par::map(new.len(), &Default::default(), &|| {}, |n| meadow.grow(&meadow.cells[new[n]])).unwrap_or_default();
        for (cell, plants) in new.into_iter().zip(plants) {
            use wgpu::util::DeviceExt;
            let grown = (!plants.is_empty()).then(|| GrownCell {
                buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("plants"),
                    contents: bytemuck::cast_slice(&plants),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                ranks: plants.iter().map(|p| p.color[3]).collect(),
                used: self.frame,
            });
            self.grown.insert(cell, grown);
        }
        self.visible.clear();
        for (i, distance) in near {
            let Some(Some(g)) = self.grown.get_mut(&i) else { continue };
            g.used = self.frame;
            let most = (keep(distance) * 255.0).ceil() as u8;
            let count = g.ranks.partition_point(|&r| r <= most) as u32;
            self.visible.push((i, count));
        }
        if self.grown.len() > KEPT_CELLS {
            let recent = self.frame.saturating_sub(30);
            self.grown.retain(|_, g| g.as_ref().is_some_and(|g| g.used >= recent));
        }
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for &(i, count) in &self.visible {
            if let Some(Some(g)) = self.grown.get(&i) {
                pass.set_vertex_buffer(0, g.buffer.slice(..));
                pass.draw(0..6, 0..count);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_data::game::plants::PatchShape;

    fn field() -> (Vec<TerrainVertex>, Vec<u32>) {
        let v = |x: f32, z: f32| TerrainVertex {
            position: [x, 1.0, z],
            normal: [0, 127, 0, 0],
            material_ids: [48, 0, 0, 0],
            material_weights: [255, 0, 0, 0],
            light0: [100, 100, 100, 255],
            light1: [0; 4],
            light2: [0; 4],
        };
        (vec![v(0.0, 0.0), v(4.0, 0.0), v(4.0, 4.0), v(0.0, 4.0)], vec![0, 1, 2, 0, 2, 3])
    }

    fn patch() -> PlantPatch {
        PlantPatch {
            shape: PatchShape::Cube,
            kind: PlantKind::Blade,
            material: 48,
            center: Vec3::new(1.0, 1.0, 2.0),
            half: Vec3::new(1.0, 1.0, 2.0),
            rotation: glam::Quat::IDENTITY,
            density: 50.0,
            noisiness: 0.0,
            size: (0.1, 0.1),
            height: (0.0, 0.0),
            color: (Vec3::splat(0.25), Vec3::splat(0.25)),
            grown: 1.0,
        }
    }

    #[test]
    fn plants_stand_on_the_ground_inside_their_patch() {
        let (v, i) = field();
        let m = Meadow::new(&[patch()], &v, [(48, Vec3::splat(0.25), &i[..])].into_iter()).unwrap();
        let plants: Vec<Plant> = m.cells.iter().flat_map(|c| m.grow(c)).collect();
        // 2 m by 4 m at 50 a square metre.
        assert!((330..470).contains(&plants.len()), "{}", plants.len());
        assert!(plants.iter().all(|p| p.position[0] <= 2.0 && p.position[1] == 1.0 && p.color[0] == 127 && p.light0[0] == 100));
        assert!(plants.is_sorted_by_key(|p| p.color[3]));
        let again: Vec<Plant> = m.cells.iter().flat_map(|c| m.grow(c)).collect();
        assert_eq!(plants, again);
    }

    #[test]
    fn nothing_grows_on_other_ground() {
        let (v, i) = field();
        assert!(Meadow::new(&[patch()], &v, [(32, Vec3::splat(0.25), &i[..])].into_iter()).is_none());
        assert!(Meadow::new(&[], &v, [(48, Vec3::splat(0.25), &i[..])].into_iter()).is_none());
    }
}

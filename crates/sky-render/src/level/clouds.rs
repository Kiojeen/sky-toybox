//! Volumetric clouds, built the way Sky.exe's `CloudFluffy*` shaders consume them: a signed
//! distance field around the level's cloud surfaces (the cloud chunks of `BstBaked.meshes`)
//! plus the baked cloud lighting, which `clouds.wgsl` sphere-traces with undulation and
//! wind-blown noise erosion.
//!
//! The game streams its distance field as sparse 16 m bricks; here the same field is a dense
//! grid over the clouds' bounds, sized to a voxel budget. That is the slowest part of loading a
//! level, so every step works on slabs of the grid in parallel.

use anyhow::Result;
use glam::{UVec3, Vec3};
use sky_data::game::Progress;
use sky_data::game::baked::TerrainVertex;

use super::par;

/// Voxel budget of the distance field.
const MAX_VOXELS: f32 = 16.0e6;
/// Smallest voxel edge, metres.
const MIN_VOXEL: f32 = 1.0;
/// Distances are stored up to this many voxels from the surface.
const BAND_VOXELS: f32 = 6.0;
/// Neighbours that can still matter along one axis: six voxels away is already the whole band.
const REACH: usize = BAND_VOXELS as usize - 1;
/// The lighting grid is this many times coarser than the distance field.
const LIGHT_STEP: u32 = 4;
/// Longest edge of the grid (WebGPU's limit for 3D textures is 2048).
const MAX_EDGE: f32 = 2040.0;
/// Layers of the grid one worker takes at a time.
const SLAB: usize = 4;
/// How often [`build`] calls its `step`.
pub const BUILD_STEPS: usize = 3;

pub struct CloudVolume {
    /// World position of voxel (0, 0, 0)'s centre.
    pub origin: Vec3,
    pub voxel: f32,
    pub dims: UVec3,
    /// Signed distance in metres (negative inside), as f16 bits, x fastest.
    pub sdf: Vec<u16>,
    pub light_dims: UVec3,
    /// `a_light0` / `a_light1` of the nearest cloud vertices (same encoding as terrain), on a
    /// grid `LIGHT_STEP` times coarser than `sdf`.
    pub light0: Vec<[u8; 4]>,
    pub light1: Vec<[u8; 4]>,
    /// The game's erosion noise (`Tex3D/CloudNoise.vol`, `u_cloudNoise3D`): edge length and R8
    /// texels, x fastest.
    pub noise: Option<(u32, Vec<u8>)>,
}

impl CloudVolume {
    pub fn light_voxel(&self) -> f32 {
        self.voxel * LIGHT_STEP as f32
    }
}

/// Where the voxels are.
struct Grid {
    origin: Vec3,
    voxel: f32,
    dims: UVec3,
}

impl Grid {
    fn around(lo: Vec3, hi: Vec3) -> Self {
        let size = (hi - lo).max(Vec3::splat(1.0));
        let first = (size.element_product() / MAX_VOXELS).cbrt().max(MIN_VOXEL);
        // Leave room for the band and for undulation around the surfaces.
        let pad = first * BAND_VOXELS + 4.0;
        let padded = size + Vec3::splat(2.0 * pad);
        let voxel = (padded.element_product() / MAX_VOXELS).cbrt().max(MIN_VOXEL).max(padded.max_element() / MAX_EDGE);
        Self { origin: lo - Vec3::splat(pad), voxel, dims: (padded / voxel).ceil().as_uvec3() + UVec3::ONE }
    }

    fn to_grid(&self, p: Vec3) -> Vec3 {
        (p - self.origin) / self.voxel
    }
}

/// Builds the cloud volume from the cloud triangles, or `None` when there are none. Calls `step`
/// as it gets on; ends with an error when `progress` is cancelled.
pub fn build(
    vertices: &[TerrainVertex],
    indices: &[u32],
    progress: &Progress,
    step: &(dyn Fn() + Sync),
) -> Result<Option<CloudVolume>> {
    let tris: Vec<[Vec3; 3]> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|t| {
            let p = |i: u32| vertices.get(i as usize).map(|v| Vec3::from(v.position)).filter(|p| p.is_finite());
            Some([p(t[0])?, p(t[1])?, p(t[2])?])
        })
        .collect();
    if tris.is_empty() {
        return Ok(None);
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in tris.iter().flatten() {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    let grid = Grid::around(lo, hi);
    let (sdf, light) = std::thread::scope(|s| {
        let light = s.spawn(|| build_light(&grid, vertices, indices));
        let sdf = build_distances(&grid, &tris, progress, step);
        let light = light.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
        (sdf, light)
    });
    step();
    let Grid { origin, voxel, dims } = grid;
    Ok(Some(CloudVolume {
        origin,
        voxel,
        dims,
        sdf: sdf?,
        light_dims: light.dims,
        light0: light.light0,
        light1: light.light1,
        noise: None,
    }))
}

/// The signed distance field, clamped to the band, as half floats.
fn build_distances(grid: &Grid, tris: &[[Vec3; 3]], progress: &Progress, step: &(dyn Fn() + Sync)) -> Result<Vec<u16>> {
    let (nx, ny, nz) = (grid.dims.x as usize, grid.dims.y as usize, grid.dims.z as usize);
    let layer = nx * ny;
    let bins = bin_by_slab(grid, tris);

    // 1. Exact squared distances next to the surface, then spread along x and y: the minimum of
    //    (distance between voxels)^2 + d(neighbour)^2, the distance transform of the sampled
    //    field, limited to the band.
    let step2 = grid.voxel * grid.voxel;
    let mut near = vec![f32::INFINITY; layer * nz];
    par::slabs(&mut near, layer * SLAB, |slab, d2| {
        if progress.is_cancelled() || bins[slab].is_empty() {
            return;
        }
        let z0 = slab * SLAB;
        for &t in &bins[slab] {
            surface_distances(grid, &tris[t as usize], z0, d2);
        }
        let mut line = vec![0.0f32; layer];
        for plane in d2.chunks_mut(layer) {
            for row in plane.chunks_mut(nx) {
                let line = &mut line[..nx];
                line.copy_from_slice(row);
                for k in 1..=REACH.min(nx - 1) {
                    let add = step2 * (k * k) as f32;
                    min_plus(&mut row[..nx - k], &line[k..], add);
                    min_plus(&mut row[k..], &line[..nx - k], add);
                }
            }
            line.copy_from_slice(plane);
            for k in 1..=REACH.min(ny - 1) {
                let add = step2 * (k * k) as f32;
                min_plus(&mut plane[..layer - k * nx], &line[k * nx..], add);
                min_plus(&mut plane[k * nx..], &line[..layer - k * nx], add);
            }
        }
    });
    progress.check_cancelled()?;
    step();

    // 2. Spread along z, and give each voxel its sign: inside or outside by the crossings along
    //    +Y through its column.
    let band = BAND_VOXELS * grid.voxel;
    let mut sdf = vec![0u16; layer * nz];
    let outside = f32_to_f16(band);
    par::slabs(&mut sdf, layer * SLAB, |slab, out| {
        if progress.is_cancelled() {
            return;
        }
        let mut d2 = vec![0.0f32; layer];
        let mut inside = vec![false; layer];
        for (i, out) in out.chunks_mut(layer).enumerate() {
            let z = slab * SLAB + i;
            d2.copy_from_slice(&near[z * layer..][..layer]);
            for k in 1..=REACH {
                let add = step2 * (k * k) as f32;
                if z >= k {
                    min_plus(&mut d2, &near[(z - k) * layer..][..layer], add);
                }
                if z + k < nz {
                    min_plus(&mut d2, &near[(z + k) * layer..][..layer], add);
                }
            }
            let any_inside = mark_inside(grid, tris, &bins[slab], z, &mut inside);
            for ((out, &q), &inside) in out.iter_mut().zip(&d2).zip(&inside) {
                *out = if q == f32::INFINITY && !(any_inside && inside) {
                    outside
                } else {
                    let d = q.sqrt().min(band);
                    f32_to_f16(if inside { -d } else { d })
                };
            }
        }
    });
    progress.check_cancelled()?;
    step();
    Ok(sdf)
}

/// `a[i] = min(a[i], b[i] + add)`.
fn min_plus(a: &mut [f32], b: &[f32], add: f32) {
    for (a, b) in a.iter_mut().zip(b) {
        let v = *b + add;
        *a = if v < *a { v } else { *a };
    }
}

/// For each slab of [`SLAB`] layers, the triangles that can touch its voxels.
fn bin_by_slab(grid: &Grid, tris: &[[Vec3; 3]]) -> Vec<Vec<u32>> {
    let nz = grid.dims.z as usize;
    let mut bins = vec![Vec::new(); nz.div_ceil(SLAB)];
    for (i, t) in tris.iter().enumerate() {
        let lo = grid.to_grid(t[0].min(t[1]).min(t[2])).z.floor() - 1.0;
        let hi = grid.to_grid(t[0].max(t[1]).max(t[2])).z.ceil() + 1.0;
        let (a, b) = (lo.max(0.0) as usize, (hi as usize).min(nz - 1));
        for bin in &mut bins[a / SLAB..=b / SLAB] {
            bin.push(i as u32);
        }
    }
    bins
}

/// Lowers `d2` (the layers from `z0` on) to the squared distance to `t` around the triangle.
fn surface_distances(grid: &Grid, t: &[Vec3; 3], z0: usize, d2: &mut [f32]) {
    let (nx, layer) = (grid.dims.x as usize, (grid.dims.x * grid.dims.y) as usize);
    let z1 = z0 + d2.len() / layer - 1;
    let a = grid.to_grid(t[0].min(t[1]).min(t[2])).floor() - Vec3::ONE;
    let b = grid.to_grid(t[0].max(t[1]).max(t[2])).ceil() + Vec3::ONE;
    let a = a.max(Vec3::ZERO).as_uvec3();
    let b = b.min((grid.dims - UVec3::ONE).as_vec3()).as_uvec3();
    for z in (a.z as usize).max(z0)..=(b.z as usize).min(z1) {
        for y in a.y as usize..=b.y as usize {
            let row = &mut d2[(z - z0) * layer + y * nx..][..nx];
            for (x, d) in row.iter_mut().enumerate().take(b.x as usize + 1).skip(a.x as usize) {
                let p = grid.origin + Vec3::new(x as f32, y as f32, z as f32) * grid.voxel;
                let q = point_triangle_distance2(p, t);
                if q < *d {
                    *d = q;
                }
            }
        }
    }
}

/// Marks the voxels of layer `z` that lie inside the cloud surfaces. Returns whether any do.
fn mark_inside(grid: &Grid, tris: &[[Vec3; 3]], bin: &[u32], z: usize, inside: &mut [bool]) -> bool {
    inside.fill(false);
    let (nx, ny) = (grid.dims.x as usize, grid.dims.y as usize);
    // A tiny offset keeps column centres off shared triangle edges.
    let jitter = Vec3::new(0.000_137, 0.0, 0.000_291) * grid.voxel;
    let mut hits: Vec<(u32, f32)> = Vec::new();
    for &t in bin {
        let t = &tris[t as usize];
        let g = [grid.to_grid(t[0] + jitter), grid.to_grid(t[1] + jitter), grid.to_grid(t[2] + jitter)];
        let (lo, hi) = (g[0].min(g[1]).min(g[2]), g[0].max(g[1]).max(g[2]));
        if (z as f32) < lo.z || z as f32 > hi.z || hi.x < 0.0 {
            continue;
        }
        for x in lo.x.ceil().max(0.0) as usize..=(hi.x.floor() as usize).min(nx - 1) {
            if let Some(y) = column_hit(&g, x as f32, z as f32) {
                hits.push((x as u32, y));
            }
        }
    }
    hits.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut any = false;
    for column in hits.chunk_by(|a, b| a.0 == b.0) {
        for pair in column.as_chunks::<2>().0 {
            let y0 = pair[0].1.ceil().max(0.0) as isize;
            let y1 = (pair[1].1.floor() as isize).min(ny as isize - 1);
            for y in y0..=y1 {
                inside[pair[0].0 as usize + nx * y as usize] = true;
                any = true;
            }
        }
    }
    any
}

struct Light {
    dims: UVec3,
    light0: Vec<[u8; 4]>,
    light1: Vec<[u8; 4]>,
}

/// Baked lighting: the average of the cloud vertices per coarse cell, grown into empty cells so
/// lookups near the surface always land.
fn build_light(grid: &Grid, vertices: &[TerrainVertex], indices: &[u32]) -> Light {
    let dims = (grid.dims + UVec3::splat(LIGHT_STEP - 1)) / LIGHT_STEP;
    let (lx, ly, lz) = (dims.x as usize, dims.y as usize, dims.z as usize);
    let cell = grid.voxel * LIGHT_STEP as f32;
    let mut acc = vec![[0.0f32; 9]; lx * ly * lz];
    let mut used = vec![false; vertices.len()];
    for &i in indices {
        if let Some(u) = used.get_mut(i as usize) {
            *u = true;
        }
    }
    for (v, _) in vertices.iter().zip(&used).filter(|(_, u)| **u) {
        let c = ((Vec3::from(v.position) - grid.origin) / cell).round().as_ivec3();
        if c.min_element() < 0 || c.x as usize >= lx || c.y as usize >= ly || c.z as usize >= lz {
            continue;
        }
        let a = &mut acc[c.x as usize + lx * (c.y as usize + ly * c.z as usize)];
        for k in 0..4 {
            a[k] += v.light0[k] as f32;
            a[4 + k] += v.light1[k] as f32;
        }
        a[8] += 1.0;
    }
    for _ in 0..(BAND_VOXELS as usize / LIGHT_STEP as usize + 3) {
        let prev = acc.clone();
        par::slabs(&mut acc, lx * ly, |z, plane| {
            for y in 0..ly {
                for x in 0..lx {
                    let i = x + lx * (y + ly * z);
                    if prev[i][8] > 0.0 {
                        continue;
                    }
                    let mut sum = [0.0f32; 9];
                    let mut add = |n: &[f32; 9]| {
                        if n[8] > 0.0 {
                            for k in 0..8 {
                                sum[k] += n[k] / n[8];
                            }
                            sum[8] += 1.0;
                        }
                    };
                    let (row, layer) = (lx, lx * ly);
                    if x > 0 {
                        add(&prev[i - 1]);
                    }
                    if x + 1 < lx {
                        add(&prev[i + 1]);
                    }
                    if y > 0 {
                        add(&prev[i - row]);
                    }
                    if y + 1 < ly {
                        add(&prev[i + row]);
                    }
                    if z > 0 {
                        add(&prev[i - layer]);
                    }
                    if z + 1 < lz {
                        add(&prev[i + layer]);
                    }
                    if sum[8] > 0.0 {
                        plane[x + lx * y] = sum;
                    }
                }
            }
        });
    }
    let pack = |a: &[f32; 9], k: usize| -> [u8; 4] {
        if a[8] <= 0.0 {
            // Unlit cells: sky light, full sun.
            return if k == 0 { [255, 255, 255, 255] } else { [128, 255, 128, 0] };
        }
        std::array::from_fn(|j| (a[k * 4 + j] / a[8]).round().clamp(0.0, 255.0) as u8)
    };
    Light { dims, light0: acc.iter().map(|a| pack(a, 0)).collect(), light1: acc.iter().map(|a| pack(a, 1)).collect() }
}

/// Reads a `VOLU` 3D texture (`data/assets/*/Data/Tex3D/*.vol`): a 4096-byte header with the
/// cube's edge length at byte 268, then R8 texels.
pub fn read_volume(bytes: &[u8]) -> Option<(u32, Vec<u8>)> {
    const HEADER: usize = 4096;
    if bytes.len() < HEADER || &bytes[..4] != b"VOLU" {
        return None;
    }
    let n = u32::from_le_bytes(bytes[268..272].try_into().ok()?);
    let len = (n as usize).checked_pow(3)?;
    if n == 0 || n > 512 || bytes.len() < HEADER + len {
        return None;
    }
    Some((n, bytes[HEADER..HEADER + len].to_vec()))
}

/// The game's cloud erosion noise, if the install has it.
pub fn load_noise(assets: &std::path::Path) -> Option<(u32, Vec<u8>)> {
    let bytes = std::fs::read(assets.join("initial/Data/Tex3D/CloudNoise.vol")).ok()?;
    read_volume(&bytes)
}

/// Height (grid units) where the vertical line through (x, z) crosses the triangle, if it does.
fn column_hit(g: &[Vec3; 3], x: f32, z: f32) -> Option<f32> {
    let (a, b, c) = (g[0], g[1], g[2]);
    let d = (b.x - a.x) * (c.z - a.z) - (c.x - a.x) * (b.z - a.z);
    if d.abs() < 1e-12 {
        return None;
    }
    let u = ((b.x - x) * (c.z - z) - (c.x - x) * (b.z - z)) / d;
    let v = ((c.x - x) * (a.z - z) - (a.x - x) * (c.z - z)) / d;
    let w = 1.0 - u - v;
    (u >= 0.0 && v >= 0.0 && w >= 0.0).then_some(u * a.y + v * b.y + w * c.y)
}

/// Ericson, Real-Time Collision Detection, 5.1.5.
fn point_triangle_distance2(p: Vec3, t: &[Vec3; 3]) -> f32 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return ap.length_squared();
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return bp.length_squared();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (p - (a + ab * v)).length_squared();
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return cp.length_squared();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (p - (a + ac * w)).length_squared();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (p - (b + (c - b) * w)).length_squared();
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (p - (a + ab * v + ac * w)).length_squared()
}

/// IEEE half from f32 (round to nearest, no NaN handling needed here).
pub fn f32_to_f16(v: f32) -> u16 {
    let x = v.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let exp = ((x >> 23) & 0xff) as i32 - 127 + 15;
    let mant = x & 0x7f_ffff;
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - exp);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    if exp >= 31 {
        return sign | 0x7c00;
    }
    let h = sign as u32 | ((exp as u32) << 10) | (mant >> 13);
    // Round half up on the dropped bits.
    (h + ((mant >> 12) & 1)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f16_to_f32(h: u16) -> f32 {
        half::f16::from_bits(h).to_f32()
    }

    #[test]
    fn half_round_trip() {
        for v in [0.0f32, 1.0, -2.5, 0.125, 7.75, -30.0] {
            assert!((f16_to_f32(f32_to_f16(v)) - v).abs() < 1e-3, "{v}");
        }
    }

    /// A closed box of 12 triangles from `-s` to `s`.
    fn cube(s: Vec3) -> (Vec<TerrainVertex>, Vec<u32>) {
        let sign = |i: u32, bit: u32| if i & bit == 0 { -1.0 } else { 1.0 };
        let corner = |i: u32| TerrainVertex {
            position: (s * Vec3::new(sign(i, 1), sign(i, 2), sign(i, 4))).to_array(),
            ..Default::default()
        };
        let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        ((0..8).map(corner).collect(), faces.iter().flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]]).collect())
    }

    fn at(v: &CloudVolume, p: Vec3) -> f32 {
        let g = ((p - v.origin) / v.voxel).round().as_uvec3();
        f16_to_f32(v.sdf[(g.x + v.dims.x * (g.y + v.dims.y * g.z)) as usize])
    }

    #[test]
    fn a_box_is_signed() {
        let (vertices, indices) = cube(Vec3::splat(10.0));
        let v = build(&vertices, &indices, &Progress::default(), &|| {}).expect("not cancelled").expect("volume");
        assert!(at(&v, Vec3::ZERO) < -5.0, "centre {}", at(&v, Vec3::ZERO));
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            for (off, want) in [(3.0, 3.0), (-2.0, -2.0), (5.0, 5.0), (9.0, 6.0)] {
                let got = at(&v, axis * (10.0 + off));
                assert!((got - want).abs() < v.voxel, "{axis} {off}: {got}");
            }
        }
    }

    #[test]
    fn a_very_long_bank_stays_within_the_texture_limit() {
        let (vertices, indices) = cube(Vec3::new(4000.0, 3.0, 3.0));
        let v = build(&vertices, &indices, &Progress::default(), &|| {}).expect("not cancelled").expect("volume");
        assert!(v.dims.max_element() <= 2048, "{}", v.dims);
        assert_eq!(v.sdf.len(), v.dims.element_product() as usize);
    }

    #[test]
    fn nothing_to_build_and_cancel() {
        assert!(build(&[], &[], &Progress::default(), &|| {}).expect("ok").is_none());
        let p = Progress::default();
        p.request_cancel();
        let (vertices, indices) = cube(Vec3::splat(10.0));
        assert!(build(&vertices, &indices, &p, &|| {}).is_err());
    }

    #[test]
    fn short_volumes_are_refused() {
        assert!(read_volume(b"VOLU").is_none());
        let mut b = vec![0u8; 4096 + 8];
        b[..4].copy_from_slice(b"VOLU");
        b[268] = 2;
        assert_eq!(read_volume(&b).map(|v| v.0), Some(2));
        b[268] = 3;
        assert!(read_volume(&b).is_none());
    }
}

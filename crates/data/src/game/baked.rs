//! `BstBaked.meshes` (`LVL0`): the level's baked terrain, cloud geometry and the
//! per-object baked lighting that the game computes offline.
//!
//! Layout (little endian):
//! * header: `LVL0`, version, chunk count, then `{tag, offset, length}` table.
//!   Bytes `0x70..0x88` hold the level bounds.
//! * `GEO0`: meshopt-compressed 36-byte terrain vertices, 8-bit chunk-local
//!   indices, chunk table (56 bytes each), sub-chunk material table (8 bytes each).
//! * `LOD0`: one LZ4 block. Per placed object (keyed by its `bstGuid`) it stores
//!   12 bytes of baked light per mesh vertex, matching the shader inputs
//!   `a_light0`, `a_light1`, `a_light2`.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::Path;

use super::meshopt;

const MAGIC: &[u8; 4] = b"LVL0";
pub const TERRAIN_VERTEX_SIZE: usize = 36;
const CHUNK_RECORD: usize = 56;
const SUBCHUNK_RECORD: usize = 8;

/// One terrain/cloud vertex as stored in `GEO0` (verified against the data and
/// the `RockFaceSh` / `SandSh` / `GrassSh` vertex shaders).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TerrainVertex {
    pub position: [f32; 3],
    /// `a_normal`: snorm8 xyz.
    pub normal: [u8; 4],
    /// Up to four terrain material ids blended at this vertex.
    pub material_ids: [u8; 4],
    /// Blend weight (unorm8) for each entry of `material_ids`; they sum to 255.
    pub material_weights: [u8; 4],
    /// `a_light0`: irradiance, stored as `rgb^2 / a`.
    pub light0: [u8; 4],
    /// `a_light1`: x = sun/sky mix, y = sqrt(sun visibility), z/w = point-light exponent/mantissa.
    pub light1: [u8; 4],
    /// `a_light2`: xyz = dominant light direction (unorm -> [-1, 1]), w = translucency.
    pub light2: [u8; 4],
}

#[derive(Clone, Debug)]
pub struct MaterialRange {
    /// Terrain material id (matches `LevelMaterial.material`).
    pub material: u8,
    pub indices: Vec<u32>,
}

pub struct BakedTerrain {
    pub vertices: Vec<TerrainVertex>,
    /// Terrain triangles grouped by material.
    pub terrain: Vec<MaterialRange>,
    /// Cloud triangles (same vertex buffer).
    pub clouds: Vec<u32>,
}

impl BakedTerrain {
    /// The triangles `indices` (into [`BakedTerrain::vertices`]) as a stand-alone
    /// [`Mesh`](super::mesh::Mesh) with only the vertices they use: world-space
    /// positions and normals, `uv[0]` = world XZ x `uv_scale` (a top-down
    /// projection for renderers without triplanar mapping), no skinning. Lets an
    /// app draw and collide with terrain through its ordinary mesh path.
    pub fn extract_mesh(&self, indices: &[u32], uv_scale: f32) -> super::mesh::Mesh {
        extract_mesh(&self.vertices, indices, uv_scale)
    }
}

/// [`BakedTerrain::extract_mesh`] over any terrain vertex list.
pub fn extract_mesh(vertices: &[TerrainVertex], indices: &[u32], uv_scale: f32) -> super::mesh::Mesh {
    use glam::{Vec2, Vec3};
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut used: Vec<&TerrainVertex> = Vec::new();
    let mut out_indices = Vec::with_capacity(indices.len());
    for tri in indices.as_chunks::<3>().0 {
        if tri.iter().any(|&i| i as usize >= vertices.len()) {
            continue;
        }
        for &i in tri {
            let next = used.len() as u32;
            let id = *remap.entry(i).or_insert_with(|| {
                used.push(&vertices[i as usize]);
                next
            });
            out_indices.push(id);
        }
    }
    let positions: Vec<Vec3> = used.iter().map(|v| Vec3::from(v.position)).collect();
    let normals = used
        .iter()
        .map(|v| {
            let n = Vec3::new(v.normal[0] as i8 as f32, v.normal[1] as i8 as f32, v.normal[2] as i8 as f32);
            n.try_normalize().unwrap_or(Vec3::Y)
        })
        .collect();
    let (lo, hi) = positions.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let (bbox_min, bbox_max) = if positions.is_empty() { (Vec3::ZERO, Vec3::ZERO) } else { (lo, hi) };
    let n = positions.len();
    let planar: Vec<Vec2> = positions.iter().map(|p| Vec2::new(p.x, p.z) * uv_scale).collect();
    super::mesh::Mesh {
        name: String::new(),
        bbox_min,
        bbox_max,
        normals,
        colors: vec![[255, 0, 128, 255]; n],
        uv: [planar, vec![Vec2::ZERO; n], vec![Vec2::ZERO; n], vec![Vec2::ZERO; n]],
        indices: out_indices,
        light_remap: Vec::new(),
        skinned: false,
        bone_indices: vec![[super::mesh::NO_BONE; 4]; n],
        bone_weights: vec![[1.0, 0.0, 0.0, 0.0]; n],
        bones: Vec::new(),
        markers: Vec::new(),
        skeleton_tail: Vec::new(),
        positions,
    }
}

/// Baked light for one placed object, one entry per mesh vertex of LOD 0.
#[derive(Clone, Debug)]
pub struct ObjectLight {
    /// `[light0, light1, light2]` per vertex. A single entry means "same for all vertices".
    pub per_vertex: Vec<[[u8; 4]; 3]>,
}

pub struct BakedLevel {
    pub terrain: Option<BakedTerrain>,
    pub object_lights: HashMap<u32, ObjectLight>,
}

fn u32_at(d: &[u8], off: usize) -> Result<u32> {
    let b = d.get(off..off + 4).context("baked data truncated")?;
    Ok(u32::from_le_bytes(b.try_into()?))
}

pub fn load(path: &Path) -> Result<BakedLevel> {
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&data).with_context(|| format!("parsing {}", path.display()))
}

/// The level's `BstBaked.meshes`, or `Ok(None)` when the level has none.
pub fn load_level(info: &super::install::LevelInfo) -> Result<Option<BakedLevel>> {
    let path = info.baked_path();
    if !path.is_file() {
        return Ok(None);
    }
    load(&path).map(Some)
}

pub fn parse(data: &[u8]) -> Result<BakedLevel> {
    if data.len() < 0x88 || &data[0..4] != MAGIC {
        bail!("not an LVL0 baked mesh file");
    }
    let chunk_count = u32_at(data, 8)? as usize;
    let mut toc: HashMap<[u8; 4], &[u8]> = HashMap::new();
    for i in 0..chunk_count.min(64) {
        let p = 12 + i * 12;
        let tag: [u8; 4] = data.get(p..p + 4).context("toc truncated")?.try_into()?;
        let off = u32_at(data, p + 4)? as usize;
        let len = u32_at(data, p + 8)? as usize;
        if let Some(slice) = data.get(off..off.saturating_add(len)) {
            toc.insert(tag, slice);
        }
    }
    let metr_lod_size = toc.get(b"METR").and_then(|m| u32_at(m, 60).ok()).map(|v| v as usize);
    // The two big chunks have nothing to do with each other.
    let (terrain, object_lights) = std::thread::scope(|s| {
        let lights = toc.get(b"LOD0").map(|lod| s.spawn(move || parse_lod(lod, metr_lod_size)));
        let terrain = toc.get(b"GEO0").map(|geo| parse_geo(geo)).transpose();
        let lights = lights.map(|l| l.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
        (terrain, lights)
    });
    let object_lights = object_lights.unwrap_or_else(|| Ok(HashMap::new())).unwrap_or_else(|e| {
        eprintln!("baked object lighting unreadable: {e:#}");
        HashMap::new()
    });
    let terrain = terrain?;
    Ok(BakedLevel {
        terrain,
        object_lights,
    })
}

fn parse_geo(geo: &[u8]) -> Result<BakedTerrain> {
    let index_count = u32_at(geo, 0)? as usize;
    let vertex_count = u32_at(geo, 4)? as usize;
    let terrain_chunks = u32_at(geo, 8)? as usize;
    let cloud_chunks = u32_at(geo, 12)? as usize;
    let subchunk_count = u32_at(geo, 16)? as usize;
    let mut pos = 20;

    let raw = if vertex_count > 0 {
        let size = u32_at(geo, pos)? as usize;
        pos += 4;
        let packed = geo.get(pos..pos + size).context("terrain vertices truncated")?;
        pos += size;
        meshopt::decode_vertex_buffer(vertex_count, TERRAIN_VERTEX_SIZE, packed)?
    } else {
        Vec::new()
    };
    let vertices: Vec<TerrainVertex> = raw
        .as_chunks::<TERRAIN_VERTEX_SIZE>()
        .0
        .iter()
        .map(|c| bytemuck::pod_read_unaligned(c))
        .collect();

    let local = geo.get(pos..pos + index_count).context("terrain indices truncated")?;
    pos += index_count;

    struct Chunk {
        idx_start: usize,
        vtx_start: usize,
        sub_start: usize,
        idx_count: usize,
        sub_count: usize,
    }
    let chunk_total = terrain_chunks.checked_add(cloud_chunks).context("chunk count overflows")?;
    // Counts come from the file; never reserve more than the table could hold.
    let mut chunks = Vec::with_capacity(chunk_total.min(geo.len() / CHUNK_RECORD));
    for _ in 0..chunk_total {
        let c = geo.get(pos..pos + CHUNK_RECORD).context("chunk table truncated")?;
        chunks.push(Chunk {
            idx_start: u32_at(c, 0)? as usize,
            vtx_start: u32_at(c, 4)? as usize,
            sub_start: u32_at(c, 8)? as usize,
            idx_count: u16::from_le_bytes([c[12], c[13]]) as usize,
            sub_count: c[15] as usize,
        });
        pos += CHUNK_RECORD;
    }
    struct Sub {
        material: u8,
        tri_start: usize,
        tri_end: usize,
    }
    let mut subs = Vec::with_capacity(subchunk_count.min(geo.len() / SUBCHUNK_RECORD));
    for _ in 0..subchunk_count {
        let s = geo.get(pos..pos + SUBCHUNK_RECORD).context("subchunk table truncated")?;
        subs.push(Sub {
            material: s[0],
            tri_start: s[3] as usize,
            tri_end: s[4] as usize,
        });
        pos += SUBCHUNK_RECORD;
    }

    let tri = |chunk: &Chunk, t: usize| -> Option<[u32; 3]> {
        let j = chunk.idx_start + t * 3;
        let l = local.get(j..j + 3)?;
        let v = [
            chunk.vtx_start + l[0] as usize,
            chunk.vtx_start + l[1] as usize,
            chunk.vtx_start + l[2] as usize,
        ];
        v.iter().all(|&i| i < vertices.len()).then(|| v.map(|i| i as u32))
    };

    let mut by_material: HashMap<u8, Vec<u32>> = HashMap::new();
    for chunk in chunks.iter().take(terrain_chunks) {
        let tris = chunk.idx_count / 3;
        if chunk.sub_count == 0 || chunk.sub_start >= subs.len() {
            let dst = by_material.entry(0).or_default();
            (0..tris).filter_map(|t| tri(chunk, t)).for_each(|t| dst.extend(t));
            continue;
        }
        let end = (chunk.sub_start + chunk.sub_count).min(subs.len());
        for sub in &subs[chunk.sub_start..end] {
            let dst = by_material.entry(sub.material).or_default();
            for t in sub.tri_start..=sub.tri_end.min(tris.saturating_sub(1)) {
                if let Some(t) = tri(chunk, t) {
                    dst.extend(t);
                }
            }
        }
    }
    let mut terrain: Vec<MaterialRange> = by_material
        .into_iter()
        .filter(|(_, i)| !i.is_empty())
        .map(|(material, indices)| MaterialRange { material, indices })
        .collect();
    terrain.sort_by_key(|r| r.material);

    let mut clouds = Vec::new();
    for chunk in chunks.iter().skip(terrain_chunks) {
        for t in 0..chunk.idx_count / 3 {
            if let Some(t) = tri(chunk, t) {
                clouds.extend(t);
            }
        }
    }

    Ok(BakedTerrain {
        vertices,
        terrain,
        clouds,
    })
}

fn decompress_lod(lod: &[u8], hint: Option<usize>) -> Result<Vec<u8>> {
    let mut sizes: Vec<usize> = hint.into_iter().collect();
    sizes.extend([4, 8, 16, 32].iter().map(|m| lod.len() * m));
    for size in sizes {
        if size > 512 << 20 {
            continue;
        }
        if let Ok(out) = lz4_flex::block::decompress(lod, size) {
            return Ok(out);
        }
    }
    bail!("LOD0 block did not decompress")
}

fn parse_lod(lod: &[u8], hint: Option<usize>) -> Result<HashMap<u32, ObjectLight>> {
    let b = decompress_lod(lod, hint)?;
    let count = u32_at(&b, 0)? as usize;
    let mut pos = 4;
    let mut out = HashMap::with_capacity(count.min(1 << 16));
    for _ in 0..count {
        let name_len = u32_at(&b, pos)? as usize;
        pos += 4;
        // Skip the mesh name; records are matched by object GUID.
        b.get(pos..pos + name_len).context("light record name truncated")?;
        pos += name_len;
        let guid = u32_at(&b, pos)?;
        let lods = u32_at(&b, pos + 4)? as usize;
        let uniform = *b.get(pos + 8).context("light record truncated")? == 1;
        pos += 9;
        let mut first: Option<ObjectLight> = None;
        for lod_index in 0..lods.min(16) {
            let vertex_count = u32_at(&b, pos)? as usize;
            let extra = u32_at(&b, pos + 4)? as usize;
            pos += 8;
            let entries = if uniform { 1 } else { vertex_count };
            let bytes = b.get(pos..pos + entries * 12).context("light data truncated")?;
            pos += entries * 12 + extra;
            if lod_index == 0 {
                let per_vertex = bytes
                    .as_chunks::<12>()
                    .0
                    .iter()
                    .map(|c| {
                        [
                            [c[0], c[1], c[2], c[3]],
                            [c[4], c[5], c[6], c[7]],
                            [c[8], c[9], c[10], c[11]],
                        ]
                    })
                    .collect();
                first = Some(ObjectLight { per_vertex });
            }
        }
        if let Some(light) = first {
            out.insert(guid, light);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An LVL0 header with one chunk of `tag` holding `body`.
    fn container(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 0x88];
        d[0..4].copy_from_slice(MAGIC);
        d[8..12].copy_from_slice(&1u32.to_le_bytes());
        d[12..16].copy_from_slice(tag);
        d[16..20].copy_from_slice(&(0x88u32).to_le_bytes());
        d[20..24].copy_from_slice(&(body.len() as u32).to_le_bytes());
        d.extend_from_slice(body);
        d
    }

    #[test]
    fn empty_container_has_no_terrain() {
        let b = parse(&container(b"NONE", &[])).expect("parse");
        assert!(b.terrain.is_none());
        assert!(b.object_lights.is_empty());
        assert!(parse(&[0u8; 16]).is_err());
    }

    #[test]
    fn extract_mesh_keeps_only_used_vertices() {
        let v = |x: f32, z: f32| TerrainVertex { position: [x, 1.0, z], normal: [0, 127, 0, 0], ..Default::default() };
        let t = BakedTerrain { vertices: vec![v(9.0, 9.0), v(0.0, 0.0), v(2.0, 0.0), v(0.0, 2.0)], terrain: vec![], clouds: vec![] };
        let m = t.extract_mesh(&[1, 2, 3, 1, 2, 99], 0.5);
        assert_eq!(m.positions.len(), 3);
        assert_eq!(m.indices, vec![0, 1, 2]);
        assert_eq!(m.uv[0][1], glam::Vec2::new(1.0, 0.0));
        assert_eq!(m.normals[0], glam::Vec3::Y);
        assert_eq!(m.bbox_max, glam::Vec3::new(2.0, 1.0, 2.0));
        let sky = super::super::mesh::GameMesh::from(m);
        assert_eq!(sky.ao, vec![1.0; 3]);
    }

    #[test]
    fn hostile_geometry_counts_are_errors_not_aborts() {
        // Huge chunk/subchunk counts with no tables behind them.
        let mut geo = Vec::new();
        for v in [0u32, 0, u32::MAX, u32::MAX, u32::MAX] {
            geo.extend_from_slice(&v.to_le_bytes());
        }
        assert!(parse(&container(b"GEO0", &geo)).is_err());
    }

    #[test]
    fn truncations_and_bit_flips_never_panic() {
        let mut geo = Vec::new();
        for v in [3u32, 0, 1, 0, 1] {
            geo.extend_from_slice(&v.to_le_bytes());
        }
        geo.extend_from_slice(&[0, 1, 2]);
        geo.extend_from_slice(&[0u8; CHUNK_RECORD]);
        geo.extend_from_slice(&[0u8; SUBCHUNK_RECORD]);
        let full = container(b"GEO0", &geo);
        assert!(parse(&full).is_ok());
        for len in 0..full.len() {
            let _ = parse(&full[..len]);
        }
        for i in 0..full.len() {
            let mut bad = full.clone();
            bad[i] ^= 0xff;
            let _ = parse(&bad);
        }
    }
}

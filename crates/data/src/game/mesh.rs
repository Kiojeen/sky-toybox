//! Sky `.mesh` files (version 32): name, attachment markers, LZ4-compressed LOD 0
//! geometry and, on skinned meshes, the skeleton that follows the geometry.
//!
//! One parser serves both apps. [`Mesh`] is the full result; [`GameMesh`] is the
//! flattened shape Sky Kid Studio's renderer was written against (`ao`, `uv0..3`),
//! produced by [`parse_mesh_bytes`] / [`load_mesh_file`] or `GameMesh::from(mesh)`.
//!
//! Every read is bounds-checked and every size taken from the file is checked
//! against what the file can hold before anything is allocated: a corrupt mesh
//! gives an error, never a panic or a multi-gigabyte allocation.
//!
//! File layout (little endian):
//! * `0x00` u32 version (32), `0x04` name (64 bytes, NUL padded), `0x44` LOD count,
//!   `0x48` u8 skinned flag, `0x49` u8 another flag, `0x4a` u16 marker count, then 112 bytes per marker
//!   from `0x4e`: name (64), scale (vec3 + pad), rotation (quat xyzw), position (vec3).
//! * After the markers: u32, u32 compressed size, u32 decompressed size, the LZ4 block.
//! * After the block (skinned meshes): the skeleton tail, laid out like an `.animpack`:
//!   u32 version, u32 bone count at `0x44`, then 132 bytes per bone from [`bones_start`]: name (64),
//!   inverse bind matrix (16 f32, column major), i32 parent + 1 (0 = root).

use anyhow::{Context, Result, bail};
use glam::{Mat4, Quat, Vec2, Vec3};
use half::f16;
use std::path::Path;

/// Header bytes before the first marker.
const HEADER_LEN: usize = 0x4e;
const MARKER_LEN: usize = 112;
/// Start of vertex data in the decompressed LOD block.
const LOD_HEADER_LEN: usize = 0xb3;
const BONE_LEN: usize = 132;

/// Where the bones begin in a skeleton tail or an `.animpack`. Version 11 has them at `0x55`.
/// Version 13, which came with 0.35.6 on Android, has four more bytes in front of them.
pub(crate) fn bones_start(bytes: &[u8]) -> usize {
    match bytes.get(..4) {
        Some(v) if u32::from_le_bytes([v[0], v[1], v[2], v[3]]) > 11 => 0x59,
        _ => 0x55,
    }
}

/// The skeleton that clothes, hair and masks share.
const SHARED_SKELETON: &str = "CharSkyKid_Skeleton.animpack";
/// Bytes of a bone that leaves its place to [`SHARED_SKELETON`]: only the name and the parent.
const SHORT_BONE_LEN: usize = 68;

/// Whether the bones of a skeleton tail are the short ones. Version 13 says at `0x55` how many are.
fn has_short_bones(tail: &[u8]) -> bool {
    let at = |o: usize| tail.get(o..o + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    bones_start(tail) == 0x59 && at(0x44).is_some_and(|n| n > 0 && at(0x55) == Some(n))
}

/// No mesh in the game decompresses to anywhere near this.
const MAX_DECOMPRESSED: usize = 256 << 20;

/// Bone index meaning "no bone" in [`Mesh::bone_indices`].
pub const NO_BONE: u8 = u8::MAX;

/// Default `a_color` for meshes without per-vertex colour: full roughness, no
/// metal, neutral albedo scale, zero occlusion byte.
pub const DEFAULT_COLOR: [u8; 4] = [255, 0, 128, 0];

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    /// Index of the parent bone in [`Mesh::bones`]; `None` for roots.
    pub parent: Option<usize>,
    pub inv_bind: Mat4,
}

impl Bone {
    /// Bind pose of the bone, or `None` for a placeholder. Worn pieces that skin to one or two
    /// bones (party hats, mics, gift boxes) still list the kid's skeleton, but give every bone
    /// they don't use an identity inverse bind, which would put it at the feet.
    pub fn bind_world(&self) -> Option<Mat4> {
        (self.inv_bind != Mat4::IDENTITY).then(|| self.inv_bind.inverse())
    }
}

/// An attachment point stored in the mesh header (hat/prop sockets and the like).
#[derive(Clone, Debug)]
pub struct MeshMarker {
    pub name: String,
    pub scale: Vec3,
    pub rot: Quat,
    pub pos: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    /// Name stored in the file header.
    pub name: String,
    pub bbox_min: Vec3,
    pub bbox_max: Vec3,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// `a_color`: x = roughness, y = metalness, z = emissive / albedo scale, w = occlusion.
    pub colors: Vec<[u8; 4]>,
    /// UV sets 0..3.
    pub uv: [Vec<Vec2>; 4],
    /// Triangle list; indices past the vertex count are replaced by 0.
    pub indices: Vec<u32>,
    /// Maps each vertex to its welded vertex, the unit the level's baked
    /// lighting is stored per. Empty when the mesh has no such table.
    pub light_remap: Vec<u32>,
    /// The header's skinned flag.
    pub skinned: bool,
    /// Four bone slots per vertex, already 0-based (`bones[i]`); [`NO_BONE`] = unused.
    /// One entry per vertex, all [`NO_BONE`] for unskinned meshes.
    pub bone_indices: Vec<[u8; 4]>,
    /// Weights for `bone_indices`, normalised to sum to 1 (`[1, 0, 0, 0]` when unweighted).
    pub bone_weights: Vec<[f32; 4]>,
    pub bones: Vec<Bone>,
    pub markers: Vec<MeshMarker>,
    /// The skeleton tail as stored. It is laid out like an `.animpack`, and on rigged props
    /// (umbrellas, fans, instruments) it carries the prop's own animation clip after the bones.
    /// Empty for unskinned meshes.
    pub skeleton_tail: Vec<u8>,
}

impl Mesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Per-vertex ambient occlusion in 0..1 (the `w` byte of `a_color`).
    pub fn ao(&self) -> Vec<f32> {
        self.colors.iter().map(|c| c[3] as f32 / 255.0).collect()
    }
}

/// The flattened mesh Sky Kid Studio uses; field names and meanings match its
/// original `data::mesh::GameMesh`.
#[derive(Clone, Debug)]
pub struct GameMesh {
    pub name: String,
    pub bbox_min: Vec3,
    pub bbox_max: Vec3,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub ao: Vec<f32>,
    pub uv0: Vec<Vec2>,
    pub uv1: Vec<Vec2>,
    pub uv2: Vec<Vec2>,
    pub uv3: Vec<Vec2>,
    pub bone_indices: Vec<[u8; 4]>,
    pub bone_weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub bones: Vec<Bone>,
    pub markers: Vec<MeshMarker>,
    pub skeleton_tail: Vec<u8>,
}

impl From<Mesh> for GameMesh {
    fn from(m: Mesh) -> Self {
        let ao = m.ao();
        let [uv0, uv1, uv2, uv3] = m.uv;
        Self {
            name: m.name,
            bbox_min: m.bbox_min,
            bbox_max: m.bbox_max,
            positions: m.positions,
            normals: m.normals,
            ao,
            uv0,
            uv1,
            uv2,
            uv3,
            bone_indices: m.bone_indices,
            bone_weights: m.bone_weights,
            indices: m.indices,
            bones: m.bones,
            markers: m.markers,
            skeleton_tail: m.skeleton_tail,
        }
    }
}

impl GameMesh {
    /// Adds the same again, mirrored left to right.
    pub fn add_mirror_image(&mut self) {
        let n = self.positions.len();
        let across = |v: Vec3| Vec3::new(-v.x, v.y, v.z);
        self.positions.extend_from_within(..);
        self.positions[n..].iter_mut().for_each(|p| *p = across(*p));
        let normals = self.normals.len();
        self.normals.extend_from_within(..);
        self.normals[normals..].iter_mut().for_each(|n| *n = across(*n));
        self.ao.extend_from_within(..);
        for uv in [&mut self.uv0, &mut self.uv1, &mut self.uv2, &mut self.uv3] {
            uv.extend_from_within(..);
        }
        let other: Vec<u8> = (0..self.bones.len().min(usize::from(NO_BONE))).map(|i| self.other_side(i)).collect();
        let slots = self.bone_indices.len();
        self.bone_indices.extend_from_within(..);
        for slot in self.bone_indices[slots..].iter_mut().flatten() {
            *slot = other.get(usize::from(*slot)).copied().unwrap_or(*slot);
        }
        self.bone_weights.extend_from_within(..);
        // A mirrored triangle turns the other way round.
        let turned: Vec<u32> = self.indices.as_chunks::<3>().0.iter().flat_map(|t| [t[0], t[2], t[1]].map(|i| i + n as u32)).collect();
        self.indices.extend(turned);
        let reach = self.bbox_min.x.abs().max(self.bbox_max.x.abs());
        (self.bbox_min.x, self.bbox_max.x) = (-reach, reach);
    }

    /// The bone on the other side of the body, or the bone itself when it is in the middle.
    fn other_side(&self, bone: usize) -> u8 {
        let name = &self.bones[bone].name;
        let other = match name.split_at_checked(2) {
            Some(("L_", rest)) => format!("R_{rest}"),
            Some(("R_", rest)) => format!("L_{rest}"),
            _ => return bone as u8,
        };
        self.bones.iter().position(|b| b.name == other).unwrap_or(bone) as u8
    }
}

/// Bounds-checked little-endian reads.
struct Buf<'a>(&'a [u8]);

impl Buf<'_> {
    fn bytes(&self, off: usize, n: usize) -> Result<&[u8]> {
        off.checked_add(n).and_then(|end| self.0.get(off..end)).context("mesh data truncated")
    }
    fn u8(&self, off: usize) -> Result<u8> {
        Ok(self.bytes(off, 1)?[0])
    }
    fn u16(&self, off: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(off, 2)?.try_into()?))
    }
    fn u32(&self, off: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(off, 4)?.try_into()?))
    }
    fn i32(&self, off: usize) -> Result<i32> {
        Ok(i32::from_le_bytes(self.bytes(off, 4)?.try_into()?))
    }
    fn f32(&self, off: usize) -> Result<f32> {
        Ok(f32::from_le_bytes(self.bytes(off, 4)?.try_into()?))
    }
    fn vec3(&self, off: usize) -> Result<Vec3> {
        Ok(Vec3::new(self.f32(off)?, self.f32(off + 4)?, self.f32(off + 8)?))
    }
    fn vec2(&self, off: usize) -> Result<Vec2> {
        Ok(Vec2::new(self.f32(off)?, self.f32(off + 4)?))
    }
    fn cstr(&self, off: usize, max: usize) -> Result<String> {
        let b = self.bytes(off, max)?;
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        Ok(String::from_utf8_lossy(&b[..end]).into_owned())
    }
}

pub fn load(path: &Path) -> Result<Mesh> {
    let bytes = crate::files::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut mesh = parse(&bytes).with_context(|| format!("parsing {}", path.display()))?;
    if has_short_bones(&mesh.skeleton_tail) {
        let shared = shared_skeleton(path).with_context(|| format!("no skeleton for {}", path.display()))?;
        place_bones(&mut mesh.bones, &shared).with_context(|| format!("the skeleton of {}", path.display()))?;
    }
    Ok(mesh)
}

/// The bones of [`SHARED_SKELETON`], from beside the mesh or from the part of the game that has the
/// kid's own things.
fn shared_skeleton(mesh: &Path) -> Result<Vec<Bone>> {
    let beside = mesh.with_file_name(SHARED_SKELETON);
    let bytes = crate::files::read(&beside).or_else(|e| {
        // `assets/<part>/Data/Meshes/Bin/<mesh>`
        let first = mesh.ancestors().nth(5).map(|a| a.join("initial/Data/Meshes/Bin").join(SHARED_SKELETON));
        first.map_or(Err(e), crate::files::read)
    })?;
    read_bones(&bytes)
}

/// Gives bones without a place the one of the bone with the same name.
fn place_bones(bones: &mut [Bone], shared: &[Bone]) -> Result<()> {
    for b in bones {
        let s = shared.iter().find(|s| s.name == b.name).with_context(|| format!("has no bone {}", b.name))?;
        b.inv_bind = s.inv_bind;
    }
    Ok(())
}

/// Sky Kid Studio's entry point: [`load`] flattened into a [`GameMesh`].
pub fn load_mesh_file(path: &Path) -> Result<GameMesh> {
    load(path).map(GameMesh::from)
}

/// Sky Kid Studio's entry point: [`parse`] flattened into a [`GameMesh`].
pub fn parse_mesh_bytes(bytes: &[u8]) -> Result<GameMesh> {
    parse(bytes).map(GameMesh::from)
}

/// LZ4 can't expand more than ~255x; a bigger claim means a corrupt header.
fn decompressed_limit(file_len: usize) -> usize {
    file_len.saturating_mul(255).clamp(1 << 20, MAX_DECOMPRESSED)
}

fn read_markers(file: &Buf, count: usize) -> Result<Vec<MeshMarker>> {
    let mut markers = Vec::with_capacity(count.min(file.0.len() / MARKER_LEN));
    for i in 0..count {
        let m = HEADER_LEN + i * MARKER_LEN;
        let q = Quat::from_xyzw(file.f32(m + 80)?, file.f32(m + 84)?, file.f32(m + 88)?, file.f32(m + 92)?);
        let rot = if q.is_finite() && q.length_squared() > 1e-6 { q.normalize() } else { Quat::IDENTITY };
        markers.push(MeshMarker {
            name: file.cstr(m, 64)?,
            scale: file.vec3(m + 64)?,
            rot,
            pos: file.vec3(m + 96)?,
        });
    }
    Ok(markers)
}

/// Bones from the skeleton tail or an `.animpack`. A tail too short for its bone count yields no
/// bones. Short bones have no place yet: see [`place_bones`].
fn read_bones(tail: &[u8]) -> Result<Vec<Bone>> {
    let t = Buf(tail);
    let start = bones_start(tail);
    if tail.len() < start {
        return Ok(Vec::new());
    }
    let count = t.u32(0x44)? as usize;
    let short = has_short_bones(tail);
    let len = if short { SHORT_BONE_LEN } else { BONE_LEN };
    let fits = count.checked_mul(len).and_then(|n| n.checked_add(start)).is_some_and(|n| n <= tail.len());
    if !fits {
        return Ok(Vec::new());
    }
    let mut bones = Vec::with_capacity(count);
    for i in 0..count {
        let b = start + i * len;
        let mut cols = Mat4::IDENTITY.to_cols_array();
        if !short {
            for (k, c) in cols.iter_mut().enumerate() {
                *c = t.f32(b + 64 + k * 4)?;
            }
        }
        let parent = t.i32(b + len - 4)?;
        bones.push(Bone {
            name: t.cstr(b, 64)?,
            parent: (parent > 0).then(|| (parent - 1) as usize),
            inv_bind: Mat4::from_cols_array(&cols),
        });
    }
    Ok(bones)
}

pub fn parse(bytes: &[u8]) -> Result<Mesh> {
    let file = Buf(bytes);
    if bytes.len() < HEADER_LEN + 12 {
        bail!("mesh file too short: {} bytes", bytes.len());
    }
    let version = file.u32(0)?;
    if version != 32 {
        bail!("unsupported mesh version {version}");
    }
    let name = file.cstr(4, 64)?;
    // The byte after it is a flag of its own, set on many buildings, and says nothing of bones.
    let skinned = file.u8(0x48)? != 0;
    let marker_count = file.u16(0x4a)? as usize;
    let header = HEADER_LEN + marker_count * MARKER_LEN;
    if header + 12 > bytes.len() {
        bail!("mesh header claims {marker_count} markers, more than the file holds");
    }
    let markers = read_markers(&file, marker_count)?;

    let packed_size = file.u32(header + 4)? as usize;
    let unpacked_size = file.u32(header + 8)? as usize;
    // Trusting a corrupt size would let one bad file request gigabytes up front.
    if unpacked_size > decompressed_limit(bytes.len()) {
        bail!("implausible decompressed size {unpacked_size} for a {}-byte file", bytes.len());
    }
    let packed_start = header + 12;
    let packed = file.bytes(packed_start, packed_size).context("compressed mesh block truncated")?;
    let packed_end = packed_start + packed_size;
    let dec = lz4_flex::block::decompress(packed, unpacked_size).map_err(|e| anyhow::anyhow!("LZ4: {e}"))?;

    let tail = &bytes[packed_end..];
    let (bones, skeleton_tail) = if skinned { (read_bones(tail)?, tail.to_vec()) } else { (Vec::new(), Vec::new()) };

    let d = Buf(&dec);
    if dec.len() < LOD_HEADER_LEN {
        bail!("decompressed mesh LOD0 too short: {} bytes", dec.len());
    }
    let bbox_min = d.vec3(0x1c)?;
    let bbox_max = d.vec3(0x28)?;
    let mut uv_min = [Vec2::ZERO; 4];
    let mut uv_max = [Vec2::ONE; 4];
    for i in 0..4 {
        uv_min[i] = d.vec2(0x34 + i * 8)?;
        uv_max[i] = d.vec2(0x54 + i * 8)?;
    }
    let verts = d.u32(0x74)? as usize;
    let idx_count = d.u32(0x78)? as usize;
    let u3 = d.u32(0x80)? as usize;
    let u4 = d.u32(0x84)? as usize;
    let u5 = d.u32(0x88)? as usize;
    let u6 = d.u32(0x8c)? as usize;
    let has_normals = d.u8(0x94)? != 0;
    let zip_pos = d.u32(0x97)? != 0;
    let zip_uv02 = d.u32(0x9b)? != 0;
    let zip_uv13 = d.u32(0x9f)? != 0;

    // Every vertex stores at least 5 bytes of position data (16 unpacked, 4+1 zipped) and every
    // index 2 bytes, so counts that cannot fit in the decompressed block mean a corrupt header.
    // Check before allocating.
    let min_payload = verts.checked_mul(5).and_then(|v| idx_count.checked_mul(2).and_then(|i| v.checked_add(i)));
    if min_payload.is_none_or(|need| need > dec.len() - LOD_HEADER_LEN) {
        bail!(
            "mesh header claims {verts} vertices and {idx_count} indices, more than the {}-byte LOD block can hold",
            dec.len()
        );
    }

    let mut off = LOD_HEADER_LEN;
    let mut positions = vec![Vec3::ZERO; verts];
    let mut colors = vec![DEFAULT_COLOR; verts];
    let mut normals = vec![Vec3::Y; verts];
    let mut uv: [Vec<Vec2>; 4] = std::array::from_fn(|_| vec![Vec2::ZERO; verts]);

    // 1. Unpacked positions + a_color.
    if !zip_pos {
        for v in 0..verts {
            positions[v] = d.vec3(off)?;
            colors[v] = d.bytes(off + 12, 4)?.try_into()?;
            off += 16;
        }
    }
    // 2. Normals (snorm8 xyz + pad) unless stripped.
    if has_normals {
        for n in normals.iter_mut() {
            let b = d.bytes(off, 3)?;
            let v = Vec3::new(b[0] as i8 as f32, b[1] as i8 as f32, b[2] as i8 as f32) / 127.0;
            *n = v.try_normalize().unwrap_or(Vec3::Y);
            off += 4;
        }
    }
    // 3. Unpacked UVs: 4 x vec2<f16>.
    if !zip_uv02 {
        let half2 = |o: usize| -> Result<Vec2> {
            Ok(Vec2::new(f16::from_bits(d.u16(o)?).to_f32(), f16::from_bits(d.u16(o + 2)?).to_f32()))
        };
        for v in 0..verts {
            for (ch, set) in uv.iter_mut().enumerate() {
                set[v] = half2(off + ch * 4)?;
            }
            off += 16;
        }
    }
    // 4. Skinning: 4 x u8 bone (1-based, 0 = none), 4 x u8 weight.
    let mut bone_indices = vec![[NO_BONE; 4]; verts];
    let mut bone_weights = vec![[1.0f32, 0.0, 0.0, 0.0]; verts];
    if skinned {
        let decode = |raw: u8| if raw == 0 { NO_BONE } else { raw - 1 };
        for v in 0..verts {
            let b = d.bytes(off, 8)?;
            bone_indices[v] = [decode(b[0]), decode(b[1]), decode(b[2]), decode(b[3])];
            let w = [b[4] as f32, b[5] as f32, b[6] as f32, b[7] as f32];
            let sum: f32 = w.iter().sum();
            if sum > 0.0 {
                bone_weights[v] = w.map(|x| x / sum);
            }
            off += 8;
        }
    }
    // 5. Triangle indices (u16).
    let mut indices = Vec::with_capacity(idx_count);
    for _ in 0..idx_count {
        let i = d.u16(off)? as u32;
        indices.push(if (i as usize) < verts { i } else { 0 });
        off += 2;
    }

    // 6. Two per-vertex u16 tables follow the indices; the second maps each
    // vertex to its welded vertex (the unit baked lighting is stored per).
    let mut light_remap = Vec::new();
    if u4 > 0
        && u4 <= verts
        && let Ok(table) = d.bytes(off + verts * 2, verts * 2)
    {
        let remap: Vec<u32> = table.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c) as u32).collect();
        if remap.iter().all(|&i| (i as usize) < u4) {
            light_remap = remap;
        }
    }
    // Skip the occlusion / remap / area tables.
    let tris = idx_count / 3;
    let skip = if u6 > 0 {
        // CompOcc
        verts * 4 + u5 * 2 + tris * 4 + u3 * 4
    } else if zip_pos || zip_uv02 {
        verts * 4 + tris * 4
    } else {
        u3 * 2 + u4 * 2 + tris * 4
    };
    off = off.checked_add(skip).context("mesh tables overflow")?;

    // 7. ZipPos: 10-10-10 packed u32 in the bounding box, then one occlusion byte per vertex.
    if zip_pos {
        let extent = bbox_max - bbox_min;
        for p in positions.iter_mut() {
            let packed = d.u32(off)?;
            let q = |shift: u32| ((packed >> shift) & 0x3ff) as f32 / 1023.0;
            *p = bbox_min + Vec3::new(q(20), q(10), q(0)) * extent;
            off += 4;
        }
        for c in colors.iter_mut() {
            c[3] = d.u8(off)?;
            off += 1;
        }
    }
    // 8. ZipUvs: u8 pairs scaled into the per-set UV box (uv0+uv2, then optionally uv1+uv3).
    let unzip =
        |b: &[u8], ch: usize| -> Vec2 { uv_min[ch] + Vec2::new(b[0] as f32, b[1] as f32) / 255.0 * (uv_max[ch] - uv_min[ch]) };
    let [uv0, uv1, uv2, uv3] = &mut uv;
    if zip_uv02 {
        for (a, c) in uv0.iter_mut().zip(uv2.iter_mut()) {
            let b = d.bytes(off, 4)?;
            *a = unzip(&b[0..2], 0);
            *c = unzip(&b[2..4], 2);
            off += 4;
        }
    }
    if zip_uv13 {
        for (a, c) in uv1.iter_mut().zip(uv3.iter_mut()) {
            let b = d.bytes(off, 4)?;
            *a = unzip(&b[0..2], 1);
            *c = unzip(&b[2..4], 3);
            off += 4;
        }
    }

    if !has_normals {
        normals = smooth_normals(&positions, &indices);
    }

    Ok(Mesh {
        name,
        bbox_min,
        bbox_max,
        positions,
        normals,
        colors,
        uv,
        indices,
        light_remap,
        skinned,
        bone_indices,
        bone_weights,
        bones,
        markers,
        skeleton_tail,
    })
}

/// Area-weighted normals, welded across vertices that share a position (to 1 mm).
///
/// Face normals are summed per vertex first and then per position, in vertex
/// order. Two-sided cloth nearly cancels out here, so the summation order is
/// kept exactly as Sky Kid Studio had it to give bit-identical results.
pub fn smooth_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    use std::collections::HashMap;
    let verts = positions.len();
    let mut accum = vec![Vec3::ZERO; verts];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
        if a.max(b).max(c) >= verts {
            continue;
        }
        let n = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        accum[a] += n;
        accum[b] += n;
        accum[c] += n;
    }
    let key = |p: Vec3| [(p.x * 1000.0).round() as i32, (p.y * 1000.0).round() as i32, (p.z * 1000.0).round() as i32];
    let mut welded: HashMap<[i32; 3], Vec3> = HashMap::with_capacity(verts);
    for (p, n) in positions.iter().zip(&accum) {
        *welded.entry(key(*p)).or_insert(Vec3::ZERO) += *n;
    }
    positions
        .iter()
        .zip(&accum)
        .map(|(p, own)| {
            let n = welded.get(&key(*p)).copied().unwrap_or(*own);
            if n.length_squared() > 1e-8 { n.normalize() } else { Vec3::Y }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal valid mesh container around an arbitrary decompressed LOD block.
    fn wrap_lod(dec: &[u8], skinned: bool, tail: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&32u32.to_le_bytes());
        b[4..8].copy_from_slice(b"Test");
        b[0x48..0x4a].copy_from_slice(&(skinned as u16).to_le_bytes());
        let comp = lz4_flex::block::compress(dec);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        b.extend_from_slice(&(dec.len() as u32).to_le_bytes());
        b.extend_from_slice(&comp);
        b.extend_from_slice(tail);
        b
    }

    /// One unpacked triangle with normals and f16 UVs, optionally skinned.
    fn triangle_lod(skinned: bool) -> Vec<u8> {
        let mut d = vec![0u8; LOD_HEADER_LEN];
        d[0x28..0x34].copy_from_slice(bytemuck::cast_slice(&[1.0f32, 1.0, 1.0]));
        d[0x74..0x78].copy_from_slice(&3u32.to_le_bytes());
        d[0x78..0x7c].copy_from_slice(&3u32.to_le_bytes());
        d[0x94] = 1;
        for (i, p) in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]].iter().enumerate() {
            d.extend_from_slice(bytemuck::cast_slice(p));
            d.extend_from_slice(&[10, 20, 30, 40 + i as u8]);
        }
        for _ in 0..3 {
            d.extend_from_slice(&[0, 127, 0, 0]);
        }
        for _ in 0..3 {
            for _ in 0..4 {
                d.extend_from_slice(&f16::from_f32(0.5).to_bits().to_le_bytes());
                d.extend_from_slice(&f16::from_f32(0.25).to_bits().to_le_bytes());
            }
        }
        if skinned {
            for _ in 0..3 {
                d.extend_from_slice(&[1, 2, 0, 0, 192, 64, 0, 0]);
            }
        }
        for i in [0u16, 1, 2] {
            d.extend_from_slice(&i.to_le_bytes());
        }
        d.extend_from_slice(&[0u8; 16]);
        d
    }

    fn skeleton_tail(bones: &[(&str, i32)]) -> Vec<u8> {
        let mut t = vec![0u8; bones_start(&[])];
        t[0x44..0x48].copy_from_slice(&(bones.len() as u32).to_le_bytes());
        for (name, parent) in bones {
            let mut rec = vec![0u8; BONE_LEN];
            rec[..name.len()].copy_from_slice(name.as_bytes());
            rec[64..128].copy_from_slice(bytemuck::cast_slice(&Mat4::from_translation(Vec3::Y).to_cols_array()));
            rec[128..132].copy_from_slice(&parent.to_le_bytes());
            t.extend_from_slice(&rec);
        }
        t
    }

    #[test]
    fn parses_a_triangle() {
        let m = parse(&wrap_lod(&triangle_lod(false), false, &[])).expect("parse");
        assert_eq!(m.name, "Test");
        assert_eq!(m.positions.len(), 3);
        assert_eq!(m.indices, vec![0, 1, 2]);
        assert_eq!(m.normals[0], Vec3::Y);
        assert_eq!(m.colors[2], [10, 20, 30, 42]);
        assert_eq!(m.uv[3][1], Vec2::new(0.5, 0.25));
        assert!(!m.skinned && m.bones.is_empty() && m.skeleton_tail.is_empty());
        assert_eq!(m.bone_indices[0], [NO_BONE; 4]);
        let sky = GameMesh::from(m);
        assert!((sky.ao[2] - 42.0 / 255.0).abs() < 1e-6);
        assert_eq!(sky.uv0[0], Vec2::new(0.5, 0.25));
    }

    #[test]
    fn newer_skeletons_begin_later() {
        let mut tail = skeleton_tail(&[("Root", 0), ("Spine", 1)]);
        tail[0] = 13;
        tail.splice(0x55..0x55, [0; 4]);
        let m = parse_mesh_bytes(&wrap_lod(&triangle_lod(true), true, &tail)).expect("parse");
        assert_eq!((m.bones[1].name.as_str(), m.bones[1].parent), ("Spine", Some(0)));
    }

    /// Clothes of 0.35.6 on Android name their bones and leave the places to the kid's skeleton.
    #[test]
    fn short_bones_take_their_places_from_the_shared_skeleton() {
        let shared = skeleton_tail(&[("Root", 0), ("Spine", 1), ("Head", 2)]);
        let mut tail = vec![0u8; 0x59];
        tail[0] = 13;
        tail[0x44] = 2;
        tail[0x55] = 2;
        for (name, parent) in [("Head", 0i32), ("Spine", 1)] {
            let mut rec = vec![0u8; SHORT_BONE_LEN];
            rec[..name.len()].copy_from_slice(name.as_bytes());
            rec[64..].copy_from_slice(&parent.to_le_bytes());
            tail.extend_from_slice(&rec);
        }
        let mesh = wrap_lod(&triangle_lod(true), true, &tail);
        let dir = std::env::temp_dir().join(format!("toybox-short-bones-{}", std::process::id()));
        let of = |part: &str| dir.join("assets").join(part).join("Data/Meshes/Bin");
        for part in ["initial", "images"] {
            std::fs::create_dir_all(of(part)).unwrap();
            std::fs::write(of(part).join("Cape.mesh"), &mesh).unwrap();
        }
        let read = |part: &str| load(&of(part).join("Cape.mesh"));
        assert!(read("initial").is_err(), "there is no skeleton yet");
        std::fs::write(of("initial").join(SHARED_SKELETON), &shared).unwrap();
        for part in ["initial", "images"] {
            let m = read(part).expect(part);
            assert_eq!((m.bones.len(), m.bones[1].name.as_str(), m.bones[1].parent), (2, "Spine", Some(0)));
            assert_eq!(m.bones[1].inv_bind, Mat4::from_translation(Vec3::Y));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_skinning_and_skeleton() {
        let tail = skeleton_tail(&[("Root", 0), ("Spine", 1)]);
        let m = parse_mesh_bytes(&wrap_lod(&triangle_lod(true), true, &tail)).expect("parse");
        assert_eq!(m.bone_indices[0], [0, 1, NO_BONE, NO_BONE]);
        assert_eq!(m.bone_weights[0], [0.75, 0.25, 0.0, 0.0]);
        assert_eq!(m.bones.len(), 2);
        assert_eq!(m.bones[0].parent, None);
        assert_eq!(m.bones[1].parent, Some(0));
        assert_eq!(m.bones[1].name, "Spine");
        assert!(m.bones[1].bind_world().is_some());
        assert_eq!(m.skeleton_tail, tail);
    }

    #[test]
    fn huge_vertex_count_is_rejected_without_allocating() {
        let mut dec = vec![0u8; LOD_HEADER_LEN];
        dec[0x74..0x78].copy_from_slice(&u32::MAX.to_le_bytes());
        dec[0x78..0x7c].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_mesh_bytes(&wrap_lod(&dec, false, &[])).is_err());
    }

    #[test]
    fn garbage_and_truncated_headers_return_err() {
        assert!(parse_mesh_bytes(&[]).is_err());
        assert!(parse_mesh_bytes(&[0xff; 87]).is_err());
        let mut b = vec![0u8; 87];
        b[0..4].copy_from_slice(&32u32.to_le_bytes());
        b[0x4a..0x4c].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(parse_mesh_bytes(&b).is_err());
        let mut b = vec![0xffu8; 0x200];
        b[0..4].copy_from_slice(&32u32.to_le_bytes());
        b[0x4a..0x4c].copy_from_slice(&0u16.to_le_bytes());
        assert!(parse_mesh_bytes(&b).is_err());
    }

    #[test]
    fn truncations_and_bit_flips_never_panic() {
        let full = wrap_lod(&triangle_lod(true), true, &skeleton_tail(&[("Root", 0)]));
        for len in 0..full.len() {
            let _ = parse(&full[..len]);
        }
        for i in 0..full.len() {
            let mut bad = full.clone();
            bad[i] ^= 0xff;
            let _ = parse(&bad);
        }
        let dec = triangle_lod(true);
        for i in 0..dec.len() {
            let mut bad = dec.clone();
            bad[i] ^= 0x5a;
            let _ = parse(&wrap_lod(&bad, true, &[]));
        }
    }

    #[test]
    fn smooth_normals_face_up_for_a_flat_triangle() {
        let p = [Vec3::ZERO, Vec3::Z, Vec3::X];
        let n = smooth_normals(&p, &[0, 1, 2]);
        assert!(n.iter().all(|n| n.abs_diff_eq(Vec3::Y, 1e-6)));
    }

    #[test]
    fn a_mirror_image_is_the_other_side_facing_out() {
        let mut m = GameMesh::from(parse(&wrap_lod(&triangle_lod(true), true, &skeleton_tail(&[("Root", 0)]))).unwrap());
        m.positions[0].x = 3.0;
        let (n, tris) = (m.positions.len(), m.indices.len());
        let before = m.clone();
        m.add_mirror_image();
        assert_eq!((m.positions.len(), m.indices.len()), (2 * n, 2 * tris));
        assert_eq!(m.positions[n], before.positions[0] * Vec3::new(-1.0, 1.0, 1.0));
        assert_eq!(m.indices[tris + 1], before.indices[2] + n as u32);
        for len in [m.normals.len(), m.uv0.len(), m.bone_indices.len(), m.bone_weights.len(), m.ao.len()] {
            assert_eq!(len, 2 * n);
        }
    }

    /// Buildings of the coliseum and the towns set the flag beside the one for bones.
    #[test]
    fn the_second_flag_does_not_mean_bones() {
        let mut b = wrap_lod(&triangle_lod(false), false, &[]);
        b[0x49] = 1;
        let m = parse(&b).unwrap();
        assert!(!m.skinned);
        assert_eq!(m.indices, parse(&wrap_lod(&triangle_lod(false), false, &[])).unwrap().indices);
    }

    #[test]
    fn every_mesh_of_the_install_has_whole_triangles() {
        let Some(root) = crate::testing::game_root("every mesh") else { return };
        let (mut stack, mut files) = (vec![root.join("data/assets")], Vec::new());
        while let Some(dir) = stack.pop() {
            for p in crate::files::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
                if crate::files::is_dir(&p) {
                    stack.push(p);
                } else if p.extension().is_some_and(|e| e == "mesh") {
                    files.push(p);
                }
            }
        }
        for p in &files {
            let m = load(p).unwrap();
            let tris = m.indices.as_chunks::<3>().0;
            let flat = tris.iter().filter(|t| t[0] == t[1] || t[1] == t[2] || t[0] == t[2]).count();
            assert!(flat * 20 <= tris.len(), "{}: {flat} of {} triangles are lines", p.display(), tris.len());
            let named = m.bones.iter().all(|b| !b.name.is_empty() && b.name.is_ascii());
            assert!(m.skinned != m.bones.is_empty() && named, "{}: {} bones", p.display(), m.bones.len());
        }
        eprintln!("{} meshes", files.len());
    }
}

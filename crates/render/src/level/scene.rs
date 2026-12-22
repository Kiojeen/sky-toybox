//! A level ready for the GPU: vertex arrays, baked light per placed object, terrain layers,
//! cloud volume and texture mip chains. [`load`] fills one in on a background thread.

use glam::{Mat4, Vec2, Vec3};
use std::ops::Range;

use data::game::baked::{self, TerrainVertex};
use data::game::ktx::Upload;
use data::game::events::LevelEvent;
use data::game::level::Level;
use data::game::mesh;
use data::game::terrain::TerrainMaterialDef;

pub use super::load::{load, load_texture, texture_for};
pub use data::game::Progress;

/// Vertex layout for placed meshes (shared by all instances of a mesh).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 3],
    /// snorm8 xyz.
    pub normal: [i8; 4],
    /// `a_color`: x = roughness, y = metalness, z = albedo scale / emissive, w = translucency.
    pub color: [u8; 4],
    pub uv0: [f32; 2],
    pub uv1: [f32; 2],
    pub uv3: [f32; 2],
}

/// Per-vertex baked light, `[a_light0, a_light1, a_light2]`.
pub type LightVertex = [u8; 12];

/// Light used for objects the game did not bake: ambient sky, full sun, light from above.
pub const DEFAULT_LIGHT: LightVertex = [255, 255, 255, 255, 0, 255, 0, 0, 128, 255, 128, 0];

pub struct MeshData {
    pub name: String,
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub light_remap: Vec<u32>,
    pub bbox_min: Vec3,
    pub bbox_max: Vec3,
}

/// Index into [`SceneData::textures`]. The first entries are built-in fallbacks.
pub type TexId = usize;
pub const TEX_WHITE: TexId = 0;
pub const TEX_FLAT_NORMAL: TexId = 1;
pub const TEX_BLACK: TexId = 2;

pub struct ObjectData {
    /// Index into `level.objects`.
    pub object: usize,
    pub mesh: usize,
    /// One entry per mesh vertex; empty for a `terrain` object.
    pub light: Vec<LightVertex>,
    pub baked: bool,
    /// diffuse1, diffuse2, normal (`...Sh`), light, the picture a `DAZZLECHAM` surface turns
    /// into, and the noise that frays the turn.
    pub textures: [TexId; 6],
    pub world_min: Vec3,
    pub world_max: Vec3,
    /// Drawn through the terrain pipeline (a terrain-material `Beamo`); its geometry is in
    /// [`TerrainData::pieces`].
    pub terrain: bool,
}

/// A terrain-material `Beamo`: world-space geometry in the terrain vertex buffer, shaded by one
/// terrain layer.
pub struct TerrainPiece {
    /// Index into [`SceneData::objects`].
    pub object: usize,
    /// Index into [`TerrainData::layers`].
    pub layer: usize,
    pub indices: Vec<u32>,
}

pub struct TerrainLayer {
    pub material: u8,
    pub def: TerrainMaterialDef,
    /// Empty for a layer only `pieces` use.
    pub indices: Vec<u32>,
    /// top, side, mask.
    pub textures: [TexId; 3],
}

pub struct TerrainData {
    pub vertices: Vec<TerrainVertex>,
    pub layers: Vec<TerrainLayer>,
    pub cloud_indices: Vec<u32>,
    pub pieces: Vec<TerrainPiece>,
}

impl TerrainData {
    /// Triangles of this terrain as a plain mesh (see [`baked::extract_mesh`]),
    /// for apps that collide with or export the terrain.
    pub fn extract_mesh(&self, indices: &[u32], uv_scale: f32) -> mesh::Mesh {
        baked::extract_mesh(&self.vertices, indices, uv_scale)
    }
}

pub struct TextureData {
    pub name: String,
    pub upload: Upload,
}

pub struct SceneData {
    pub level: Level,
    pub terrain: Option<TerrainData>,
    pub meshes: Vec<MeshData>,
    pub objects: Vec<ObjectData>,
    pub textures: Vec<TextureData>,
    /// The ground grass blades and flowers grow on.
    pub plants: Option<std::sync::Arc<super::plants::Meadow>>,
    /// Signed distance volume of the level's cloud surfaces, for the volumetric cloud pass
    /// (`None` when the level has no clouds).
    pub clouds: Option<super::clouds::CloudVolume>,
    /// `OceanNormal` (Ocean1_N), the ripple normal map of every water surface.
    pub ocean_normal: TexId,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    /// The baked light by place, for what is not part of the level.
    pub light: std::sync::Arc<super::light_field::LightField>,
    pub missing_meshes: usize,
    pub missing_textures: usize,
}

impl SceneData {
    /// Bytes of texture data the GPU will hold.
    pub fn texture_bytes(&self) -> usize {
        self.textures.iter().flat_map(|t| &t.upload.levels).map(Vec::len).sum()
    }
}

/// World bounds of the box `lo..hi` under `m`.
pub fn transform_aabb(m: Mat4, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let mut out_lo = Vec3::splat(f32::MAX);
    let mut out_hi = Vec3::splat(f32::MIN);
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let p = m.transform_point3(c);
        out_lo = out_lo.min(p);
        out_hi = out_hi.max(p);
    }
    (out_lo, out_hi)
}

/// Per `Level::objects` entry (there are `objects` of them), what the running events make of it: shown (`Some(true)`),
/// removed (`Some(false)`) or as the level starts (`None`). An object one running event shows
/// stays shown even if another removes it.
pub fn event_state(events: &[LevelEvent], objects: usize, running: impl Fn(&str) -> bool) -> Vec<Option<bool>> {
    let mut state: Vec<Option<bool>> = vec![None; objects];
    for e in events.iter().filter(|e| running(&e.name)) {
        for &h in &e.hide {
            if let Some(s @ None) = state.get_mut(h) {
                *s = Some(false);
            }
        }
        for &i in &e.show {
            if let Some(s) = state.get_mut(i) {
                *s = Some(true);
            }
        }
    }
    state
}

/// A mesh's vertices as the GPU takes them.
pub(super) fn mesh_vertices(m: &mesh::Mesh) -> Vec<MeshVertex> {
    let uv = |set: usize, i: usize| m.uv[set].get(i).copied().unwrap_or(Vec2::ZERO).to_array();
    (0..m.positions.len())
        .map(|i| {
            let nrm = m.normals.get(i).copied().unwrap_or(Vec3::Y);
            let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
            MeshVertex {
                position: m.positions[i].to_array(),
                normal: [q(nrm.x), q(nrm.y), q(nrm.z), 0],
                color: m.colors.get(i).copied().unwrap_or(mesh::DEFAULT_COLOR),
                uv0: uv(0, i),
                uv1: uv(1, i),
                uv3: uv(3, i),
            }
        })
        .collect()
}

pub(super) fn convert_mesh(name: &str, m: mesh::Mesh) -> MeshData {
    MeshData {
        name: name.to_string(),
        vertices: mesh_vertices(&m),
        indices: m.indices,
        light_remap: m.light_remap,
        bbox_min: m.bbox_min,
        bbox_max: m.bbox_max,
    }
}

/// The baked light of an object, one entry per vertex of its mesh; `None` when the two do not
/// fit together.
pub(super) fn expand_light(light: &baked::ObjectLight, mesh: &MeshData) -> Option<Vec<LightVertex>> {
    let pack = |l: &[[u8; 4]; 3]| -> LightVertex { bytemuck::cast(*l) };
    let n = mesh.vertices.len();
    match light.per_vertex.len() {
        0 => None,
        1 => Some(vec![pack(&light.per_vertex[0]); n]),
        count if mesh.light_remap.len() == n && mesh.light_remap.iter().all(|&r| (r as usize) < count) => {
            Some(mesh.light_remap.iter().map(|&r| pack(&light.per_vertex[r as usize])).collect())
        }
        count if count == n => Some(light.per_vertex.iter().map(pack).collect()),
        _ => None,
    }
}

/// A mesh placed with `transform` as world-space terrain vertices of one material (what the
/// game's `...ShMesh` terrain shaders read).
pub(super) fn terrain_vertices(transform: Mat4, mesh: &MeshData, light: &[LightVertex], material: u8) -> Vec<TerrainVertex> {
    let m3 = glam::Mat3::from_mat4(transform);
    // Cofactor matrix: transforms normals correctly under non-uniform scale and mirroring.
    let cof = glam::Mat3::from_cols(m3.y_axis.cross(m3.z_axis), m3.z_axis.cross(m3.x_axis), m3.x_axis.cross(m3.y_axis));
    mesh.vertices
        .iter()
        .zip(light)
        .map(|(v, l)| {
            let n = Vec3::new(v.normal[0] as f32, v.normal[1] as f32, v.normal[2] as f32) / 127.0;
            let n = (cof * n).try_normalize().unwrap_or(Vec3::Y);
            let q = |x: f32| (x.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
            TerrainVertex {
                position: transform.transform_point3(Vec3::from(v.position)).to_array(),
                normal: [q(n.x), q(n.y), q(n.z), 0],
                material_ids: [material, 0, 0, 0],
                material_weights: [255, 0, 0, 0],
                light0: [l[0], l[1], l[2], l[3]],
                light1: [l[4], l[5], l[6], l[7]],
                light2: [l[8], l[9], l[10], l[11]],
            }
        })
        .collect()
}

/// Per-axis 2nd..98th percentile box of `points`, so a few far-off props or distant cloud banks
/// do not make the level look tiny when framed.
pub(super) fn trimmed_bounds(points: &[Vec3]) -> (Vec3, Vec3) {
    if points.is_empty() {
        return (Vec3::splat(-100.0), Vec3::splat(100.0));
    }
    let mut lo = Vec3::ZERO;
    let mut hi = Vec3::ZERO;
    for axis in 0..3 {
        let mut v: Vec<f32> = points.iter().map(|p| p[axis]).collect();
        v.sort_unstable_by(f32::total_cmp);
        let at = |f: f32| v[((v.len() - 1) as f32 * f) as usize];
        lo[axis] = at(0.02);
        hi[axis] = at(0.98);
    }
    (lo - Vec3::splat(5.0), hi + Vec3::splat(5.0))
}

/// Runs of triangles of `indices` that lie close together, with their world box, so a draw can
/// skip the ones out of view. Baked terrain is stored in small spatial chunks, so cutting the
/// list into pieces of `triangles` keeps each piece compact.
pub(super) fn split_triangles(vertices: &[TerrainVertex], indices: &[u32], triangles: usize) -> Vec<(Range<u32>, Vec3, Vec3)> {
    indices
        .chunks(triangles * 3)
        .enumerate()
        .map(|(i, part)| {
            let start = (i * triangles * 3) as u32;
            let points = part.iter().filter_map(|&v| vertices.get(v as usize)).map(|v| Vec3::from(v.position));
            let (lo, hi) = points.fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), p| (lo.min(p), hi.max(p)));
            (start..start + part.len() as u32, lo, hi)
        })
        .collect()
}

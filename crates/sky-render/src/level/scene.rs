//! Loads everything a level needs on a background thread and hands the
//! renderer ready-to-upload data: vertex arrays, baked light per placed object,
//! terrain layers, and decoded texture mip chains.

use anyhow::{Context, Result};
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use sky_data::game::baked::{self, TerrainVertex};
use sky_data::game::install::{GameInstall, LevelInfo};
use sky_data::game::ktx::{self, Upload};
use sky_data::game::level::{Level, ShaderFamily};
use sky_data::game::mesh;
use sky_data::game::terrain::{self, TerrainMaterialDef};
pub use sky_data::game::Progress;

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
    /// One entry per mesh vertex.
    pub light: Vec<LightVertex>,
    pub baked: bool,
    /// diffuse1, diffuse2, normal (`...Sh`), light.
    pub textures: [TexId; 4],
    pub world_min: Vec3,
    pub world_max: Vec3,
}

pub struct TerrainLayer {
    pub material: u8,
    pub def: TerrainMaterialDef,
    pub indices: Vec<u32>,
    /// top, side, mask.
    pub textures: [TexId; 3],
}

pub struct TerrainData {
    pub vertices: Vec<TerrainVertex>,
    pub layers: Vec<TerrainLayer>,
    pub cloud_indices: Vec<u32>,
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
    /// `OceanNormal` (Ocean1_N), the ripple normal map of every water surface.
    pub ocean_normal: TexId,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub missing_meshes: usize,
    pub missing_textures: usize,
}

struct TextureTable {
    names: Vec<String>,
    by_name: HashMap<String, TexId>,
}

impl TextureTable {
    fn new() -> Self {
        let mut t = Self {
            names: Vec::new(),
            by_name: HashMap::new(),
        };
        for builtin in ["<white>", "<flat-normal>", "<black>"] {
            t.names.push(builtin.into());
        }
        t
    }

    fn get(&mut self, install: &GameInstall, name: Option<&str>, fallback: TexId) -> TexId {
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            return fallback;
        };
        if let Some(&id) = self.by_name.get(name) {
            return id;
        }
        let id = match name {
            "White" => TEX_WHITE,
            "Black" => TEX_BLACK,
            "UpNormal" => TEX_FLAT_NORMAL,
            _ if install.image_path(name).is_some() => {
                self.names.push(name.to_string());
                self.names.len() - 1
            }
            _ => fallback,
        };
        self.by_name.insert(name.to_string(), id);
        id
    }
}

fn solid(rgba: [u8; 4], srgb: bool) -> Upload {
    Upload {
        width: 1,
        height: 1,
        format: if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        levels: vec![rgba.to_vec()],
    }
}

fn convert_mesh(name: &str, m: mesh::Mesh) -> MeshData {
    let n = m.positions.len();
    let uv = |set: usize, i: usize| m.uv[set].get(i).copied().unwrap_or(Vec2::ZERO).to_array();
    let vertices = (0..n)
        .map(|i| {
            let nrm = m.normals.get(i).copied().unwrap_or(Vec3::Y);
            let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
            MeshVertex {
                position: m.positions[i].to_array(),
                normal: [q(nrm.x), q(nrm.y), q(nrm.z), 0],
                color: m.colors.get(i).copied().unwrap_or([255, 0, 128, 0]),
                uv0: uv(0, i),
                uv1: uv(1, i),
                uv3: uv(3, i),
            }
        })
        .collect();
    MeshData {
        name: name.to_string(),
        vertices,
        indices: m.indices,
        light_remap: m.light_remap,
        bbox_min: m.bbox_min,
        bbox_max: m.bbox_max,
    }
}

fn expand_light(light: &baked::ObjectLight, mesh: &MeshData) -> Option<Vec<LightVertex>> {
    let pack = |l: &[[u8; 4]; 3]| -> LightVertex {
        let mut out = [0u8; 12];
        out[0..4].copy_from_slice(&l[0]);
        out[4..8].copy_from_slice(&l[1]);
        out[8..12].copy_from_slice(&l[2]);
        out
    };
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

/// Per-axis 2nd..98th percentile box of `points`, so a few far-off props or
/// distant cloud banks do not make the level look tiny when framed.
fn trimmed_bounds(points: &[Vec3]) -> (Vec3, Vec3) {
    if points.is_empty() {
        return (Vec3::splat(-100.0), Vec3::splat(100.0));
    }
    let mut lo = Vec3::ZERO;
    let mut hi = Vec3::ZERO;
    for axis in 0..3 {
        let mut v: Vec<f32> = points.iter().map(|p| p[axis]).collect();
        v.sort_by(f32::total_cmp);
        let at = |f: f32| v[((v.len() - 1) as f32 * f) as usize];
        lo[axis] = at(0.02);
        hi[axis] = at(0.98);
    }
    (lo - Vec3::splat(5.0), hi + Vec3::splat(5.0))
}

/// World bounds of the box `lo..hi` under `m`.
pub fn transform_aabb(m: glam::Mat4, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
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

pub fn load(install: &GameInstall, info: &LevelInfo, bc_supported: bool, progress: &Progress) -> Result<SceneData> {
    progress.set_stage("Reading level", 1);
    let level = Level::load(info)?;
    let baked = baked::load_level(info).unwrap_or_else(|e| {
        eprintln!("{e:#}");
        None
    });
    progress.check_cancelled()?;

    let mut textures = TextureTable::new();
    let ocean_normal = textures.get(install, Some("OceanNormal"), TEX_FLAT_NORMAL);

    // Meshes, loaded once per unique name.
    let visible: Vec<usize> = level
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| o.family != ShaderFamily::Hidden)
        .map(|(i, _)| i)
        .collect();
    let mut unique: Vec<&str> = visible.iter().map(|&i| level.objects[i].mesh.as_str()).collect();
    unique.sort_unstable();
    unique.dedup();
    progress.set_stage("Loading meshes", unique.len());
    let mut meshes = Vec::new();
    let mut mesh_index: HashMap<&str, usize> = HashMap::new();
    let mut missing_meshes = 0;
    for name in unique {
        progress.check_cancelled()?;
        progress.step();
        let Some(path) = install.mesh_path(name) else {
            missing_meshes += 1;
            continue;
        };
        match mesh::load(path) {
            Ok(m) if !m.indices.is_empty() => {
                mesh_index.insert(name, meshes.len());
                meshes.push(convert_mesh(name, m));
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("{name}: {e:#}");
                missing_meshes += 1;
            }
        }
    }

    let mut objects = Vec::new();
    // Points used to frame the level; outliers are trimmed later.
    let mut frame_points: Vec<Vec3> = Vec::new();
    for &i in &visible {
        let o = &level.objects[i];
        let Some(&mesh) = mesh_index.get(o.mesh.as_str()) else {
            continue;
        };
        let md = &meshes[mesh];
        let light = baked
            .as_ref()
            .and_then(|b| b.object_lights.get(&o.guid))
            .filter(|_| o.guid != 0)
            .and_then(|l| expand_light(l, md));
        let is_baked = light.is_some();
        let p = &o.params;
        let tex = [
            textures.get(install, p.diffuse1.as_deref(), TEX_WHITE),
            textures.get(install, p.diffuse2.as_deref(), TEX_WHITE),
            textures.get(install, p.normal.as_deref(), TEX_FLAT_NORMAL),
            textures.get(install, p.light.as_deref(), TEX_WHITE),
        ];
        let (lo, hi) = transform_aabb(o.transform, md.bbox_min, md.bbox_max);
        if o.enabled {
            frame_points.push((lo + hi) * 0.5);
        }
        objects.push(ObjectData {
            object: i,
            mesh,
            light: light.unwrap_or_else(|| vec![DEFAULT_LIGHT; md.vertices.len()]),
            baked: is_baked,
            textures: tex,
            world_min: lo,
            world_max: hi,
        });
    }

    let terrain = baked.and_then(|b| b.terrain).map(|t| {
        let mut used = vec![false; t.vertices.len()];
        for r in &t.terrain {
            for &i in &r.indices {
                if let Some(u) = used.get_mut(i as usize) {
                    *u = true;
                }
            }
        }
        frame_points.extend(
            t.vertices.iter().zip(&used).filter(|(_, u)| **u).step_by(16).map(|(v, _)| Vec3::from(v.position)),
        );
        let layers = t
            .terrain
            .into_iter()
            .map(|r| {
                let mut def = terrain::builtin(r.material);
                let level_mat = level.terrain_materials.get(&r.material);
                // A level colour of exactly (1, 1, 1) is the editor default, not a
                // choice: the engine's own material colour applies then.
                if let Some(m) = level_mat.filter(|m| m.base_color != glam::Vec3::ONE) {
                    def.color = m.base_color;
                }
                let tex = [
                    textures.get(install, Some(def.top), TEX_FLAT_NORMAL),
                    textures.get(install, Some(def.side), TEX_FLAT_NORMAL),
                    textures.get(install, Some(def.mask), TEX_WHITE),
                ];
                TerrainLayer {
                    material: r.material,
                    def,
                    indices: r.indices,
                    textures: tex,
                }
            })
            .collect();
        TerrainData {
            vertices: t.vertices,
            layers,
            cloud_indices: t.clouds,
        }
    });
    let (bounds_min, bounds_max) = trimmed_bounds(&frame_points);
    progress.check_cancelled()?;

    // Textures: decode in parallel.
    let names = textures.names;
    progress.set_stage("Decoding textures", names.len());
    let slots: Vec<Mutex<Option<Upload>>> = (0..names.len()).map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(3);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 12);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    if progress.is_cancelled() {
                        return;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(name) = names.get(i) else {
                        return;
                    };
                    let upload = install
                        .image_path(name)
                        .context("missing")
                        .and_then(ktx::load)
                        .and_then(|img| ktx::prepare_upload(&img, bc_supported));
                    match upload {
                        Ok(u) => {
                            if let Ok(mut slot) = slots[i].lock() {
                                *slot = Some(u);
                            }
                        }
                        Err(e) => eprintln!("texture {name}: {e:#}"),
                    }
                    progress.step();
                }
            });
        }
    });
    progress.check_cancelled()?;

    let mut missing_textures = 0;
    let textures = names
        .into_iter()
        .zip(slots)
        .enumerate()
        .map(|(i, (name, slot))| {
            let upload = match i {
                TEX_WHITE => Some(solid([255, 255, 255, 255], true)),
                TEX_FLAT_NORMAL => Some(solid([128, 128, 255, 255], false)),
                TEX_BLACK => Some(solid([0, 0, 0, 255], true)),
                _ => slot.into_inner().ok().flatten(),
            };
            let upload = upload.unwrap_or_else(|| {
                missing_textures += 1;
                solid([200, 200, 200, 255], true)
            });
            TextureData { name, upload }
        })
        .collect();

    Ok(SceneData {
        level,
        terrain,
        meshes,
        objects,
        textures,
        ocean_normal,
        bounds_min,
        bounds_max,
        missing_meshes,
        missing_textures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads every level of a real install. Run with
    /// `SKY_DIR=/path/to/Sky cargo test --release -- --ignored`.
    #[test]
    #[ignore = "needs a Sky install; set SKY_DIR"]
    fn every_level_loads() {
        let dir = std::env::var_os("SKY_DIR").expect("SKY_DIR must point at a Sky install");
        let install = GameInstall::open(std::path::Path::new(&dir)).expect("install opens");
        let mut failures = Vec::new();
        for info in &install.levels {
            match load(&install, info, false, &Progress::default()) {
                Ok(scene) => {
                    assert!(scene.bounds_min.cmple(scene.bounds_max).all(), "{}: empty bounds", info.id);
                    eprintln!(
                        "{:<32} {:>5} objects {:>4} meshes {:>4} textures, {} missing",
                        info.id,
                        scene.objects.len(),
                        scene.meshes.len(),
                        scene.textures.len(),
                        scene.missing_meshes + scene.missing_textures
                    );
                }
                Err(e) => failures.push(format!("{}: {e:#}", info.id)),
            }
        }
        assert!(failures.is_empty(), "levels failed to load:\n{}", failures.join("\n"));
    }
}

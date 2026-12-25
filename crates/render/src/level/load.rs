//! Reads a level from the install. Everything that can overlap does: the placed objects and the
//! baked file are read side by side, the cloud volume builds while meshes and textures load, and
//! meshes and textures are spread over all cores. Each file is read once.

use anyhow::{Context, Result};
use glam::Vec3;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use data::game::Progress;
use data::game::baked::{self, BakedLevel, TerrainVertex};
use data::game::etc::Etc;
use data::game::flames;
use data::game::install::{GameInstall, LevelInfo};
use data::game::ktx::{self, Upload};
use data::game::level::{Level, PORTAL_CARD, ShaderFamily};
use data::game::mesh;
use data::game::terrain;

use super::clouds::{self, CloudVolume};
use super::light_field::LightField;
use super::par;
use super::plants::Meadow;
use super::scene::{
    DEFAULT_LIGHT, MeshData, ObjectData, SceneData, TEX_BLACK, TEX_FLAT_NORMAL, TEX_WHITE, TerrainData, TerrainLayer, TerrainPiece,
    TexId, TextureData, convert_mesh, expand_light, terrain_vertices, transform_aabb, trimmed_bounds,
};

/// The textures a level uses, one entry per file however many names lead to it.
struct TextureTable<'a> {
    install: &'a GameInstall,
    entries: Vec<(String, Option<PathBuf>)>,
    by_name: HashMap<String, TexId>,
    by_path: HashMap<PathBuf, TexId>,
}

impl<'a> TextureTable<'a> {
    fn new(install: &'a GameInstall) -> Self {
        let builtin = ["<white>", "<flat-normal>", "<black>"].map(|n| (n.to_string(), None));
        Self { install, entries: builtin.into(), by_name: HashMap::new(), by_path: HashMap::new() }
    }

    fn get(&mut self, name: Option<&str>, fallback: TexId) -> TexId {
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            return fallback;
        };
        // A missing texture falls back by what it is used for, so only found ones are remembered.
        if let Some(&id) = self.by_name.get(name) {
            return id;
        }
        let id = match name {
            "White" => TEX_WHITE,
            "Black" => TEX_BLACK,
            "UpNormal" => TEX_FLAT_NORMAL,
            _ => match self.install.image_path(name) {
                Some(path) => *self.by_path.entry(path.to_path_buf()).or_insert_with(|| {
                    self.entries.push((name.to_string(), Some(path.to_path_buf())));
                    self.entries.len() - 1
                }),
                None => return fallback,
            },
        };
        self.by_name.insert(name.to_string(), id);
        id
    }
}

pub(super) fn solid(rgba: [u8; 4], srgb: bool) -> Upload {
    Upload {
        width: 1,
        height: 1,
        format: if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm },
        levels: vec![rgba.to_vec()],
    }
}

/// Parts of the single progress bar a load fills, out of [`TOTAL`]; roughly their share of the time.
const TOTAL: usize = 1000;
const LEVEL: usize = 50;
const BAKED: usize = 250;
const CLOUDS: usize = 300;
const FILES: usize = 350; // the last 50 are putting it all together

/// One part of the bar: `steps` steps that add up to `share`.
struct Part<'a> {
    progress: &'a Progress,
    share: usize,
    steps: usize,
    done: AtomicUsize,
}

impl<'a> Part<'a> {
    fn new(progress: &'a Progress, share: usize, steps: usize) -> Self {
        Self { progress, share, steps: steps.max(1), done: AtomicUsize::new(0) }
    }

    fn step(&self) {
        let d = self.done.fetch_add(1, Ordering::Relaxed);
        if d < self.steps {
            let add = self.share * (d + 1) / self.steps - self.share * d / self.steps;
            self.progress.done.fetch_add(add, Ordering::Relaxed);
        }
    }
}

/// Names what is going on now without restarting the bar.
fn say(progress: &Progress, what: &str) {
    if let Ok(mut s) = progress.stage.lock() {
        *s = what.to_string();
    }
}

/// The baked file and the cloud volume built from it.
fn load_baked(install: &GameInstall, info: &LevelInfo, progress: &Progress) -> Result<(Option<BakedLevel>, Option<CloudVolume>)> {
    let baked = baked::load_level(info).unwrap_or_else(|e| {
        eprintln!("{e:#}");
        None
    });
    Part::new(progress, BAKED, 1).step();
    progress.check_cancelled()?;
    let Some(t) = baked.as_ref().and_then(|b| b.terrain.as_ref()) else {
        return Ok((baked, None));
    };
    let part = Part::new(progress, CLOUDS, clouds::BUILD_STEPS);
    let mut clouds = clouds::build(&t.vertices, &t.clouds, progress, &|| part.step())?;
    if let Some(c) = clouds.as_mut() {
        c.noise = clouds::load_noise(&install.assets);
    }
    Ok((baked, clouds))
}

/// Reads a texture as the GPU will hold it.
pub fn load_texture(path: &Path, packed: ktx::Packed) -> Result<Upload> {
    texture_for(ktx::load(path)?, packed).with_context(|| format!("preparing {}", path.display()))
}

/// A texture as the GPU will hold it. Compressed ones with a full mip chain go up as they are,
/// single-channel ones included (the shaders spread those, see `Textures::masks`).
pub fn texture_for(img: ktx::KtxImage, packed: ktx::Packed) -> Result<Upload> {
    let full_chain = img.levels.len() > img.width.max(img.height).max(1).ilog2() as usize;
    let aligned = img.width.is_multiple_of(4) && img.height.is_multiple_of(4);
    let single = match img.codec {
        ktx::Codec::Bc4 => Some(wgpu::TextureFormat::Bc4RUnorm),
        ktx::Codec::Etc(Etc::R) => Some(wgpu::TextureFormat::EacR11Unorm),
        _ => None,
    };
    if !packed.takes(img.codec) {
        return ktx::prepare_upload(&smaller(img), packed);
    }
    if let Some(format) = single
        && full_chain
        && aligned
    {
        return Ok(Upload { width: img.width, height: img.height, format, levels: img.levels });
    }
    ktx::prepare_upload(&img, packed)
}

/// Unpacked, a texture takes four times the memory. A large one starts from its next smaller
/// level then, which makes up for it: phones, which are the ones to need this, have little.
fn smaller(mut img: ktx::KtxImage) -> ktx::KtxImage {
    if img.levels.len() > 1 && img.width.min(img.height) >= 1024 && img.codec.block_bytes().is_some() {
        img.levels.remove(0);
        (img.width, img.height) = (img.width / 2, img.height / 2);
    }
    img
}

/// One file to read on a worker.
enum Job<'a> {
    Mesh(&'a str, &'a Path),
    Texture(TexId, &'a Path),
}

enum Loaded {
    Mesh(Result<MeshData>),
    Texture(TexId, Result<Upload>),
}

/// A file whose content is not needed twice: the table's textures from `first` on.
fn texture_jobs<'a>(table: &'a TextureTable, first: usize) -> impl Iterator<Item = Job<'a>> {
    table.entries.iter().enumerate().skip(first).filter_map(|(i, (_, path))| Some(Job::Texture(i, path.as_deref()?)))
}

impl Job<'_> {
    fn path(&self) -> &Path {
        match self {
            Job::Mesh(_, path) | Job::Texture(_, path) => path,
        }
    }
}

/// Does the jobs on all cores; the results come in the jobs' order.
fn run_jobs(jobs: &[Job], packed: ktx::Packed, progress: &Progress, step: &(dyn Fn() + Sync)) -> Result<Vec<Loaded>> {
    // Big files first, so that no long one is left for the end.
    let mut order: Vec<(u64, usize)> =
        jobs.iter().enumerate().map(|(i, j)| (data::files::metadata(j.path()).map_or(0, |m| m.len()), i)).collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    let mut done = par::map(jobs.len(), progress, step, |n| (order[n].1, run_job(&jobs[order[n].1], packed)))?;
    done.sort_unstable_by_key(|(i, _)| *i);
    Ok(done.into_iter().map(|(_, l)| l).collect())
}

fn run_job(job: &Job, packed: ktx::Packed) -> Loaded {
    match job {
        Job::Mesh(name, path) => Loaded::Mesh(mesh::load(path).map(|m| convert_mesh(name, m))),
        Job::Texture(id, path) => Loaded::Texture(*id, load_texture(path, packed)),
    }
}

/// Loads a level with everything the renderer needs.
///
/// `packed`: the textures the device takes as they are in the files; the others are
/// decoded here. `progress` runs from empty to full once, and cancelling it ends the load with
/// an error after the files being read at that moment.
pub fn load(install: &GameInstall, info: &LevelInfo, packed: ktx::Packed, progress: &Progress) -> Result<SceneData> {
    progress.set_stage("Reading level", TOTAL);
    std::thread::scope(|s| {
        let baked = s.spawn(|| load_baked(install, info, progress));
        let placed = load_placed(install, info, packed, progress);
        say(progress, "Building terrain and clouds");
        let baked = baked.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
        assemble(placed?, baked?, packed, progress)
    })
}

/// The card a flame is drawn on, about its wick; the shader turns it to the camera.
fn flame_card() -> MeshData {
    let (w, lo, hi) = (flames::CARD_HALF, flames::CARD_FOOT, flames::CARD_TOP);
    let vertices = [(-w, lo), (w, lo), (w, hi), (-w, hi)].map(|(x, y)| super::scene::MeshVertex {
        position: [x, y, 0.0],
        normal: [0, 0, 127, 0],
        // Brightness, width, kind and beat of the flame.
        color: [255, 64, 0, 0],
        uv0: [x / w * 0.5 + 0.5, (y - lo) / (hi - lo)],
        uv1: [x, y * 2.0],
        uv3: [0.0; 2],
    });
    MeshData {
        name: flames::CARD.into(),
        vertices: vertices.into(),
        indices: vec![0, 1, 2, 0, 2, 3],
        light_remap: Vec::new(),
        bbox_min: Vec3::new(-w, lo, -w),
        bbox_max: Vec3::new(w, hi, w),
    }
}

/// The square a portal's picture is shown on: one unit across, about its middle, facing +Z.
fn portal_card() -> MeshData {
    let vertices = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| super::scene::MeshVertex {
        position: [x, y, 0.0],
        normal: [0, 0, 127, 0],
        color: [255, 0, 0, 0],
        uv0: [x + 0.5, 0.5 - y],
        // Where on its picture the corner looks; the object says which part of the picture.
        uv1: [x + 0.5, 0.5 - y],
        uv3: [0.0; 2],
    });
    MeshData {
        name: PORTAL_CARD.into(),
        vertices: vertices.into(),
        indices: vec![0, 1, 2, 0, 2, 3],
        light_remap: Vec::new(),
        bbox_min: Vec3::new(-0.5, -0.5, -0.01),
        bbox_max: Vec3::new(0.5, 0.5, 0.01),
    }
}

/// The level's placed objects with the files they need.
struct Placed<'a> {
    level: Level,
    textures: TextureTable<'a>,
    uploads: Vec<(TexId, Result<Upload>)>,
    meshes: Vec<MeshData>,
    /// (index into `level.objects`, mesh, textures) of everything visible.
    objects: Vec<(usize, usize, [TexId; 6])>,
    ocean_normal: TexId,
    missing_meshes: usize,
}

fn load_placed<'a>(install: &'a GameInstall, info: &LevelInfo, packed: ktx::Packed, progress: &Progress) -> Result<Placed<'a>> {
    let mut level = Level::load(info)?;
    level.apply_shaders(&install.shaders);
    Part::new(progress, LEVEL, 1).step();
    progress.check_cancelled()?;
    say(progress, "Loading meshes and textures");

    let mut textures = TextureTable::new(install);
    let has_water = level.ocean || !level.waters.is_empty();
    let ocean_normal = if has_water { textures.get(Some("OceanNormal"), TEX_FLAT_NORMAL) } else { TEX_FLAT_NORMAL };
    let visible: Vec<usize> = (0..level.objects.len()).filter(|&i| level.objects[i].family != ShaderFamily::Hidden).collect();
    let mut names: Vec<&str> = visible.iter().map(|&i| level.objects[i].mesh.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    // Two names can lead to one file; it is read once and shared.
    let mut slot_of_path: HashMap<&Path, usize> = HashMap::new();
    let mut slot_of_name: HashMap<&str, usize> = HashMap::new();
    let mut jobs = Vec::new();
    let mut missing_meshes = 0;
    for name in names {
        if name == flames::CARD || name == PORTAL_CARD {
            continue;
        }
        let Some(path) = install.mesh_path(name) else {
            missing_meshes += 1;
            continue;
        };
        let slot = *slot_of_path.entry(path).or_insert_with(|| {
            jobs.push(Job::Mesh(name, path));
            jobs.len() - 1
        });
        slot_of_name.insert(name, slot);
    }
    let mesh_jobs = jobs.len();
    let object_textures: Vec<[TexId; 6]> = visible
        .iter()
        .map(|&i| {
            let p = &level.objects[i].params;
            // `NO_UV` shaders read no texture, whatever the material names.
            let diffuse1 = p.diffuse1.as_deref().filter(|_| !p.defines.is_some_and(|d| d.no_uv));
            [
                textures.get(diffuse1, TEX_WHITE),
                textures.get(p.diffuse2.as_deref(), TEX_WHITE),
                textures.get(p.normal.as_deref(), TEX_FLAT_NORMAL),
                textures.get(p.light.as_deref(), TEX_WHITE),
                textures.get(p.cham_tex.as_deref(), TEX_WHITE),
                textures.get(p.noise.as_deref(), TEX_BLACK),
            ]
        })
        .collect();
    jobs.extend(texture_jobs(&textures, 0));
    let part = Part::new(progress, FILES, jobs.len());
    let loaded = run_jobs(&jobs, packed, progress, &|| part.step())?;

    let mut meshes = Vec::new();
    let mut uploads = Vec::new();
    // Job index -> index into `meshes`, for the ones that hold triangles.
    let mut mesh_of_slot: Vec<Option<usize>> = vec![None; mesh_jobs];
    for (slot, l) in loaded.into_iter().enumerate() {
        match l {
            Loaded::Mesh(Ok(m)) if m.indices.is_empty() => {}
            Loaded::Mesh(Ok(m)) => {
                mesh_of_slot[slot] = Some(meshes.len());
                meshes.push(m);
            }
            Loaded::Mesh(Err(e)) => {
                eprintln!("{e:#}");
                missing_meshes += 1;
            }
            Loaded::Texture(id, upload) => uploads.push((id, upload)),
        }
    }
    let card = visible.iter().any(|&i| level.objects[i].mesh == flames::CARD).then(|| {
        meshes.push(flame_card());
        meshes.len() - 1
    });
    let portal = visible.iter().any(|&i| level.objects[i].mesh == PORTAL_CARD).then(|| {
        meshes.push(portal_card());
        meshes.len() - 1
    });
    let objects = visible
        .iter()
        .zip(object_textures)
        .filter_map(|(&i, tex)| {
            if level.objects[i].mesh == flames::CARD {
                return Some((i, card?, tex));
            }
            if level.objects[i].mesh == PORTAL_CARD {
                return Some((i, portal?, tex));
            }
            let slot = *slot_of_name.get(level.objects[i].mesh.as_str())?;
            Some((i, mesh_of_slot[slot]?, tex))
        })
        .collect();
    drop(jobs);
    Ok(Placed { objects, level, textures, uploads, meshes, ocean_normal, missing_meshes })
}

/// An object with its light, and its geometry when it is drawn as terrain.
struct Lit {
    data: ObjectData,
    piece: Option<(u8, Vec<TerrainVertex>)>,
}

fn light_object(level: &Level, baked: Option<&BakedLevel>, meshes: &[MeshData], (i, mesh, textures): (usize, usize, [TexId; 6])) -> Lit {
    let o = &level.objects[i];
    let md = &meshes[mesh];
    let light = baked
        .and_then(|b| b.object_lights.get(&o.guid))
        .filter(|_| o.guid != 0)
        .and_then(|l| expand_light(l, md));
    let is_baked = light.is_some();
    let light = light.unwrap_or_else(|| vec![DEFAULT_LIGHT; md.vertices.len()]);
    let (world_min, world_max) = transform_aabb(o.transform, md.bbox_min, md.bbox_max);
    let piece = o.terrain_material.map(|m| (m, terrain_vertices(o.transform, md, &light, m)));
    Lit {
        data: ObjectData {
            object: i,
            mesh,
            light: if piece.is_some() { Vec::new() } else { light },
            baked: is_baked,
            textures,
            world_min,
            world_max,
            terrain: piece.is_some(),
        },
        piece,
    }
}

fn make_layer(level: &Level, textures: &mut TextureTable, material: u8, indices: Vec<u32>) -> TerrainLayer {
    let mut def = terrain::builtin(material);
    // The level's colour tints the engine's own; most levels leave it at (1, 1, 1).
    if let Some(m) = level.terrain_materials.get(&material) {
        def.color *= m.base_color;
    }
    let tex = [
        textures.get(Some(def.top), TEX_FLAT_NORMAL),
        textures.get(Some(def.side), TEX_FLAT_NORMAL),
        textures.get(Some(def.mask), TEX_WHITE),
    ];
    TerrainLayer { material, def, indices, textures: tex }
}

/// Puts the placed objects and the baked file together.
fn assemble(
    placed: Placed,
    (mut baked, clouds): (Option<BakedLevel>, Option<CloudVolume>),
    packed: ktx::Packed,
    progress: &Progress,
) -> Result<SceneData> {
    let Placed { level, mut textures, mut uploads, meshes, objects: refs, ocean_normal, missing_meshes } = placed;
    let terrain = baked.as_mut().and_then(|b| b.terrain.take());
    let lit = par::map(refs.len(), progress, &|| {}, |i| light_object(&level, baked.as_ref(), &meshes, refs[i]))?;
    drop(baked);

    // Points used to frame the level; outliers are trimmed below.
    let mut frame_points: Vec<Vec3> = lit
        .iter()
        .filter(|l| level.objects[l.data.object].enabled)
        .map(|l| (l.data.world_min + l.data.world_max) * 0.5)
        .collect();
    let first_new = textures.entries.len();
    let mut terrain = terrain.map(|t| {
        let mut used = vec![false; t.vertices.len()];
        for &i in t.terrain.iter().flat_map(|r| &r.indices) {
            if let Some(u) = used.get_mut(i as usize) {
                *u = true;
            }
        }
        frame_points.extend(t.vertices.iter().zip(&used).filter(|(_, u)| **u).step_by(16).map(|(v, _)| Vec3::from(v.position)));
        TerrainData {
            layers: t.terrain.into_iter().map(|r| make_layer(&level, &mut textures, r.material, r.indices)).collect(),
            vertices: t.vertices,
            cloud_indices: t.clouds,
            pieces: Vec::new(),
        }
    });
    let mut objects = Vec::with_capacity(lit.len());
    for Lit { data, piece } in lit {
        if let Some((material, vertices)) = piece {
            let t = terrain.get_or_insert_with(|| TerrainData {
                vertices: Vec::new(),
                layers: Vec::new(),
                cloud_indices: Vec::new(),
                pieces: Vec::new(),
            });
            let layer = match t.layers.iter().position(|l| l.material == material) {
                Some(l) => l,
                None => {
                    t.layers.push(make_layer(&level, &mut textures, material, Vec::new()));
                    t.layers.len() - 1
                }
            };
            let base = t.vertices.len() as u32;
            t.vertices.extend(vertices);
            t.pieces.push(TerrainPiece {
                object: objects.len(),
                layer,
                indices: meshes[data.mesh].indices.iter().map(|i| i + base).collect(),
            });
        }
        objects.push(data);
    }
    let (bounds_min, bounds_max) = trimmed_bounds(&frame_points);

    // The terrain's own textures, known only now.
    let jobs: Vec<Job> = texture_jobs(&textures, first_new).collect();
    for l in run_jobs(&jobs, packed, progress, &|| {})? {
        if let Loaded::Texture(id, upload) = l {
            uploads.push((id, upload));
        }
    }
    drop(jobs);

    let mut slots: Vec<Option<Upload>> = textures.entries.iter().map(|_| None).collect();
    slots[TEX_WHITE] = Some(solid([255, 255, 255, 255], true));
    slots[TEX_FLAT_NORMAL] = Some(solid([128, 128, 255, 255], false));
    slots[TEX_BLACK] = Some(solid([0, 0, 0, 255], true));
    for (id, upload) in uploads {
        match upload {
            Ok(u) => slots[id] = Some(u),
            Err(e) => eprintln!("texture {}: {e:#}", textures.entries[id].0),
        }
    }
    let mut missing_textures = 0;
    let textures = textures
        .entries
        .into_iter()
        .zip(slots)
        .map(|((name, _), slot)| TextureData {
            name,
            upload: slot.unwrap_or_else(|| {
                missing_textures += 1;
                solid([200, 200, 200, 255], true)
            }),
        })
        .collect();
    let plants = terrain.as_ref().and_then(|t| {
        Meadow::new(&level.plants, &t.vertices, t.layers.iter().map(|l| (l.material, l.def.color, &l.indices[..])))
    });
    let light = LightField::new(terrain.as_ref(), &objects, &meshes, |o| {
        let placed = &level.objects[objects[o].object];
        placed.enabled.then_some(placed.transform)
    });
    progress.done.store(TOTAL, Ordering::Relaxed);
    Ok(SceneData {
        light: std::sync::Arc::new(light),
        level,
        terrain,
        meshes,
        objects,
        textures,
        plants: plants.map(std::sync::Arc::new),
        clouds,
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

    #[test]
    fn large_textures_shrink_only_where_they_must_be_unpacked() {
        let (pc, none) = (ktx::Packed { bc: true, etc2: false }, ktx::Packed::default());
        let of = |size: u32| {
            let levels = (0..=size.ilog2()).map(|l| vec![0; ktx::level_size(ktx::Codec::Bc7, size >> l, size >> l) as usize]).collect();
            ktx::KtxImage { width: size, height: size, codec: ktx::Codec::Bc7, srgb: false, levels }
        };
        assert_eq!(texture_for(of(1024), pc).unwrap().width, 1024);
        let small = texture_for(of(1024), none).unwrap();
        assert_eq!((small.width, small.levels.len(), small.format), (512, 10, wgpu::TextureFormat::Rgba8Unorm));
        assert_eq!(texture_for(of(512), none).unwrap().width, 512);
    }
}

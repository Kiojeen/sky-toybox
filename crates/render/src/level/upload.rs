//! A level's copy on the GPU: one vertex and one index buffer for all placed meshes, one pair
//! for the terrain, per-object data, and the list of draws with their world boxes.

use anyhow::Result;
use glam::{Mat4, UVec3, Vec3, Vec4};
use std::collections::HashMap;
use std::ops::Range;

use data::game::level::{Blend, MaterialParams, PlacedObject, ShaderFamily, Special};
use data::game::terrain::{self, TerrainKind};

use super::LevelRenderer;
use super::clouds::CloudVolume;
use super::frame::{self, CLOUD_DENSITY, CLOUD_NOISE, CloudParams, LayerGpu, ObjectGpu};
use super::plants::GpuMeadow;
use super::scene::{self, SceneData};
use super::textures::{self, Textures};

/// The open ocean's transform scales a unit quad by 10000 (Sky.exe).
const OCEAN_HALF_SIZE: f32 = 5000.0;
/// Terrain triangles per draw: small enough to skip what is out of view, big enough to keep the
/// number of draws low.
const TERRAIN_DRAW_TRIANGLES: usize = 4096;
/// Bit of `ObjectGpu::info[1]` and `LayerGpu::info[0]`.
const FLAG_SELECTED: u32 = 1;

pub(super) struct DrawItem {
    /// Index into [`SceneData::objects`].
    pub object: usize,
    /// Byte ranges in the vertex and light buffers.
    pub vertices: Range<u64>,
    pub light: Range<u64>,
    pub indices: Range<u32>,
    pub bind_group: usize,
    pub family: ShaderFamily,
    pub enabled: bool,
    pub is_cloud: bool,
    pub center: Vec3,
    pub min: Vec3,
    pub max: Vec3,
    /// The mesh's own bounds, to place `min`/`max` again when the object moves.
    pub local: (Vec3, Vec3),
}

pub(super) struct TerrainDraw {
    pub indices: Range<u32>,
    /// Index into [`TerrainData::layers`](scene::TerrainData::layers).
    pub layer: usize,
    /// Entry of the layer storage buffer, passed as the instance index.
    pub entry: u32,
    pub kind: TerrainKind,
    /// Index into [`GpuScene::terrain_groups`].
    pub bind_group: usize,
    /// For a terrain-material Beamo: its scene object, so it can be hidden and culled like one.
    pub object: Option<usize>,
    pub min: Vec3,
    pub max: Vec3,
}

/// What it takes to move a terrain-material Beamo after its vertices were baked.
struct Piece {
    draw: usize,
    /// From where the level has it back to the mesh's own space.
    unplaced: Mat4,
    placed: Mat4,
    local: (Vec3, Vec3),
}

pub(super) struct CloudGpu {
    pub bind_group: wgpu::BindGroup,
    pub params: CloudParams,
    pub params_buf: wgpu::Buffer,
}

pub(super) struct GpuScene {
    pub mesh_vertices: wgpu::Buffer,
    pub mesh_indices: wgpu::Buffer,
    pub lights: wgpu::Buffer,
    objects_buf: wgpu::Buffer,
    object_data: Vec<ObjectGpu>,
    layers_buf: wgpu::Buffer,
    layer_data: Vec<LayerGpu>,
    pub draws: Vec<DrawItem>,
    /// Scene object -> index into `draws`.
    draw_of: HashMap<usize, usize>,
    /// Scene object -> its terrain piece.
    pieces: HashMap<usize, Piece>,
    pub tex_groups: Vec<wgpu::BindGroup>,
    /// Vertices and indices.
    pub terrain_buffers: Option<(wgpu::Buffer, wgpu::Buffer)>,
    pub terrain_groups: Vec<wgpu::BindGroup>,
    pub terrain_draws: Vec<TerrainDraw>,
    /// Number of terrain layers; hiding "layer" `layer_count` hides the clouds.
    pub layer_count: usize,
    pub plants: Option<GpuMeadow>,
    pub clouds: Option<CloudGpu>,
    pub water: Option<(wgpu::Buffer, u32)>,
    /// Some of the water is clear, so it reflects the screen (ooze does not).
    pub clear_water: bool,
    pub water_bg: wgpu::BindGroup,
    pub frame_bg: wgpu::BindGroup,
    selected: Vec<usize>,
    /// Flames, which light what is around them: the draw, and one flame's box in its own space.
    pub flames: Vec<(usize, Vec3, Vec3)>,
}

impl GpuScene {
    /// Highlights exactly the objects in `selected`.
    pub fn select(&mut self, queue: &wgpu::Queue, selected: &[usize]) {
        if self.selected == selected {
            return;
        }
        let before = std::mem::replace(&mut self.selected, selected.to_vec());
        for &i in before.iter().chain(selected) {
            let flag = if selected.contains(&i) { FLAG_SELECTED } else { 0 };
            if let Some(o) = self.object_data.get_mut(i) {
                o.info[1] = (o.info[1] & !FLAG_SELECTED) | flag;
                write_entry(queue, &self.objects_buf, i, o);
            }
            if let Some(p) = self.pieces.get(&i) {
                let entry = self.terrain_draws[p.draw].entry as usize;
                self.layer_data[entry].info[0] = flag;
                write_entry(queue, &self.layers_buf, entry, &self.layer_data[entry]);
            }
        }
    }

    pub fn move_object(&mut self, queue: &wgpu::Queue, object: usize, model: Mat4) {
        let Some(o) = self.object_data.get_mut(object) else {
            return;
        };
        if Mat4::from_cols_array_2d(&o.model) == model {
            return;
        }
        o.model = model.to_cols_array_2d();
        write_entry(queue, &self.objects_buf, object, o);
        if let Some(d) = self.draw_of.get(&object).map(|&i| &mut self.draws[i]) {
            (d.min, d.max) = scene::transform_aabb(model, d.local.0, d.local.1);
            d.center = (d.min + d.max) * 0.5;
        }
        if let Some(p) = self.pieces.get(&object) {
            let d = &mut self.terrain_draws[p.draw];
            (d.min, d.max) = scene::transform_aabb(model, p.local.0, p.local.1);
            let moved = if model == p.placed { Mat4::IDENTITY } else { model * p.unplaced };
            let entry = d.entry as usize;
            self.layer_data[entry].moved = moved.to_cols_array_2d();
            write_entry(queue, &self.layers_buf, entry, &self.layer_data[entry]);
        }
    }
}

fn write_entry<T: bytemuck::Pod>(queue: &wgpu::Queue, buffer: &wgpu::Buffer, index: usize, value: &T) {
    queue.write_buffer(buffer, (index * std::mem::size_of::<T>()) as u64, bytemuck::bytes_of(value));
}

/// Fills GPU buffers without an extra copy in between.
struct Buffers<'a>(&'a wgpu::Device);

impl Buffers<'_> {
    /// A buffer holding `parts` one after the other (never empty: GPU buffers cannot be).
    fn joined<'p>(&self, label: &str, usage: wgpu::BufferUsages, parts: impl Iterator<Item = &'p [u8]> + Clone) -> Result<wgpu::Buffer> {
        let len: usize = parts.clone().map(<[u8]>::len).sum();
        let size = (len as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT).max(256);
        if size > self.0.limits().max_buffer_size {
            anyhow::bail!("the level's {label} need {} MB, more than the GPU takes in one piece", size >> 20);
        }
        let buffer = self.0.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: true });
        {
            let mut view = buffer.slice(..).get_mapped_range_mut().map_err(|e| anyhow::anyhow!("mapping {label}: {e:?}"))?;
            let mut at = 0;
            for p in parts {
                view.slice(at..at + p.len()).copy_from_slice(p);
                at += p.len();
            }
        }
        buffer.unmap();
        Ok(buffer)
    }

    fn of<T: bytemuck::Pod>(&self, label: &str, usage: wgpu::BufferUsages, data: &[T]) -> Result<wgpu::Buffer> {
        self.joined(label, usage, std::iter::once(bytemuck::cast_slice(data)))
    }
}

impl LevelRenderer {
    /// Puts a loaded level on the GPU, replacing the one before it.
    pub fn upload_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &SceneData) -> Result<()> {
        // The old level goes first: both may not fit.
        self.scene = None;
        let textures = Textures::upload(device, queue, scene);
        self.scene = Some(self.on_gpu(device, queue, scene, &textures)?);
        self.restart();
        Ok(())
    }

    /// Things drawn with the level, or without one, that come and go while it stays. They
    /// replace the ones before. A texture without levels is the one that last came under the
    /// same name, so only new ones are uploaded.
    pub fn set_guests(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, guests: Option<&SceneData>) -> Result<()> {
        let Some(scene) = guests else {
            (self.guests, self.guest_textures) = (None, HashMap::new());
            return Ok(());
        };
        let textures = Textures::update(device, queue, scene, &mut self.guest_textures);
        self.guests = Some(self.on_gpu(device, queue, scene, &textures)?);
        Ok(())
    }

    fn on_gpu(&self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &SceneData, textures: &Textures) -> Result<GpuScene> {
        use wgpu::BufferUsages as U;
        let make = Buffers(device);

        let bytes = |m: &scene::MeshData| std::mem::size_of_val(&m.vertices[..]) as u64;
        let (mut vertex_at, mut index_at, mut light_at) = (0u64, 0u32, 0u64);
        let mut mesh_ranges = Vec::with_capacity(scene.meshes.len());
        for m in &scene.meshes {
            let (v, i) = (vertex_at, index_at);
            vertex_at += bytes(m);
            index_at += m.indices.len() as u32;
            mesh_ranges.push((v..vertex_at, i..index_at));
        }
        let mut tex_groups = Vec::new();
        let mut group_index: HashMap<[usize; 6], usize> = HashMap::new();
        let mut object_data = Vec::with_capacity(scene.objects.len());
        let mut draws = Vec::with_capacity(scene.objects.len());
        for (i, o) in scene.objects.iter().enumerate() {
            let placed = &scene.level.objects[o.object];
            let (object, family) = material(placed, textures.masks(&o.textures));
            object_data.push(object);
            let light_start = light_at;
            light_at += std::mem::size_of_val(&o.light[..]) as u64;
            // Faded out altogether: a light or an effect that a script of the game brings in.
            let faded = matches!(family, ShaderFamily::Translucent | ShaderFamily::Glow) && placed.params.alpha_fade >= 1.0;
            if o.terrain || o.light.is_empty() || faded {
                continue;
            }
            let bind_group = *group_index.entry(o.textures).or_insert_with(|| {
                tex_groups.push(textures.group(device, "object textures", &self.layouts.mesh_tex, &o.textures));
                tex_groups.len() - 1
            });
            let mesh = &scene.meshes[o.mesh];
            let (vertices, indices) = mesh_ranges[o.mesh].clone();
            draws.push(DrawItem {
                object: i,
                vertices,
                light: light_start..light_at,
                indices,
                bind_group,
                family,
                enabled: placed.enabled,
                is_cloud: placed.is_cloud,
                center: (o.world_min + o.world_max) * 0.5,
                min: o.world_min,
                max: o.world_max,
                local: (mesh.bbox_min, mesh.bbox_max),
            });
        }
        let burns = |d: &DrawItem| matches!(scene.level.objects[scene.objects[d.object].object].params.special, Some(Special::Flame { .. }));
        let single = |(i, d): (usize, &DrawItem)| {
            let mesh = &scene.meshes[scene.objects[d.object].mesh];
            single_flames(mesh.vertices.iter().map(|v| Vec3::from(v.position))).into_iter().map(move |(lo, hi)| (i, lo, hi))
        };
        let flames = draws.iter().enumerate().filter(|(_, d)| burns(d)).flat_map(single).collect();
        let terrain = Terrain::new(scene, textures);
        let layers_buf = make.of("terrain layers", U::STORAGE | U::COPY_DST, &terrain.layers)?;
        let objects_buf = make.of("objects", U::STORAGE | U::COPY_DST, &object_data)?;
        let terrain_buffers = match &scene.terrain {
            Some(t) => Some((
                make.of("terrain vertices", U::VERTEX, &t.vertices)?,
                make.joined("terrain indices", U::INDEX, terrain.indices.iter().map(|i| bytemuck::cast_slice(i)))?,
            )),
            None => None,
        };
        let (water_verts, clear_water) = water_surfaces(scene);
        Ok(GpuScene {
            mesh_vertices: make.joined("mesh vertices", U::VERTEX, scene.meshes.iter().map(|m| bytemuck::cast_slice(&m.vertices)))?,
            mesh_indices: make.joined("mesh indices", U::INDEX, scene.meshes.iter().map(|m| bytemuck::cast_slice(&m.indices)))?,
            lights: make.joined("baked light", U::VERTEX, scene.objects.iter().map(|o| bytemuck::cast_slice(&o.light)))?,
            frame_bg: frame::bind_group(device, &self.layouts.frame, &self.frame_buf, &self.sampler, &objects_buf, &layers_buf, &self.lum_last_view),
            objects_buf,
            object_data,
            layers_buf,
            layer_data: terrain.layers,
            draw_of: draws.iter().enumerate().map(|(i, d)| (d.object, i)).collect(),
            draws,
            pieces: terrain.pieces,
            tex_groups,
            terrain_buffers,
            terrain_groups: terrain
                .groups
                .iter()
                .map(|ids| textures.group(device, "terrain textures", &self.layouts.terrain_tex, ids))
                .collect(),
            terrain_draws: terrain.draws,
            layer_count: scene.terrain.as_ref().map_or(0, |t| t.layers.len()),
            plants: scene.plants.clone().map(GpuMeadow::new),
            clouds: match &scene.clouds {
                Some(c) => Some(self.upload_clouds(device, queue, c)?),
                None => None,
            },
            water: match &water_verts[..] {
                [] => None,
                v => Some((make.of("water", U::VERTEX, v)?, v.len() as u32)),
            },
            clear_water,
            water_bg: textures.group(device, "water textures", &self.layouts.water_tex, &[scene.ocean_normal]),
            selected: Vec::new(),
            flames,
        })
    }

    fn upload_clouds(&self, device: &wgpu::Device, queue: &wgpu::Queue, c: &CloudVolume) -> Result<CloudGpu> {
        use wgpu::TextureFormat as F;
        let volume = |label: &str, format, dims, data: &[u8]| textures::texture_3d(device, queue, label, format, dims, data);
        let size = c.dims.as_vec3() * c.voxel;
        let params = CloudParams {
            origin: c.origin.extend(c.voxel).to_array(),
            size: size.extend(c.light_voxel()).to_array(),
            wind: [0.0, 0.0, 0.0, CLOUD_NOISE],
            mat: [1.0, 1.0, 1.0, CLOUD_DENSITY],
            trace: [0.0; 4],
        };
        let params_buf = Buffers(device).of("cloud params", wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, &[params])?;
        let sdf = volume("cloud sdf", F::R16Float, c.dims, bytemuck::cast_slice(&c.sdf));
        let light0 = volume("cloud light0", F::Rgba8Unorm, c.light_dims, bytemuck::cast_slice(&c.light0));
        let light1 = volume("cloud light1", F::Rgba8Unorm, c.light_dims, bytemuck::cast_slice(&c.light1));
        let noise = match &c.noise {
            Some((n, data)) => volume("cloud noise", F::R8Unorm, UVec3::splat(*n), data),
            None => volume("cloud noise", F::R8Unorm, UVec3::splat(textures::NOISE_SIZE), &textures::stand_in_noise()),
        };
        use wgpu::BindingResource as R;
        let entries = [
            R::TextureView(&sdf),
            R::TextureView(&noise),
            R::TextureView(&light0),
            R::TextureView(&light1),
            R::Sampler(&self.clamp_sampler),
            R::Sampler(&self.repeat_sampler),
            params_buf.as_entire_binding(),
        ];
        let entries: Vec<_> = (0..).zip(entries).map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource }).collect();
        let bind_group =
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("clouds"), layout: &self.layouts.clouds, entries: &entries });
        Ok(CloudGpu { bind_group, params, params_buf })
    }
}

/// How an object is shaded, and the family it is drawn with. `masks`: its single-channel
/// textures.
fn material(placed: &PlacedObject, masks: u32) -> (ObjectGpu, ShaderFamily) {
    let p = &placed.params;
    let unlit = placed.shader.starts_with("Unlit") || placed.shader == "Anni4Light";
    // Sky.exe's Unlit*Alpha* shaders blend by alpha (they are not additive): draw them as unlit
    // translucent surfaces.
    let unlit_alpha = placed.family == ShaderFamily::Glow && unlit && !placed.shader.contains("Point");
    // Unlit*AlphaTest: u_diffuseColor * texture, cut out below 0.5, no lighting.
    let unlit_cutout = placed.family == ShaderFamily::Cutout && unlit;
    let blends = matches!(placed.family, ShaderFamily::Translucent | ShaderFamily::Glow);
    let mut tint = p.color.unwrap_or(Vec4::ONE).max(Vec4::ZERO);
    if tint.max_element() <= 0.0 {
        tint = Vec4::ONE;
    }
    // The shaders built with `COLOR_UNIFORM` multiply their colour by u_diffuseColor; the level
    // editor gives the others one too, and they do not read it. Without the game's list of shaders
    // the name says: the alpha card shaders (LitAlphaColor, UnlitAlphaColor...) read it, the plain
    // and the two-texture ones do not.
    let ignores_colour = matches!(placed.shader.as_str(), "LitAlpha" | "UnlitAlpha" | "LitAlphaDual" | "UnlitAlphaDual");
    let coloured = match p.defines {
        Some(d) => d.colour,
        None => (blends || unlit_cutout) && !ignores_colour,
    };
    if p.color.is_none()
        && let Some(c) = p.diffuse_color
        && coloured
    {
        tint = c.truncate().max(Vec3::ZERO).extend(1.0);
    }
    if !blends {
        tint.w = 1.0;
    }
    // DarkStone (the dark plants and rocks): albedo is (0.28, 0.37, 0.39) * u_diffuseColor * 0.3,
    // from its fragment shader.
    if placed.shader.to_ascii_lowercase().contains("darkstone") {
        let c = p.diffuse_color.map(|c| c.truncate()).unwrap_or(Vec3::ONE);
        tint = (c * Vec3::new(0.28, 0.37, 0.39) * 0.3).extend(1.0);
    }
    let shaded_as = if unlit_alpha || unlit_cutout { ShaderFamily::Unlit } else { placed.family };
    // The game's see-through shaders are one family: `[Unl|L]itAlpha...` and the light beams.
    let see_through = placed.shader.starts_with("LitAlpha") || unlit_alpha;
    let kind = match placed.shader.as_str() {
        "CloudCard" => 1,
        s if blends && see_through => 2 + u32::from(s.ends_with("Dual")),
        _ => 0,
    };
    // `SELF_LIT` shaders let bright parts glow. Those of `Mesh.frag` also make the vertices marked
    // as glowing shine, in their own colour, and scale it all by u_glowIntensity (0 meaning 1).
    let self_lit = p.defines.map_or(blends && see_through, |d| d.self_lit);
    let mesh_glow = p.defines.is_some_and(|d| d.mesh);
    let intensity = if mesh_glow && p.glow_intensity != 0.0 { p.glow_intensity.max(0.0) } else { 1.0 };
    let dazzle = p.defines.is_some_and(|d| d.dazzle);
    let flags = if self_lit { FLAG_SELF_LIT } else { 0 } | if mesh_glow { FLAG_MESH_GLOW } else { 0 } | if dazzle { FLAG_CHAM } else { 0 };
    let mut object = ObjectGpu {
        model: placed.transform.to_cols_array_2d(),
        params: [p.diffuse1_scale, p.normal_scale, p.diffuse2_offset.x, p.diffuse2_offset.y],
        tint: tint.to_array(),
        info: [family_code(shaded_as), flags, kind, masks],
        anim: [p.uv_scroll.x, p.uv_scroll.y, 1.0 - p.alpha_fade, 0.0],
        fade: {
            let far = p.fading.unwrap_or_default();
            [p.scatter, p.softness.map_or(0.0, |s| 1.0 + s), far.x, far.y]
        },
        glow: [p.self_lit.x, p.self_lit.y * intensity, p.self_lit.z, p.beam_fade.unwrap_or(0.0)],
        uv: [1.0 + p.uv_scale.x, 1.0 + p.uv_scale.y, p.uv_offset.x, p.uv_offset.y],
        uv2: [p.uv_offset2.x, p.uv_offset2.y, p.uv_scroll2.x, p.uv_scroll2.y],
        shine: p.glow_colour.extend(p.glow_adapt * intensity).to_array(),
        cham: (p.cham_colour * (1.0 + 7.0 * p.cham_gain)).extend(p.cham_amount).to_array(),
        cham_tex: [1.0 + p.cham_tex_intensity, 0.0, 0.0, 0.0],
    };
    let family = if unlit_alpha { ShaderFamily::Translucent } else { placed.family };
    let family = special(&mut object, p, family, placed.mesh == data::game::flames::CARD);
    (object, family)
}

/// The game draws many flames at once: the boxes of those that stand apart.
fn single_flames(points: impl Iterator<Item = Vec3>) -> Vec<(Vec3, Vec3)> {
    const APART: f32 = 0.5;
    const MOST: usize = 64;
    let mut out: Vec<(Vec3, Vec3)> = Vec::new();
    for p in points {
        let near = |b: &&mut (Vec3, Vec3)| p.distance(p.clamp(b.0, b.1)) < APART;
        if let Some(b) = out.iter_mut().find(near) {
            *b = (b.0.min(p), b.1.max(p));
        } else if out.len() < MOST {
            out.push((p, p));
        }
    }
    out
}

/// `info.y` of an object whose colour has its opacity in it.
const FLAG_READY: u32 = 2;
/// `info.y` of an object whose bright parts glow (`SELF_LIT`).
const FLAG_SELF_LIT: u32 = 4;
/// `info.y` of an object drawn by the game's `Mesh.frag`, whose glow takes the glowing vertices.
const FLAG_MESH_GLOW: u32 = 8;
/// `info.y` of a `DAZZLECHAM` object, which turns into a picture of its own.
const FLAG_CHAM: u32 = 16;
/// `info.z` of a flame of the level's own, on a card that turns to the camera.
const FLAME_CARD: u32 = 15;

/// What only the running game says about a thing: an effect of its own, and how it blends.
fn special(o: &mut ObjectGpu, p: &MaterialParams, family: ShaderFamily, card: bool) -> ShaderFamily {
    // The numbers are those of `mesh.wgsl`.
    let kind = match p.special {
        None => None,
        Some(Special::Kid(d)) => {
            (o.glow, o.uv, o.fade) = (d.first.to_array(), d.second.to_array(), d.heart.to_array());
            o.uv2 = [d.shine.x, d.shine.y, d.grey, d.emission];
            o.anim[3] = f32::from(u8::from(d.attributes));
            Some(8)
        }
        Some(Special::Beam) => Some(9),
        Some(Special::Flame { outer, inner }) => {
            (o.glow, o.uv) = (outer.extend(0.0).to_array(), inner.extend(0.0).to_array());
            Some(if card { FLAME_CARD } else { 10 })
        }
        Some(Special::Aura) => Some(11),
        Some(Special::Portal { glow, edge, tile }) => {
            (o.glow, o.fade) = ([glow, edge, 0.0, 0.0], [tile[0], tile[1], tile[2], tile[3]]);
            Some(12)
        }
        Some(Special::Trail) => Some(13),
        Some(Special::Ember) => Some(14),
    };
    if let Some(k) = kind {
        o.info[2] = k;
    }
    let Some(blend) = p.blend else { return family };
    if matches!(blend, Blend::ReadyOver | Blend::ReadyAdd) {
        o.info[1] |= FLAG_READY;
    }
    if matches!(blend, Blend::Over | Blend::ReadyOver) { ShaderFamily::Translucent } else { ShaderFamily::Glow }
}

/// For exports: the colour and opacity an object is drawn with, whether it is unlit, and the
/// family it is drawn with.
pub(crate) fn object_look(placed: &PlacedObject) -> (Vec4, bool, ShaderFamily) {
    let (o, family) = material(placed, 0);
    let mut tint = Vec4::from(o.tint);
    tint.w *= o.anim[2];
    (tint, o.info[0] == family_code(ShaderFamily::Unlit), family)
}

fn family_code(f: ShaderFamily) -> u32 {
    match f {
        ShaderFamily::Lit => 0,
        ShaderFamily::Cutout => 1,
        ShaderFamily::Translucent => 2,
        ShaderFamily::Glow => 3,
        ShaderFamily::Unlit => 4,
        ShaderFamily::Spirit => 5,
        ShaderFamily::Hidden => 6,
    }
}

/// The terrain's draws, worked out before anything is uploaded.
#[derive(Default)]
struct Terrain<'a> {
    layers: Vec<LayerGpu>,
    /// The index buffer, in parts.
    indices: Vec<&'a [u32]>,
    draws: Vec<TerrainDraw>,
    /// Textures of each bind group; layer `i` uses group `i`.
    groups: Vec<[usize; 3]>,
    pieces: HashMap<usize, Piece>,
}

impl<'a> Terrain<'a> {
    fn new(scene: &'a SceneData, textures: &Textures) -> Self {
        let mut out = Self::default();
        let Some(t) = &scene.terrain else {
            return out;
        };
        let mut at = 0u32;
        let mut add = |indices: &mut Vec<&'a [u32]>, part: &'a [u32]| {
            indices.push(part);
            at += part.len() as u32;
            at - part.len() as u32
        };
        let spread = |start: u32, r: Range<u32>| start + r.start..start + r.end;
        for (i, layer) in t.layers.iter().enumerate() {
            let d = &layer.def;
            out.groups.push(layer.textures);
            out.layers.push(LayerGpu {
                color: d.color.extend(d.uv_scale).to_array(),
                pbr: [d.metalness, d.roughness, d.kind.index() as f32, layer.material as f32],
                info: [0, textures.masks(&layer.textures), 0, 0],
                moved: Mat4::IDENTITY.to_cols_array_2d(),
            });
            let start = add(&mut out.indices, &layer.indices);
            for (range, min, max) in scene::split_triangles(&t.vertices, &layer.indices, TERRAIN_DRAW_TRIANGLES) {
                out.draws.push(TerrainDraw {
                    indices: spread(start, range),
                    layer: i,
                    entry: i as u32,
                    kind: d.kind,
                    bind_group: i,
                    object: None,
                    min,
                    max,
                });
            }
        }
        for p in &t.pieces {
            let o = &scene.objects[p.object];
            let mesh = &scene.meshes[o.mesh];
            let placed = scene.level.objects[o.object].transform;
            let start = add(&mut out.indices, &p.indices);
            out.pieces.insert(p.object, Piece {
                draw: out.draws.len(),
                unplaced: if placed.determinant() != 0.0 { placed.inverse() } else { Mat4::IDENTITY },
                placed,
                local: (mesh.bbox_min, mesh.bbox_max),
            });
            out.draws.push(TerrainDraw {
                indices: start..start + p.indices.len() as u32,
                layer: p.layer,
                entry: out.layers.len() as u32,
                kind: t.layers[p.layer].def.kind,
                bind_group: p.layer,
                object: Some(p.object),
                min: o.world_min,
                max: o.world_max,
            });
            out.layers.push(out.layers[p.layer]);
        }
        // The cloud banks as plain surfaces, only for a level whose cloud volume is missing.
        if scene.clouds.is_none() && !t.cloud_indices.is_empty() {
            let def = terrain::builtin(80);
            let start = add(&mut out.indices, &t.cloud_indices);
            for (range, min, max) in scene::split_triangles(&t.vertices, &t.cloud_indices, TERRAIN_DRAW_TRIANGLES) {
                out.draws.push(TerrainDraw {
                    indices: spread(start, range),
                    layer: t.layers.len(),
                    entry: out.layers.len() as u32,
                    kind: TerrainKind::Cloud,
                    bind_group: out.groups.len(),
                    object: None,
                    min,
                    max,
                });
            }
            out.groups.push([scene::TEX_WHITE; 3]);
            out.layers.push(LayerGpu {
                color: def.color.extend(1.0).to_array(),
                pbr: [0.0, 1.0, TerrainKind::Cloud.index() as f32, 255.0],
                info: [0; 4],
                moved: Mat4::IDENTITY.to_cols_array_2d(),
            });
        }
        out
    }
}

/// Water surfaces and the open ocean as triangles (xyz, 1 for ooze, the way up), placed as Sky.exe's
/// ocean system places them: a Water volume is a unit box ([-0.5, 0.5] on each axis of its
/// transform) whose surface is the top face; the open ocean is a 10 km square at height 0 around
/// the world origin. Also whether any of it is clear.
fn water_surfaces(scene: &SceneData) -> (Vec<[f32; 8]>, bool) {
    let mut verts: Vec<[f32; 8]> = Vec::new();
    let mut quad = |origin: Vec3, x: Vec3, z: Vec3, ooze: bool| {
        let c = [origin - x - z, origin + x - z, origin + x + z, origin - x + z];
        let up = z.cross(x).normalize_or(Vec3::Y);
        verts.extend([0, 1, 2, 0, 2, 3].map(|i: usize| {
            let p = c[i];
            [p.x, p.y, p.z, if ooze { 1.0 } else { 0.0 }, up.x, up.y, up.z, 0.0]
        }));
    };
    let level = &scene.level;
    for w in &level.waters {
        let m = w.transform;
        let top = m.w_axis.truncate() + Vec3::Y * (0.5 * m.y_axis.y);
        quad(top, m.x_axis.truncate() * 0.5, m.z_axis.truncate() * 0.5, w.ooze);
    }
    if level.ocean {
        quad(Vec3::ZERO, Vec3::X * OCEAN_HALF_SIZE, Vec3::Z * OCEAN_HALF_SIZE, level.ooze_default);
    }
    let clear = verts.iter().any(|v| v[3] < 0.5);
    (verts, clear)
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::game::level::MaterialParams;

    fn placed(shader: &str) -> PlacedObject {
        let params = MaterialParams { diffuse_color: Some(Vec4::new(0.2, 0.4, 0.6, 0.0)), scatter: 1.0, ..MaterialParams::default() };
        PlacedObject {
            guid: 0,
            mesh: String::new(),
            shader: shader.into(),
            family: ShaderFamily::from_shader(shader),
            transform: Mat4::IDENTITY,
            params,
            enabled: true,
            is_cloud: false,
            terrain_material: None,
            beamo: false,
        }
    }

    /// Every shader the game draws beams and soft lights with, and what must not become one.
    #[test]
    fn lights_are_drawn_see_through() {
        for s in ["Anni4Light", "LitAlphaColor", "LitAlphaColorSoft", "LitAlphaFading", "UnlitAlphaColor", "UnlitAlphaColorSoft", "UnlitAlphaFading"] {
            let (o, family) = material(&placed(s), 0);
            assert_eq!((o.info[2], family), (2, ShaderFamily::Translucent), "{s}");
            assert_eq!((o.tint[2], o.fade[0]), (0.6, 1.0), "{s}");
        }
        for (s, kind) in [("LitAlpha", 2), ("UnlitAlpha", 2), ("LitAlphaDual", 3), ("UnlitAlphaDual", 3)] {
            let (o, _) = material(&placed(s), 0);
            assert_eq!((o.info[2], o.tint), (kind, [1.0; 4]), "{s} does not read its colour");
        }
        for s in ["MeshSh", "LitAlphaTest", "CloudCard"] {
            assert!(material(&placed(s), 0).0.info[2] < 2, "{s}");
        }
    }

    /// With the game's own switches, an opaque surface takes its colour and glows when its shader
    /// says so, whatever its name.
    #[test]
    fn the_shaders_switches_decide() {
        use data::game::shaders::Defines;
        let with = |shader: &str, defines: Defines| {
            let mut p = placed(shader);
            p.params.defines = Some(defines);
            p.params.self_lit = Vec3::new(0.5, 1.0, 0.0);
            p.params.glow_intensity = 2.0;
            p.params.cham_amount = 1.2;
            material(&p, 0).0
        };
        let sl = with("MeshSl", Defines { colour: true, self_lit: true, mesh: true, ..Defines::default() });
        assert_eq!(sl.tint[..3], [0.2, 0.4, 0.6]);
        assert_eq!(sl.info[1] & (FLAG_SELF_LIT | FLAG_MESH_GLOW | FLAG_CHAM), FLAG_SELF_LIT | FLAG_MESH_GLOW);
        assert_eq!(sl.glow[1], 2.0, "u_glowIntensity scales the glow of Mesh.frag");
        let plain = with("Mesh", Defines { mesh: true, ..Defines::default() });
        assert_eq!((plain.tint, plain.info[1] & FLAG_SELF_LIT), ([1.0; 4], 0));
        let lit = with("DirectionalLighting", Defines { self_lit: true, ..Defines::default() });
        assert_eq!((lit.info[1] & FLAG_MESH_GLOW, lit.glow[1]), (0, 1.0), "no glowing vertices, no intensity");
        let cham = with("ChamAlpha", Defines { dazzle: true, ..Defines::default() });
        assert_eq!((cham.info[1] & FLAG_CHAM, cham.cham[3]), (FLAG_CHAM, 1.2));
    }

    #[test]
    fn flames_drawn_together_are_told_apart() {
        let flame = |x: f32| [Vec3::new(x, 0.0, 0.0), Vec3::new(x + 0.1, 0.4, 0.0)];
        let all = single_flames([flame(0.0), flame(3.0), flame(6.0)].into_iter().flatten());
        assert_eq!(all.len(), 3);
        assert_eq!(all[1], (Vec3::new(3.0, 0.0, 0.0), Vec3::new(3.1, 0.4, 0.0)));
    }
}

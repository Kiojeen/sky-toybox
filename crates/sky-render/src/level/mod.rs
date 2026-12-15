//! The level renderer: draws a Sky level the way the game does.
//!
//! [`scene::load`] reads a level on a background thread into upload-ready
//! [`scene::SceneData`]; [`LevelRenderer::upload_scene`] puts it on the GPU.
//! A frame is then drawn either on its own ([`LevelRenderer::render`], into
//! the renderer's own sRGB output, as Sky Map Loader shows it) or into a host
//! app's colour + depth target ([`LevelRenderer::render_into`], as Sky Kid
//! Studio uses it to put the level behind and around its own content).
//!
//! Frame structure (HDR, reverse-Z, infinite far plane like the game):
//! 1. terrain depth pre-pass, then one blended draw per terrain material layer;
//! 2. baked cloud banks, opaque placed objects, water;
//! 3. atmosphere composite (the game's `FogUpsample` scattering) incl. the sky;
//! 4. blended objects (translucent, glow, spirit) which fog themselves;
//! 5. luminance measurement + adaptation, tonemap into an sRGB texture;
//! 6. ([`LevelRenderer::render_into`] only) the tonemapped colour and the depth,
//!    converted to the host's projection and units, are written into the
//!    host's targets, which the host then draws over with depth testing.

pub mod scene;

use anyhow::{Context, Result};
use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

use sky_data::game::env::Derived;
use sky_data::game::level::ShaderFamily;
use sky_data::game::terrain::TerrainKind;

use scene::{MeshVertex, SceneData};

pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const LUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const LUM_SIZE: u32 = 64;
const EARTH_RADIUS: f32 = 6_360_000.0;
/// The open ocean's transform scales a unit quad by 10000 (Sky.exe).
const OCEAN_HALF_SIZE: f32 = 5000.0;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_color: [f32; 4],
    atmo_sun: [f32; 4],
    skybox_color: [f32; 4],
    fog: [f32; 4],
    point_light: [f32; 4],
    earth: [f32; 4],
    tints: [[f32; 4]; 5],
    viewport: [f32; 4],
    misc: [f32; 4],
    sun: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ObjectGpu {
    model: [[f32; 4]; 4],
    params: [f32; 4],
    tint: [f32; 4],
    info: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LayerGpu {
    color: [f32; 4],
    pbr: [f32; 4],
}

/// What the viewer wants drawn this frame.
pub struct FrameInput<'a> {
    pub view: Mat4,
    pub proj: Mat4,
    pub eye: Vec3,
    pub env: &'a Derived,
    pub atmosphere_density: f32,
    /// EnvNode `sunSize` and `sunInt` (`u_sunSizeIntMoonPhase.xy`).
    pub sun_size: f32,
    pub sun_intensity: f32,
    pub fog_density: f32,
    pub fog_height: f32,
    pub time: f32,
    /// Seconds since the previous frame (for exposure adaptation).
    pub dt: f32,
    /// Linear exposure multiplier (level exposure x user EV).
    pub exposure: f32,
    pub fog: bool,
    pub show_disabled: bool,
    pub show_clouds: bool,
    pub show_water: bool,
    pub show_terrain: bool,
    /// Per scene object ([`scene::SceneData::objects`]): hidden by the user.
    pub hidden: &'a [bool],
    /// Per terrain layer ([`scene::TerrainData::layers`]): hidden by the user;
    /// one more entry after the layers stands for the cloud banks
    /// ([`scene::TerrainData::cloud_indices`]). Shorter (or empty) means the
    /// rest are shown.
    pub hidden_layers: &'a [bool],
    /// Scene objects to highlight.
    pub selected: &'a [usize],
}

struct Targets {
    width: u32,
    height: u32,
    hdr_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    hdr2_view: wgpu::TextureView,
    lum_view: wgpu::TextureView,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    atmosphere_bg: wgpu::BindGroup,
    luminance_bg: wgpu::BindGroup,
    tonemap_bg: wgpu::BindGroup,
}

struct DrawItem {
    object: usize,
    vertex_offset: u64,
    vertex_size: u64,
    light_offset: u64,
    light_size: u64,
    index_start: u32,
    index_count: u32,
    bind_group: usize,
    family: ShaderFamily,
    enabled: bool,
    is_cloud: bool,
    center: Vec3,
    min: Vec3,
    max: Vec3,
    /// The mesh's own bounds, to place `min`/`max` again when the object moves.
    local_min: Vec3,
    local_max: Vec3,
}

struct TerrainDraw {
    index_start: u32,
    index_count: u32,
    layer: u32,
    kind: TerrainKind,
    bind_group: wgpu::BindGroup,
}

struct GpuScene {
    mesh_vertices: wgpu::Buffer,
    mesh_indices: wgpu::Buffer,
    lights: wgpu::Buffer,
    objects_buf: wgpu::Buffer,
    object_data: Vec<ObjectGpu>,
    draws: Vec<DrawItem>,
    tex_groups: Vec<wgpu::BindGroup>,
    terrain_vertices: Option<wgpu::Buffer>,
    terrain_indices: Option<wgpu::Buffer>,
    terrain_draws: Vec<TerrainDraw>,
    cloud_draw: Option<TerrainDraw>,
    water: Option<(wgpu::Buffer, u32)>,
    water_bg: wgpu::BindGroup,
    frame_bg: wgpu::BindGroup,
    selected: Vec<usize>,
    _textures: Vec<wgpu::Texture>,
}

struct Pipelines {
    terrain_depth: wgpu::RenderPipeline,
    terrain: HashMap<TerrainKind, wgpu::RenderPipeline>,
    cloud: wgpu::RenderPipeline,
    mesh_opaque: wgpu::RenderPipeline,
    mesh_cutout: wgpu::RenderPipeline,
    mesh_unlit: wgpu::RenderPipeline,
    mesh_translucent: wgpu::RenderPipeline,
    mesh_glow: wgpu::RenderPipeline,
    mesh_spirit: wgpu::RenderPipeline,
    water: wgpu::RenderPipeline,
    atmosphere: wgpu::RenderPipeline,
    luminance: wgpu::RenderPipeline,
    adapt: wgpu::RenderPipeline,
    tonemap: wgpu::RenderPipeline,
}

struct Layouts {
    frame: wgpu::BindGroupLayout,
    mesh_tex: wgpu::BindGroupLayout,
    terrain_tex: wgpu::BindGroupLayout,
    water_tex: wgpu::BindGroupLayout,
    atmosphere: wgpu::BindGroupLayout,
    luminance: wgpu::BindGroupLayout,
    adapt: wgpu::BindGroupLayout,
    tonemap: wgpu::BindGroupLayout,
    composite: wgpu::BindGroupLayout,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CompositeParams {
    /// z and w rows of the level projection: `[m22, m32, m23, m33]` (column, row).
    level: [f32; 4],
    /// The same of the host projection.
    host: [f32; 4],
    /// x = host units per level unit, y = 1 for a transparent sky, z = deepest
    /// depth written for a level surface, w = 1 to write sRGB-encoded values.
    scale: [f32; 4],
}

/// Reads one texel of a depth texture back to the CPU.
struct DepthProbe {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl DepthProbe {
    fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("depth probe"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("depth probe"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> probe: array<u32, 4>;

@compute @workgroup_size(1)
fn main() {
    let p = min(vec2u(probe[0], probe[1]), textureDimensions(depth) - 1u);
    probe[2] = bitcast<u32>(textureLoad(depth, p, 0));
}
"#
                .into(),
            ),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("depth probe"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("depth probe"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }

    fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue, depth: &wgpu::TextureView, x: u32, y: u32) -> Option<f32> {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("depth probe"),
            contents: bytemuck::cast_slice(&[x, y, 0u32, 0]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("depth probe readback"),
            size: 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("depth probe"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 1, resource: buffer.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffer, 0, &staging, 0, 16);
        queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().ok()?.ok()?;
        let depth = slice.get_mapped_range().ok().map(|m| f32::from_le_bytes([m[8], m[9], m[10], m[11]]));
        staging.unmap();
        depth
    }
}

/// A host app's render target for [`LevelRenderer::render_into`].
pub struct HostTarget<'a> {
    /// Colour attachment (multisampled when `sample_count > 1`), fully overwritten.
    pub color: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    /// Depth attachment with the same sample count, fully overwritten.
    pub depth: &'a wgpu::TextureView,
    pub depth_format: wgpu::TextureFormat,
    pub sample_count: u32,
    /// Pixel size of the attachments.
    pub size: [u32; 2],
    /// The projection the host draws its own content with (in host units).
    /// Only its depth rows are used, so any depth convention works (standard
    /// or reverse-Z, finite or infinite far plane); x/y crops are fine.
    pub depth_proj: Mat4,
    /// Host units per level unit: the host's world is the level's world
    /// scaled by this (and moved, which does not change view depth).
    pub units_per_level: f32,
    /// Where nothing was drawn, write transparent black instead of the sky
    /// (the depth there is still the far limit).
    pub transparent_sky: bool,
    /// Level surfaces are written with at most this host depth (`1.0` for no
    /// limit; for standard depth hosts, where larger is farther), e.g. to keep them in front of a host backdrop drawn at a
    /// fixed depth that should only fill the sky.
    pub max_surface_depth: f32,
    /// The host's shaders write display (sRGB-encoded) values even into an
    /// `*Srgb` target and show the stored value as is: write the level's
    /// encoded colour as the value. False for a colour-managed host.
    pub encoded_output: bool,
}

/// The depth a host projection (`[m22, m32, m23, m33]`) gives a point
/// `distance` in front of the eye; `f32::INFINITY` is the far limit. This is
/// what the composite pass writes for a level surface; kept here so it can be
/// tested on the CPU.
pub fn host_depth(host: [f32; 4], distance: f32) -> f32 {
    let [m22, m32, m23, m33] = host;
    let d = if distance.is_finite() {
        let z = -distance;
        (m22 * z + m32) / (m23 * z + m33)
    } else if m23.abs() > 1e-12 {
        m22 / m23
    } else {
        1.0
    };
    d.clamp(0.0, 1.0)
}

/// The view distance of a level depth-buffer value under a projection
/// (`[m22, m32, m23, m33]`); `f32::INFINITY` where nothing was drawn.
pub fn view_distance(proj: [f32; 4], depth: f32) -> f32 {
    let [m22, m32, m23, m33] = proj;
    // depth = (m22 z + m32) / (m23 z + m33)  =>  z = (m32 - depth m33) / (depth m23 - m22)
    let den = depth * m23 - m22;
    if den.abs() < 1e-20 {
        return f32::INFINITY;
    }
    let z = (m32 - depth * m33) / den;
    if z >= 0.0 { f32::INFINITY } else { -z }
}

pub struct LevelRenderer {
    layouts: Layouts,
    pipelines: Pipelines,
    frame_buf: wgpu::Buffer,
    adapt_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    clamp_sampler: wgpu::Sampler,
    empty_storage: wgpu::Buffer,
    empty_frame_bg: wgpu::BindGroup,
    lum1_view: wgpu::TextureView,
    adapt_bg: Option<wgpu::BindGroup>,
    targets: Option<Targets>,
    scene: Option<GpuScene>,
    first_frame: bool,
    /// Eye and eye-relative inverse view-projection of the last frame, for
    /// turning its depth buffer back into world positions.
    last_eye: Vec3,
    last_inv_view_proj: Mat4,
    /// One-texel depth reads for [`LevelRenderer::surface_point`], built on first use.
    depth_probe: std::sync::OnceLock<DepthProbe>,
    composite_buf: wgpu::Buffer,
    composite_pipes: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    pub bc_supported: bool,
}

fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn shader(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    let src = format!("{}\n{}", include_str!("shaders/common.wgsl"), body);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    })
}

fn depth_state(write: bool, compare: wgpu::CompareFunction) -> Option<wgpu::DepthStencilState> {
    Some(wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: Default::default(),
        bias: Default::default(),
    })
}

const ALPHA_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent::OVER,
};
const PREMULTIPLIED: wgpu::BlendState = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

struct PipeDesc<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    module: &'a wgpu::ShaderModule,
    vs: &'a str,
    fs: Option<&'a str>,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    format: Option<wgpu::TextureFormat>,
    blend: Option<wgpu::BlendState>,
    depth: Option<wgpu::DepthStencilState>,
    constants: &'a [(&'a str, f64)],
}

fn pipeline(device: &wgpu::Device, d: PipeDesc) -> wgpu::RenderPipeline {
    let targets = [d.format.map(|format| wgpu::ColorTargetState {
        format,
        blend: d.blend,
        // A fragment-less pipeline still declares the pass's colour target, unwritten.
        write_mask: if d.fs.is_some() { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() },
    })];
    let options = wgpu::PipelineCompilationOptions {
        constants: d.constants,
        ..Default::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(d.label),
        layout: Some(d.layout),
        vertex: wgpu::VertexState {
            module: d.module,
            entry_point: Some(d.vs),
            buffers: d.buffers,
            compilation_options: options.clone(),
        },
        fragment: Some(wgpu::FragmentState {
            module: d.module,
            entry_point: Some(d.fs.unwrap_or("fs_depth_only")),
            targets: &targets,
            compilation_options: options,
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: d.depth,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

const TERRAIN_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Snorm8x4, 2 => Uint8x4, 3 => Unorm8x4, 4 => Unorm8x4, 5 => Unorm8x4, 6 => Unorm8x4
];
const MESH_ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4, 3 => Float32x2, 4 => Float32x2, 5 => Float32x2
];
const LIGHT_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![6 => Unorm8x4, 7 => Unorm8x4, 8 => Unorm8x4];
const WATER_ATTRS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];

impl LevelRenderer {
    pub fn new(device: &wgpu::Device, bc_supported: bool) -> Self {
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layouts = Layouts {
            frame: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("frame"),
                entries: &[
                    uniform_entry(0, vf),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    storage_entry(2),
                    storage_entry(3),
                ],
            }),
            mesh_tex: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("mesh textures"),
                entries: &[tex_entry(0, true), tex_entry(1, true), tex_entry(2, true), tex_entry(3, true)],
            }),
            terrain_tex: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("terrain textures"),
                entries: &[tex_entry(0, true), tex_entry(1, true), tex_entry(2, true)],
            }),
            water_tex: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("water textures"),
                entries: &[tex_entry(0, true)],
            }),
            atmosphere: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("atmosphere"),
                entries: &[
                    tex_entry(0, false),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            }),
            luminance: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("luminance"),
                entries: &[tex_entry(2, true)],
            }),
            adapt: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("adapt"),
                entries: &[tex_entry(2, false), uniform_entry(3, wgpu::ShaderStages::FRAGMENT)],
            }),
            tonemap: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("tonemap"),
                entries: &[tex_entry(2, true), tex_entry(4, false)],
            }),
            composite: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("level composite"),
                entries: &[
                    tex_entry(0, false),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    uniform_entry(2, wgpu::ShaderStages::FRAGMENT),
                ],
            }),
        };
        let pl = |label: &str, second: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&layouts.frame), Some(second)],
                immediate_size: 0,
            })
        };
        let terrain_layout = pl("terrain", &layouts.terrain_tex);
        let mesh_layout = pl("mesh", &layouts.mesh_tex);
        let water_layout = pl("water", &layouts.water_tex);
        let atmosphere_layout = pl("atmosphere", &layouts.atmosphere);
        let luminance_layout = pl("luminance", &layouts.luminance);
        let adapt_layout = pl("adapt", &layouts.adapt);
        let tonemap_layout = pl("tonemap", &layouts.tonemap);
        let frame_only = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frame only"),
            bind_group_layouts: &[Some(&layouts.frame)],
            immediate_size: 0,
        });

        let terrain_sh = shader(device, "terrain.wgsl", include_str!("shaders/terrain.wgsl"));
        let mesh_sh = shader(device, "mesh.wgsl", include_str!("shaders/mesh.wgsl"));
        let water_sh = shader(device, "water.wgsl", include_str!("shaders/water.wgsl"));
        let post_sh = shader(device, "post.wgsl", include_str!("shaders/post.wgsl"));

        let terrain_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 36,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &TERRAIN_ATTRS,
        })];
        let mesh_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<MeshVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &MESH_ATTRS,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &LIGHT_ATTRS,
            }),
        ];
        let water_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &WATER_ATTRS,
        })];
        use wgpu::CompareFunction::{Greater, GreaterEqual};

        let terrain_pipe = |kind: TerrainKind| {
            pipeline(device, PipeDesc {
                label: "terrain layer",
                layout: &terrain_layout,
                module: &terrain_sh,
                vs: "vs_main",
                fs: Some("fs_main"),
                buffers: &terrain_buffers,
                format: Some(HDR_FORMAT),
                blend: Some(ALPHA_BLEND),
                depth: depth_state(false, GreaterEqual),
                constants: &[("KIND", kind.index() as f64)],
            })
        };
        let mut terrain = HashMap::new();
        for kind in [TerrainKind::Rock, TerrainKind::Sand, TerrainKind::Snow, TerrainKind::Grass] {
            terrain.insert(kind, terrain_pipe(kind));
        }
        let mesh_pipe = |label: &str, mode: u32, fs: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>, write: bool| {
            pipeline(device, PipeDesc {
                label,
                layout: &mesh_layout,
                module: &mesh_sh,
                vs: "vs_main",
                fs: Some(fs),
                buffers: &mesh_buffers,
                format: Some(format),
                blend,
                depth: depth_state(write, Greater),
                constants: &[("MODE", mode as f64)],
            })
        };
        let fullscreen = |label: &str, layout: &wgpu::PipelineLayout, fs: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            pipeline(device, PipeDesc {
                label,
                layout,
                module: &post_sh,
                vs: "vs_fullscreen",
                fs: Some(fs),
                buffers: &[],
                format: Some(format),
                blend,
                depth: None,
                constants: &[],
            })
        };

        let pipelines = Pipelines {
            terrain_depth: pipeline(device, PipeDesc {
                label: "terrain depth",
                layout: &frame_only,
                module: &terrain_sh,
                vs: "vs_depth",
                fs: None,
                buffers: &terrain_buffers,
                format: Some(HDR_FORMAT),
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            terrain,
            cloud: pipeline(device, PipeDesc {
                label: "clouds",
                layout: &terrain_layout,
                module: &terrain_sh,
                vs: "vs_main",
                fs: Some("fs_main"),
                buffers: &terrain_buffers,
                format: Some(HDR_FORMAT),
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[("KIND", TerrainKind::Cloud.index() as f64)],
            }),
            mesh_opaque: mesh_pipe("mesh opaque", 0, "fs_opaque", HDR_FORMAT, None, true),
            mesh_cutout: mesh_pipe("mesh cutout", 1, "fs_opaque", HDR_FORMAT, None, true),
            mesh_unlit: mesh_pipe("mesh unlit", 4, "fs_opaque", HDR_FORMAT, None, true),
            mesh_translucent: mesh_pipe("mesh translucent", 2, "fs_blend", HDR_FORMAT, Some(PREMULTIPLIED), false),
            mesh_glow: mesh_pipe("mesh glow", 3, "fs_blend", HDR_FORMAT, Some(ADDITIVE), false),
            mesh_spirit: mesh_pipe("mesh spirit", 5, "fs_blend", HDR_FORMAT, Some(ADDITIVE), false),
            water: pipeline(device, PipeDesc {
                label: "water",
                layout: &water_layout,
                module: &water_sh,
                vs: "vs_main",
                fs: Some("fs_main"),
                buffers: &water_buffers,
                format: Some(HDR_FORMAT),
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            atmosphere: fullscreen("atmosphere", &atmosphere_layout, "fs_atmosphere", HDR_FORMAT, None),
            luminance: fullscreen("luminance", &luminance_layout, "fs_luminance", LUM_FORMAT, None),
            adapt: fullscreen("adapt", &adapt_layout, "fs_adapt", LUM_FORMAT, Some(ALPHA_BLEND)),
            tonemap: fullscreen("tonemap", &tonemap_layout, "fs_tonemap", OUTPUT_FORMAT, None),
        };

        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: std::mem::size_of::<FrameUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let adapt_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("adapt"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("material"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let clamp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let empty_storage = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("empty storage"),
            size: 256,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let lum1 = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("adapted luminance"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LUM_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let lum1_view = lum1.create_view(&Default::default());
        let mut renderer = Self {
            empty_frame_bg: Self::frame_bind_group(device, &layouts.frame, &frame_buf, &clamp_sampler, &empty_storage, &empty_storage),
            layouts,
            pipelines,
            frame_buf,
            adapt_buf,
            sampler,
            clamp_sampler,
            empty_storage,
            lum1_view,
            adapt_bg: None,
            targets: None,
            scene: None,
            first_frame: true,
            last_eye: Vec3::ZERO,
            last_inv_view_proj: Mat4::IDENTITY,
            depth_probe: std::sync::OnceLock::new(),
            composite_buf: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("level composite"),
                size: std::mem::size_of::<CompositeParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            composite_pipes: HashMap::new(),
            bc_supported,
        };
        renderer.empty_frame_bg = Self::frame_bind_group(
            device,
            &renderer.layouts.frame,
            &renderer.frame_buf,
            &renderer.sampler,
            &renderer.empty_storage,
            &renderer.empty_storage,
        );
        renderer
    }

    fn frame_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        objects: &wgpu::Buffer,
        layers: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: objects.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: layers.as_entire_binding() },
            ],
        })
    }

    /// Whether a level is uploaded.
    pub fn has_scene(&self) -> bool {
        self.scene.is_some()
    }

    /// Drops the uploaded level (and its GPU memory).
    pub fn clear_scene(&mut self) {
        self.scene = None;
    }

    /// Moves one uploaded object ([`scene::SceneData::objects`] index) to a
    /// new model matrix (level space).
    pub fn set_object_model(&mut self, queue: &wgpu::Queue, object: usize, model: Mat4) {
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let Some(o) = scene.object_data.get_mut(object) else {
            return;
        };
        if Mat4::from_cols_array_2d(&o.model) == model {
            return;
        }
        o.model = model.to_cols_array_2d();
        let offset = (object * std::mem::size_of::<ObjectGpu>()) as u64;
        queue.write_buffer(&scene.objects_buf, offset, bytemuck::bytes_of(o));
        if let Some(d) = scene.draws.iter_mut().find(|d| d.object == object) {
            let (lo, hi) = scene::transform_aabb(model, d.local_min, d.local_max);
            d.min = lo;
            d.max = hi;
            d.center = (lo + hi) * 0.5;
        }
    }

    pub fn output_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.output_view)
    }

    /// (Re)creates render targets. Returns true when they changed.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let (width, height) = (width.clamp(16, 8192), height.clamp(16, 8192));
        if self.targets.as_ref().is_some_and(|t| t.width == width && t.height == height) {
            return false;
        }
        let tex = |label: &str, format: wgpu::TextureFormat, w: u32, h: u32, extra: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | extra,
                view_formats: &[],
            })
        };
        let none = wgpu::TextureUsages::empty();
        let hdr = tex("hdr", HDR_FORMAT, width, height, none);
        let depth = tex("depth", DEPTH_FORMAT, width, height, wgpu::TextureUsages::empty());
        let hdr2 = tex("hdr composite", HDR_FORMAT, width, height, none);
        let lum = tex("luminance", LUM_FORMAT, LUM_SIZE, LUM_SIZE, none);
        let output = tex("output", OUTPUT_FORMAT, width, height, wgpu::TextureUsages::COPY_SRC);
        let hdr_view = hdr.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let hdr2_view = hdr2.create_view(&Default::default());
        let lum_view = lum.create_view(&Default::default());
        let output_view = output.create_view(&Default::default());
        let bg = |layout: &wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries })
        };
        let view = wgpu::BindingResource::TextureView;
        let atmosphere_bg = bg(&self.layouts.atmosphere, &[
            wgpu::BindGroupEntry { binding: 0, resource: view(&hdr_view) },
            wgpu::BindGroupEntry { binding: 1, resource: view(&depth_view) },
        ]);
        let luminance_bg = bg(&self.layouts.luminance, &[wgpu::BindGroupEntry { binding: 2, resource: view(&hdr2_view) }]);
        let tonemap_bg = bg(&self.layouts.tonemap, &[
            wgpu::BindGroupEntry { binding: 2, resource: view(&hdr2_view) },
            wgpu::BindGroupEntry { binding: 4, resource: view(&self.lum1_view) },
        ]);
        self.adapt_bg = Some(bg(&self.layouts.adapt, &[
            wgpu::BindGroupEntry { binding: 2, resource: view(&lum_view) },
            wgpu::BindGroupEntry { binding: 3, resource: self.adapt_buf.as_entire_binding() },
        ]));
        self.targets = Some(Targets {
            width,
            height,
            hdr_view,
            depth_view,
            hdr2_view,
            lum_view,
            output,
            output_view,
            atmosphere_bg,
            luminance_bg,
            tonemap_bg,
        });
        true
    }

    fn upload_texture(device: &wgpu::Device, queue: &wgpu::Queue, data: &sky_data::game::ktx::Upload, label: &str) -> wgpu::Texture {
        let (bw, bh) = data.format.block_dimensions();
        let block_bytes = data.format.block_copy_size(None).unwrap_or(4);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: data.width.div_ceil(bw) * bw,
                height: data.height.div_ceil(bh) * bh,
                depth_or_array_layers: 1,
            },
            mip_level_count: data.levels.len().max(1) as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: data.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, bytes) in data.levels.iter().enumerate() {
            let w = (data.width >> level).max(1);
            let h = (data.height >> level).max(1);
            let blocks_w = w.div_ceil(bw);
            let blocks_h = h.div_ceil(bh);
            let needed = (blocks_w * blocks_h * block_bytes) as usize;
            if bytes.len() < needed {
                break;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bytes[..needed],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(blocks_w * block_bytes),
                    rows_per_image: Some(blocks_h),
                },
                wgpu::Extent3d { width: blocks_w * bw, height: blocks_h * bh, depth_or_array_layers: 1 },
            );
        }
        texture
    }

    pub fn upload_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &SceneData) -> Result<()> {
        // Textures.
        let textures: Vec<wgpu::Texture> = scene
            .textures
            .iter()
            .map(|t| Self::upload_texture(device, queue, &t.upload, &t.name))
            .collect();
        let views: Vec<wgpu::TextureView> = textures.iter().map(|t| t.create_view(&Default::default())).collect();

        // Mesh geometry.
        let mut vertex_bytes: Vec<u8> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut mesh_ranges = Vec::with_capacity(scene.meshes.len());
        for m in &scene.meshes {
            let off = vertex_bytes.len() as u64;
            vertex_bytes.extend_from_slice(bytemuck::cast_slice(&m.vertices));
            let start = indices.len() as u32;
            indices.extend_from_slice(&m.indices);
            mesh_ranges.push((off, (m.vertices.len() * std::mem::size_of::<MeshVertex>()) as u64, start, m.indices.len() as u32));
        }
        let mut light_bytes: Vec<u8> = Vec::new();
        let mut tex_groups = Vec::new();
        let mut group_index: HashMap<[usize; 4], usize> = HashMap::new();
        let mut object_data = Vec::with_capacity(scene.objects.len());
        let mut draws = Vec::with_capacity(scene.objects.len());
        for (i, o) in scene.objects.iter().enumerate() {
            let placed = &scene.level.objects[o.object];
            let light_offset = light_bytes.len() as u64;
            for l in &o.light {
                light_bytes.extend_from_slice(l);
            }
            let group = *group_index.entry(o.textures).or_insert_with(|| {
                tex_groups.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("object textures"),
                    layout: &self.layouts.mesh_tex,
                    entries: &(0..4)
                        .map(|b| wgpu::BindGroupEntry {
                            binding: b as u32,
                            resource: wgpu::BindingResource::TextureView(&views[o.textures[b]]),
                        })
                        .collect::<Vec<_>>(),
                }));
                tex_groups.len() - 1
            });
            let p = &placed.params;
            let mut tint = p.color.unwrap_or(Vec4::ONE).max(Vec4::ZERO);
            if tint.max_element() <= 0.0 {
                tint = Vec4::ONE;
            }
            if placed.family != ShaderFamily::Translucent && placed.family != ShaderFamily::Glow {
                tint.w = 1.0;
            }
            object_data.push(ObjectGpu {
                model: placed.transform.to_cols_array_2d(),
                params: [p.diffuse1_scale, p.normal_scale, p.diffuse2_offset.x, p.diffuse2_offset.y],
                tint: tint.to_array(),
                info: [family_code(placed.family), 0, 0, 0],
            });
            let (voff, vsize, istart, icount) = mesh_ranges[o.mesh];
            draws.push(DrawItem {
                object: i,
                vertex_offset: voff,
                vertex_size: vsize,
                light_offset,
                light_size: (o.light.len() * 12) as u64,
                index_start: istart,
                index_count: icount,
                bind_group: group,
                family: placed.family,
                enabled: placed.enabled,
                is_cloud: placed.is_cloud,
                center: (o.world_min + o.world_max) * 0.5,
                min: o.world_min,
                max: o.world_max,
                local_min: scene.meshes[o.mesh].bbox_min,
                local_max: scene.meshes[o.mesh].bbox_max,
            });
        }
        let buffer = |label: &str, contents: &[u8], usage: wgpu::BufferUsages| {
            let padded;
            let contents = if contents.is_empty() {
                padded = vec![0u8; 256];
                &padded[..]
            } else {
                contents
            };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        let mesh_vertices = buffer("mesh vertices", &vertex_bytes, wgpu::BufferUsages::VERTEX);
        let mesh_indices = buffer("mesh indices", bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX);
        let lights = buffer("baked light", &light_bytes, wgpu::BufferUsages::VERTEX);
        let objects_buf = buffer(
            "objects",
            bytemuck::cast_slice(&object_data),
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );

        // Terrain.
        let mut layer_data: Vec<LayerGpu> = Vec::new();
        let mut terrain_draws = Vec::new();
        let mut cloud_draw = None;
        let mut terrain_vertices = None;
        let mut terrain_indices = None;
        if let Some(t) = &scene.terrain {
            let mut all: Vec<u32> = Vec::new();
            let mut ranges = Vec::new();
            for layer in &t.layers {
                ranges.push((all.len() as u32, layer.indices.len() as u32));
                all.extend_from_slice(&layer.indices);
            }
            let cloud_range = (all.len() as u32, t.cloud_indices.len() as u32);
            all.extend_from_slice(&t.cloud_indices);
            terrain_vertices = Some(buffer("terrain vertices", bytemuck::cast_slice(&t.vertices), wgpu::BufferUsages::VERTEX));
            terrain_indices = Some(buffer("terrain indices", bytemuck::cast_slice(&all), wgpu::BufferUsages::INDEX));
            let tex_group = |ids: [usize; 3]| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("terrain textures"),
                    layout: &self.layouts.terrain_tex,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&views[ids[0]]) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[ids[1]]) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[ids[2]]) },
                    ],
                })
            };
            for (layer, &(start, count)) in t.layers.iter().zip(&ranges) {
                let d = &layer.def;
                let index = layer_data.len() as u32;
                layer_data.push(LayerGpu {
                    color: [d.color.x, d.color.y, d.color.z, d.uv_scale],
                    pbr: [d.metalness, d.roughness, d.kind.index() as f32, layer.material as f32],
                });
                let draw = TerrainDraw {
                    index_start: start,
                    index_count: count,
                    layer: index,
                    kind: d.kind,
                    bind_group: tex_group(layer.textures),
                };
                terrain_draws.push(draw);
            }
            if cloud_range.1 > 0 {
                let index = layer_data.len() as u32;
                let def = sky_data::game::terrain::builtin(80);
                layer_data.push(LayerGpu {
                    color: [def.color.x, def.color.y, def.color.z, 1.0],
                    pbr: [0.0, 1.0, TerrainKind::Cloud.index() as f32, 255.0],
                });
                cloud_draw = Some(TerrainDraw {
                    index_start: cloud_range.0,
                    index_count: cloud_range.1,
                    layer: index,
                    kind: TerrainKind::Cloud,
                    bind_group: tex_group([0, 0, 0]),
                });
            }
        }
        let layers_buf = buffer("terrain layers", bytemuck::cast_slice(&layer_data), wgpu::BufferUsages::STORAGE);

        // Water surfaces and the open ocean, placed as Sky.exe's ocean system
        // places them: a Water volume is a unit box ([-0.5, 0.5] on each axis
        // of its transform) whose surface is the top face; the open ocean is a
        // 10 km square at height 0 around the world origin.
        let mut water_verts: Vec<[f32; 3]> = Vec::new();
        let mut quad = |origin: Vec3, x: Vec3, z: Vec3| {
            let c = [origin - x - z, origin + x - z, origin + x + z, origin - x + z];
            for i in [0, 1, 2, 0, 2, 3] {
                water_verts.push(c[i].to_array());
            }
        };
        for w in &scene.level.waters {
            let m = w.transform;
            let top = m.w_axis.truncate() + Vec3::Y * (0.5 * m.y_axis.y);
            quad(top, m.x_axis.truncate() * 0.5, m.z_axis.truncate() * 0.5);
        }
        if scene.level.ocean {
            quad(Vec3::ZERO, Vec3::X * OCEAN_HALF_SIZE, Vec3::Z * OCEAN_HALF_SIZE);
        }
        let water = (!water_verts.is_empty()).then(|| {
            (buffer("water", bytemuck::cast_slice(&water_verts), wgpu::BufferUsages::VERTEX), water_verts.len() as u32)
        });
        let water_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water textures"),
            layout: &self.layouts.water_tex,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&views[scene.ocean_normal]) }],
        });

        let frame_bg = Self::frame_bind_group(device, &self.layouts.frame, &self.frame_buf, &self.sampler, &objects_buf, &layers_buf);
        self.scene = Some(GpuScene {
            mesh_vertices,
            mesh_indices,
            lights,
            objects_buf,
            object_data,
            draws,
            tex_groups,
            terrain_vertices,
            terrain_indices,
            terrain_draws,
            cloud_draw,
            water,
            water_bg,
            frame_bg,
            selected: Vec::new(),
            _textures: textures,
        });
        self.first_frame = true;
        Ok(())
    }

    /// Encodes one frame into the output texture.
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: &FrameInput) -> Option<wgpu::CommandBuffer> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        self.encode(device, queue, &mut encoder, input).then(|| encoder.finish())
    }

    /// Draws one frame into a host's colour and depth targets, sized `target.size`.
    ///
    /// The level is rendered as in [`Self::render`] (its own HDR targets,
    /// exposure and tonemap, sized to match the host), then a last pass writes
    /// every pixel of `target.color` and `target.depth`: the tonemapped colour
    /// (display values, as stored in an sRGB target), and the depth of the
    /// level's surface re-expressed in the host's projection and units, the sky
    /// at the host's far depth. The host can then draw its own content with
    /// ordinary depth testing (load, don't clear, both attachments).
    ///
    /// `input.view` / `input.proj` are in level units. Returns false (nothing
    /// encoded) when there is no scene.
    pub fn render_into(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: &FrameInput,
        target: &HostTarget,
    ) -> bool {
        if self.scene.is_none() {
            return false;
        }
        self.resize(device, target.size[0], target.size[1]);
        if !self.encode(device, queue, encoder, input) {
            return false;
        }
        let Some(targets) = self.targets.as_ref() else {
            return false;
        };
        let key = (target.format, target.depth_format, target.sample_count);
        if !self.composite_pipes.contains_key(&key) {
            let pipe = self.composite_pipeline(device, target);
            self.composite_pipes.insert(key, pipe);
        }
        let host = &target.depth_proj;
        let level = &input.proj;
        let params = CompositeParams {
            level: [level.z_axis.z, level.w_axis.z, level.z_axis.w, level.w_axis.w],
            host: [host.z_axis.z, host.w_axis.z, host.z_axis.w, host.w_axis.w],
            scale: [
                target.units_per_level,
                if target.transparent_sky { 1.0 } else { 0.0 },
                target.max_surface_depth,
                if target.encoded_output { 1.0 } else { 0.0 },
            ],
        };
        queue.write_buffer(&self.composite_buf, 0, bytemuck::bytes_of(&params));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("level composite"),
            layout: &self.layouts.composite,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.output_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&targets.depth_view) },
                wgpu::BindGroupEntry { binding: 2, resource: self.composite_buf.as_entire_binding() },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("level composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.composite_pipes[&key]);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
        true
    }

    fn composite_pipeline(&self, device: &wgpu::Device, target: &HostTarget) -> wgpu::RenderPipeline {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("composite.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/composite.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("level composite"),
            bind_group_layouts: &[Some(&self.layouts.composite)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("level composite"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: target.depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: target.sample_count.max(1), ..Default::default() },
            multiview_mask: None,
            cache: None,
        })
    }

    /// Encodes one frame (passes 1-5) into the internal targets.
    fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: &FrameInput,
    ) -> bool {
        let _ = device;
        let Some(targets) = self.targets.as_ref() else {
            return false;
        };
        let view_proj = input.proj * input.view;
        let env = input.env;
        let to_sun = env.to_sun.normalize_or(Vec3::Y);
        let v4 = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
        let mut tints = [[0.0f32; 4]; 5];
        for (i, t) in env.lut.iter().enumerate() {
            tints[i] = v4(*t, 1.0);
        }
        // Rotation-only inverse: rays and reconstructed positions come out
        // relative to the eye, which keeps them precise far from the origin.
        let inv_view_proj = (input.proj * Mat4::from_mat3(glam::Mat3::from_mat4(input.view))).inverse();
        self.last_eye = input.eye;
        self.last_inv_view_proj = inv_view_proj;
        let frame = FrameUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            eye: v4(input.eye, input.time),
            sun_dir: v4(-to_sun, env.sun_glow),
            sun_color: v4(env.sun_color, 0.0),
            sky_color: v4(env.sky_color, 0.0),
            atmo_sun: v4(env.atmosphere_sun, env.atmosphere_sample),
            skybox_color: v4(env.skybox_color, input.atmosphere_density),
            fog: [input.fog_density, input.fog_height, 0.002, if input.fog { 1.0 } else { 0.0 }],
            point_light: v4(env.point_light, 0.0),
            earth: [input.eye.x, -EARTH_RADIUS, input.eye.z, EARTH_RADIUS],
            tints,
            viewport: [targets.width as f32, targets.height as f32, 1.0 / targets.width as f32, 1.0 / targets.height as f32],
            misc: [input.exposure, env.night, 0.0, 0.0],
            sun: [input.sun_size, input.sun_intensity, 1.0, sun_disc_cos(input.sun_size, to_sun.y)],
        };
        queue.write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&frame));
        // The game blends 5% of the new measurement per frame (at 60 fps).
        let rate = if self.first_frame { 1.0 } else { 1.0 - 0.95f32.powf(input.dt.clamp(0.0, 0.5) * 60.0) };
        self.first_frame = false;
        queue.write_buffer(&self.adapt_buf, 0, bytemuck::cast_slice(&[rate, 0.0f32, 0.0, 0.0]));

        // Selection highlight.
        if let Some(scene) = self.scene.as_mut()
            && scene.selected != input.selected
        {
            let changed: Vec<usize> = scene.selected.iter().chain(input.selected).copied().collect();
            for idx in changed {
                if let Some(o) = scene.object_data.get_mut(idx) {
                    o.info[1] = u32::from(input.selected.contains(&idx));
                    let offset = (idx * std::mem::size_of::<ObjectGpu>()) as u64;
                    queue.write_buffer(&scene.objects_buf, offset, bytemuck::bytes_of(o));
                }
            }
            scene.selected = input.selected.to_vec();
        }

        let frustum = Frustum::new(view_proj);
        let layer_shown = |d: &TerrainDraw| !input.hidden_layers.get(d.layer as usize).copied().unwrap_or(false);
        let visible = |d: &DrawItem| -> bool {
            (d.enabled || input.show_disabled)
                && (input.show_clouds || !d.is_cloud)
                && !input.hidden.get(d.object).copied().unwrap_or(false)
                && frustum.intersects(d.min, d.max)
        };

        // 1-2: opaque scene into HDR.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.hdr_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(scene) = &self.scene {
                pass.set_bind_group(0, &scene.frame_bg, &[]);
                if let (Some(tv), Some(ti)) = (&scene.terrain_vertices, &scene.terrain_indices) {
                    pass.set_vertex_buffer(0, tv.slice(..));
                    pass.set_index_buffer(ti.slice(..), wgpu::IndexFormat::Uint32);
                    if input.show_terrain {
                        pass.set_pipeline(&self.pipelines.terrain_depth);
                        for d in scene.terrain_draws.iter().filter(|d| d.kind != TerrainKind::Cloud && layer_shown(d)) {
                            pass.draw_indexed(d.index_start..d.index_start + d.index_count, 0, d.layer..d.layer + 1);
                        }
                    }
                    for d in scene.terrain_draws.iter().filter(|d| layer_shown(d)) {
                        let pipe = if d.kind == TerrainKind::Cloud {
                            if !input.show_clouds {
                                continue;
                            }
                            &self.pipelines.cloud
                        } else {
                            if !input.show_terrain {
                                continue;
                            }
                            &self.pipelines.terrain[&d.kind]
                        };
                        pass.set_pipeline(pipe);
                        pass.set_bind_group(1, &d.bind_group, &[]);
                        pass.draw_indexed(d.index_start..d.index_start + d.index_count, 0, d.layer..d.layer + 1);
                    }
                    if let Some(d) = scene.cloud_draw.as_ref().filter(|d| input.show_clouds && layer_shown(d)) {
                        pass.set_pipeline(&self.pipelines.cloud);
                        pass.set_bind_group(1, &d.bind_group, &[]);
                        pass.draw_indexed(d.index_start..d.index_start + d.index_count, 0, d.layer..d.layer + 1);
                    }
                }
                pass.set_index_buffer(scene.mesh_indices.slice(..), wgpu::IndexFormat::Uint32);
                for (family, pipe) in [
                    (ShaderFamily::Lit, &self.pipelines.mesh_opaque),
                    (ShaderFamily::Cutout, &self.pipelines.mesh_cutout),
                    (ShaderFamily::Unlit, &self.pipelines.mesh_unlit),
                ] {
                    pass.set_pipeline(pipe);
                    for d in scene.draws.iter().filter(|d| d.family == family && visible(d)) {
                        Self::draw_mesh(&mut pass, scene, d);
                    }
                }
                if let Some((buf, count)) = scene.water.as_ref().filter(|_| input.show_water) {
                    pass.set_pipeline(&self.pipelines.water);
                    pass.set_bind_group(1, &scene.water_bg, &[]);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
        }

        let frame_bg = self.scene.as_ref().map(|s| &s.frame_bg).unwrap_or(&self.empty_frame_bg);
        // 3: atmosphere composite into the second HDR target.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("atmosphere"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.hdr2_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipelines.atmosphere);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_bind_group(1, &targets.atmosphere_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // 4: blended objects, sorted back to front.
        if let Some(scene) = &self.scene {
            let mut blended: Vec<&DrawItem> = scene
                .draws
                .iter()
                .filter(|d| matches!(d.family, ShaderFamily::Translucent | ShaderFamily::Glow | ShaderFamily::Spirit) && visible(d))
                .collect();
            if !blended.is_empty() {
                blended.sort_by(|a, b| {
                    let da = a.center.distance_squared(input.eye);
                    let db = b.center.distance_squared(input.eye);
                    db.total_cmp(&da)
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("blended"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.hdr2_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &scene.frame_bg, &[]);
                pass.set_index_buffer(scene.mesh_indices.slice(..), wgpu::IndexFormat::Uint32);
                for d in blended {
                    let pipe = match d.family {
                        ShaderFamily::Translucent => &self.pipelines.mesh_translucent,
                        ShaderFamily::Glow => &self.pipelines.mesh_glow,
                        _ => &self.pipelines.mesh_spirit,
                    };
                    pass.set_pipeline(pipe);
                    Self::draw_mesh(&mut pass, scene, d);
                }
            }
        }

        // 5: exposure and tonemap.
        Self::fullscreen_pass(encoder, "luminance", &targets.lum_view, &self.pipelines.luminance, frame_bg, &targets.luminance_bg, true);
        if let Some(adapt_bg) = &self.adapt_bg {
            Self::fullscreen_pass(encoder, "adapt", &self.lum1_view, &self.pipelines.adapt, frame_bg, adapt_bg, false);
        }
        Self::fullscreen_pass(encoder, "tonemap", &targets.output_view, &self.pipelines.tonemap, frame_bg, &targets.tonemap_bg, true);
        let _ = &self.clamp_sampler;
        true
    }

    fn draw_mesh(pass: &mut wgpu::RenderPass<'_>, scene: &GpuScene, d: &DrawItem) {
        if d.index_count == 0 || d.light_size == 0 {
            return;
        }
        pass.set_bind_group(1, &scene.tex_groups[d.bind_group], &[]);
        pass.set_vertex_buffer(0, scene.mesh_vertices.slice(d.vertex_offset..d.vertex_offset + d.vertex_size));
        pass.set_vertex_buffer(1, scene.lights.slice(d.light_offset..d.light_offset + d.light_size));
        let obj = d.object as u32;
        pass.draw_indexed(d.index_start..d.index_start + d.index_count, 0, obj..obj + 1);
    }

    fn fullscreen_pass(
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
        target: &wgpu::TextureView,
        pipe: &wgpu::RenderPipeline,
        frame_bg: &wgpu::BindGroup,
        bg: &wgpu::BindGroup,
        clear: bool,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The opaque surface (terrain, objects, water) seen through `uv`
    /// (0..1 across the viewport) in the last frame, or `None` for sky.
    pub fn surface_point(&self, device: &wgpu::Device, queue: &wgpu::Queue, uv: glam::Vec2) -> Option<Vec3> {
        let t = self.targets.as_ref()?;
        let uv = uv.clamp(glam::Vec2::ZERO, glam::Vec2::splat(0.9999));
        let (x, y) = ((uv.x * t.width as f32) as u32, (uv.y * t.height as f32) as u32);
        // Depth formats only allow whole-texture copies: a one-thread compute
        // pass fetches the texel instead.
        let probe = self.depth_probe.get_or_init(|| DepthProbe::new(device));
        let depth = probe.read(device, queue, &t.depth_view, x, y)?;
        // Reverse-Z with an infinite far plane: 0 is the sky.
        if depth <= 0.0 {
            return None;
        }
        let ndc = glam::Vec4::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
        let w = self.last_inv_view_proj * ndc;
        Some(self.last_eye + w.truncate() / w.w)
    }

    /// Reads back the last rendered frame as tightly packed sRGB RGBA8.
    pub fn capture(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(u32, u32, Vec<u8>)> {
        let t = self.targets.as_ref().context("nothing rendered yet")?;
        let (w, h) = (t.width, t.height);
        let padded = (w * 4).div_ceil(256) * 256;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: (padded * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &t.output,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().context("readback")?.map_err(|e| anyhow::anyhow!("map failed: {e:?}"))?;
        let mapped = slice.get_mapped_range().map_err(|e| anyhow::anyhow!("map failed: {e:?}"))?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let start = (row * padded) as usize;
            rgba.extend_from_slice(&mapped[start..start + (w * 4) as usize]);
        }
        drop(mapped);
        staging.unmap();
        Ok((w, h, rgba))
    }
}

/// `u_sunAccess.y`: cosine of the sun's apparent radius as Sky.exe derives
/// it from the sun size and height. (`u_sunAccess.x`, how much of the sun the
/// camera can see, comes from shadow tests the loader does not run; the sun
/// is treated as unblocked.)
fn sun_disc_cos(sun_size: f32, sun_height: f32) -> f32 {
    let t = (1200.0 - 600.0 * sun_height.abs()) * sun_size;
    30000.0 / (t * t + 30000.0 * 30000.0).sqrt()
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

/// Side planes of the view frustum (the far plane is at infinity).
struct Frustum {
    planes: [Vec4; 5],
}

impl Frustum {
    fn new(m: Mat4) -> Self {
        let r = [m.row(0), m.row(1), m.row(2), m.row(3)];
        let n = |p: Vec4| p / p.truncate().length().max(1e-6);
        Self {
            planes: [n(r[3] + r[0]), n(r[3] - r[0]), n(r[3] + r[1]), n(r[3] - r[1]), n(r[3] - r[2])],
        }
    }

    fn intersects(&self, min: Vec3, max: Vec3) -> bool {
        self.planes.iter().all(|p| {
            let v = Vec3::new(
                if p.x >= 0.0 { max.x } else { min.x },
                if p.y >= 0.0 { max.y } else { min.y },
                if p.z >= 0.0 { max.z } else { min.z },
            );
            p.truncate().dot(v) + p.w >= 0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(m: Mat4) -> [f32; 4] {
        [m.z_axis.z, m.w_axis.z, m.z_axis.w, m.w_axis.w]
    }

    #[test]
    fn level_depth_maps_into_a_scaled_host_projection() {
        // The level: reverse-Z, infinite far plane, in level units.
        let level = Mat4::perspective_infinite_reverse_rh(0.8, 1.5, 0.02);
        // The host: standard depth, finite far plane, 10 host units per level unit.
        let host = Mat4::perspective_rh(0.8, 1.5, 0.2, 2500.0);
        for distance in [0.05f32, 1.0, 7.5, 120.0] {
            let d = level.project_point3(Vec3::new(0.0, 0.0, -distance)).z;
            let back = view_distance(rows(level), d);
            assert!((back - distance).abs() < distance * 1e-4, "{distance} -> {back}");
            let want = host.project_point3(Vec3::new(0.0, 0.0, -distance * 10.0)).z;
            let got = host_depth(rows(host), back * 10.0);
            assert!((got - want).abs() < 1e-5, "{distance}: {got} vs {want}");
        }
        // Nothing drawn: the host's far end; beyond the far plane: clamped to it.
        assert_eq!(view_distance(rows(level), 0.0), f32::INFINITY);
        assert!((host_depth(rows(host), f32::INFINITY) - 1.0).abs() < 1e-3);
        assert_eq!(host_depth(rows(host), 1.0e6), 1.0);
        // A reverse-Z host puts the sky at 0.
        assert_eq!(host_depth(rows(level), f32::INFINITY), 0.0);
    }
}

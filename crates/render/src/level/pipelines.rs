//! Bind group layouts, shaders and render pipelines.

use std::collections::HashMap;

use data::game::terrain::TerrainKind;

use super::scene::MeshVertex;
use super::{DEPTH_FORMAT, HDR_FORMAT, LUM_FORMAT, OUTPUT_FORMAT, PREV_DEPTH_FORMAT, REACH_FORMAT};

pub(super) struct Layouts {
    pub frame: wgpu::BindGroupLayout,
    pub mesh_tex: wgpu::BindGroupLayout,
    pub terrain_tex: wgpu::BindGroupLayout,
    pub water_tex: wgpu::BindGroupLayout,
    pub atmosphere: wgpu::BindGroupLayout,
    pub luminance: wgpu::BindGroupLayout,
    pub adapt: wgpu::BindGroupLayout,
    pub tonemap: wgpu::BindGroupLayout,
    pub bloom: wgpu::BindGroupLayout,
    pub taa: wgpu::BindGroupLayout,
    pub ssr: wgpu::BindGroupLayout,
    pub solid: wgpu::BindGroupLayout,
    pub clouds: wgpu::BindGroupLayout,
    pub cloud_reach: wgpu::BindGroupLayout,
}

pub(super) struct Pipelines {
    pub terrain_depth: wgpu::RenderPipeline,
    pub terrain: HashMap<TerrainKind, wgpu::RenderPipeline>,
    /// Cloud terrain layers, and the banks when there is no cloud volume.
    pub cloud_surface: wgpu::RenderPipeline,
    pub mesh_opaque: wgpu::RenderPipeline,
    pub mesh_cutout: wgpu::RenderPipeline,
    pub mesh_unlit: wgpu::RenderPipeline,
    pub mesh_translucent: wgpu::RenderPipeline,
    pub mesh_glow: wgpu::RenderPipeline,
    pub mesh_spirit: wgpu::RenderPipeline,
    /// Grass blades and flowers.
    pub plants: wgpu::RenderPipeline,
    /// Finds where clouds may begin, a tile of pixels at a time.
    pub cloud_reach: wgpu::RenderPipeline,
    pub clouds: wgpu::RenderPipeline,
    /// The clouds of one pixel in four, and the picture made of them.
    pub clouds_quarter: wgpu::RenderPipeline,
    pub clouds_join: wgpu::RenderPipeline,
    pub water: wgpu::RenderPipeline,
    pub atmosphere: wgpu::RenderPipeline,
    pub copy_depth: wgpu::RenderPipeline,
    pub taa: wgpu::RenderPipeline,
    pub luminance: wgpu::RenderPipeline,
    pub adapt: wgpu::RenderPipeline,
    /// The scene at its exposure, half as large; then each size from the one before; then back.
    pub bloom_start: wgpu::RenderPipeline,
    pub bloom_down: wgpu::RenderPipeline,
    pub bloom_up: wgpu::RenderPipeline,
    pub tonemap: wgpu::RenderPipeline,
}

fn texture_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false },
        count: None,
    }
}

pub(super) fn tex_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    texture_entry(
        binding,
        wgpu::ShaderStages::FRAGMENT,
        wgpu::TextureSampleType::Float { filterable },
        wgpu::TextureViewDimension::D2,
    )
}

fn tex3d_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    texture_entry(
        binding,
        wgpu::ShaderStages::FRAGMENT,
        wgpu::TextureSampleType::Float { filterable: true },
        wgpu::TextureViewDimension::D3,
    )
}

pub(super) fn depth_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    texture_entry(binding, visibility, wgpu::TextureSampleType::Depth, wgpu::TextureViewDimension::D2)
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

pub(super) fn buffer_entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

pub(super) fn pipeline_layout(device: &wgpu::Device, label: &str, groups: &[&wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
    let groups: Vec<_> = groups.iter().map(|g| Some(*g)).collect();
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &groups,
        immediate_size: 0,
    })
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
        let f = wgpu::ShaderStages::FRAGMENT;
        let vf = wgpu::ShaderStages::VERTEX | f;
        let uniform = wgpu::BufferBindingType::Uniform;
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        Self {
            frame: layout("frame", &[
                buffer_entry(0, vf, uniform),
                sampler_entry(1),
                buffer_entry(2, vf, storage),
                buffer_entry(3, vf, storage),
                tex_entry(4, false),
            ]),
            mesh_tex: layout("mesh textures", &[tex_entry(0, true), tex_entry(1, true), tex_entry(2, true), tex_entry(3, true), tex_entry(4, true), tex_entry(5, true)]),
            terrain_tex: layout("terrain textures", &[tex_entry(0, true), tex_entry(1, true), tex_entry(2, true)]),
            water_tex: layout("water textures", &[tex_entry(0, true)]),
            atmosphere: layout("atmosphere", &[tex_entry(0, false), depth_entry(1, f)]),
            luminance: layout("luminance", &[tex_entry(2, true)]),
            adapt: layout("adapt", &[tex_entry(2, false), buffer_entry(3, f, uniform)]),
            tonemap: layout("tonemap", &[tex_entry(2, true), tex_entry(4, false), sampler_entry(6)]),
            bloom: layout("bloom", &[tex_entry(0, true), sampler_entry(6)]),
            taa: layout("taa", &[tex_entry(0, false), depth_entry(1, f), tex_entry(5, true), sampler_entry(6)]),
            ssr: layout("water reflections", &[tex_entry(0, true), tex_entry(1, false), sampler_entry(2)]),
            solid: layout("solid depth", &[depth_entry(0, f)]),
            cloud_reach: layout("cloud reach", &[tex_entry(0, false)]),
            clouds: layout("clouds", &[
                tex3d_entry(0),
                tex3d_entry(1),
                tex3d_entry(2),
                tex3d_entry(3),
                sampler_entry(4),
                sampler_entry(5),
                buffer_entry(6, f, uniform),
            ]),
        }
    }
}

const ALPHA_BLEND: wgpu::BlendState = wgpu::BlendState::ALPHA_BLENDING;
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

/// Mixed into what is there by the pass's blend constant.
const SHARE: wgpu::BlendState = {
    let mixed = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Constant,
        dst_factor: wgpu::BlendFactor::OneMinusConstant,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState { color: mixed, alpha: mixed }
};

fn depth_state(write: bool, compare: wgpu::CompareFunction) -> Option<wgpu::DepthStencilState> {
    Some(wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: Default::default(),
        bias: Default::default(),
    })
}

struct PipeDesc<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    module: &'a wgpu::ShaderModule,
    vs: &'a str,
    /// `None`: depth only.
    fs: Option<&'a str>,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    depth: Option<wgpu::DepthStencilState>,
    constants: &'a [(&'a str, f64)],
}

fn pipeline(device: &wgpu::Device, d: PipeDesc) -> wgpu::RenderPipeline {
    let targets = [Some(wgpu::ColorTargetState {
        format: d.format,
        blend: d.blend,
        // A depth-only pipeline still declares the pass's colour target, unwritten.
        write_mask: if d.fs.is_some() { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() },
    })];
    let options = wgpu::PipelineCompilationOptions { constants: d.constants, ..Default::default() };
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
        // Everything is drawn two-sided: the game's meshes mix winding orders freely.
        primitive: Default::default(),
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
/// Position, 1 for ooze (`OceanDarkMesh`) or 0 for clear water, and the way up.
const WATER_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x3];

/// Position, colour and rank, baked light, size and growth.
const PLANT_ATTRS: [wgpu::VertexAttribute; 5] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4, 2 => Unorm8x4, 3 => Unorm8x4, 4 => Float32x2];

impl Pipelines {
    pub fn new(device: &wgpu::Device, layouts: &Layouts) -> Self {
        use wgpu::CompareFunction::{Greater, GreaterEqual};
        let shader = |label: &str, body: &str| {
            let src = format!("{}\n{}\n{body}", include_str!("shaders/bindings.wgsl"), super::COMMON_WGSL);
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let terrain_sh = shader("terrain.wgsl", include_str!("shaders/terrain.wgsl"));
        let mesh_sh = shader("mesh.wgsl", include_str!("shaders/mesh.wgsl"));
        let water_sh = shader("water.wgsl", include_str!("shaders/water.wgsl"));
        let plants_sh = shader("plants.wgsl", include_str!("shaders/plants.wgsl"));
        let cloud_shader = |label: &str, body: &str| shader(label, &format!("{}\n{body}", include_str!("shaders/cloud_field.wgsl")));
        let clouds_sh = cloud_shader("clouds.wgsl", include_str!("shaders/clouds.wgsl"));
        let join_sh = cloud_shader("cloud_join.wgsl", include_str!("shaders/cloud_join.wgsl"));
        let reach_sh = cloud_shader("cloud_reach.wgsl", include_str!("shaders/cloud_reach.wgsl"));
        let post_sh = shader("post.wgsl", &format!("{}\n{}", super::TONE_WGSL, include_str!("shaders/post.wgsl")));

        let layout = |label: &str, groups: &[&wgpu::BindGroupLayout]| pipeline_layout(device, label, groups);
        let frame_only = layout("frame only", &[&layouts.frame]);
        let terrain_layout = layout("terrain", &[&layouts.frame, &layouts.terrain_tex]);
        let mesh_layout = layout("mesh", &[&layouts.frame, &layouts.mesh_tex]);
        let blend_layout = layout("mesh blended", &[&layouts.frame, &layouts.mesh_tex, &layouts.solid]);
        let water_layout = layout("water", &[&layouts.frame, &layouts.water_tex, &layouts.ssr]);
        let clouds_layout = layout("clouds", &[&layouts.frame, &layouts.clouds, &layouts.cloud_reach]);
        let reach_layout = layout("cloud reach", &[&layouts.frame, &layouts.clouds, &layouts.solid]);

        let vertex = |array_stride: u64, attributes: &'static [wgpu::VertexAttribute]| {
            Some(wgpu::VertexBufferLayout { array_stride, step_mode: wgpu::VertexStepMode::Vertex, attributes })
        };
        let terrain_buffers = [vertex(36, &TERRAIN_ATTRS)];
        let mesh_buffers = [vertex(std::mem::size_of::<MeshVertex>() as u64, &MESH_ATTRS), vertex(12, &LIGHT_ATTRS)];
        let water_buffers = [vertex(32, &WATER_ATTRS)];

        let terrain = |label: &str, kind: TerrainKind, blend, depth| {
            pipeline(device, PipeDesc {
                label,
                layout: &terrain_layout,
                module: &terrain_sh,
                vs: "vs_main",
                fs: Some("fs_main"),
                buffers: &terrain_buffers,
                format: HDR_FORMAT,
                blend,
                depth,
                constants: &[("KIND", kind.index() as f64)],
            })
        };
        let mesh = |label: &str, mode: u32, fs: &str, blend: Option<wgpu::BlendState>, write: bool| {
            pipeline(device, PipeDesc {
                label,
                layout: if blend.is_some() { &blend_layout } else { &mesh_layout },
                module: &mesh_sh,
                vs: "vs_main",
                fs: Some(fs),
                buffers: &mesh_buffers,
                format: HDR_FORMAT,
                blend,
                depth: depth_state(write, Greater),
                constants: &[("MODE", mode as f64)],
            })
        };
        let fullscreen = |label: &str, group: &wgpu::BindGroupLayout, fs: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            pipeline(device, PipeDesc {
                label,
                layout: &layout(label, &[&layouts.frame, group]),
                module: &post_sh,
                vs: "vs_fullscreen",
                fs: Some(fs),
                buffers: &[],
                format,
                blend,
                depth: None,
                constants: &[],
            })
        };
        Self {
            terrain_depth: pipeline(device, PipeDesc {
                label: "terrain depth",
                layout: &frame_only,
                module: &terrain_sh,
                vs: "vs_depth",
                fs: None,
                buffers: &terrain_buffers,
                format: HDR_FORMAT,
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            terrain: [TerrainKind::Rock, TerrainKind::Sand, TerrainKind::Snow, TerrainKind::Grass]
                .map(|kind| (kind, terrain("terrain layer", kind, Some(ALPHA_BLEND), depth_state(false, GreaterEqual))))
                .into(),
            cloud_surface: terrain("cloud surface", TerrainKind::Cloud, None, depth_state(true, Greater)),
            mesh_opaque: mesh("mesh opaque", 0, "fs_opaque", None, true),
            mesh_cutout: mesh("mesh cutout", 1, "fs_opaque", None, true),
            mesh_unlit: mesh("mesh unlit", 4, "fs_opaque", None, true),
            mesh_translucent: mesh("mesh translucent", 2, "fs_blend", Some(PREMULTIPLIED), false),
            mesh_glow: mesh("mesh glow", 3, "fs_blend", Some(ADDITIVE), false),
            mesh_spirit: mesh("mesh spirit", 5, "fs_blend", Some(ADDITIVE), false),
            plants: pipeline(device, PipeDesc {
                label: "plants",
                layout: &frame_only,
                module: &plants_sh,
                vs: "vs_main",
                fs: Some("fs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<super::plants::Plant>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &PLANT_ATTRS,
                })],
                format: HDR_FORMAT,
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            cloud_reach: pipeline(device, PipeDesc {
                label: "cloud reach",
                layout: &reach_layout,
                module: &reach_sh,
                vs: "vs_fullscreen",
                fs: Some("fs_reach"),
                buffers: &[],
                format: REACH_FORMAT,
                blend: None,
                depth: None,
                constants: &[],
            }),
            clouds: pipeline(device, PipeDesc {
                label: "clouds",
                layout: &clouds_layout,
                module: &clouds_sh,
                vs: "vs_fullscreen",
                fs: Some("fs_clouds"),
                buffers: &[],
                format: HDR_FORMAT,
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            clouds_quarter: pipeline(device, PipeDesc {
                label: "clouds traced",
                layout: &clouds_layout,
                module: &clouds_sh,
                vs: "vs_fullscreen",
                fs: Some("fs_quarter"),
                buffers: &[],
                format: HDR_FORMAT,
                blend: None,
                depth: None,
                constants: &[],
            }),
            clouds_join: pipeline(device, PipeDesc {
                label: "clouds joined",
                layout: &clouds_layout,
                module: &join_sh,
                vs: "vs_fullscreen",
                fs: Some("fs_join"),
                buffers: &[],
                format: HDR_FORMAT,
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            water: pipeline(device, PipeDesc {
                label: "water",
                layout: &water_layout,
                module: &water_sh,
                vs: "vs_main",
                fs: Some("fs_main"),
                buffers: &water_buffers,
                format: HDR_FORMAT,
                blend: None,
                depth: depth_state(true, Greater),
                constants: &[],
            }),
            atmosphere: fullscreen("atmosphere", &layouts.atmosphere, "fs_atmosphere", HDR_FORMAT, None),
            copy_depth: fullscreen("copy depth", &layouts.atmosphere, "fs_copy_depth", PREV_DEPTH_FORMAT, None),
            taa: fullscreen("taa", &layouts.taa, "fs_taa", HDR_FORMAT, None),
            luminance: fullscreen("luminance", &layouts.luminance, "fs_luminance", LUM_FORMAT, None),
            adapt: fullscreen("adapt", &layouts.adapt, "fs_adapt", LUM_FORMAT, Some(ALPHA_BLEND)),
            bloom_start: fullscreen("bloom start", &layouts.tonemap, "fs_bloom_start", HDR_FORMAT, None),
            bloom_down: fullscreen("bloom down", &layouts.bloom, "fs_bloom_down", HDR_FORMAT, None),
            bloom_up: fullscreen("bloom up", &layouts.bloom, "fs_bloom_up", HDR_FORMAT, Some(SHARE)),
            tonemap: pipeline(device, PipeDesc {
                label: "tonemap",
                layout: &layout("tonemap", &[&layouts.frame, &layouts.tonemap, &layouts.bloom]),
                module: &post_sh,
                vs: "vs_fullscreen",
                fs: Some("fs_tonemap"),
                buffers: &[],
                format: OUTPUT_FORMAT,
                blend: None,
                depth: None,
                constants: &[],
            }),
        }
    }
}

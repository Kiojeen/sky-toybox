//! The stage renderer: kids, props, backdrop, light and post styles in one wgpu scene, with a
//! loaded level drawn underneath by [`crate::level`].
//!
//! The state lives here; each file below adds one part of its behaviour.

mod capture;
mod export;
mod finish;
mod fit;
mod floor;
mod frame;
mod level_layer;
pub mod maps;
mod pipelines;
mod pose;
mod prepare;
mod preview;
pub mod realm;
mod strokes;
mod sync;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wind_tests;
mod uniforms;

use crate::camera::OrbitCamera;
use crate::particles::{OutfitFxKind, PARTICLE_WGSL, ParticleSim, ParticleVertexGpu, extract_outfit_fx};
use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{EulerRot, Mat3, Mat4, Quat, Vec2, Vec3};
use sky_data::game::ktx::{DecodedImage, load_ktx_file};
use sky_data::game::mesh::{Bone, SkyMesh, load_mesh_file};
use sky_data::kid::anim::{AnimCategory, AnimLibrary, ClipSample, embedded_frame_skin};
use sky_data::kid::catalog::{
    AssetCatalog, ClipDriverParams, ClipPlaneDef, ClipReceiverParams, OutfitItem, OutfitSlot, ShaderAlphaMode,
    classify_shader_alpha, hsv_deg_pct_to_rgb,
};
use sky_data::kid::pose::{
    AvatarPose, AvatarSize, CustomPoseBase, CustomPoseState, apply_body_build, apply_breeze, apply_custom_bone_overrides,
    compute_pose_matrices, mesh_has_breeze_bones, skin_custom_vertices,
};
use sky_data::kid::wind::WindFrame;
use sky_data::look::{BackgroundMode, LightRig, LightingPreset, MapAtmosphere, RenderStyle};
use sky_data::scene::{AvatarSceneTransform, MapMeshPlacement, MapStagePreset, MapSurface};
use sky_exchange::scene::{ExportBone, ExportMesh, ExportSceneData, ExportSkeleton};
use std::collections::HashMap;
use std::sync::Arc;

pub use capture::{CaptureRequest, CapturedImage};
use capture::*;
use fit::*;
use floor::*;
pub use floor::ray_box;
pub use level_layer::LevelChoices;
use level_layer::{LevelFrame, LevelLayer, LevelTarget};
use pipelines::*;
use pose::PoseCx;
use strokes::{PartSurface, SetFrame, StrokeField, StrokePainter};
pub use finish::{Finish, Lens};
use finish::FinishTargets;
pub use prepare::PreparedLevel;
pub use uniforms::{AvatarRenderInput, AvatarSyncInput, SceneFrame};
use uniforms::*;

pub struct AvatarRenderState {
    pub texture_id: egui::TextureId,
    /// Pixel size of the frame being rendered: the viewport, or a capture while one is open.
    pub viewport_size: [u32; 2],
    /// Backdrop for the viewport and for captures (see [`BackgroundMode`]).
    pub background: BackgroundMode,
    /// The part of the whole image this frame renders, as `[left, top, width, height]` in
    /// 0..1: `[0, 0, 1, 1]` normally, smaller while a tiled capture renders one piece, so
    /// image-wide effects (backdrop gradient, vignette) stay continuous across pieces.
    pub screen_window: [f32; 4],
    sources: PipelineSources,
    /// Pipelines for the 4x MSAA viewport targets.
    pipelines: ScenePipelines,
    /// Single-sample pipelines for supersampled captures, built on first use.
    pipelines_single: Option<ScenePipelines>,
    /// Painters for the Van Gogh style by sample count, built on first use.
    strokes: Vec<StrokePainter>,
    /// The game's brush-mark textures, by name.
    brush_images: HashMap<String, std::path::PathBuf>,
    /// The finishing pass at the current frame size, while one is used.
    finish: Option<FinishTargets>,
    frame_bgl: wgpu::BindGroupLayout,
    particle_bgl: wgpu::BindGroupLayout,
    particle_bg: wgpu::BindGroup,
    particle_atlas_loaded: bool,
    particle_vb: Option<wgpu::Buffer>,
    particle_vb_cap: usize,
    particle_ib: Option<wgpu::Buffer>,
    particle_ib_cap: usize,
    frame_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    material_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    post_buffer: wgpu::Buffer,
    post_sampler: wgpu::Sampler,

    targets: RenderTargets,
    /// The viewport's targets, parked while a capture renders into its own.
    capture: Option<CaptureSession>,

    pedestal_vb: wgpu::Buffer,
    pedestal_ib: wgpu::Buffer,
    pedestal_ic: u32,
    pedestal_mat_buf: wgpu::Buffer,
    pedestal_bg: wgpu::BindGroup,

    /// Loaded meshes by catalog name (or `path:<file>` for custom files); `None` remembers a failure.
    mesh_cache: HashMap<String, Option<Arc<SkyMesh>>>,
    /// Uploaded textures (`lin:` prefix for linear); `None` remembers a failure.
    tex_cache: HashMap<String, Option<Arc<GpuTextureEntry>>>,
    /// Pixels of the textures added with `insert_generated_texture`, for export.
    generated_rgba: HashMap<String, Arc<(u32, u32, Vec<u8>)>>,
    white_tex: Arc<GpuTextureEntry>,
    black_tex: Arc<GpuTextureEntry>,

    avatars: Vec<AvatarSlotGpu>,
    map_parts: Vec<GpuMapPart>,
    /// A loaded Sky level, drawn by sky-core's level renderer before everything else.
    pub level: LevelLayer,
    /// The placeable under the cursor during a drag: its signature, its part, and its model at the origin.
    ghost_part: Option<(MapMeshPlacement, GpuMapPart, Mat4)>,
    /// Viewport light adjustments on top of the lighting preset.
    pub light_rig: LightRig,
    pub posed_joints: HashMap<String, Vec3>,
    /// Skeleton whose joints fill `posed_joints`; a different one clears the map first.
    posed_joints_src: Option<Arc<SkyMesh>>,
    last_map_sig: (String, Vec<MapMeshPlacement>),
    /// Pictures drawn instead of the game's textures, by texture name.
    repaints: HashMap<String, Arc<(u32, u32, Vec<u8>)>>,
    preview_pipeline: wgpu::RenderPipeline,
    preview_color_tex: wgpu::Texture,
    preview_color_view: wgpu::TextureView,
    preview_depth_view: wgpu::TextureView,
    preview_frame_buf: wgpu::Buffer,
    preview_frame_bg: wgpu::BindGroup,
}

/// The GPU side of a scene that is not on the stage. See [`AvatarRenderState::swap_scene`].
pub struct SceneGpu {
    avatars: Vec<AvatarSlotGpu>,
    map_parts: Vec<GpuMapPart>,
    last_map_sig: (String, Vec<MapMeshPlacement>),
    pub level: LevelLayer,
    posed_joints: HashMap<String, Vec3>,
    posed_joints_src: Option<Arc<SkyMesh>>,
}

impl SceneGpu {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            avatars: vec![AvatarSlotGpu::default()],
            map_parts: Vec::new(),
            last_map_sig: Default::default(),
            level: LevelLayer::new(device),
            posed_joints: HashMap::new(),
            posed_joints_src: None,
        }
    }
}

impl AvatarRenderState {
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let device = &render_state.device;
        let queue = &render_state.queue;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("avatar_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("avatar.wgsl").into()),
        });
        let bg_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop_shader"),
            source: wgpu::ShaderSource::Wgsl(BACKDROP_WGSL.into()),
        });

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        // The stroke painter reads a part's colours per stroke, in its vertex stage.
        let texture_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let material_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                texture_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("avatar_pipeline_layout"),
            bind_group_layouts: &[Some(&frame_bgl), Some(&material_bgl)],
            immediate_size: 0,
        });
        let bg_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bg_pipeline_layout"),
            bind_group_layouts: &[Some(&frame_bgl)],
            immediate_size: 0,
        });

        let particle_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("particle_shader"),
            source: wgpu::ShaderSource::Wgsl(PARTICLE_WGSL.into()),
        });
        let particle_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particle_bgl"),
            entries: &[
                texture_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let particle_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("particle_pipeline_layout"),
            bind_group_layouts: &[Some(&frame_bgl), Some(&particle_bgl)],
            immediate_size: 0,
        });

        let sources = PipelineSources {
            shader,
            bg_shader,
            particle_shader,
            layout: pipeline_layout,
            bg_layout: bg_pipeline_layout,
            particle_layout,
        };
        let pipelines = build_scene_pipelines(device, &sources, SAMPLE_COUNT);
        let preview_pipeline =
            make_avatar_pipeline(device, &sources, "placeable_preview_pipeline", None, true, 1);

        let preview_ext = wgpu::Extent3d {
            width: 96,
            height: 96,
            depth_or_array_layers: 1,
        };
        let preview_color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview_color"),
            size: preview_ext,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let preview_color_view = preview_color_tex.create_view(&Default::default());
        let preview_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview_depth"),
            size: preview_ext,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let preview_depth_view = preview_depth_tex.create_view(&Default::default());
        let preview_frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_frame_buf"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let preview_frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview_frame_bg"),
            layout: &frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: preview_frame_buf.as_entire_binding(),
            }],
        });

        let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame_bg"),
            layout: &frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buffer.as_entire_binding(),
            }],
        });
        let post_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post_uniforms"),
            size: std::mem::size_of::<PostUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("avatar_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let white_tex = Arc::new(upload_rgba_texture(
            device,
            queue,
            &DecodedImage {
                width: 1,
                height: 1,
                srgb: false,
                is_single_channel: false,
                rgba: vec![255, 255, 255, 255],
            },
            "white_1x1",
        ));
        let black_tex = Arc::new(upload_rgba_texture(
            device,
            queue,
            &DecodedImage {
                width: 1,
                height: 1,
                srgb: false,
                is_single_channel: false,
                rgba: vec![0, 0, 0, 255],
            },
            "black_1x1",
        ));

        let init_size = [900, 900];
        let targets = create_targets(device, init_size, &pipelines, &post_buffer, &post_sampler);
        let texture_id = render_state.renderer.write().register_native_texture(
            device,
            &targets.output_view,
            wgpu::FilterMode::Linear,
        );

        let (pedestal_vb, pedestal_ib, pedestal_ic, pedestal_mat_buf, pedestal_bg) =
            create_pedestal(device, queue, &material_bgl, &white_tex, &black_tex, &sampler);

        let particle_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("particle_bg_init"),
            layout: &particle_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        Self {
            texture_id,
            viewport_size: init_size,
            background: BackgroundMode::default(),
            screen_window: [0.0, 0.0, 1.0, 1.0],
            sources,
            pipelines,
            pipelines_single: None,
            strokes: Vec::new(),
            brush_images: HashMap::new(),
            finish: None,
            frame_bgl,
            particle_bgl,
            particle_bg,
            particle_atlas_loaded: false,
            particle_vb: None,
            particle_vb_cap: 0,
            particle_ib: None,
            particle_ib_cap: 0,
            frame_buffer,
            frame_bind_group,
            material_bgl,
            sampler,
            post_buffer,
            post_sampler,
            targets,
            capture: None,
            pedestal_vb,
            pedestal_ib,
            pedestal_ic,
            pedestal_mat_buf,
            pedestal_bg,
            mesh_cache: HashMap::new(),
            tex_cache: HashMap::new(),
            generated_rgba: HashMap::new(),
            white_tex,
            black_tex,
            avatars: vec![AvatarSlotGpu::default()],
            map_parts: Vec::new(),
            level: LevelLayer::new(&render_state.device),
            ghost_part: None,
            light_rig: LightRig::default(),
            posed_joints: HashMap::new(),
            posed_joints_src: None,
            last_map_sig: (String::new(), Vec::new()),
            repaints: HashMap::new(),
            preview_pipeline,
            preview_color_tex,
            preview_color_view,
            preview_depth_view,
            preview_frame_buf,
            preview_frame_bg,
        }
    }

    /// Forgets the sparks and smoke in the air, so what is drawn next does not depend on what
    /// was drawn before.
    pub fn clear_particles(&mut self) {
        for a in &mut self.avatars {
            a.particle_sim = ParticleSim::new();
        }
    }

    /// Trades the scene on the stage (kids, props, level) for another. Films that cut between
    /// scenes keep one of these for each, so a cut uploads nothing.
    pub fn swap_scene(&mut self, other: &mut SceneGpu) {
        std::mem::swap(&mut self.avatars, &mut other.avatars);
        std::mem::swap(&mut self.map_parts, &mut other.map_parts);
        std::mem::swap(&mut self.last_map_sig, &mut other.last_map_sig);
        std::mem::swap(&mut self.level, &mut other.level);
        std::mem::swap(&mut self.posed_joints, &mut other.posed_joints);
        std::mem::swap(&mut self.posed_joints_src, &mut other.posed_joints_src);
    }

    /// Resize the viewport targets (clamped to 64..=the GPU's texture limit).
    pub fn ensure_size(&mut self, render_state: &egui_wgpu::RenderState, size: [u32; 2]) {
        let max = render_state.device.limits().max_texture_dimension_2d.max(64);
        let w = size[0].clamp(64, max);
        let h = size[1].clamp(64, max);
        let current = match &self.capture {
            Some(session) => session.viewport_targets.size,
            None => self.targets.size,
        };
        if current == [w, h] {
            return;
        }
        let targets = create_targets(
            &render_state.device,
            [w, h],
            &self.pipelines,
            &self.post_buffer,
            &self.post_sampler,
        );
        render_state
            .renderer
            .write()
            .update_egui_texture_from_wgpu_texture(
                &render_state.device,
                &targets.output_view,
                wgpu::FilterMode::Linear,
                self.texture_id,
            );
        match &mut self.capture {
            Some(session) => {
                session.viewport_targets = targets;
                session.viewport_size = [w, h];
            }
            None => {
                self.targets = targets;
                self.viewport_size = [w, h];
            }
        }
    }

}

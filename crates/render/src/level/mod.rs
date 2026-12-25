//! The level renderer: draws a Sky level the way the game does.
//!
//! [`scene::load`] reads a level on a background thread into upload-ready
//! [`scene::SceneData`]; [`LevelRenderer::upload_scene`] puts it on the GPU.
//! A frame is then drawn either on its own ([`LevelRenderer::render`], into
//! the renderer's own sRGB output, as the level explorer shows it) or into a host's
//! colour + depth target ([`LevelRenderer::render_into`], as the stage uses it to put the
//! level behind and around its own content).
//!
//! Frame structure (HDR, reverse-Z, infinite far plane like the game):
//! 1. terrain depth pre-pass, then one blended draw per terrain material layer;
//! 2. opaque placed objects, volumetric clouds, water;
//! 3. atmosphere composite (the game's `FogUpsample` scattering) incl. the sky;
//! 4. blended objects (translucent, glow, spirit) which fog themselves;
//! 5. anti-aliasing over time, kept as the next frame's history;
//! 6. luminance measurement + adaptation, tonemap into an sRGB texture;
//! 7. ([`LevelRenderer::render_into`] only) the tonemapped colour and the depth,
//!    converted to the host's projection and units, are written into the
//!    host's targets, which the host then draws over with depth testing.
//!
//! What lives where: [`input`] what a frame is made from, `frame` the passes, `temporal` jitter,
//! history and exposure, `host` pass 7, `pipelines` / `targets` the GPU objects, `upload` /
//! `textures` a level's GPU copy, [`guests`] what visits it, `probe` reading back, [`light_field`] the baked light where somebody stands, `cull` visibility, `plants` grass and flowers; [`load`](mod@load),
//! [`scene`] and [`clouds`] the CPU side.

pub mod clouds;
mod cull;
mod frame;
pub mod guests;
mod host;
pub mod input;
pub mod light_field;
mod load;
mod par;
mod pipelines;
mod plants;
mod probe;
pub mod scene;
mod targets;
mod temporal;
mod textures;
mod upload;

#[cfg(test)]
mod bench;
#[cfg(test)]
mod gates;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod pictures;

use data::game::ktx::Packed;
use glam::{Mat4, Vec3};

pub use host::{HostTarget, host_depth, view_distance};
pub use input::{BALLS_EACH, Caster, FrameInput, FrameMode};
pub(crate) use upload::object_look;

/// What the level's light does, for shaders of others who want it: they bind the frame as `frame`.
pub(crate) const COMMON_WGSL: &str = include_str!("shaders/common.wgsl");
/// Exposure and curve; needs [`LevelRenderer::exposure_view`] bound as `lum_tex`.
pub(crate) const TONE_WGSL: &str = include_str!("shaders/tone.wgsl");

pub const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The previous frame's depth, read by the water's reflection march.
const PREV_DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
/// Bytes of the frame's uniforms.
pub(crate) const FRAME_SIZE: u64 = size_of::<frame::FrameUniform>() as u64;
const LUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const LUM_SIZE: u32 = 16;
/// Pictures of half the size each that bright things are spread over.
const BLOOM_LEVELS: usize = 7;
/// Where a view ray may first meet a cloud, and how far it can go, in metres.
const REACH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
/// One texel of it stands for this many pixels each way (`CLOUD_TILE` in `clouds.wgsl`).
const CLOUD_TILE: u32 = 8;

pub struct LevelRenderer {
    layouts: pipelines::Layouts,
    pipelines: pipelines::Pipelines,
    frame_buf: wgpu::Buffer,
    adapt_buf: wgpu::Buffer,
    /// Material textures: repeat, 16x anisotropic.
    sampler: wgpu::Sampler,
    clamp_sampler: wgpu::Sampler,
    repeat_sampler: wgpu::Sampler,
    /// Frame bindings for when there is no level.
    empty_frame_bg: wgpu::BindGroup,
    /// The adapted average luminance, one texel.
    lum1_view: wgpu::TextureView,
    /// Its value as the frame began, for the scene to read while the frame writes the other.
    lum_last_view: wgpu::TextureView,
    targets: Option<targets::Targets>,
    scene: Option<upload::GpuScene>,
    /// See [`LevelRenderer::set_guests`].
    guests: Option<upload::GpuScene>,
    guest_textures: std::collections::HashMap<String, (wgpu::TextureView, bool)>,
    temporal: temporal::Temporal,
    /// Eye and eye-relative inverse view-projection of the last frame, for turning its depth
    /// buffer back into world positions.
    last_eye: Vec3,
    last_inv_view_proj: Mat4,
    /// One-texel depth reads for [`LevelRenderer::surface_point`], built on first use.
    depth_probe: std::sync::OnceLock<probe::DepthProbe>,
    composite: host::Composite,
    /// Live views trace one pixel of a cloud in four; stills always trace all.
    pub quarter_clouds: bool,
    /// Whether the device takes BC textures as they are (pass it to [`scene::load`]).
    pub packed: Packed,
}

impl LevelRenderer {
    pub fn new(device: &wgpu::Device, packed: Packed) -> Self {
        let layouts = pipelines::Layouts::new(device);
        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let frame_buf = buffer("frame", FRAME_SIZE, uniform);
        let sampler = |label: &str, address: wgpu::AddressMode, anisotropy_clamp: u16, mipmap_filter: wgpu::MipmapFilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: address,
                address_mode_v: address,
                address_mode_w: address,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter,
                anisotropy_clamp,
                ..Default::default()
            })
        };
        use wgpu::{AddressMode, MipmapFilterMode};
        let material = sampler("material", AddressMode::Repeat, 16, MipmapFilterMode::Linear);
        let nothing = buffer("empty storage", 256, wgpu::BufferUsages::STORAGE);
        use wgpu::TextureUsages as T;
        let one_texel = |label: &str, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: LUM_FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let lum1 = one_texel("adapted luminance", T::RENDER_ATTACHMENT | T::TEXTURE_BINDING | T::COPY_SRC);
        let lum_last_view = one_texel("adapted luminance, last frame", T::TEXTURE_BINDING | T::COPY_DST).create_view(&Default::default());
        Self {
            pipelines: pipelines::Pipelines::new(device, &layouts),
            empty_frame_bg: frame::bind_group(device, &layouts.frame, &frame_buf, &material, &nothing, &nothing, &lum_last_view),
            lum_last_view,
            frame_buf,
            adapt_buf: buffer("adapt", 16, uniform),
            sampler: material,
            clamp_sampler: sampler("post", AddressMode::ClampToEdge, 1, MipmapFilterMode::Nearest),
            repeat_sampler: sampler("repeat", AddressMode::Repeat, 1, MipmapFilterMode::Nearest),
            lum1_view: lum1.create_view(&Default::default()),
            targets: None,
            scene: None,
            guests: None,
            guest_textures: Default::default(),
            temporal: Default::default(),
            last_eye: Vec3::ZERO,
            last_inv_view_proj: Mat4::IDENTITY,
            depth_probe: Default::default(),
            composite: host::Composite::new(device),
            quarter_clouds: true,
            layouts,
            packed,
        }
    }

    /// The uniforms of the frame drawn last (`Frame` in `common.wgsl`). One buffer for good.
    pub(crate) fn frame_buffer(&self) -> &wgpu::Buffer {
        &self.frame_buf
    }

    /// The luminance its picture is exposed for, one texel. One texture for good.
    pub(crate) fn exposure_view(&self) -> &wgpu::TextureView {
        &self.lum1_view
    }

    /// Drops the uploaded level (and its GPU memory).
    pub fn clear_scene(&mut self) {
        self.scene = None;
    }

    /// Makes the next live frame start from nothing, as after an upload: no history, the first
    /// jitter offset, exposure measured at once. Two runs of the same frames from here give the
    /// same pictures. (Stills never need it.)
    pub fn restart(&mut self) {
        self.temporal = Default::default();
    }

    /// Moves one uploaded object ([`scene::SceneData::objects`] index) to a
    /// new model matrix (level space).
    pub fn set_object_model(&mut self, queue: &wgpu::Queue, object: usize, model: Mat4) {
        if let Some(scene) = self.scene.as_mut() {
            scene.move_object(queue, object, model);
        }
    }
}

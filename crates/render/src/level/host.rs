//! Pass 7: handing a finished level frame to a host that draws its own content over it.

use glam::Mat4;
use std::collections::HashMap;

use super::LevelRenderer;
use super::frame::set_buffer;
use super::input::FrameInput;
use super::pipelines::{buffer_entry, depth_entry, pipeline_layout, tex_entry};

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
    /// Level surfaces are written with at most this host depth (`1.0` for no limit; for
    /// standard depth hosts, where larger is farther), e.g. to keep them in front of a host
    /// backdrop drawn at a fixed depth that should only fill the sky.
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

/// The depth rows of a projection: `[m22, m32, m23, m33]` (column, row).
fn depth_rows(m: &Mat4) -> [f32; 4] {
    [m.z_axis.z, m.w_axis.z, m.z_axis.w, m.w_axis.w]
}

/// `Params` in `composite.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CompositeParams {
    level: [f32; 4],
    host: [f32; 4],
    /// x = host units per level unit, y = 1 for a transparent sky, z = deepest
    /// depth written for a level surface, w = 1 to write sRGB-encoded values.
    scale: [f32; 4],
    /// xy = pixels the depth buffer is shifted by (anti-aliasing jitter).
    shift: [f32; 4],
}

pub(super) struct Composite {
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    /// One pipeline per host colour format, depth format and sample count.
    pipelines: HashMap<(wgpu::TextureFormat, wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
}

impl Composite {
    pub fn new(device: &wgpu::Device) -> Self {
        let f = wgpu::ShaderStages::FRAGMENT;
        Self {
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("level composite"),
                entries: &[tex_entry(0, false), depth_entry(1, f), buffer_entry(2, f, wgpu::BufferBindingType::Uniform)],
            }),
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("level composite"),
                size: std::mem::size_of::<CompositeParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            pipelines: HashMap::new(),
        }
    }

    fn pipeline(&mut self, device: &wgpu::Device, target: &HostTarget) -> &wgpu::RenderPipeline {
        let layout = &self.layout;
        self.pipelines.entry((target.format, target.depth_format, target.sample_count)).or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("composite.wgsl"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shaders/composite.wgsl").into()),
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("level composite"),
                layout: Some(&pipeline_layout(device, "level composite", &[layout])),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    targets: &[Some(target.format.into())],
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
        })
    }
}

impl LevelRenderer {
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
    /// encoded) when there is neither a scene nor guests.
    pub fn render_into(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: &FrameInput,
        target: &HostTarget,
    ) -> bool {
        if self.scene.is_none() && self.guests.is_none() {
            return false;
        }
        self.resize(device, target.size[0], target.size[1]);
        if !self.encode(device, queue, encoder, input) {
            return false;
        }
        let Some(targets) = self.targets.as_ref() else {
            return false;
        };
        let shift = self.temporal.last_shift;
        let params = CompositeParams {
            level: depth_rows(&input.proj),
            host: depth_rows(&target.depth_proj),
            scale: [
                target.units_per_level,
                if target.transparent_sky { 1.0 } else { 0.0 },
                target.max_surface_depth,
                if target.encoded_output { 1.0 } else { 0.0 },
            ],
            shift: [shift.x, shift.y, 0.0, 0.0],
        };
        set_buffer(device, encoder, &self.composite.params, bytemuck::bytes_of(&params));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("level composite"),
            layout: &self.composite.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&targets.output_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&targets.depth_view) },
                wgpu::BindGroupEntry { binding: 2, resource: self.composite.params.as_entire_binding() },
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
        pass.set_pipeline(self.composite.pipeline(device, target));
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn level_depth_maps_into_a_scaled_host_projection() {
        // The level: reverse-Z, infinite far plane, in level units.
        let level = Mat4::perspective_infinite_reverse_rh(0.8, 1.5, 0.02);
        // The host: standard depth, finite far plane, 10 host units per level unit.
        let host = Mat4::perspective_rh(0.8, 1.5, 0.2, 2500.0);
        for distance in [0.05f32, 1.0, 7.5, 120.0] {
            let d = level.project_point3(Vec3::new(0.0, 0.0, -distance)).z;
            let back = view_distance(depth_rows(&level), d);
            assert!((back - distance).abs() < distance * 1e-4, "{distance} -> {back}");
            let want = host.project_point3(Vec3::new(0.0, 0.0, -distance * 10.0)).z;
            let got = host_depth(depth_rows(&host), back * 10.0);
            assert!((got - want).abs() < 1e-5, "{distance}: {got} vs {want}");
        }
        // Nothing drawn: the host's far end; beyond the far plane: clamped to it.
        assert_eq!(view_distance(depth_rows(&level), 0.0), f32::INFINITY);
        assert!((host_depth(depth_rows(&host), f32::INFINITY) - 1.0).abs() < 1e-3);
        assert_eq!(host_depth(depth_rows(&host), 1.0e6), 1.0);
        // A reverse-Z host puts the sky at 0.
        assert_eq!(host_depth(depth_rows(&level), f32::INFINITY), 0.0);
    }
}

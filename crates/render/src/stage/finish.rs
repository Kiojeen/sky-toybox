//! The last pass: lens blur, colour grade, grain, dissolves and dips to a colour. Films use it;
//! a frame that asks for none of it skips the pass.
use super::*;

/// Blur behind and in front of the plane in focus, from real lens numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub f_stop: f32,
    /// Distance in focus, studio units.
    pub focus: f32,
    /// How far in front of and behind the focus everything stays fully sharp, studio units: the
    /// depth of a kid, so all of it is sharp and only what is around it blurs.
    pub sharp: [f32; 2],
}

impl Lens {
    pub fn new(f_stop: f32, focus: f32) -> Self {
        Self { f_stop, focus, sharp: [0.0; 2] }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Finish {
    pub lens: Option<Lens>,
    /// Stops.
    pub exposure: f32,
    /// -1 to 1.
    pub contrast: f32,
    /// -1 (grey) to 1.
    pub saturation: f32,
    /// -1 (cool) to 1 (warm).
    pub warmth: f32,
    /// 0 to 1.
    pub vignette: f32,
    pub grain: f32,
    /// Keep the picture for a dissolve instead of showing it.
    pub keep: bool,
    /// Lay this picture over the kept one, this much (0 to 1).
    pub over: Option<f32>,
    /// A grey value over everything, and how much of it.
    pub dip: Option<(f32, f32)>,
}

impl Finish {
    pub fn is_needed(&self) -> bool {
        *self != Self::default()
    }
}

/// One studio unit in millimetres: a kid, about 15 units, is about 1.1 m tall.
const UNIT_MM: f32 = 74.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    /// Width, height, 1/w, 1/h of the target.
    size: [f32; 4],
    /// This target within the whole image: left, top, width, height (0 to 1).
    window: [f32; 4],
    /// Near, far, focus distance (units), blur radius in pixels of something at infinity.
    lens: [f32; 4],
    /// Nearest and farthest distance that stay sharp (units), unused, unused.
    zone: [f32; 4],
    /// Exposure, contrast, saturation, warmth.
    grade: [f32; 4],
    /// Vignette, grain, time, pixels per 1/1000 of the image height.
    film: [f32; 4],
    /// Share of the kept picture, dip grey, dip amount, largest blur radius in pixels.
    mix: [f32; 4],
}

pub(super) struct FinishTargets {
    size: [u32; 2],
    samples: u32,
    input: wgpu::TextureView,
    kept: wgpu::TextureView,
    uniforms: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    /// The depth the bind groups read. A capture brings targets of its own, often of the same
    /// size: the lens must read this frame's depth, not one left from before.
    depth: wgpu::TextureView,
    /// Reads the kept picture; for the pass that lays one over it.
    bind: wgpu::BindGroup,
    /// Without the kept picture, for the pass that writes it.
    bind_alone: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
}

impl FinishTargets {
    fn new(device: &wgpu::Device, targets: &RenderTargets, blank: &wgpu::TextureView, sampler: &wgpu::Sampler) -> Self {
        let tex = |label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: targets.size[0], height: targets.size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: SCENE_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let (input, kept) = (tex("finish_input"), tex("finish_kept"));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("finish_uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let picture = |sample_type, multisampled| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        };
        let colour = wgpu::TextureSampleType::Float { filterable: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("finish_bgl"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                ),
                entry(1, picture(colour, false)),
                entry(2, picture(wgpu::TextureSampleType::Depth, targets.samples > 1)),
                entry(3, picture(colour, false)),
                entry(4, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let (with, alone) = bind_groups(device, &layout, &uniforms, &input, &targets.depth_view, &kept, blank, sampler);
        let depth = if targets.samples > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("finish_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("finish.wgsl").replace("DEPTH_TEXTURE", depth).into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("finish_pipeline"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("finish_layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: SCENE_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let depth = targets.depth_view.clone();
        Self { size: targets.size, samples: targets.samples, input, kept, uniforms, layout, depth, bind: with, bind_alone: alone, pipeline }
    }

    /// Reads `depth` from now on, when that is another texture than before.
    fn follow_depth(&mut self, device: &wgpu::Device, depth: &wgpu::TextureView, blank: &wgpu::TextureView, sampler: &wgpu::Sampler) {
        if self.depth == *depth {
            return;
        }
        (self.bind, self.bind_alone) = bind_groups(device, &self.layout, &self.uniforms, &self.input, depth, &self.kept, blank, sampler);
        self.depth = depth.clone();
    }

    /// Where the frame is drawn before this pass.
    pub(super) fn input(&self) -> &wgpu::TextureView {
        &self.input
    }

    pub(super) fn run(&self, encoder: &mut wgpu::CommandEncoder, finish: &Finish, output: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("finish_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: if finish.keep { &self.kept } else { output },
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, if finish.keep { &self.bind_alone } else { &self.bind }, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// With the kept picture, and without it for the pass that writes it.
#[allow(clippy::too_many_arguments)]
fn bind_groups(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniforms: &wgpu::Buffer,
    input: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    kept: &wgpu::TextureView,
    blank: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> (wgpu::BindGroup, wgpu::BindGroup) {
    let bind = |kept: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("finish_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(input) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(kept) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        })
    };
    (bind(kept), bind(blank))
}

/// Blur radius, as a share of the image height, of something infinitely far away.
fn far_blur(lens: Lens, fov_deg: f32) -> f32 {
    let f = crate::camera::fov_to_focal_mm(fov_deg);
    let focus = (lens.focus * UNIT_MM).max(f * 1.5);
    // The blur circle on a 24 mm high sensor; half of it is the radius.
    f * f / (lens.f_stop.max(0.5) * (focus - f)) / 24.0 * 0.5
}

impl AvatarRenderState {
    pub(super) fn prepare_finish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &OrbitCamera,
        finish: Finish,
        time: f32,
        px_scale: f32,
    ) {
        let t = &self.targets;
        if self.finish.as_ref().is_none_or(|f| (f.size, f.samples) != (t.size, t.samples)) {
            self.finish = Some(FinishTargets::new(device, t, &self.white_tex.view, &self.post_sampler));
        }
        let Some(f) = &mut self.finish else { return };
        f.follow_depth(device, &t.depth_view, &self.white_tex.view, &self.post_sampler);
        let full_h = px_scale * 1000.0;
        let (focus, blur) = finish.lens.map_or((1.0, 0.0), |l| (l.focus.max(0.1), far_blur(l, camera.fov_deg) * full_h));
        let zone = finish.lens.map_or([focus; 2], |l| [(focus - l.sharp[0].max(0.0)).max(0.1), focus + l.sharp[1].max(0.0)]);
        let [w, h] = t.size.map(|v| v as f32);
        let u = Uniforms {
            size: [w, h, 1.0 / w, 1.0 / h],
            window: self.screen_window,
            lens: [CAM_NEAR, CAM_FAR, focus, blur],
            zone: [zone[0], zone[1], 0.0, 0.0],
            grade: [finish.exposure, finish.contrast, finish.saturation, finish.warmth],
            film: [finish.vignette, finish.grain, time, px_scale],
            mix: [
                1.0 - finish.over.unwrap_or(1.0).clamp(0.0, 1.0),
                finish.dip.map_or(0.0, |d| d.0),
                finish.dip.map_or(0.0, |d| d.1.clamp(0.0, 1.0)),
                full_h * 0.028,
            ],
        };
        queue.write_buffer(&f.uniforms, 0, bytemuck::bytes_of(&u));
    }
}

#[cfg(test)]
mod lens_tests {
    use super::*;

    #[test]
    fn blur_follows_the_lens() {
        let at = |f_stop, focus, mm| far_blur(Lens::new(f_stop, focus), crate::camera::focal_mm_to_fov(mm));
        // 50 mm at f/2 on a kid two metres away: the far background blurs to about 1.3% of the height.
        assert!((at(2.0, 27.0, 50.0) - 0.0134).abs() < 0.002, "{}", at(2.0, 27.0, 50.0));
        assert!(at(8.0, 27.0, 50.0) < at(2.0, 27.0, 50.0));
        assert!(at(2.0, 27.0, 85.0) > at(2.0, 27.0, 50.0));
        assert!(at(2.0, 100.0, 50.0) < at(2.0, 27.0, 50.0));
    }
}

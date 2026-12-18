//! The pipelines that paint strokes over a part or over the whole frame.

use super::brush::BrushMarks;
use super::*;

const COMMON: &str = include_str!("../strokes.wgsl");
const KID: &str = include_str!("../strokes_kid.wgsl");
const SCENE: &str = include_str!("../strokes_scene.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniforms {
    inv_view_proj: [[f32; 4]; 4],
    size: [f32; 4],
    grid: [f32; 4],
}

/// The frame `paint_scene` covers.
pub struct SetFrame<'a> {
    pub color: &'a wgpu::TextureView,
    /// The resolved picture so far; must allow `COPY_SRC`.
    pub scene: &'a wgpu::Texture,
    pub depth: &'a wgpu::TextureView,
    pub size: [u32; 2],
    pub view_proj: Mat4,
    /// Pixels per 1/1000 of the whole image's height.
    pub px_scale: f32,
    pub paint_sky: bool,
}

pub struct StrokePainter {
    samples: u32,
    kid: wgpu::RenderPipeline,
    surface: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    brush_bg: wgpu::BindGroup,
    scene_bgl: wgpu::BindGroupLayout,
    scene_buf: wgpu::Buffer,
    scene_samp: wgpu::Sampler,
    /// Copy of the picture strokes take their colours from.
    copy: Option<wgpu::Texture>,
}

impl StrokePainter {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        samples: u32,
        images: &HashMap<String, std::path::PathBuf>,
    ) -> Self {
        let marks = images
            .get("BrushstrokeMask")
            .zip(images.get("BrushstrokeSh"))
            .and_then(|(m, n)| BrushMarks::load(m, n))
            .unwrap_or_else(BrushMarks::drawn);
        let extent = wgpu::Extent3d {
            width: marks.size[0],
            height: marks.size[1],
            depth_or_array_layers: marks.layers.len() as u32,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("brush_marks"),
            size: extent,
            mip_level_count: marks.layers[0].len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (l, mips) in marks.layers.iter().enumerate() {
            for (m, px) in mips.iter().enumerate() {
                let (w, h) = ((extent.width >> m).max(1), (extent.height >> m).max(1));
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: m as u32,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: l as u32 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    px,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
        }
        let linear = |label: &str, aniso: u16| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: aniso,
                ..Default::default()
            })
        };
        let brush_samp = linear("brush_sampler", 4);
        let tex_entry = |binding, visibility, sample_type, view_dimension, multisampled| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension, multisampled },
            count: None,
        };
        let samp_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let (vs, fs) = (wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT);
        let brush_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("brush_bgl"),
            entries: &[tex_entry(0, fs, float, wgpu::TextureViewDimension::D2Array, false), samp_entry(1, fs)],
        });
        let brush_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brush_bg"),
            layout: &brush_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&tex.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    })),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&brush_samp) },
            ],
        });
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stroke_scene_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: vs,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex_entry(1, vs, float, wgpu::TextureViewDimension::D2, false),
                tex_entry(2, vs, wgpu::TextureSampleType::Depth, wgpu::TextureViewDimension::D2, samples > 1),
                samp_entry(3, vs),
            ],
        });

        let shader = |label: &str, body: &str| {
            let depth = if samples > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
            let src = format!("const SAMPLES: u32 = {samples}u;\n{COMMON}\n{body}").replace("DEPTH_TEXTURE", depth);
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let pipeline = |label: &str, module: &wgpu::ShaderModule, entry: [&str; 2], group1: &wgpu::BindGroupLayout, instanced: bool| {
            let attrs = wgpu::vertex_attr_array![
                0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
                7 => Float32x4, 8 => Float32x4
            ];
            let instance = Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<KidStroke>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attrs,
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(frame_bgl), Some(group1), Some(&brush_bgl)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(entry[0]),
                    buffers: if instanced { std::slice::from_ref(&instance) } else { &[] },
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(entry[1]),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    // Scene strokes read the depth buffer as they draw, so they cannot write it.
                    depth_write_enabled: Some(instanced),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
                multiview_mask: None,
                cache: None,
            })
        };
        let kid_shader = shader("kid_strokes", KID);
        let scene_shader = shader("scene_strokes", SCENE);
        Self {
            samples,
            kid: pipeline("kid_strokes", &kid_shader, ["vs_kid", "fs_kid"], material_bgl, true),
            surface: pipeline("surface_strokes", &scene_shader, ["vs_surface", "fs_scene"], &scene_bgl, false),
            sky: pipeline("strokes", &scene_shader, ["vs_sky", "fs_scene"], &scene_bgl, false),
            brush_bg,
            scene_bgl,
            scene_buf: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stroke_scene_uniforms"),
                size: std::mem::size_of::<SceneUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            scene_samp: linear("stroke_scene_sampler", 1),
            copy: None,
        }
    }

    /// Sample count the pipelines were built for.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// Covers everything drawn so far with strokes of its own colours.
    pub fn paint_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame_bg: &wgpu::BindGroup,
        f: &SetFrame,
    ) {
        let extent = wgpu::Extent3d { width: f.size[0], height: f.size[1], depth_or_array_layers: 1 };
        let copy = self.copy.take().filter(|t| t.size() == extent).unwrap_or_else(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("stroke_scene_copy"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: f.scene.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        encoder.copy_texture_to_texture(f.scene.as_image_copy(), copy.as_image_copy(), extent);

        let ps = f.px_scale.max(0.25);
        let cell = 14.0 * ps;
        let (cols, rows) = ((f.size[0] as f32 / cell).ceil().max(1.0), (f.size[1] as f32 / cell).ceil().max(1.0));
        let uniforms = SceneUniforms {
            inv_view_proj: f.view_proj.inverse().to_cols_array_2d(),
            size: [f.size[0] as f32, f.size[1] as f32, ps, if f.paint_sky { 1.0 } else { 0.0 }],
            grid: [cols, rows, cell, SKY_STROKES as f32],
        };
        queue.write_buffer(&self.scene_buf, 0, bytemuck::bytes_of(&uniforms));
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stroke_scene_bg"),
            layout: &self.scene_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.scene_buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&copy.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(f.depth) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.scene_samp) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene_strokes"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: f.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            // Read-only: the same depth is bound for the vertex shader.
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: f.depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, &bg, &[]);
        pass.set_bind_group(2, &self.brush_bg, &[]);
        if f.paint_sky {
            pass.set_pipeline(&self.sky);
            pass.draw(0..STRIP, 0..SKY_STROKES);
        }
        pass.set_pipeline(&self.surface);
        pass.draw(0..STRIP, 0..(cols * rows) as u32 * 3);
        drop(pass);
        self.copy = Some(copy);
    }

    /// Draws a part's strokes; `material` is the part's own bind group. Leaves the stroke
    /// pipeline set.
    pub fn paint_kid(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame_bg: &wgpu::BindGroup,
        material: &wgpu::BindGroup,
        field: &StrokeField,
    ) {
        if field.count == 0 {
            return;
        }
        pass.set_pipeline(&self.kid);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, material, &[]);
        pass.set_bind_group(2, &self.brush_bg, &[]);
        pass.set_vertex_buffer(0, field.buffer.slice(..));
        pass.draw(0..STRIP, 0..field.count);
    }
}

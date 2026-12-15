//! Shaders, pipelines and render targets.
use super::*;

/// Shader modules and layouts the scene pipelines are built from.
pub(super) struct PipelineSources {
    pub(super) shader: wgpu::ShaderModule,
    pub(super) bg_shader: wgpu::ShaderModule,
    pub(super) particle_shader: wgpu::ShaderModule,
    pub(super) layout: wgpu::PipelineLayout,
    pub(super) bg_layout: wgpu::PipelineLayout,
    pub(super) particle_layout: wgpu::PipelineLayout,
}

/// Every pipeline that draws into the scene targets, for one sample count.
pub(super) struct ScenePipelines {
    pub(super) samples: u32,
    pub(super) opaque: wgpu::RenderPipeline,
    pub(super) blend: wgpu::RenderPipeline,
    pub(super) bg: wgpu::RenderPipeline,
    pub(super) particle_alpha: wgpu::RenderPipeline,
    pub(super) particle_add: wgpu::RenderPipeline,
    pub(super) post: wgpu::RenderPipeline,
    pub(super) post_bgl: wgpu::BindGroupLayout,
}

/// Colour/depth targets of one frame size. The scene renders into `scene_view` when the
/// style has a post pass (which then writes `output`), otherwise straight into `output`.
pub(super) struct RenderTargets {
    pub(super) size: [u32; 2],
    pub(super) samples: u32,
    pub(super) msaa_view: Option<wgpu::TextureView>,
    pub(super) scene: wgpu::Texture,
    pub(super) scene_view: wgpu::TextureView,
    pub(super) depth_view: wgpu::TextureView,
    pub(super) output: wgpu::Texture,
    pub(super) output_view: wgpu::TextureView,
    pub(super) post_bg: wgpu::BindGroup,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct PostUniforms {
    pub(super) size: [f32; 4],
    pub(super) params: [f32; 4],
    pub(super) depth: [f32; 4],
    pub(super) extra: [f32; 4],
}

/// Near and far planes of `OrbitCamera::view_proj`, for reading the depth buffer.
pub(super) const CAM_NEAR: f32 = 0.2;
pub(super) const CAM_FAR: f32 = 2500.0;
/// Largest frame a capture renders (after supersampling), in pixels.
pub(super) const MAX_CAPTURE_PIXELS: u64 = 48_000_000;

pub(super) const POST_WGSL: &str = include_str!("post.wgsl");

pub(super) const BACKDROP_WGSL: &str = include_str!("backdrop.wgsl");

pub(super) const SAMPLE_COUNT: u32 = 4;
pub(super) const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub(super) fn vertex_attrs() -> [wgpu::VertexAttribute; 6] {
    wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x2,
        3 => Float32x2,
        4 => Float32x2,
        5 => Float32,
    ]
}

pub(super) fn make_avatar_pipeline(
    device: &wgpu::Device,
    src: &PipelineSources,
    label: &str,
    blend: Option<wgpu::BlendState>,
    depth_write: bool,
    samples: u32,
) -> wgpu::RenderPipeline {
    let attrs = vertex_attrs();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&src.layout),
        vertex: wgpu::VertexState {
            module: &src.shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<VertexGpu>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attrs,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &src.shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(depth_write),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

pub(super) fn build_scene_pipelines(device: &wgpu::Device, src: &PipelineSources, samples: u32) -> ScenePipelines {
    let multisample = wgpu::MultisampleState {
        count: samples,
        mask: !0,
        alpha_to_coverage_enabled: false,
    };
    let bg = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bg_pipeline"),
        layout: Some(&src.bg_layout),
        vertex: wgpu::VertexState {
            module: &src.bg_shader,
            entry_point: Some("vs_bg"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &src.bg_shader,
            entry_point: Some("fs_bg"),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            // Drawn at 0.9999: everywhere on a cleared frame, only the sky behind a level.
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample,
        multiview_mask: None,
        cache: None,
    });
    let opaque = make_avatar_pipeline(device, src, "avatar_opaque_pipeline", None, true, samples);
    let blend = make_avatar_pipeline(
        device,
        src,
        "avatar_blend_pipeline",
        Some(wgpu::BlendState::ALPHA_BLENDING),
        false,
        samples,
    );
    let particle_attrs = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x2,
        2 => Float32x4,
    ];
    let make_particle_pipeline = |label: &str, blend: wgpu::BlendState| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&src.particle_layout),
            vertex: wgpu::VertexState {
                module: &src.particle_shader,
                entry_point: Some("vs_particle"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<ParticleVertexGpu>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &particle_attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &src.particle_shader,
                entry_point: Some("fs_particle"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            multiview_mask: None,
            cache: None,
        })
    };
    let particle_alpha = make_particle_pipeline("particle_alpha_pipeline", wgpu::BlendState::ALPHA_BLENDING);
    let particle_add = make_particle_pipeline(
        "particle_add_pipeline",
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            },
        },
    );

    let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("post_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: samples > 1,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let depth_ty = if samples > 1 {
        "texture_depth_multisampled_2d"
    } else {
        "texture_depth_2d"
    };
    let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("post_shader"),
        source: wgpu::ShaderSource::Wgsl(POST_WGSL.replace("DEPTH_TEXTURE", depth_ty).into()),
    });
    let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("post_layout"),
        bind_group_layouts: &[Some(&post_bgl)],
        immediate_size: 0,
    });
    let post = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("post_pipeline"),
        layout: Some(&post_layout),
        vertex: wgpu::VertexState {
            module: &post_shader,
            entry_point: Some("vs_post"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &post_shader,
            entry_point: Some("fs_post"),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    ScenePipelines {
        samples,
        opaque,
        blend,
        bg,
        particle_alpha,
        particle_add,
        post,
        post_bgl,
    }
}

pub(super) fn create_targets(
    device: &wgpu::Device,
    size: [u32; 2],
    pipelines: &ScenePipelines,
    post_buffer: &wgpu::Buffer,
    post_sampler: &wgpu::Sampler,
) -> RenderTargets {
    let samples = pipelines.samples;
    let extent = wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    };
    let tex = |label: &str, sample_count: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let msaa_view = (samples > 1).then(|| {
        tex("avatar_msaa", samples, SCENE_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT)
            .create_view(&Default::default())
    });
    let scene = tex(
        "avatar_scene",
        1,
        SCENE_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
    );
    let output = tex(
        "avatar_output",
        1,
        SCENE_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let depth = tex(
        "avatar_depth",
        samples,
        wgpu::TextureFormat::Depth32Float,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let scene_view = scene.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let post_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("post_bg"),
        layout: &pipelines.post_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: post_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&scene_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&depth_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(post_sampler),
            },
        ],
    });
    RenderTargets {
        size,
        samples,
        msaa_view,
        scene,
        scene_view,
        depth_view,
        output_view: output.create_view(&Default::default()),
        output,
        post_bg,
    }
}

pub(super) fn upload_rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    img: &DecodedImage,
    label: &str,
) -> GpuTextureEntry {
    let format = if img.srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let size = wgpu::Extent3d {
        width: img.width.max(1),
        height: img.height.max(1),
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &img.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: Some(size.height),
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    GpuTextureEntry {
        _texture: texture,
        view,
    }
}

pub(super) fn create_pedestal(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    material_bgl: &wgpu::BindGroupLayout,
    white_tex: &GpuTextureEntry,
    black_tex: &GpuTextureEntry,
    sampler: &wgpu::Sampler,
) -> (
    wgpu::Buffer,
    wgpu::Buffer,
    u32,
    wgpu::Buffer,
    wgpu::BindGroup,
) {
    // Clean two-step circular dais: soft top pad on a slightly wider foot.
    let segs = 72usize;
    let r_pad = 5.6f32;
    let r_step = 6.4f32;
    let r_foot = 6.7f32;
    // The soles of a standing kid are at -0.19. `sky-exchange`'s `world.py` has the same numbers.
    let y_pad = -0.18f32;
    let y_step = -0.4f32;
    let y_foot = -0.75f32;
    let mut verts = Vec::with_capacity(segs * 8 + 3);
    let mut indices = Vec::with_capacity(segs * 30);

    let push = |verts: &mut Vec<VertexGpu>, pos: [f32; 3], normal: [f32; 3], ao: f32| {
        verts.push(VertexGpu {
            pos,
            normal,
            uv0: [0.5, 0.5],
            uv1: [0.5, 0.5],
            uv2: [0.5, 0.5],
            ao,
        });
    };

    let fan = |indices: &mut Vec<u32>, center: u32, ring: u32, segs: usize, flip: bool| {
        for i in 0..segs {
            let a = ring + i as u32;
            let b = ring + ((i + 1) % segs) as u32;
            if flip {
                indices.extend_from_slice(&[center, b, a]);
            } else {
                indices.extend_from_slice(&[center, a, b]);
            }
        }
    };
    let band = |indices: &mut Vec<u32>, top: u32, bot: u32, segs: usize| {
        for i in 0..segs {
            let t0 = top + i as u32;
            let t1 = top + ((i + 1) % segs) as u32;
            let b0 = bot + i as u32;
            let b1 = bot + ((i + 1) % segs) as u32;
            indices.extend_from_slice(&[t0, b0, b1, t0, b1, t1]);
        }
    };

    let pad_c = 0u32;
    push(&mut verts, [0.0, y_pad, 0.0], [0.0, 1.0, 0.0], 1.0);
    let pad_ring = 1u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        push(
            &mut verts,
            [a.cos() * r_pad, y_pad, a.sin() * r_pad],
            [0.0, 1.0, 0.0],
            0.92,
        );
    }
    fan(&mut indices, pad_c, pad_ring, segs, false);

    let pad_side_t = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let (c, s) = (a.cos(), a.sin());
        push(&mut verts, [c * r_pad, y_pad, s * r_pad], [c, 0.0, s], 0.78);
    }
    let pad_side_b = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let (c, s) = (a.cos(), a.sin());
        push(&mut verts, [c * r_pad, y_step, s * r_pad], [c, 0.0, s], 0.72);
    }
    band(&mut indices, pad_side_t, pad_side_b, segs);

    let step_inner = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        push(
            &mut verts,
            [a.cos() * r_pad, y_step, a.sin() * r_pad],
            [0.0, 1.0, 0.0],
            0.7,
        );
    }
    let step_outer = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        push(
            &mut verts,
            [a.cos() * r_step, y_step, a.sin() * r_step],
            [0.0, 1.0, 0.0],
            0.62,
        );
    }
    for i in 0..segs {
        let i0 = step_inner + i as u32;
        let i1 = step_inner + ((i + 1) % segs) as u32;
        let o0 = step_outer + i as u32;
        let o1 = step_outer + ((i + 1) % segs) as u32;
        indices.extend_from_slice(&[i0, o0, o1, i0, o1, i1]);
    }

    let foot_t = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let (c, s) = (a.cos(), a.sin());
        push(&mut verts, [c * r_step, y_step, s * r_step], [c, 0.05, s], 0.48);
    }
    let foot_b = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let (c, s) = (a.cos(), a.sin());
        push(
            &mut verts,
            [c * r_foot, y_foot, s * r_foot],
            [c, -0.05, s],
            0.36,
        );
    }
    band(&mut indices, foot_t, foot_b, segs);

    let under_c = verts.len() as u32;
    push(&mut verts, [0.0, y_foot, 0.0], [0.0, -1.0, 0.0], 0.28);
    let under_r = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        push(
            &mut verts,
            [a.cos() * r_foot, y_foot, a.sin() * r_foot],
            [0.0, -1.0, 0.0],
            0.28,
        );
    }
    fan(&mut indices, under_c, under_r, segs, true);

    let vb = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pedestal_vb"),
        size: (verts.len() * std::mem::size_of::<VertexGpu>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&vb, 0, bytemuck::cast_slice(&verts));

    let ib = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pedestal_ib"),
        size: (indices.len() * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ib, 0, bytemuck::cast_slice(&indices));

    let mat = MaterialUniforms {
        model: Mat4::IDENTITY.to_cols_array_2d(),
        tint_color: [1.0; 4],
        primary_dye: [0.0; 4],
        secondary_dye: [0.0; 4],
        flags: [0.0, 0.0, 1.0, 0.0],
        clip_origin_a: [0.0; 4],
        clip_normal_a: [0.0; 4],
        clip_origin_b: [0.0; 4],
        clip_normal_b: [0.0; 4],
        clip_origin_c: [0.0; 4],
        clip_normal_c: [0.0; 4],
        clip_params: [0.0; 4],
        fx_params: [0.0; 4],
    };
    let mat_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pedestal_mat"),
        size: std::mem::size_of::<MaterialUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&mat_buf, 0, bytemuck::bytes_of(&mat));

    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pedestal_bg"),
        layout: material_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: mat_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&white_tex.view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&black_tex.view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&black_tex.view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });

    (vb, ib, indices.len() as u32, mat_buf, bg)
}


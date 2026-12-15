//! The texture view on the graphics card: an egui paint callback that draws image A (and B when
//! comparing) with the view settings applied in `viewer.wgsl`. Images are uploaded with a mip
//! chain made on the CPU and read with `textureLoad`, so 8-bit and float data go through one
//! pipeline without samplers.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;

/// Uniform slots: one per callback drawn in a frame (A, B side by side, atlas mode).
const SLOTS: usize = 3;

/// Images: A, B (compare) and the sheet open in atlas mode, which is drawn by the
/// callback with this slot and keeps A and B as they are.
pub const ATLAS_SLOT: usize = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Uniforms {
    pub rect: [f32; 4],
    pub view: [f32; 4],
    pub sizes: [f32; 4],
    pub channels: [f32; 4],
    pub bg: [f32; 4],
    pub tone: [f32; 4],
    pub mode: [f32; 4],
    pub light: [f32; 4],
    pub extra: [f32; 4],
    pub extra2: [f32; 4],
    /// Light and dark shade of the checker.
    pub checker: [f32; 4],
}

/// Checker shades of the texture viewer.
pub const CHECKER: [f32; 4] = [0.80, 0.62, 0.0, 0.0];
/// Behind white shapes, which would vanish on the light one.
pub const CHECKER_DARK: [f32; 4] = [0.23, 0.18, 0.0, 0.0];

/// Pixels to upload: RGBA8 or RGBA f32, each with its mip chain (largest first).
pub enum UploadLevels {
    Rgba8(Vec<Vec<u8>>),
    F32(Vec<Vec<f32>>),
}

struct Slot {
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    levels: u32,
}

struct Resources {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: Vec<wgpu::Buffer>,
    bind_groups: Vec<Option<(u64, wgpu::BindGroup)>>,
    images: [Option<Slot>; 3],
    dummy: wgpu::TextureView,
    version: u64,
}

/// Creates the pipeline in the renderer's callback resources, the first time.
pub fn init(gpu: &egui_wgpu::RenderState) {
    if gpu.renderer.read().callback_resources.contains::<Resources>() {
        return;
    }
    let device = &gpu.device;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("texture viewer"),
        source: wgpu::ShaderSource::Wgsl(include_str!("viewer.wgsl").into()),
    });
    let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("texture viewer"),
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
            tex_entry(1),
            tex_entry(2),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("texture viewer"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("texture viewer"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: gpu.target_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let uniforms = (0..SLOTS)
        .map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("texture viewer uniforms"),
                size: std::mem::size_of::<Uniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
        .collect();
    let dummy = create_texture(gpu, 1, 1, &UploadLevels::Rgba8(vec![vec![0, 0, 0, 0]])).0;
    let res = Resources {
        pipeline,
        layout,
        uniforms,
        bind_groups: (0..SLOTS).map(|_| None).collect(),
        images: [None, None, None],
        dummy,
        version: 1,
    };
    gpu.renderer.write().callback_resources.insert(res);
}

fn create_texture(gpu: &egui_wgpu::RenderState, w: u32, h: u32, levels: &UploadLevels) -> (wgpu::TextureView, u32) {
    let (format, count, bpp) = match levels {
        UploadLevels::Rgba8(l) => (wgpu::TextureFormat::Rgba8Unorm, l.len(), 4),
        UploadLevels::F32(l) => (wgpu::TextureFormat::Rgba32Float, l.len(), 16),
    };
    let max_dim = gpu.device.limits().max_texture_dimension_2d;
    let count = count.max(1) as u32;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("viewer image"),
        size: wgpu::Extent3d { width: w.clamp(1, max_dim), height: h.clamp(1, max_dim), depth_or_array_layers: 1 },
        mip_level_count: count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for level in 0..count {
        let lw = (w >> level).max(1).min(max_dim);
        let lh = (h >> level).max(1).min(max_dim);
        let data: &[u8] = match levels {
            UploadLevels::Rgba8(l) => &l[level as usize],
            UploadLevels::F32(l) => bytemuck::cast_slice(&l[level as usize]),
        };
        if data.len() < (lw as usize * lh as usize * bpp) {
            continue;
        }
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * bpp as u32), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
    }
    (texture.create_view(&wgpu::TextureViewDescriptor::default()), count)
}

/// A picture on the graphics card, not shown yet. Made on a worker: writing a large texture
/// takes longer than a frame.
pub struct Uploaded(Slot);

pub fn upload(gpu: &egui_wgpu::RenderState, w: u32, h: u32, levels: &UploadLevels) -> anyhow::Result<Uploaded> {
    let most = gpu.device.limits().max_texture_dimension_2d;
    anyhow::ensure!(w <= most && h <= most, "{w} \u{d7} {h} is more than this graphics card can show ({most})");
    let (view, levels) = create_texture(gpu, w, h, levels);
    Ok(Uploaded(Slot { view, width: w, height: h, levels }))
}

/// Puts a picture in `slot` (0 = A, 1 = B, [`ATLAS_SLOT`]).
pub fn place(gpu: &egui_wgpu::RenderState, slot: usize, picture: Uploaded) {
    if let Some(res) = gpu.renderer.write().callback_resources.get_mut::<Resources>()
        && let Some(s) = res.images.get_mut(slot)
    {
        *s = Some(picture.0);
        res.version += 1;
    }
}

pub fn clear(gpu: &egui_wgpu::RenderState, slot: usize) {
    if let Some(res) = gpu.renderer.write().callback_resources.get_mut::<Resources>()
        && let Some(s) = res.images.get_mut(slot)
        && s.take().is_some()
    {
        res.version += 1;
    }
}

/// RGBA8 with a box-filtered mip chain (straight alpha, averaged as stored).
pub fn rgba8_levels(w: u32, h: u32, px: Vec<u8>) -> UploadLevels {
    UploadLevels::Rgba8(sky_data::game::ktx::build_mips(px, w, h, false))
}

/// RGBA f32 with a box-filtered mip chain.
pub fn f32_levels(w: u32, h: u32, px: Vec<f32>) -> UploadLevels {
    let mut levels = vec![px];
    let (mut cw, mut ch) = (w as usize, h as usize);
    while cw > 1 || ch > 1 {
        let (nw, nh) = ((cw / 2).max(1), (ch / 2).max(1));
        let prev = levels.last().expect("level");
        let mut next = vec![0f32; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let mut acc = 0.0;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let sx = (x * 2 + dx).min(cw - 1);
                        let sy = (y * 2 + dy).min(ch - 1);
                        acc += prev.get((sy * cw + sx) * 4 + c).copied().unwrap_or(0.0);
                    }
                    next[(y * nw + x) * 4 + c] = acc * 0.25;
                }
            }
        }
        levels.push(next);
        (cw, ch) = (nw, nh);
    }
    UploadLevels::F32(levels)
}

/// One view of the image(s) in a rect.
pub struct ViewCallback {
    pub slot: usize,
    pub uniforms: Uniforms,
}

impl ViewCallback {
    pub fn shape(rect: egui::Rect, slot: usize, uniforms: Uniforms) -> egui::Shape {
        egui::Shape::Callback(egui_wgpu::Callback::new_paint_callback(rect, ViewCallback { slot: slot.min(SLOTS - 1), uniforms }))
    }

    /// The images this callback reads as A and B.
    fn images(&self) -> (usize, Option<usize>) {
        if self.slot == ATLAS_SLOT { (ATLAS_SLOT, None) } else { (0, Some(1)) }
    }
}

impl egui_wgpu::CallbackTrait for ViewCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<Resources>() else { return Vec::new() };
        let mut u = self.uniforms;
        let (a, b) = self.images();
        // Real level counts of what is uploaded.
        if let Some(a) = &res.images[a] {
            u.sizes[0] = a.width as f32;
            u.sizes[1] = a.height as f32;
            u.view[3] = a.levels as f32;
        }
        match b.and_then(|b| res.images[b].as_ref()) {
            Some(b) => {
                u.sizes[2] = b.width as f32;
                u.sizes[3] = b.height as f32;
                u.extra2[2] = b.levels as f32;
            }
            None => u.extra2[2] = 1.0,
        }
        queue.write_buffer(&res.uniforms[self.slot], 0, bytemuck::bytes_of(&u));
        let stale = res.bind_groups[self.slot].as_ref().is_none_or(|(v, _)| *v != res.version);
        if stale {
            let a = res.images[a].as_ref().map(|s| &s.view).unwrap_or(&res.dummy);
            let b = b.and_then(|b| res.images[b].as_ref()).map(|s| &s.view).unwrap_or(&res.dummy);
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("texture viewer"),
                layout: &res.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: res.uniforms[self.slot].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(a) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(b) },
                ],
            });
            res.bind_groups[self.slot] = Some((res.version, bg));
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(res) = resources.get::<Resources>() else { return };
        if res.images[self.images().0].is_none() {
            return;
        }
        let Some((_, bg)) = &res.bind_groups[self.slot] else { return };
        pass.set_pipeline(&res.pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }
}


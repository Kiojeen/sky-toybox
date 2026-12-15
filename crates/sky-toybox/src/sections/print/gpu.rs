//! The print bed's picture: the figure on a printer's plate, drawn into a texture egui shows.
//! It is drawn again only when something in it changed.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::RenderState;
use egui_wgpu::wgpu;
use glam::{Mat4, Vec3, Vec4};
use sky_print::{PieceReport, TriMesh};
use sky_render::camera::OrbitCamera;
use wgpu::util::DeviceExt;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
/// Side of the shadow picture.
const SHADOW: u32 = 2048;
/// Uniform offsets must be multiples of this.
const STRIDE: u64 = 256;
/// Edges sharper than this stay sharp in the light.
const CREASE_DEG: f32 = 38.0;

/// Millimetres with Z up, as the print is made, to the Y-up space the camera lives in.
pub const TO_VIEW: Mat4 = Mat4::from_cols(
    Vec4::new(-1.0, 0.0, 0.0, 0.0),
    Vec4::new(0.0, 0.0, 1.0, 0.0),
    Vec4::new(0.0, 1.0, 0.0, 0.0),
    Vec4::W,
);

/// What the figure is painted with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paint {
    #[default]
    Colours,
    Plain,
    Overhangs,
    Walls,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],
    normal: [i8; 4],
    color: [u8; 4],
}

/// One piece on the graphics card, three vertices to a triangle.
pub struct PieceMesh {
    vertices: wgpu::Buffer,
    /// Per vertex: overhang in quarter turns, wall thickness as a share of [`Marks::span`].
    marks: wgpu::Buffer,
    count: u32,
}

/// The check results of one piece as vertex data.
pub struct Marks(wgpu::Buffer);

impl Marks {
    /// Wall thickness that fills the scale, in thinnest walls; the check measures no further.
    pub const SPAN: f32 = 4.0;

    /// Can run on a worker.
    pub fn new(gpu: &RenderState, mesh: &TriMesh, report: &PieceReport, min_wall: f32) -> Self {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let data: Vec<[u8; 4]> = mesh
            .triangles
            .iter()
            .flatten()
            .map(|&i| {
                let over = report.overhang.get(i as usize).copied().unwrap_or(0.0);
                let wall = report.thickness.get(i as usize).map_or(1.0, |t| t / (min_wall.max(0.01) * Self::SPAN));
                [byte(over / 90.0), byte(wall), 0, 0]
            })
            .collect();
        Self(buffer(gpu, "print marks", &data))
    }
}

fn buffer<T: Pod>(gpu: &RenderState, label: &str, data: &[T]) -> wgpu::Buffer {
    gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::cast_slice(data),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

impl PieceMesh {
    /// Can run on a worker.
    pub fn new(gpu: &RenderState, mesh: &TriMesh, marks: Marks) -> Self {
        let normals = corner_normals(mesh);
        let data: Vec<Vertex> = mesh
            .triangles
            .iter()
            .enumerate()
            .flat_map(|(t, tri)| {
                let c = mesh.colors.get(t).copied().unwrap_or([180; 3]);
                let normals = &normals;
                (0..3).map(move |k| Vertex {
                    pos: mesh.positions[tri[k] as usize].to_array(),
                    normal: {
                        let n = normals[t * 3 + k] * 127.0;
                        [n.x as i8, n.y as i8, n.z as i8, 0]
                    },
                    color: [c[0], c[1], c[2], 255],
                })
            })
            .collect();
        Self { vertices: buffer(gpu, "print piece", &data), marks: marks.0, count: data.len() as u32 }
    }

    pub fn mark(&mut self, marks: Marks) {
        self.marks = marks.0;
    }
}

/// A normal per triangle corner: smooth over gentle bends, split at creases.
fn corner_normals(mesh: &TriMesh) -> Vec<Vec3> {
    // Triangles around each vertex, as offsets into one list.
    let mut start = vec![0u32; mesh.positions.len() + 1];
    for i in mesh.triangles.iter().flatten() {
        start[*i as usize + 1] += 1;
    }
    for i in 1..start.len() {
        start[i] += start[i - 1];
    }
    let mut next = start.clone();
    let mut around = vec![0u32; mesh.triangles.len() * 3];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        for i in tri {
            around[next[*i as usize] as usize] = t as u32;
            next[*i as usize] += 1;
        }
    }
    let faces: Vec<Vec3> = (0..mesh.triangles.len()).map(|t| mesh.cross(t)).collect();
    let units: Vec<Vec3> = faces.iter().map(|f| f.normalize_or_zero()).collect();
    let limit = CREASE_DEG.to_radians().cos();
    let mut out = Vec::with_capacity(mesh.triangles.len() * 3);
    for (t, tri) in mesh.triangles.iter().enumerate() {
        for i in tri {
            let sum: Vec3 = around[start[*i as usize] as usize..start[*i as usize + 1] as usize]
                .iter()
                .filter(|&&o| units[o as usize].dot(units[t]) > limit)
                .map(|&o| faces[o as usize])
                .sum();
            out.push(sum.normalize_or(units[t]));
        }
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    view_proj: [[f32; 4]; 4],
    light_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    bed: [f32; 4],
    plate: [f32; 4],
    line: [f32; 4],
    sky: [f32; 4],
    floor: [f32; 4],
    warn: [f32; 4],
    bad: [f32; 4],
    mode: [f32; 4],
}

/// Everything that decides the picture apart from the meshes.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub view_proj: Mat4,
    pub eye: Vec3,
    /// In pixels.
    pub size: [u32; 2],
    pub paint: Paint,
    /// Width and depth of the plate.
    pub bed: [f32; 2],
    /// Where each piece stands, in print space.
    pub places: Vec<Mat4>,
    /// Around everything shown, in view space: middle and radius.
    pub round: (Vec3, f32),
    pub overhang_limit: f32,
    /// Plate, its lines, top and bottom of the background, near a limit, past it.
    pub inks: [egui::Color32; 6],
    /// Counts the figures shown, as the meshes cannot be compared.
    pub version: u64,
}

impl Look {
    pub fn camera(&mut self, c: &OrbitCamera) {
        let aspect = self.size[0] as f32 / self.size[1].max(1) as f32;
        (self.view_proj, self.eye) = (c.view_proj(aspect), c.eye());
    }
}

struct Targets {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    shown: wgpu::TextureView,
}

pub struct Bed {
    sky: wgpu::RenderPipeline,
    plate: wgpu::RenderPipeline,
    figure: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    /// The same without the shadow picture, for drawing into that.
    shadow_group: wgpu::BindGroup,
    shadow_map: wgpu::TextureView,
    piece_layout: wgpu::BindGroupLayout,
    pieces: Option<(wgpu::Buffer, wgpu::BindGroup, usize)>,
    targets: Option<Targets>,
    pub texture: Option<egui::TextureId>,
    drawn: Option<Look>,
}

fn target(d: &wgpu::Device, size: [u32; 2], samples: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::TextureView {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some("print bed"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
        view_formats: &[],
    })
    .create_view(&Default::default())
}

impl Bed {
    pub fn new(gpu: &RenderState) -> Self {
        let d = &gpu.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("print bed"),
            source: wgpu::ShaderSource::Wgsl(include_str!("figure.wgsl").into()),
        });
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let uniform = |dynamic| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: both,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: dynamic, min_binding_size: None },
            count: None,
        };
        let shadow_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[uniform(false)] });
        let frame_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                uniform(false),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let piece_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[uniform(true)] });
        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("print bed"), bind_group_layouts: groups, immediate_size: 0 })
        };
        let lit = layout(&[Some(&frame_layout), Some(&piece_layout)]);
        let dark = layout(&[Some(&shadow_layout), Some(&piece_layout)]);

        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Unorm8x4];
        let marks = wgpu::vertex_attr_array![3 => Unorm8x4];
        let per_vertex = |stride: u64, attributes| {
            Some(wgpu::VertexBufferLayout { array_stride: stride, step_mode: wgpu::VertexStepMode::Vertex, attributes })
        };
        let solid = [per_vertex(20, &attrs), per_vertex(4, &marks)];
        let ink = |blend| [Some(wgpu::ColorTargetState { format: COLOR, blend, write_mask: wgpu::ColorWrites::ALL })];
        let (opaque, blended) = (ink(None), ink(Some(wgpu::BlendState::ALPHA_BLENDING)));
        let pipeline = |layout: &wgpu::PipelineLayout, vs: &str, fs: Option<&str>, buffers: &[Option<wgpu::VertexBufferLayout>], cull, depth: Option<wgpu::CompareFunction>| {
            let shadow = fs.is_none();
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                fragment: fs.map(|fs| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: if fs == "fs_plate" { &blended } else { &opaque },
                }),
                primitive: wgpu::PrimitiveState { cull_mode: cull, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(depth.is_some()),
                    depth_compare: Some(depth.unwrap_or(wgpu::CompareFunction::Always)),
                    stencil: Default::default(),
                    bias: if shadow { wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 } } else { Default::default() },
                }),
                multisample: wgpu::MultisampleState { count: if shadow { 1 } else { SAMPLES }, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::CompareFunction::LessEqual;
        let back = Some(wgpu::Face::Back);
        let sky = pipeline(&lit, "vs_sky", Some("fs_sky"), &[], None, None);
        let plate = pipeline(&lit, "vs_plate", Some("fs_plate"), &[], back, Some(LessEqual));
        let figure = pipeline(&lit, "vs_figure", Some("fs_figure"), &solid, back, Some(LessEqual));
        let shadow = pipeline(&dark, "vs_shadow", None, &solid[..1], None, Some(LessEqual));

        let frame = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("print frame"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shadow_map = target(d, [SHADOW; 2], 1, DEPTH, wgpu::TextureUsages::TEXTURE_BINDING);
        let cmp = d.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });
        let frame_group = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &frame_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&shadow_map) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&cmp) },
            ],
        });
        Self { sky, plate, figure, shadow, frame, frame_group, shadow_group, shadow_map, piece_layout, pieces: None, targets: None, texture: None, drawn: None }
    }

    fn fit(&mut self, gpu: &RenderState, size: [u32; 2]) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let d = &gpu.device;
        let t = Targets {
            size,
            color: target(d, size, SAMPLES, COLOR, wgpu::TextureUsages::empty()),
            depth: target(d, size, SAMPLES, DEPTH, wgpu::TextureUsages::empty()),
            shown: target(d, size, 1, COLOR, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC),
        };
        let mut r = gpu.renderer.write();
        match self.texture {
            Some(id) => r.update_egui_texture_from_wgpu_texture(d, &t.shown, wgpu::FilterMode::Linear, id),
            None => self.texture = Some(r.register_native_texture(d, &t.shown, wgpu::FilterMode::Linear)),
        }
        self.targets = Some(t);
    }

    fn place(&mut self, gpu: &RenderState, places: &[Mat4]) {
        let n = places.len().max(1);
        if self.pieces.as_ref().is_none_or(|p| p.2 < n) {
            let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("print places"),
                size: STRIDE * n as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.piece_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buf, offset: 0, size: wgpu::BufferSize::new(64) }),
                }],
            });
            self.pieces = Some((buf, group, n));
        }
        if let Some((buf, ..)) = &self.pieces {
            for (i, m) in places.iter().enumerate() {
                gpu.queue.write_buffer(buf, STRIDE * i as u64, bytemuck::bytes_of(&(TO_VIEW * *m).to_cols_array()));
            }
        }
    }

    /// Draws `pieces` as `look` says, unless that is what the texture shows already.
    pub fn draw(&mut self, gpu: &RenderState, look: &Look, pieces: &[PieceMesh]) {
        if self.drawn.as_ref() == Some(look) {
            return;
        }
        self.fit(gpu, look.size);
        self.place(gpu, &look.places);
        let sun = Vec3::new(-0.42, 0.80, -0.55).normalize();
        let (mid, r) = (look.round.0, look.round.1.max(1.0));
        // Deep enough to take in the plate around the figure.
        let light = Mat4::orthographic_rh(-r, r, -r, r, 0.0, r * 6.0) * Mat4::look_at_rh(mid + sun * r * 3.0, mid, Vec3::Y);
        let ink = |i: usize| {
            let [r, g, b, _] = look.inks[i].to_array();
            [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0]
        };
        let frame = Frame {
            view_proj: look.view_proj.to_cols_array_2d(),
            light_proj: light.to_cols_array_2d(),
            eye: look.eye.extend(1.0).to_array(),
            sun: sun.extend(0.0006).to_array(),
            bed: [look.bed[0] * 0.5, look.bed[1] * 0.5, 6.0, 1.0],
            plate: ink(0),
            line: ink(1),
            sky: ink(2),
            floor: ink(3),
            warn: ink(4),
            bad: ink(5),
            mode: [look.paint as u32 as f32, look.overhang_limit / 90.0, 1.0 / Marks::SPAN, 0.0],
        };
        gpu.queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let (Some(t), Some((_, group, _))) = (&self.targets, &self.pieces) else { return };
        let mut enc = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("print bed") });
        let depth = |view, clear| {
            Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: if clear { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                stencil_ops: None,
            })
        };
        let shown = pieces.iter().zip(&look.places).enumerate();
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("print shadow"),
                depth_stencil_attachment: depth(&self.shadow_map, true),
                ..Default::default()
            });
            pass.set_pipeline(&self.shadow);
            pass.set_bind_group(0, &self.shadow_group, &[]);
            for (i, (p, _)) in shown.clone() {
                pass.set_bind_group(1, group, &[(STRIDE * i as u64) as u32]);
                pass.set_vertex_buffer(0, p.vertices.slice(..));
                pass.draw(0..p.count, 0..1);
            }
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("print bed"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.color,
                    resolve_target: Some(&t.shown),
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: depth(&t.depth, false),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_bind_group(1, group, &[0]);
            pass.set_pipeline(&self.sky);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.figure);
            for (i, (p, _)) in shown {
                pass.set_bind_group(1, group, &[(STRIDE * i as u64) as u32]);
                pass.set_vertex_buffer(0, p.vertices.slice(..));
                pass.set_vertex_buffer(1, p.marks.slice(..));
                pass.draw(0..p.count, 0..1);
            }
            // Last, as its edge is blended over what is behind.
            pass.set_bind_group(1, group, &[0]);
            pass.set_pipeline(&self.plate);
            pass.draw(0..6, 0..1);
        }
        gpu.queue.submit([enc.finish()]);
        self.drawn = Some(look.clone());
    }
}

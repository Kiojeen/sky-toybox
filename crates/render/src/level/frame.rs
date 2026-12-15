//! One frame: the uniforms and passes 1 to 6 (see the module documentation).

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

use data::game::level::ShaderFamily;
use data::game::terrain::TerrainKind;

use super::LevelRenderer;
use super::cull::View;
use super::input::FrameInput;
use super::plants::GpuMeadow;
use super::targets::Targets;
use super::upload::{CloudGpu, DrawItem, GpuScene, TerrainDraw};

const EARTH_RADIUS: f32 = 6_360_000.0;
/// Speed the cloud erosion noise scrolls through the clouds, m/s (`u_cloudWindScrollSpace`):
/// Sky.exe's default `noiseScrollVelocity` (`CloudNoiseVelocity` node), which makes the cloud
/// surface boil like steam.
const CLOUD_WIND: Vec3 = Vec3::new(10.0, 0.0, 0.0);
/// `u_cloudWindMoveNoise.w`: how deep the noise erodes the cloud surface, metres.
pub(super) const CLOUD_NOISE: f32 = 1.5;

/// `Frame` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct FrameUniform {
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
    /// Last frame's unjittered rotation-only view-projection (reprojection).
    prev_view_proj: [[f32; 4]; 4],
    /// xyz = eye - last eye, w = weight of the current frame (see `temporal::Pass`).
    taa: [f32; 4],
}

/// `Object` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct ObjectGpu {
    pub model: [[f32; 4]; 4],
    pub params: [f32; 4],
    pub tint: [f32; 4],
    pub info: [u32; 4],
    pub anim: [f32; 4],
    /// Scatter, softness in metres (0 = none), and the distances a fading surface is clear and
    /// full at.
    pub fade: [f32; 4],
    /// The self-lit threshold, strength and boost, and the beam fade (0 = none).
    pub glow: [f32; 4],
    /// UV scale and offset.
    pub uv: [f32; 4],
    /// Offset and scroll per second of the second texture.
    pub uv2: [f32; 4],
}

/// `Layer` in `common.wgsl`: a terrain material, or one terrain-material object.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct LayerGpu {
    pub color: [f32; 4],
    pub pbr: [f32; 4],
    /// x = flags (1 = selected), y = single-channel textures (bit 0 top, 1 side, 2 mask).
    pub info: [u32; 4],
    /// Where the object is now, relative to where its vertices were baked.
    pub moved: [[f32; 4]; 4],
}

/// `CloudParams` in `clouds.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct CloudParams {
    pub origin: [f32; 4],
    pub size: [f32; 4],
    pub wind: [f32; 4],
    pub mat: [f32; 4],
}

pub(super) fn bind_group(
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

/// Sets a buffer's content for the commands encoded after this. (`Queue::write_buffer` would
/// set it for the whole submission, but one submission can hold several passes over the scene.)
pub(super) fn set_buffer(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, buffer: &wgpu::Buffer, bytes: &[u8]) {
    use wgpu::util::DeviceExt;
    let staging = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("uniform upload"),
        contents: bytes,
        usage: wgpu::BufferUsages::COPY_SRC,
    });
    encoder.copy_buffer_to_buffer(&staging, 0, buffer, 0, bytes.len() as u64);
}

/// What is drawn of the scene for one view, in drawing order.
#[derive(Default)]
struct Visible<'a> {
    terrain: Vec<&'a TerrainDraw>,
    /// Lit, cut-out, unlit.
    opaque: [Vec<&'a DrawItem>; 3],
    /// Back to front.
    blended: Vec<&'a DrawItem>,
    plants: Option<&'a GpuMeadow>,
    clouds: Option<&'a CloudGpu>,
    water: Option<&'a (wgpu::Buffer, u32)>,
}

impl<'a> Visible<'a> {
    fn new(scene: &'a GpuScene, input: &FrameInput, height: u32) -> Self {
        let view = View::new(input.proj, input.view, input.eye, height);
        let hidden = |list: &[bool], i: usize| list.get(i).copied().unwrap_or(false);
        let mut out = Self::default();
        for d in &scene.terrain_draws {
            // Base terrain follows the terrain toggle; Beamo pieces are objects and follow
            // their own visibility.
            let shown = match d.object {
                Some(o) => !hidden(input.hidden, o) && view.sees(d.min, d.max),
                None => {
                    let on = if d.kind == TerrainKind::Cloud { input.show_clouds } else { input.show_terrain };
                    on && !hidden(input.hidden_layers, d.layer) && view.intersects(d.min, d.max)
                }
            };
            if shown {
                out.terrain.push(d);
            }
        }
        for d in &scene.draws {
            let shown = (d.enabled || input.show_disabled)
                && (input.show_clouds || !d.is_cloud)
                && !hidden(input.hidden, d.object)
                && view.sees(d.min, d.max);
            if !shown {
                continue;
            }
            match d.family {
                ShaderFamily::Lit => out.opaque[0].push(d),
                ShaderFamily::Cutout => out.opaque[1].push(d),
                ShaderFamily::Unlit => out.opaque[2].push(d),
                ShaderFamily::Translucent | ShaderFamily::Glow | ShaderFamily::Spirit => out.blended.push(d),
                ShaderFamily::Hidden => {}
            }
        }
        let far = |d: &DrawItem| d.center.distance_squared(input.eye);
        out.blended.sort_by(|a, b| far(b).total_cmp(&far(a)));
        out.plants = scene.plants.as_ref().filter(|_| input.show_terrain && input.show_plants);
        let show_banks = input.show_clouds && !hidden(input.hidden_layers, scene.layer_count);
        out.clouds = scene.clouds.as_ref().filter(|_| show_banks);
        out.water = scene.water.as_ref().filter(|_| input.show_water);
        out
    }
}

/// Draws meshes, changing bindings only where two neighbours differ.
struct MeshDrawer<'a> {
    scene: &'a GpuScene,
    textures: Option<usize>,
}

impl<'a> MeshDrawer<'a> {
    fn new(pass: &mut wgpu::RenderPass<'_>, scene: &'a GpuScene) -> Self {
        pass.set_bind_group(0, &scene.frame_bg, &[]);
        pass.set_index_buffer(scene.mesh_indices.slice(..), wgpu::IndexFormat::Uint32);
        Self { scene, textures: None }
    }

    fn draw(&mut self, pass: &mut wgpu::RenderPass<'_>, d: &DrawItem) {
        if self.textures != Some(d.bind_group) {
            pass.set_bind_group(1, &self.scene.tex_groups[d.bind_group], &[]);
            self.textures = Some(d.bind_group);
        }
        pass.set_vertex_buffer(0, self.scene.mesh_vertices.slice(d.vertices.clone()));
        pass.set_vertex_buffer(1, self.scene.lights.slice(d.light.clone()));
        let obj = d.object as u32;
        pass.draw_indexed(d.indices.clone(), 0, obj..obj + 1);
    }
}

fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
    depth: Option<(&wgpu::TextureView, Option<wgpu::LoadOp<f32>>)>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: depth.map(|(view, load)| wgpu::RenderPassDepthStencilAttachment {
            view,
            // Without a load operation the depth is only read, so shaders may sample it too.
            depth_ops: load.map(|load| wgpu::Operations { load, store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

const CLEAR: wgpu::LoadOp<wgpu::Color> = wgpu::LoadOp::Clear(wgpu::Color::BLACK);

impl LevelRenderer {
    /// Encodes one frame into the output texture.
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: &FrameInput) -> Option<wgpu::CommandBuffer> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("level frame") });
        self.encode(device, queue, &mut encoder, input).then(|| encoder.finish())
    }

    /// Encodes one frame (passes 1 to 6) into the internal targets.
    pub(super) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: &FrameInput,
    ) -> bool {
        let Some(height) = self.targets.as_ref().map(|t| t.height) else {
            return false;
        };
        if let Some(scene) = self.scene.as_mut() {
            scene.select(queue, input.selected);
            if let Some(p) = scene.plants.as_mut().filter(|_| input.show_terrain && input.show_plants) {
                p.prepare(device, input.eye, &View::new(input.proj, input.view, input.eye, height));
            }
        }
        let visible = self.scene.as_ref().map(|s| Visible::new(s, input, height)).unwrap_or_default();
        let all = FrameInput { hidden: &[], hidden_layers: &[], selected: &[], ..*input };
        let guests = self.guests.as_ref().map(|s| Visible::new(s, &all, height)).unwrap_or_default();
        let reflects = input.screen_reflections && visible.water.is_some() && self.scene.as_ref().is_some_and(|s| s.clear_water);
        let plan = self.temporal.plan(input, reflects);
        if let Some(c) = visible.clouds {
            let wind = CLOUD_WIND * input.time;
            set_buffer(device, encoder, &c.params_buf, bytemuck::bytes_of(&CloudParams {
                wind: wind.extend(CLOUD_NOISE).to_array(),
                ..c.params
            }));
        }
        let Some(targets) = self.targets.as_ref() else {
            return false;
        };
        let rotation = Mat4::from_mat3(Mat3::from_mat4(input.view));
        let here = input.proj * rotation;
        let last = plan.passes.len() - 1;
        for (i, pass) in plan.passes.iter().enumerate() {
            // Only keep what a later pass or the next frame may read.
            let keep = i < last || input.taa || reflects;
            let (before, eye_moved) = self.temporal.advance(here, input.eye, keep, reflects);
            let ndc = pass.jitter * Vec2::new(2.0 / targets.width as f32, 2.0 / targets.height as f32);
            let proj = Mat4::from_translation(ndc.extend(0.0)) * input.proj;
            let uniform = frame_uniform(input, targets, proj, rotation, before, eye_moved.extend(pass.weight), pass.reflect);
            set_buffer(device, encoder, &self.frame_buf, bytemuck::bytes_of(&uniform));
            self.temporal.last_shift = Vec2::new(pass.jitter.x, -pass.jitter.y);
            self.draw_scene(encoder, targets, &visible, &guests, input.eye, reflects);
            self.full(encoder, "taa", &targets.taa_view, &self.pipelines.taa, &targets.taa_bg);
            if keep {
                encoder.copy_texture_to_texture(
                    targets.taa.as_image_copy(),
                    targets.history.as_image_copy(),
                    wgpu::Extent3d { width: targets.width, height: targets.height, depth_or_array_layers: 1 },
                );
            }
        }
        self.last_eye = input.eye;
        self.last_inv_view_proj = here.inverse();

        // 6: exposure and tonemap.
        if plan.exposure_rate > 0.0 {
            set_buffer(device, encoder, &self.adapt_buf, bytemuck::cast_slice(&[plan.exposure_rate, 0.0f32, 0.0, 0.0]));
            self.full(encoder, "luminance", &targets.lum_view, &self.pipelines.luminance, &targets.luminance_bg);
            let mut pass = color_pass(encoder, "adapt", &self.lum1_view, wgpu::LoadOp::Load, None);
            self.triangle(&mut pass, &self.pipelines.adapt, &targets.adapt_bg);
        }
        self.full(encoder, "tonemap", &targets.output_view, &self.pipelines.tonemap, &targets.tonemap_bg);
        true
    }

    fn frame_bg(&self) -> &wgpu::BindGroup {
        self.scene.as_ref().map_or(&self.empty_frame_bg, |s| &s.frame_bg)
    }

    /// A full-screen pass that replaces all of `target`.
    fn full(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        label: &str,
        target: &wgpu::TextureView,
        pipe: &wgpu::RenderPipeline,
        bg: &wgpu::BindGroup,
    ) {
        self.triangle(&mut color_pass(encoder, label, target, CLEAR, None), pipe, bg);
    }

    fn triangle(&self, pass: &mut wgpu::RenderPass<'_>, pipe: &wgpu::RenderPipeline, bg: &wgpu::BindGroup) {
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, self.frame_bg(), &[]);
        pass.set_bind_group(1, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Passes 1 to 4.
    fn draw_scene(&self, encoder: &mut wgpu::CommandEncoder, targets: &Targets, visible: &Visible, guests: &Visible, eye: Vec3, keep_depth: bool) {
        // 1-2: opaque scene into HDR.
        {
            let depth = Some((&targets.depth_view, Some(wgpu::LoadOp::Clear(0.0))));
            let mut pass = color_pass(encoder, "scene", &targets.hdr_view, CLEAR, depth);
            // Guests first: the level's water comes last of all and is drawn over what is in it.
            if let Some(scene) = &self.guests {
                self.draw_opaque(&mut pass, scene, targets, guests);
            }
            if let Some(scene) = &self.scene {
                self.draw_opaque(&mut pass, scene, targets, visible);
            }
        }
        if let Some(c) = visible.clouds {
            {
                let mut pass = color_pass(encoder, "cloud reach", &targets.cloud_reach_view, CLEAR, None);
                pass.set_bind_group(2, &targets.solid_bg, &[]);
                self.triangle(&mut pass, &self.pipelines.cloud_reach, &c.bind_group);
            }
            let depth = Some((&targets.depth_view, Some(wgpu::LoadOp::Load)));
            let mut pass = color_pass(encoder, "clouds", &targets.hdr_view, wgpu::LoadOp::Load, depth);
            pass.set_bind_group(2, &targets.cloud_reach_bg, &[]);
            self.triangle(&mut pass, &self.pipelines.clouds, &c.bind_group);
        }
        if keep_depth {
            // For the next pass's water reflections.
            self.full(encoder, "copy depth", &targets.prev_depth_view, &self.pipelines.copy_depth, &targets.atmosphere_bg);
        }
        // 3: atmosphere composite into the second HDR target.
        self.full(encoder, "atmosphere", &targets.hdr2_view, &self.pipelines.atmosphere, &targets.atmosphere_bg);

        // 4: blended objects, back to front, the level's and the guests' among each other.
        let far = |d: &DrawItem| d.center.distance_squared(eye);
        let level = self.scene.iter().flat_map(|s| visible.blended.iter().map(move |d| (s, *d)));
        let others = self.guests.iter().flat_map(|s| guests.blended.iter().map(move |d| (s, *d)));
        let mut blended: Vec<(&GpuScene, &DrawItem)> = level.chain(others).collect();
        if blended.is_empty() {
            return;
        }
        if !guests.blended.is_empty() {
            blended.sort_by(|a, b| far(b.1).total_cmp(&far(a.1)));
        }
        let depth = Some((&targets.depth_view, None));
        let mut pass = color_pass(encoder, "blended", &targets.hdr2_view, wgpu::LoadOp::Load, depth);
        pass.set_bind_group(2, &targets.solid_bg, &[]);
        let mut meshes: Option<MeshDrawer> = None;
        let mut current = None;
        for (scene, d) in blended {
            if current != Some(d.family) {
                pass.set_pipeline(match d.family {
                    ShaderFamily::Translucent => &self.pipelines.mesh_translucent,
                    ShaderFamily::Glow => &self.pipelines.mesh_glow,
                    _ => &self.pipelines.mesh_spirit,
                });
                current = Some(d.family);
            }
            let drawer = match meshes.take().filter(|m| std::ptr::eq(m.scene, scene)) {
                Some(m) => m,
                None => MeshDrawer::new(&mut pass, scene),
            };
            meshes.insert(drawer).draw(&mut pass, d);
        }
    }

    fn draw_opaque(&self, pass: &mut wgpu::RenderPass<'_>, scene: &GpuScene, targets: &Targets, visible: &Visible) {
        pass.set_bind_group(0, &scene.frame_bg, &[]);
        if let Some((vertices, indices)) = &scene.terrain_buffers {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_pipeline(&self.pipelines.terrain_depth);
            for d in visible.terrain.iter().filter(|d| d.kind != TerrainKind::Cloud) {
                pass.draw_indexed(d.indices.clone(), 0, d.entry..d.entry + 1);
            }
            let (mut kind, mut group) = (None, None);
            for d in &visible.terrain {
                if kind != Some(d.kind) {
                    pass.set_pipeline(self.pipelines.terrain.get(&d.kind).unwrap_or(&self.pipelines.cloud_surface));
                    kind = Some(d.kind);
                }
                if group != Some(d.bind_group) {
                    pass.set_bind_group(1, &scene.terrain_groups[d.bind_group], &[]);
                    group = Some(d.bind_group);
                }
                pass.draw_indexed(d.indices.clone(), 0, d.entry..d.entry + 1);
            }
        }
        let mut meshes = MeshDrawer::new(pass, scene);
        let pipes = [&self.pipelines.mesh_opaque, &self.pipelines.mesh_cutout, &self.pipelines.mesh_unlit];
        for (draws, pipe) in visible.opaque.iter().zip(pipes) {
            if !draws.is_empty() {
                pass.set_pipeline(pipe);
            }
            for d in draws {
                meshes.draw(pass, d);
            }
        }
        if let Some(p) = visible.plants {
            pass.set_pipeline(&self.pipelines.plants);
            p.draw(pass);
        }
        if let Some((vertices, count)) = visible.water {
            pass.set_pipeline(&self.pipelines.water);
            pass.set_bind_group(1, &scene.water_bg, &[]);
            pass.set_bind_group(2, &targets.ssr_bg, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }
}

fn frame_uniform(
    input: &FrameInput,
    targets: &Targets,
    proj: Mat4,
    rotation: Mat4,
    before: Mat4,
    taa: Vec4,
    reflect: bool,
) -> FrameUniform {
    let env = input.env;
    let to_sun = env.to_sun.normalize_or(Vec3::Y);
    let v4 = |v: Vec3, w: f32| v.extend(w).to_array();
    let (w, h) = (targets.width as f32, targets.height as f32);
    let mut tints = [[0.0f32; 4]; 5];
    for (out, t) in tints.iter_mut().zip(&env.lut) {
        *out = v4(*t, 1.0);
    }
    FrameUniform {
        view_proj: (proj * input.view).to_cols_array_2d(),
        // Rotation-only inverse: rays and reconstructed positions come out relative to the eye,
        // which keeps them precise far from the origin.
        inv_view_proj: (proj * rotation).inverse().to_cols_array_2d(),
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
        viewport: [w, h, 1.0 / w, 1.0 / h],
        misc: [input.exposure, env.night, input.undulation, if reflect { 1.0 } else { 0.0 }],
        sun: [input.sun_size, input.sun_intensity, 1.0, sun_disc_cos(input.sun_size, to_sun.y)],
        prev_view_proj: before.to_cols_array_2d(),
        taa: taa.to_array(),
    }
}

/// `u_sunAccess.y`: cosine of the sun's apparent radius as Sky.exe derives it from the sun size
/// and height. (`u_sunAccess.x`, how much of the sun the camera can see, comes from shadow tests
/// the renderer does not run; the sun is treated as unblocked.)
fn sun_disc_cos(sun_size: f32, sun_height: f32) -> f32 {
    let t = (1200.0 - 600.0 * sun_height.abs()) * sun_size;
    30000.0 / (t * t + 30000.0 * 30000.0).sqrt()
}

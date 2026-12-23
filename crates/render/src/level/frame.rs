//! One frame: the uniforms and passes 1 to 6 (see the module documentation).

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

use data::game::env::EARTH_RADIUS;
use data::game::level::ShaderFamily;
use data::game::terrain::TerrainKind;

use super::LevelRenderer;
use super::cull::View;
use super::input::{BALLS_EACH, Caster, FrameInput, FrameMode};
use super::plants::GpuMeadow;
use super::targets::Targets;
use super::upload::{CloudGpu, DrawItem, GpuScene, TerrainDraw};

/// Speed the cloud erosion noise scrolls through the clouds, m/s (`u_cloudWindScrollSpace`):
/// Sky.exe's default `noiseScrollVelocity` (`CloudNoiseVelocity` node), which makes the cloud
/// surface boil like steam.
const CLOUD_WIND: Vec3 = Vec3::new(10.0, 0.0, 0.0);
/// `u_cloudWindMoveNoise.w`: how deep the noise erodes the cloud surface, metres.
pub(super) const CLOUD_NOISE: f32 = 1.5;
/// `u_cloudMat.w`: how much the clouds shade themselves. The `defaultCloudDensity` of the
/// levels that state one; at 1 no moonlight comes through and the clouds of Home are black.
pub(super) const CLOUD_DENSITY: f32 = 0.015;

/// Flames that light what is around them in one frame (`FLAMES` in `common.wgsl`).
const FLAMES: usize = 32;
/// Those who cast a shadow in one frame (`CASTERS` in `common.wgsl`).
const CASTERS: usize = 12;
/// How far a flame lights what is around it, metres (`FLAME_REACH` in `common.wgsl`).
const FLAME_REACH: f32 = 5.0;
/// Metres from the eye beyond which a flame lights nothing.
const FLAMES_REACH: f32 = 90.0;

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
    /// The painted haze, as `common.wgsl` lists it.
    cheap: [f32; 4],
    cheap2: [f32; 4],
    post: [f32; 4],
    /// Last frame's unjittered rotation-only view-projection (reprojection).
    prev_view_proj: [[f32; 4]; 4],
    /// xyz = eye - last eye, w = weight of the current frame (see `temporal::Pass`).
    taa: [f32; 4],
    /// The flames that light this frame: place, size; then strength.
    flames: [[f32; 4]; FLAMES],
    glows: [[f32; 4]; FLAMES],
    crowd: [[f32; 4]; CASTERS],
    casters: [[[f32; 4]; BALLS_EACH]; CASTERS],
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
    /// The colour of the glow of vertices marked as glowing (`u_overrideGlowColor`), and how much
    /// the glow grows with the brightness the eye is used to (`u_lumGlowAdapt`).
    pub shine: [f32; 4],
    /// The colour of the band where a `DAZZLECHAM` surface turns, and how far it has turned.
    pub cham: [f32; 4],
    /// x = what its picture is multiplied by.
    pub cham_tex: [f32; 4],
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
    pub trace: [f32; 4],
}

pub(super) fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    frame: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    objects: &wgpu::Buffer,
    layers: &wgpu::Buffer,
    adapted: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frame"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: objects.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: layers.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(adapted) },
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
        timestamp_writes: crate::pass_times(label),
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// How much of each bloom level the smaller ones replace, from the largest level on.
const BLOOM_SHARE: [f64; super::BLOOM_LEVELS - 1] = [0.7115, 0.696, 0.672, 0.634, 0.5676, 0.4286];

const CLEAR: wgpu::LoadOp<wgpu::Color> = wgpu::LoadOp::Clear(wgpu::Color::BLACK);

impl LevelRenderer {
    /// Encodes one frame into the output texture.
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: &FrameInput) -> Option<wgpu::CommandBuffer> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("level frame") });
        let drawn = self.encode(device, queue, &mut encoder, input);
        #[cfg(test)]
        crate::timing::resolve(&mut encoder);
        drawn.then(|| encoder.finish())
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
        // The passes that measure the picture write the adapted luminance, so the scene reads a copy.
        encoder.copy_texture_to_texture(
            self.lum1_view.texture().as_image_copy(),
            self.lum_last_view.texture().as_image_copy(),
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        let visible = self.scene.as_ref().map(|s| Visible::new(s, input, height)).unwrap_or_default();
        let all = FrameInput { hidden: &[], hidden_layers: &[], selected: &[], ..*input };
        let guests = self.guests.as_ref().map(|s| Visible::new(s, &all, height)).unwrap_or_default();
        let reflects = input.screen_reflections && visible.water.is_some() && self.scene.as_ref().is_some_and(|s| s.clear_water);
        let burning = burning(&[(self.scene.as_ref(), input.hidden, input.show_disabled), (self.guests.as_ref(), &[], true)], input.eye);
        let plan = self.temporal.plan(input, reflects);
        // Every pixel of a cloud is traced only where the picture is kept: in a live view the
        // anti-aliasing puts four frames together.
        let quarter = self.quarter_clouds && input.taa && matches!(input.mode, FrameMode::Live);
        if let Some(c) = visible.clouds {
            let wind = CLOUD_WIND * input.time;
            set_buffer(device, encoder, &c.params_buf, bytemuck::bytes_of(&CloudParams {
                wind: wind.extend(CLOUD_NOISE).to_array(),
                trace: self.temporal.traced_pixel().extend(0.0).extend(0.0).to_array(),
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
            let mut uniform = frame_uniform(input, targets, proj, rotation, before, eye_moved.extend(pass.weight), pass.reflect);
            uniform.light_up(&burning);
            uniform.shade(input.casters, input.eye);
            set_buffer(device, encoder, &self.frame_buf, bytemuck::bytes_of(&uniform));
            self.temporal.last_shift = Vec2::new(pass.jitter.x, -pass.jitter.y);
            self.draw_scene(encoder, targets, &visible, &guests, input.eye, reflects, quarter);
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
        if input.screen_reflections {
            self.full(encoder, "bloom start", &targets.bloom[0].view, &self.pipelines.bloom_start, &targets.tonemap_bg);
            for pair in targets.bloom.windows(2) {
                self.full(encoder, "bloom down", &pair[1].view, &self.pipelines.bloom_down, &pair[0].bg);
            }
            for (pair, share) in targets.bloom.windows(2).zip(BLOOM_SHARE).rev() {
                let mut pass = color_pass(encoder, "bloom up", &pair[0].view, wgpu::LoadOp::Load, None);
                pass.set_blend_constant(wgpu::Color { r: share, g: share, b: share, a: share });
                self.triangle(&mut pass, &self.pipelines.bloom_up, &pair[1].bg);
            }
        }
        let mut pass = color_pass(encoder, "tonemap", &targets.output_view, CLEAR, None);
        pass.set_bind_group(2, &targets.bloom[0].bg, &[]);
        self.triangle(&mut pass, &self.pipelines.tonemap, &targets.tonemap_bg);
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

    /// Passes 1 to 4. `quarter`: clouds are traced for one pixel in four.
    fn draw_scene(&self, encoder: &mut wgpu::CommandEncoder, targets: &Targets, visible: &Visible, guests: &Visible, eye: Vec3, keep_depth: bool, quarter: bool) {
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
            if quarter {
                let mut pass = color_pass(encoder, "clouds traced", &targets.cloud_view, CLEAR, None);
                pass.set_bind_group(2, &targets.cloud_reach_bg, &[]);
                self.triangle(&mut pass, &self.pipelines.clouds_quarter, &c.bind_group);
            }
            let depth = Some((&targets.depth_view, Some(wgpu::LoadOp::Load)));
            let (pipe, from) = if quarter { (&self.pipelines.clouds_join, &targets.cloud_bg) } else { (&self.pipelines.clouds, &targets.cloud_reach_bg) };
            let mut pass = color_pass(encoder, "clouds", &targets.hdr_view, wgpu::LoadOp::Load, depth);
            pass.set_bind_group(2, from, &[]);
            self.triangle(&mut pass, pipe, &c.bind_group);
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
        around_sheets(&mut blended, eye, |d| (d.1.min, d.1.max));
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
        // The terrain's depth goes first, then what stands on it, and only then its colour: the
        // layers, which are the dearest pixels of a level, are never shaded where a mesh hides them.
        if let Some((vertices, indices)) = &scene.terrain_buffers {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_pipeline(&self.pipelines.terrain_depth);
            for d in visible.terrain.iter().filter(|d| d.kind != TerrainKind::Cloud) {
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
        if let Some((vertices, indices)) = &scene.terrain_buffers {
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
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

/// A see-through floor, pane or curtain reaches far to both sides of its middle, so how far that is
/// from the eye says little about what it lies over: what is on the eye's side of such a sheet goes
/// after it, what is behind it before it.
fn around_sheets<T>(back_to_front: &mut Vec<T>, eye: Vec3, bounds: impl Fn(&T) -> (Vec3, Vec3)) {
    /// Metres a sheet is wide and long at least.
    const BROAD: f32 = 8.0;
    let thin = |(lo, hi): (Vec3, Vec3)| {
        let size = hi - lo;
        let axis = size.min_position();
        (size[axis] < 0.05 * size[(axis + 1) % 3].min(size[(axis + 2) % 3]) && size[(axis + 1) % 3].min(size[(axis + 2) % 3]) > BROAD).then_some(axis)
    };
    let mut at = 0;
    // Each sheet once: the ones a move puts later in the list do not come up again.
    let mut left = back_to_front.len();
    while left > 0 && at < back_to_front.len() {
        left -= 1;
        let (lo, hi) = bounds(&back_to_front[at]);
        let Some(axis) = thin((lo, hi)) else {
            at += 1;
            continue;
        };
        let level = (lo[axis] + hi[axis]) * 0.5;
        // 1 on the eye's side, -1 beyond, 0 through it or beside it.
        let place = |t: &T| {
            let (l, h) = bounds(t);
            let beside = (0..3).any(|a| a != axis && (h[a] < lo[a] || l[a] > hi[a]));
            // A beam that sinks a little into the floor still stands on it.
            let slack = 0.2 * (h[axis] - l[axis]);
            if beside || (h[axis] - slack > level && l[axis] + slack < level) {
                0
            } else if ((l[axis] + h[axis]) * 0.5 > level) == (eye[axis] > level) {
                1
            } else {
                -1
            }
        };
        let after = back_to_front.split_off(at + 1);
        let sheet = back_to_front.pop();
        let (near, mut list): (Vec<T>, Vec<T>) = std::mem::take(back_to_front).into_iter().partition(|t| place(t) == 1);
        let (beyond, rest): (Vec<T>, Vec<T>) = after.into_iter().partition(|t| place(t) == -1);
        list.extend(beyond);
        list.extend(sheet);
        at = list.len();
        list.extend(near);
        list.extend(rest);
        *back_to_front = list;
    }
}

/// The flames nearest to `eye`: where each is, how tall, and how much of its light to take, so that
/// the ones that do not fit in go out before they are dropped.
fn burning(scenes: &[(Option<&GpuScene>, &[bool], bool)], eye: Vec3) -> Vec<(Vec3, f32, f32)> {
    let mut all: Vec<(Vec3, f32, f32)> = Vec::new();
    for (scene, hidden, disabled) in scenes {
        let Some(scene) = scene else { continue };
        for &(i, lo, hi) in &scene.flames {
            let d = &scene.draws[i];
            // From the box of the mesh to that of the object; many flames come in one, unturned.
            let scale = (d.max - d.min) / (d.local.1 - d.local.0).max(Vec3::splat(1e-4));
            let at = d.min + ((lo + hi) * 0.5 - d.local.0) * scale;
            let far = at.distance(eye);
            if far < FLAMES_REACH && (d.enabled || *disabled) && !hidden.get(d.object).copied().unwrap_or(false) {
                all.push((at, ((hi.y - lo.y) * scale.y).clamp(0.05, 5.0), far));
            }
        }
    }
    all.sort_by(|a, b| a.2.total_cmp(&b.2));
    let edge = all.get(FLAMES).map_or(FLAMES_REACH, |f| f.2);
    all.truncate(FLAMES);
    for f in &mut all {
        f.2 = ((1.0 - f.2 / edge.max(0.01)) * 5.0).clamp(0.0, 1.0);
    }
    all
}

impl FrameUniform {
    fn light_up(&mut self, flames: &[(Vec3, f32, f32)]) {
        self.cheap2[2] = flames.len() as f32;
        let time = self.eye[3];
        for (i, (at, size, part)) in flames.iter().enumerate() {
            self.flames[i] = at.extend(*size).to_array();
            // What `flame_light` would work out for every pixel, once. A flame is full within
            // `0.1 + 0.2 * size` of a square metre and gone at `FLAME_REACH` (0.6 to 1 of it).
            let flicker = 1.0 + 0.06 * (time * 9.0 + at.x * 7.0).sin() + 0.04 * (time * 23.0 + at.z * 5.0).sin();
            let full = 0.1 + 0.2 * size;
            let reach = FLAME_REACH * (0.6 + 0.4 * size);
            self.glows[i] = [part * flicker, reach * reach, full, full / (reach * reach)];
        }
    }

    fn shade(&mut self, casters: &[Caster], eye: Vec3) {
        let mut near: Vec<&Caster> = casters.iter().collect();
        near.sort_by(|a, b| a.around.truncate().distance_squared(eye).total_cmp(&b.around.truncate().distance_squared(eye)));
        near.truncate(CASTERS);
        self.cheap2[3] = near.len() as f32;
        for (i, c) in near.into_iter().enumerate() {
            self.crowd[i] = c.around.to_array();
            self.casters[i] = c.balls.map(|b| b.to_array());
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
    let cheap = &input.cheap_fog;
    let part = input.bloom * 0.5;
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
        sun_dir: v4(-to_sun, env.moon),
        sun_color: v4(env.sun_color, 0.0),
        sky_color: v4(env.sky_color, 0.0),
        atmo_sun: v4(env.atmosphere_sun, env.atmosphere_sample),
        skybox_color: v4(env.skybox_color, input.atmosphere_density),
        fog: [input.fog_density, input.fog_height, if cheap.enabled { cheap.lum_reduction } else { 0.002 }, if input.fog { 1.0 } else { 0.0 }],
        point_light: v4(env.point_light, 0.0),
        earth: [0.0, -EARTH_RADIUS, 0.0, EARTH_RADIUS],
        tints,
        viewport: [w, h, 1.0 / w, 1.0 / h],
        misc: [input.exposure, env.night, input.undulation, if reflect { 1.0 } else { 0.0 }],
        sun: [input.sun_size, input.sun_intensity, 1.0, sun_disc_cos(input.sun_size, to_sun.y)],
        cheap: [cheap.near, cheap.far, 1.0 / (cheap.far - cheap.near).max(0.1), if cheap.enabled { 1.0 } else { 0.0 }],
        cheap2: [cheap.height, cheap.height_density, 0.0, 0.0],
        post: [(1.0 - part) * 0.25, part + input.bloom_over, env.surroundings, if input.screen_reflections { 1.0 } else { 0.0 }],
        prev_view_proj: before.to_cols_array_2d(),
        taa: taa.to_array(),
        flames: [[0.0; 4]; FLAMES],
        glows: [[0.0; 4]; FLAMES],
        crowd: [[0.0; 4]; CASTERS],
        casters: [[[0.0; 4]; BALLS_EACH]; CASTERS],
    }
}

/// `u_sunAccess.y`: cosine of the sun's apparent radius as Sky.exe derives it from the sun size
/// and height. (`u_sunAccess.x`, how much of the sun the camera can see, comes from shadow tests
/// the renderer does not run; the sun is treated as unblocked.)
fn sun_disc_cos(sun_size: f32, sun_height: f32) -> f32 {
    let t = (1200.0 - 600.0 * sun_height.abs()) * sun_size;
    30000.0 / (t * t + 30000.0 * 30000.0).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floor_is_drawn_between_what_is_under_and_over_it() {
        let eye = Vec3::new(0.0, 5.0, 40.0);
        let floor = ("floor", Vec3::new(-100.0, -0.1, -100.0), Vec3::new(100.0, 0.1, 100.0));
        let cube = |name: &'static str, y: f32, z: f32| (name, Vec3::new(-1.0, y - 1.0, z - 1.0), Vec3::new(1.0, y + 1.0, z + 1.0));
        let outside = ("outside", Vec3::new(200.0, 3.0, 0.0), Vec3::new(201.0, 4.0, 1.0));
        let mut list = vec![cube("beam", 3.0, -60.0), outside, floor, cube("below", -3.0, 30.0), cube("lamp", 3.0, 20.0)];
        around_sheets(&mut list, eye, |t| (t.1, t.2));
        let names: Vec<_> = list.iter().map(|t| t.0).collect();
        assert_eq!(names, ["outside", "below", "floor", "beam", "lamp"]);
    }
}

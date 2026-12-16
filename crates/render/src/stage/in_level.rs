//! What ties the studio's kids and props to the level they stand in: the light each of them gets
//! there, and the shadows they leave.
use super::*;
use crate::level::light_field::LocalLight;
use crate::level::{BALLS_EACH, COMMON_WGSL, Caster, TONE_WGSL};
use glam::Vec4;

/// The shader of everything the studio draws with materials: the level's light, then the studio's.
pub(super) fn avatar_wgsl() -> String {
    [COMMON_WGSL, include_str!("in_level.wgsl"), TONE_WGSL, include_str!("avatar.wgsl")].join("\n")
}

/// `Place` in `in_level.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Place {
    to_level: [[f32; 4]; 4],
    sky: [f32; 4],
    sun: [f32; 4],
    side: [f32; 4],
    ground: [f32; 4],
    rig: [f32; 4],
    tint: [f32; 4],
    heart: [f32; 4],
}

/// What a dynamic offset has to be a multiple of, on any device.
const STRIDE: usize = 256;
const _: () = assert!(size_of::<Place>() <= STRIDE);

/// One [`Place`] for the studio, which is none, then one for each kid and each prop.
pub(super) struct Places {
    pub(super) layout: wgpu::BindGroupLayout,
    buffer: wgpu::Buffer,
    /// Bound in place of the level's own while there is none.
    no_frame: wgpu::Buffer,
    no_exposure: wgpu::TextureView,
}

/// Where in [`Places`] each thing has its light.
pub(super) struct Bound {
    group: wgpu::BindGroup,
    kids: usize,
    on: bool,
}

impl Bound {
    pub(super) fn studio(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(2, &self.group, &[0]);
    }
    pub(super) fn kid(&self, pass: &mut wgpu::RenderPass<'_>, kid: usize) {
        self.set(pass, 1 + kid);
    }
    pub(super) fn prop(&self, pass: &mut wgpu::RenderPass<'_>, prop: usize) {
        self.set(pass, 1 + self.kids + prop);
    }
    fn set(&self, pass: &mut wgpu::RenderPass<'_>, i: usize) {
        pass.set_bind_group(2, &self.group, &[if self.on { (i * STRIDE) as u32 } else { 0 }]);
    }
}

fn places_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("places"),
        size: (count * STRIDE) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Places {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let uniform = |binding: u32, has_dynamic_offset: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset, min_binding_size: None },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("places"),
            entries: &[
                uniform(0, false),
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
                uniform(2, true),
            ],
        });
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("no exposure"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            layout,
            buffer: places_buffer(device, 16),
            no_frame: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("no level"),
                size: crate::level::FRAME_SIZE,
                usage: wgpu::BufferUsages::UNIFORM,
                mapped_at_creation: false,
            }),
            no_exposure: texture.create_view(&Default::default()),
        }
    }
}

impl AvatarRenderState {
    /// Puts down the light of every kid and prop for this frame. `matched` is whether the level's
    /// light was asked for, and `hearts` where each kid's is; otherwise they are lit as in the studio.
    pub(super) fn bind_places(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, kids: &[AvatarRenderInput], hearts: &[Vec4], matched: bool) -> Bound {
        let on = matched && self.level.is_shown();
        let mut places = vec![Place::default()];
        if on {
            let props = self.map_parts.iter().chain(self.ghost_part.iter().map(|(_, part, _)| part));
            let props = props.map(|p| ((p.world_bbox.0 + p.world_bbox.1) * 0.5).with_y(p.world_bbox.0.y));
            let at: Vec<Vec3> = (0..self.avatars.len())
                .map(|i| kids.get(i).map_or(Vec3::ZERO, |k| Vec3::from(k.avatar_xf.offset)))
                .chain(props)
                .collect();
            let rig = self.light_rig;
            let to_level = self.level.to_level();
            let hearts = hearts.iter().copied().chain(std::iter::repeat(Vec4::ZERO));
            places.extend(at.into_iter().zip(hearts).map(|(p, heart)| place(&self.level.local_light(p), to_level, &rig, heart)));
        }
        let mut bytes = vec![0u8; places.len() * STRIDE];
        for (to, p) in bytes.chunks_exact_mut(STRIDE).zip(&places) {
            to[..size_of::<Place>()].copy_from_slice(bytemuck::bytes_of(p));
        }
        if self.places.buffer.size() < bytes.len() as u64 {
            self.places.buffer = places_buffer(device, places.len().next_power_of_two());
        }
        queue.write_buffer(&self.places.buffer, 0, &bytes);
        let own = &self.places;
        let (frame, exposure) = self.level.bindings().unwrap_or((&own.no_frame, &own.no_exposure));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("places"),
            layout: &own.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(exposure) },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &own.buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<Place>() as u64),
                    }),
                },
            ],
        });
        Bound { group, kids: self.avatars.len(), on }
    }
}

fn place(light: &LocalLight, to_level: Mat4, rig: &LightRig, heart: Vec4) -> Place {
    // A colour of the user's own replaces the hue of the sun, not how bright it is.
    let tint = rig.key_color.map_or(Vec3::ONE, |c| Vec3::from(srgb_to_linear3(c)));
    Place {
        to_level: to_level.to_cols_array_2d(),
        sky: light.sky.extend(light.sunlit).to_array(),
        sun: light.sun.extend(light.lamps).to_array(),
        side: light.from.extend(1.0).to_array(),
        ground: light.ground.extend(0.0).to_array(),
        rig: [rig.key.clamp(0.0, 4.0), rig.fill.clamp(0.0, 4.0), rig.rim.clamp(0.0, 4.0), 0.0],
        tint: tint.extend(1.0).to_array(),
        heart: heart.to_array(),
    }
}

/// Bones a kid's balls sit on, with their radius in the kid's own units (a tenth of a metre).
const BALLS: [(&str, f32); BALLS_EACH] = [
    ("M_hairCenter", 2.1),
    ("M_chest", 1.7),
    ("M_hip", 1.8),
    ("L_knee", 0.95),
    ("R_knee", 0.95),
    ("L_foot", 0.7),
    ("R_foot", 0.7),
    ("L_elbow", 0.8),
    ("R_elbow", 0.8),
    ("L_WingBTip", 1.2),
    ("R_WingBTip", 1.2),
    ("M_WingBTip", 1.3),
];

/// The shadow of a kid posed as `joints` (studio space). `cape`: whether they wear one.
pub(super) fn caster_of(bones: &[data::game::mesh::Bone], joints: &[Mat4], cape: bool, to_level: Mat4) -> Option<Caster> {
    let scale = to_level.x_axis.truncate().length();
    let mut balls = [Vec4::ZERO; BALLS_EACH];
    for (ball, (name, radius)) in balls.iter_mut().zip(BALLS) {
        if name.contains("Wing") && !cape {
            continue;
        }
        let Some(joint) = bones.iter().position(|b| b.name == name).and_then(|i| joints.get(i)) else { continue };
        let size = joint.x_axis.truncate().length();
        *ball = to_level.transform_point3(joint.w_axis.truncate()).extend(radius * size * scale);
    }
    let there = || balls.iter().filter(|b| b.w > 0.0);
    let (lo, hi) = there().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), b| (lo.min(b.truncate() - b.w), hi.max(b.truncate() + b.w)));
    let middle = (lo + hi) * 0.5;
    let reach = there().map(|b| b.truncate().distance(middle) + b.w).fold(0.0, f32::max);
    (reach > 0.0 && reach.is_finite()).then(|| Caster { around: middle.extend(reach), balls })
}

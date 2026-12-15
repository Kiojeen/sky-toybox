//! Reading the picture back: the depth under one pixel, and whole frames.

use anyhow::{Context, Result};
use glam::{Vec2, Vec3, Vec4};

use super::LevelRenderer;
use super::pipelines::{buffer_entry, depth_entry, pipeline_layout};

const SHADER: &str = r#"
@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var<storage, read_write> probe: array<u32, 4>;

@compute @workgroup_size(1)
fn main() {
    let p = min(vec2u(probe[0], probe[1]), textureDimensions(depth) - 1u);
    probe[2] = bitcast<u32>(textureLoad(depth, p, 0));
}
"#;

/// Reads one texel of a depth texture. Depth formats only allow whole-texture copies, so a
/// one-thread compute pass fetches it into a buffer.
pub(super) struct DepthProbe {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
    buffer: wgpu::Buffer,
    staging: wgpu::Buffer,
}

impl DepthProbe {
    pub fn new(device: &wgpu::Device) -> Self {
        let stage = wgpu::ShaderStages::COMPUTE;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("depth probe"),
            entries: &[depth_entry(0, stage), buffer_entry(1, stage, wgpu::BufferBindingType::Storage { read_only: false })],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("depth probe"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("depth probe"),
            layout: Some(&pipeline_layout(device, "depth probe", &[&layout])),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        use wgpu::BufferUsages as U;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some("depth probe"), size: 16, usage, mapped_at_creation: false })
        };
        Self { layout, pipeline, buffer: buffer(U::STORAGE | U::COPY_DST | U::COPY_SRC), staging: buffer(U::MAP_READ | U::COPY_DST) }
    }

    fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue, depth: &wgpu::TextureView, x: u32, y: u32) -> Option<f32> {
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&[x, y, 0u32, 0]));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("depth probe"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 1, resource: self.buffer.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &self.staging, 0, 16);
        queue.submit([encoder.finish()]);
        let bytes = read_buffer(device, &self.staging).ok()?;
        Some(f32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?))
    }
}

/// Waits for the GPU and copies a mappable buffer's content.
fn read_buffer(device: &wgpu::Device, staging: &wgpu::Buffer) -> Result<Vec<u8>> {
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().context("readback")?.map_err(|e| anyhow::anyhow!("map failed: {e:?}"))?;
    let bytes = slice.get_mapped_range().map(|m| m.to_vec()).map_err(|e| anyhow::anyhow!("map failed: {e:?}"));
    staging.unmap();
    bytes
}

impl LevelRenderer {
    /// The opaque surface (terrain, objects, clouds, water) seen through `uv` (0..1 across the
    /// viewport) in the last frame, or `None` for sky.
    pub fn surface_point(&self, device: &wgpu::Device, queue: &wgpu::Queue, uv: Vec2) -> Option<Vec3> {
        let t = self.targets.as_ref()?;
        let uv = uv.clamp(Vec2::ZERO, Vec2::splat(0.9999));
        let (x, y) = ((uv.x * t.width as f32) as u32, (uv.y * t.height as f32) as u32);
        let probe = self.depth_probe.get_or_init(|| DepthProbe::new(device));
        let depth = probe.read(device, queue, &t.depth_view, x, y)?;
        // Reverse-Z with an infinite far plane: 0 is the sky.
        if depth <= 0.0 {
            return None;
        }
        let ndc = Vec4::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
        let w = self.last_inv_view_proj * ndc;
        Some(self.last_eye + w.truncate() / w.w)
    }

    /// The average luminance the eye is used to after the last frame: what the picture is divided
    /// by, within the game's limits.
    pub fn adapted_luminance(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<f32> {
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("adapted luminance"),
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.lum1_view.texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &staging, layout: Default::default() },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let bytes = read_buffer(device, &staging)?;
        // The red half of an Rg16Float texel, in log2.
        let log = half::f16::from_le_bytes([bytes[0], bytes[1]]).to_f32();
        Ok(log.exp2().clamp(0.004, 2.5))
    }

    /// Reads back the last rendered frame as tightly packed sRGB RGBA8.
    pub fn capture(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<(u32, u32, Vec<u8>)> {
        let t = self.targets.as_ref().context("nothing rendered yet")?;
        let (w, h) = (t.width, t.height);
        let padded = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture"),
            size: padded as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            t.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        let mut rgba = read_buffer(device, &staging)?;
        // Close the gaps the row alignment left.
        let row = w as usize * 4;
        for y in 1..h as usize {
            rgba.copy_within(y * padded as usize..y * padded as usize + row, y * row);
        }
        rgba.truncate(row * h as usize);
        Ok((w, h, rgba))
    }
}

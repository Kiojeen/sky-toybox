//! Putting textures on the GPU.

use glam::{UVec3, Vec3};
use data::game::ktx::Upload;
use std::collections::HashMap;

use super::scene::{SceneData, TexId};

/// A level's material textures.
pub(super) struct Textures {
    views: Vec<wgpu::TextureView>,
    single_channel: Vec<bool>,
}

/// Masks with only a red channel, which the shaders spread.
fn single(format: wgpu::TextureFormat) -> bool {
    matches!(format, wgpu::TextureFormat::Bc4RUnorm | wgpu::TextureFormat::EacR11Unorm)
}

impl Textures {
    pub fn upload(device: &wgpu::Device, queue: &wgpu::Queue, scene: &SceneData) -> Self {
        Self {
            views: scene.textures.iter().map(|t| texture_2d(device, queue, &t.upload, &t.name)).collect(),
            single_channel: scene.textures.iter().map(|t| single(t.upload.format)).collect(),
        }
    }

    /// As [`Self::upload`], but keeps what is in `held` by name and lets go of what the scene
    /// does not use.
    pub fn update(device: &wgpu::Device, queue: &wgpu::Queue, scene: &SceneData, held: &mut HashMap<String, (wgpu::TextureView, bool)>) -> Self {
        let mut now = HashMap::with_capacity(scene.textures.len());
        for t in &scene.textures {
            let old = held.remove(&t.name).filter(|_| t.upload.levels.is_empty());
            let new = || (texture_2d(device, queue, &t.upload, &t.name), single(t.upload.format));
            now.insert(t.name.clone(), old.unwrap_or_else(new));
        }
        *held = now;
        let (views, single_channel) = scene.textures.iter().map(|t| held[&t.name].clone()).unzip();
        Self { views, single_channel }
    }

    pub fn group(&self, device: &wgpu::Device, label: &str, layout: &wgpu::BindGroupLayout, ids: &[TexId]) -> wgpu::BindGroup {
        let entries: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(b, &id)| wgpu::BindGroupEntry { binding: b as u32, resource: wgpu::BindingResource::TextureView(&self.views[id]) })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
    }

    /// Bit `i` set: texture `ids[i]` holds one channel, which the shader spreads to all four
    /// (the game's masks are read through any channel).
    pub fn masks(&self, ids: &[TexId]) -> u32 {
        ids.iter().enumerate().map(|(b, &id)| u32::from(self.single_channel[id]) << b).sum()
    }
}

fn texture_2d(device: &wgpu::Device, queue: &wgpu::Queue, data: &Upload, label: &str) -> wgpu::TextureView {
    let (bw, bh) = data.format.block_dimensions();
    let block_bytes = data.format.block_copy_size(None).unwrap_or(4);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: data.width.next_multiple_of(bw),
            height: data.height.next_multiple_of(bh),
            depth_or_array_layers: 1,
        },
        mip_level_count: data.levels.len().max(1) as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: data.format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, bytes) in data.levels.iter().enumerate() {
        let blocks_w = (data.width >> level).max(1).div_ceil(bw);
        let blocks_h = (data.height >> level).max(1).div_ceil(bh);
        let Some(bytes) = bytes.get(..(blocks_w * blocks_h * block_bytes) as usize) else {
            break;
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { mip_level: level as u32, ..texture.as_image_copy() },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(blocks_w * block_bytes), rows_per_image: Some(blocks_h) },
            wgpu::Extent3d { width: blocks_w * bw, height: blocks_h * bh, depth_or_array_layers: 1 },
        );
    }
    texture.create_view(&Default::default())
}

/// A 3D texture with one mip of tightly packed texels, `texel` bytes each.
pub(super) fn texture_3d(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    format: wgpu::TextureFormat,
    dims: UVec3,
    data: &[u8],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d { width: dims.x, height: dims.y, depth_or_array_layers: dims.z };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let texel = format.block_copy_size(None).unwrap_or(1);
    queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(dims.x * texel), rows_per_image: Some(dims.y) },
        size,
    );
    texture.create_view(&Default::default())
}

/// Edge of [`stand_in_noise`].
pub(super) const NOISE_SIZE: u32 = 32;

/// Tiling value-noise fBm in R8, for installs without the game's cloud noise volume.
pub(super) fn stand_in_noise() -> Vec<u8> {
    let hash = |x: u32, y: u32, z: u32, period: u32| -> f32 {
        let mut h = (x % period).wrapping_mul(73_856_093)
            ^ (y % period).wrapping_mul(19_349_663)
            ^ (z % period).wrapping_mul(83_492_791)
            ^ period.wrapping_mul(2_654_435_761);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        (h & 0xffff) as f32 / 65535.0
    };
    let octave = |p: Vec3, period: u32| -> f32 {
        let i = p.floor();
        let t = p - i;
        let t = t * t * (Vec3::splat(3.0) - 2.0 * t);
        let i = i.as_uvec3();
        let c = |dx, dy, dz| hash(i.x + dx, i.y + dy, i.z + dz, period);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let lx = |dy, dz| mix(c(0, dy, dz), c(1, dy, dz), t.x);
        let ly = |dz| mix(lx(0, dz), lx(1, dz), t.y);
        mix(ly(0), ly(1), t.z)
    };
    let n = NOISE_SIZE;
    let mut data = Vec::with_capacity((n * n * n) as usize);
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = UVec3::new(x, y, z).as_vec3() / n as f32;
                let v: f32 = [(4u32, 4.0), (8, 2.0), (16, 1.0)].iter().map(|&(period, w)| w * octave(p * period as f32, period)).sum();
                data.push((v / 7.0 * 255.0).round() as u8);
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    #[test]
    fn stand_in_noise_varies_around_the_middle() {
        let n = super::stand_in_noise();
        let mean = n.iter().map(|&v| v as f32).sum::<f32>() / n.len() as f32;
        assert!((100.0..155.0).contains(&mean), "{mean}");
        assert!(n.iter().max() > Some(&190) && n.iter().min() < Some(&65));
    }
}

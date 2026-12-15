//! Copies out of the program's buffers and textures, made by the graphics card inside the batch
//! that uses them. The program's own fences and semaphores then also keep the copied things
//! alive and unchanged until the copy is done, and its threads never read from slow memory.

use ash::vk::{self, Handle};

use crate::device::Device;
use crate::pass;

const OK: vk::Result = vk::Result::SUCCESS;

/// Memory the copies land in, which this process can read.
pub struct Landing {
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    at: *const u8,
    pub size: u64,
}

// SAFETY: the address is only read from, and only once the card has finished writing.
unsafe impl Send for Landing {}

impl Landing {
    pub fn new(d: &Device, size: u64) -> Option<Self> {
        let info = vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::TRANSFER_DST);
        let mut buffer = vk::Buffer::null();
        if pass!(d, create_buffer, d.handle, &info, std::ptr::null(), &mut buffer) != OK {
            return None;
        }
        let mut made = Self { buffer, memory: vk::DeviceMemory::null(), at: std::ptr::null(), size };
        if made.fill_in(d).is_none() {
            made.free(d);
            return None;
        }
        Some(made)
    }

    fn fill_in(&mut self, d: &Device) -> Option<()> {
        use vk::MemoryPropertyFlags as M;
        let mut need = vk::MemoryRequirements::default();
        let () = pass!(d, buffer_memory_requirements, d.handle, self.buffer, &mut need);
        // Cached memory is many times faster to read.
        let ty = [M::HOST_VISIBLE | M::HOST_CACHED, M::HOST_VISIBLE].into_iter().find_map(|want| {
            let types = &d.memory.memory_types[..d.memory.memory_type_count as usize];
            types.iter().enumerate().position(|(i, t)| need.memory_type_bits & (1 << i) != 0 && t.property_flags.contains(want))
        })?;
        let info = vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(ty as u32);
        if pass!(d, allocate_memory, d.handle, &info, std::ptr::null(), &mut self.memory) != OK {
            return None;
        }
        if pass!(d, bind_buffer_memory, d.handle, self.buffer, self.memory, 0) != OK {
            return None;
        }
        let mut at = std::ptr::null_mut();
        let r: vk::Result = pass!(d, map_memory, d.handle, self.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty(), &mut at);
        self.at = at.cast_const().cast();
        (r == OK && !at.is_null()).then_some(())
    }

    /// Makes what the card wrote visible here.
    pub fn arrived(&self, d: &Device) {
        let range = vk::MappedMemoryRange::default().memory(self.memory).size(vk::WHOLE_SIZE);
        let _: vk::Result = pass!(d, invalidate_mapped, d.handle, 1, &range);
    }

    pub fn bytes(&self, at: u64, size: u64) -> &[u8] {
        if at.checked_add(size).is_none_or(|end| end > self.size) {
            return &[];
        }
        // SAFETY: inside the mapped buffer, and the card has finished with it.
        unsafe { std::slice::from_raw_parts(self.at.add(at as usize), size as usize) }
    }

    pub fn free(self, d: &Device) {
        let () = pass!(d, destroy_buffer, d.handle, self.buffer, std::ptr::null());
        let () = pass!(d, free_memory, d.handle, self.memory, std::ptr::null());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub from: vk::Buffer,
    pub at: u64,
    pub size: u64,
    pub to: u64,
}

pub struct MipPart {
    pub mip: u32,
    pub at: [u32; 2],
    pub size: [u32; 2],
    pub to: u64,
}

pub struct Picture {
    pub image: vk::Image,
    /// The layout it is in while it is drawn with.
    pub layout: vk::ImageLayout,
    pub layer: u32,
    pub parts: Vec<MipPart>,
}

/// A command buffer that copies all of it, from a pool only used under the lock of the frame.
pub fn commands(d: &Device, pool: vk::CommandPool, to: vk::Buffer, regions: &[Region], pictures: &[Picture]) -> Option<vk::CommandBuffer> {
    let info = vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1);
    let mut c = vk::CommandBuffer::null();
    if pass!(d, allocate_commands, d.handle, &info, &mut c) != OK {
        return None;
    }
    // SAFETY: the loader's own function, for an object made below it.
    if unsafe { d.set_loader_data?(d.handle, c.as_raw() as *mut _) } != OK {
        return None;
    }
    let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    if pass!(d, begin_commands, c, &begin) != OK {
        return None;
    }

    use vk::{AccessFlags as A, ImageLayout as L, PipelineStageFlags as P};
    let picture_barriers = |there: bool| -> Vec<vk::ImageMemoryBarrier> {
        let turn = |p: &Picture| {
            let (from, to) = if there { (p.layout, L::TRANSFER_SRC_OPTIMAL) } else { (L::TRANSFER_SRC_OPTIMAL, p.layout) };
            let (src, dst) = if there { (A::MEMORY_WRITE, A::TRANSFER_READ) } else { (A::empty(), A::MEMORY_READ) };
            let mips = p.parts.iter().map(|m| m.mip);
            let first = mips.clone().min().unwrap_or(0);
            let range = vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: first,
                level_count: mips.max().unwrap_or(0) - first + 1,
                base_array_layer: p.layer,
                layer_count: 1,
            };
            vk::ImageMemoryBarrier::default()
                .src_access_mask(src)
                .dst_access_mask(dst)
                .old_layout(from)
                .new_layout(to)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(p.image)
                .subresource_range(range)
        };
        pictures.iter().map(turn).collect()
    };
    let barrier = |from: P, to: P, src: A, dst: A, pictures: &[vk::ImageMemoryBarrier]| {
        let memory = vk::MemoryBarrier::default().src_access_mask(src).dst_access_mask(dst);
        let (n, p) = (pictures.len() as u32, pictures.as_ptr());
        let () = pass!(d, pipeline_barrier, c, from, to, vk::DependencyFlags::empty(), 1, &memory, 0, std::ptr::null(), n, p);
    };

    // After everything the program has written, its own threads' writes included.
    barrier(P::ALL_COMMANDS, P::TRANSFER, A::MEMORY_WRITE, A::TRANSFER_READ, &picture_barriers(true));
    let mut rest = regions;
    while let Some(first) = rest.first() {
        let n = rest.iter().take_while(|r| r.from == first.from).count();
        let parts: Vec<_> = rest[..n].iter().map(|r| vk::BufferCopy { src_offset: r.at, dst_offset: r.to, size: r.size }).collect();
        let () = pass!(d, copy_buffer, c, first.from, to, parts.len() as u32, parts.as_ptr());
        rest = &rest[n..];
    }
    for p in pictures {
        let parts: Vec<_> = p
            .parts
            .iter()
            .map(|m| vk::BufferImageCopy {
                buffer_offset: m.to,
                buffer_row_length: 0,
                buffer_image_height: 0,
                image_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: m.mip,
                    base_array_layer: p.layer,
                    layer_count: 1,
                },
                image_offset: vk::Offset3D { x: m.at[0] as i32, y: m.at[1] as i32, z: 0 },
                image_extent: vk::Extent3D { width: m.size[0], height: m.size[1], depth: 1 },
            })
            .collect();
        let () = pass!(d, copy_image_to_buffer, c, p.image, L::TRANSFER_SRC_OPTIMAL, to, parts.len() as u32, parts.as_ptr());
    }
    // Nothing the program does next may overtake the copies, and this process may read them.
    barrier(P::TRANSFER, P::ALL_COMMANDS | P::HOST, A::TRANSFER_WRITE, A::HOST_READ, &picture_barriers(false));
    (pass!(d, end_commands, c) == OK).then_some(c)
}

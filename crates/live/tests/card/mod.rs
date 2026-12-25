//! Enough Vulkan to draw with the game's own compiled shaders, for the tests.
#![allow(dead_code)]

use ash::vk;
use data::game::ktx::{Codec, KtxImage, level_size};
use std::ffi::CStr;

/// What a shader reads, from its code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reads {
    Constants,
    Storage,
    /// `Dim` of the image type: 1 flat, 2 volume, 3 cube.
    Texture(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub set: u32,
    pub binding: u32,
    pub reads: Reads,
}

pub fn code(path: &std::path::Path) -> Vec<u32> {
    std::fs::read(path).unwrap().as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

/// Instructions of a module: number and operands.
pub fn instructions(code: &[u32]) -> impl Iterator<Item = (u32, &[u32])> {
    let mut at = 5;
    std::iter::from_fn(move || {
        let head = *code.get(at)?;
        let all = &code[at + 1..at + (head >> 16) as usize];
        at += (head >> 16) as usize;
        Some((head & 0xffff, all))
    })
}

pub fn slots(code: &[u32]) -> Vec<Slot> {
    use std::collections::HashMap;
    let mut set = HashMap::new();
    let mut binding = HashMap::new();
    let mut types: HashMap<u32, (u32, Vec<u32>)> = HashMap::new();
    let mut out = Vec::new();
    for (op, a) in instructions(code) {
        match op {
            71 if a[1] == 34 => drop(set.insert(a[0], a[2])),
            71 if a[1] == 33 => drop(binding.insert(a[0], a[2])),
            // Image, sampled image, pointer.
            25 | 27 | 32 => drop(types.insert(a[0], (op, a[1..].to_vec()))),
            59 if binding.contains_key(&a[1]) => {
                let reads = match a[2] {
                    2 => Reads::Constants,
                    12 => Reads::Storage,
                    _ => {
                        let sampled = &types[&types[&a[0]].1[1]];
                        let image = if sampled.0 == 27 { &types[&sampled.1[0]] } else { sampled };
                        Reads::Texture(image.1[1])
                    }
                };
                out.push(Slot { set: set[&a[1]], binding: binding[&a[1]], reads });
            }
            _ => {}
        }
    }
    out
}

pub struct Card {
    _entry: ash::Entry,
    pub instance: ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: ash::Device,
    pub queue: vk::Queue,
    memory: vk::PhysicalDeviceMemoryProperties,
    commands: vk::CommandPool,
    fence: vk::Fence,
    sampler: vk::Sampler,
    pub feedback: Option<ash::ext::transform_feedback::Device>,
}

#[derive(Clone, Copy)]
pub struct Buffer {
    pub raw: vk::Buffer,
    pub at: *mut u8,
    pub size: u64,
}

impl Buffer {
    pub fn write(&self, offset: usize, bytes: &[u8]) {
        assert!(offset + bytes.len() <= self.size as usize && !self.at.is_null());
        // SAFETY: the buffer is mapped, and the range is inside it.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.at.add(offset), bytes.len()) };
    }

    pub fn read(&self, size: usize) -> &[u8] {
        assert!(size <= self.size as usize && !self.at.is_null());
        // SAFETY: as above; the card has finished with it.
        unsafe { std::slice::from_raw_parts(self.at, size) }
    }
}

pub const COLOUR: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
pub const DEPTH: vk::Format = vk::Format::D32_SFLOAT;

pub struct Program {
    pub pipeline: vk::Pipeline,
    pub layout: vk::PipelineLayout,
    pub sets: Vec<vk::DescriptorSetLayout>,
    pub slots: Vec<Slot>,
}

/// One vertex input: location, buffer slot, format, offset.
pub type Attribute = (u32, u32, vk::Format, u32);

impl Card {
    /// `None` without a card that does Vulkan 1.3, which the game's shaders are made for.
    pub fn open(feedback: bool) -> Option<Self> {
        // SAFETY: plain Vulkan, used as it says; everything lives until the process ends.
        unsafe {
            let entry = ash::Entry::load().ok()?;
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
            let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None).ok()?;
            let physical = instance.enumerate_physical_devices().ok()?.into_iter().find(|p| instance.get_physical_device_properties(*p).api_version >= vk::API_VERSION_1_3)?;
            let families = instance.get_physical_device_queue_family_properties(physical);
            let family = families.iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))? as u32;
            let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
            let has = |n: &CStr| instance.enumerate_device_extension_properties(physical).unwrap_or_default().iter().any(|e| e.extension_name_as_c_str() == Ok(n));
            if feedback && !has(ash::ext::transform_feedback::NAME) {
                return None;
            }
            let names = [ash::ext::transform_feedback::NAME.as_ptr()];
            let mut later = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true).maintenance4(true).shader_demote_to_helper_invocation(true);
            let mut also = vk::PhysicalDeviceTransformFeedbackFeaturesEXT::default().transform_feedback(true);
            let basic = vk::PhysicalDeviceFeatures::default().sampler_anisotropy(true).texture_compression_bc(true);
            let mut info = vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_features(&basic).push_next(&mut later);
            if feedback {
                info = info.enabled_extension_names(&names).push_next(&mut also);
            }
            let device = instance.create_device(physical, &info, None).ok()?;
            let commands = vk::CommandPoolCreateInfo::default().queue_family_index(family).flags(vk::CommandPoolCreateFlags::TRANSIENT);
            let sampler = vk::SamplerCreateInfo::default().mag_filter(vk::Filter::LINEAR).min_filter(vk::Filter::LINEAR).max_lod(16.0);
            Some(Self {
                queue: device.get_device_queue(family, 0),
                memory: instance.get_physical_device_memory_properties(physical),
                commands: device.create_command_pool(&commands, None).ok()?,
                fence: device.create_fence(&vk::FenceCreateInfo::default(), None).ok()?,
                sampler: device.create_sampler(&sampler, None).ok()?,
                feedback: feedback.then(|| ash::ext::transform_feedback::Device::new(&instance, &device)),
                _entry: entry,
                instance,
                physical,
                device,
            })
        }
    }

    unsafe fn allocate(&self, need: vk::MemoryRequirements, open: bool) -> vk::DeviceMemory {
        use vk::MemoryPropertyFlags as M;
        let want = if open { M::HOST_VISIBLE | M::HOST_COHERENT } else { M::DEVICE_LOCAL };
        let types = &self.memory.memory_types[..self.memory.memory_type_count as usize];
        let ty = types.iter().enumerate().position(|(i, t)| need.memory_type_bits & (1 << i) != 0 && t.property_flags.contains(want)).unwrap();
        unsafe { self.device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(ty as u32), None).unwrap() }
    }

    pub fn buffer(&self, size: u64, usage: vk::BufferUsageFlags, open: bool) -> Buffer {
        let size = size.max(16);
        // SAFETY: see `open`.
        unsafe {
            let raw = self.device.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None).unwrap();
            let m = self.allocate(self.device.get_buffer_memory_requirements(raw), open);
            self.device.bind_buffer_memory(raw, m, 0).unwrap();
            let at = if open { self.device.map_memory(m, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).unwrap().cast() } else { std::ptr::null_mut() };
            Buffer { raw, at, size }
        }
    }

    /// A buffer only the card can read, filled through another as games do.
    pub fn filled(&self, bytes: &[u8], usage: vk::BufferUsageFlags) -> Buffer {
        let to = self.buffer(bytes.len() as u64, usage | vk::BufferUsageFlags::TRANSFER_DST, false);
        if !bytes.is_empty() {
            let from = self.buffer(bytes.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, true);
            from.write(0, bytes);
            self.run(|c| unsafe { self.device.cmd_copy_buffer(c, from.raw, to.raw, &[vk::BufferCopy { src_offset: 0, dst_offset: 0, size: bytes.len() as u64 }]) });
        }
        to
    }

    /// Fills a command buffer, sends it off and waits for it.
    pub fn run(&self, f: impl FnOnce(vk::CommandBuffer)) {
        // SAFETY: see `open`.
        unsafe {
            let info = vk::CommandBufferAllocateInfo::default().command_pool(self.commands).command_buffer_count(1);
            let c = self.device.allocate_command_buffers(&info).unwrap();
            self.device.begin_command_buffer(c[0], &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).unwrap();
            f(c[0]);
            self.device.end_command_buffer(c[0]).unwrap();
            self.device.queue_submit(self.queue, &[vk::SubmitInfo::default().command_buffers(&c)], self.fence).unwrap();
            self.device.wait_for_fences(&[self.fence], true, u64::MAX).unwrap();
            self.device.reset_fences(&[self.fence]).unwrap();
            self.device.free_command_buffers(self.commands, &c);
        }
    }

    pub fn turn(&self, c: vk::CommandBuffer, image: vk::Image, aspect: vk::ImageAspectFlags, from: vk::ImageLayout, to: vk::ImageLayout) {
        let range = vk::ImageSubresourceRange { aspect_mask: aspect, base_mip_level: 0, level_count: vk::REMAINING_MIP_LEVELS, base_array_layer: 0, layer_count: vk::REMAINING_ARRAY_LAYERS };
        let b = vk::ImageMemoryBarrier::default()
            .image(image)
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
            .subresource_range(range);
        let all = vk::PipelineStageFlags::ALL_COMMANDS;
        // SAFETY: see `open`.
        unsafe { self.device.cmd_pipeline_barrier(c, all, all, vk::DependencyFlags::empty(), &[], &[], &[b]) };
    }

    pub fn image(&self, info: &vk::ImageCreateInfo, kind: vk::ImageViewType, aspect: vk::ImageAspectFlags) -> (vk::Image, vk::ImageView) {
        // SAFETY: see `open`.
        unsafe {
            let i = self.device.create_image(info, None).unwrap();
            self.device.bind_image_memory(i, self.allocate(self.device.get_image_memory_requirements(i), false), 0).unwrap();
            let range = vk::ImageSubresourceRange { aspect_mask: aspect, base_mip_level: 0, level_count: info.mip_levels, base_array_layer: 0, layer_count: info.array_layers };
            let view = vk::ImageViewCreateInfo::default().image(i).view_type(kind).format(info.format).subresource_range(range);
            (i, self.device.create_image_view(&view, None).unwrap())
        }
    }

    /// A texture with all its mips.
    pub fn texture(&self, k: &KtxImage) -> vk::ImageView {
        use vk::Format as F;
        let format = match (k.codec, k.srgb) {
            (Codec::Bc1 { .. }, false) => F::BC1_RGB_UNORM_BLOCK,
            (Codec::Bc1 { .. }, true) => F::BC1_RGB_SRGB_BLOCK,
            (Codec::Bc2, _) => F::BC2_UNORM_BLOCK,
            (Codec::Bc3, false) => F::BC3_UNORM_BLOCK,
            (Codec::Bc3, true) => F::BC3_SRGB_BLOCK,
            (Codec::Bc4, _) => F::BC4_UNORM_BLOCK,
            (Codec::Bc4Snorm, _) => F::BC4_SNORM_BLOCK,
            (Codec::Bc5, _) => F::BC5_UNORM_BLOCK,
            (Codec::Bc5Snorm, _) => F::BC5_SNORM_BLOCK,
            (Codec::Bc7, false) => F::BC7_UNORM_BLOCK,
            (Codec::Bc7, true) => F::BC7_SRGB_BLOCK,
            (Codec::Etc(e), _) => unreachable!("{e:?}: the PC game has none"),
            (Codec::Rgba8, false) => F::R8G8B8A8_UNORM,
            (Codec::Rgba8, true) => F::R8G8B8A8_SRGB,
            (Codec::R8, _) => F::R8_UNORM,
        };
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: k.width, height: k.height, depth: 1 })
            .mip_levels(k.levels.len() as u32)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST);
        let (image, view) = self.image(&info, vk::ImageViewType::TYPE_2D, vk::ImageAspectFlags::COLOR);
        let step = |n: usize| n.next_multiple_of(16);
        let from = self.buffer(k.levels.iter().map(|l| step(l.len()) as u64).sum(), vk::BufferUsageFlags::TRANSFER_SRC, true);
        let mut at = 0;
        let mut regions = Vec::new();
        for (mip, l) in (0u32..).zip(&k.levels) {
            let (w, h) = ((k.width >> mip).max(1), (k.height >> mip).max(1));
            assert_eq!(l.len() as u64, level_size(k.codec, w, h));
            from.write(at, l);
            let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(mip).layer_count(1);
            regions.push(vk::BufferImageCopy::default().buffer_offset(at as u64).image_subresource(layers).image_extent(vk::Extent3D { width: w, height: h, depth: 1 }));
            at += step(l.len());
        }
        self.run(|c| {
            self.turn(c, image, vk::ImageAspectFlags::COLOR, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
            // SAFETY: see `open`.
            unsafe { self.device.cmd_copy_buffer_to_image(c, from.raw, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &regions) };
            self.turn(c, image, vk::ImageAspectFlags::COLOR, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        });
        view
    }

    /// One black texel of each kind, for what a shader reads but the test does not care about.
    pub fn blanks(&self) -> [vk::ImageView; 3] {
        let make = |ty, kind, layers, flags| {
            let info = vk::ImageCreateInfo::default()
                .flags(flags)
                .image_type(ty)
                .format(vk::Format::R8G8B8A8_UNORM)
                .extent(vk::Extent3D { width: 1, height: 1, depth: 1 })
                .mip_levels(1)
                .array_layers(layers)
                .samples(vk::SampleCountFlags::TYPE_1)
                .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST);
            let (image, view) = self.image(&info, kind, vk::ImageAspectFlags::COLOR);
            let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(layers);
            self.run(|c| {
                self.turn(c, image, vk::ImageAspectFlags::COLOR, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
                // SAFETY: see `open`.
                unsafe { self.device.cmd_clear_color_image(c, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &vk::ClearColorValue::default(), &[range]) };
                self.turn(c, image, vk::ImageAspectFlags::COLOR, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            });
            view
        };
        use vk::{ImageCreateFlags as C, ImageType as T, ImageViewType as V};
        [make(T::TYPE_2D, V::TYPE_2D, 1, C::empty()), make(T::TYPE_3D, V::TYPE_3D, 1, C::empty()), make(T::TYPE_2D, V::CUBE, 6, C::CUBE_COMPATIBLE)]
    }

    /// A pipeline for a pair of the game's shaders, with sets laid out as they want them.
    /// Without a fragment shader nothing is drawn.
    pub fn program(&self, vertex: &[u32], fragment: Option<&[u32]>, strides: &[(u32, bool)], attributes: &[Attribute], blends: bool) -> Option<Program> {
        let mut slots = slots(vertex);
        slots.extend(fragment.map(self::slots).unwrap_or_default());
        // SAFETY: see `open`.
        unsafe {
            let d = &self.device;
            let sets: Vec<_> = (0..2)
                .map(|set| {
                    let b: Vec<_> = slots
                        .iter()
                        .filter(|s| s.set == set)
                        .map(|s| {
                            let ty = match s.reads {
                                Reads::Constants => vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC,
                                Reads::Storage => vk::DescriptorType::STORAGE_BUFFER,
                                Reads::Texture(_) => vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                            };
                            vk::DescriptorSetLayoutBinding::default().binding(s.binding).descriptor_type(ty).descriptor_count(1).stage_flags(vk::ShaderStageFlags::ALL_GRAPHICS)
                        })
                        .collect();
                    d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&b), None).unwrap()
                })
                .collect();
            let layout = d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&sets), None).unwrap();
            let module = |code: &[u32]| d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(code), None).ok();
            let mut stages = vec![vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(module(vertex)?).name(c"main")];
            if let Some(f) = fragment {
                stages.push(vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(module(f)?).name(c"main"));
            }
            let bindings: Vec<_> = (0u32..)
                .zip(strides)
                .map(|(binding, (stride, per))| vk::VertexInputBindingDescription { binding, stride: *stride, input_rate: if *per { vk::VertexInputRate::INSTANCE } else { vk::VertexInputRate::VERTEX } })
                .collect();
            let attributes: Vec<_> = attributes.iter().map(|&(location, binding, format, offset)| vk::VertexInputAttributeDescription { location, binding, format, offset }).collect();
            let input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
            let topology = if fragment.is_some() { vk::PrimitiveTopology::TRIANGLE_LIST } else { vk::PrimitiveTopology::POINT_LIST };
            let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);
            let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
            let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0).rasterizer_discard_enable(fragment.is_none());
            let samples = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
            let depth = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(!blends).depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);
            let blend = [vk::PipelineColorBlendAttachmentState::default()
                .color_write_mask(vk::ColorComponentFlags::RGBA)
                .blend_enable(blends)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(if fragment.is_some() { &blend } else { &[] });
            let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
            let colours = [COLOUR];
            let mut targets = vk::PipelineRenderingCreateInfo::default();
            if fragment.is_some() {
                targets = targets.color_attachment_formats(&colours).depth_attachment_format(DEPTH);
            }
            let info = vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&input)
                .input_assembly_state(&assembly)
                .viewport_state(&viewport)
                .rasterization_state(&raster)
                .multisample_state(&samples)
                .depth_stencil_state(&depth)
                .color_blend_state(&blend)
                .dynamic_state(&dynamic)
                .layout(layout)
                .push_next(&mut targets);
            let made = d.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None);
            stages.iter().for_each(|s| d.destroy_shader_module(s.module, None));
            slots.sort_by_key(|s| (s.set, s.binding));
            Some(Program { pipeline: made.ok()?[0], layout, sets, slots })
        }
    }

    /// Both sets of a program, with what `give` names for each slot.
    pub fn sets(&self, p: &Program, give: &dyn Fn(&Slot) -> Given) -> Vec<vk::DescriptorSet> {
        use vk::DescriptorType as T;
        // SAFETY: see `open`.
        unsafe {
            let sizes = [T::UNIFORM_BUFFER_DYNAMIC, T::STORAGE_BUFFER, T::COMBINED_IMAGE_SAMPLER].map(|ty| vk::DescriptorPoolSize { ty, descriptor_count: 40 });
            let pool = self.device.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(2).pool_sizes(&sizes), None).unwrap();
            let sets = self.device.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&p.sets)).unwrap();
            for s in &p.slots {
                let w = vk::WriteDescriptorSet::default().dst_set(sets[s.set as usize]).dst_binding(s.binding);
                match give(s) {
                    Given::Buffer(b, range) => {
                        let info = [vk::DescriptorBufferInfo { buffer: b.raw, offset: 0, range }];
                        let ty = if s.reads == Reads::Storage { T::STORAGE_BUFFER } else { T::UNIFORM_BUFFER_DYNAMIC };
                        self.device.update_descriptor_sets(&[w.descriptor_type(ty).buffer_info(&info)], &[]);
                    }
                    Given::Texture(v) => {
                        let info = [vk::DescriptorImageInfo { sampler: self.sampler, image_view: v, image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL }];
                        self.device.update_descriptor_sets(&[w.descriptor_type(T::COMBINED_IMAGE_SAMPLER).image_info(&info)], &[]);
                    }
                }
            }
            sets
        }
    }
}

pub enum Given {
    Buffer(Buffer, u64),
    Texture(vk::ImageView),
}

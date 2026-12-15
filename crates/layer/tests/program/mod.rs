//! A small Vulkan program for the layer to look at: it draws the same few things every frame, in
//! the different ways a program can, so the test knows exactly what the layer should report.

use ash::vk;
use std::ffi::CStr;

/// Draws with a texture, constants at a dynamic offset and push constants.
const PLAIN: &str = r"
struct One { move_by: vec4f, tint: vec4f }
@group(0) @binding(0) var<uniform> one: One;
@group(0) @binding(1) var<uniform> all: vec4f;
@group(0) @binding(2) var picture: texture_2d<f32>;
struct In { @location(0) at: vec2f, @location(1) uv: vec2f, @location(2) lift: f32 }
struct Out { @builtin(position) at: vec4f, @location(0) uv: vec2f }
@vertex fn v(i: In) -> Out { return Out(vec4f(i.at * 0.2 + one.move_by.xy + vec2f(0.0, i.lift) + all.xy, 0.5, 1.0), i.uv); }
@fragment fn f(i: Out) -> @location(0) vec4f { return textureLoad(picture, vec2i(i.uv * 15.0), 0) * one.tint; }
";
/// Another shader, which the test does not ask about.
const OTHER: &str = r"
@vertex fn v(@location(0) at: vec2f, @location(1) uv: vec2f, @location(2) lift: f32) -> @builtin(position) vec4f {
    return vec4f(at * 0.05 + uv * 0.01 + lift, 0.5, 1.0);
}
@fragment fn f() -> @location(0) vec4f { return vec4f(0.0, 0.0, 1.0, 1.0); }
";

pub fn spirv(wgsl: &str) -> Vec<u32> {
    let m = naga::front::wgsl::parse_str(wgsl).unwrap();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&m).unwrap();
    let options = naga::back::spv::Options { flags: naga::back::spv::WriterFlags::empty(), ..Default::default() };
    naga::back::spv::write_vec(&m, &info, &options, None).unwrap()
}

pub fn plain() -> Vec<u32> {
    spirv(PLAIN)
}

pub const VERTEX: usize = 16;
/// Two squares, the second behind the first in the same buffer.
pub fn vertices() -> Vec<u8> {
    let corners = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let squares = [1.0f32, 2.0].into_iter().flat_map(|s| corners.map(|[x, y]| [x * s, y * s, x, y]));
    squares.flatten().flat_map(f32::to_le_bytes).collect()
}
pub const INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];
pub const SIDE: u32 = 16;
pub const MIPS: u32 = 3;
/// Mips one after the other.
pub fn picture() -> Vec<u8> {
    (0..MIPS).flat_map(|m| (0..(SIDE >> m) * (SIDE >> m)).flat_map(move |i| [i as u8, (i * 7) as u8, m as u8 * 50, 255])).collect()
}
/// What the constants of the `n`th thing are.
pub fn constants(n: u32) -> [f32; 8] {
    [n as f32 * 0.1 - 0.5, n as f32 * 0.05, 0.0, 0.0, 1.0, 0.5, 0.25 * n as f32, 1.0]
}
pub const ALL: [f32; 4] = [0.125, -0.25, 0.0, 0.0];
/// Constants of each thing start on a multiple of this.
pub const STEP: u64 = 256;
pub const SCREEN: u32 = 64;
/// Height of each instance, rewritten by the program itself for every frame.
pub const LIFT: f32 = 0.0625;

struct Made {
    device: ash::Device,
    memory: vk::PhysicalDeviceMemoryProperties,
}

impl Made {
    fn memory(&self, need: vk::MemoryRequirements, want: vk::MemoryPropertyFlags) -> vk::DeviceMemory {
        let types = &self.memory.memory_types[..self.memory.memory_type_count as usize];
        let fits = |exact: bool| {
            types.iter().enumerate().position(|(i, t)| {
                need.memory_type_bits & (1 << i) != 0 && t.property_flags.contains(want) && (!exact || !t.property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE))
            })
        };
        let device_only = !want.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
        let ty = fits(device_only).or_else(|| fits(false)).unwrap();
        unsafe { self.device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(ty as u32), None).unwrap() }
    }

    fn buffer(&self, size: u64, usage: vk::BufferUsageFlags, open: bool) -> (vk::Buffer, *mut u8) {
        unsafe {
            let b = self.device.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None).unwrap();
            use vk::MemoryPropertyFlags as M;
            let want = if open { M::HOST_VISIBLE | M::HOST_COHERENT } else { M::DEVICE_LOCAL };
            let m = self.memory(self.device.get_buffer_memory_requirements(b), want);
            self.device.bind_buffer_memory(b, m, 0).unwrap();
            let at = if open { self.device.map_memory(m, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).unwrap().cast() } else { std::ptr::null_mut() };
            (b, at)
        }
    }
}

unsafe fn write(at: *mut u8, offset: usize, bytes: &[u8]) {
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.add(offset), bytes.len()) };
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// Draws until `go_on` says no, at least three frames, and returns the last picture.
/// `None` without a graphics card.
pub fn run(window: bool, mut go_on: impl FnMut() -> bool) -> Option<Vec<u8>> {
    use vk::{AccessFlags as A, BufferUsageFlags as U, ImageLayout as L, PipelineStageFlags as P};
    unsafe {
        let entry = ash::Entry::load().ok()?;
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
        let names = [ash::khr::surface::NAME.as_ptr(), ash::ext::headless_surface::NAME.as_ptr()];
        let has = |n: &CStr| {
            entry.enumerate_instance_extension_properties(None).unwrap_or_default().iter().any(|e| e.extension_name_as_c_str() == Ok(n))
        };
        let window = window && has(ash::khr::surface::NAME) && has(ash::ext::headless_surface::NAME);
        let info = vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(if window { &names } else { &[] });
        let instance = entry.create_instance(&info, None).ok()?;
        let physical = *instance.enumerate_physical_devices().ok()?.first()?;
        let family = instance
            .get_physical_device_queue_family_properties(physical)
            .iter()
            .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))? as u32;
        let queue_info = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
        let features = vk::PhysicalDeviceFeatures::default().multi_draw_indirect(true);
        let swapchain_name = [ash::khr::swapchain::NAME.as_ptr()];
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_info)
            .enabled_features(&features)
            .enabled_extension_names(if window { &swapchain_name } else { &[] });
        let device = instance.create_device(physical, &info, None).ok()?;
        let queue = device.get_device_queue(family, 0);
        let m = Made { device: device.clone(), memory: instance.get_physical_device_memory_properties(physical) };

        // What is drawn. The first three are filled by commands, the rest by the program itself.
        let (vertex, _) = m.buffer(4096, U::VERTEX_BUFFER | U::TRANSFER_DST, false);
        let (index, _) = m.buffer(1024, U::INDEX_BUFFER | U::TRANSFER_DST, false);
        let (all, _) = m.buffer(64, U::UNIFORM_BUFFER | U::TRANSFER_DST, false);
        let (one, one_at) = m.buffer(STEP * 8, U::UNIFORM_BUFFER, true);
        let (lift, lift_at) = m.buffer(64, U::VERTEX_BUFFER, true);
        let (args, args_at) = m.buffer(64, U::INDIRECT_BUFFER, true);
        let (staging, staging_at) = m.buffer(64 << 10, U::TRANSFER_SRC | U::TRANSFER_DST, true);
        for n in 0..8 {
            write(one_at, n * STEP as usize, &floats(&constants(n as u32)));
        }
        // Two draws from a buffer: the first square, then the second by its vertex offset.
        let two: Vec<u8> = [[6u32, 1, 0, 0, 0], [3, 1, 3, 4, 1]].concat().iter().flat_map(|v| v.to_le_bytes()).collect();
        write(args_at, 0, &two);
        // The squares start a little into their buffers.
        write(staging_at, 0, &vertices());
        write(staging_at, 1024, &INDICES.map(u16::to_le_bytes).concat());
        write(staging_at, 2048, &picture());

        let extent = vk::Extent3D { width: SIDE, height: SIDE, depth: 1 };
        let image_info = |format, extent, mips, usage| {
            vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(extent)
                .mip_levels(mips)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
        };
        let colour = vk::Format::R8G8B8A8_UNORM;
        let make_image = |info: &vk::ImageCreateInfo| {
            let i = device.create_image(info, None).unwrap();
            device.bind_image_memory(i, m.memory(device.get_image_memory_requirements(i), vk::MemoryPropertyFlags::DEVICE_LOCAL), 0).unwrap();
            let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(vk::REMAINING_MIP_LEVELS).layer_count(1);
            let view = vk::ImageViewCreateInfo::default().image(i).view_type(vk::ImageViewType::TYPE_2D).format(colour).subresource_range(range);
            (i, device.create_image_view(&view, None).unwrap(), range)
        };
        let (texture, texture_view, whole) = make_image(&image_info(colour, extent, MIPS, vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST));
        let screen = vk::Extent3D { width: SCREEN, height: SCREEN, depth: 1 };
        let (target, target_view, _) = make_image(&image_info(colour, screen, 1, vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC));

        let attachment = [vk::AttachmentDescription::default()
            .format(colour)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .final_layout(L::TRANSFER_SRC_OPTIMAL)];
        let reference = [vk::AttachmentReference { attachment: 0, layout: L::COLOR_ATTACHMENT_OPTIMAL }];
        let subpass = [vk::SubpassDescription::default().color_attachments(&reference); 1];
        let pass = device.create_render_pass(&vk::RenderPassCreateInfo::default().attachments(&attachment).subpasses(&subpass), None).unwrap();
        let views = [target_view];
        let frame = vk::FramebufferCreateInfo::default().render_pass(pass).attachments(&views).width(SCREEN).height(SCREEN).layers(1);
        let frame = device.create_framebuffer(&frame, None).unwrap();

        use vk::DescriptorType as T;
        let both = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
        let binding = |n, ty| vk::DescriptorSetLayoutBinding::default().binding(n).descriptor_type(ty).descriptor_count(1).stage_flags(both);
        let bindings = [binding(0, T::UNIFORM_BUFFER_DYNAMIC), binding(1, T::UNIFORM_BUFFER), binding(2, T::SAMPLED_IMAGE)];
        let set_layout = [device.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None).unwrap()];
        let push = [vk::PushConstantRange { stage_flags: both, offset: 0, size: 16 }];
        let layout = vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layout).push_constant_ranges(&push);
        let layout = device.create_pipeline_layout(&layout, None).unwrap();
        let sizes = [T::UNIFORM_BUFFER_DYNAMIC, T::UNIFORM_BUFFER, T::SAMPLED_IMAGE].map(|ty| vk::DescriptorPoolSize { ty, descriptor_count: 1 });
        let pool = device.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes), None).unwrap();
        let set = device.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&set_layout)).unwrap()[0];
        let buffers = [(one, 32), (all, 16)].map(|(buffer, range)| [vk::DescriptorBufferInfo { buffer, offset: 0, range }]);
        let images = [vk::DescriptorImageInfo { sampler: vk::Sampler::null(), image_view: texture_view, image_layout: L::SHADER_READ_ONLY_OPTIMAL }];
        let w = |n, ty| vk::WriteDescriptorSet::default().dst_set(set).dst_binding(n).descriptor_type(ty);
        device.update_descriptor_sets(
            &[
                w(0, T::UNIFORM_BUFFER_DYNAMIC).buffer_info(&buffers[0]),
                w(1, T::UNIFORM_BUFFER).buffer_info(&buffers[1]),
                w(2, T::SAMPLED_IMAGE).image_info(&images),
            ],
            &[],
        );

        let pipeline = |wgsl: &str| {
            let code = spirv(wgsl);
            let module = device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None).unwrap();
            let stages = [(vk::ShaderStageFlags::VERTEX, c"v"), (vk::ShaderStageFlags::FRAGMENT, c"f")]
                .map(|(s, n)| vk::PipelineShaderStageCreateInfo::default().stage(s).module(module).name(n));
            let vertex_bindings = [
                vk::VertexInputBindingDescription { binding: 0, stride: VERTEX as u32, input_rate: vk::VertexInputRate::VERTEX },
                vk::VertexInputBindingDescription { binding: 1, stride: 4, input_rate: vk::VertexInputRate::INSTANCE },
            ];
            let attribute = |location, binding, format, offset| vk::VertexInputAttributeDescription { location, binding, format, offset };
            let attributes = [
                attribute(0, 0, vk::Format::R32G32_SFLOAT, 0),
                attribute(1, 0, vk::Format::R32G32_SFLOAT, 8),
                attribute(2, 1, vk::Format::R32_SFLOAT, 0),
            ];
            let input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&vertex_bindings).vertex_attribute_descriptions(&attributes);
            let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let view = [vk::Viewport { x: 0.0, y: 0.0, width: SCREEN as f32, height: SCREEN as f32, min_depth: 0.0, max_depth: 1.0 }];
            let scissor = [vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: SCREEN, height: SCREEN } }];
            let viewport = vk::PipelineViewportStateCreateInfo::default().viewports(&view).scissors(&scissor);
            let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
            let samples = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
            let blend = [vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::RGBA)];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
            let info = vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&input)
                .input_assembly_state(&assembly)
                .viewport_state(&viewport)
                .rasterization_state(&raster)
                .multisample_state(&samples)
                .color_blend_state(&blend)
                .layout(layout)
                .render_pass(pass);
            let p = device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None).unwrap()[0];
            // Programs often drop the modules once the pipelines are made.
            device.destroy_shader_module(module, None);
            p
        };
        let (plain, other) = (pipeline(PLAIN), pipeline(OTHER));

        let commands = device
            .create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family).flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER), None)
            .unwrap();
        let allocate = |level| device.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(commands).level(level).command_buffer_count(1)).unwrap()[0];
        let (c, inner) = (allocate(vk::CommandBufferLevel::PRIMARY), allocate(vk::CommandBufferLevel::SECONDARY));
        let fence = device.create_fence(&vk::FenceCreateInfo::default(), None).unwrap();
        let send = |c: vk::CommandBuffer, wait: &[vk::Semaphore], signal: &[vk::Semaphore]| {
            let (cs, stages) = ([c], [P::ALL_COMMANDS; 1]);
            let s = vk::SubmitInfo::default().command_buffers(&cs).wait_semaphores(wait).wait_dst_stage_mask(&stages[..wait.len()]).signal_semaphores(signal);
            device.queue_submit(queue, &[s], fence).unwrap();
            device.wait_for_fences(&[fence], true, u64::MAX).unwrap();
            device.reset_fences(&[fence]).unwrap();
        };
        let barrier = |c, image, from: L, to: L, range| {
            let b = vk::ImageMemoryBarrier::default()
                .image(image)
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(A::MEMORY_WRITE)
                .dst_access_mask(A::MEMORY_READ | A::MEMORY_WRITE)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(range);
            device.cmd_pipeline_barrier(c, P::ALL_COMMANDS, P::ALL_COMMANDS, vk::DependencyFlags::empty(), &[], &[], &[b]);
        };

        device.begin_command_buffer(c, &vk::CommandBufferBeginInfo::default()).unwrap();
        device.cmd_copy_buffer(c, staging, vertex, &[vk::BufferCopy { src_offset: 0, dst_offset: 512, size: vertices().len() as u64 }]);
        device.cmd_copy_buffer(c, staging, index, &[vk::BufferCopy { src_offset: 1024, dst_offset: 128, size: 12 }]);
        barrier(c, texture, L::UNDEFINED, L::TRANSFER_DST_OPTIMAL, whole);
        let mut from = 2048;
        for mip in 0..MIPS {
            let side = SIDE >> mip;
            let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(mip).layer_count(1);
            let region = vk::BufferImageCopy::default().buffer_offset(from).image_subresource(layers).image_extent(vk::Extent3D { width: side, height: side, depth: 1 });
            device.cmd_copy_buffer_to_image(c, staging, texture, L::TRANSFER_DST_OPTIMAL, &[region]);
            from += u64::from(side * side * 4);
        }
        barrier(c, texture, L::TRANSFER_DST_OPTIMAL, L::SHADER_READ_ONLY_OPTIMAL, whole);
        device.end_command_buffer(c).unwrap();
        send(c, &[], &[]);

        // A window nobody sees, where the driver has such.
        let shown = window.then(|| {
            let headless = ash::ext::headless_surface::Instance::new(&entry, &instance);
            let surface = headless.create_headless_surface(&vk::HeadlessSurfaceCreateInfoEXT::default(), None).unwrap();
            let swap = ash::khr::swapchain::Device::new(&instance, &device);
            let surfaces = ash::khr::surface::Instance::new(&entry, &instance);
            let caps = surfaces.get_physical_device_surface_capabilities(physical, surface).unwrap();
            let format = surfaces.get_physical_device_surface_formats(physical, surface).unwrap()[0];
            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(surface)
                .min_image_count(caps.min_image_count.max(2))
                .image_format(format.format)
                .image_color_space(format.color_space)
                .image_extent(vk::Extent2D { width: SCREEN, height: SCREEN })
                .image_array_layers(1)
                .image_usage(vk::ImageUsageFlags::TRANSFER_DST)
                .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
                .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                .present_mode(vk::PresentModeKHR::FIFO);
            let chain = swap.create_swapchain(&info, None).unwrap();
            let images = swap.get_swapchain_images(chain).unwrap();
            let signals = [0; 2].map(|_| device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).unwrap());
            (swap, surfaces, surface, chain, images, signals)
        });

        let mut frames = 0;
        while frames < 3 || go_on() {
            frames += 1;
            write(lift_at, 0, &floats(&[0.0, LIFT]));
            let inherit = vk::CommandBufferInheritanceInfo::default().render_pass(pass).framebuffer(frame);
            let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::RENDER_PASS_CONTINUE).inheritance_info(&inherit);
            device.begin_command_buffer(inner, &begin).unwrap();
            let state = |c, n: u32| {
                device.cmd_bind_pipeline(c, vk::PipelineBindPoint::GRAPHICS, plain);
                device.cmd_bind_vertex_buffers(c, 0, &[vertex, lift], &[512, 0]);
                device.cmd_bind_index_buffer(c, index, 128, vk::IndexType::UINT16);
                device.cmd_bind_descriptor_sets(c, vk::PipelineBindPoint::GRAPHICS, layout, 0, &[set], &[n * STEP as u32]);
                device.cmd_push_constants(c, layout, both, 0, &floats(&[n as f32, 0.0, 0.0, 1.0]));
            };
            state(inner, 5);
            device.cmd_draw(inner, 3, 1, 4, 0);
            device.end_command_buffer(inner).unwrap();

            device.begin_command_buffer(c, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).unwrap();
            device.cmd_update_buffer(c, all, 0, &floats(&ALL));
            let b = vk::MemoryBarrier::default().src_access_mask(A::TRANSFER_WRITE).dst_access_mask(A::UNIFORM_READ);
            device.cmd_pipeline_barrier(c, P::TRANSFER, P::VERTEX_SHADER, vk::DependencyFlags::empty(), &[b], &[], &[]);
            let clear = [vk::ClearValue::default()];
            let area = vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: SCREEN, height: SCREEN } };
            let begin = vk::RenderPassBeginInfo::default().render_pass(pass).framebuffer(frame).render_area(area).clear_values(&clear);
            device.cmd_begin_render_pass(c, &begin, vk::SubpassContents::INLINE);
            state(c, 1);
            device.cmd_draw_indexed(c, 6, 1, 0, 0, 0);
            state(c, 2);
            device.cmd_draw_indexed(c, 6, 2, 0, 4, 0);
            device.cmd_bind_pipeline(c, vk::PipelineBindPoint::GRAPHICS, other);
            device.cmd_draw_indexed(c, 6, 1, 0, 0, 0);
            state(c, 3);
            device.cmd_draw_indexed_indirect(c, args, 0, 2, 20);
            device.cmd_end_render_pass(c);
            device.cmd_begin_render_pass(c, &begin_again(begin, &clear), vk::SubpassContents::SECONDARY_COMMAND_BUFFERS);
            device.cmd_execute_commands(c, &[inner]);
            device.cmd_end_render_pass(c);
            let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
            let region = vk::BufferImageCopy::default().buffer_offset(32 << 10).image_subresource(layers).image_extent(screen);
            device.cmd_copy_image_to_buffer(c, target, L::TRANSFER_SRC_OPTIMAL, staging, &[region]);
            let mut at = 0;
            if let Some((swap, _, _, chain, images, signals)) = &shown {
                at = swap.acquire_next_image(*chain, u64::MAX, signals[0], vk::Fence::null()).unwrap().0;
                let range = vk::ImageSubresourceRange { level_count: 1, ..whole };
                barrier(c, images[at as usize], L::UNDEFINED, L::TRANSFER_DST_OPTIMAL, range);
                barrier(c, images[at as usize], L::TRANSFER_DST_OPTIMAL, L::PRESENT_SRC_KHR, range);
            }
            device.end_command_buffer(c).unwrap();
            if let Some((swap, _, _, chain, _, signals)) = &shown {
                send(c, &[signals[0]], &[signals[1]]);
                let (wait, chains, at) = ([signals[1]], [*chain], [at]);
                swap.queue_present(queue, &vk::PresentInfoKHR::default().wait_semaphores(&wait).swapchains(&chains).image_indices(&at)).unwrap();
            } else {
                send(c, &[], &[]);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        device.device_wait_idle().unwrap();
        let picture = std::slice::from_raw_parts(staging_at.add(32 << 10), (SCREEN * SCREEN * 4) as usize).to_vec();
        if let Some((swap, surfaces, surface, chain, _, _)) = &shown {
            swap.destroy_swapchain(*chain, None);
            surfaces.destroy_surface(*surface, None);
        }
        // Objects the program forgets are the driver's business; the device and instance are not.
        device.destroy_device(None);
        instance.destroy_instance(None);
        Some(picture)
    }
}

/// The second pass draws into the same picture.
fn begin_again<'a>(b: vk::RenderPassBeginInfo<'a>, clear: &'a [vk::ClearValue]) -> vk::RenderPassBeginInfo<'a> {
    b.clear_values(clear)
}

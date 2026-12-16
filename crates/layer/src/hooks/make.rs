//! Making and destroying objects.

use ash::vk::{self, Handle};
use capture::{Attribute, VertexBinding, shader_hash};
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{chained, list};
use crate::device::{self, Device, Tables};
use crate::maps::held;
use crate::pass;
use crate::resources::{Buffer, Image, Pipeline, Shader, Targets, View, draws_vertices};
use crate::sets::{Layout, Set, Template, apply};

const OK: vk::Result = vk::Result::SUCCESS;
const LOST: vk::Result = vk::Result::ERROR_UNKNOWN;

/// Vertex shader code kept for the app, in all.
const MOST_CODE: usize = 48 << 20;

pub unsafe extern "system" fn destroy_device(handle: vk::Device, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.closing.store(true, Ordering::Release);
    d.bell.notify_all();
    let worker = held(&d.worker).take();
    if let Some(w) = worker {
        // Looks at `closing` ten times a second, and gives its objects back before it ends.
        let _ = w.join();
    }
    device::remove(handle);
    d.aside(Tables::clear);
    pass!(d, destroy_device, handle, alloc);
}

impl Tables {
    fn clear(&self) {
        self.buffers.clear();
        self.open_memory.clear();
        self.images.clear();
        self.views.clear();
        self.shaders.clear();
        self.pipelines.clear();
        self.render_passes.clear();
        self.set_layouts.clear();
        self.pipeline_layouts.clear();
        self.templates.clear();
        self.sets.clear();
        self.pools.clear();
        self.recordings.clear();
        held(&self.code).clear();
    }
}

// Memory and buffers.

pub unsafe extern "system" fn allocate_memory(handle: vk::Device, info: *const vk::MemoryAllocateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::DeviceMemory) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, allocate_memory, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so both are valid.
        let (ty, memory) = unsafe { ((*info).memory_type_index as usize, *out) };
        let open = d.memory.memory_types.get(ty).is_some_and(|t| t.property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE));
        if open {
            d.aside(|t| t.open_memory.put(memory.as_raw(), ()));
        }
    }
    r
}

pub unsafe extern "system" fn free_memory(handle: vk::Device, memory: vk::DeviceMemory, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.open_memory.take(memory.as_raw()));
    pass!(d, free_memory, handle, memory, alloc);
}

/// The buffer the program asks for, with the right to copy from it, and whether it has that.
fn readable_buffer<'a>(info: &vk::BufferCreateInfo<'a>) -> (vk::BufferCreateInfo<'a>, bool) {
    let mut own = *info;
    if info.flags.intersects(vk::BufferCreateFlags::PROTECTED | vk::BufferCreateFlags::SPARSE_BINDING) {
        return (own, false);
    }
    // SAFETY: the program's own chain. The newer, wider usage flags replace the ones in `info`.
    if let Some(wide) = unsafe { chained::<vk::BufferUsageFlags2CreateInfoKHR>(info.p_next, vk::StructureType::BUFFER_USAGE_FLAGS_2_CREATE_INFO_KHR) } {
        return (own, wide.usage.contains(vk::BufferUsageFlags2KHR::TRANSFER_SRC));
    }
    own.usage |= vk::BufferUsageFlags::TRANSFER_SRC;
    (own, true)
}

pub unsafe extern "system" fn create_buffer(handle: vk::Device, info: *const vk::BufferCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::Buffer) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    // SAFETY: a valid structure, as Vulkan asks for.
    let info = unsafe { &*info };
    let (own, readable) = readable_buffer(info);
    let r: vk::Result = pass!(d, create_buffer, handle, &own, alloc, out);
    if r == OK {
        let shaded = info.usage.intersects(vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::STORAGE_TEXEL_BUFFER);
        // SAFETY: the call went well.
        let buffer = unsafe { *out };
        d.aside(|t| t.buffers.put(buffer.as_raw(), Buffer::new(d.number(), info.size, readable, shaded)));
    }
    r
}

pub unsafe extern "system" fn buffer_requirements(handle: vk::Device, info: *const vk::DeviceBufferMemoryRequirements, out: *mut vk::MemoryRequirements2) {
    let Some(d) = device::of(handle) else { return };
    // SAFETY: valid structures, as Vulkan asks for. The answer must be for the buffer as this
    // layer will make it.
    let mut own = unsafe { *info };
    let (buffer, _) = readable_buffer(unsafe { &*own.p_create_info });
    own.p_create_info = &buffer;
    pass!(d, buffer_requirements, handle, &own, out);
}

pub unsafe extern "system" fn destroy_buffer(handle: vk::Device, buffer: vk::Buffer, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.buffers.take(buffer.as_raw()));
    pass!(d, destroy_buffer, handle, buffer, alloc);
}

fn bound(d: &Device, buffer: vk::Buffer, memory: vk::DeviceMemory) {
    d.aside(|t| {
        if t.open_memory.get(memory.as_raw()).is_some() {
            t.buffers.with(buffer.as_raw(), |b| b.open = true);
        }
    });
}

pub unsafe extern "system" fn bind_buffer_memory(handle: vk::Device, buffer: vk::Buffer, memory: vk::DeviceMemory, at: vk::DeviceSize) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    bound(d, buffer, memory);
    pass!(d, bind_buffer_memory, handle, buffer, memory, at)
}

pub unsafe extern "system" fn bind_buffer_memory2(handle: vk::Device, count: u32, infos: *const vk::BindBufferMemoryInfo) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    // SAFETY: the program's array is as long as it says.
    for i in unsafe { list(infos, count) } {
        bound(d, i.buffer, i.memory);
    }
    pass!(d, bind_buffer_memory2, handle, count, infos)
}

// Textures.

/// As [`readable_buffer`], for textures a shader samples. Pictures the program draws into are
/// left alone: the card may keep those in a form that the right to copy would change.
fn readable_image<'a>(d: &Device, info: &vk::ImageCreateInfo<'a>) -> (vk::ImageCreateInfo<'a>, bool) {
    use vk::{ImageCreateFlags as F, ImageUsageFlags as U};
    let mut own = *info;
    let drawn = U::COLOR_ATTACHMENT | U::DEPTH_STENCIL_ATTACHMENT | U::INPUT_ATTACHMENT | U::TRANSIENT_ATTACHMENT | U::STORAGE;
    let readable = info.usage.contains(U::SAMPLED)
        && !info.usage.intersects(drawn)
        && !info.flags.intersects(F::PROTECTED | F::SPARSE_BINDING)
        && info.image_type == vk::ImageType::TYPE_2D
        && info.samples == vk::SampleCountFlags::TYPE_1
        && info.tiling == vk::ImageTiling::OPTIMAL
        && d.can_copy(info.format);
    if readable {
        own.usage |= U::TRANSFER_SRC;
    }
    (own, readable)
}

pub unsafe extern "system" fn create_image(handle: vk::Device, info: *const vk::ImageCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::Image) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    // SAFETY: a valid structure, as Vulkan asks for.
    let info = unsafe { &*info };
    let (own, readable) = d.aside(|_| readable_image(d, info)).unwrap_or((*info, false));
    let r: vk::Result = pass!(d, create_image, handle, &own, alloc, out);
    if r == OK {
        // SAFETY: the call went well.
        let image = unsafe { *out };
        let size = [info.extent.width, info.extent.height];
        d.aside(|t| t.images.put(image.as_raw(), Image { size, mips: info.mip_levels, layers: info.array_layers, readable }));
    }
    r
}

pub unsafe extern "system" fn image_requirements(handle: vk::Device, info: *const vk::DeviceImageMemoryRequirements, out: *mut vk::MemoryRequirements2) {
    let Some(d) = device::of(handle) else { return };
    // SAFETY: valid structures, as Vulkan asks for.
    let mut own = unsafe { *info };
    let theirs = unsafe { &*own.p_create_info };
    let (image, _) = d.aside(|_| readable_image(d, theirs)).unwrap_or((*theirs, false));
    own.p_create_info = &image;
    pass!(d, image_requirements, handle, &own, out);
}

pub unsafe extern "system" fn destroy_image(handle: vk::Device, image: vk::Image, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.images.take(image.as_raw()));
    pass!(d, destroy_image, handle, image, alloc);
}

pub unsafe extern "system" fn create_image_view(handle: vk::Device, info: *const vk::ImageViewCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::ImageView) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_image_view, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so both are valid.
        let (i, view) = unsafe { (&*info, *out) };
        let range = i.subresource_range;
        d.aside(|t| {
            let all = t.images.with(i.image.as_raw(), |i| i.mips).unwrap_or(1);
            let mips = if range.level_count == vk::REMAINING_MIP_LEVELS { all.saturating_sub(range.base_mip_level) } else { range.level_count };
            let v = View {
                id: d.number(),
                image: i.image,
                format: i.format,
                aspect: range.aspect_mask,
                first_mip: range.base_mip_level,
                mips: mips.max(1),
                layer: range.base_array_layer,
            };
            t.views.put(view.as_raw(), v);
        });
    }
    r
}

pub unsafe extern "system" fn destroy_image_view(handle: vk::Device, view: vk::ImageView, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.views.take(view.as_raw()));
    pass!(d, destroy_image_view, handle, view, alloc);
}

// Shaders and pipelines.

/// # Safety
/// `info` is valid as Vulkan asks for.
unsafe fn shader(d: &Device, t: &Tables, info: &vk::ShaderModuleCreateInfo) -> Shader {
    // SAFETY: `code_size` is in bytes and a multiple of 4.
    let code = unsafe { list(info.p_code, (info.code_size / 4) as u32) };
    let hash = shader_hash(code);
    if draws_vertices(code) {
        let mut kept = held(&t.code);
        if !kept.contains_key(&hash) && d.kept_code.fetch_add(info.code_size, Ordering::Relaxed) + info.code_size <= MOST_CODE {
            kept.insert(hash, code.into());
        }
    }
    Shader { hash }
}

pub unsafe extern "system" fn create_shader_module(handle: vk::Device, info: *const vk::ShaderModuleCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::ShaderModule) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_shader_module, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so both are valid.
        d.aside(|t| unsafe { t.shaders.put((*out).as_raw(), shader(d, t, &*info)) });
    }
    r
}

pub unsafe extern "system" fn destroy_shader_module(handle: vk::Device, module: vk::ShaderModule, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.shaders.take(module.as_raw()));
    pass!(d, destroy_shader_module, handle, module, alloc);
}

pub unsafe extern "system" fn create_graphics_pipelines(
    handle: vk::Device,
    cache: vk::PipelineCache,
    count: u32,
    infos: *const vk::GraphicsPipelineCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::Pipeline,
) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_graphics_pipelines, handle, cache, count, infos, alloc, out);
    d.aside(|t| {
        // SAFETY: arrays of `count`; a pipeline that could not be made is null.
        unsafe {
            for (i, p) in list(infos, count).iter().zip(list(out.cast_const(), count)) {
                if *p != vk::Pipeline::null() {
                    t.pipelines.put(p.as_raw(), Arc::new(described(d, t, i)));
                }
            }
        }
    });
    r
}

/// # Safety
/// `i` is valid as Vulkan asks for.
unsafe fn described(d: &Device, t: &Tables, i: &vk::GraphicsPipelineCreateInfo) -> Pipeline {
    use vk::StructureType as S;
    let mut p = Pipeline::default();
    // SAFETY: the program's own structures; pointers may be null where the pipeline does not need
    // them, or where another pipeline made earlier has that part.
    unsafe {
        if let Some(parts) = chained::<vk::PipelineLibraryCreateInfoKHR>(i.p_next, S::PIPELINE_LIBRARY_CREATE_INFO_KHR) {
            for l in list(parts.p_libraries, parts.library_count) {
                if let Some(l) = t.pipelines.get(l.as_raw()) {
                    p.join(&l);
                }
            }
        }
        for s in list(i.p_stages, i.stage_count) {
            let hash = if s.module == vk::ShaderModule::null() {
                chained::<vk::ShaderModuleCreateInfo>(s.p_next, S::SHADER_MODULE_CREATE_INFO).map(|c| shader(d, t, c).hash)
            } else {
                t.shaders.with(s.module.as_raw(), |s| s.hash)
            };
            if s.stage == vk::ShaderStageFlags::VERTEX {
                p.vertex = hash.unwrap_or(0);
                p.constants = s.p_specialization_info.as_ref().map(|c| constants(c)).unwrap_or_default();
            } else if s.stage == vk::ShaderStageFlags::FRAGMENT {
                p.fragment = hash.unwrap_or(0);
            }
        }
        if let Some(v) = i.p_vertex_input_state.as_ref() {
            p.bindings = list(v.p_vertex_binding_descriptions, v.vertex_binding_description_count)
                .iter()
                .map(|b| VertexBinding { slot: b.binding, stride: b.stride, per_instance: b.input_rate == vk::VertexInputRate::INSTANCE })
                .collect();
            p.attributes = list(v.p_vertex_attribute_descriptions, v.vertex_attribute_description_count)
                .iter()
                .map(|a| Attribute { location: a.location, slot: a.binding, format: a.format.as_raw() as u32, offset: a.offset })
                .collect();
        }
        if let Some(a) = i.p_input_assembly_state.as_ref() {
            p.topology = a.topology.as_raw() as u8;
        }
        if let Some(z) = i.p_depth_stencil_state.as_ref() {
            p.depth_test = z.depth_test_enable != 0;
            p.depth_write = z.depth_write_enable != 0;
        }
        if let Some(b) = i.p_color_blend_state.as_ref() {
            // The first target is the picture; the game's second one holds depth for what is clear.
            if let Some(a) = list(b.p_attachments, b.attachment_count).iter().find(|a| a.blend_enable != 0) {
                p.blends = true;
                p.factors = [a.src_color_blend_factor, a.dst_color_blend_factor].map(|f| f.as_raw() as u8);
            }
        }
    }
    p
}

/// # Safety
/// `s` is valid as Vulkan asks for.
unsafe fn constants(s: &vk::SpecializationInfo) -> Vec<(u32, u32)> {
    // SAFETY: as above.
    let (entries, data) = unsafe { (list(s.p_map_entries, s.map_entry_count), list(s.p_data.cast::<u8>(), s.data_size as u32)) };
    let value = |e: &vk::SpecializationMapEntry| {
        let bytes = data.get(e.offset as usize..)?.get(..e.size)?;
        let mut v = [0u8; 4];
        v.get_mut(..bytes.len())?.copy_from_slice(bytes);
        Some((e.constant_id, u32::from_le_bytes(v)))
    };
    entries.iter().filter_map(value).collect()
}

pub unsafe extern "system" fn destroy_pipeline(handle: vk::Device, pipeline: vk::Pipeline, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.pipelines.take(pipeline.as_raw()));
    pass!(d, destroy_pipeline, handle, pipeline, alloc);
}

pub unsafe extern "system" fn create_render_pass(handle: vk::Device, info: *const vk::RenderPassCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::RenderPass) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_render_pass, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so everything it points at is valid.
        d.aside(|t| unsafe {
            let i = &*info;
            let all = list(i.p_attachments, i.attachment_count);
            let format = |a: &vk::AttachmentReference| all.get(a.attachment as usize).map_or(0, |a| a.format.as_raw() as u32);
            let targets = list(i.p_subpasses, i.subpass_count)
                .iter()
                .map(|s| Targets {
                    colour: list(s.p_color_attachments, s.color_attachment_count).iter().map(format).collect(),
                    depth: s.p_depth_stencil_attachment.as_ref().map_or(0, format),
                })
                .collect();
            t.render_passes.put((*out).as_raw(), Arc::new(targets));
        });
    }
    r
}

pub unsafe extern "system" fn create_render_pass2(handle: vk::Device, info: *const vk::RenderPassCreateInfo2, alloc: *const vk::AllocationCallbacks, out: *mut vk::RenderPass) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_render_pass2, handle, info, alloc, out);
    if r == OK {
        // SAFETY: as in `create_render_pass`.
        d.aside(|t| unsafe {
            let i = &*info;
            let all = list(i.p_attachments, i.attachment_count);
            let format = |a: &vk::AttachmentReference2| all.get(a.attachment as usize).map_or(0, |a| a.format.as_raw() as u32);
            let targets = list(i.p_subpasses, i.subpass_count)
                .iter()
                .map(|s| Targets {
                    colour: list(s.p_color_attachments, s.color_attachment_count).iter().map(format).collect(),
                    depth: s.p_depth_stencil_attachment.as_ref().map_or(0, format),
                })
                .collect();
            t.render_passes.put((*out).as_raw(), Arc::new(targets));
        });
    }
    r
}

pub unsafe extern "system" fn destroy_render_pass(handle: vk::Device, pass: vk::RenderPass, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.render_passes.take(pass.as_raw()));
    pass!(d, destroy_render_pass, handle, pass, alloc);
}

// Descriptor sets.

pub unsafe extern "system" fn create_set_layout(handle: vk::Device, info: *const vk::DescriptorSetLayoutCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::DescriptorSetLayout) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_set_layout, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so everything it points at is valid.
        d.aside(|t| unsafe {
            let bindings = list((*info).p_bindings, (*info).binding_count).iter().map(|b| (b.binding, b.descriptor_type, b.descriptor_count));
            t.set_layouts.put((*out).as_raw(), Arc::new(Layout::new(bindings)));
        });
    }
    r
}

pub unsafe extern "system" fn destroy_set_layout(handle: vk::Device, layout: vk::DescriptorSetLayout, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.set_layouts.take(layout.as_raw()));
    pass!(d, destroy_set_layout, handle, layout, alloc);
}

pub unsafe extern "system" fn create_pipeline_layout(handle: vk::Device, info: *const vk::PipelineLayoutCreateInfo, alloc: *const vk::AllocationCallbacks, out: *mut vk::PipelineLayout) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_pipeline_layout, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so everything it points at is valid.
        d.aside(|t| unsafe {
            let sets = list((*info).p_set_layouts, (*info).set_layout_count).iter().map(|l| t.set_layouts.get(l.as_raw())).collect();
            t.pipeline_layouts.put((*out).as_raw(), Arc::new(sets));
        });
    }
    r
}

pub unsafe extern "system" fn destroy_pipeline_layout(handle: vk::Device, layout: vk::PipelineLayout, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.pipeline_layouts.take(layout.as_raw()));
    pass!(d, destroy_pipeline_layout, handle, layout, alloc);
}

pub unsafe extern "system" fn create_update_template(
    handle: vk::Device,
    info: *const vk::DescriptorUpdateTemplateCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::DescriptorUpdateTemplate,
) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, create_update_template, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so everything it points at is valid.
        d.aside(|t| unsafe {
            let entries = list((*info).p_descriptor_update_entries, (*info).descriptor_update_entry_count);
            t.templates.put((*out).as_raw(), Arc::new(Template(entries.to_vec())));
        });
    }
    r
}

pub unsafe extern "system" fn destroy_update_template(handle: vk::Device, template: vk::DescriptorUpdateTemplate, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| t.templates.take(template.as_raw()));
    pass!(d, destroy_update_template, handle, template, alloc);
}

pub unsafe extern "system" fn allocate_sets(handle: vk::Device, info: *const vk::DescriptorSetAllocateInfo, out: *mut vk::DescriptorSet) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    let r: vk::Result = pass!(d, allocate_sets, handle, info, out);
    if r == OK {
        // SAFETY: the call went well, so both arrays have this many elements.
        d.aside(|t| unsafe {
            let i = &*info;
            let sets = list(out.cast_const(), i.descriptor_set_count);
            for (set, layout) in sets.iter().zip(list(i.p_set_layouts, i.descriptor_set_count)) {
                if let Some(l) = t.set_layouts.get(layout.as_raw()) {
                    t.sets.put(set.as_raw(), Set::new(l));
                }
            }
            t.pools.part(i.descriptor_pool.as_raw()).entry(i.descriptor_pool.as_raw()).or_default().extend_from_slice(sets);
        });
    }
    r
}

pub unsafe extern "system" fn free_sets(handle: vk::Device, pool: vk::DescriptorPool, count: u32, sets: *const vk::DescriptorSet) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    d.aside(|t| {
        // SAFETY: the program's array is as long as it says.
        let sets = unsafe { list(sets, count) };
        sets.iter().for_each(|s| drop(t.sets.take(s.as_raw())));
        t.pools.with(pool.as_raw(), |all| all.retain(|s| !sets.contains(s)));
    });
    pass!(d, free_sets, handle, pool, count, sets)
}

fn pool_emptied(d: &Device, pool: vk::DescriptorPool) {
    d.aside(|t| {
        let sets = t.pools.take(pool.as_raw()).unwrap_or_default();
        sets.iter().for_each(|s| drop(t.sets.take(s.as_raw())));
    });
}

pub unsafe extern "system" fn reset_set_pool(handle: vk::Device, pool: vk::DescriptorPool, flags: vk::DescriptorPoolResetFlags) -> vk::Result {
    let Some(d) = device::of(handle) else { return LOST };
    pool_emptied(d, pool);
    pass!(d, reset_set_pool, handle, pool, flags)
}

pub unsafe extern "system" fn destroy_set_pool(handle: vk::Device, pool: vk::DescriptorPool, alloc: *const vk::AllocationCallbacks) {
    let Some(d) = device::of(handle) else { return };
    pool_emptied(d, pool);
    pass!(d, destroy_set_pool, handle, pool, alloc);
}

pub unsafe extern "system" fn update_sets(
    handle: vk::Device,
    write_count: u32,
    writes: *const vk::WriteDescriptorSet,
    copy_count: u32,
    copies: *const vk::CopyDescriptorSet,
) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| {
        // SAFETY: the program's arrays are as long as it says.
        unsafe {
            for w in list(writes, write_count) {
                t.sets.with(w.dst_set.as_raw(), |s| apply(s, w));
            }
            for c in list(copies, copy_count) {
                let from = t.sets.with(c.src_set.as_raw(), |s| s.read(c.src_binding, c.src_array_element, c.descriptor_count)).unwrap_or_default();
                let slot = |i: u32| from.get(i as usize).copied().unwrap_or_default();
                t.sets.with(c.dst_set.as_raw(), |s| s.write(c.dst_binding, c.dst_array_element, from.len() as u32, slot));
            }
        }
    });
    pass!(d, update_sets, handle, write_count, writes, copy_count, copies);
}

pub unsafe extern "system" fn update_set_with_template(handle: vk::Device, set: vk::DescriptorSet, template: vk::DescriptorUpdateTemplate, data: *const c_void) {
    let Some(d) = device::of(handle) else { return };
    d.aside(|t| {
        if let Some(e) = t.templates.get(template.as_raw()) {
            // SAFETY: the data is what the template describes.
            t.sets.with(set.as_raw(), |s| unsafe { e.apply(s, data.cast()) });
        }
    });
    pass!(d, update_set_with_template, handle, set, template, data);
}

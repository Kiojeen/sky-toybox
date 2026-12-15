//! Commands. While no frame is waited for they cost one look at a flag.

use ash::vk::{self, Handle};
use capture::Pass;
use std::ffi::c_void;
use std::sync::Arc;

use super::{chained, list};
use crate::device::{self, Tables};
use crate::maps::held;
use crate::pass;
use crate::record::{BoundSet, Count, IndexBuffer, Recording, VertexBuffer};
use crate::sets::{Set, apply};

const GRAPHICS: vk::PipelineBindPoint = vk::PipelineBindPoint::GRAPHICS;

pub unsafe extern "system" fn begin_commands(commands: vk::CommandBuffer, info: *const vk::CommandBufferBeginInfo) -> vk::Result {
    let Some(d) = device::of(commands) else { return vk::Result::ERROR_UNKNOWN };
    if d.watching() {
        d.aside(|t| {
            let filter = held(&d.filter).clone();
            t.recordings.put(commands.as_raw(), Recording::new(filter));
        });
    }
    pass!(d, begin_commands, commands, info)
}

macro_rules! watched {
    ($($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),*) |$r:ident, $tables:ident| $body:expr;)*) => {$(
        $(#[$m])*
        pub unsafe extern "system" fn $name(commands: vk::CommandBuffer, $($a: $t),*) {
            let Some(d) = device::of(commands) else { return };
            d.record(commands, |$r: &mut Recording, $tables: &Tables| $body);
            pass!(d, $name, commands, $($a),*)
        }
    )*};
}

watched! {
    fn bind_pipeline(point: vk::PipelineBindPoint, pipeline: vk::Pipeline) |r, t| {
        if point == GRAPHICS {
            r.pipeline(pipeline, t.pipelines.with(pipeline.as_raw(), |p| p.vertex).unwrap_or(0));
        }
    };

    fn bind_sets(point: vk::PipelineBindPoint, layout: vk::PipelineLayout, first: u32, count: u32, sets: *const vk::DescriptorSet,
        offset_count: u32, offsets: *const u32) |r, t| {
        if point == GRAPHICS {
            // SAFETY: the program's arrays are as long as it says.
            unsafe { sets_bound(r, t, first, list(sets, count), list(offsets, offset_count)) };
        }
        let _ = layout;
    };
    fn bind_sets2(info: *const vk::BindDescriptorSetsInfoKHR) |r, t| {
        // SAFETY: a valid structure, as Vulkan asks for.
        let i = unsafe { &*info };
        if i.stage_flags.intersects(vk::ShaderStageFlags::ALL_GRAPHICS) {
            // SAFETY: as above.
            unsafe { sets_bound(r, t, i.first_set, list(i.p_descriptor_sets, i.descriptor_set_count), list(i.p_dynamic_offsets, i.dynamic_offset_count)) };
        }
    };
    fn push_set(point: vk::PipelineBindPoint, layout: vk::PipelineLayout, at: u32, count: u32, writes: *const vk::WriteDescriptorSet) |r, t| {
        if point == GRAPHICS {
            // SAFETY: the program's array is as long as it says.
            set_pushed(r, t, layout, at, |s| unsafe { list(writes, count).iter().for_each(|w| apply(s, w)) });
        }
    };
    fn push_set2(info: *const vk::PushDescriptorSetInfoKHR) |r, t| {
        // SAFETY: a valid structure, as Vulkan asks for.
        let i = unsafe { &*info };
        if i.stage_flags.intersects(vk::ShaderStageFlags::ALL_GRAPHICS) {
            // SAFETY: as above.
            set_pushed(r, t, i.layout, i.set, |s| unsafe { list(i.p_descriptor_writes, i.descriptor_write_count).iter().for_each(|w| apply(s, w)) });
        }
    };
    fn push_set_with_template(template: vk::DescriptorUpdateTemplate, layout: vk::PipelineLayout, at: u32, data: *const c_void) |r, t| {
        if let Some(e) = t.templates.get(template.as_raw()) {
            // SAFETY: the data is what the template describes.
            set_pushed(r, t, layout, at, |s| unsafe { e.apply(s, data.cast()) });
        }
    };

    fn push_constants(layout: vk::PipelineLayout, stages: vk::ShaderStageFlags, offset: u32, size: u32, values: *const c_void) |r, _t| {
        if stages.intersects(vk::ShaderStageFlags::ALL_GRAPHICS) {
            // SAFETY: `size` bytes, as Vulkan asks for.
            r.push(offset, unsafe { list(values.cast::<u8>(), size) });
        }
        let _ = layout;
    };
    fn push_constants2(info: *const vk::PushConstantsInfoKHR) |r, _t| {
        // SAFETY: a valid structure, as Vulkan asks for.
        let i = unsafe { &*info };
        if i.stage_flags.intersects(vk::ShaderStageFlags::ALL_GRAPHICS) {
            // SAFETY: as above.
            r.push(i.offset, unsafe { list(i.p_values.cast::<u8>(), i.size) });
        }
    };

    fn bind_vertices(first: u32, count: u32, buffers: *const vk::Buffer, offsets: *const vk::DeviceSize) |r, _t| {
        // SAFETY: both arrays have `count` elements.
        let (b, o) = unsafe { (list(buffers, count), list(offsets, count)) };
        r.vertices(first, b.iter().zip(o).map(|(b, o)| VertexBuffer { buffer: *b, offset: *o, size: vk::WHOLE_SIZE, stride: None }));
    };
    fn bind_vertices2(first: u32, count: u32, buffers: *const vk::Buffer, offsets: *const vk::DeviceSize,
        sizes: *const vk::DeviceSize, strides: *const vk::DeviceSize) |r, _t| {
        // SAFETY: the arrays have `count` elements; the last two may be missing.
        let (b, o, s, w) = unsafe { (list(buffers, count), list(offsets, count), list(sizes, count), list(strides, count)) };
        r.vertices(first, b.iter().zip(o).enumerate().map(|(i, (b, o))| VertexBuffer {
            buffer: *b,
            offset: *o,
            size: s.get(i).copied().unwrap_or(vk::WHOLE_SIZE),
            stride: w.get(i).map(|w| *w as u32),
        }));
    };
    fn bind_indices(buffer: vk::Buffer, offset: vk::DeviceSize, ty: vk::IndexType) |r, _t| {
        r.indices(IndexBuffer { buffer, offset, size: vk::WHOLE_SIZE, ty })
    };
    fn bind_indices2(buffer: vk::Buffer, offset: vk::DeviceSize, size: vk::DeviceSize, ty: vk::IndexType) |r, _t| {
        r.indices(IndexBuffer { buffer, offset, size, ty })
    };

    fn draw(count: u32, instances: u32, first: u32, first_instance: u32) |r, _t| {
        r.draw(false, Count::Direct { count, first, vertex_offset: 0, instances, first_instance })
    };
    fn draw_indexed(count: u32, instances: u32, first: u32, vertex_offset: i32, first_instance: u32) |r, _t| {
        r.draw(true, Count::Direct { count, first, vertex_offset, instances, first_instance })
    };
    fn draw_indirect(buffer: vk::Buffer, offset: vk::DeviceSize, draws: u32, stride: u32) |r, _t| {
        r.draw(false, Count::Indirect { buffer, offset, draws, stride })
    };
    fn draw_indexed_indirect(buffer: vk::Buffer, offset: vk::DeviceSize, draws: u32, stride: u32) |r, _t| {
        r.draw(true, Count::Indirect { buffer, offset, draws, stride })
    };
    fn draw_indirect_count(buffer: vk::Buffer, offset: vk::DeviceSize, counts: vk::Buffer, at: vk::DeviceSize, most: u32, stride: u32) |r, _t| {
        r.draw_uncounted()
    };
    fn draw_indexed_indirect_count(buffer: vk::Buffer, offset: vk::DeviceSize, counts: vk::Buffer, at: vk::DeviceSize, most: u32, stride: u32) |r, _t| {
        r.draw_uncounted()
    };

    fn begin_render_pass(info: *const vk::RenderPassBeginInfo, contents: vk::SubpassContents) |r, t| {
        // SAFETY: a valid structure, as Vulkan asks for.
        unsafe { pass_begun(r, t, info) }
    };
    fn begin_render_pass2(info: *const vk::RenderPassBeginInfo, how: *const vk::SubpassBeginInfo) |r, t| {
        // SAFETY: as above.
        unsafe { pass_begun(r, t, info) }
    };
    fn next_subpass(contents: vk::SubpassContents) |r, _t| r.next_subpass();
    fn next_subpass2(begin: *const vk::SubpassBeginInfo, end: *const vk::SubpassEndInfo) |r, _t| r.next_subpass();
    fn begin_rendering(info: *const vk::RenderingInfo) |r, t| {
        // SAFETY: a valid structure, as Vulkan asks for.
        let (i, (colour, depth)) = unsafe { (&*info, rendering_formats(t, &*info)) };
        let e = i.render_area.extent;
        r.pass(Pass { size: [e.width, e.height], colour, depth });
    };
    fn execute_commands(count: u32, others: *const vk::CommandBuffer) |r, _t| {
        // SAFETY: the program's array is as long as it says.
        r.run(unsafe { list(others, count) })
    };
}

/// Formats of the views a dynamic pass draws into; 0 where the view is not known.
unsafe fn rendering_formats(t: &Tables, i: &vk::RenderingInfo) -> (Vec<u32>, u32) {
    let format = |a: &vk::RenderingAttachmentInfo| t.views.with(a.image_view.as_raw(), |v| v.format.as_raw() as u32).unwrap_or(0);
    // SAFETY: the arrays are as long as the structure says.
    unsafe { (list(i.p_color_attachments, i.color_attachment_count).iter().map(format).collect(), i.p_depth_attachment.as_ref().map_or(0, format)) }
}

unsafe fn pass_begun(r: &mut Recording, t: &Tables, info: *const vk::RenderPassBeginInfo) {
    // SAFETY: a valid structure, as Vulkan asks for.
    let i = unsafe { &*info };
    let e = i.render_area.extent;
    let targets = t.render_passes.get(i.render_pass.as_raw()).unwrap_or_default();
    r.passes(targets.iter().map(|s| Pass { size: [e.width, e.height], colour: s.colour.clone(), depth: s.depth }).collect());
}

/// Each set takes as many of the offsets as it has dynamic buffers.
fn sets_bound(r: &mut Recording, t: &Tables, first: u32, sets: &[vk::DescriptorSet], mut offsets: &[u32]) {
    for (i, set) in sets.iter().enumerate() {
        let n = t.sets.with(set.as_raw(), |s| s.dynamic_count()).unwrap_or(0).min(offsets.len());
        let (own, rest) = offsets.split_at(n);
        offsets = rest;
        r.set(first + i as u32, BoundSet::Set { set: *set, offsets: own.to_vec() });
    }
}

fn set_pushed(r: &mut Recording, t: &Tables, layout: vk::PipelineLayout, at: u32, write: impl FnOnce(&mut Set)) {
    let Some(Some(layout)) = t.pipeline_layouts.get(layout.as_raw()).and_then(|l| l.get(at as usize).cloned()) else { return };
    // Descriptors pushed before stay, as long as the layout is the same.
    let mut set = r.pushed(at).filter(|s| s.has_layout(&layout)).unwrap_or_else(|| Set::new(layout));
    write(&mut set);
    r.set(at, BoundSet::Pushed(Arc::new(set)));
}

fn written(d: &device::Device, buffer: vk::Buffer, parts: impl Iterator<Item = (u64, u64)>) {
    let serial = d.number();
    d.aside(|t| t.buffers.with(buffer.as_raw(), |b| parts.for_each(|(at, n)| b.written(at, n, serial))));
}

pub unsafe extern "system" fn copy_buffer(commands: vk::CommandBuffer, from: vk::Buffer, to: vk::Buffer, count: u32, regions: *const vk::BufferCopy) {
    let Some(d) = device::of(commands) else { return };
    // SAFETY: the program's array is as long as it says.
    written(d, to, unsafe { list(regions, count) }.iter().map(|r| (r.dst_offset, r.size)));
    pass!(d, copy_buffer, commands, from, to, count, regions)
}

pub unsafe extern "system" fn copy_buffer2(commands: vk::CommandBuffer, info: *const vk::CopyBufferInfo2) {
    let Some(d) = device::of(commands) else { return };
    // SAFETY: a valid structure, as Vulkan asks for.
    unsafe { written(d, (*info).dst_buffer, list((*info).p_regions, (*info).region_count).iter().map(|r| (r.dst_offset, r.size))) };
    pass!(d, copy_buffer2, commands, info)
}

pub unsafe extern "system" fn update_buffer(commands: vk::CommandBuffer, to: vk::Buffer, at: vk::DeviceSize, size: vk::DeviceSize, data: *const c_void) {
    let Some(d) = device::of(commands) else { return };
    written(d, to, std::iter::once((at, size)));
    pass!(d, update_buffer, commands, to, at, size, data)
}

pub unsafe extern "system" fn fill_buffer(commands: vk::CommandBuffer, to: vk::Buffer, at: vk::DeviceSize, size: vk::DeviceSize, data: u32) {
    let Some(d) = device::of(commands) else { return };
    written(d, to, std::iter::once((at, size)));
    pass!(d, fill_buffer, commands, to, at, size, data)
}

/// Whether a batch carries something a command buffer of ours must not be added to.
///
/// # Safety
/// `p` starts a valid chain.
pub unsafe fn must_stay_alone(p: *const c_void) -> bool {
    unsafe {
        chained::<vk::DeviceGroupSubmitInfo>(p, vk::StructureType::DEVICE_GROUP_SUBMIT_INFO).is_some()
            || chained::<vk::ProtectedSubmitInfo>(p, vk::StructureType::PROTECTED_SUBMIT_INFO).is_some()
    }
}

//! The functions of the next layer or the driver, and which of them this layer stands before.

use crate::hooks::{commands as c, make as m, queue as q};
use ash::vk;
use std::ffi::CStr;

macro_rules! functions {
    (hooked { $($f:ident: $t:ident = $h:path, $($n:literal)|+;)* } plain { $($g:ident: $u:ident, $($k:literal)|+;)* }) => {
        /// `None` where the driver has no such function.
        pub struct Next { $(pub $f: Option<vk::$t>,)* $(pub $g: Option<vk::$u>,)* }

        impl Next {
            /// # Safety
            /// `get` gives functions of the device the table is for.
            pub unsafe fn load(get: impl Fn(&CStr) -> vk::PFN_vkVoidFunction) -> Self {
                let find = |names: &[&CStr]| names.iter().find_map(|n| get(n));
                // SAFETY: Vulkan gives each name a function of that type.
                unsafe {
                    Self {
                        $($f: find(&[$($n),+]).map(|p| std::mem::transmute::<unsafe extern "system" fn(), vk::$t>(p)),)*
                        $($g: find(&[$($k),+]).map(|p| std::mem::transmute::<unsafe extern "system" fn(), vk::$u>(p)),)*
                    }
                }
            }
        }

        /// This layer's function of that name.
        pub fn hook(name: &CStr) -> vk::PFN_vkVoidFunction {
            $(if [$($n),+].contains(&name) {
                // SAFETY: only the type's name is lost; the caller casts it back.
                return Some(unsafe { std::mem::transmute::<vk::$t, unsafe extern "system" fn()>($h) });
            })*
            None
        }
    };
}

functions! {
    hooked {
        destroy_device: PFN_vkDestroyDevice = m::destroy_device, c"vkDestroyDevice";
        get_device_queue: PFN_vkGetDeviceQueue = q::get_device_queue, c"vkGetDeviceQueue";
        get_device_queue2: PFN_vkGetDeviceQueue2 = q::get_device_queue2, c"vkGetDeviceQueue2";
        queue_submit: PFN_vkQueueSubmit = q::queue_submit, c"vkQueueSubmit";
        queue_submit2: PFN_vkQueueSubmit2 = q::queue_submit2, c"vkQueueSubmit2" | c"vkQueueSubmit2KHR";
        queue_present: PFN_vkQueuePresentKHR = q::queue_present, c"vkQueuePresentKHR";
        create_swapchain: PFN_vkCreateSwapchainKHR = q::create_swapchain, c"vkCreateSwapchainKHR";

        allocate_memory: PFN_vkAllocateMemory = m::allocate_memory, c"vkAllocateMemory";
        free_memory: PFN_vkFreeMemory = m::free_memory, c"vkFreeMemory";
        create_buffer: PFN_vkCreateBuffer = m::create_buffer, c"vkCreateBuffer";
        destroy_buffer: PFN_vkDestroyBuffer = m::destroy_buffer, c"vkDestroyBuffer";
        bind_buffer_memory: PFN_vkBindBufferMemory = m::bind_buffer_memory, c"vkBindBufferMemory";
        bind_buffer_memory2: PFN_vkBindBufferMemory2 = m::bind_buffer_memory2, c"vkBindBufferMemory2" | c"vkBindBufferMemory2KHR";
        buffer_requirements: PFN_vkGetDeviceBufferMemoryRequirements = m::buffer_requirements,
            c"vkGetDeviceBufferMemoryRequirements" | c"vkGetDeviceBufferMemoryRequirementsKHR";
        image_requirements: PFN_vkGetDeviceImageMemoryRequirements = m::image_requirements,
            c"vkGetDeviceImageMemoryRequirements" | c"vkGetDeviceImageMemoryRequirementsKHR";
        create_image: PFN_vkCreateImage = m::create_image, c"vkCreateImage";
        destroy_image: PFN_vkDestroyImage = m::destroy_image, c"vkDestroyImage";
        create_image_view: PFN_vkCreateImageView = m::create_image_view, c"vkCreateImageView";
        destroy_image_view: PFN_vkDestroyImageView = m::destroy_image_view, c"vkDestroyImageView";
        create_shader_module: PFN_vkCreateShaderModule = m::create_shader_module, c"vkCreateShaderModule";
        destroy_shader_module: PFN_vkDestroyShaderModule = m::destroy_shader_module, c"vkDestroyShaderModule";
        create_graphics_pipelines: PFN_vkCreateGraphicsPipelines = m::create_graphics_pipelines, c"vkCreateGraphicsPipelines";
        destroy_pipeline: PFN_vkDestroyPipeline = m::destroy_pipeline, c"vkDestroyPipeline";
        create_render_pass: PFN_vkCreateRenderPass = m::create_render_pass, c"vkCreateRenderPass";
        create_render_pass2: PFN_vkCreateRenderPass2 = m::create_render_pass2, c"vkCreateRenderPass2" | c"vkCreateRenderPass2KHR";
        destroy_render_pass: PFN_vkDestroyRenderPass = m::destroy_render_pass, c"vkDestroyRenderPass";

        create_set_layout: PFN_vkCreateDescriptorSetLayout = m::create_set_layout, c"vkCreateDescriptorSetLayout";
        destroy_set_layout: PFN_vkDestroyDescriptorSetLayout = m::destroy_set_layout, c"vkDestroyDescriptorSetLayout";
        create_pipeline_layout: PFN_vkCreatePipelineLayout = m::create_pipeline_layout, c"vkCreatePipelineLayout";
        destroy_pipeline_layout: PFN_vkDestroyPipelineLayout = m::destroy_pipeline_layout, c"vkDestroyPipelineLayout";
        create_update_template: PFN_vkCreateDescriptorUpdateTemplate = m::create_update_template,
            c"vkCreateDescriptorUpdateTemplate" | c"vkCreateDescriptorUpdateTemplateKHR";
        destroy_update_template: PFN_vkDestroyDescriptorUpdateTemplate = m::destroy_update_template,
            c"vkDestroyDescriptorUpdateTemplate" | c"vkDestroyDescriptorUpdateTemplateKHR";
        allocate_sets: PFN_vkAllocateDescriptorSets = m::allocate_sets, c"vkAllocateDescriptorSets";
        free_sets: PFN_vkFreeDescriptorSets = m::free_sets, c"vkFreeDescriptorSets";
        reset_set_pool: PFN_vkResetDescriptorPool = m::reset_set_pool, c"vkResetDescriptorPool";
        destroy_set_pool: PFN_vkDestroyDescriptorPool = m::destroy_set_pool, c"vkDestroyDescriptorPool";
        update_sets: PFN_vkUpdateDescriptorSets = m::update_sets, c"vkUpdateDescriptorSets";
        update_set_with_template: PFN_vkUpdateDescriptorSetWithTemplate = m::update_set_with_template,
            c"vkUpdateDescriptorSetWithTemplate" | c"vkUpdateDescriptorSetWithTemplateKHR";

        begin_commands: PFN_vkBeginCommandBuffer = c::begin_commands, c"vkBeginCommandBuffer";
        bind_pipeline: PFN_vkCmdBindPipeline = c::bind_pipeline, c"vkCmdBindPipeline";
        bind_sets: PFN_vkCmdBindDescriptorSets = c::bind_sets, c"vkCmdBindDescriptorSets";
        bind_sets2: PFN_vkCmdBindDescriptorSets2KHR = c::bind_sets2, c"vkCmdBindDescriptorSets2" | c"vkCmdBindDescriptorSets2KHR";
        push_set: PFN_vkCmdPushDescriptorSetKHR = c::push_set, c"vkCmdPushDescriptorSet" | c"vkCmdPushDescriptorSetKHR";
        push_set2: PFN_vkCmdPushDescriptorSet2KHR = c::push_set2, c"vkCmdPushDescriptorSet2" | c"vkCmdPushDescriptorSet2KHR";
        push_set_with_template: PFN_vkCmdPushDescriptorSetWithTemplateKHR = c::push_set_with_template,
            c"vkCmdPushDescriptorSetWithTemplate" | c"vkCmdPushDescriptorSetWithTemplateKHR";
        push_constants: PFN_vkCmdPushConstants = c::push_constants, c"vkCmdPushConstants";
        push_constants2: PFN_vkCmdPushConstants2KHR = c::push_constants2, c"vkCmdPushConstants2" | c"vkCmdPushConstants2KHR";
        bind_vertices: PFN_vkCmdBindVertexBuffers = c::bind_vertices, c"vkCmdBindVertexBuffers";
        bind_vertices2: PFN_vkCmdBindVertexBuffers2 = c::bind_vertices2, c"vkCmdBindVertexBuffers2" | c"vkCmdBindVertexBuffers2EXT";
        bind_indices: PFN_vkCmdBindIndexBuffer = c::bind_indices, c"vkCmdBindIndexBuffer";
        bind_indices2: PFN_vkCmdBindIndexBuffer2KHR = c::bind_indices2, c"vkCmdBindIndexBuffer2" | c"vkCmdBindIndexBuffer2KHR";
        draw: PFN_vkCmdDraw = c::draw, c"vkCmdDraw";
        draw_indexed: PFN_vkCmdDrawIndexed = c::draw_indexed, c"vkCmdDrawIndexed";
        draw_indirect: PFN_vkCmdDrawIndirect = c::draw_indirect, c"vkCmdDrawIndirect";
        draw_indexed_indirect: PFN_vkCmdDrawIndexedIndirect = c::draw_indexed_indirect, c"vkCmdDrawIndexedIndirect";
        draw_indirect_count: PFN_vkCmdDrawIndirectCount = c::draw_indirect_count,
            c"vkCmdDrawIndirectCount" | c"vkCmdDrawIndirectCountKHR" | c"vkCmdDrawIndirectCountAMD";
        draw_indexed_indirect_count: PFN_vkCmdDrawIndexedIndirectCount = c::draw_indexed_indirect_count,
            c"vkCmdDrawIndexedIndirectCount" | c"vkCmdDrawIndexedIndirectCountKHR" | c"vkCmdDrawIndexedIndirectCountAMD";
        begin_render_pass: PFN_vkCmdBeginRenderPass = c::begin_render_pass, c"vkCmdBeginRenderPass";
        begin_render_pass2: PFN_vkCmdBeginRenderPass2 = c::begin_render_pass2, c"vkCmdBeginRenderPass2" | c"vkCmdBeginRenderPass2KHR";
        next_subpass: PFN_vkCmdNextSubpass = c::next_subpass, c"vkCmdNextSubpass";
        next_subpass2: PFN_vkCmdNextSubpass2 = c::next_subpass2, c"vkCmdNextSubpass2" | c"vkCmdNextSubpass2KHR";
        begin_rendering: PFN_vkCmdBeginRendering = c::begin_rendering, c"vkCmdBeginRendering" | c"vkCmdBeginRenderingKHR";
        execute_commands: PFN_vkCmdExecuteCommands = c::execute_commands, c"vkCmdExecuteCommands";
        copy_buffer: PFN_vkCmdCopyBuffer = c::copy_buffer, c"vkCmdCopyBuffer";
        copy_buffer2: PFN_vkCmdCopyBuffer2 = c::copy_buffer2, c"vkCmdCopyBuffer2" | c"vkCmdCopyBuffer2KHR";
        update_buffer: PFN_vkCmdUpdateBuffer = c::update_buffer, c"vkCmdUpdateBuffer";
        fill_buffer: PFN_vkCmdFillBuffer = c::fill_buffer, c"vkCmdFillBuffer";
    }
    plain {
        get_device_proc_addr: PFN_vkGetDeviceProcAddr, c"vkGetDeviceProcAddr";
        map_memory: PFN_vkMapMemory, c"vkMapMemory";
        invalidate_mapped: PFN_vkInvalidateMappedMemoryRanges, c"vkInvalidateMappedMemoryRanges";
        buffer_memory_requirements: PFN_vkGetBufferMemoryRequirements, c"vkGetBufferMemoryRequirements";
        create_fence: PFN_vkCreateFence, c"vkCreateFence";
        destroy_fence: PFN_vkDestroyFence, c"vkDestroyFence";
        wait_for_fences: PFN_vkWaitForFences, c"vkWaitForFences";
        create_command_pool: PFN_vkCreateCommandPool, c"vkCreateCommandPool";
        destroy_command_pool: PFN_vkDestroyCommandPool, c"vkDestroyCommandPool";
        allocate_commands: PFN_vkAllocateCommandBuffers, c"vkAllocateCommandBuffers";
        end_commands: PFN_vkEndCommandBuffer, c"vkEndCommandBuffer";
        pipeline_barrier: PFN_vkCmdPipelineBarrier, c"vkCmdPipelineBarrier";
        copy_image_to_buffer: PFN_vkCmdCopyImageToBuffer, c"vkCmdCopyImageToBuffer";
    }
}

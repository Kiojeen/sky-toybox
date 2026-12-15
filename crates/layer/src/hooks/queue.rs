//! Queues: where frames are sent off and shown.

use ash::vk::{self, Handle};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use super::commands::must_stay_alone;
use super::list;
use crate::device::{self, Device};
use crate::frame::{self, FAILED, ON_ITS_WAY, Phase, SUBMITTED, Sent};
use crate::maps::held;
use crate::pass;
use crate::worker;

const OK: vk::Result = vk::Result::SUCCESS;

pub unsafe extern "system" fn get_device_queue(handle: vk::Device, family: u32, index: u32, out: *mut vk::Queue) {
    let Some(d) = device::of(handle) else { return };
    let () = pass!(d, get_device_queue, handle, family, index, out);
    // SAFETY: the driver has written it.
    let queue = unsafe { *out };
    d.aside(|_| held(&d.families).insert(queue.as_raw(), family));
}

pub unsafe extern "system" fn get_device_queue2(handle: vk::Device, info: *const vk::DeviceQueueInfo2, out: *mut vk::Queue) {
    let Some(d) = device::of(handle) else { return };
    let () = pass!(d, get_device_queue2, handle, info, out);
    // SAFETY: valid, and the driver has written the queue.
    let (queue, family) = unsafe { (*out, (*info).queue_family_index) };
    d.aside(|_| held(&d.families).insert(queue.as_raw(), family));
}

pub unsafe extern "system" fn create_swapchain(
    handle: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::SwapchainKHR,
) -> vk::Result {
    let Some(d) = device::of(handle) else { return vk::Result::ERROR_UNKNOWN };
    let r: vk::Result = pass!(d, create_swapchain, handle, info, alloc, out);
    if r == OK {
        // SAFETY: the call went well, so the structure is valid.
        let e = unsafe { (*info).image_extent };
        d.screen[0].store(e.width, Ordering::Relaxed);
        d.screen[1].store(e.height, Ordering::Relaxed);
        d.has_window.store(true, Ordering::Relaxed);
    }
    r
}

pub unsafe extern "system" fn queue_present(queue: vk::Queue, info: *const vk::PresentInfoKHR) -> vk::Result {
    let Some(d) = device::of(queue) else { return vk::Result::ERROR_UNKNOWN };
    d.aside(|_| {
        worker::start(d);
        d.frames.fetch_add(1, Ordering::Relaxed);
        frame::turn(d);
    });
    pass!(d, queue_present, queue, info)
}

/// The command buffer to add to each batch, and the copy's entry in the frame.
struct Extra {
    commands: Vec<Option<vk::CommandBuffer>>,
    fence: vk::Fence,
    state: Arc<AtomicU8>,
}

/// Looks at the batches of one call. `None` when there is nothing to add to them.
fn look(d: &'static Device, queue: vk::Queue, batches: &[Option<Vec<vk::CommandBuffer>>]) -> Option<Extra> {
    let start = Instant::now();
    let all: Vec<vk::CommandBuffer> = batches.iter().flatten().flatten().copied().collect();
    if all.is_empty() {
        return None;
    }
    let family = held(&d.families).get(&queue.as_raw()).copied()?;
    let mut phase = held(&d.phase);
    let window = d.has_window.load(Ordering::Relaxed);
    if !window && matches!(*phase, Phase::Armed { .. }) && frame::whole(d, &all) {
        *phase = match std::mem::replace(&mut *phase, Phase::Idle) {
            Phase::Armed { taking, .. } => Phase::Taking(taking),
            p => p,
        };
    }
    let Phase::Taking(taking) = &mut *phase else { return None };
    let commands: Vec<_> = batches.iter().map(|b| taking.batch(d, family, b.as_ref()?)).collect();
    let extra = commands.iter().any(Option::is_some).then(|| {
        let mut fence = vk::Fence::null();
        let made: vk::Result = pass!(d, create_fence, d.handle, &vk::FenceCreateInfo::default(), std::ptr::null(), &mut fence);
        (made == OK).then_some(fence)
    });
    let extra = extra.flatten().map(|fence| {
        let state = Arc::new(AtomicU8::new(ON_ITS_WAY));
        taking.sent.push(Sent { fence, state: state.clone() });
        Extra { commands, fence, state }
    });
    taking.cost += start.elapsed();
    extra
}

/// Sends the fence after the batches, so it waits for the copies and not for the program's fence.
fn follow(d: &Device, queue: vk::Queue, extra: &Extra, sent: vk::Result) {
    let fenced = sent == OK && {
        let r: vk::Result = pass!(d, queue_submit, queue, 0, std::ptr::null(), extra.fence);
        r == OK
    };
    extra.state.store(if fenced { SUBMITTED } else { FAILED }, Ordering::Release);
    d.bell.notify_all();
}

/// A program without a window shows nothing, so each batch ends a frame.
fn sent_off(d: &'static Device) {
    if !d.has_window.load(Ordering::Relaxed) {
        worker::start(d);
        d.frames.fetch_add(1, Ordering::Relaxed);
        let taking = d.busy.load(Ordering::Acquire) && matches!(*held(&d.phase), Phase::Taking(_));
        if taking {
            frame::turn(d);
        }
    }
}

pub unsafe extern "system" fn queue_submit(queue: vk::Queue, count: u32, submits: *const vk::SubmitInfo, fence: vk::Fence) -> vk::Result {
    let Some(d) = device::of(queue) else { return vk::Result::ERROR_UNKNOWN };
    let mut extra = None;
    if d.busy.load(Ordering::Acquire) {
        // SAFETY: the program's arrays are as long as it says.
        let batches: Vec<_> = unsafe {
            let own = |s: &vk::SubmitInfo| (!must_stay_alone(s.p_next)).then(|| list(s.p_command_buffers, s.command_buffer_count).to_vec());
            list(submits, count).iter().map(own).collect()
        };
        extra = d.aside(|_| look(d, queue, &batches)).flatten();
    }
    let r = if let Some(e) = &extra {
        // SAFETY: as above.
        let mut own: Vec<vk::SubmitInfo> = unsafe { list(submits, count) }.to_vec();
        let mut lists: Vec<Vec<vk::CommandBuffer>> = Vec::with_capacity(own.len());
        for (s, c) in own.iter_mut().zip(&e.commands) {
            if let Some(c) = c {
                // SAFETY: as above.
                let mut l = unsafe { list(s.p_command_buffers, s.command_buffer_count) }.to_vec();
                l.push(*c);
                s.command_buffer_count = l.len() as u32;
                s.p_command_buffers = l.as_ptr();
                lists.push(l);
            }
        }
        let r = pass!(d, queue_submit, queue, count, own.as_ptr(), fence);
        follow(d, queue, e, r);
        r
    } else {
        pass!(d, queue_submit, queue, count, submits, fence)
    };
    d.aside(|_| sent_off(d));
    r
}

pub unsafe extern "system" fn queue_submit2(queue: vk::Queue, count: u32, submits: *const vk::SubmitInfo2, fence: vk::Fence) -> vk::Result {
    let Some(d) = device::of(queue) else { return vk::Result::ERROR_UNKNOWN };
    let mut extra = None;
    if d.busy.load(Ordering::Acquire) {
        // SAFETY: the program's arrays are as long as it says.
        let batches: Vec<_> = unsafe {
            let own = |s: &vk::SubmitInfo2| {
                let alone = must_stay_alone(s.p_next) || s.flags.contains(vk::SubmitFlags::PROTECTED);
                (!alone).then(|| list(s.p_command_buffer_infos, s.command_buffer_info_count).iter().map(|c| c.command_buffer).collect())
            };
            list(submits, count).iter().map(own).collect()
        };
        extra = d.aside(|_| look(d, queue, &batches)).flatten();
    }
    let r = if let Some(e) = &extra {
        // SAFETY: as above.
        let mut own: Vec<vk::SubmitInfo2> = unsafe { list(submits, count) }.to_vec();
        let mut lists: Vec<Vec<vk::CommandBufferSubmitInfo>> = Vec::with_capacity(own.len());
        for (s, c) in own.iter_mut().zip(&e.commands) {
            if let Some(c) = c {
                // SAFETY: as above.
                let mut l = unsafe { list(s.p_command_buffer_infos, s.command_buffer_info_count) }.to_vec();
                l.push(vk::CommandBufferSubmitInfo::default().command_buffer(*c));
                s.command_buffer_info_count = l.len() as u32;
                s.p_command_buffer_infos = l.as_ptr();
                lists.push(l);
            }
        }
        let r = pass!(d, queue_submit2, queue, count, own.as_ptr(), fence);
        follow(d, queue, e, r);
        r
    } else {
        pass!(d, queue_submit2, queue, count, submits, fence)
    };
    d.aside(|_| sent_off(d));
    r
}

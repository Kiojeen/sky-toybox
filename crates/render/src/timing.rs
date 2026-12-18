//! GPU time of each render pass, for the measuring tests. Only tests compile it, so the app
//! carries neither the queries nor the checks.
//!
//! A test calls [`start`], draws, and reads the passes with [`read`]. Passes that name
//! themselves with [`writes`] get a start and an end timestamp; the frame's encoder must
//! call [`resolve`] before it is finished.

use std::cell::RefCell;

/// Passes one measured frame may hold; more are drawn untimed.
const PASSES: u32 = 96;

struct Timer {
    // Lives as long as the test thread does.
    set: &'static wgpu::QuerySet,
    labels: Vec<String>,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    /// Nanoseconds per timestamp tick.
    period: f32,
}

thread_local! {
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// Starts timing the passes of the frames drawn from now on. `false` when the device cannot.
pub fn start(device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
    if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return false;
    }
    let bytes = u64::from(PASSES) * 2 * 8;
    let buffer = |label, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes, usage, mapped_at_creation: false });
    let set = Box::leak(Box::new(device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("pass times"),
        ty: wgpu::QueryType::Timestamp,
        count: PASSES * 2,
    })));
    let timer = Timer {
        set,
        labels: Vec::new(),
        resolved: buffer("pass times resolved", wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
        read: buffer("pass times read", wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
        period: queue.get_timestamp_period(),
    };
    TIMER.with(|t| *t.borrow_mut() = Some(timer));
    true
}

/// The timestamps for the next pass, if timing is on and there is room.
pub fn writes(label: &str) -> Option<wgpu::RenderPassTimestampWrites<'static>> {
    TIMER.with(|t| {
        let mut t = t.borrow_mut();
        let t = t.as_mut()?;
        let at = t.labels.len() as u32;
        if at >= PASSES {
            return None;
        }
        t.labels.push(label.to_string());
        Some(wgpu::RenderPassTimestampWrites {
            query_set: t.set,
            beginning_of_pass_write_index: Some(at * 2),
            end_of_pass_write_index: Some(at * 2 + 1),
        })
    })
}

/// Copies the timestamps out for [`read`].
pub fn resolve(encoder: &mut wgpu::CommandEncoder) {
    TIMER.with(|t| {
        if let Some(t) = t.borrow().as_ref().filter(|t| !t.labels.is_empty()) {
            let n = t.labels.len() as u32 * 2;
            encoder.resolve_query_set(t.set, 0..n, &t.resolved, 0);
            encoder.copy_buffer_to_buffer(&t.resolved, 0, &t.read, 0, u64::from(n) * 8);
        }
    });
}

/// Milliseconds of each pass of the frame submitted last, in order; forgets them for the next.
/// Call it after the frame was submitted.
pub fn read(device: &wgpu::Device) -> Vec<(String, f64)> {
    TIMER.with(|t| {
        let mut t = t.borrow_mut();
        let Some(t) = t.as_mut().filter(|t| !t.labels.is_empty()) else {
            return Vec::new();
        };
        let bytes = t.labels.len() as u64 * 16;
        let slice = t.read.slice(..bytes);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(view) = slice.get_mapped_range() else {
            return Vec::new();
        };
        let ticks: Vec<u64> = bytemuck::cast_slice(&view).to_vec();
        drop(view);
        t.read.unmap();
        let labels = std::mem::take(&mut t.labels);
        labels
            .into_iter()
            .zip(ticks.chunks(2))
            .map(|(label, pair)| (label, pair[1].saturating_sub(pair[0]) as f64 * f64::from(t.period) / 1e6))
            .collect()
    })
}

/// Counts the allocations of the measuring tests, so that a frame's can be reported.
pub struct Counting;

static ALLOCATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BYTES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        BYTES.fetch_add(layout.size() as u64, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: the same layout goes on to the system allocator.
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: `ptr` came from `alloc` above with this layout.
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}

/// Allocations and bytes asked for, by the whole process, since it started.
pub fn allocated() -> (u64, u64) {
    (ALLOCATIONS.load(std::sync::atomic::Ordering::Relaxed), BYTES.load(std::sync::atomic::Ordering::Relaxed))
}

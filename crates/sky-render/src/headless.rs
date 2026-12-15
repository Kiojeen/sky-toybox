//! A GPU without a window: tests, screenshots and command-line renders.

use std::sync::Arc;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

/// The optional GPU features the app turns on when the adapter has them.
pub fn wanted_features() -> wgpu::Features {
    wgpu::Features::TEXTURE_COMPRESSION_BC
}

/// What the app asks of a device: the wanted features the adapter has, and its own limits for
/// texture and buffer sizes.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let have = adapter.limits();
    wgpu::DeviceDescriptor {
        label: Some("sky-toybox"),
        required_features: adapter.features() & wanted_features(),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: have.max_texture_dimension_2d,
            max_buffer_size: have.max_buffer_size,
            ..wgpu::Limits::default()
        },
        ..Default::default()
    }
}

/// The process-wide headless GPU; `None` when the machine has no adapter. Shared, because some
/// drivers crash when many devices are created at once (as parallel tests would).
pub fn gpu() -> Option<egui_wgpu::RenderState> {
    static GPU: std::sync::OnceLock<Option<egui_wgpu::RenderState>> = std::sync::OnceLock::new();
    GPU.get_or_init(open).clone()
}

fn open() -> Option<egui_wgpu::RenderState> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let (device, queue) = block_on(adapter.request_device(&device_descriptor(&adapter))).ok()?;
    let target_format = wgpu::TextureFormat::Rgba8Unorm;
    let renderer = egui_wgpu::Renderer::new(&device, target_format, egui_wgpu::RendererOptions::default());
    Some(egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device,
        queue,
        target_format,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    })
}

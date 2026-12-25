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

/// The graphics APIs to try, for the window and for headless use. `WGPU_BACKEND` wins.
///
/// On Windows it is DirectX 12 alone whenever a graphics card answers to it, so Vulkan is never
/// loaded: some older Intel drivers crash inside their Vulkan part, before anything can be caught.
pub fn backends() -> wgpu::Backends {
    static CHOSEN: std::sync::OnceLock<wgpu::Backends> = std::sync::OnceLock::new();
    *CHOSEN.get_or_init(|| match wgpu::Backends::from_env() {
        Some(asked) => asked,
        None if cfg!(windows) && has_card(wgpu::Backends::DX12) => wgpu::Backends::DX12,
        // Both ask Android for the same window, and the second one to ask is refused.
        None if cfg!(target_os = "android") && has_card(wgpu::Backends::VULKAN) => wgpu::Backends::VULKAN,
        None if cfg!(target_os = "android") => wgpu::Backends::GL,
        None => wgpu::Backends::PRIMARY | wgpu::Backends::GL,
    })
}

/// Whether an API reaches real hardware. Windows also offers a software renderer through
/// DirectX 12, which must not be preferred over a card that only Vulkan or OpenGL reaches, and a
/// virtual phone a Vulkan driver that wgpu knows not to be sound and leaves out.
fn has_card(backend: wgpu::Backends) -> bool {
    let instance = instance(backend);
    let adapters = block_on(instance.enumerate_adapters(backend));
    adapters.iter().any(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
}

fn instance(backends: wgpu::Backends) -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle().with_env() })
}

/// The optional GPU features the app turns on when the adapter has them. The PC game's
/// textures are packed one way and those of its Android version another, and few devices read both;
/// `TOYBOX_PLAIN_GPU` goes without either, to try what that does.
pub fn wanted_features() -> wgpu::Features {
    let packed = if std::env::var_os("TOYBOX_PLAIN_GPU").is_some() { wgpu::Features::empty() } else { wgpu::Features::TEXTURE_COMPRESSION_BC | wgpu::Features::TEXTURE_COMPRESSION_ETC2 };
    // Tests time their passes.
    if cfg!(test) { packed | wgpu::Features::TIMESTAMP_QUERY } else { packed }
}

/// What the app asks of a device: the wanted features the adapter has, and its own limits for
/// texture and buffer sizes.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let have = adapter.limits();
    wgpu::DeviceDescriptor {
        label: Some("toybox"),
        required_features: adapter.features() & wanted_features(),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: have.max_texture_dimension_2d,
            max_buffer_size: have.max_buffer_size,
            // Some phones have a little less than the usual, in things the app does not use.
            ..wgpu::Limits::default().or_worse_values_from(&have)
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
    let instance = instance(backends());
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

//! wgpu rendering shared by every section, on one device.
//!
//! * [`stage`]: kids, props, backdrops, light and post styles.
//! * [`level`]: Sky levels drawn the way the game draws them.
//! * [`headless`]: the same device without a window.
//! * [`camera`], [`particles`]: the orbit camera and the kids' particle effects.

pub mod camera;
pub mod headless;
pub mod level;
mod emote_fx;
pub mod movement_fx;
pub mod particles;
pub mod stage;
#[cfg(test)]
pub(crate) mod timing;
#[cfg(test)]
#[global_allocator]
static COUNTING: timing::Counting = timing::Counting;

/// Timestamps for a render pass when a test measures them; nothing in the app.
#[cfg(test)]
pub(crate) fn pass_times(label: &str) -> Option<wgpu::RenderPassTimestampWrites<'static>> {
    timing::writes(label)
}

#[cfg(not(test))]
pub(crate) fn pass_times(_: &str) -> Option<wgpu::RenderPassTimestampWrites<'static>> {
    None
}

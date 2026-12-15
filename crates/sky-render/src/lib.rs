//! wgpu rendering shared by every section, on one device.
//!
//! * [`stage`]: kids, props, backdrops, light and post styles.
//! * [`level`]: Sky levels drawn the way the game draws them.
//! * [`headless`]: the same device without a window.
//! * [`camera`], [`particles`]: the orbit camera and the kids' particle effects.

pub mod camera;
pub mod headless;
pub mod level;
pub mod particles;
pub mod stage;

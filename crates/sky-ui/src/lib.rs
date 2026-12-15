//! The Studio UI kit shared by Sky Map Loader and Sky Kid Studio.
//!
//! * [`theme`]: the ten Studio palettes, live colour tokens, egui visuals,
//!   font/scale application ([`theme::apply_scaled`]).
//! * [`widgets`]: tab strip, section header, property rows, list rows,
//!   segmented control, toggles, floating cards, status messages.
//! * [`icon`]: vector icons and icon buttons.
//! * [`brand`]: window icon and title-row emblem from the app's PNG.
//! * [`dialog`]: native folder/file pickers.

pub mod brand;
pub mod dialog;
pub mod icon;
pub mod theme;
pub mod widgets;

pub use icon::Icon;
pub use theme::{Palette, UiThemeId, apply_scaled, palette};

//! The Sky Toybox look, shared by every section.
//!
//! * [`palette`](mod@palette): every theme's colours.
//! * [`theme`]: the theme in use, the type scale, spacing and heights, fonts.
//! * [`widgets`]: the rows, fields, lists and messages panels are made of.
//! * [`dock`]: docked and floating panels with sizes that never depend on content.
//! * [`icon`]: vector icons and icon buttons.
//! * [`form`]: whether the window is a phone's or a computer's.
//! * [`brand`]: window icon and emblem from the app's PNG.
//! * [`dialog`]: native folder and file pickers.

pub mod brand;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod dialog;
pub mod dock;
pub mod form;
pub mod icon;
pub mod palette;
pub mod theme;
pub mod widgets;

pub use form::Form;
pub use icon::Icon;
pub use theme::{Palette, Type, UiThemeId, apply_scaled, palette};

//! What every section shares.
//!
//! * [`project`]: the user's work, as plain data.
//! * [`session`]: the open project: file, undo history, autosave.
//! * [`library`]: the game's content, read in the background.
//! * [`cx`]: what a section gets to draw itself, and [`cx::Action`]s between sections.
//! * [`jobs`]: long work with progress and cancel.
//! * [`icons`], [`prefs`].

pub mod cx;
pub mod icons;
pub mod jobs;
pub mod library;
pub mod pixels;
pub mod prefs;
pub mod project;
pub mod session;

pub use cx::{Action, Cx, Section};
pub use jobs::{Job, Jobs};
pub use library::Library;
pub use prefs::Prefs;
pub use project::{Kid, Outfit, Play, Project, Scene};
pub use session::Session;

use sky_data::paths::AppDirs;

pub const APP_NAME: &str = "Sky Toybox";
pub const DIRS: AppDirs = AppDirs::new("sky-toybox", APP_NAME);

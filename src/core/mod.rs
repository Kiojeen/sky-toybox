//! What every section shares.
//!
//! * [`project`]: the user's work, as plain data.
//! * [`session`]: the open project: file, undo history, autosave.
//! * [`library`]: the game's content, read in the background.
//! * [`cx`]: what a section gets to draw itself, and [`cx::Action`]s between sections.
//! * [`jobs`]: long work with progress and cancel. [`soon`]: a value that is still being made.
//! * [`pick`]: file dialogs that do not stop the window.
//! * [`audio`]: the one sound output and the film's mix.
//! * [`crash`]: what went wrong when the app stopped on an error.
//! * [`device`]: what a phone's system says and is told.
//! * [`icons`], [`prefs`], [`pixels`].

pub mod audio;
pub mod crash;
pub mod cx;
pub mod device;
pub mod emote_sound;
pub mod icons;
pub mod jobs;
pub mod level_music;
pub mod library;
pub mod pick;
pub mod pixels;
pub mod prefs;
pub mod project;
pub mod recovery;
pub mod session;
pub mod soon;
pub mod thumbs;

pub use audio::{Audio, SoundPick};
pub use cx::{Action, Cx, Example, Section};
pub use jobs::{Job, Jobs};
pub use library::Library;
pub use pick::Pick;
pub use prefs::Prefs;
pub use project::{Kid, Letters, Outfit, Play, PrintPlan, Project, Scene};
pub use session::Session;
pub use soon::Soon;

use data::paths::AppDirs;

pub const APP_NAME: &str = "Sky Toybox";
/// The emblem, drawn in `assets/icon.svg`.
pub const EMBLEM: &[u8] = include_bytes!("../../assets/icon.png");
#[cfg(not(test))]
pub const DIRS: AppDirs = AppDirs::new("sky-toybox", APP_NAME);
/// Tests keep their preferences and projects away from the user's: a full path replaces the
/// base folder it is joined to.
#[cfg(test)]
pub const DIRS: AppDirs = AppDirs::new(concat!(env!("CARGO_MANIFEST_DIR"), "/target/test-home"), APP_NAME);

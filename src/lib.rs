//! Sky Toybox: one desktop app for everything made of Sky.
//!
//! The library holds the whole app; `main.rs` only picks which of three things to start, and
//! `crates/android` starts it on a phone.

mod agent;
mod app;
mod core;
#[cfg(test)]
mod dev;
mod sections;
mod shell;
mod stage;

pub use agent::serve;
pub use app::run;
#[cfg(target_os = "android")]
pub use app::run_android;
#[cfg(target_os = "ios")]
pub use app::run_ios;
pub use sections::music::remote::command as music_command;

//! Sky Toybox: one desktop app for everything made of Sky.
//!
//! The library holds the whole app; `main.rs` only picks which of three things to start.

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
pub use sections::music::remote::command as music_command;

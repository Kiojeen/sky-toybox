//! Playing a sheet in the game by sending the key presses that play it.
//!
//! The user's own character then plays the instrument, as it would for hands on a keyboard. The
//! parts, which `docs/autoplay.md` tells in order:
//!
//! * [`keymap`]: which computer key plays which key of the pad.
//! * [`schedule`]: the sheet as presses with times.
//! * [`detect`]: whether the instrument is on the screen, learnt from two pictures of it.
//! * [`run`]: the state machine that sends the presses and stops while the instrument is gone.
//! * [`worker`]: the threads that run it and the learning, with the real system.
//!
//! Only key presses and pictures of the user's own screen pass between the app and the system.

pub mod detect;
pub mod keymap;
pub mod run;
pub mod schedule;
#[cfg(test)]
mod synth;
pub mod worker;

pub use detect::{Calibration, Probe, Sight};
pub use keymap::Keymap;
pub use worker::{Checking, Learn, Learning, Playing, ScreenWatch};
pub use run::{Control, Runner, Settings, State, Why};
pub use schedule::{Part, Plan, Schedule};

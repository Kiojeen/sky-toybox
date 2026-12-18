//! Shots, tracks, camera language and video encoding.
//!
//! * [`model`]: what a film is: shots, roles, sounds, titles.
//! * [`eval`]: the film at one moment.
//! * [`edit`]: cutting, trimming, reordering, copying.
//! * [`duck`]: sound tracks that give way to others.
//! * [`camera`]: keyframes, easing, ready-made moves, handheld shake.
//! * [`encode`]: MP4, GIF, image sequences, with or without ffmpeg.

pub mod camera;
pub mod duck;
pub mod edit;
pub mod encode;
pub mod eval;
#[cfg(test)]
mod fuzz;
pub mod model;

pub use camera::{CameraKey, CameraTrack, Ease, FocusOn, Hold, Lens, Move, Pose, Shake};
pub use duck::Dip;
pub use eval::{Moment, Place, ShotTime};
pub use model::*;

//! Shots, tracks, camera language and video encoding.
//!
//! * [`model`]: what a film is: shots, roles, sounds, titles.
//! * [`eval`]: the film at one moment.
//! * [`edit`]: cutting, trimming, reordering.
//! * [`camera`]: keyframes, easing, ready-made moves, handheld shake.
//! * [`encode`]: MP4, GIF, image sequences, with or without ffmpeg.

pub mod camera;
pub mod edit;
pub mod encode;
pub mod eval;
#[cfg(test)]
mod fuzz;
pub mod model;

pub use camera::{CameraKey, CameraTrack, Ease, Move, Pose, Shake};
pub use eval::{Moment, Place, ShotTime};
pub use model::*;

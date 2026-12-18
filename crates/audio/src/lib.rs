//! Sky's sound: FMOD banks ([`bank`]), effects ([`dsp`]), mixing a film's sounds ([`mix`]) and
//! playing both through one output ([`player`]).

pub mod bank;
pub mod clip_sound;
mod downmix;
pub mod dsp;
pub mod files;
pub mod mix;
pub mod moves;
pub mod player;
mod pool;
mod resample;

pub use player::Player;
pub use pool::{Pool, Sound, Source, Want};

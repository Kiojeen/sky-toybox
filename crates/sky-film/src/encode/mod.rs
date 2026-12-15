//! Turns a stream of frames and a sound track into a file.
//!
//! ```no_run
//! # fn main() -> anyhow::Result<()> {
//! use sky_film::encode::{Backend, Encoder, VideoSettings};
//! let settings = VideoSettings { width: 1280, height: 720, ..Default::default() };
//! let mut encoder = Encoder::open("Film.mp4".as_ref(), &settings, Some(30), Backend::detect())?;
//! encoder.push_audio(&vec![0.0; 96_000])?; // one second, left and right in turn
//! for _ in 0..30 {
//!     encoder.push_frame(&vec![255; settings.frame_bytes()])?;
//! }
//! let finished = encoder.finish()?;
//! # Ok(()) }
//! ```
//!
//! The work happens on other threads. `push_frame` returns once the frame is copied, and waits
//! when too many are queued: call it from a worker, or ask [`Encoder::has_room`] first. The
//! file appears under its name only when it is complete.

mod aac;
mod backend;
mod builtin;
mod colour;
mod control;
mod ffmpeg;
mod gif;
mod h264;
mod images;
mod mp4;
mod palette;
mod settings;
mod wav;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};

pub use backend::{Backend, Ffmpeg};
pub use control::Canceller;
pub use settings::{
    AudioSettings, Fps, OddSize, Quality, SAMPLE_RATE, VideoFormat, VideoSettings,
};

use control::Part;

/// One way of writing a file. Dropping it unfinished stops all its threads and programs.
trait Sink: Send {
    /// Called only before the first frame.
    fn sound(&mut self, samples: &[f32]) -> Result<()>;
    fn frame(&mut self, rgba: &[u8]) -> Result<()>;
    fn has_room(&self) -> bool;
    /// Completes the file and returns remarks for the player.
    fn finish(&mut self) -> Result<Vec<String>>;
}

/// A finished export.
#[derive(Debug, Clone)]
pub struct Finished {
    /// The file, or the folder of a PNG sequence.
    pub path: PathBuf,
    pub bytes: u64,
    pub frames: u64,
    pub seconds: f64,
    /// What made it: "ffmpeg 9.1 with x264", "Built-in encoder".
    pub encoder: String,
    /// Things worth telling the player, as full sentences. Usually empty.
    pub notes: Vec<String>,
}

/// An export under way. Dropping it without [`Encoder::finish`] is the same as
/// [`Encoder::abort`].
pub struct Encoder {
    // Dropped in this order: threads and programs let go of the file before it is removed.
    sink: Box<dyn Sink>,
    part: Part,
    settings: VideoSettings,
    target: PathBuf,
    encoder: String,
    stop: Canceller,
    frames: u64,
    length: Option<u64>,
}

impl Encoder {
    /// Starts an export to `path`, which is replaced if it exists. A PNG sequence makes a
    /// folder there, which must not exist or be empty.
    ///
    /// `length` is the film's number of frames. Give it whenever it is known: ffmpeg needs it to
    /// end the sound exactly with the pictures, and without it may run up to half a second
    /// over. Fewer frames can still be pushed, but not more.
    ///
    /// Formats that `backend`'s ffmpeg is not needed for or cannot make use the built-in
    /// encoder, if that can make them.
    pub fn open(
        path: &Path,
        settings: &VideoSettings,
        length: Option<u64>,
        backend: Backend,
    ) -> Result<Self> {
        settings.validate()?;
        ensure!(length != Some(0), "There are no frames to save.");
        ensure!(path.file_name().is_some(), "The file has no name.");
        if path.is_dir() {
            let empty = std::fs::read_dir(path)?.next().is_none();
            ensure!(
                settings.format.is_folder() && empty,
                "There is already a folder at {}.",
                path.display()
            );
        }
        if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder)
                .with_context(|| format!("Could not create {}", folder.display()))?;
        }
        let part = Part::beside(path, "video");
        let stop = Canceller::default();
        let (sink, encoder): (Box<dyn Sink>, String) = match settings.format {
            VideoFormat::Gif => {
                (Box::new(gif::Gif::new(part.path(), settings, stop.clone())?), "Built-in encoder".into())
            }
            VideoFormat::PngSequence => {
                (Box::new(images::Images::new(part.path(), settings, stop.clone())?), "Built-in encoder".into())
            }
            format => match backend.ffmpeg_for(format) {
                Some(ffmpeg) => {
                    let pipe = ffmpeg::Pipe::new(ffmpeg.clone(), part.path(), settings, length, stop.clone())?;
                    (Box::new(pipe), backend.description())
                }
                None if format == VideoFormat::Mp4H264 => {
                    let built_in = builtin::BuiltIn::new(part.path(), settings, stop.clone())?;
                    (Box::new(built_in), Backend::BuiltIn.description())
                }
                None => bail!("{} needs ffmpeg with the right encoder.", format.label()),
            },
        };
        Ok(Self {
            sink,
            part,
            settings: settings.clone(),
            target: path.to_path_buf(),
            encoder,
            stop,
            frames: 0,
            length,
        })
    }

    /// Adds sound: 48 kHz, left and right in turn, full scale at ±1. Can be called any number
    /// of times, but all of it must come before the first frame. Sound longer than the film is
    /// cut; shorter sound ends in silence. Ignored when the settings ask for none or the format
    /// has none.
    pub fn push_audio(&mut self, samples: &[f32]) -> Result<()> {
        ensure!(self.frames == 0, "Sound has to be added before the first frame.");
        ensure!(samples.len().is_multiple_of(2), "Sound has to come in pairs of left and right.");
        self.sink.sound(samples)
    }

    /// Adds the next frame: RGBA, 8 bits each, rows from the top without gaps, sRGB colours,
    /// straight alpha. Formats without transparency ignore the alpha and keep the colour.
    pub fn push_frame(&mut self, rgba: &[u8]) -> Result<()> {
        let wanted = self.settings.frame_bytes();
        ensure!(rgba.len() == wanted, "A frame has {} bytes instead of {wanted}.", rgba.len());
        ensure!(self.length.is_none_or(|n| self.frames < n), "The film was said to be shorter.");
        self.sink.frame(rgba)?;
        self.frames += 1;
        Ok(())
    }

    /// Whether `push_frame` would return without waiting for the encoder.
    pub fn has_room(&self) -> bool {
        self.sink.has_room()
    }

    /// Frames pushed so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// A handle that can stop this export from another thread.
    pub fn canceller(&self) -> Canceller {
        self.stop.clone()
    }

    /// What is making the file, for the progress display.
    pub fn description(&self) -> &str {
        &self.encoder
    }

    /// Waits for the remaining work and puts the file in place.
    pub fn finish(self) -> Result<Finished> {
        let Self { mut sink, part, settings, target, encoder, stop, frames, .. } = self;
        ensure!(frames > 0, "There are no frames to save.");
        let notes = sink.finish()?;
        drop(sink);
        stop.check()?;
        let bytes = size_of(part.path()).context("The encoder left no file.")?;
        part.keep_as(&target)
            .map_err(|e| anyhow!("Could not save {}: {e}", target.display()))?;
        Ok(Finished { path: target, bytes, frames, seconds: settings.fps.seconds(frames), encoder, notes })
    }

    /// Stops and removes the partial file.
    pub fn abort(self) {
        self.stop.cancel();
    }
}

/// Bytes in a file, or in the files of a folder.
fn size_of(path: &Path) -> std::io::Result<u64> {
    if !path.is_dir() {
        return Ok(std::fs::metadata(path)?.len());
    }
    std::fs::read_dir(path)?.map(|entry| Ok(entry?.metadata()?.len())).sum()
}

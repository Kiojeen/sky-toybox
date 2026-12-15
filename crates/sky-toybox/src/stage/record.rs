//! Writes a run of frames to a video file while the window stays alive.

use crate::core::jobs::{Job, Jobs, take};
use anyhow::Result;
use sky_film::encode::{Backend, Canceller, Encoder, Finished, VideoFormat, VideoSettings};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Longest stretch of drawing in one frame of the window. Longer would make Cancel feel stuck.
const BUDGET: Duration = Duration::from_millis(45);

/// The sound of a film: 48 kHz stereo, made on the worker that opens the file.
pub type Sound = Box<dyn FnOnce() -> Result<Vec<f32>> + Send>;

/// The formats this computer can write, found once on a worker.
#[derive(Default)]
pub struct Formats {
    found: Option<(Vec<VideoFormat>, String, bool)>,
    finding: Option<Job<Backend>>,
}

impl Formats {
    pub fn look(&mut self, ctx: &egui::Context, jobs: &mut Jobs) {
        if self.found.is_some() {
            return;
        }
        match take(&mut self.finding) {
            Some(b) => {
                let b = b.unwrap_or(Backend::BuiltIn);
                self.found = Some((b.formats(), b.description(), matches!(b, Backend::BuiltIn)));
            }
            None if self.finding.is_none() => self.finding = Some(Job::start(jobs, ctx, "Looking for video encoders", |_| Ok(Backend::detect()))),
            None => {}
        }
    }

    /// Empty until they are known.
    pub fn all(&self) -> &[VideoFormat] {
        self.found.as_ref().map_or(&[], |f| &f.0)
    }

    pub fn made_by(&self) -> &str {
        self.found.as_ref().map_or("", |f| &f.1)
    }

    /// Only the encoder that comes with the app was found.
    pub fn only_built_in(&self) -> bool {
        self.found.as_ref().is_some_and(|f| f.2)
    }

    /// A row to choose one with. A choice this computer cannot write falls back to MP4.
    pub fn row(&self, ui: &mut egui::Ui, format: &mut VideoFormat) {
        if !self.all().is_empty() && !self.all().contains(format) {
            *format = VideoFormat::Mp4H264;
        }
        sky_ui::widgets::property_with(ui, "Format", |ui| {
            egui::ComboBox::from_id_salt("video-format").width(ui.available_width()).selected_text(format.label()).show_ui(ui, |ui| {
                for &f in self.all() {
                    ui.selectable_value(format, f, f.label());
                }
            });
        });
    }
}

pub struct Recording {
    pub path: PathBuf,
    pub frame: u64,
    pub total: u64,
    /// What makes the file, once known.
    pub made_by: String,
    opening: Option<Job<Encoder>>,
    encoder: Option<Encoder>,
    closing: Option<Job<Finished>>,
    stop: Option<Canceller>,
    started: Instant,
}

impl Recording {
    pub fn start(ctx: &egui::Context, jobs: &mut Jobs, path: &Path, settings: VideoSettings, total: u64, sound: Option<Sound>) -> Self {
        let target = path.to_path_buf();
        let opening = Job::start(jobs, ctx, "Preparing the video", move |_| {
            let mut e = Encoder::open(&target, &settings, Some(total), Backend::detect())?;
            if let Some(sound) = sound {
                e.push_audio(&sound()?)?;
            }
            Ok(e)
        });
        Self {
            path: path.to_path_buf(),
            frame: 0,
            total: total.max(1),
            made_by: String::new(),
            opening: Some(opening),
            encoder: None,
            closing: None,
            stop: None,
            started: Instant::now(),
        }
    }

    /// Draws and hands over as many frames as fit; `draw` gives `None` while something it needs
    /// still loads. Returns the result once, at the end.
    pub fn step(&mut self, ctx: &egui::Context, jobs: &mut Jobs, mut draw: impl FnMut(u64) -> Result<Option<Vec<u8>>>) -> Option<Result<Finished>> {
        if let Some(done) = take(&mut self.closing) {
            return Some(done);
        }
        match take(&mut self.opening) {
            Some(Ok(e)) => {
                self.made_by = e.description().to_owned();
                self.stop = Some(e.canceller());
                self.encoder = Some(e);
                self.started = Instant::now();
            }
            Some(Err(e)) => return Some(Err(e)),
            None => {}
        }
        let e = self.encoder.as_mut()?;
        let begun = Instant::now();
        while self.frame < self.total && e.has_room() && begun.elapsed() < BUDGET {
            match draw(self.frame).and_then(|px| px.map(|px| e.push_frame(&px)).transpose()) {
                Ok(Some(())) => self.frame += 1,
                Ok(None) => break,
                Err(err) => {
                    self.cancel();
                    return Some(Err(err));
                }
            }
        }
        if self.frame >= self.total && let Some(e) = self.encoder.take() {
            self.closing = Some(Job::start(jobs, ctx, "Finishing the video", move |_| e.finish()));
        }
        ctx.request_repaint();
        None
    }

    pub fn fraction(&self) -> f32 {
        self.frame as f32 / self.total as f32
    }

    /// Seconds left at the pace so far.
    pub fn left(&self) -> Option<f32> {
        let gone = self.started.elapsed().as_secs_f32();
        (self.frame > 4 && gone > 1.0).then(|| gone / self.frame as f32 * (self.total - self.frame) as f32)
    }

    /// Stops and removes the partial file.
    pub fn cancel(&mut self) {
        if let Some(s) = &self.stop {
            s.cancel();
        }
        if let Some(e) = self.encoder.take() {
            e.abort();
        }
        self.opening = None;
    }
}

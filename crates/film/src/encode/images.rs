//! A folder of numbered PNG files, with the sound in a WAV file beside them.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result, ensure};

use super::Sink;
use super::control::{Buffer, Canceller, Failure, Pool, lock};
use super::settings::VideoSettings;
use super::wav::{Depth, WavWriter};

/// Memory for pictures waiting to be compressed.
const FRAME_MEMORY: usize = 256 << 20;

pub(super) struct Images {
    folder: PathBuf,
    pool: Arc<Pool>,
    stop: Canceller,
    failure: Failure,
    sound: Option<WavWriter>,
    frames: Option<Sender<(u64, Buffer)>>,
    workers: Vec<JoinHandle<()>>,
    pushed: u64,
    notes: Vec<String>,
}

impl Images {
    pub fn new(folder: &Path, settings: &VideoSettings, stop: Canceller) -> Result<Self> {
        std::fs::create_dir(folder).with_context(|| format!("Could not create {}", folder.display()))?;
        let size = (settings.width, settings.height);
        let sound = match settings.audio {
            Some(_) => Some(WavWriter::create(&folder.join("sound.wav"), Depth::Int24)?),
            None => None,
        };
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let waiting = (FRAME_MEMORY / settings.frame_bytes()).clamp(2, cores + 2);
        let (frames, queue) = channel::<(u64, Buffer)>();
        let queue = Arc::new(Mutex::new(queue));
        let failure = Failure::default();
        let mut workers = Vec::new();
        for _ in 0..waiting.min(cores) {
            let (queue, folder) = (queue.clone(), folder.to_path_buf());
            let (stop, failure) = (stop.clone(), failure.clone());
            let worker = std::thread::Builder::new().name("png encoder".into()).spawn(move || {
                if let Err(e) = work(&queue, &folder, size, &stop) {
                    failure.set(&e);
                }
            })?;
            workers.push(worker);
        }
        Ok(Self {
            folder: folder.to_path_buf(),
            pool: Pool::new(waiting),
            stop,
            failure,
            sound,
            frames: Some(frames),
            workers,
            pushed: 0,
            notes: vec![format!(
                "Pictures are numbered from 00001 and play at {} fps.",
                settings.fps.label()
            )],
        })
    }

    fn check(&self) -> Result<()> {
        self.stop.check()?;
        self.failure.check()
    }
}

fn work(
    queue: &Mutex<Receiver<(u64, Buffer)>>,
    folder: &Path,
    size: (u32, u32),
    stop: &Canceller,
) -> Result<()> {
    loop {
        let next = lock(queue).recv();
        let Ok((number, frame)) = next else { return Ok(()) };
        stop.check()?;
        let path = folder.join(format!("frame_{number:05}.png"));
        write_png(&path, size, &frame.data).with_context(|| format!("Could not write {}", path.display()))?;
    }
}

fn write_png(path: &Path, (w, h): (u32, u32), rgba: &[u8]) -> Result<()> {
    let mut out = BufWriter::with_capacity(1 << 18, File::create(path)?);
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    // An alpha channel that says nothing would only cost space.
    if rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
        encoder.set_color(png::ColorType::Rgb);
        let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
        for p in rgba.as_chunks::<4>().0 {
            rgb.extend_from_slice(&p[..3]);
        }
        encoder.write_header()?.write_image_data(&rgb)?;
    } else {
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header()?.write_image_data(rgba)?;
    }
    out.flush()?;
    Ok(())
}

impl Sink for Images {
    fn sound(&mut self, samples: &[f32]) -> Result<()> {
        match &mut self.sound {
            Some(wav) => wav.push(samples),
            None => Ok(()),
        }
    }

    fn frame(&mut self, rgba: &[u8]) -> Result<()> {
        let mut buffer = self.pool.take(&|| self.check())?;
        buffer.data.clear();
        buffer.data.extend_from_slice(rgba);
        self.pushed += 1;
        if let Some(frames) = &self.frames {
            let _ = frames.send((self.pushed, buffer));
        }
        Ok(())
    }

    fn has_room(&self) -> bool {
        self.pool.has_room()
    }

    fn finish(&mut self) -> Result<Vec<String>> {
        self.frames = None;
        let crashed = self.workers.drain(..).map(|w| w.join().is_err()).fold(false, |a, b| a | b);
        self.check()?;
        ensure!(!crashed, "The PNG encoder crashed.");
        ensure!(self.pushed > 0, "There are no frames to save.");
        if let Some(wav) = self.sound.take() {
            wav.finish().with_context(|| format!("Could not write the sound in {}", self.folder.display()))?;
        }
        Ok(std::mem::take(&mut self.notes))
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        self.frames = None;
        if !self.workers.is_empty() {
            self.stop.cancel();
            for worker in self.workers.drain(..) {
                let _ = worker.join();
            }
        }
    }
}

//! MP4 without any other program: H.264 and AAC made in the app.
//!
//! The film is cut into groups of pictures that start with a key frame. Groups do not depend on
//! each other, so each is coded by its own thread, and the results are put back in order. How a
//! frame is coded depends only on the settings, never on how many threads there are: the same
//! film gives the same file on every machine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, ensure};

use super::Sink;
use super::aac::AacWriter;
use super::colour::{Converter, Layout};
use super::control::{Buffer, Canceller, Failure, Part, Pool, lock};
use super::h264::{self, Config, H264Encoder, ParameterSets};
use super::mp4::{Mp4Writer, Sample};
use super::settings::{Quality, VideoSettings};

/// Memory for frames waiting to be coded. Four groups at 1080p; two at 2160p.
const FRAME_MEMORY: usize = 640 << 20;
/// Pictures above this many pixels are also cut into strips, since too few groups of them fit
/// in memory to keep all cores busy.
const STRIP_PIXELS: u32 = 4_000_000;

/// The range of quantisers tried for a wanted bit rate.
const FINEST: i32 = 6;
const COARSEST: i32 = 48;
/// A miss this small, in powers of two, is not worth another try (about 4 %).
const CLOSE_ENOUGH: f64 = 0.06;

/// How the work is laid out. `group`, `slices` and `rate` shape the file and follow from the
/// settings alone; `threads` and `frames` follow from the machine.
#[derive(Clone, Copy, Debug)]
struct Plan {
    config: Config,
    rate: Rate,
    group: usize,
    threads: usize,
    frames: usize,
}

#[derive(Clone, Copy, Debug)]
enum Rate {
    /// One quantiser for all frames.
    Constant,
    /// Bytes a second the groups aim for.
    Target(f64),
}

impl Plan {
    fn new(settings: &VideoSettings) -> Self {
        let (width, height) = settings.coded_size();
        let slices = if width * height > STRIP_PIXELS { 4 } else { 1 };
        let (qp, rate) = match settings.quality {
            Quality::Draft => (28, Rate::Constant),
            Quality::Good => (21, Rate::Constant),
            Quality::Best => (15, Rate::Constant),
            Quality::Bitrate { kbps } => (26, Rate::Target(f64::from(kbps) * 125.0)),
        };
        // About a second, so seeking stays quick. Longer groups would need more memory and
        // save little.
        let group = (settings.fps.as_f64().round() as usize).clamp(12, 30);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let bytes = width as usize * height as usize * 3 / 2;
        // At least one whole group must fit: a group aiming for a size is coded repeatedly.
        let frames = (FRAME_MEMORY / bytes).max(group + 2);
        let threads = (cores / usize::from(slices)).clamp(1, 16).min(frames / group + 1);
        Self {
            config: Config {
                width,
                height,
                fps: settings.fps.as_f64() as f32,
                qp,
                slices,
                thorough: settings.quality == Quality::Best,
            },
            rate,
            group,
            threads,
            frames: frames.min((threads + 1) * group),
        }
    }
}

/// One group on its way to a worker, which starts before all its frames have arrived.
struct Group {
    number: u64,
    frames: Receiver<Buffer>,
}

/// Puts finished groups back in order.
struct Order {
    next: u64,
    waiting: BTreeMap<u64, Vec<Sample>>,
    sets: Option<ParameterSets>,
    mp4: Mp4Writer,
}

impl Order {
    fn add(&mut self, number: u64, pictures: Vec<Sample>, sets: ParameterSets) -> Result<()> {
        let first = self.sets.get_or_insert_with(|| sets.clone());
        ensure!(*first == sets, "The built-in encoder changed its mind about the format.");
        self.waiting.insert(number, pictures);
        while let Some(pictures) = self.waiting.remove(&self.next) {
            self.mp4.push(&pictures).context("Could not write the video")?;
            self.next += 1;
        }
        Ok(())
    }
}

struct Running {
    groups: Sender<Group>,
    workers: Vec<JoinHandle<()>>,
    order: Arc<Mutex<Order>>,
}

pub(super) struct BuiltIn {
    plan: Plan,
    settings: VideoSettings,
    converter: Converter,
    pool: Arc<Pool>,
    stop: Canceller,
    failure: Failure,
    /// Present until the first frame, which fixes the sound.
    sound: Option<AacWriter>,
    running: Option<Running>,
    /// Where the current group's frames go.
    current: Option<Sender<Buffer>>,
    pushed: u64,
    target: PathBuf,
    side: Part,
}

impl BuiltIn {
    pub fn new(target: &Path, settings: &VideoSettings, stop: Canceller) -> Result<Self> {
        let (w, h) = settings.coded_size();
        ensure!(
            h264::fits(w, h),
            "Without ffmpeg, videos can be at most {}×{} pixels.",
            h264::MAX_SIZE.0,
            h264::MAX_SIZE.1
        );
        let plan = Plan::new(settings);
        Ok(Self {
            plan,
            converter: Converter::new(settings, Layout::Yuv420),
            pool: Pool::new(plan.frames),
            stop,
            failure: Failure::default(),
            sound: settings.audio.map(|a| AacWriter::new(a.kbps)),
            running: None,
            current: None,
            pushed: 0,
            target: target.to_path_buf(),
            side: Part::beside(target, "samples"),
            settings: settings.clone(),
        })
    }

    fn start(&mut self) -> Result<Running> {
        let sound = self.sound.take().map(AacWriter::finish);
        let mp4 = Mp4Writer::create(self.side.path(), self.settings.fps, sound)?;
        let order = Order { next: 0, waiting: BTreeMap::new(), sets: None, mp4 };
        let order = Arc::new(Mutex::new(order));
        let (groups, queue) = channel::<Group>();
        let queue = Arc::new(Mutex::new(queue));
        let mut workers = Vec::new();
        for _ in 0..self.plan.threads {
            let (plan, queue, order) = (self.plan, queue.clone(), order.clone());
            let (stop, failure) = (self.stop.clone(), self.failure.clone());
            let worker = std::thread::Builder::new().name("video encoder".into()).spawn(move || {
                loop {
                    let next = lock(&queue).recv();
                    let Ok(group) = next else { return };
                    let done = code_group(&plan, &group.frames, &stop)
                        .and_then(|(pictures, sets)| lock(&order).add(group.number, pictures, sets));
                    if let Err(e) = done {
                        failure.set(&e);
                        return;
                    }
                }
            })?;
            workers.push(worker);
        }
        Ok(Running { groups, workers, order })
    }

    fn check(&self) -> Result<()> {
        self.stop.check()?;
        self.failure.check()
    }
}

fn code_group(
    plan: &Plan,
    frames: &Receiver<Buffer>,
    stop: &Canceller,
) -> Result<(Vec<Sample>, ParameterSets)> {
    let Rate::Target(rate) = plan.rate else {
        let mut encoder = H264Encoder::new(plan.config)?;
        let mut pictures = Vec::with_capacity(plan.group);
        for frame in frames {
            stop.check()?;
            pictures.push(encoder.encode(&frame.data)?);
        }
        return Ok((pictures, std::mem::take(&mut encoder.sets)));
    };
    // Try quantisers until two neighbours lie on either side of the size this stretch of film
    // may have, then keep the closer one. Size roughly halves every six steps, which gives the
    // first guesses; four or five tries settle it.
    let frames: Vec<Buffer> = frames.iter().collect();
    let target = rate * frames.len() as f64 / f64::from(plan.config.fps);
    let mut best: Option<(f64, Vec<Sample>, ParameterSets)> = None;
    // Highest quantiser known to give too much, and lowest known to give too little.
    let (mut over, mut under) = (FINEST - 1, COARSEST + 1);
    let mut qp = i32::from(plan.config.qp);
    while over + 1 < under {
        let mut encoder = H264Encoder::new(Config { qp: qp as u8, ..plan.config })?;
        let mut pictures = Vec::with_capacity(frames.len());
        for frame in &frames {
            stop.check()?;
            pictures.push(encoder.encode(&frame.data)?);
        }
        let bytes: usize = pictures.iter().map(|p| p.data.len()).sum();
        let miss = (bytes as f64 / target).log2();
        if miss > 0.0 { over = qp } else { under = qp }
        if best.as_ref().is_none_or(|(m, ..)| miss.abs() < m.abs()) {
            best = Some((miss, pictures, std::mem::take(&mut encoder.sets)));
        }
        if miss.abs() < CLOSE_ENOUGH {
            break;
        }
        // Always at least one step on, and inside what is still open.
        let step = (miss * 6.0).round() as i32;
        let step = if step == 0 { miss.signum() as i32 } else { step };
        qp = (qp + step).clamp(over + 1, (under - 1).max(over + 1));
    }
    let (_, pictures, sets) = best.ok_or_else(|| anyhow!("The film ended early."))?;
    Ok((pictures, sets))
}

impl Sink for BuiltIn {
    fn sound(&mut self, samples: &[f32]) -> Result<()> {
        self.check()?;
        match &mut self.sound {
            Some(sound) => sound.push(samples),
            None => Ok(()),
        }
    }

    fn frame(&mut self, rgba: &[u8]) -> Result<()> {
        let mut buffer = self.pool.take(&|| self.check())?;
        self.converter.convert(rgba, &mut buffer.data);
        if self.running.is_none() {
            self.running = Some(self.start()?);
        }
        if self.pushed.is_multiple_of(self.plan.group as u64)
            && let Some(running) = &self.running
        {
            let (frames, queue) = channel();
            self.current = Some(frames);
            let group = Group { number: self.pushed / self.plan.group as u64, frames: queue };
            // Fails only when every worker has stopped, which `check` explains.
            let _ = running.groups.send(group);
        }
        if let Some(current) = &self.current {
            let _ = current.send(buffer);
        }
        self.pushed += 1;
        Ok(())
    }

    fn has_room(&self) -> bool {
        self.pool.has_room()
    }

    fn finish(&mut self) -> Result<Vec<String>> {
        self.current = None;
        let running = self.running.take().context("There are no frames to save.")?;
        drop(running.groups);
        let crashed = running.workers.into_iter().map(|w| w.join().is_err()).fold(false, |a, b| a | b);
        self.check()?;
        ensure!(!crashed, "The built-in encoder crashed.");
        let order = Arc::into_inner(running.order).context("An encoder thread is still running.")?;
        let order = order.into_inner().unwrap_or_else(|e| e.into_inner());
        let sets = order.sets.context("There are no frames to save.")?;
        let size = self.settings.coded_size();
        let stop = &self.stop;
        order.mp4.finish(self.side.path(), &self.target, size, &sets, &|| stop.check())?;
        Ok(Vec::new())
    }
}

impl Drop for BuiltIn {
    fn drop(&mut self) {
        self.current = None;
        if let Some(running) = self.running.take() {
            // Workers notice between frames.
            self.stop.cancel();
            drop(running.groups);
            for worker in running.workers {
                let _ = worker.join();
            }
        }
    }
}

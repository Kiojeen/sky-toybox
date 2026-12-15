//! Encoding through an installed ffmpeg: frames go down its standard input, sound through a
//! temporary WAV file.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::Sink;
use super::backend::Ffmpeg;
use super::colour::{Converter, Layout};
use super::control::{Buffer, Canceller, Failure, Part, Pool, lock};
use super::settings::{Quality, VideoFormat, VideoSettings};
use super::wav::{Depth, WavWriter};

/// Frames converted and waiting for ffmpeg, which keeps its own queue as well.
const WAITING: usize = 4;
/// How much of ffmpeg's messages to keep for an error report.
const MESSAGES: usize = 8 << 10;

pub(super) struct Pipe {
    ffmpeg: Arc<Ffmpeg>,
    settings: VideoSettings,
    /// The film's length in frames, if known beforehand.
    length: Option<u64>,
    layout: Layout,
    converter: Converter,
    pool: Arc<Pool>,
    stop: Canceller,
    failure: Failure,
    target: PathBuf,
    wav: Option<(Part, WavWriter)>,
    /// Kept until ffmpeg has read it.
    wav_file: Option<Part>,
    running: Option<Running>,
}

struct Running {
    frames: Sender<Buffer>,
    writer: JoinHandle<()>,
    reader: JoinHandle<()>,
    messages: Arc<Mutex<Vec<u8>>>,
}

impl Pipe {
    pub fn new(
        ffmpeg: Arc<Ffmpeg>,
        target: &Path,
        settings: &VideoSettings,
        length: Option<u64>,
        stop: Canceller,
    ) -> Result<Self> {
        let layout = Layout::of(settings.format).context("ffmpeg is not used for this format.")?;
        let wav = match settings.audio {
            Some(_) if settings.format.has_sound() => {
                let part = Part::beside(target, "sound");
                let wav = WavWriter::create(part.path(), Depth::Float32)?;
                Some((part, wav))
            }
            _ => None,
        };
        Ok(Self {
            ffmpeg,
            layout,
            converter: Converter::new(settings, layout),
            settings: settings.clone(),
            length,
            pool: Pool::new(WAITING),
            stop,
            failure: Failure::default(),
            target: target.to_path_buf(),
            wav,
            wav_file: None,
            running: None,
        })
    }

    fn start(&mut self) -> Result<Running> {
        if let Some((part, wav)) = self.wav.take() {
            wav.finish()?;
            self.wav_file = Some(part);
        }
        let sound = self.wav_file.as_ref().map(Part::path);
        let samples = self.length.map(|n| self.settings.fps.samples(n));
        let args =
            arguments(&self.settings, self.layout, &self.ffmpeg, sound, samples, &self.target);
        let mut command = Command::new(&self.ffmpeg.path);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        super::backend::no_window(&mut command);
        let mut child = command
            .spawn()
            .with_context(|| format!("Could not start {}", self.ffmpeg.path.display()))?;
        let stdin = child.stdin.take();
        let stderr = child.stderr.take();
        self.stop.adopt(child);
        let mut stdin = stdin.context("ffmpeg has no input")?;
        let mut stderr = stderr.context("ffmpeg has no messages")?;

        let messages = Arc::new(Mutex::new(Vec::new()));
        let kept = messages.clone();
        let reader = std::thread::Builder::new().name("ffmpeg messages".into()).spawn(move || {
            let mut piece = [0; 2048];
            while let Ok(n @ 1..) = stderr.read(&mut piece) {
                let mut kept = lock(&kept);
                kept.extend_from_slice(&piece[..n]);
                let extra = kept.len().saturating_sub(MESSAGES);
                kept.drain(..extra);
            }
        })?;
        let (frames, queue) = channel::<Buffer>();
        let failure = self.failure.clone();
        let writer = std::thread::Builder::new().name("ffmpeg frames".into()).spawn(move || {
            for frame in queue {
                if let Err(e) = stdin.write_all(&frame.data) {
                    // Its own words say why it left; see `explain`.
                    failure.set(&anyhow!("ffmpeg stopped taking frames ({e})."));
                    return;
                }
            }
            // Closing the pipe tells ffmpeg that the film is over.
        })?;
        Ok(Running { frames, writer, reader, messages })
    }

    /// Adds what ffmpeg said to an error, after making sure it has finished saying it.
    fn explain(&mut self, error: anyhow::Error) -> anyhow::Error {
        if self.stop.is_cancelled() {
            return error;
        }
        let Some(running) = self.running.take() else { return error };
        self.stop.end_child();
        let said = running.close();
        if said.is_empty() { error } else { anyhow!("{error:#}\n{said}") }
    }
}

impl Running {
    /// Waits for both threads and returns ffmpeg's messages. The program must have ended or
    /// been told that its input has.
    fn close(self) -> String {
        drop(self.frames);
        let _ = self.writer.join();
        let _ = self.reader.join();
        String::from_utf8_lossy(&lock(&self.messages)).trim().to_string()
    }
}

impl Sink for Pipe {
    fn sound(&mut self, samples: &[f32]) -> Result<()> {
        self.stop.check()?;
        match &mut self.wav {
            Some((_, wav)) => wav.push(samples),
            None => Ok(()),
        }
    }

    fn frame(&mut self, rgba: &[u8]) -> Result<()> {
        let check = || {
            self.stop.check()?;
            self.failure.check()
        };
        let mut buffer = match self.pool.take(&check) {
            Ok(buffer) => buffer,
            Err(e) => return Err(self.explain(e)),
        };
        self.converter.convert(rgba, &mut buffer.data);
        if self.running.is_none() {
            self.running = Some(self.start()?);
        }
        if let Some(running) = &self.running {
            // Fails only when the writer has stopped; the next call reports why.
            let _ = running.frames.send(buffer);
        }
        Ok(())
    }

    fn has_room(&self) -> bool {
        self.pool.has_room()
    }

    fn finish(&mut self) -> Result<Vec<String>> {
        let running = self.running.take().context("There are no frames to save.")?;
        let Running { frames, writer, reader, messages } = running;
        drop(frames);
        let _ = writer.join();
        let status = self.stop.wait_child();
        let _ = reader.join();
        self.stop.check()?;
        let Some(status) = status? else { bail!("The export was cancelled.") };
        let said = String::from_utf8_lossy(&lock(&messages)).trim().to_string();
        ensure!(status.success(), "ffmpeg could not make the video ({status}).\n{said}");
        self.failure.check()?;
        Ok(Vec::new())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // Killing it first frees a writer stuck on a full pipe.
        self.stop.end_child();
        if let Some(running) = self.running.take() {
            running.close();
        }
    }
}

/// The whole command line after the program's name. `samples` is the film's length in sound
/// samples.
fn arguments(
    s: &VideoSettings,
    layout: Layout,
    ffmpeg: &Ffmpeg,
    sound: Option<&Path>,
    samples: Option<u64>,
    target: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    let mut add = |list: &[&str]| args.extend(list.iter().map(OsString::from));
    let (w, h) = s.coded_size();
    let rate = format!("{}/{}", s.fps.num, s.fps.den);
    const TAGS: [&str; 8] = [
        "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
    ];

    add(&["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
    add(&["-f", "rawvideo", "-pix_fmt", layout.pix_fmt(), "-s:v", &format!("{w}x{h}")]);
    add(&["-framerate", &rate]);
    add(&TAGS);
    add(&["-i", "pipe:0"]);
    if let Some(path) = sound {
        add(&["-f", "wav", "-i"]);
        args.push(path.into());
    }
    let mut add = |list: &[&str]| args.extend(list.iter().map(OsString::from));
    add(&["-map", "0:v:0"]);
    if sound.is_some() {
        add(&["-map", "1:a:0", "-af"]);
        match samples {
            // Cut, or filled with silence, to end with the pictures.
            Some(n) => add(&[&format!("apad,atrim=end_sample={n}")]),
            // `-shortest` acts when it notices, up to half a second late.
            None => add(&["apad", "-shortest"]),
        }
    }
    add(&TAGS);
    // No dates or version strings, so the same film gives the same file.
    add(&["-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", "-flags:a", "+bitexact"]);

    let kbps = match s.quality {
        Quality::Bitrate { kbps } => Some(kbps),
        _ => None,
    };
    let pick = |draft: &'static str, good: &'static str, best: &'static str| match s.quality {
        Quality::Draft => draft,
        Quality::Good | Quality::Bitrate { .. } => good,
        Quality::Best => best,
    };
    // An average with room for twice the rate over two seconds.
    let rate_args = kbps.map(|k| {
        let (b, max, buffer) = (format!("{k}k"), format!("{}k", k * 2), format!("{}k", k * 4));
        ["-b:v".into(), b, "-maxrate".into(), max, "-bufsize".into(), buffer]
    });
    let add_rate = |add: &mut dyn FnMut(&[&str]), constant: &[&str]| match &rate_args {
        Some(list) => list.iter().for_each(|a| add(&[a])),
        None => add(constant),
    };
    match s.format {
        VideoFormat::Mp4H264 => {
            add(&["-c:v", "libx264", "-preset", pick("veryfast", "medium", "slow")]);
            add_rate(&mut add, &["-crf", pick("26", "18", "13")]);
            add(&["-profile:v", "high", "-pix_fmt", "yuv420p"]);
            add(&["-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709:fullrange=off"]);
        }
        VideoFormat::Mp4H265 => {
            add(&["-c:v", "libx265", "-preset", pick("veryfast", "medium", "medium")]);
            add_rate(&mut add, &["-crf", pick("28", "20", "15")]);
            // `hvc1` is the form Apple's players accept.
            add(&["-pix_fmt", "yuv420p", "-tag:v", "hvc1"]);
            const TAGS: &str = "range=limited:colorprim=bt709:transfer=bt709:colormatrix=bt709";
            add(&["-x265-params", &format!("log-level=error:{TAGS}")]);
        }
        VideoFormat::MovProRes422 => {
            add(&["-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0"]);
            add(&["-pix_fmt", "yuv422p10le"]);
        }
        VideoFormat::MovProRes4444 => {
            add(&["-c:v", "prores_ks", "-profile:v", "4", "-vendor", "apl0"]);
            add(&["-pix_fmt", "yuva444p10le", "-alpha_bits", "16"]);
        }
        VideoFormat::WebmVp9 => {
            add(&["-c:v", "libvpx-vp9", "-deadline", "good", "-cpu-used", pick("5", "3", "2")]);
            add(&["-row-mt", "1", "-tile-columns", "2", "-pix_fmt", "yuv420p"]);
            add_rate(&mut add, &["-b:v", "0", "-crf", pick("38", "24", "16")]);
        }
        VideoFormat::Gif | VideoFormat::PngSequence => {}
    }
    if sound.is_some() {
        let rate = format!("{}k", s.audio.unwrap_or_default().kbps);
        match s.format {
            VideoFormat::MovProRes422 | VideoFormat::MovProRes4444 => add(&["-c:a", "pcm_s24le"]),
            VideoFormat::WebmVp9 if ffmpeg.has("libopus") => add(&["-c:a", "libopus", "-b:a", &rate]),
            VideoFormat::WebmVp9 => add(&["-c:a", "libvorbis", "-b:a", &rate]),
            _ => add(&["-c:a", "aac", "-b:a", &rate]),
        }
    }
    let container = match s.format {
        VideoFormat::WebmVp9 => "webm",
        VideoFormat::MovProRes422 | VideoFormat::MovProRes4444 => "mov",
        _ => "mp4",
    };
    if container != "webm" {
        add(&["-movflags", "+faststart+write_colr"]);
    }
    add(&["-f", container]);
    args.push(target.into());
    args
}

//! Exports of a synthetic film, checked by our own reader and, where installed, by ffmpeg.

mod files;
mod mp4_read;
mod speed;
mod stills;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use super::*;

/// A folder under `target/` that goes away with the test.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().join(format!("encode-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Names of everything in the folder.
    fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The installed ffmpeg, or a visible note that the test did less.
fn ffmpeg(test: &str) -> Option<Backend> {
    let found = Backend::detect();
    if found == Backend::BuiltIn || !ffprobe_path(&found).is_file() {
        eprintln!("{test}: no ffmpeg and ffprobe here, skipping the parts that need it");
        return None;
    }
    Some(found)
}

fn ffmpeg_path(backend: &Backend) -> PathBuf {
    match backend {
        Backend::Ffmpeg(f) => f.path.clone(),
        Backend::BuiltIn => unreachable!("callers have checked"),
    }
}

fn ffprobe_path(backend: &Backend) -> PathBuf {
    let path = ffmpeg_path(backend);
    let name = path.file_name().unwrap().to_string_lossy().replace("ffmpeg", "ffprobe");
    path.with_file_name(name)
}

/// Runs ffmpeg on a file and returns what it writes to standard output. Any error message
/// counts as a failure, even when ffmpeg carries on after it.
fn decode(backend: &Backend, file: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new(ffmpeg_path(backend))
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(file)
        .args(args)
        .arg("-")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.trim().is_empty(), "decoding {}: {said}", file.display());
    out.stdout
}

/// `key=value` lines from ffprobe about one stream ("v:0", "a:0").
fn probe(backend: &Backend, file: &Path, stream: &str, keys: &str) -> HashMap<String, String> {
    let out = Command::new(ffprobe_path(backend))
        .args(["-v", "error", "-count_frames", "-select_streams", stream, "-of", "default=nw=1"])
        .args(["-show_entries", &format!("stream={keys}")])
        .arg(file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

type Pictures = HashMap<(usize, usize, usize), Arc<Vec<u8>>>;

/// Frame `n` of the test film, kept for the next test: drawing is slow in debug builds.
fn picture(w: usize, h: usize, n: usize) -> Arc<Vec<u8>> {
    static DRAWN: Mutex<Option<Pictures>> = Mutex::new(None);
    let found = |frame: Option<Arc<Vec<u8>>>| {
        let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
        let drawn = drawn.get_or_insert_with(HashMap::new);
        frame.map(|f| drawn.insert((w, h, n), f));
        drawn.get(&(w, h, n)).cloned()
    };
    found(None).or_else(|| found(Some(Arc::new(draw(w, h, n))))).unwrap()
}

/// A sky gradient, a textured ground sliding by, two balls, and the frame number as a row of
/// black and white squares.
fn draw(w: usize, h: usize, n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    let t = n as f32 / 30.0;
    let balls = [(0.9, 0.0, [230.0, 120.0, 60.0]), (1.4, 2.0, [60.0, 190.0, 160.0])];
    let balls = balls.map(|(speed, phase, colour)| {
        let a = t * speed + phase;
        ((0.5 + 0.3 * a.cos()) * w as f32, (0.5 + 0.2 * (a * 1.7).sin()) * h as f32, colour)
    });
    let radius = h as f32 * 0.12;
    for y in 0..h {
        let v = y as f32 / h as f32;
        for x in 0..w {
            let mut c = [70.0 + 90.0 * v, 110.0 + 80.0 * v, 190.0 + 30.0 * v];
            if v > 0.65 {
                let (gx, gy) = (x as f32 * 0.05 + t * 6.0, y as f32 * 0.07);
                let wave = (gx.sin() * gy.cos() + (gx * 2.3 + gy).sin() * 0.5) * 35.0;
                c = [100.0 + wave, 130.0 + wave * 0.8, 70.0 + wave * 0.5];
            }
            for (bx, by, colour) in balls {
                let d = ((x as f32 - bx).powi(2) + (y as f32 - by).powi(2)).sqrt() / radius;
                if d < 1.0 {
                    c = colour.map(|k| k * (0.4 + 0.6 * (1.0 - d * d).sqrt()));
                }
            }
            if y < 16 && x < 16 * 10 {
                c = [if n >> (x / 16) & 1 == 1 { 235.0 } else { 20.0 }; 3];
            }
            out.extend(c.map(|k| k as u8));
            out.push(255);
        }
    }
    out
}

/// The number drawn by [`draw`], read from a decoded brightness plane.
fn number_in(luma: &[u8], w: usize) -> usize {
    (0..10).map(|bit| usize::from(luma[8 * w + bit * 16 + 8] > 128) << bit).sum()
}

/// A quiet chord, and a click every half second that is 10 ms into it.
fn music(seconds: f64) -> Vec<f32> {
    let n = (seconds * 48_000.0).round() as usize;
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f32 / 48_000.0;
        let tone = |f: f32| (std::f32::consts::TAU * f * t).sin() * 0.1;
        let since = (i % 24_000) as f32 - 480.0;
        let click = if (0.0..96.0).contains(&since) {
            (since * 0.7).sin() * 0.7 * (-since / 24.0).exp()
        } else {
            0.0
        };
        out.push(tone(440.0) + tone(660.0) + click);
        out.push(tone(440.0) + tone(550.0) + click);
    }
    out
}

/// How many samples `got` runs behind `want`, from the best match of a click.
fn lag(want: &[f32], got: &[f32]) -> i64 {
    let left = |s: &[f32], i: i64| {
        let at = usize::try_from(i * 2).ok();
        at.and_then(|at| s.get(at)).copied().unwrap_or(0.0)
    };
    let error = |by: i64| -> f64 {
        (24_450..24_650).map(|i| f64::from(left(want, i) - left(got, i + by)).powi(2)).sum()
    };
    (-3000..=3000).min_by(|&a, &b| error(a).total_cmp(&error(b))).unwrap()
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: u64 = a.iter().zip(b).map(|(&a, &b)| u64::from(a.abs_diff(b)).pow(2)).sum();
    10.0 * (255.0f64.powi(2) * a.len() as f64 / (sum as f64).max(1e-9)).log10()
}

/// Encodes `frames` of the test film, with sound if the settings ask for it.
fn export(path: &Path, settings: &VideoSettings, backend: Backend, frames: usize) -> Finished {
    let mut encoder = Encoder::open(path, settings, Some(frames as u64), backend).unwrap();
    // Longer than the film, to see it cut.
    for part in music(settings.fps.seconds(frames as u64) + 0.5).chunks(9_600) {
        encoder.push_audio(part).unwrap();
    }
    for n in 0..frames {
        encoder.push_frame(&picture(settings.width as usize, settings.height as usize, n)).unwrap();
    }
    encoder.finish().unwrap()
}

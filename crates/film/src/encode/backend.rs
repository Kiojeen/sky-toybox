//! Finds ffmpeg and asks what it can do.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use super::control::lock;
use super::settings::VideoFormat;

/// The encoders worth knowing about, by ffmpeg's names.
const KNOWN: [&str; 14] = [
    "libx264", "libx265", "prores_ks", "libvpx-vp9", "aac", "libopus", "libvorbis", "pcm_s24le",
    "h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox", "h264_vaapi", "h264_mf",
];
/// Older ones lack options used here.
const OLDEST: u32 = 4;

/// An ffmpeg that ran and answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ffmpeg {
    pub path: PathBuf,
    /// "9.1", or "development build".
    pub version: String,
    encoders: BTreeSet<&'static str>,
}

impl Ffmpeg {
    /// Runs the program to see whether it is a usable ffmpeg.
    pub fn probe(path: &Path) -> Result<Self> {
        let text = run(path, &["-hide_banner", "-version"])?;
        let version = version_of(&text).with_context(|| format!("{} is not ffmpeg.", path.display()))?;
        if let Some(major) = version.split('.').next().and_then(|n| n.parse::<u32>().ok()) {
            ensure!(major >= OLDEST, "ffmpeg {version} is too old. Version {OLDEST} or newer is needed.");
        }
        let list = run(path, &["-hide_banner", "-encoders"])?;
        // Lines look like " V....D libx264   libx264 H.264 / AVC".
        let found: BTreeSet<&str> = list.lines().filter_map(|l| l.split_whitespace().nth(1)).collect();
        let encoders = KNOWN.into_iter().filter(|name| found.contains(name)).collect();
        Ok(Self { path: path.to_path_buf(), version, encoders })
    }

    /// Whether it was built with this encoder. Only names this module uses are known.
    pub fn has(&self, encoder: &str) -> bool {
        self.encoders.contains(encoder)
    }

    /// Encoders found, including the graphics card ones (`h264_*`), which may be listed without
    /// the card being there.
    pub fn encoders(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.encoders.iter().copied()
    }
}

/// "ffmpeg version n9.1-2-g123 Copyright…" gives "9.1".
fn version_of(text: &str) -> Option<String> {
    let word = text.lines().next()?.strip_prefix("ffmpeg version ")?.split_whitespace().next()?;
    let number: String = word
        .trim_start_matches('n')
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    // Nightly builds are called "N-118193-g…" or by date.
    let dated = number.split('.').next().is_some_and(|n| n.len() > 3);
    if number.is_empty() || dated {
        return Some("development build".into());
    }
    Some(number.trim_end_matches('.').to_string())
}

/// Runs a short command and returns what it printed. Gives up after a few seconds.
fn run(path: &Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new(path);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    no_window(&mut command);
    let mut child = command.spawn().with_context(|| format!("Could not run {}", path.display()))?;
    let mut out = child.stdout.take().context("no output")?;
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = out.by_ref().take(4 << 20).read_to_end(&mut text);
        text
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{} does not answer.", path.display());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    ensure!(status.success(), "{} failed ({status}).", path.display());
    let text = reader.join().unwrap_or_default();
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// Keeps Windows from flashing a console window.
pub(super) fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = command;
}

/// What turns frames into a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    /// MP4 with H.264 and AAC, animated GIF and PNG sequences, with nothing to install.
    BuiltIn,
    /// All formats. Those the installed ffmpeg lacks an encoder for fall back to the above.
    Ffmpeg(Arc<Ffmpeg>),
}

impl Backend {
    /// The best available. The search takes a moment the first time (it starts ffmpeg twice),
    /// so call it from a worker; later calls answer from memory.
    ///
    /// `TOYBOX_FFMPEG` names a particular ffmpeg, or is `off` for the built-in encoder.
    pub fn detect() -> Backend {
        lock(&FOUND).get_or_insert_with(search).clone()
    }

    /// Looks again, for after the player installs ffmpeg.
    pub fn detect_again() -> Backend {
        let found = search();
        *lock(&FOUND) = Some(found.clone());
        found
    }

    /// For the export panel: "ffmpeg 9.1 with x264" or "Built-in encoder".
    pub fn description(&self) -> String {
        match self {
            Self::BuiltIn => "Built-in encoder".into(),
            Self::Ffmpeg(f) if f.has("libx264") => format!("ffmpeg {} with x264", f.version),
            Self::Ffmpeg(f) => format!("ffmpeg {}, built-in encoder for H.264", f.version),
        }
    }

    pub fn can_make(&self, format: VideoFormat) -> bool {
        match format {
            VideoFormat::Mp4H264 | VideoFormat::Gif | VideoFormat::PngSequence => true,
            _ => self.ffmpeg_for(format).is_some(),
        }
    }

    pub fn formats(&self) -> Vec<VideoFormat> {
        VideoFormat::ALL.into_iter().filter(|&f| self.can_make(f)).collect()
    }

    /// The ffmpeg to use for a format, if it is needed and able.
    pub(super) fn ffmpeg_for(&self, format: VideoFormat) -> Option<&Arc<Ffmpeg>> {
        let Self::Ffmpeg(f) = self else { return None };
        let able = match format {
            VideoFormat::Mp4H264 => f.has("libx264") && f.has("aac"),
            VideoFormat::Mp4H265 => f.has("libx265") && f.has("aac"),
            VideoFormat::MovProRes422 | VideoFormat::MovProRes4444 => {
                f.has("prores_ks") && f.has("pcm_s24le")
            }
            VideoFormat::WebmVp9 => f.has("libvpx-vp9") && (f.has("libopus") || f.has("libvorbis")),
            VideoFormat::Gif | VideoFormat::PngSequence => false,
        };
        able.then_some(f)
    }
}

static FOUND: Mutex<Option<Backend>> = Mutex::new(None);

fn search() -> Backend {
    let wish = std::env::var_os("TOYBOX_FFMPEG").filter(|v| !v.is_empty());
    if wish.as_ref().is_some_and(|v| v.eq_ignore_ascii_case("off")) {
        return Backend::BuiltIn;
    }
    if let Some(found) = wish.and_then(|path| Ffmpeg::probe(Path::new(&path)).ok()) {
        return Backend::Ffmpeg(Arc::new(found));
    }
    let mut best: Option<Ffmpeg> = None;
    let mut seen = BTreeSet::new();
    for path in places() {
        if !path.is_file() || !seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone())) {
            continue;
        }
        let Ok(found) = Ffmpeg::probe(&path) else { continue };
        // Some systems ship a reduced ffmpeg first on the path and a full one elsewhere.
        if found.has("libx264") {
            return Backend::Ffmpeg(Arc::new(found));
        }
        best.get_or_insert(found);
    }
    best.map_or(Backend::BuiltIn, |f| Backend::Ffmpeg(Arc::new(f)))
}

/// Where ffmpeg might be: beside the app, on the path, then the usual installers' folders,
/// which a program started from the desktop often does not have on its path.
fn places() -> Vec<PathBuf> {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut folders: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        folders.push(dir.join("ffmpeg"));
        folders.push(dir);
    }
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path));
    }
    if cfg!(windows) {
        let below = |var: &str, rest: &str| std::env::var_os(var).map(|v| PathBuf::from(v).join(rest));
        folders.extend(
            [
                below("SCOOP", "shims"),
                below("USERPROFILE", r"scoop\shims"),
                below("ProgramData", r"scoop\shims"),
                below("ChocolateyInstall", "bin"),
                below("ProgramData", r"chocolatey\bin"),
                below("LOCALAPPDATA", r"Microsoft\WinGet\Links"),
                below("ProgramFiles", r"ffmpeg\bin"),
                below("SystemDrive", r"\ffmpeg\bin"),
            ]
            .into_iter()
            .flatten(),
        );
    } else {
        let fixed = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/usr/bin", "/snap/bin"];
        folders.extend(fixed.map(PathBuf::from));
        folders.extend(std::env::home_dir().map(|h| h.join(".local/bin")));
    }
    folders.into_iter().map(|f| f.join(name)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version_lines() {
        let v = |s: &str| version_of(&format!("ffmpeg version {s} Copyright (c) 2000-2026")).unwrap();
        assert_eq!(v("n9.1"), "9.1");
        assert_eq!(v("7.1.1-essentials_build-www.example.org"), "7.1.1");
        assert_eq!(v("4.4.2-0ubuntu0.22.04.1"), "4.4.2");
        assert_eq!(v("N-118193-g5f38c82536"), "development build");
        assert_eq!(v("2026-02-01-git-abc"), "development build");
        assert!(version_of("something else").is_none());
    }

    #[test]
    fn built_in_offers_only_what_it_makes() {
        let formats = Backend::BuiltIn.formats();
        assert_eq!(formats, [VideoFormat::Mp4H264, VideoFormat::Gif, VideoFormat::PngSequence]);
        assert_eq!(Backend::BuiltIn.description(), "Built-in encoder");
    }

    #[test]
    fn a_program_that_is_not_ffmpeg_is_refused() {
        let exe = std::env::current_exe().unwrap();
        assert!(Ffmpeg::probe(&exe).is_err());
        assert!(Ffmpeg::probe(Path::new("/nowhere/ffmpeg")).is_err());
    }
}

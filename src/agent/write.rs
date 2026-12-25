//! The film as files: its settings, the project, and the video.

use super::cast::named;
use super::rpc::Reply;
use super::Director;
use crate::core::audio::load_film;
use crate::core::session::{EXTENSION, projects_dir};
use crate::core::{Jobs, Project, Session};
use crate::sections::film::titles;
use crate::stage::capture::Picture;
use crate::stage::record::{Recording, Sound};
use anyhow::{Context as _, Result, bail, ensure};
use film::Aspect;
use film::encode::{AudioSettings, Fps, Quality, VideoFormat, VideoSettings};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Longest one request waits. Clients give up on answers after a minute.
const LONGEST_WAIT: f32 = 50.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetFilm {
    #[serde(default)]
    new: bool,
    name: Option<String>,
    aspect: Option<String>,
    fps: Option<u32>,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    path: Option<PathBuf>,
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Open {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    path: Option<PathBuf>,
    #[serde(default)]
    overwrite: bool,
    format: Option<String>,
    /// Shorter side of the 16:9 frame of that name.
    size: Option<u32>,
    quality: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    wait: Option<f32>,
}

pub struct Writing {
    recording: Recording,
    /// The film as it was when the export began.
    project: Project,
    size: [u32; 2],
    oversample: u32,
    fps: u32,
    missing: Arc<Mutex<Vec<String>>>,
    metered: bool,
}

impl Director {
    pub fn set_film(&mut self, s: SetFilm) -> Result<Reply> {
        if s.new {
            self.stage.reset();
            self.project = Project { scenes: Vec::new(), ..Project::default() };
            self.path = None;
        }
        if let Some(n) = s.name {
            self.project.name = n;
        }
        let f = &mut self.project.film;
        if let Some(a) = s.aspect {
            f.aspect = named("aspect", &a, &Aspect::ALL, Aspect::label)?;
        }
        if let Some(n) = s.fps {
            ensure!((1..=120).contains(&n), "fps has to be between 1 and 120");
            f.fps = n;
        }
        f.open = s.fade_in.unwrap_or(f.open).clamp(0.0, 30.0);
        f.close = s.fade_out.unwrap_or(f.close).clamp(0.0, 30.0);
        self.outline()
    }

    /// Where to write: inside `dir` unless the path is a full one, never into the game, and never
    /// over another file unasked.
    fn target(&self, path: Option<PathBuf>, dir: PathBuf, ext: Option<&str>, overwrite: bool) -> Result<PathBuf> {
        self.target_named(path, dir, ext, overwrite, &self.project.name)
    }

    /// As `target`, with the name of what is written for when no path says.
    pub(super) fn target_named(&self, path: Option<PathBuf>, dir: PathBuf, ext: Option<&str>, overwrite: bool, name: &str) -> Result<PathBuf> {
        let name = || PathBuf::from(data::paths::safe_file_name(name));
        let mut p = dir.join(path.unwrap_or_else(name));
        if let Some(ext) = ext
            && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            p.as_mut_os_string().push(format!(".{ext}"));
        }
        ensure!(!p.components().any(|c| matches!(c, std::path::Component::ParentDir)), "give the path without ..");
        let parent = p.parent().context("that is not a place for a file")?;
        self.keep_out(parent)?;
        std::fs::create_dir_all(parent).with_context(|| format!("could not make {}", parent.display()))?;
        ensure!(overwrite || !p.exists(), "{} is there already; choose another name, or set overwrite if it may go", p.display());
        Ok(p)
    }

    /// Refuses a folder that is the game's, or inside it. Looked at before anything is made, through
    /// links, at the nearest folder there is.
    pub(super) fn keep_out(&self, dir: &Path) -> Result<()> {
        if let Some(game) = &self.lib.root {
            let full = |p: &Path| p.ancestors().find_map(|a| a.canonicalize().ok()).unwrap_or_else(|| p.to_path_buf());
            // The game in Android's packages has a path that is not on the disk.
            let real = game.canonicalize().unwrap_or_else(|_| game.clone());
            ensure!(!full(dir).starts_with(real) && !dir.starts_with(game), "the game's folder is never written to");
        }
        Ok(())
    }

    pub fn save(&mut self, s: Save) -> Result<Reply> {
        ensure!(!self.project.scenes.is_empty(), "there is nothing to save yet");
        // A film that was saved goes on in its file.
        let again = s.path.is_none() && self.path.is_some();
        let path = self.target(s.path.or_else(|| self.path.clone()), projects_dir(&self.prefs), Some(EXTENSION), s.overwrite || again)?;
        let mut p = self.project.clone();
        p.repair();
        p.name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        data::paths::save_json(&path, &p)?;
        self.project = p;
        self.path = Some(path.clone());
        Ok(format!("Saved {}. The person can open it in Sky Toybox and go on from there.", path.display()).into())
    }

    pub fn open(&mut self, o: Open) -> Result<Reply> {
        let mut s = Session::new(Project::default());
        s.open(&o.path)?;
        self.stage.reset();
        self.project = s.project.clone();
        self.path = s.path.clone();
        self.outline()
    }

    pub fn is_writing(&self) -> bool {
        self.writing.is_some()
    }

    pub fn progress(&self) -> String {
        let Some(w) = &self.writing else { return "nothing is being written".into() };
        let left = w.recording.left().map_or(String::new(), |s| format!(", about {:.0} s left", s.max(1.0)));
        format!("{:.0}%, frame {} of {}{left}", w.recording.fraction() * 100.0, w.recording.frame, w.recording.total)
    }

    pub fn export(&mut self, e: Export) -> Result<Reply> {
        let project = self.project.clone();
        ensure!(!project.film.is_empty(), "the film has no shots yet");
        let with_emotes = self.prefs.emote_sounds.then(|| crate::core::emote_sound::with_emote_sounds(&project.film, &mut self.lib));
        let film = with_emotes.as_ref().unwrap_or(&project.film);
        let format = match e.format.as_deref().unwrap_or("mp4") {
            "mp4" => VideoFormat::Mp4H264,
            "h265" => VideoFormat::Mp4H265,
            "webm" => VideoFormat::WebmVp9,
            "prores" => VideoFormat::MovProRes422,
            "gif" => VideoFormat::Gif,
            f => bail!("there is no format {f}; there are mp4, h265, webm, prores and gif"),
        };
        let quality = match e.quality.as_deref().unwrap_or("good") {
            "draft" => Quality::Draft,
            "good" => Quality::Good,
            "best" => Quality::Best,
            q => bail!("there is no quality {q}; there are draft, good and best"),
        };
        let short = e.size.unwrap_or(1080);
        ensure!((120..=2160).contains(&short), "size has to be between 120 and 2160");
        let path = self.target(e.path, self.prefs.exports(), Some(format.extension()), e.overwrite)?;
        let fps = if format == VideoFormat::Gif { film.fps.min(50) } else { film.fps }.max(1);
        let total = ((film.secs() * fps as f32).round() as u64).max(1);
        let size = film.aspect.pixels(short);
        let steps = crate::stage::steps::loudness(&self.prefs).filter(|_| crate::stage::steps::has_walkers(film) && self.lib.sounds.is_some());
        let heard = format.has_sound() && (steps.is_some() || film.sounds.iter().any(|t| !t.mute && !t.clips.is_empty()));
        let settings = VideoSettings { width: size[0], height: size[1], fps: Fps::whole(fps), quality, format, audio: heard.then(AudioSettings::default), ..Default::default() };
        let missing: Arc<Mutex<Vec<String>>> = Arc::default();
        let sound = heard.then(|| {
            let (film, pool, index, missing) = (film.clone(), self.pool.clone(), self.lib.sounds.clone(), missing.clone());
            let (grounds, feet) = (crate::stage::steps::grounds(&project), self.lib.feet.clone());
            let secs = total as f64 / f64::from(fps);
            Box::new(move || {
                let film = crate::stage::steps::heard(&film, steps, &grounds, &feet, index.as_deref());
                let (mix, bad) = load_film(&film, &pool, index.as_deref(), &Default::default())?;
                if let Ok(mut m) = missing.lock() {
                    *m = bad;
                }
                Ok(mix.render_secs(0.0, secs))
            }) as Sound
        });
        self.stage.film_rewind();
        self.written = None;
        self.writing = Some(Writing {
            recording: Recording::start(&self.ctx, &mut self.jobs, &path, settings, total, sound),
            size,
            oversample: if quality == Quality::Draft { 1 } else { 2 },
            fps,
            missing,
            metered: std::mem::replace(&mut self.stage.render.level.meter_captures, true),
            project,
        });
        Ok(format!("Writing {} at {}x{}, {total} frames. Ask export_status how it goes.", path.display(), size[0], size[1]).into())
    }

    /// Draws some frames of the video that is being written.
    pub fn write_on(&mut self) {
        let Some(mut w) = self.writing.take() else { return };
        self.fresh_text();
        let film = w.project.film.clone();
        let Self { ctx, gpu, lib, stage, jobs, .. } = self;
        let mut loading = Jobs::default();
        let done = w.recording.step(ctx, jobs, |n| {
            let t = n as f32 / w.fps as f32;
            if !stage.film_ready(gpu, lib, &mut w.project, &film, t, ctx, &mut loading) {
                return Ok(None);
            }
            let dt = if n == 0 { 0.0 } else { 1.0 / w.fps as f32 };
            let layers = stage.film_at(gpu, lib, &w.project, &film, t, dt, None);
            let px = stage.film_picture(gpu, lib, &w.project, &layers, Picture { oversample: w.oversample, ..Picture::new(w.size[0], w.size[1]) })?;
            Ok(Some(titles::burn(ctx, &film, t, w.size[0], w.size[1], px)))
        });
        let Some(done) = done else {
            if w.recording.frame >= w.recording.total || stage.set().loading().is_some() {
                // The rest happens on other threads.
                std::thread::sleep(Duration::from_millis(5));
            }
            self.writing = Some(w);
            return;
        };
        stage.render.level.meter_captures = w.metered;
        self.written = Some(match done {
            Ok(f) => {
                let mut t = format!("Saved {}, {:.1} MB, {:.1} s.", f.path.display(), f.bytes as f64 / 1e6, w.recording.total as f64 / f64::from(w.fps));
                for m in w.missing.lock().map(|m| m.clone()).unwrap_or_default() {
                    t.push_str(&format!("\nLeft out a sound. {m}"));
                }
                Ok(t)
            }
            Err(e) => Err(format!("the film was not saved: {e:#}")),
        });
    }

    pub fn export_status(&mut self, s: Status) -> Result<Reply> {
        let start = Instant::now();
        let wait = s.wait.unwrap_or(0.0).clamp(0.0, LONGEST_WAIT);
        while self.is_writing() && start.elapsed().as_secs_f32() < wait {
            self.write_on();
        }
        if self.is_writing() {
            return Ok(format!("Still writing: {}.", self.progress()).into());
        }
        match &self.written {
            Some(Ok(t)) => Ok(t.clone().into()),
            Some(Err(e)) => bail!("{e}"),
            None => bail!("no export was started"),
        }
    }

    pub fn export_stop(&mut self) -> Result<Reply> {
        let mut w = self.writing.take().context("no export is running")?;
        w.recording.cancel();
        self.stage.render.level.meter_captures = w.metered;
        Ok("Stopped, and removed the unfinished file.".to_owned().into())
    }

    /// The client left. A video that is being written is finished first: the agent asked for it,
    /// and nobody is there to ask again.
    pub fn close(&mut self) {
        while self.is_writing() {
            self.write_on();
        }
        if let Some(Err(e)) = &self.written {
            eprintln!("{e}");
        }
    }
}

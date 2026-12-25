//! Writes the film to a video file: every frame drawn anew at full size, with sound.

use super::{Film, titles};
use crate::core::pick::{self, Pick};
use crate::core::{Cx, Jobs, Project, audio};
use crate::stage::Stage;
use crate::stage::capture::Picture;
use crate::stage::record::{Formats, Recording, Sound};
use egui::{Align, Layout, TextureOptions};
use serde::{Deserialize, Serialize};
use film::Aspect;
use film::encode::{AudioSettings, Fps, Quality, VideoFormat, VideoSettings};
use ui::icon::{Icon, icon_button, primary_button};
use ui::theme::{Type, space};
use ui::widgets::{hint, property, property_with, segmented, toggle_row};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// How films are written, remembered between sessions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilmOutput {
    pub(super) format: VideoFormat,
    /// Shorter side of the 16:9 frame of that name, in pixels.
    pub(super) short: u32,
    quality: Quality,
    sound: bool,
}

impl Default for FilmOutput {
    fn default() -> Self {
        Self { format: VideoFormat::Mp4H264, short: 1080, quality: Quality::Good, sound: true }
    }
}

struct Running {
    recording: Recording,
    /// The film as it was when the export began.
    project: Project,
    size: [u32; 2],
    oversample: u32,
    fps: u32,
    /// Sounds that could not be used, told at the end.
    missing: Arc<Mutex<Vec<String>>>,
    jobs: Jobs,
    /// Whether level pictures chose their own exposure before.
    metered: bool,
    /// The last frame, small, to show how it is coming along.
    peek: Option<egui::TextureHandle>,
}

/// What a preview frame was made for: if any of it changes, the picture is no longer what the
/// file would hold.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Made {
    aspect: Aspect,
    short: u32,
    quality: Quality,
    /// The playhead, in frames.
    frame: u32,
}

#[derive(Default)]
pub struct Export {
    pub open: bool,
    /// One frame drawn as the file will have it, to look at before writing it all.
    pub(super) preview: Option<(Made, egui::TextureHandle)>,
    formats: Formats,
    pick: Option<Pick>,
    /// Where to write, once that is chosen.
    pub(super) target: Option<PathBuf>,
    running: Option<Running>,
}

/// Ready choices for where a film is going: shape, format and size in one click.
const PRESETS: [(&str, &str, (Aspect, VideoFormat, u32)); 4] = [
    ("Online", "Widescreen MP4 at 1080: for video sites", (Aspect::Wide, VideoFormat::Mp4H264, 1080)),
    ("Phone", "Upright MP4 at 1080: for stories and short videos", (Aspect::Portrait, VideoFormat::Mp4H264, 1080)),
    ("Square", "Square MP4 at 1080: for feeds", (Aspect::Square, VideoFormat::Mp4H264, 1080)),
    ("Animation", "Small widescreen GIF at 480, without sound", (Aspect::Wide, VideoFormat::Gif, 480)),
];

/// Frames per second the file gets. GIF players round anything faster than 50.
fn rate(format: VideoFormat, film: u32) -> u32 {
    if format == VideoFormat::Gif { film.min(50) } else { film }.max(1)
}

impl Export {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Starts writing to `path`.
    fn begin(&mut self, cx: &mut Cx, stage: &mut Stage, mut path: PathBuf) {
        let s = cx.prefs.film.clone();
        if !s.format.is_folder() && path.extension().is_none_or(|e| !e.eq_ignore_ascii_case(s.format.extension())) {
            path.as_mut_os_string().push(format!(".{}", s.format.extension()));
        }
        let project = cx.session.project.clone();
        // The emotes' own sounds go into the file with the rest.
        let with_emotes = cx.prefs.emote_sounds.then(|| crate::core::emote_sound::with_emote_sounds(&project.film, cx.lib));
        let film = with_emotes.as_ref().unwrap_or(&project.film);
        let fps = rate(s.format, film.fps);
        let total = ((film.secs() * fps as f32).round() as u64).max(1);
        let size = film.aspect.pixels(s.short);
        let steps = crate::stage::steps::loudness(cx.prefs).filter(|_| crate::stage::steps::has_walkers(film) && cx.lib.sounds.is_some());
        let heard = s.sound && s.format.has_sound() && (steps.is_some() || film.sounds.iter().any(|t| !t.mute && !t.clips.is_empty()));
        let settings = VideoSettings {
            width: size[0],
            height: size[1],
            fps: Fps::whole(fps),
            quality: s.quality,
            format: s.format,
            audio: heard.then(AudioSettings::default),
            ..Default::default()
        };
        let missing: Arc<Mutex<Vec<String>>> = Arc::default();
        let sound = heard.then(|| {
            let (film, pool, index, missing) = (film.clone(), Arc::clone(&cx.audio.pool), cx.lib.sounds.clone(), Arc::clone(&missing));
            let (grounds, feet) = (crate::stage::steps::grounds(&project), cx.lib.feet.clone());
            let secs = total as f64 / f64::from(fps);
            Box::new(move || {
                let film = crate::stage::steps::heard(&film, steps, &grounds, &feet, index.as_deref());
                let (mix, bad) = audio::load_film(&film, &pool, index.as_deref(), &Default::default())?;
                if let Ok(mut m) = missing.lock() {
                    *m = bad;
                }
                Ok(mix.render_secs(0.0, secs))
            }) as Sound
        });
        stage.film_rewind();
        self.open = false;
        self.running = Some(Running {
            recording: Recording::start(cx.ctx, cx.jobs, &path, settings, total, sound),
            size,
            oversample: if s.quality == Quality::Draft { 1 } else { 2 },
            fps,
            missing,
            jobs: Jobs::default(),
            metered: std::mem::replace(&mut stage.render.level.meter_captures, true),
            peek: None,
            project,
        });
    }

    /// Draws some frames. True when the export has ended.
    fn work(&mut self, cx: &mut Cx, stage: &mut Stage) -> bool {
        let Some(Running { recording, project, size, oversample, fps, missing, jobs, metered, peek }) = &mut self.running else { return false };
        let Cx { ctx, gpu, lib, jobs: shown, .. } = cx;
        let (ctx, gpu) = (*ctx, *gpu);
        let film = project.film.clone();
        let mut last = None;
        let done = recording.step(ctx, shown, |n| {
            let t = n as f32 / *fps as f32;
            if !stage.film_ready(gpu, lib, project, &film, t, ctx, jobs) {
                return Ok(None);
            }
            let dt = if n == 0 { 0.0 } else { 1.0 / *fps as f32 };
            let layers = stage.film_at(gpu, lib, project, &film, t, dt, None);
            let px = stage.film_picture(gpu, lib, project, &layers, Picture { oversample: *oversample, ..Picture::new(size[0], size[1]) })?;
            let px = titles::burn(ctx, &film, t, size[0], size[1], px);
            if last.is_none() {
                last = Some(small(&px, *size));
            }
            Ok(Some(px))
        });
        if let Some(image) = last {
            match peek {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => *peek = Some(ctx.load_texture("export-peek", image, TextureOptions::LINEAR)),
            }
        }
        let Some(done) = done else { return false };
        stage.render.level.meter_captures = *metered;
        match done {
            Ok(f) => {
                for n in &f.notes {
                    cx.notes.info(n.clone());
                }
                for m in missing.lock().map(|m| m.clone()).unwrap_or_default() {
                    cx.notes.error(format!("Left out a sound. {m}"));
                }
                let size = f.bytes as f64 / 1e6;
                cx.notes.saved(format!("Saved {}, {size:.1} MB", f.path.file_name().unwrap_or_default().to_string_lossy()), f.path);
            }
            Err(e) => cx.notes.error(format!("The film was not saved: {e:#}")),
        }
        self.running = None;
        true
    }

    fn stop(&mut self, cx: &mut Cx, stage: &mut Stage) {
        if let Some(mut r) = self.running.take() {
            r.recording.cancel();
            stage.render.level.meter_captures = r.metered;
            cx.notes.info("The export was stopped");
        }
    }
}

/// A frame made small enough to show beside the progress.
fn small(px: &[u8], [w, h]: [u32; 2]) -> egui::ColorImage {
    let k = (w.max(h) / 420).max(1);
    let (sw, sh) = ((w / k).max(1), (h / k).max(1));
    let mut out = Vec::with_capacity((sw * sh) as usize);
    for y in 0..sh {
        for x in 0..sw {
            let mut sum = [0u32; 3];
            for (dx, dy) in (0..k).flat_map(|dy| (0..k).map(move |dx| (dx, dy))) {
                let i = ((y * k + dy) * w + x * k + dx) as usize * 4;
                for c in 0..3 {
                    sum[c] += u32::from(px[i + c]);
                }
            }
            let [r, g, b] = sum.map(|v| (v / (k * k)) as u8);
            out.push(egui::Color32::from_rgb(r, g, b));
        }
    }
    egui::ColorImage::new([sw as usize, sh as usize], out)
}

impl Film {
    /// The export dialog, and its progress once it runs.
    pub(super) fn export_window(&mut self, cx: &mut Cx, stage: &mut Stage) {
        if let Some(to) = pick::chosen(&mut self.export.pick).or_else(|| self.export.target.take()) {
            self.pause(cx);
            self.export.begin(cx, stage, to);
        }
        if self.export.is_running() {
            if self.export.work(cx, stage) {
                self.drawn = None;
                return;
            }
            self.progress(cx, stage);
            return;
        }
        if !self.export.open {
            return;
        }
        self.export.formats.look(cx.ctx, cx.jobs);
        let mut go = false;
        let mut preset = None;
        let mut show = false;
        let made = {
            let (film, s) = (&cx.session.project.film, &cx.prefs.film);
            Made { aspect: film.aspect, short: s.short, quality: s.quality, frame: (self.at * film.fps.max(1) as f32).round() as u32 }
        };
        let film = &cx.session.project.film;
        let s = &mut cx.prefs.film;
        let m = ui::form::dialog(cx.ctx, "export-film", 440.0, |ui| {
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Export the film"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Close  Esc").clicked() {
                        self.export.open = false;
                    }
                });
            });
            ui.add_space(space::S);
            property_with(ui, "Quick choices", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (name, tip, choice) in PRESETS {
                        if ui.button(name).on_hover_text(tip).clicked() {
                            preset = Some(choice);
                        }
                    }
                });
            });
            self.export.formats.row(ui, &mut s.format);
            property_with(ui, "Size", |ui| segmented(ui, &mut s.short, &[(480, "480"), (720, "720"), (1080, "1080"), (1440, "1440"), (2160, "4K")]));
            if s.format.has_quality() {
                property_with(ui, "Quality", |ui| segmented(ui, &mut s.quality, &[(Quality::Draft, "Draft"), (Quality::Good, "Good"), (Quality::Best, "Best")]));
            }
            let fps = rate(s.format, film.fps);
            let [w, h] = film.aspect.pixels(s.short);
            let heard = film.sounds.iter().any(|t| !t.mute && !t.clips.is_empty());
            if heard && s.format.has_sound() {
                toggle_row(ui, "With sound", &mut s.sound);
            }
            ui.add_space(space::S);
            match &self.export.preview {
                Some((was, t)) if *was == made => {
                    let k = ui.available_width().min(416.0) / t.size_vec2().x;
                    ui.vertical_centered(|ui| ui.add(egui::Image::new(t).fit_to_exact_size(t.size_vec2() * k).corner_radius(3.0)));
                    ui.add_space(space::XS);
                    hint(ui, "The frame at the playhead, as the file will have it.");
                }
                _ => {
                    if ui.button("Preview this frame").on_hover_text("Draws the frame at the playhead with these choices: the same size, quality, grade and titles as the file").clicked() {
                        show = true;
                    }
                }
            }
            ui.add_space(space::S);
            property(ui, "Picture", format!("{w} \u{d7} {h}, {fps} frames a second"));
            property(ui, "Length", format!("{}, {} frames", super::timeline::timecode(film.secs(), film.fps), (film.secs() * fps as f32).round()));
            property(ui, "Made with", self.export.formats.made_by());
            ui.add_space(space::XS);
            if heard && !s.format.has_sound() {
                hint(ui, format!("{} has no sound.", s.format.label()));
            }
            if phone::HERE {
                hint(ui, "Films are written by the app itself as MP4, GIF or pictures.");
            } else if self.export.formats.only_built_in() {
                hint(ui, "ffmpeg was not found, so films are written by the app itself as MP4, GIF or pictures. Install ffmpeg for H.265, ProRes and WebM.");
            }
            ui.add_space(space::M);
            let ready = self.export.pick.is_none() && !self.export.formats.all().is_empty();
            ui.add_enabled_ui(ready, |ui| go = primary_button(ui, Icon::Export, "Choose where to save").clicked());
        });
        if m.should_close() {
            self.export.open = false;
        }
        if show {
            self.preview_frame(cx, stage, made);
        }
        if let Some((aspect, format, short)) = preset {
            cx.session.project.film.aspect = aspect;
            (cx.prefs.film.format, cx.prefs.film.short) = (format, short);
        }
        if go {
            self.export.open = false;
            let f = cx.prefs.film.format;
            let dir = cx.prefs.exports();
            let _ = std::fs::create_dir_all(&dir);
            let name = data::paths::safe_file_name(&cx.session.title());
            let filter: Option<pick::Filter> = match f {
                VideoFormat::Mp4H264 | VideoFormat::Mp4H265 => Some(("MP4 video", &["mp4"])),
                VideoFormat::MovProRes422 | VideoFormat::MovProRes4444 => Some(("QuickTime video", &["mov"])),
                VideoFormat::WebmVp9 => Some(("WebM video", &["webm"])),
                VideoFormat::Gif => Some(("Animated GIF", &["gif"])),
                VideoFormat::PngSequence => None,
            };
            let file = if f.is_folder() { name } else { format!("{name}.{}", f.extension()) };
            self.export.pick = Some(Pick::save(cx.ctx, &dir.join(file), "Export the film", filter));
        }
    }

    /// Draws the frame at the playhead the way an export would, small enough to look at.
    fn preview_frame(&mut self, cx: &mut Cx, stage: &mut Stage, made: Made) {
        let Cx { ctx, gpu, lib, jobs, session, .. } = cx;
        let (ctx, gpu) = (*ctx, *gpu);
        let film = session.project.film.clone();
        let t = (made.frame as f32 / film.fps.max(1) as f32).min(film.secs());
        if !stage.film_ready(gpu, lib, &mut session.project, &film, t, ctx, jobs) {
            cx.notes.info("A level is still loading. Try again in a moment");
            ctx.request_repaint();
            return;
        }
        let size = film.aspect.pixels(made.short);
        stage.film_replay(gpu, lib, &session.project, &film, t);
        let layers = stage.film_at(gpu, lib, &session.project, &film, t, 0.0, None);
        let metered = std::mem::replace(&mut stage.render.level.meter_captures, true);
        let oversample = if made.quality == Quality::Draft { 1 } else { 2 };
        let px = stage.film_picture(gpu, lib, &session.project, &layers, Picture { oversample, ..Picture::new(size[0], size[1]) });
        stage.render.level.meter_captures = metered;
        stage.film_rewind();
        self.drawn = None;
        match px {
            Ok(px) => {
                let image = small(&titles::burn(ctx, &film, t, size[0], size[1], px), size);
                let texture = ctx.load_texture("export-preview", image, TextureOptions::LINEAR);
                self.export.preview = Some((made, texture));
            }
            Err(e) => cx.notes.error(format!("The frame could not be drawn: {e:#}")),
        }
    }

    fn progress(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let Some(r) = &self.export.running else { return };
        let mut stop = false;
        ui::form::dialog(cx.ctx, "exporting-film", 420.0, |ui| {
            if let Some(t) = &r.peek {
                let s = t.size_vec2();
                let k = (ui.available_width() / s.x).min(300.0 / s.y);
                ui.vertical_centered(|ui| ui.add(egui::Image::new(t).fit_to_exact_size(s * k).corner_radius(3.0)));
                ui.add_space(space::M);
            } else {
                ui.add_space(space::XS);
            }
            stop = crate::sections::studio::capture::progress(ui, &r.recording);
            let waits = r.recording.frame < r.recording.total && stage.set().loading().is_some();
            if waits {
                hint(ui, "Waiting for a level to load");
            }
        });
        if stop {
            self.export.stop(cx, stage);
            self.drawn = None;
        }
        cx.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_are_small_and_keep_their_colour() {
        let px: Vec<u8> = (0..1920 * 1080).flat_map(|i| if i % 1920 < 960 { [200, 0, 0, 255] } else { [0, 0, 200, 255] }).collect();
        let s = small(&px, [1920, 1080]);
        assert_eq!(s.size, [480, 270]);
        assert_eq!((s.pixels[0].r(), s.pixels[479].b()), (200, 200));
        assert_eq!((rate(VideoFormat::Gif, 60), rate(VideoFormat::Mp4H264, 60)), (50, 60));
    }
}

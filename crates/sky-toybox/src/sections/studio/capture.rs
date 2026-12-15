//! Pictures and short recordings of the view.

use super::{card, playback};
use crate::core::jobs::{Job, take};
use crate::core::pixels::{copy_image_to_clipboard, frame_rect, rect_to_ndc, unique_capture_stem, write_png};
use crate::core::{Cx, Project};
use crate::stage::capture::Picture;
use crate::stage::clips;
use crate::stage::record::Recording;
use crate::stage::{KidShow, Show, Stage};
use egui::{Color32, Rect, Stroke, vec2};
use serde::{Deserialize, Serialize};
use sky_film::encode::{Backend, Fps, Quality, VideoFormat, VideoSettings};
use sky_ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{ValueFormat, hint, progress_bar, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Shape {
    /// The whole view as it is.
    #[default]
    View,
    Square,
    Classic,
    Photo,
    Wide,
    Feed,
    Upright,
}

impl Shape {
    const ALL: [(Shape, &'static str); 7] = [
        (Self::View, "As the view"),
        (Self::Square, "1:1"),
        (Self::Classic, "4:3"),
        (Self::Photo, "3:2"),
        (Self::Wide, "16:9"),
        (Self::Feed, "4:5"),
        (Self::Upright, "9:16"),
    ];

    fn ratio(self) -> Option<f32> {
        Some(match self {
            Self::View => return None,
            Self::Square => 1.0,
            Self::Classic => 4.0 / 3.0,
            Self::Photo => 1.5,
            Self::Wide => 16.0 / 9.0,
            Self::Feed => 0.8,
            Self::Upright => 9.0 / 16.0,
        })
    }
}

/// Remembered between sessions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    shape: Shape,
    /// Longer side of a picture, in pixels.
    long: u32,
    clear: bool,
    only_kids: bool,
    thirds: bool,
    copy: bool,
    format: VideoFormat,
    /// Shorter side of a recording, in pixels.
    short: u32,
    fps: u32,
    /// Seconds; 0 records one round of the emote.
    secs: f32,
    circle: bool,
    quality: Quality,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            shape: Shape::View,
            long: 2560,
            clear: false,
            only_kids: false,
            thirds: false,
            copy: false,
            format: VideoFormat::Mp4H264,
            short: 720,
            fps: 30,
            secs: 0.0,
            circle: false,
            quality: Quality::Good,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Want {
    File,
    Copy,
    Card,
    Record,
}

struct Running {
    recording: Recording,
    project: Project,
    show: Show,
    picture: Picture,
    secs: f32,
    circle: bool,
}

#[derive(Default)]
pub struct Capture {
    want: Option<Want>,
    saving: Option<Job<PathBuf>>,
    clipboard: Option<arboard::Clipboard>,
    running: Option<Running>,
    formats: Option<(Vec<VideoFormat>, String)>,
    finding: Option<Job<Backend>>,
}

/// An even size of aspect `a` whose longer (or shorter) side is `side`.
fn fit(a: f32, side: u32, longer: bool) -> [u32; 2] {
    let even = |v: f32| ((v / 2.0).round() as u32 * 2).clamp(16, crate::core::pixels::MAX_OUTPUT_PX);
    let s = side as f32;
    if (a >= 1.0) == longer { [even(s), even(s / a)] } else { [even(s * a), even(s)] }
}

impl Capture {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if let Some(r) = &mut self.running {
            let mut stop = false;
            egui::Frame::new().inner_margin(egui::Margin::same(space::M as i8)).show(ui, |ui| stop = progress(ui, &r.recording));
            if stop {
                r.recording.cancel();
                self.running = None;
                cx.notes.info("Recording stopped");
            }
            return;
        }
        self.look_for_formats(cx);
        scroll_body(ui, "capture", |ui| {
            let s = &mut cx.prefs.capture;
            property_with(ui, "Shape", |ui| {
                egui::ComboBox::from_id_salt("shape").width(ui.available_width()).selected_text(Shape::ALL.iter().find(|x| x.0 == s.shape).map_or("", |x| x.1)).show_ui(ui, |ui| {
                    for (v, name) in Shape::ALL {
                        ui.selectable_value(&mut s.shape, v, name);
                    }
                });
            });
            toggle_row(ui, "Guide lines at thirds", &mut s.thirds);
            toggle_row(ui, "See-through background", &mut s.clear);
            toggle_row(ui, "Only the kids", &mut s.only_kids);

            section_label(ui, "Picture");
            property_with(ui, "Size", |ui| {
                segmented(ui, &mut s.long, &[(1280, "S"), (1920, "HD"), (2560, "2K"), (3840, "4K"), (7680, "8K")]);
            });
            toggle_row(ui, "Also copy to the clipboard", &mut s.copy);
            ui.add_space(space::XS);
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, Icon::Camera, "Take a picture").clicked() {
                    self.want = Some(Want::File);
                }
                if icon_button(ui, Icon::Copy, "Copy the picture without saving it").clicked() {
                    self.want = Some(Want::Copy);
                }
                if icon_text_button(ui, Icon::List, "Outfit card").on_hover_text("The kid with a list of everything it wears and its dyes").clicked() {
                    self.want = Some(Want::Card);
                }
            });

            section_label(ui, "Recording");
            let kid = cx.session.project.kid().cloned();
            let round = kid.map_or(0.0, |k| playback::round_secs(&k, cx.lib));
            let mut whole = s.secs <= 0.0;
            property_with(ui, "Length", |ui| {
                if segmented(ui, &mut whole, &[(true, "One round"), (false, "Seconds")]) {
                    s.secs = if whole { 0.0 } else if round > 0.5 { round } else { 4.0 };
                }
            });
            if whole {
                hint(ui, if round > 0.0 { format!("The emote takes {round:.1} s and loops without a jump.") } else { "The kid stands still, so this records 4 s of wind.".into() });
            } else {
                slider_row(ui, "Seconds", &mut s.secs, 0.5..=30.0, 4.0, ValueFormat::unit(1, " s"));
            }
            toggle_row(ui, "Circle the camera once around", &mut s.circle);
            let (formats, by) = self.formats.as_ref().map_or((&[][..], ""), |(f, b)| (f.as_slice(), b.as_str()));
            if !formats.is_empty() && !formats.contains(&s.format) {
                s.format = VideoFormat::Mp4H264;
            }
            property_with(ui, "Format", |ui| {
                egui::ComboBox::from_id_salt("video-format").width(ui.available_width()).selected_text(s.format.label()).show_ui(ui, |ui| {
                    for &f in formats {
                        ui.selectable_value(&mut s.format, f, f.label());
                    }
                });
            });
            property_with(ui, "Size", |ui| {
                segmented(ui, &mut s.short, &[(480, "480"), (720, "720"), (1080, "1080"), (1440, "1440"), (2160, "4K")]);
            });
            property_with(ui, "Frames a second", |ui| {
                segmented(ui, &mut s.fps, &[(15, "15"), (24, "24"), (30, "30"), (50, "50"), (60, "60")]);
            });
            if s.format == VideoFormat::Gif && s.fps > 50 {
                s.fps = 50;
            }
            if s.format.has_quality() {
                property_with(ui, "Quality", |ui| {
                    segmented(ui, &mut s.quality, &[(Quality::Draft, "Draft"), (Quality::Good, "Good"), (Quality::Best, "Best")]);
                });
            }
            if s.clear && !s.format.has_alpha() {
                hint(ui, format!("{} cannot be see-through, so the recording keeps the background.", s.format.label()));
            }
            ui.add_space(space::XS);
            if icon_text_button(ui, Icon::Video, "Record").clicked() {
                self.want = Some(Want::Record);
            }
            if !by.is_empty() {
                hint(ui, format!("Made with: {by}. Without sound; Film adds music and cuts."));
            }
            ui.add_space(space::S);
            let folder = cx.prefs.exports();
            hint(ui, format!("Saved to {}", folder.display()));
        });
    }

    fn look_for_formats(&mut self, cx: &mut Cx) {
        if self.formats.is_some() {
            return;
        }
        match take(&mut self.finding) {
            Some(Ok(b)) => self.formats = Some((b.formats(), b.description())),
            Some(Err(_)) => self.formats = Some((Backend::BuiltIn.formats(), Backend::BuiltIn.description())),
            None if self.finding.is_none() => self.finding = Some(Job::start(cx.jobs, cx.ctx, "Looking for video encoders", |_| Ok(Backend::detect()))),
            None => {}
        }
    }

    /// Takes a picture as soon as the next frame is drawn.
    pub fn shoot(&mut self) {
        self.want = Some(Want::File);
    }

    /// The frame being recorded, to show in place of the live view.
    pub fn frozen(&self, project: &Project) -> Option<(u64, Show)> {
        self.running.as_ref().map(|r| (project.open, r.show.clone()))
    }

    /// Shades what the picture leaves out.
    pub fn draw_frame(&self, ui: &egui::Ui, area: Rect, s: &CaptureSettings) {
        let frame = frame_rect(area, s.shape.ratio());
        let p = ui.painter_at(area);
        let shade = Color32::from_black_alpha(130);
        for r in [
            Rect::from_min_max(area.min, egui::pos2(area.right(), frame.top())),
            Rect::from_min_max(egui::pos2(area.left(), frame.bottom()), area.max),
            Rect::from_min_max(egui::pos2(area.left(), frame.top()), frame.left_bottom()),
            Rect::from_min_max(frame.right_top(), egui::pos2(area.right(), frame.bottom())),
        ] {
            if r.is_positive() {
                p.rect_filled(r, 0.0, shade);
            }
        }
        if s.shape != Shape::View {
            p.rect_stroke(frame, 0.0, Stroke::new(1.0, Color32::from_white_alpha(150)), egui::StrokeKind::Outside);
        }
        if s.thirds {
            let line = Stroke::new(1.0, Color32::from_white_alpha(70));
            for k in [1.0 / 3.0, 2.0 / 3.0] {
                p.vline(egui::lerp(frame.x_range(), k), frame.y_range(), line);
                p.hline(frame.x_range(), egui::lerp(frame.y_range(), k), line);
            }
        }
    }

    /// Does what was asked, with what the view showed. Call after drawing the view.
    pub fn work(&mut self, cx: &mut Cx, stage: &mut Stage, area: Rect, show: Option<&Show>) {
        if let Some(done) = take(&mut self.saving) {
            match done {
                Ok(f) => cx.notes.saved(format!("Saved {}", f.file_name().unwrap_or_default().to_string_lossy()), f),
                Err(e) => cx.notes.error(format!("The picture was not saved: {e:#}")),
            }
        }
        self.record(cx, stage);
        let (Some(want), Some(show)) = (self.want, show) else { return };
        self.want = None;
        if cx.lib.outfits.is_none() {
            return;
        }
        let s = cx.prefs.capture.clone();
        let frame = frame_rect(area, s.shape.ratio());
        let (lo, hi) = rect_to_ndc(area, frame);
        let window = (s.shape != Shape::View).then_some((area.aspect_ratio(), lo, hi));
        let aspect = frame.aspect_ratio();
        let mut show = show.clone();
        (show.transparent, show.bare) = (s.clear, s.only_kids);
        if want == Want::Record {
            self.begin(cx, stage, &s, show, window, aspect);
            return;
        }
        let size = if want == Want::Card { [((card::HEIGHT as f32 * aspect).round() as u32).clamp(400, 2400), card::HEIGHT] } else { fit(aspect, s.long, true) };
        let window = if want == Want::Card { Some((area.aspect_ratio(), lo, hi)) } else { window };
        if want == Want::Card {
            show.transparent = false;
        }
        let project = &cx.session.project;
        let px = match stage.picture(cx.gpu, cx.lib, project, project.scene(), &show, Picture { window, ..Picture::new(size[0], size[1]) }) {
            Ok(px) => px,
            Err(e) => return cx.notes.error(format!("The picture could not be made: {e:#}")),
        };
        let (mut w, mut h, mut px) = (size[0], size[1], px);
        if want == Want::Card {
            let Some(kid) = project.kid().cloned() else { return };
            (w, h, px) = card::compose(cx.ctx, cx.lib, &kid, w, &px);
        }
        if want == Want::Copy || s.copy {
            match copy_image_to_clipboard(&mut self.clipboard, w, h, &px) {
                Ok(()) if want == Want::Copy => cx.notes.info("Copied the picture"),
                Ok(()) => {}
                Err(e) => cx.notes.error(format!("{e:#}")),
            }
        }
        if want == Want::Copy {
            return;
        }
        let name = project.kid().map_or("Sky", |k| k.name.as_str());
        let prefix = sky_data::paths::safe_file_name(&if want == Want::Card { format!("{name} outfit") } else { name.to_owned() });
        let file = unique_capture_stem(&cx.prefs.exports(), &prefix).with_extension("png");
        self.saving = Some(Job::start(cx.jobs, cx.ctx, "Saving the picture", move |_| {
            std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
            write_png(&file, w, h, &px)?;
            Ok(file)
        }));
    }

    fn begin(&mut self, cx: &mut Cx, stage: &mut Stage, s: &CaptureSettings, mut show: Show, window: Option<(f32, [f32; 2], [f32; 2])>, aspect: f32) {
        let project = cx.session.project.clone();
        let round = project.kid().map_or(0.0, |k| playback::round_secs(k, cx.lib));
        let secs = if s.secs > 0.0 { s.secs } else if round > 0.1 { round } else { 4.0 };
        let total = ((secs * s.fps as f32).round() as u64).max(1);
        show.transparent &= s.format.has_alpha();
        let size = fit(aspect, s.short, false);
        let settings = VideoSettings {
            width: size[0],
            height: size[1],
            fps: Fps::whole(s.fps),
            quality: s.quality,
            format: s.format,
            audio: None,
            ..Default::default()
        };
        let name = project.kid().map_or("Sky", |k| k.name.as_str());
        let what = project.kid().map_or("", |k| k.play.label.as_str());
        let prefix = sky_data::paths::safe_file_name(format!("{name} {what}").trim());
        let mut file = unique_capture_stem(&cx.prefs.exports(), &prefix);
        if !s.format.is_folder() {
            file.set_extension(s.format.extension());
        }
        for k in &project.scene().kids {
            stage.settle_wind(k.id, &project.scene().wind, Some(secs));
        }
        self.running = Some(Running {
            recording: Recording::start(cx.ctx, cx.jobs, &file, settings, total, None),
            picture: Picture { window, ..Picture::new(size[0], size[1]) },
            project,
            show,
            secs,
            circle: s.circle,
        });
    }

    fn record(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let Some(r) = &mut self.running else { return };
        let Running { recording, project, show, picture, secs, circle } = r;
        let (gpu, lib, total) = (cx.gpu, &mut *cx.lib, recording.total);
        let start = show.camera.yaw;
        let done = recording.step(cx.ctx, cx.jobs, |n| {
            let scene = project.scene();
            let at = n as f32 / total as f32;
            let mut now = show.clone();
            if *circle {
                now.camera.yaw = start + at * std::f32::consts::TAU;
            }
            now.time = show.time + at * *secs;
            now.kids = scene.kids.iter().map(|k| moment(stage, lib, k, scene, at * *secs, if n == 0 { 0.0 } else { *secs / total as f32 })).collect();
            stage.picture(gpu, lib, project, scene, &now, *picture)
        });
        let Some(done) = done else { return };
        let scene = cx.session.project.scene();
        for k in &scene.kids {
            stage.settle_wind(k.id, &scene.wind, None);
        }
        self.running = None;
        match done {
            Ok(f) => {
                for n in &f.notes {
                    cx.notes.info(n.clone());
                }
                cx.notes.saved(format!("Saved {}, {:.1} MB", f.path.file_name().unwrap_or_default().to_string_lossy(), f.bytes as f64 / 1e6), f.path);
            }
            Err(e) => cx.notes.error(format!("The recording failed: {e:#}")),
        }
    }
}

/// A kid `secs` into a recording: its emote from the start of its repeating part, or held.
fn moment(stage: &mut Stage, lib: &mut crate::core::Library, k: &crate::core::Kid, scene: &crate::core::Scene, secs: f32, dt: f32) -> KidShow {
    let lens = clips::lengths(&k.play.clips, k.play.looping, lib);
    let all: f32 = lens.iter().sum();
    // Skip the intro of something that repeats, so the last frame meets the first.
    let from = if k.play.looping { all - lens.last().copied().unwrap_or(0.0) } else { 0.0 };
    let at = match k.play.paused {
        Some(p) => p * all,
        None => from + secs * clips::CLIP_RATE * k.play.speed,
    };
    KidShow {
        visible: k.visible,
        clip: clips::at(&k.play.clips, at, k.play.looping, lib),
        fade: None,
        at: k.at,
        wind: stage.step_wind(k.id, &scene.wind, k.at, dt, false),
    }
}

/// Progress of a recording with a way to stop it. True when stopped.
pub fn progress(ui: &mut egui::Ui, r: &Recording) -> bool {
    ui.label(Type::Strong.text(r.path.file_name().unwrap_or_default().to_string_lossy().into_owned()));
    ui.add_space(space::S);
    let f = r.fraction();
    progress_bar(ui, ui.available_width(), Some(f));
    let left = r.left().map_or(String::new(), |s| if s < 90.0 { format!(", about {:.0} s left", s.ceil()) } else { format!(", about {:.0} min left", (s / 60.0).ceil()) });
    hint(ui, if r.frame >= r.total { "Finishing the file".to_owned() } else { format!("Frame {} of {}{left}", r.frame, r.total) });
    if !r.made_by.is_empty() {
        hint(ui, format!("Made with: {}", r.made_by));
    }
    ui.add_space(space::S);
    ui.add(egui::Button::new("Stop").min_size(vec2(80.0, 0.0))).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_even_and_keep_the_shape() {
        assert_eq!(fit(16.0 / 9.0, 3840, true), [3840, 2160]);
        assert_eq!(fit(16.0 / 9.0, 1080, false), [1920, 1080]);
        assert_eq!(fit(9.0 / 16.0, 1080, false), [1080, 1920]);
        assert_eq!(fit(0.8, 2560, true), [2048, 2560]);
        assert!(fit(1.37, 721, false).iter().all(|v| v % 2 == 0));
    }
}

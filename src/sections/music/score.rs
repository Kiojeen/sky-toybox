//! The sheet as staff notation: the view, what goes into it, and its files.

use super::Room;
use super::engraving::{Frame, Symbols, paint, stamp};
use crate::core::Cx;
use crate::core::jobs::Job;
use crate::core::pixels::{self, Canvas};
use data::game::Progress;
use egui::{Color32, Rect, Sense, Stroke, pos2, vec2};
use music::Sheet;
use music::notation::layout::{self, Engraved, Shape};
use music::notation::{Arrange, Options, PartOf, Score, convert, musicxml, pdf};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{progress_bar, segmented};

/// More notes than this are engraved on a worker.
const AT_ONCE: usize = 3_000;
/// Pixels of the pictures to a staff space: 200 to an inch on A4.
const DENSE: f32 = 13.8;

/// What the engraved view shows: which version of the sheet, how, and how wide in staff spaces.
#[derive(Clone, PartialEq)]
struct Made {
    version: (u64, u64),
    options: Options,
    wide: u32,
}

#[derive(Default)]
pub struct ScoreView {
    made: Option<Made>,
    shown: Engraved,
    job: Option<(Made, Job<Engraved>)>,
    symbols: Symbols,
    /// The system that sounded a frame ago.
    at: Option<usize>,
    #[cfg(test)]
    pub area: Option<Rect>,
}

#[cfg(test)]
impl ScoreView {
    /// Whether what is on screen is the sheet as it is now.
    pub fn is_ready(&self) -> bool {
        self.made.is_some() && self.job.is_none()
    }

    pub fn systems(&self) -> usize {
        self.shown.systems.len()
    }
}

/// Engraves a sheet for a width, telling how far it is.
fn engrave(sheet: &Sheet, options: &Options, wide: u32, progress: Option<&Progress>) -> Engraved {
    let score = convert(sheet, options);
    if let Some(p) = progress {
        p.set_stage("Engraving", score.bars);
    }
    layout::engrave(&score, wide as f32, &|_| {
        progress.is_some_and(|p| {
            p.step();
            p.is_cancelled()
        })
    })
}

/// The pages of a sheet for print.
fn pages(sheet: &Sheet, options: &Options, progress: &Progress) -> anyhow::Result<(Score, Vec<layout::Page>)> {
    progress.set_stage("Engraving", 1);
    let score = convert(sheet, options);
    let pages = layout::pages(&score, &|_| progress.is_cancelled());
    progress.check_cancelled()?;
    Ok((score, pages))
}

pub fn write_musicxml(sheet: &Sheet, options: &Options, path: &Path, progress: &Progress) -> anyhow::Result<()> {
    progress.set_stage("Writing", 1);
    let text = musicxml::write(&convert(sheet, options));
    progress.check_cancelled()?;
    std::fs::write(path, text)?;
    Ok(())
}

/// Returns how many characters of the words the PDF's font does not have.
pub fn write_pdf(sheet: &Sheet, options: &Options, path: &Path, progress: &Progress) -> anyhow::Result<usize> {
    let (score, pages) = pages(sheet, options, progress)?;
    let (bytes, unset) = pdf::write(&pages, &score.title);
    std::fs::write(path, bytes)?;
    Ok(unset)
}

/// Writes the pages as pictures, the first to `path` and the others beside it with their number.
pub fn write_pictures(ctx: &egui::Context, sheet: &Sheet, options: &Options, white: bool, path: &Path, progress: &Progress) -> anyhow::Result<Vec<PathBuf>> {
    let (_, pages) = pages(sheet, options, progress)?;
    let (paper, ink) = colours(white);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut out = Vec::new();
    progress.set_stage("Drawing pages", pages.len());
    for (n, page) in pages.iter().enumerate() {
        progress.check_cancelled()?;
        let mut canvas = Canvas::new((layout::PAGE.0 * DENSE) as u32, (layout::PAGE.1 * DENSE) as u32, paper);
        for item in &page.items {
            stamp(ctx, &mut canvas, DENSE, item, ink);
        }
        let to = if n == 0 { path.to_path_buf() } else { path.with_file_name(format!("{stem} {}.png", n + 1)) };
        pixels::write_png(&to, canvas.w, canvas.h, &canvas.px)?;
        out.push(to);
        progress.step();
    }
    Ok(out)
}

/// Paper and ink.
fn colours(white: bool) -> (Color32, Color32) {
    let c = Color32::from_rgb;
    if white { (Color32::WHITE, c(20, 24, 32)) } else { (c(21, 26, 36), c(226, 230, 238)) }
}

impl Room {
    /// The layers that are written, and how.
    pub fn score_options(&self, cx: &Cx) -> Options {
        let set = &cx.prefs.music;
        let s = self.desk.sheet();
        let on = |i: &usize| *i == self.desk.layer || set.every_layer && !s.layers[*i].muted && !s.layers[*i].notes.is_empty();
        let part = |i: usize| {
            let id = &s.layers[i].instrument;
            let sustains = self.stand.instrument(id).map_or_else(|| music::instrument::holds(id), |i| i.sustain);
            PartOf { layer: i, name: self.layer_name(i), sustains }
        };
        let arrange = if set.each_staff { Arrange::Parts } else { Arrange::Hands };
        Options { arrange, parts: (0..s.layers.len()).filter(on).map(part).collect() }
    }

    /// Staves, layers and paper, above the notation. What has no room is in a menu.
    pub fn score_bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let layers = self.desk.sheet().layers.len();
        let wide = ui.available_width();
        let set = &mut cx.prefs.music;
        let choices = |ui: &mut egui::Ui, set: &mut super::prefs::MusicPrefs, paper: bool| {
            segmented(ui, &mut set.each_staff, &[(false, "Two hands"), (true, "A staff each")]);
            if layers > 1 {
                ui.add_space(space::S);
                segmented(ui, &mut set.every_layer, &[(true, "All layers"), (false, "This layer")]);
            }
            if paper {
                ui.add_space(space::S);
                segmented(ui, &mut set.white, &[(true, "White paper"), (false, "Dark paper")]);
            }
        };
        let needed = if layers > 1 { 540.0 } else { 370.0 };
        if wide >= needed {
            choices(ui, set, true);
            if wide >= needed + 150.0 {
                ui.add_space(space::S);
                ui.label(Type::Caption.weak("Click a note to go there"));
            }
        } else {
            let r = ui.button("Score options").on_hover_text("Staves, layers and paper");
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.spacing_mut().item_spacing.y = space::XS;
                segmented(ui, &mut set.each_staff, &[(false, "Two hands"), (true, "A staff each")]);
                if layers > 1 {
                    segmented(ui, &mut set.every_layer, &[(true, "All layers"), (false, "This layer")]);
                }
                segmented(ui, &mut set.white, &[(true, "White paper"), (false, "Dark paper")]);
            });
        }
    }

    pub fn show_score(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        // The size of a staff space in points follows the width a little.
        let space_ = ((area.width() / 130.0).clamp(6.0, 9.0) * 2.0).round() / 2.0;
        let pad = (space_ * 3.0).min(area.width() * 0.04);
        let outer = (area.width() - 2.0 * space::M - ui.spacing().scroll.allocated_width()).min(1200.0);
        let wide = ((outer - 2.0 * pad) / space_).floor().max(24.0) as u32;
        let now = Made { version: self.desk.version(), options: self.score_options(cx), wide };
        let view = &mut self.score;
        #[cfg(test)]
        {
            view.area = Some(area);
        }
        if view.job.as_ref().is_some_and(|j| j.0 != now) {
            // What is being made is out of date.
            if let Some((_, j)) = view.job.take() {
                j.cancel();
            }
        }
        if view.job.is_some() {
            if let Some(done) = view.job.as_ref().and_then(|j| j.1.poll()) {
                let (made, job) = view.job.take().expect("there is one");
                match done {
                    Ok(e) => view.shown = e,
                    Err(_) if job.progress.is_cancelled() => {}
                    Err(e) => cx.notes.error(format!("The sheet could not be written as notation: {e:#}")),
                }
                // Also after a failure or a cancel, so that it does not start again at once.
                view.made = Some(made);
            }
        } else if view.made.as_ref() != Some(&now) {
            let sheet = Arc::clone(self.desk.sheet());
            if sheet.count() <= AT_ONCE {
                view.shown = engrave(&sheet, &now.options, now.wide, None);
                view.made = Some(now);
            } else {
                let (options, wide) = (now.options.clone(), now.wide);
                let job = Job::start(cx.jobs, cx.ctx, "Engraving the sheet", move |p| {
                    let out = engrave(&sheet, &options, wide, Some(p));
                    p.check_cancelled()?;
                    Ok(out)
                });
                view.job = Some((now, job));
            }
        }

        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("score").max_rect(area));
        ui.set_clip_rect(area);
        if view.job.is_some() && view.shown.systems.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(area.height() * 0.4);
                progress_bar(ui, 140.0, view.job.as_ref().map(|j| j.1.progress.fraction()));
                ui.add_space(space::S);
                ui.label(Type::Body.weak("Engraving the sheet"));
                if ui.button("Cancel").clicked() {
                    if let Some((made, j)) = view.job.take() {
                        j.cancel();
                        // Not to start again at once.
                        view.made = Some(made);
                    }
                }
            });
            return;
        }
        self.paper_of_score(&mut ui, cx, space_, pad);
    }

    fn paper_of_score(&mut self, ui: &mut egui::Ui, cx: &mut Cx, unit: f32, pad: f32) {
        let p = palette();
        let (paper, ink) = colours(cx.prefs.music.white);
        let lit = if cx.prefs.music.white == p.is_light() { p.accent } else if cx.prefs.music.white { Color32::from_rgb(0, 110, 190) } else { Color32::from_rgb(90, 190, 255) };
        let position = self.stand.position();
        let playing = self.stand.is_playing();
        let marked = playing || position > 0.0;
        let view = &mut self.score;
        let shown = &view.shown;
        // Systems whose end is behind the playhead are done.
        let current = shown.systems.iter().position(|s| position < f64::from(s.ends())).or(shown.systems.len().checked_sub(1)).filter(|_| marked);
        let moved = playing && current != view.at;
        view.at = current;
        let gap = 1.5;
        let tall: f32 = shown.head_height + shown.systems.iter().map(|s| s.height * s.scale + gap).sum::<f32>() + 3.0;
        let size = vec2(shown.width * unit + 2.0 * pad, tall * unit);
        let mut go = None;
        egui::ScrollArea::both().id_salt("score").auto_shrink(false).show(ui, |ui| {
            ui.add_space(space::M);
            let (all, response) = ui.allocate_exact_size(vec2(ui.available_width().max(size.x), size.y), Sense::click());
            let sheet = Rect::from_min_size(pos2((all.center().x - size.x * 0.5).round().max(all.left()), all.top().round()), size);
            let painter = ui.painter();
            painter.rect(sheet, 2.0, paper, Stroke::new(1.0, p.outline), egui::StrokeKind::Outside);
            let left = sheet.left() + pad;
            let seen = ui.clip_rect();
            let head = Frame { origin: pos2(left, sheet.top() + unit), space: unit };
            if head.origin.y + shown.head_height * unit > seen.top() {
                for item in &shown.head {
                    paint(painter, &mut view.symbols, head, item, ink);
                }
            }
            let mut y = sheet.top() + (1.0 + shown.head_height) * unit;
            let pointer = response.hover_pos();
            for (n, system) in shown.systems.iter().enumerate() {
                let k = unit * system.scale;
                let frame = Frame { origin: pos2(left, y), space: k };
                let here = Rect::from_min_size(frame.origin, vec2(shown.width * unit, system.height * k));
                y += (system.height * system.scale + gap) * unit;
                if current == Some(n) && moved {
                    ui.scroll_to_rect(here.expand(unit * 2.0), None);
                }
                if !here.intersects(seen) {
                    continue;
                }
                let staves = |x: f32| Rect::from_min_max(frame.origin + vec2(x - 0.15, system.top - 1.5) * k, frame.origin + vec2(x + 0.15, system.bottom + 1.5) * k);
                if let Some(at) = pointer.filter(|at| here.contains(*at)) {
                    let tick = system.tick((at.x - frame.origin.x) / k);
                    if let Some(x) = system.x(f64::from(tick)) {
                        painter.rect_filled(staves(x + 0.6).expand2(vec2(0.9 * k, 0.0)), 3.0, lit.gamma_multiply(0.12));
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        if response.clicked() {
                            go = Some(tick);
                        }
                    }
                }
                for item in &system.items {
                    // Notes that sound now stand out.
                    let sounds = playing && item.when.is_some_and(|(a, b)| position >= f64::from(a) && position < f64::from(b));
                    let glyph = matches!(item.shape, Shape::Glyph { .. });
                    paint(painter, &mut view.symbols, frame, item, if sounds && glyph { lit } else { ink });
                }
                if current == Some(n)
                    && let Some(x) = system.x(position.max(f64::from(system.starts())))
                {
                    painter.rect_filled(staves(x), 1.0, lit.gamma_multiply(if playing { 0.85 } else { 0.55 }));
                }
            }
            ui.add_space(space::M);
        });
        if let Some(t) = go {
            self.stand.seek(f64::from(t));
        }
    }
}

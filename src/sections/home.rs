//! The first screen: go on with a project, start one, or see what each section is for.

use super::Pane;
use crate::core::recovery::lost_work;
use crate::core::thumbs::{self, Thumbs, level_key};
use crate::core::{Action, Cx, EMBLEM, Section, crash};
use crate::stage::Stage;
use egui::{Align2, Color32, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use ui::icon::{Icon, icon_text_button, paint_icon, primary_button};
use ui::theme::{self, Type, space};
use ui::widgets::{StatusKind, paint_text, progress_bar, status_box};
use ui::palette;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Default)]
pub struct Home {
    thumbs: Thumbs,
    /// Unsaved work of a run that ended badly; looked up once.
    lost: Option<Vec<(PathBuf, SystemTime)>>,
    /// What an earlier run wrote when it stopped on an error; looked up once.
    report: Option<Option<String>>,
    /// Levels that have a picture, newest first, and the last frame that showed them.
    places: (Vec<usize>, u64),
}

/// Room the two columns take; on wide windows the sections stand in pairs.
const NARROW: f32 = 1120.0;
const WIDE: f32 = 1560.0;

/// Quick starts under each section: what it says, and what it does.
fn starts(s: Section, cx: &Cx) -> Vec<(&'static str, Vec<Action>)> {
    let level = |id: &str| cx.lib.level(id).map(|l| Action::UseLevel(l.id.clone()));
    match s {
        Section::Home => vec![],
        Section::Avatar => vec![("Dress the kid", vec![]), ("Add a scene", vec![Action::NewScene])],
        Section::World => {
            let mut v = vec![("Browse levels", vec![])];
            v.extend(level("CandleSpace").map(|a| ("Visit Home", vec![a])));
            v.extend(level("Dawn").map(|a| ("Visit Isle of Dawn", vec![a])));
            v
        }
        Section::Live => vec![("Look into the game", vec![])],
        Section::Animate => vec![("Make an animation", vec![])],
        Section::Film => vec![("Open the timeline", vec![]), ("Film this scene", vec![Action::ShotFromView])],
        Section::Textures => vec![("Browse textures", vec![])],
        Section::Audio => vec![("Browse sounds", vec![])],
        Section::Music => vec![("Play an instrument", vec![])],
        Section::Print => vec![("Prepare a figure", vec![])],
    }
}

impl Pane for Home {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let area = ui.max_rect();
        let room = area.width() - 2.0 * space::XL;
        let pairs = room >= WIDE - 100.0;
        let width = room.min(if pairs { WIDE } else { NARROW });
        egui::ScrollArea::vertical().id_salt("home").auto_shrink(false).show(ui, |ui| {
            let left = ((area.width() - width) * 0.5).max(space::XL).round();
            let top = (area.height() * 0.06).clamp(space::L, 96.0).round();
            let two = width > 820.0;
            let list = if two { 340.0 } else { width };
            let origin = ui.cursor().min + vec2(left, top);
            let mut a = ui.new_child(UiBuilder::new().id_salt("projects").max_rect(Rect::from_min_size(origin, vec2(list, 4000.0))));
            a.set_max_width(list);
            self.projects(&mut a, cx);
            let used = a.min_rect();
            let (x, y) = if two { (origin.x + list + 48.0, origin.y) } else { (origin.x, used.bottom() + space::XL) };
            let wide = origin.x + width - x;
            let mut b = ui.new_child(UiBuilder::new().id_salt("sections").max_rect(Rect::from_min_size(pos2(x, y), vec2(wide, 4000.0))));
            b.set_max_width(wide);
            sections(&mut b, cx, pairs);
            b.add_space(space::XL);
            self.places(&mut b, cx);
            let bottom = used.bottom().max(b.min_rect().bottom()) + space::XL;
            ui.allocate_rect(Rect::from_min_max(ui.cursor().min, pos2(area.left() + left + width, bottom)), Sense::hover());
        });
    }

    fn hint(&self, _cx: &Cx, _stage: &Stage) -> String {
        "Drop a project or a Sky Kid Studio scene on the window to open it".into()
    }
}

impl Home {
    /// Without this section on a phone, what it asks after the app ended badly is a question over
    /// the window.
    pub fn ask(&mut self, cx: &mut Cx) {
        let lost = !self.lost.get_or_insert_with(lost_work).is_empty();
        if !lost && self.report.get_or_insert_with(crash::report).is_none() {
            return;
        }
        ui::form::dialog(cx.ctx, "ended-badly", 380.0, |ui| {
            self.recovery(ui, cx);
            self.crashed(ui, cx);
        });
    }

    fn projects(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.horizontal(|ui| {
            let mark = ui::brand::ui_texture(ui.ctx(), EMBLEM);
            ui.add(egui::Image::new((mark.id(), vec2(52.0, 52.0))));
            ui.add_space(space::XS);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(Type::Display.text("Sky Toybox"));
                ui.label(Type::Body.weak("Play with the world of Sky."));
            });
        });
        ui.add_space(space::L);
        game_state(ui, cx);
        ui.horizontal(|ui| {
            if primary_button(ui, Icon::New, "New project").clicked() {
                cx.act(Action::NewProject);
            }
            if icon_text_button(ui, Icon::Open, "Open\u{2026}").clicked() {
                cx.act(Action::OpenDialog);
            }
        });
        self.recovery(ui, cx);
        self.crashed(ui, cx);
        welcome(ui, cx);
        ui.add_space(space::L);
        ui.label(Type::Strong.text("Recent"));
        ui.add_space(space::XS);
        if cx.prefs.recent.is_empty() {
            ui.label(Type::Body.weak("Projects you save appear here."));
        }
        for path in cx.prefs.recent.clone().iter().take(8) {
            if self.recent(ui, path) {
                cx.act(Action::Open(path.clone()));
            }
        }
    }

    fn recent(&mut self, ui: &mut egui::Ui, path: &Path) -> bool {
        let p = palette();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(r, theme::radius(), p.widget_hover);
        }
        let pic = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(85.0, 48.0));
        ui.painter().rect_filled(pic, 3.0, p.inset);
        match self.thumbs.get(ui.ctx(), path) {
            Some(t) => {
                egui::Image::new(&t).corner_radius(3.0).paint_at(ui, pic);
            }
            None => paint_icon(ui.painter(), Rect::from_center_size(pic.center(), vec2(18.0, 18.0)), Icon::Film, p.text_weak),
        }
        let x = pic.right() + space::M;
        let room = r.right() - x - space::S;
        paint_text(ui.painter(), pos2(x, r.top() + 19.0), &name, Type::Strong.font(), p.text, room);
        let when = std::fs::metadata(path).and_then(|m| m.modified()).map_or("File is missing".to_owned(), ago);
        paint_text(ui.painter(), pos2(x, r.top() + 38.0), &when, Type::Caption.font(), p.text_weak, room);
        resp.on_hover_text(path.display().to_string()).clicked()
    }

    fn recovery(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let lost = self.lost.get_or_insert_with(lost_work);
        let Some((path, at)) = lost.first().cloned() else { return };
        let p = palette();
        ui.add_space(space::M);
        egui::Frame::new().stroke(Stroke::new(1.0, p.warn())).corner_radius(4.0).inner_margin(space::M).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(Type::Strong.text("Unsaved work was found"));
            ui.label(Type::Body.weak(format!("The app did not close normally. Last change {}.", ago(at).to_lowercase())));
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                if ui.button("Restore").clicked() {
                    match cx.session.restore_lost(&path) {
                        Ok(()) => cx.go(Section::Avatar),
                        Err(_) => cx.notes.error("The recovery copy is damaged"),
                    }
                    lost.remove(0);
                }
                if ui.button("Discard").clicked() {
                    let _ = std::fs::remove_file(&path);
                    lost.remove(0);
                }
            });
        });
    }

    /// An earlier run stopped on an error: its report can be copied and passed on.
    fn crashed(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(report) = self.report.get_or_insert_with(crash::report).clone() else { return };
        ui.add_space(space::M);
        egui::Frame::new().stroke(Stroke::new(1.0, palette().hairline)).corner_radius(4.0).inner_margin(space::M).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(Type::Strong.text("The app stopped on an error"));
            ui.label(Type::Body.weak("What went wrong was written down, and stays with you. Copy it to report the problem."));
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                if ui.button("Copy the report").clicked() {
                    ui.ctx().copy_text(report);
                    cx.notes.info("Report copied");
                }
                if ui.button("Dismiss").clicked() {
                    crash::forget();
                    self.report = Some(None);
                }
            });
        });
    }

    /// Levels that have been pictured, to go back to.
    fn places(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        const CELL: f32 = 168.0;
        let now = ui.ctx().cumulative_pass_nr();
        if now > self.places.1 + 1 || self.places.1 == 0 {
            let mut seen: Vec<_> = cx.lib.levels.iter().enumerate().filter_map(|(i, l)| Some((thumbs::made(&level_key(&l.id))?, i))).collect();
            seen.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
            self.places.0 = seen.into_iter().map(|(_, i)| i).collect();
        }
        // Nothing is known of them before the game is read.
        self.places.1 = if cx.lib.levels.is_empty() { 0 } else { now };
        let across = ((ui.available_width() + space::M) / (CELL + space::M)).floor().max(1.0) as usize;
        if self.places.0.len() < across.min(3) {
            return;
        }
        ui.label(Type::Strong.text("Places"));
        ui.add_space(space::XS);
        let w = (ui.available_width() - space::M * (across as f32 - 1.0)) / across as f32;
        let pic = vec2(w, (w * 9.0 / 16.0).round());
        let p = palette();
        ui.spacing_mut().item_spacing = vec2(space::M, space::M);
        // As many rows as a tall window has room for under the sections.
        let rows = ((ui.ctx().content_rect().height() - 480.0) / (pic.y + 22.0 + space::M)).clamp(2.0, 5.0) as usize;
        for row in self.places.0.chunks(across).take(rows) {
            ui.horizontal(|ui| {
                for &i in row {
                    let Some(l) = cx.lib.levels.get(i) else { continue };
                    let (r, resp) = ui.allocate_exact_size(pic + vec2(0.0, 22.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &l.title));
                    let face = Rect::from_min_size(r.min, pic);
                    ui.painter().rect_filled(face, theme::radius(), p.inset);
                    if let Some(t) = self.thumbs.get(ui.ctx(), &level_key(&l.id)) {
                        egui::Image::new(&t).corner_radius(theme::radius()).paint_at(ui, face);
                    }
                    if resp.hovered() || resp.has_focus() {
                        ui.painter().rect_stroke(face, theme::radius(), Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
                    }
                    paint_text(ui.painter(), pos2(r.left(), r.bottom() - 9.0), &l.title, Type::Caption.font(), p.text_weak, w);
                    if resp.on_hover_text(format!("Visit {}", l.title)).clicked() {
                        cx.act(Action::UseLevel(l.id.clone()));
                        cx.go(Section::World);
                    }
                }
            });
        }
    }
}

/// Where to learn the app, until the first tour is done or the user says no.
fn welcome(ui: &mut egui::Ui, cx: &mut Cx) {
    const SEEN: [&str; 2] = ["guide:around", "welcome"];
    ui.add_space(space::L);
    if SEEN.iter().any(|s| cx.prefs.seen.contains(*s)) {
        ui.horizontal(|ui| {
            if icon_text_button(ui, Icon::Help, "Tutorials").clicked() {
                cx.act(Action::Tutorials);
            }
            super::film::example::menu(ui, &mut |a| cx.act(a));
        });
        return;
    }
    egui::Frame::new().fill(palette().region).stroke(Stroke::new(1.0, palette().hairline)).corner_radius(6.0).inner_margin(space::M).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(Type::Strong.text("New here?"));
        ui.label(Type::Body.weak("A short tour shows where things are. Each section has a tutorial of its own, and there is a film to take apart."));
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            if icon_text_button(ui, Icon::Help, "Take the tour").clicked() {
                cx.act(Action::Guide("around"));
            }
            if ui.button("All tutorials").clicked() {
                cx.act(Action::Tutorials);
            }
            super::film::example::menu(ui, &mut |a| cx.act(a));
            if ui.button("Not now").clicked() {
                cx.prefs.seen.insert("welcome".into());
            }
        });
    });
}

/// Reading, missing or damaged: what stands between the user and the rest of the app.
fn game_state(ui: &mut egui::Ui, cx: &mut Cx) {
    if cx.lib.root.is_none() {
        let missing = if phone::HERE { "Sky was not found on this device." } else { "Sky was not found in your Steam libraries." };
        status_box(ui, StatusKind::Warning, &format!("{missing} Everything here is read from your own copy of the game."));
        ui.add_space(space::XS);
        if ui.button(format!("{}\u{2026}", crate::shell::FIND_GAME)).clicked() {
            cx.act(Action::ChooseGameFolder);
        }
        ui.add_space(space::M);
    } else if cx.lib.is_loading() {
        ui.horizontal(|ui| {
            progress_bar(ui, 64.0, None);
            ui.label(Type::Caption.weak("Reading the game"));
        });
        ui.add_space(space::M);
    }
}

fn sections(ui: &mut egui::Ui, cx: &mut Cx, pairs: bool) {
    ui.spacing_mut().item_spacing = vec2(space::XL, 0.0);
    let mut go: Option<(Section, Vec<Action>)> = None;
    let all: Vec<Section> = Section::ALL.into_iter().filter(|s| *s != Section::Home && s.is_here()).collect();
    let across = if pairs { 2 } else { 1 };
    let w = (ui.available_width() - space::XL * (across as f32 - 1.0)) / across as f32;
    for (i, row) in all.chunks(across).enumerate() {
        ui.horizontal(|ui| {
            for s in row {
                if i > 0 {
                    let at = ui.cursor().min;
                    ui.painter().hline(at.x..=at.x + w, at.y, Stroke::new(1.0, palette().hairline));
                }
                if let Some(acts) = section(ui, *s, w, starts(*s, cx)) {
                    go = Some((*s, acts));
                }
            }
        });
    }
    if let Some((s, acts)) = go {
        cx.go(s);
        cx.actions.extend(acts);
    }
}

fn section(ui: &mut egui::Ui, s: Section, w: f32, starts: Vec<(&'static str, Vec<Action>)>) -> Option<Vec<Action>> {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 88.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s.title()));
    let inner = r.shrink2(vec2(0.0, 4.0));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(inner, theme::radius(), p.widget_hover.gamma_multiply(0.6));
    }
    // On a phone's width the words need the room more than the icon does.
    let side = if w < 420.0 { 46.0 } else { 64.0 };
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + side * 0.47, r.center().y), vec2(26.0, 26.0)), s.icon(), p.accent);
    let x = r.left() + side;
    let room = r.right() - x - space::M;
    ui.painter().text(pos2(x, r.top() + 20.0), Align2::LEFT_CENTER, s.title(), Type::Title.font(), p.text);
    paint_text(ui.painter(), pos2(x, r.top() + 41.0), s.purpose(), Type::Body.font(), p.text_weak, room);
    let mut hit = resp.clicked().then(Vec::new);
    let row = Rect::from_min_size(pos2(x, r.top() + 54.0), vec2(room, 24.0));
    let mut c = ui.new_child(UiBuilder::new().id_salt(s.title()).max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
    c.spacing_mut().item_spacing.x = space::L;
    c.spacing_mut().button_padding.x = 0.0;
    for (text, acts) in starts {
        let wide = ui.painter().layout_no_wrap(text.into(), egui::TextStyle::Button.resolve(ui.style()), p.accent).size().x;
        if wide > c.available_width() {
            break;
        }
        let b = egui::Button::new(egui::RichText::new(text).color(p.accent)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
        let b = c.add(b).on_hover_cursor(egui::CursorIcon::PointingHand);
        if b.hovered() {
            c.painter().hline(b.rect.x_range(), b.rect.bottom() - 3.0, Stroke::new(1.0, p.accent));
        }
        if b.clicked() {
            hit = Some(acts);
        }
    }
    hit
}

/// "3 hours ago".
pub fn ago(at: SystemTime) -> String {
    let secs = at.elapsed().map_or(0, |d| d.as_secs());
    let (n, unit) = match secs {
        0..60 => return "Just now".into(),
        60..3600 => (secs / 60, "minute"),
        3600..86_400 => (secs / 3600, "hour"),
        86_400..2_592_000 => (secs / 86_400, "day"),
        2_592_000..31_536_000 => (secs / 2_592_000, "month"),
        _ => (secs / 31_536_000, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

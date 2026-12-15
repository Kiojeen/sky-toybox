//! The first screen: go on with a project, start one, or see what each section is for.

use super::Pane;
use crate::core::session::lost_work;
use crate::core::thumbs::Thumbs;
use crate::core::{Action, Cx, Section};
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
}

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
        Section::Film => vec![("Open the timeline", vec![]), ("Film this scene", vec![Action::ShotFromView])],
        Section::Textures => vec![("Browse textures", vec![])],
        Section::Audio => vec![("Browse sounds", vec![])],
        Section::Print => vec![("Prepare a figure", vec![])],
    }
}

impl Pane for Home {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let area = ui.max_rect();
        let width = (area.width() - 2.0 * space::XL).min(1120.0);
        egui::ScrollArea::vertical().id_salt("home").auto_shrink(false).show(ui, |ui| {
            let left = ((area.width() - width) * 0.5).max(space::XL).round();
            let top = (area.height() * 0.06).clamp(space::L, 56.0).round();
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
            sections(&mut b, cx);
            let bottom = used.bottom().max(b.min_rect().bottom()) + space::XL;
            ui.allocate_rect(Rect::from_min_max(ui.cursor().min, pos2(area.left() + left + width, bottom)), Sense::hover());
        });
    }

    fn hint(&self, _cx: &Cx, _stage: &Stage) -> String {
        "Drop a project or a Sky Kid Studio scene on the window to open it".into()
    }
}

impl Home {
    fn projects(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.label(Type::Display.text("Sky Toybox"));
        ui.label(Type::Body.weak("Play with the world of Sky: Children of the Light."));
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
            ui.painter().rect_filled(r, theme::RADIUS, p.widget_hover);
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
                    let mut back = None;
                    if let Ok(text) = std::fs::read_to_string(&path)
                        && let Ok(mut p) = serde_json::from_str::<crate::core::Project>(&text)
                    {
                        p.repair();
                        back = Some(p);
                    }
                    match back {
                        Some(p) => {
                            cx.session.restore_lost(p);
                            let _ = std::fs::remove_file(&path);
                            cx.go(Section::Avatar);
                        }
                        None => cx.notes.error("The recovery copy is damaged"),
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
            if icon_text_button(ui, Icon::Film, "Example film").on_hover_text("A short film to play, take apart and change").clicked() {
                cx.act(Action::ExampleFilm);
            }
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
            if ui.button("Example film").clicked() {
                cx.act(Action::ExampleFilm);
            }
            if ui.button("Not now").clicked() {
                cx.prefs.seen.insert("welcome".into());
            }
        });
    });
}

/// Reading, missing or damaged: what stands between the user and the rest of the app.
fn game_state(ui: &mut egui::Ui, cx: &mut Cx) {
    if cx.lib.root.is_none() {
        status_box(ui, StatusKind::Warning, "Sky was not found in your Steam libraries. Everything here is read from your own copy of the game.");
        ui.add_space(space::XS);
        if ui.button("Choose the Sky folder\u{2026}").clicked() {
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

fn sections(ui: &mut egui::Ui, cx: &mut Cx) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut go: Option<(Section, Vec<Action>)> = None;
    for (i, s) in Section::ALL.into_iter().filter(|s| *s != Section::Home).enumerate() {
        if i > 0 {
            let y = ui.cursor().top();
            ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, palette().hairline));
        }
        if let Some(acts) = section(ui, s, starts(s, cx)) {
            go = Some((s, acts));
        }
    }
    if let Some((s, acts)) = go {
        cx.go(s);
        cx.actions.extend(acts);
    }
}

fn section(ui: &mut egui::Ui, s: Section, starts: Vec<(&'static str, Vec<Action>)>) -> Option<Vec<Action>> {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 88.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s.title()));
    let inner = r.shrink2(vec2(0.0, 4.0));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(inner, theme::RADIUS, p.widget_hover.gamma_multiply(0.6));
    }
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), vec2(26.0, 26.0)), s.icon(), p.accent);
    let x = r.left() + 64.0;
    let room = r.right() - x - space::M;
    ui.painter().text(pos2(x, r.top() + 20.0), Align2::LEFT_CENTER, s.title(), Type::Title.font(), p.text);
    paint_text(ui.painter(), pos2(x, r.top() + 41.0), s.purpose(), Type::Body.font(), p.text_weak, room);
    let mut hit = resp.clicked().then(Vec::new);
    let row = Rect::from_min_size(pos2(x, r.top() + 54.0), vec2(room, 24.0));
    let mut c = ui.new_child(UiBuilder::new().id_salt(s.title()).max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
    c.spacing_mut().item_spacing.x = space::L;
    c.spacing_mut().button_padding.x = 0.0;
    for (text, acts) in starts {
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

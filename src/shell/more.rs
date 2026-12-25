//! The page behind "More" on a phone: the project, the other sections, and the app itself.

use crate::app::App;
use crate::core::{Action, Section};
use egui::{Rect, Sense, Stroke, pos2, vec2};
use ui::icon::{Icon, icon_button, paint_icon};
use ui::palette;
use ui::theme::{Type, radius, space};
use ui::widgets::paint_text;

const LINE: f32 = 46.0;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let mut act: Option<Action> = None;
    // Questions and windows lie over the page; anything else leaves it.
    let mut stay = false;
    let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
    egui::ScrollArea::vertical().id_salt("more").auto_shrink(false).scroll_bar_visibility(hidden).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(space::L as i8, space::M as i8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(Type::Display.text("More"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::Search, "Search everything").clicked() {
                        (act, stay) = (Some(Action::Palette), true);
                    }
                });
            });
            ui.add_space(space::S);

            let (_, rest) = super::small::split(ui.ctx().content_rect().width());
            ui.spacing_mut().item_spacing = vec2(space::S, space::S);
            let w = (ui.available_width() - space::S) * 0.5;
            for pair in rest.chunks(2) {
                ui.horizontal(|ui| {
                    for &s in pair {
                        if section(ui, s, w, app.section == s) {
                            act = Some(Action::Go(s));
                        }
                    }
                });
            }

            heading(ui, "Project");
            group(ui, |ui| {
                let saved = if app.session.is_dirty() { "Unsaved changes" } else if app.session.path.is_some() { "Saved" } else { "Not saved yet" };
                if line(ui, Icon::Save, &format!("Save \u{201c}{}\u{201d}", app.session.title()), saved) {
                    (act, stay) = (Some(Action::Save { as_new: false }), true);
                }
                if line(ui, Icon::Copy, "Save as\u{2026}", "") {
                    (act, stay) = (Some(Action::Save { as_new: true }), true);
                }
                if line(ui, Icon::New, "New project", "") {
                    act = Some(Action::NewProject);
                }
                if line(ui, Icon::Open, "Open\u{2026}", "") {
                    act = Some(Action::OpenDialog);
                }
            });
            if !app.prefs.recent.is_empty() {
                heading(ui, "Recent projects");
                group(ui, |ui| {
                    for path in app.prefs.recent.iter().take(4) {
                        if line(ui, Icon::Clock, &path.file_stem().unwrap_or_default().to_string_lossy(), "") {
                            act = Some(Action::Open(path.clone()));
                        }
                    }
                });
            }
            heading(ui, "App");
            group(ui, |ui| {
                for (icon, name, a) in [
                    (Icon::Help, "Tutorials", Action::Tutorials),
                    (Icon::Folder, super::FIND_GAME, Action::ChooseGameFolder),
                    (Icon::Settings, "Preferences", Action::Preferences),
                    (Icon::Info, "About Sky Toybox", Action::About),
                ] {
                    if line(ui, icon, name, "") {
                        (act, stay) = (Some(a), true);
                    }
                }
            });
            ui.add_space(space::XL);
        });
    });
    if let Some(a) = act {
        if !stay {
            app.shell.more = None;
        }
        app.actions.push(a);
    }
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(space::M);
    ui.label(Type::Body.weak(text));
}

/// Lines that belong together, in one round box.
fn group(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let p = palette();
    egui::Frame::new().fill(p.region).stroke(Stroke::new(1.0, p.hairline)).corner_radius(radius() + 2).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

fn line(ui: &mut egui::Ui, icon: Icon, name: &str, note: &str) -> bool {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if resp.is_pointer_button_down_on() || resp.has_focus() {
        ui.painter().rect_filled(r.shrink(2.0), radius(), p.widget_active);
    }
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(18.0, 18.0)), icon, p.accent);
    let note = ui.painter().layout_no_wrap(note.to_owned(), Type::Caption.font(), p.text_weak);
    let end = r.right() - 30.0 - note.size().x;
    paint_text(ui.painter(), pos2(r.left() + 44.0, r.center().y), name, Type::Body.font(), p.text, end - r.left() - 52.0);
    ui.painter().galley(pos2(end, r.center().y - note.size().y * 0.5), note, p.text_weak);
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(12.0, 12.0)), Icon::ChevronRight, p.text_weak);
    resp.clicked()
}

fn section(ui: &mut egui::Ui, s: Section, w: f32, on: bool) -> bool {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 74.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, s.title()));
    let fill = if resp.is_pointer_button_down_on() { p.widget_active } else { p.region };
    ui.painter().rect(r, radius() + 2, fill, Stroke::new(if on { 2.0 } else { 1.0 }, if on { p.accent } else { p.hairline }), egui::StrokeKind::Inside);
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 24.0, r.top() + 24.0), vec2(22.0, 22.0)), s.icon(), p.accent);
    paint_text(ui.painter(), pos2(r.left() + 14.0, r.bottom() - 18.0), s.title(), Type::Strong.font(), p.text, w - 24.0);
    resp.clicked()
}

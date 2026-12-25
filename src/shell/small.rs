//! The frame on a phone: the sections in a bar below the view, or beside it when the phone is held
//! sideways.

use super::rail::item;
use crate::app::App;
use crate::core::{Action, Section};
use egui::{Rect, Stroke, pos2, vec2};
use ui::icon::Icon;
use ui::palette;
use ui::theme::{Type, height, space};

/// The least width of a section's place in the bar: a thumb's.
const PLACE: f32 = 62.0;

/// As many sections as there is room for, and the rest behind "More". The open section always has a
/// place, so that the bar says where one is.
fn split(room: f32, open: Section) -> (Vec<Section>, Vec<Section>) {
    // The ones most people come for first.
    let order = [Section::Home, Section::Avatar, Section::World, Section::Music, Section::Film, Section::Animate, Section::Textures, Section::Audio, Section::Print, Section::Live];
    let all: Vec<_> = order.into_iter().filter(|s| s.is_here()).collect();
    let n = (room / PLACE) as usize;
    if n >= all.len() {
        return (all, Vec::new());
    }
    let n = n.max(3) - 1;
    let mut bar = all[..n].to_vec();
    if !bar.contains(&open) {
        bar[n - 1] = open;
    }
    let rest = all.into_iter().filter(|s| !bar.contains(s)).collect();
    (bar, rest)
}

pub fn bar(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.hairline));
    let (bar, rest) = split(rect.width(), app.section);
    let n = bar.len() + usize::from(!rest.is_empty());
    let w = rect.width() / n as f32;
    let place = |i: usize| Rect::from_min_size(pos2(rect.left() + w * i as f32, rect.top() + 1.0), vec2(w, rect.height() - 1.0));
    for (i, s) in bar.iter().enumerate() {
        if item(ui, place(i), s.icon(), s.title(), app.section == *s, s.title(), "").clicked() {
            app.actions.push(Action::Go(*s));
        }
    }
    if rest.is_empty() {
        return;
    }
    let more = item(ui, place(bar.len()), Icon::Menu, "More", false, "More", "");
    egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(200.0);
        for s in rest {
            let (at, r) = ui.allocate_exact_size(vec2(200.0, 44.0), egui::Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s.title()));
            if r.hovered() {
                ui.painter().rect_filled(at, ui::theme::RADIUS, p.widget_hover);
            }
            ui::icon::paint_icon(ui.painter(), Rect::from_center_size(pos2(at.left() + 20.0, at.center().y), vec2(18.0, 18.0)), s.icon(), p.accent);
            ui::widgets::paint_text(ui.painter(), pos2(at.left() + 42.0, at.center().y), s.title(), Type::Body.font(), p.text, 150.0);
            if r.clicked() {
                app.actions.push(Action::Go(s));
                ui.close();
            }
        }
        ui.separator();
        for (name, a) in [(super::FIND_GAME, Action::ChooseGameFolder), ("Preferences", Action::Preferences), ("Tutorials", Action::Tutorials), ("About Sky Toybox", Action::About)] {
            if ui.add(egui::Button::new(name).min_size(vec2(200.0, height::ROW + space::S))).clicked() {
                app.actions.push(a);
                ui.close();
            }
        }
    });
}

/// The sections beside the view, to slide through.
pub fn rail(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, p.hairline));
    let hidden = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
    egui::ScrollArea::vertical().id_salt("rail").scroll_bar_visibility(hidden).auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for s in Section::ALL.into_iter().filter(|s| s.is_here()) {
            let (r, _) = ui.allocate_exact_size(vec2(rect.width() - 1.0, 48.0), egui::Sense::hover());
            // Also when the section was opened from somewhere else.
            let id = ui.scope_id().with("at");
            if app.section == s && ui.data(|d| d.get_temp(id)) != Some(s) {
                ui.data_mut(|d| d.insert_temp(id, s));
                ui.scroll_to_rect(r, None);
            }
            if item(ui, r, s.icon(), s.title(), app.section == s, s.title(), "").clicked() {
                app.actions.push(Action::Go(s));
            }
        }
    });
}

/// Work that is going on, on a line of its own while there is any: a phone has no status bar.
pub fn working(app: &mut App, ctx: &egui::Context, body: Rect) {
    let jobs = app.jobs.running();
    // Copying the game shows itself, and so does making a figure.
    let shown = app.shell.show == Some(super::Window::Fetch) || app.section == Section::Print;
    let Some((label, progress)) = jobs.last().filter(|_| !shown) else { return };
    let at = pos2(body.center().x, body.top() + 52.0);
    egui::Area::new(egui::Id::unique("working")).order(egui::Order::Middle).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).constrain_to(body).show(ctx, |ui| {
        ui::widgets::floating_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let f = progress.fraction();
                ui::widgets::progress_bar(ui, 72.0, (f > 0.0).then_some(f));
                ui.add(egui::Label::new(Type::Caption.weak(label.as_str())).truncate());
                if ui::icon::icon_button(ui, Icon::Close, "Cancel").clicked() {
                    progress.request_cancel();
                }
            });
        });
    });
}

/// The way back while everything but the view is hidden, for those without an Esc key.
pub fn show_again(app: &mut App, ctx: &egui::Context, body: Rect) {
    egui::Area::new(egui::Id::unique("show-again")).order(egui::Order::Middle).pivot(egui::Align2::RIGHT_TOP).fixed_pos(body.right_top() + vec2(-space::S, space::S)).show(ctx, |ui| {
        ui::widgets::floating_frame().show(ui, |ui| {
            if ui::icon::icon_button(ui, Icon::Close, "Show the interface").clicked() {
                app.shell.hidden = false;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_is_in_the_bar_or_behind_more() {
        for room in [250.0, 343.0, 667.0, 900.0] {
            for open in Section::ALL {
                let (bar, rest) = split(room, open);
                assert!(bar.contains(&open), "{open:?} at {room}");
                assert_eq!(bar.len() + rest.len(), Section::ALL.iter().filter(|s| s.is_here()).count());
                let places = bar.len() + usize::from(!rest.is_empty());
                assert!(places == 3 || places as f32 * PLACE <= room + 1.0, "{places} places at {room}");
            }
        }
    }
}

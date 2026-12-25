//! The frame on a phone: the sections in a bar below the view, or beside it when the phone is held
//! sideways.

use super::rail::item;
use crate::app::App;
use crate::core::{Action, Section};
use egui::{Rect, Stroke, pos2, vec2};
use ui::icon::Icon;
use ui::palette;
use ui::theme::{Type, space};

/// The least width of a section's place in the bar: a thumb's.
const PLACE: f32 = 62.0;

/// The sections in the bar, and the rest, which the page behind "More" has. A place never changes,
/// so that a thumb learns where it is.
pub(super) fn split(room: f32) -> (Vec<Section>, Vec<Section>) {
    // The ones most people come for first.
    let order = [Section::Avatar, Section::World, Section::Music, Section::Film, Section::Animate, Section::Textures, Section::Audio, Section::Print, Section::Live, Section::Home];
    let mut all: Vec<_> = order.into_iter().filter(|s| s.is_here()).collect();
    let n = ((room / PLACE) as usize).clamp(3, 7) - 1;
    let rest = all.split_off(n.min(all.len()));
    (all, rest)
}

pub fn bar(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.hairline));
    let (bar, _) = split(rect.width());
    let w = rect.width() / (bar.len() + 1) as f32;
    let place = |i: usize| Rect::from_min_size(pos2(rect.left() + w * i as f32, rect.top() + 1.0), vec2(w, rect.height() - 1.0));
    let more = app.shell.more_is_open(app.section);
    for (i, s) in bar.iter().enumerate() {
        if tab(ui, place(i), s.icon(), s.title(), !more && app.section == *s).clicked() {
            app.shell.more = None;
            app.actions.push(Action::Go(*s));
        }
    }
    if tab(ui, place(bar.len()), Icon::Grid, "More", more || !bar.contains(&app.section)).clicked() {
        app.shell.more = (!more).then_some(app.section);
    }
}

/// A place in the bar: lit by its colour alone.
fn tab(ui: &mut egui::Ui, r: Rect, icon: Icon, name: &str, on: bool) -> egui::Response {
    let p = palette();
    let resp = ui.interact(r, ui.scope_id().with(("tab", name)), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let ink = if on { p.accent } else if resp.is_pointer_button_down_on() { p.text } else { p.text_weak };
    ui::icon::paint_icon(ui.painter(), Rect::from_center_size(pos2(r.center().x, r.top() + 20.0), vec2(22.0, 22.0)), icon, ink);
    ui.painter().text(pos2(r.center().x, r.bottom() - 13.0), egui::Align2::CENTER_CENTER, name, Type::Caption.font(), ink);
    resp
}

/// The buttons on a view that fills the screen: back and forward at the left, what to do with the
/// work at the right.
pub fn on_the_view(app: &mut App, ctx: &egui::Context, all: Rect) {
    let area = |name: &str, pivot, at| egui::Area::new(egui::Id::unique(("on-the-view", name))).order(egui::Order::Middle).pivot(pivot).fixed_pos(at).constrain(false);
    let [undo, redo] = super::top::history(app);
    area("left", egui::Align2::LEFT_TOP, all.left_top() + vec2(space::S, space::S)).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            for (what, icon, verb, a) in [(undo, Icon::Undo, "Undo", Action::Undo), (redo, Icon::Redo, "Redo", Action::Redo)] {
                // On the picture there is only what does something.
                if what.is_some() && ui::icon::round_button(ui, icon, false, verb).clicked() {
                    app.actions.push(a);
                }
            }
        });
    });
    area("right", egui::Align2::RIGHT_TOP, all.right_top() + vec2(-space::S, space::S)).show(ctx, |ui| {
        if ui::icon::round_button(ui, Icon::Export, false, "Export as a 3D model").clicked() {
            app.actions.push(Action::Export);
        }
    });
}

/// The head of a section that is not only a view: its name, its buttons and undo.
pub fn head(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.hairline));
    let ctx = ui.ctx().clone();
    let title = ui.painter().text(pos2(rect.left() + space::L, rect.center().y), egui::Align2::LEFT_CENTER, app.section.title(), Type::Head.font(), p.text);
    let room = Rect::from_min_max(pos2(title.right() + space::S, rect.top()), pos2(rect.right() - space::S, rect.bottom()));
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt("head").max_rect(room).layout(egui::Layout::right_to_left(egui::Align::Center)));
    c.spacing_mut().item_spacing.x = 0.0;
    let section = app.section;
    ui::icon::menu_icon(&mut c, Icon::More, "More of this section", |ui| {
        ui.set_min_width(200.0);
        app.with_cx(&ctx, 0.0, |cx, stage, sections, _| sections.get(section).view_menu(ui, cx, stage));
        if ui.button("How this section works").clicked() {
            app.actions.push(Action::Guide(super::guide::here(app).id));
            ui.close();
        }
    });
    ui::icon::tightly(true, || app.with_cx(&ctx, 0.0, |cx, stage, sections, _| sections.get(section).bar(&mut c, cx, stage)));
    if c.available_width() >= 74.0 {
        let [undo, redo] = super::top::history(app);
        for (what, icon, verb, a) in [(redo, Icon::Redo, "Redo", Action::Redo), (undo, Icon::Undo, "Undo", Action::Undo)] {
            if c.add_enabled_ui(what.is_some(), |ui| ui::icon::icon_button(ui, icon, verb)).inner.clicked() {
                app.actions.push(a);
            }
        }
    }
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
        for room in [250.0, 320.0, 343.0, 667.0, 900.0] {
            let (bar, rest) = split(room);
            assert_eq!(bar.len() + rest.len(), Section::ALL.iter().filter(|s| s.is_here()).count());
            assert!(bar.len() >= 2 && !rest.is_empty());
            assert!(bar.len() == 2 || (bar.len() + 1) as f32 * PLACE <= room + 1.0, "{} places at {room}", bar.len() + 1);
        }
        assert_eq!(split(320.0).0, [Section::Avatar, Section::World, Section::Music, Section::Film]);
    }
}

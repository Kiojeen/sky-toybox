//! The bottom line: what the mouse does here on the left, running work on the right.

use crate::app::App;
use crate::core::Action;
use egui::{Align, Layout, Stroke};
use sky_ui::icon::{Icon, icon_button};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::progress_bar;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.hairline));
    let ctx = ui.ctx().clone();
    let section = app.section;
    let hint = app.with_cx(&ctx, 0.0, |cx, stage, sections, _| sections.get(section).hint(cx, stage));
    let jobs = app.jobs.running();
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(space::M, 0.0))).layout(Layout::right_to_left(Align::Center)), |ui| {
        ui.spacing_mut().interact_size.y = rect.height() - 4.0;
        if app.lib.root.is_none() {
            if ui.button(Type::Caption.text("Choose the Sky folder")).clicked() {
                app.actions.push(Action::ChooseGameFolder);
            }
            ui.label(Type::Caption.text("Sky was not found").color(p.warn()));
        } else if let Some(e) = &app.lib.error {
            ui.label(Type::Caption.text("Part of the game could not be read").color(p.warn())).on_hover_text(e);
        } else if app.lib.is_loading() {
            progress_bar(ui, 64.0, None);
            ui.label(Type::Caption.weak("Reading the game"));
        }
        for (label, progress) in jobs.iter().rev().take(3) {
            let (f, step) = (progress.fraction(), progress.stage());
            if icon_button(ui, Icon::Close, "Cancel").clicked() {
                progress.request_cancel();
            }
            progress_bar(ui, 96.0, (f > 0.0).then_some(f));
            let r = ui.label(Type::Caption.weak(label.as_str()));
            if !step.is_empty() {
                r.on_hover_text(step);
            }
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(Type::Caption.weak(hint)).truncate());
        });
    });
}

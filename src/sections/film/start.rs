//! What Film begins with on a phone: a new film, or one to play and take apart.

use crate::core::{Action, Cx, Example};
use egui::{Rect, Sense, Stroke, pos2, vec2};
use ui::icon::{Icon, paint_icon, primary_button};
use ui::palette;
use ui::theme::{Type, radius, space};

pub fn show(ui: &mut egui::Ui, cx: &mut Cx) {
    egui::ScrollArea::vertical().id_salt("film-start").auto_shrink(false).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::same(space::L as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width().min(520.0));
            ui.label("A film is made of shots cut from the scenes of this project, with emotes, sounds and titles on its timeline.");
            ui.add_space(space::S);
            if primary_button(ui, Icon::Plus, "New film").clicked() {
                cx.session.project.film_open = true;
            }
            ui.add_space(space::L);
            ui.label(Type::Strong.text("Films to play and take apart"));
            ui.add_space(space::XS);
            for e in Example::ALL {
                if card(ui, e) {
                    cx.act(Action::ExampleFilm(e));
                }
                ui.add_space(space::XS);
            }
        });
    });
}

fn card(ui: &mut egui::Ui, e: Example) -> bool {
    let p = palette();
    let w = ui.available_width();
    let about = ui.painter().layout(e.about().to_owned(), Type::Caption.font(), p.text_weak, w - 80.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, about.size().y + 46.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, e.title()));
    let fill = if resp.is_pointer_button_down_on() { p.widget_active } else { p.region };
    ui.painter().rect(r, radius(), fill, Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
    let c = pos2(r.left() + 32.0, r.center().y);
    ui.painter().circle_filled(c, 18.0, p.accent);
    paint_icon(ui.painter(), Rect::from_center_size(c + vec2(1.0, 0.0), vec2(16.0, 16.0)), Icon::Play, p.on_accent());
    let x = r.left() + 64.0;
    ui.painter().text(pos2(x, r.top() + 12.0), egui::Align2::LEFT_TOP, e.title(), Type::Strong.font(), p.text);
    ui.painter().galley(pos2(x, r.top() + 34.0), about, p.text_weak);
    resp.clicked()
}

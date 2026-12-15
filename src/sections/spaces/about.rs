//! The user's notes on a design, and what is known about its place.

use super::{model, title_of};
use crate::core::Cx;
use spaces::Origin;
use ui::theme::space;
use ui::widgets::{hint, property, property_with, scroll_body, section_label};

pub fn show(ui: &mut egui::Ui, cx: &mut Cx) {
    let scene = cx.session.project.scene();
    let Some(sp) = scene.space.clone() else { return };
    let mut name = scene.name.clone();
    scroll_body(ui, "notes", |ui| {
        property_with(ui, "Name", |ui| ui.add(egui::TextEdit::singleline(&mut name).desired_width(ui.available_width())));
        let scene = cx.session.project.scene_mut();
        if name != scene.name {
            scene.name = name;
        }
        ui.add_space(space::XS);
        if let Some(s) = &mut scene.space {
            let edit = egui::TextEdit::multiline(&mut s.notes).desired_rows(6).desired_width(f32::INFINITY).char_limit(20_000);
            ui.add(edit.hint_text("Ideas, colours, who it is for. Notes travel with the file you share."));
        }

        section_label(ui, "This place");
        property(ui, "Where", title_of(cx.lib, &sp.place));
        property(ui, "Kind", if sp.place.nest { "Your nest" } else { "A shared space shrine" });
        property(ui, "Points", sp.place.points.to_string());
        match sp.place.area {
            Some(a) => property(ui, "Room", format!("{:.0} by {:.0}, {:.0} high. A kid is one and a half units tall", a.size[0], a.size[2], a.size[1])),
            None => property(ui, "Room", "The whole level"),
        }
        if !sp.place.nest && !sp.place.open {
            hint(ui, "Its shrine is not open when the level loads. The game opens it for an event or after a quest, so this app does not post to it.");
        }
        if let Some(items) = &cx.lib.items {
            let lent: Vec<&str> = items.all().iter().filter(|i| i.can_place() && (sp.place.lends.contains(&i.def) || i.is_free_in(&sp.place.level))).map(|i| i.title.as_str()).collect();
            if !lent.is_empty() {
                let more = if lent.len() > 12 { format!(" and {} more", lent.len() - 12) } else { String::new() };
                property(ui, "Lends", format!("{}{more}", lent[..lent.len().min(12)].join(", ")));
            }
        }
        origin(ui, cx, &sp);
    });
}

/// For a layout from the game whose origin may have been guessed wrong.
fn origin(ui: &mut egui::Ui, cx: &mut Cx, sp: &crate::core::project::Space) {
    let of = sp.place.origins();
    if !sp.from_game || of.len() < 2 {
        return;
    }
    section_label(ui, "Measured from");
    hint(ui, "If what you loaded floats or stands in the wrong spot, the game measures from somewhere else. Try another.");
    let now = sp.origin.unwrap_or(of[0]);
    let mut to = now;
    egui::ComboBox::from_id_salt("origin").width(ui.available_width()).selected_text(now.label()).show_ui(ui, |ui| {
        for o in of {
            ui.selectable_value(&mut to, o, Origin::label(o));
        }
    });
    let sure = sp.origin.is_some();
    if to != now || (!sure && ui.button("This is right").on_hover_text("Everything stands where it does in the game").clicked()) {
        model::measure(cx.session.project.scene_mut(), to);
        cx.prefs.spaces.origins.insert(super::prefs::key(&sp.place), to);
    }
}

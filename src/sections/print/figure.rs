//! Who is printed and how the body is made solid.

use super::Print;
use super::subject;
use crate::core::{Action, Cx, Section};
use crate::stage::{Stage, clips};
use egui::{Rect, Sense, pos2, vec2};
use print::{CutAt, Detail, LoosePieces, PostMode, PrintSettings};
use ui::icon::{Icon, icon_button, icon_text_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{ValueFormat, count, empty_state, fold, hint, paint_text, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};

pub(super) const MM: ValueFormat = ValueFormat::unit(0, " mm");
pub(super) const TENTH: ValueFormat = ValueFormat::unit(1, " mm");
pub(super) const HUNDREDTH: ValueFormat = ValueFormat::unit(2, " mm");

impl Print {
    pub(super) fn figure_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        if subject::kid(&cx.session.project).is_none() {
            empty_state(ui, Icon::Kid, "Nobody to print", "Add a kid in Avatar; it is put on the stand from there.", None);
            return;
        }
        scroll_body(ui, "print-figure", |ui| {
            self.who(ui, cx);
            let d = PrintSettings::default();
            let s = &mut cx.session.project.print.settings;
            section_label(ui, "Size");
            slider_row(ui, "Height", &mut s.height, 40.0..=300.0, d.height, MM);
            toggle_row(ui, "Count the stand in the height", &mut s.height_includes_stand);
            property_with(ui, "Detail", |ui| segmented(ui, &mut s.detail, &Detail::ALL.map(|d| (d, d.label()))));
            // The grid is what limits fine detail such as hems and eyes; triangles only follow it.
            let made = self.press.made.as_ref().filter(|m| m.settings.detail == s.detail && m.settings.height == s.height);
            hint(ui, detail_note(s.detail, s.height, made.map(|m| m.figure.assembled.triangles.len())));
            section_label(ui, "Colours");
            self.colours(ui, &mut s.palette);
            section_label(ui, "Thin parts");
            slider_row(ui, "Thicken to", &mut s.min_wall, 0.4..=3.0, d.min_wall, TENTH);
            hint(ui, "Capes, hair and sleeves are thin sheets in the game. They are thickened inwards and outwards to this.");
            slider_row(ui, "Soften joins", &mut s.blend, 0.0..=3.0, d.blend, TENTH);
            property_with(ui, "Loose bits", |ui| segmented(ui, &mut s.loose, &[(LoosePieces::Connect, "Tie on"), (LoosePieces::Remove, "Leave out")]));
            fold(ui, "Post under the figure", false, |ui| {
                let (p, d) = (&mut s.post, &d.post);
                property_with(ui, "Post", |ui| segmented(ui, &mut p.mode, &[(PostMode::Auto, "When needed"), (PostMode::On, "Always"), (PostMode::Off, "Never")]));
                ui.add_enabled_ui(p.mode != PostMode::Off, |ui| {
                    slider_row(ui, "Thickness", &mut p.diameter, 1.0..=12.0, d.diameter, TENTH);
                    slider_row(ui, "Raises by", &mut p.lift, 0.0..=60.0, d.lift, MM);
                });
                hint(ui, "Holds a kid that jumps, flies or stands on its toes.");
            });
            fold(ui, "Hollow", false, |ui| {
                let (h, d) = (&mut s.hollow, &d.hollow);
                toggle_row(ui, "Hollow inside", &mut h.enabled);
                ui.add_enabled_ui(h.enabled, |ui| {
                    slider_row(ui, "Wall", &mut h.wall, 0.8..=6.0, d.wall, TENTH);
                    let mut n = h.drain_holes as f32;
                    slider_row(ui, "Drain holes", &mut n, 0.0..=6.0, d.drain_holes as f32, ValueFormat::plain(0));
                    h.drain_holes = n.round() as u32;
                    slider_row(ui, "Hole width", &mut h.drain_diameter, 1.0..=8.0, d.drain_diameter, TENTH);
                    slider_row(ui, "Hole height", &mut h.drain_height, 5.0..=200.0, d.drain_height, MM);
                });
                hint(ui, "Saves resin. Liquid resin has to run out, so keep at least two holes.");
            });
            let top = self.press.made.as_ref().map_or(s.height, |m| m.figure.assembled.bounds().1.z);
            fold(ui, "Cut into pieces", false, |ui| cuts(ui, s, top));
        });
    }

    /// The kid, its picture and the moment of its emote.
    fn who(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(kid) = subject::kid(&cx.session.project).cloned() else { return };
        let p = palette();
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 110.0), Sense::hover());
        let pic = Rect::from_min_size(r.min, vec2(84.0, 110.0));
        ui.painter().rect_filled(pic, 4.0, p.widget);
        match &self.subject.portrait {
            Some(t) => {
                ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => {
                paint_text(ui.painter(), pic.left_center() + vec2(8.0, 0.0), "Loading", Type::Caption.font(), p.text_weak, 70.0);
            }
        }
        let side = Rect::from_min_max(pos2(pic.right() + space::M, r.top()), r.max);
        let mut ui2 = ui.new_child(egui::UiBuilder::new().max_rect(side).id_salt("who"));
        let ui2 = &mut ui2;
        let project = &mut cx.session.project;
        let mut chosen = kid.id;
        egui::ComboBox::from_id_salt("print-kid").width(side.width()).selected_text(&kid.name).show_ui(ui2, |ui| {
            let many = project.scenes.len() > 1;
            for s in &project.scenes {
                for k in &s.kids {
                    let label = if many { format!("{} in {}", k.name, s.name) } else { k.name.clone() };
                    ui.selectable_value(&mut chosen, k.id, label);
                }
            }
        });
        if chosen != kid.id {
            (project.print.kid, project.print.moment) = (Some(chosen), None);
        }
        let label = if kid.play.clips.is_empty() { "Standing" } else { kid.play.label.as_str() };
        ui2.add(egui::Label::new(Type::Body.weak(label)).truncate());
        ui2.horizontal(|ui| {
            if icon_text_button(ui, Icon::Kid, "Change in Avatar").on_hover_text("Dress, pose and pick emotes there; the figure follows").clicked() {
                cx.act(Action::SelectKid(kid.id));
                cx.go(Section::Avatar);
            }
        });
        if clips::lengths(&kid.play.clips, kid.play.looping, cx.lib).iter().sum::<f32>() > 0.0 {
            let plan = &mut cx.session.project.print;
            let start = kid.play.paused.unwrap_or(0.0);
            let mut m = subject::moment(plan, &kid);
            if slider_row(ui, "Moment", &mut m, 0.0..=1.0, start, ValueFormat::PERCENT) {
                plan.moment = Some(m.clamp(0.0, 1.0));
            }
        }
        toggle_row(ui, "Catch the wind in the clothes", &mut cx.session.project.print.wind);
    }

    fn colours(&self, ui: &mut egui::Ui, palette: &mut Option<u32>) {
        let mut few = palette.is_some();
        property_with(ui, "Use", |ui| {
            if segmented(ui, &mut few, &[(false, "Every colour"), (true, "A few")]) {
                *palette = few.then_some(4);
            }
        });
        let Some(n) = palette else {
            hint(ui, "For full-colour printing services. A printer with several spools needs a few.");
            return;
        };
        let mut v = *n as f32;
        slider_row(ui, "Spools", &mut v, 2.0..=8.0, 4.0, ValueFormat::plain(0));
        *n = v.round().clamp(2.0, 8.0) as u32;
        let Some(found) = self.press.made.as_ref().and_then(|m| m.figure.palette.as_ref()) else { return };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        let total: f32 = found.shares.iter().sum::<f32>().max(1e-6);
        // Small shares still get a visible bit of the bar.
        let least = 0.04;
        let widths: Vec<f32> = found.shares.iter().map(|s| (s / total).max(least)).collect();
        let sum: f32 = widths.iter().sum();
        let mut x = r.left();
        for ((c, share), w) in found.colors.iter().zip(&found.shares).zip(&widths) {
            let cell = Rect::from_min_size(pos2(x, r.top()), vec2(r.width() * w / sum, r.height()));
            ui.painter().rect_filled(cell.shrink2(vec2(1.0, 0.0)), 2.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
            let id = ui.scope_id().with(("spool", x.to_bits()));
            ui.interact(cell, id, Sense::hover()).on_hover_text(format!("#{:02x}{:02x}{:02x}, {:.0}% of the surface", c[0], c[1], c[2], share / total * 100.0));
            x = cell.right();
        }
    }
}

fn cuts(ui: &mut egui::Ui, s: &mut PrintSettings, top: f32) {
    toggle_row(ui, "Print in pieces that plug together", &mut s.split.enabled);
    let d = PrintSettings::default().split;
    let on = s.split.enabled;
    let split = &mut s.split;
    ui.add_enabled_ui(on, |ui| {
        let mut gone = None;
        for (i, c) in split.cuts.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let row = ui.available_width() - ui::icon::icon_side(ui.ctx()) - 4.0;
                    ui.allocate_ui(vec2(row, 24.0), |ui| match c {
                        CutAt::Height(z) => {
                            slider_row(ui, "At height", z, 2.0..=top.max(10.0), top * 0.5, MM);
                        }
                        CutAt::Neck => property_with(ui, "At the", |ui| drop(ui.label("Neck"))),
                        CutAt::Waist => property_with(ui, "At the", |ui| drop(ui.label("Waist"))),
                        CutAt::Plane { .. } => property_with(ui, "At a", |ui| drop(ui.label("Slanted plane"))),
                    });
                    if icon_button(ui, Icon::Close, "Remove this cut").clicked() {
                        gone = Some(i);
                    }
                });
            });
        }
        if let Some(i) = gone {
            split.cuts.remove(i);
        }
        ui.add_enabled_ui(split.cuts.len() < 6, |ui| {
            ui.horizontal(|ui| {
                ui.label(Type::Body.weak("Add a cut"));
                for (name, c) in [("Neck", CutAt::Neck), ("Waist", CutAt::Waist)] {
                    if ui.add_enabled(!split.cuts.contains(&c), egui::Button::new(name)).clicked() {
                        split.cuts.push(c);
                    }
                }
                if ui.button("Height").on_hover_text("Then drag its line in the view").clicked() {
                    split.cuts.push(CutAt::Height((top * 0.5).round()));
                }
            });
        });
        slider_row(ui, "Peg width", &mut split.peg_diameter, 2.0..=12.0, d.peg_diameter, TENTH);
        slider_row(ui, "Peg length", &mut split.peg_length, 2.0..=16.0, d.peg_length, TENTH);
        slider_row(ui, "Gap", &mut split.tolerance, 0.0..=0.5, d.tolerance, HUNDREDTH);
        hint(ui, "The gap is left around every peg. Printers that lay plastic thickly need more.");
    });
}

/// What a detail level means for this height: the grid it works on and what it made.
pub(super) fn detail_note(detail: Detail, height: f32, triangles: Option<usize>) -> String {
    let grid = format!("{:.2} mm grid; anything thinner than about three cells blurs.", detail.cell_mm(height));
    match triangles {
        Some(n) => format!("{grid} {} triangles.", count(n)),
        None => grid,
    }
}

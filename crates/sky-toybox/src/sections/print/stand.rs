//! The base under the feet, and what is written on it.

use super::Print;
use super::figure::{MM, TENTH};
use crate::core::{Cx, Letters, Pick};
use egui::{Rect, Sense, Shape, Stroke, pos2, vec2};
use sky_print::{PrintSettings, StandShape, TextPlace, TextStyle};
use sky_ui::icon::{Icon, icon_button};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{ValueFormat, hint, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};

const ACROSS: usize = 4;

impl Print {
    pub(super) fn stand_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let built = self.press.made.as_ref().map(|m| m.figure.stand_diameter);
        scroll_body(ui, "print-stand", |ui| {
            let d = PrintSettings::default();
            let plan = &mut cx.session.project.print;
            let s = &mut plan.settings.stand;
            section_label(ui, "Shape");
            shapes(ui, &mut s.shape, s.seed);
            let none = s.shape == StandShape::None;
            if matches!(s.shape, StandShape::Cloud | StandShape::Stone) {
                property_with(ui, "Outline", |ui| {
                    if icon_button(ui, Icon::Dice, "Another outline").clicked() {
                        s.seed = s.seed % 999 + 1;
                    }
                    ui.label(Type::Body.weak(format!("No. {}", s.seed)));
                });
            }
            if none {
                slider_row(ui, "Cut off feet", &mut s.sink, 0.1..=5.0, d.stand.sink, TENTH);
                hint(ui, "The feet are cut flat so that the figure stands by itself.");
                return;
            }
            property_with(ui, "Width", |ui| {
                let mut own = s.diameter.is_some();
                let now = built.unwrap_or(50.0).max(10.0);
                if segmented(ui, &mut own, &[(false, "Fits the feet"), (true, "Own")]) {
                    s.diameter = own.then_some(now.round());
                }
                match &mut s.diameter {
                    Some(v) => drop(ui.add(MM.drag(v, 15.0..=200.0))),
                    None => drop(ui.label(Type::Caption.weak(format!("{now:.0} mm")))),
                }
            });
            slider_row(ui, "Height", &mut s.height, 2.0..=30.0, d.stand.height, TENTH);
            slider_row(ui, "Edge", &mut s.bevel, 0.0..=5.0, d.stand.bevel, TENTH);
            slider_row(ui, "Step", &mut s.step, -5.0..=10.0, d.stand.step, TENTH);
            if s.step != 0.0 {
                slider_row(ui, "Step inset", &mut s.step_inset, 1.0..=15.0, d.stand.step_inset, TENTH);
            }
            slider_row(ui, "Feet sink in", &mut s.sink, 0.1..=5.0, d.stand.sink, TENTH);
            property_with(ui, "Colour", |ui| ui.color_edit_button_srgb(&mut s.color));

            section_label(ui, "Name");
            let t = &mut plan.settings.text;
            ui.add(egui::TextEdit::singleline(&mut t.text).hint_text("A name or a few words").char_limit(60).desired_width(f32::INFINITY));
            ui.add_space(space::XS);
            ui.add_enabled_ui(!t.text.trim().is_empty(), |ui| {
                property_with(ui, "Where", |ui| segmented(ui, &mut t.place, &[(TextPlace::Rim, "On the side"), (TextPlace::Top, "On top")]));
                if t.place == TextPlace::Top {
                    toggle_row(ui, "Follow the edge", &mut t.curved);
                }
                property_with(ui, "Letters", |ui| segmented(ui, &mut t.style, &[(TextStyle::Embossed, "Raised"), (TextStyle::Engraved, "Sunk in")]));
                slider_row(ui, if t.style == TextStyle::Embossed { "Raised by" } else { "Depth" }, &mut t.depth, 0.2..=3.0, d.text.depth, TENTH);
                property_with(ui, "Size", |ui| {
                    let mut own = t.size.is_some();
                    if segmented(ui, &mut own, &[(false, "As large as fits"), (true, "Own")]) {
                        t.size = own.then_some(5.0);
                    }
                    if let Some(v) = &mut t.size {
                        ui.add(TENTH.drag(v, 2.0..=30.0));
                    }
                });
                slider_row(ui, "Spacing", &mut t.spacing, -0.1..=0.6, d.text.spacing, ValueFormat::PERCENT);
                property_with(ui, "Typeface", |ui| {
                    let now = match &plan.letters {
                        Letters::Sans => "Sans".to_owned(),
                        Letters::Plain => "Plain strokes".to_owned(),
                        Letters::File(p) => p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                    };
                    let w = ui.available_width();
                    egui::ComboBox::from_id_salt("letters").width(w).truncate().selected_text(now).show_ui(ui, |ui| {
                        ui.selectable_value(&mut plan.letters, Letters::Sans, "Sans");
                        ui.selectable_value(&mut plan.letters, Letters::Plain, "Plain strokes");
                        if ui.button("Choose a font file\u{2026}").clicked() {
                            let from = std::path::Path::new("/usr/share/fonts");
                            let from = if from.is_dir() { from.to_path_buf() } else { cx.prefs.exports() };
                            self.picking_font = Some(Pick::open(cx.ctx, &from, "Choose a font", Some(("Fonts", &["ttf", "otf"]))));
                        }
                    });
                });
                property_with(ui, "Colour", |ui| ui.color_edit_button_srgb(&mut t.color));
            });
        });
    }
}

/// The stand shapes as they look from above, with the front at the bottom.
fn shapes(ui: &mut egui::Ui, current: &mut StandShape, seed: u32) {
    let p = palette();
    let gap = 4.0;
    let w = ((ui.available_width() - gap * (ACROSS as f32 - 1.0)) / ACROSS as f32).floor();
    for line in StandShape::ALL.chunks(ACROSS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &shape in line {
                let on = *current == shape;
                let (r, resp) = ui.allocate_exact_size(vec2(w, 58.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, shape.label()));
                ui.painter().rect(r, 4.0, p.tile_bg(on, resp.hovered()), p.tile_stroke(on, resp.hovered() || resp.has_focus()), egui::StrokeKind::Inside);
                let ink = Stroke::new(1.5, if on { p.text } else { p.text_weak });
                let icon = Rect::from_center_size(pos2(r.center().x, r.top() + 24.0), vec2(30.0, 30.0));
                if shape == StandShape::None {
                    // Two feet on a bare line.
                    let y = icon.bottom() - 8.0;
                    ui.painter().hline(icon.x_range(), y, ink);
                    for x in [-5.0, 5.0] {
                        ui.painter().vline(icon.center().x + x, y - 12.0..=y, ink);
                    }
                } else {
                    let ring = sky_print::outline(shape, icon.width(), seed, false, 0.0);
                    let points = ring.iter().map(|q| icon.center() + vec2(q.x, -q.y)).collect();
                    ui.painter().add(Shape::closed_line(points, ink));
                }
                let label = if shape == StandShape::RoundedSquare { "Square" } else { shape.label() };
                let c = if on { p.text } else { p.text_weak };
                ui.painter().text(pos2(r.center().x, r.bottom() - 9.0), egui::Align2::CENTER_CENTER, label, Type::Caption.font(), c);
                if resp.clicked() {
                    *current = shape;
                }
            }
        });
    }
}

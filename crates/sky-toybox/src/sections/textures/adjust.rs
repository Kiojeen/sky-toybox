//! Adjustments: previewed at once, kept out of the game's files, and either exported or made
//! into a repaint.

use super::Textures;
use super::parts::swatch;
use super::view::line;
use crate::core::Cx;
use egui::{Color32, DragValue, vec2};
use sky_data::game::texture::edits::{Edits, ResizeFilter};
use sky_ui::icon::{Icon, icon_button, icon_toggle, primary_button};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{ValueFormat, empty_state, hint, property_with, section_label, segmented, slider_row, toggle_row};

/// Close to the dyes the game sells.
const DYES: [(&str, [u8; 3]); 9] = [
    ("Red", [214, 58, 58]),
    ("Orange", [232, 140, 52]),
    ("Yellow", [236, 206, 72]),
    ("Green", [86, 182, 88]),
    ("Cyan", [72, 196, 210]),
    ("Blue", [66, 108, 222]),
    ("Purple", [150, 84, 210]),
    ("White", [240, 240, 240]),
    ("Black", [36, 36, 40]),
];

impl Textures {
    pub(super) fn adjust_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some((w, h)) = self.current.as_ref().map(|c| (c.raw.width, c.raw.height)) else {
            empty_state(ui, Icon::Contrast, "Nothing to adjust", "Open a texture first.", None);
            return;
        };
        let before = self.edits.clone();
        self.apply_row(ui, cx);
        self.colours(ui);
        let e = &mut self.edits;
        section_label(ui, "Levels");
        let part = ValueFormat::PERCENT;
        slider_row(ui, "Black from", &mut e.in_black, 0.0..=1.0, 0.0, part);
        slider_row(ui, "White from", &mut e.in_white, 0.0..=1.0, 1.0, part);
        slider_row(ui, "Midtones", &mut e.midtones, 0.1..=5.0, 1.0, ValueFormat::plain(2));
        slider_row(ui, "Darkest", &mut e.out_black, 0.0..=1.0, 0.0, part);
        slider_row(ui, "Lightest", &mut e.out_white, 0.0..=1.0, 1.0, part);
        section_label(ui, "Detail");
        slider_row(ui, "Blur", &mut e.blur, 0.0..=16.0, 0.0, ValueFormat::unit(1, " px"));
        slider_row(ui, "Sharpen", &mut e.sharpen, 0.0..=3.0, 0.0, ValueFormat::plain(2));
        self.alpha(ui);
        self.shape(ui, w, h);
        if self.edits != before {
            self.adjust(cx);
        }
    }

    /// What happens with the adjustments. Always the same height, so the sliders stay put.
    fn apply_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let on = !self.edits.is_identity();
        ui.horizontal(|ui| {
            let can = on && self.selected_texture().is_some() && self.painting.job.is_none();
            ui.add_enabled_ui(can, |ui| {
                let r = primary_button(ui, Icon::Brush, "Use as a repaint");
                if r.on_hover_text("Make them part of your own picture of this texture, which kids then wear").clicked() {
                    self.apply_adjustments(cx);
                }
            });
            ui.add_enabled_ui(on, |ui| {
                if ui.button("Reset").on_hover_text("Take all adjustments back").clicked() {
                    self.edits = Edits::default();
                }
            });
        });
        toggle_row(ui, "Keep them for the next texture", &mut self.out.keep_edits);
    }

    fn colours(&mut self, ui: &mut egui::Ui) {
        let e = &mut self.edits;
        section_label(ui, "Colour");
        slider_row(ui, "Hue", &mut e.hue, -180.0..=180.0, 0.0, ValueFormat::DEGREES);
        for (name, v) in [("Saturation", &mut e.saturation), ("Brightness", &mut e.brightness), ("Contrast", &mut e.contrast)] {
            slider_row(ui, name, v, -1.0..=1.0, 0.0, ValueFormat::PERCENT);
        }
        toggle_row(ui, "Invert", &mut e.invert);
        section_label(ui, "Dye");
        property_with(ui, "Colour", |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            // As many as fit beside the button for any colour.
            let fit = ((ui.available_width() - 34.0) / 21.0).max(0.0) as usize;
            for (name, c) in DYES.into_iter().take(fit) {
                let on = e.tint == c && e.tint_strength > 0.0;
                if swatch(ui, Color32::from_rgb(c[0], c[1], c[2]), on, name) {
                    e.tint = c;
                    if e.tint_strength == 0.0 {
                        e.tint_strength = 0.8;
                    }
                }
            }
            if ui.color_edit_button_srgb(&mut e.tint).on_hover_text("Any colour").changed() && e.tint_strength == 0.0 {
                e.tint_strength = 0.8;
            }
        });
        slider_row(ui, "Amount", &mut e.tint_strength, 0.0..=1.0, 0.0, ValueFormat::PERCENT);
    }

    fn alpha(&mut self, ui: &mut egui::Ui) {
        section_label(ui, "Transparency");
        let e = &mut self.edits;
        toggle_row(ui, "Dark is transparent", &mut e.alpha_from_luma);
        toggle_row(ui, "Remove a colour", &mut e.remove_bg);
        if e.remove_bg {
            property_with(ui, "Colour", |ui| {
                ui.color_edit_button_srgb(&mut e.key_color);
                if icon_toggle(ui, self.view.pick_key, Icon::Pipette, "Pick it on the picture").clicked() {
                    (self.view.pick_key, self.view.crop_tool) = (!self.view.pick_key, false);
                }
            });
            slider_row(ui, "Tolerance", &mut e.key_tolerance, 0.0..=1.0, 0.1, ValueFormat::PERCENT);
            slider_row(ui, "Softness", &mut e.key_softness, 0.0..=1.0, 0.05, ValueFormat::PERCENT);
        }
    }

    /// Crop, turn, flip and size. `w` x `h` is the picture before any of it.
    fn shape(&mut self, ui: &mut egui::Ui, w: u32, h: u32) {
        section_label(ui, "Shape");
        let e = &mut self.edits;
        property_with(ui, "Crop", |ui| {
            if icon_toggle(ui, self.view.crop_tool, Icon::Crop, "Drag a rectangle on the picture").clicked() {
                (self.view.crop_tool, self.view.pick_key) = (!self.view.crop_tool, false);
            }
            match e.crop {
                Some([x, y, w, h]) => {
                    if icon_button(ui, Icon::Close, "Whole picture").clicked() {
                        e.crop = None;
                    }
                    ui.label(Type::Caption.weak(format!("{w} \u{d7} {h} from {x}, {y}")));
                }
                None => {
                    ui.label(Type::Caption.weak("Whole picture"));
                }
            }
        });
        property_with(ui, "Turn, flip", |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Undo, "Turn left").clicked() {
                e.rotate = (e.rotate + 3) % 4;
            }
            if icon_button(ui, Icon::Redo, "Turn right").clicked() {
                e.rotate = (e.rotate + 1) % 4;
            }
            line(ui);
            if flip_button(ui, e.flip_h, true) {
                e.flip_h = !e.flip_h;
            }
            if flip_button(ui, e.flip_v, false) {
                e.flip_v = !e.flip_v;
            }
            if e.rotate != 0 {
                ui.add_space(space::XS);
                ui.label(Type::Caption.weak(format!("{}\u{b0}", u32::from(e.rotate) * 90)));
            }
        });
        let (bw, bh) = Edits { resize: None, ..e.clone() }.output_size(w, h);
        let mut on = e.resize.is_some();
        if toggle_row(ui, "Change the size", &mut on) {
            e.resize = on.then_some([bw, bh]);
        }
        let Some([w, h]) = &mut e.resize else { return };
        let id = egui::Id::unique("texture-resize-free");
        let mut free = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        property_with(ui, "Size", |ui| {
            let old = (*w, *h);
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add_sized([62.0, 22.0], DragValue::new(w).range(1..=8192));
            ui.label("\u{d7}");
            ui.add_sized([62.0, 22.0], DragValue::new(h).range(1..=8192));
            if icon_toggle(ui, !free, Icon::Link, "Keep the proportions").clicked() {
                free = !free;
                ui.data_mut(|d| d.insert_temp(id, free));
            }
            if !free {
                let aspect = bw as f32 / bh.max(1) as f32;
                if *w != old.0 {
                    *h = ((*w as f32 / aspect).round() as u32).max(1);
                } else if *h != old.1 {
                    *w = ((*h as f32 * aspect).round() as u32).max(1);
                }
            }
        });
        property_with(ui, "", |ui| {
            for (name, k) in [("Quarter", 0.25f32), ("Half", 0.5), ("Double", 2.0)] {
                if ui.button(Type::Caption.text(name)).clicked() {
                    let by = |v: u32| ((v as f32 * k).round() as u32).max(1);
                    (*w, *h) = (by(bw), by(bh));
                }
            }
        });
        property_with(ui, "Filter", |ui| segmented(ui, &mut e.filter, &ResizeFilter::ALL.map(|f| (f, f.label()))));
        hint(ui, "A repaint keeps the game's size. This is for exports.");
    }
}

/// Two triangles on either side of the mirror line.
fn flip_button(ui: &mut egui::Ui, on: bool, across: bool) -> bool {
    let p = palette();
    let tip = if across { "Flip left to right" } else { "Flip top to bottom" };
    let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tip));
    let fill = if on { p.select_bg } else if r.hovered() { p.widget_hover } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, 4.0, fill);
    let at = |x: f32, y: f32| rect.center() + if across { vec2(x, y) } else { vec2(y, x) };
    let ink = if on || r.hovered() { p.text } else { p.text_weak };
    let edge = egui::Stroke::new(1.3, ink);
    ui.painter().add(egui::Shape::convex_polygon(vec![at(-2.0, -5.0), at(-2.0, 5.0), at(-7.0, 5.0)], ink, egui::Stroke::NONE));
    ui.painter().add(egui::Shape::closed_line(vec![at(2.5, -4.5), at(2.5, 4.5), at(7.0, 4.5)], edge));
    r.on_hover_text(tip).clicked()
}

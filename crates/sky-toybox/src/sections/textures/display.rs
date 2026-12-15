//! How the picture is shown. Nothing here changes what is exported, except a lone channel.

use super::Textures;
use super::load::{AlphaMode, NormalView, ViewState};
use super::parts::swatch;
use crate::core::Cx;
use egui::{Color32, Sense, Stroke, vec2};
use sky_ui::icon::{Icon, icon_text_button};
use sky_ui::palette;
use sky_ui::theme::{height, space};
use sky_ui::widgets::{ValueFormat, hint, property_with, section_label, segmented, slider_row, toggle_row};

const GROUNDS: [(&str, Color32); 4] =
    [("Black", Color32::BLACK), ("Dark", Color32::from_rgb(40, 42, 48)), ("Grey", Color32::from_gray(128)), ("White", Color32::WHITE)];

impl Textures {
    pub(super) fn view_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let one_channel = self.current.as_ref().is_some_and(|c| c.decoded.single_channel);
        let v = &mut self.view;
        section_label(ui, "Transparency");
        property_with(ui, "Alpha", |ui| {
            segmented(ui, &mut v.alpha, &[(AlphaMode::Straight, "Straight"), (AlphaMode::Premultiplied, "Premultiplied"), (AlphaMode::Ignore, "Ignore")])
        });
        ui.add_enabled_ui(v.alpha != AlphaMode::Ignore, |ui| {
            property_with(ui, "Behind it", |ui| {
                if segmented(ui, &mut v.checker, &[(true, "Checker"), (false, "Colour")]) {
                    cx.prefs.textures.checker = v.checker;
                }
            });
            if !v.checker {
                property_with(ui, "", |ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    for (name, c) in GROUNDS {
                        if swatch(ui, c, v.bg == c, name) {
                            v.bg = c;
                        }
                    }
                    ui.color_edit_button_srgba(&mut v.bg).on_hover_text("Any colour");
                });
            }
        });
        if one_channel {
            property_with(ui, "One channel", |ui| segmented(ui, &mut v.mask_as_alpha, &[(false, "As grey"), (true, "As alpha")]));
        }

        section_label(ui, "Tone");
        property_with(ui, "Data", |ui| segmented(ui, &mut v.linear, &[(false, "As stored"), (true, "Linear")]));
        slider_row(ui, "Exposure", &mut v.exposure, -8.0..=8.0, 0.0, ValueFormat::unit(1, " EV"));
        slider_row(ui, "Gamma", &mut v.gamma, 0.2..=5.0, 1.0, ValueFormat::plain(2));
        toggle_row(ui, "Invert", &mut v.invert);
        toggle_row(ui, "Heat colours", &mut v.false_color);
        if v.false_color && v.single_channel().is_none() && !one_channel {
            hint(ui, "Heat colours show one channel. Choose R, G, B or A above the picture.");
        }

        section_label(ui, "Normal maps");
        property_with(ui, "Show", |ui| segmented(ui, &mut v.normal, &[(NormalView::Off, "As it is"), (NormalView::Rebuilt, "With blue"), (NormalView::Lit, "Lit")]));
        if v.normal != NormalView::Off {
            toggle_row(ui, "Flip green", &mut v.flip_green);
        }
        if v.normal == NormalView::Lit {
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                light_pad(ui, &mut v.light_az, &mut v.light_el);
                ui.vertical(|ui| {
                    ui.add_space(space::S);
                    hint(ui, "Drag in the disc to move the light.");
                    ui.label(sky_ui::theme::Type::Caption.weak(format!("From {:.0}\u{b0}, {:.0}\u{b0} high", v.light_az, v.light_el)));
                });
            });
        }

        section_label(ui, "Picture");
        let tiled = v.tile;
        toggle_row(ui, "Repeat 3 \u{d7} 3", &mut v.tile);
        v.fit_pending |= tiled != v.tile;
        if v.tile {
            toggle_row(ui, "Mark where it repeats", &mut v.seams);
        }
        if toggle_row(ui, "Pixel grid from 800%", &mut v.grid) {
            cx.prefs.textures.pixel_grid = v.grid;
        }
        toggle_row(ui, "Smooth when enlarged", &mut v.smooth);
        if self.sprites_here() > 0 {
            toggle_row(ui, "Outline its sprites", &mut self.view.outlines);
        }

        ui.add_space(space::M);
        if icon_text_button(ui, Icon::Undo, "Reset the view").clicked() {
            let (mip, surface, before) = (self.view.mip, self.view.surface, self.view.before);
            let (compare, compare_source) = (self.view.compare, self.view.compare_source);
            self.view = ViewState { mip, surface, before, compare, compare_source, ..ViewState::default() };
            (cx.prefs.textures.pixel_grid, cx.prefs.textures.checker) = (self.view.grid, self.view.checker);
        }
    }
}

/// A disc to drag the light on: the middle is straight on, the rim is flat along the surface.
fn light_pad(ui: &mut egui::Ui, az: &mut f32, el: &mut f32) {
    let p = palette();
    let side = height::ROW * 3.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Light direction"));
    let (c, r) = (rect.center(), side * 0.5 - 2.0);
    ui.painter().circle(c, r, p.inset, Stroke::new(1.0, p.hairline));
    ui.painter().circle_stroke(c, r * 0.5, Stroke::new(1.0, p.hairline));
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
        let d = (at - c) / r;
        *az = (-d.y).atan2(d.x).to_degrees();
        *el = ((1.0 - d.length().min(1.0)) * 90.0).clamp(5.0, 90.0);
    }
    let a = az.to_radians();
    let dot = c + vec2(a.cos(), -a.sin()) * (1.0 - *el / 90.0) * r;
    ui.painter().line_segment([c, dot], Stroke::new(1.0, p.text_weak));
    ui.painter().circle(dot, 5.0, p.accent, Stroke::new(1.5, p.region));
}

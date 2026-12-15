//! Light, sky and wind of the open scene.

use super::tiles::{colour, swatch};
use crate::core::Cx;
use crate::stage::Stage;
use sky_data::kid::wind::WindPreset;
use sky_data::look::{BackgroundMode, LightRig, LightingPreset};
use sky_ui::theme::space;
use sky_ui::widgets::{ValueFormat, fold, hint, property_with, scroll_body, segmented, slider_row, toggle_row};

/// Backdrop colours worth a click: green and blue screen, white, grey, black, and two papers.
const FLAT: [[f32; 3]; 7] =
    [[0.0, 0.69, 0.25], [0.0, 0.28, 0.73], [1.0, 1.0, 1.0], [0.5, 0.5, 0.5], [0.03, 0.03, 0.04], [0.91, 0.87, 0.80], [0.78, 0.84, 0.90]];

pub fn show(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
    scroll_body(ui, "light", |ui| {
        let scene = cx.session.project.scene_mut();
        fold(ui, "Light", true, |ui| {
            property_with(ui, "Mood", |ui| {
                egui::ComboBox::from_id_salt("mood").width(ui.available_width()).selected_text(mood(scene.lighting)).show_ui(ui, |ui| {
                    for l in LightingPreset::ALL {
                        ui.selectable_value(&mut scene.lighting, l, mood(l));
                    }
                });
            });
            let (rig, base) = (&mut scene.rig, LightRig::default());
            slider_row(ui, "Sun", &mut rig.key, 0.0..=2.5, base.key, ValueFormat::PERCENT);
            slider_row(ui, "Sky", &mut rig.fill, 0.0..=2.5, base.fill, ValueFormat::PERCENT);
            slider_row(ui, "Edge light", &mut rig.rim, 0.0..=3.0, base.rim, ValueFormat::PERCENT);
            slider_row(ui, "Brightness", &mut rig.exposure, 0.4..=2.0, base.exposure, ValueFormat::PERCENT);
            tint(ui, "Sun colour", &mut rig.key_color, [1.0, 0.93, 0.82]);
            tint(ui, "Edge colour", &mut rig.rim_color, [0.75, 0.87, 1.0]);
            toggle_row(ui, "Aim the sun by hand", &mut rig.custom_direction);
            if rig.custom_direction {
                slider_row(ui, "Around", &mut rig.azimuth_deg, -180.0..=180.0, base.azimuth_deg, ValueFormat::DEGREES);
                slider_row(ui, "Height", &mut rig.elevation_deg, -10.0..=89.0, base.elevation_deg, ValueFormat::DEGREES);
            }
            if *rig != base && ui.button("Reset the light").clicked() {
                *rig = base;
            }
        });
        fold(ui, "Background", true, |ui| {
            if scene.level.is_none() {
                property_with(ui, "Set", |ui| {
                    let now = stage.presets.iter().find(|p| p.id == scene.stage).map_or("Clean Studio", |p| p.name.as_str());
                    egui::ComboBox::from_id_salt("set").width(ui.available_width()).selected_text(now).show_ui(ui, |ui| {
                        for p in &stage.presets {
                            ui.selectable_value(&mut scene.stage, p.id.clone(), &p.name);
                        }
                    });
                });
            } else {
                hint(ui, "The set is the level. Pick \u{201c}No level\u{201d} under Levels to go back to the studio.");
            }
            background(ui, &mut scene.background);
            if scene.level.is_none() {
                toggle_row(ui, "Round stand", &mut scene.pedestal);
            }
        });
        fold(ui, "Wind", true, |ui| {
            let w = &mut scene.wind;
            toggle_row(ui, "Wind in clothes and hair", &mut w.enabled);
            if !w.enabled {
                return;
            }
            let mut preset = w.preset;
            if segmented(ui, &mut preset, &WindPreset::ALL.map(|p| (p, p.label()))) {
                (w.preset, w.strength, w.gustiness) = (preset, preset.strength(), preset.gustiness());
            }
            hint(ui, w.preset.hint());
            slider_row(ui, "Strength", &mut w.strength, 0.0..=2.5, w.preset.strength(), ValueFormat::PERCENT);
            slider_row(ui, "Gusts", &mut w.gustiness, 0.0..=1.0, w.preset.gustiness(), ValueFormat::PERCENT);
            slider_row(ui, "Blows to", &mut w.direction_deg, 0.0..=360.0, sky_data::kid::wind::WindSettings::default().direction_deg, ValueFormat::DEGREES);
            slider_row(ui, "Pace", &mut w.speed, 0.25..=4.0, 1.0, ValueFormat::unit(2, "x"));
        });
        ui.add_space(space::M);
    });
}

pub fn mood(l: LightingPreset) -> &'static str {
    match l {
        LightingPreset::AutoFromMap => "From the set or level",
        _ => l.label(),
    }
}

/// A colour of the user's, or the mood's own.
fn tint(ui: &mut egui::Ui, name: &str, c: &mut Option<[f32; 3]>, first: [f32; 3]) {
    property_with(ui, name, |ui| {
        let mut own = c.is_some();
        if ui.push_id(name, |ui| segmented(ui, &mut own, &[(false, "From mood"), (true, "Own")])).inner {
            *c = own.then_some(first);
        }
        if let Some(rgb) = c {
            ui.color_edit_button_rgb(rgb);
        }
    });
}

fn background(ui: &mut egui::Ui, b: &mut BackgroundMode) {
    #[derive(Clone, Copy, PartialEq)]
    enum K {
        Sky,
        Flat,
        Blend,
        Clear,
    }
    let mut k = match b {
        BackgroundMode::Environment => K::Sky,
        BackgroundMode::Solid { .. } => K::Flat,
        BackgroundMode::Gradient { .. } => K::Blend,
        BackgroundMode::Transparent => K::Clear,
    };
    if segmented(ui, &mut k, &[(K::Sky, "Sky"), (K::Flat, "Colour"), (K::Blend, "Blend"), (K::Clear, "None")]) {
        *b = match k {
            K::Sky => BackgroundMode::Environment,
            K::Flat => BackgroundMode::Solid { color: FLAT[3] },
            K::Blend => BackgroundMode::Gradient { top: [0.30, 0.42, 0.62], bottom: [0.90, 0.80, 0.72] },
            K::Clear => BackgroundMode::Transparent,
        };
    }
    match b {
        BackgroundMode::Solid { color } => {
            ui.horizontal(|ui| {
                for c in FLAT {
                    if swatch(ui, c, super::tiles::same_colour(c, *color), 20.0).clicked() {
                        *color = c;
                    }
                }
                ui.color_edit_button_rgb(color);
            });
        }
        BackgroundMode::Gradient { top, bottom } => {
            property_with(ui, "Top", |ui| ui.color_edit_button_rgb(top));
            property_with(ui, "Bottom", |ui| ui.color_edit_button_rgb(bottom));
            // A preview the width of the panel says more than two small squares.
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::hover());
            let mut m = egui::Mesh::default();
            let (a, z) = (colour(*top), colour(*bottom));
            for (p, c) in [(r.left_top(), a), (r.right_top(), z), (r.right_bottom(), z), (r.left_bottom(), a)] {
                m.colored_vertex(p, c);
            }
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            ui.painter().add(m);
        }
        BackgroundMode::Transparent => {
            hint(ui, "Pictures and PNG, GIF and ProRes 4444 recordings keep the see-through background.");
        }
        BackgroundMode::Environment => {}
    }
}

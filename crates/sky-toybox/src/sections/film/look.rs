//! How a shot looks: style, light, wind and colour. Each keeps the scene's unless changed.

use super::Film;
use crate::core::Cx;
use crate::sections::studio::light::{level_light, mood};
use crate::stage::Stage;
use sky_data::kid::wind::WindPreset;
use sky_data::look::{LightRig, LightingPreset};
use sky_film::Grade;
use sky_ui::icon::Icon;
use sky_ui::widgets::{ValueFormat, empty_state, fold, hint, property_with, scroll_body, segmented, slider_row};

/// Colour finishes to start from.
const GRADES: [(&str, Grade); 8] = {
    const N: Grade = Grade { exposure: 0.0, contrast: 0.0, saturation: 0.0, warmth: 0.0, vignette: 0.0, grain: 0.0 };
    [
        ("None", N),
        ("Golden", Grade { warmth: 0.45, saturation: 0.12, contrast: 0.08, vignette: 0.2, ..N }),
        ("Moonlit", Grade { exposure: -0.35, warmth: -0.5, saturation: -0.15, contrast: 0.1, vignette: 0.3, ..N }),
        ("Faded", Grade { exposure: 0.12, contrast: -0.28, saturation: -0.3, warmth: 0.12, grain: 0.25, ..N }),
        ("Bold", Grade { contrast: 0.28, saturation: 0.3, vignette: 0.12, ..N }),
        ("Dream", Grade { exposure: 0.3, contrast: -0.22, saturation: 0.1, warmth: 0.15, vignette: 0.15, ..N }),
        ("Old film", Grade { contrast: 0.15, saturation: -0.55, warmth: 0.4, vignette: 0.5, grain: 0.6, ..N }),
        ("Grey", Grade { contrast: 0.2, saturation: -1.0, vignette: 0.2, grain: 0.2, ..N }),
    ]
};

/// "The scene's" or its own. Returns true when the shot has its own.
fn own<T>(ui: &mut egui::Ui, key: &str, v: &mut Option<T>, start: impl FnOnce() -> T) -> bool {
    let mut on = v.is_some();
    property_with(ui, key, |ui| {
        if ui.push_id(key, |ui| segmented(ui, &mut on, &[(false, "The scene's"), (true, "Own")])).inner {
            *v = on.then(start);
        }
    });
    v.is_some()
}

impl Film {
    pub(super) fn look(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some((i, _)) = self.now(&cx.session.project.film) else {
            empty_state(ui, Icon::Film, "No shot yet", "Add a shot first; its look is set here.", None);
            return;
        };
        let scene = cx.session.project.film.shots[i].scene;
        let scene = cx.session.project.scene_by_id(scene).unwrap_or(cx.session.project.scene());
        let (style, lighting, rig, wind) = (scene.style, scene.lighting, scene.rig, scene.wind);
        let level = scene.level.is_some().then(|| scene.level_look.clone());
        scroll_body(ui, "film-look", |ui| {
            let shots = &mut cx.session.project.film.shots;
            fold(ui, "Colour", true, |ui| {
                let g = &mut shots[i].look.grade;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for (name, grade) in GRADES {
                        if ui.add(egui::Button::selectable(*g == grade, name)).clicked() {
                            *g = grade;
                        }
                    }
                });
                slider_row(ui, "Exposure", &mut g.exposure, -2.0..=2.0, 0.0, ValueFormat::plain(2));
                slider_row(ui, "Contrast", &mut g.contrast, -1.0..=1.0, 0.0, ValueFormat::PERCENT);
                slider_row(ui, "Saturation", &mut g.saturation, -1.0..=1.0, 0.0, ValueFormat::PERCENT);
                slider_row(ui, "Warmth", &mut g.warmth, -1.0..=1.0, 0.0, ValueFormat::PERCENT);
                slider_row(ui, "Dark corners", &mut g.vignette, 0.0..=1.0, 0.0, ValueFormat::PERCENT);
                slider_row(ui, "Grain", &mut g.grain, 0.0..=1.0, 0.0, ValueFormat::PERCENT);
                let same = *g;
                if shots.iter().any(|s| s.look.grade != same)
                    && ui.button("Use for every shot").on_hover_text("Gives all shots these colours").clicked()
                {
                    shots.iter_mut().for_each(|s| s.look.grade = same);
                }
            });
            let look = &mut cx.session.project.film.shots[i].look;
            if let Some(scenes) = level {
                fold(ui, "Level light", true, |ui| {
                    if own(ui, "Light", &mut look.level, || scenes)
                        && let Some(l) = &mut look.level
                    {
                        level_light(ui, l, stage);
                    }
                });
            }
            fold(ui, "Light", true, |ui| {
                if own(ui, "Mood", &mut look.lighting, || lighting)
                    && let Some(l) = &mut look.lighting
                {
                    property_with(ui, "", |ui| {
                        egui::ComboBox::from_id_salt("shot-mood").width(ui.available_width()).selected_text(mood(*l)).show_ui(ui, |ui| {
                            for m in LightingPreset::ALL {
                                ui.selectable_value(l, m, mood(m));
                            }
                        });
                    });
                }
                if own(ui, "Balance", &mut look.rig, || rig)
                    && let Some(r) = &mut look.rig
                {
                    let base = LightRig::default();
                    slider_row(ui, "Sun", &mut r.key, 0.0..=2.5, base.key, ValueFormat::PERCENT);
                    slider_row(ui, "Sky", &mut r.fill, 0.0..=2.5, base.fill, ValueFormat::PERCENT);
                    slider_row(ui, "Edge light", &mut r.rim, 0.0..=3.0, base.rim, ValueFormat::PERCENT);
                    slider_row(ui, "Brightness", &mut r.exposure, 0.4..=2.0, base.exposure, ValueFormat::PERCENT);
                    sky_ui::widgets::toggle_row(ui, "Aim the sun by hand", &mut r.custom_direction);
                    if r.custom_direction {
                        slider_row(ui, "Around", &mut r.azimuth_deg, -180.0..=180.0, base.azimuth_deg, ValueFormat::DEGREES);
                        slider_row(ui, "Height", &mut r.elevation_deg, -10.0..=89.0, base.elevation_deg, ValueFormat::DEGREES);
                    }
                }
            });
            fold(ui, "Wind", true, |ui| {
                if own(ui, "Wind", &mut look.wind, || wind)
                    && let Some(w) = &mut look.wind
                {
                    w.enabled = true;
                    let mut preset = w.preset;
                    if segmented(ui, &mut preset, &WindPreset::ALL.map(|p| (p, p.label()))) {
                        (w.preset, w.strength, w.gustiness) = (preset, preset.strength(), preset.gustiness());
                    }
                    slider_row(ui, "Strength", &mut w.strength, 0.0..=2.5, w.preset.strength(), ValueFormat::PERCENT);
                    slider_row(ui, "Gusts", &mut w.gustiness, 0.0..=1.0, w.preset.gustiness(), ValueFormat::PERCENT);
                    slider_row(ui, "Blows to", &mut w.direction_deg, 0.0..=360.0, wind.direction_deg, ValueFormat::DEGREES);
                }
            });
            let mut mine = cx.session.project.film.shots[i].look.style;
            fold(ui, "Style", true, |ui| {
                if own(ui, "Drawn", &mut mine, || style) {
                    let now = mine.unwrap_or(style);
                    if let Some(s) = self.styles.pick(ui, cx, stage, now) {
                        mine = Some(s);
                    }
                } else {
                    hint(ui, format!("{}, as in the scene", style.label()));
                }
            });
            cx.session.project.film.shots[i].look.style = mine;
        });
    }
}

//! The effects: presets, the twelve effects in the order they work, and working them into the
//! sound for good.

use super::curve;
use super::deck::Deck;
use super::prefs::AudioPrefs;
use crate::core::Cx;
use egui::{Align, Layout, Rect, Sense, pos2, vec2};
use sky_audio::dsp::settings::{DistMode, FilterKind};
use sky_audio::dsp::{FxSettings, Preset, builtin_presets};
use sky_ui::icon::{Icon, icon_button, icon_toggle, paint_icon, primary_button};
use sky_ui::palette;
use sky_ui::theme::{Type, height, space};
use sky_ui::widgets::{PROPERTY_KEY_WIDTH, ValueFormat, paint_text, property_key, property_row, property_with, scroll_body, section_label, segmented, toggle_row, toggle_switch};
use std::ops::RangeInclusive;

const DB: ValueFormat = ValueFormat::unit(1, " dB");
const HZ: ValueFormat = ValueFormat::unit(0, " Hz");
const SLOW_HZ: ValueFormat = ValueFormat::unit(2, " Hz");
const MS: ValueFormat = ValueFormat::unit(0, " ms");
const FINE_MS: ValueFormat = ValueFormat::unit(1, " ms");
const SECS: ValueFormat = ValueFormat::unit(2, " s");

#[derive(Default)]
pub struct Effects {
    naming: Option<String>,
    builtin: Vec<Preset>,
    /// Effects whose sliders are in view, by place in the list.
    open: [bool; 12],
    /// Which were on a frame ago: one that is switched on opens.
    was: [bool; 12],
}

impl Effects {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, deck: &mut Deck) {
        if self.builtin.is_empty() {
            self.builtin = builtin_presets();
        }
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 8, bottom: 6 }).show(ui, |ui| {
            self.presets(ui, &mut cx.prefs.audio);
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let mut heard = !deck.bypass;
                if segmented(ui, &mut heard, &[(true, "With effects"), (false, "Original")]) {
                    deck.bypass = !heard;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let dirty = cx.prefs.audio.fx != FxSettings::default();
                    if ui.add_enabled(dirty, egui::Button::new("Reset")).on_hover_text("Every effect off and back to its start").clicked() {
                        choose(&mut cx.prefs.audio, "", FxSettings::default());
                    }
                });
            });
        });
        let foot = 42.0;
        let rect = ui.available_rect_before_wrap();
        let body = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - foot));
        ui.painter().hline(body.x_range(), body.top(), egui::Stroke::new(1.0, palette().hairline));
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("chain").max_rect(body));
        inner.set_clip_rect(body.intersect(ui.clip_rect()));
        let fx = &mut cx.prefs.audio.fx;
        scroll_body(&mut inner, "effects", |ui| self.chain(ui, fx));
        let bar = Rect::from_min_max(body.left_bottom(), rect.max);
        ui.painter().hline(bar.x_range(), bar.top() + 0.5, egui::Stroke::new(1.0, palette().hairline));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| self.apply(ui, cx, deck));
    }

    /// A name for a preset is being typed.
    pub fn is_naming(&self) -> bool {
        self.naming.is_some()
    }

    fn presets(&mut self, ui: &mut egui::Ui, prefs: &mut AudioPrefs) {
        if let Some(name) = &mut self.naming {
            let mut done = false;
            let mut save = false;
            ui.horizontal(|ui| {
                let w = ui.available_width() - 2.0 * 32.0;
                let r = ui.add(egui::TextEdit::singleline(name).hint_text("Name of the preset").desired_width(w));
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                let good = !name.trim().is_empty();
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                save = good && (enter | ui.add_enabled_ui(good, |ui| icon_button(ui, Icon::Check, "Keep it (Enter)")).inner.clicked());
                done = icon_button(ui, Icon::Close, "Cancel (Esc)").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
            if save {
                let mut name = name.trim().to_owned();
                // The app's own presets keep their names.
                if self.builtin.iter().any(|b| b.name.eq_ignore_ascii_case(&name)) {
                    name.push_str(" 2");
                }
                prefs.presets.retain(|p| !p.name.eq_ignore_ascii_case(&name));
                prefs.presets.push(Preset { name: name.clone(), settings: prefs.fx });
                prefs.presets.sort_by_key(|p| p.name.to_lowercase());
                prefs.preset = name;
            }
            if save || done {
                self.naming = None;
            }
            return;
        }
        let now = self.builtin.iter().chain(&prefs.presets).find(|p| p.name == prefs.preset);
        let label = match now {
            Some(p) if p.settings == prefs.fx => p.name.clone(),
            Some(p) => format!("{}, changed", p.name),
            None if prefs.fx.is_clean() => "No preset".into(),
            None => "Your own".into(),
        };
        let own = prefs.presets.iter().any(|p| p.name == prefs.preset);
        ui.horizontal(|ui| {
            let w = ui.available_width() - 32.0 * if own { 2.0 } else { 1.0 };
            let mut pick = None;
            egui::ComboBox::from_id_salt("preset").width(w).height(460.0).selected_text(label).show_ui(ui, |ui| {
                for p in &self.builtin {
                    let name = if p.settings.is_clean() { "No effects" } else { &p.name };
                    if ui.selectable_label(prefs.preset == p.name, name).on_hover_text(p.settings.summary()).clicked() {
                        pick = Some(p.clone());
                    }
                }
                if !prefs.presets.is_empty() {
                    ui.separator();
                }
                for p in &prefs.presets {
                    if ui.selectable_label(prefs.preset == p.name, &p.name).on_hover_text(p.settings.summary()).clicked() {
                        pick = Some(p.clone());
                    }
                }
            });
            if let Some(p) = pick {
                choose(prefs, &p.name, p.settings);
                self.open = [false; 12];
                self.was = [false; 12];
            }
            let can = !prefs.fx.is_clean();
            if ui.add_enabled_ui(can, |ui| icon_button(ui, Icon::Plus, "Keep these effects as a preset")).inner.clicked() {
                self.naming = Some(if own { prefs.preset.clone() } else { String::new() });
            }
            if own && icon_button(ui, Icon::Trash, "Delete this preset of yours").clicked() {
                prefs.presets.retain(|p| p.name != prefs.preset);
                prefs.preset.clear();
            }
        });
    }

    fn apply(&mut self, ui: &mut egui::Ui, cx: &mut Cx, deck: &mut Deck) {
        let fx = cx.prefs.audio.fx;
        let ready = deck.open.is_some() && !fx.is_clean() && !deck.is_applying();
        let label = if deck.part.is_some() { "Apply to selection" } else { "Apply to sound" };
        let tip = if fx.is_clean() {
            "Switch on an effect first"
        } else {
            "Works the effects into the sound here, so that others can go on top. The game's file stays as it is"
        };
        let r = ui.add_enabled_ui(ready, |ui| primary_button(ui, Icon::Check, label)).inner;
        if r.on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
            deck.apply(cx);
        }
        let [undo, redo] = deck.open.as_ref().map(|o| o.history()).unwrap_or_default();
        if let Some(what) = undo && icon_button(ui, Icon::Undo, &format!("Undo {what} (Ctrl+Z)")).clicked() {
            deck.step(false, &cx.audio.player);
        }
        if let Some(what) = redo && icon_button(ui, Icon::Redo, &format!("Redo {what} (Ctrl+Y)")).clicked() {
            deck.step(true, &cx.audio.player);
        }
    }

    /// Every effect, in the order they work.
    fn chain(&mut self, ui: &mut egui::Ui, fx: &mut FxSettings) {
        let now = [
            fx.speed.on, fx.pitch.on, fx.eq.on, fx.filter.on, fx.distortion.on, fx.crusher.on, fx.chorus.on, fx.tremolo.on, fx.delay.on, fx.reverb.on, fx.stereo.on, fx.level.on,
        ];
        for (i, on) in now.into_iter().enumerate() {
            if on != self.was[i] {
                self.open[i] = on;
            }
        }
        self.was = now;
        let open = &mut self.open;
        let pc = ValueFormat::PERCENT;

        section_label(ui, "Time and pitch");
        let note = format!("{:.2} times{}", fx.speed.rate, if fx.speed.reverse { ", backwards" } else { "" });
        effect(ui, &mut open[0], "Speed", "Faster and higher or slower and lower, like a tape", &note, &mut fx.speed.on, |ui| {
            log_row(ui, "Speed", &mut fx.speed.rate, 0.25..=4.0, 1.0, ValueFormat::unit(2, "\u{d7}"));
            toggle_row(ui, "Backwards", &mut fx.speed.reverse);
        });
        let note = format!("{:+.1} semitones", fx.pitch.semitones);
        effect(ui, &mut open[1], "Pitch", "Higher or lower at the same speed", &note, &mut fx.pitch.on, |ui| {
            slider_row(ui, "Semitones", &mut fx.pitch.semitones, -24.0..=24.0, 0.0, ValueFormat::plain(1));
            slider_row(ui, "Grain", &mut fx.pitch.grain_ms, 15.0..=200.0, 60.0, MS);
            slider_row(ui, "Mix", &mut fx.pitch.mix, 0.0..=1.0, 1.0, pc);
        });

        section_label(ui, "Tone");
        effect(ui, &mut open[2], "Equaliser", "Five bands to raise or lower", "", &mut fx.eq.on, |_| {});
        if open[2] {
            inset(ui, |ui| {
                curve::equaliser(ui, &mut fx.eq);
                for (i, (name, _)) in curve::BANDS.iter().enumerate() {
                    slider_row(ui, name, &mut curve::band(&mut fx.eq, i).gain_db, -18.0..=18.0, 0.0, DB);
                }
            });
        }
        let note = format!("{}, {:.0} Hz", filter_name(fx.filter.kind), fx.filter.cutoff);
        effect(ui, &mut open[3], "Filter", "Lets only low, only high or only a band of pitches through", &note, &mut fx.filter.on, |_| {});
        if open[3] {
            inset(ui, |ui| {
                curve::filter(ui, &mut fx.filter);
                property_with(ui, "Keeps", |ui| segmented(ui, &mut fx.filter.kind, &FilterKind::ALL.map(|k| (k, filter_name(k)))));
                log_row(ui, "Cutoff", &mut fx.filter.cutoff, 20.0..=20_000.0, 2000.0, HZ);
                log_row(ui, "Resonance", &mut fx.filter.resonance, 0.5..=12.0, 0.707, ValueFormat::plain(2));
                toggle_row(ui, "Steep", &mut fx.filter.steep);
            });
        }

        section_label(ui, "Colour");
        let note = format!("{:.0} dB", fx.distortion.drive_db);
        effect(ui, &mut open[4], "Distortion", "From warm to harsh", &note, &mut fx.distortion.on, |ui| {
            property_with(ui, "Kind", |ui| segmented(ui, &mut fx.distortion.mode, &DistMode::ALL.map(|m| (m, m.label()))));
            slider_row(ui, "Drive", &mut fx.distortion.drive_db, 0.0..=40.0, 12.0, DB);
            log_row(ui, "Tone", &mut fx.distortion.tone, 500.0..=20_000.0, 8000.0, HZ);
            slider_row(ui, "Mix", &mut fx.distortion.mix, 0.0..=1.0, 1.0, pc);
        });
        let note = format!("{:.0} bits", fx.crusher.bits);
        effect(ui, &mut open[5], "Crusher", "Old game consoles: few bits, a low sample rate", &note, &mut fx.crusher.on, |ui| {
            slider_row(ui, "Bits", &mut fx.crusher.bits, 1.0..=16.0, 8.0, ValueFormat::plain(0));
            log_row(ui, "Hold", &mut fx.crusher.downsample, 1.0..=32.0, 4.0, ValueFormat::unit(0, "\u{d7}"));
            slider_row(ui, "Mix", &mut fx.crusher.mix, 0.0..=1.0, 1.0, pc);
        });
        let c = &mut fx.chorus;
        let note = if c.flanger { "Flanger" } else { "Chorus" };
        effect(ui, &mut open[6], "Chorus", "A wavering copy: chorus thickens, flanger swooshes", note, &mut c.on, |ui| {
            property_with(ui, "Kind", |ui| segmented(ui, &mut c.flanger, &[(false, "Chorus"), (true, "Flanger")]));
            log_row(ui, "Rate", &mut c.rate_hz, 0.05..=8.0, 0.8, SLOW_HZ);
            slider_row(ui, "Depth", &mut c.depth_ms, 0.1..=15.0, 4.0, FINE_MS);
            slider_row(ui, "Delay", &mut c.delay_ms, 0.5..=40.0, 18.0, FINE_MS);
            slider_row(ui, "Feedback", &mut c.feedback, -0.95..=0.95, 0.0, pc);
            slider_row(ui, "Mix", &mut c.mix, 0.0..=1.0, 0.5, pc);
        });
        let note = format!("{:.1} Hz", fx.tremolo.rate_hz);
        effect(ui, &mut open[7], "Tremolo", "Louder and softer in turn", &note, &mut fx.tremolo.on, |ui| {
            log_row(ui, "Rate", &mut fx.tremolo.rate_hz, 0.1..=80.0, 5.0, SLOW_HZ);
            slider_row(ui, "Depth", &mut fx.tremolo.depth, 0.0..=1.0, 0.6, pc);
            toggle_row(ui, "Choppy", &mut fx.tremolo.square);
        });

        section_label(ui, "Space");
        let note = format!("{:.0} ms", fx.delay.time_ms);
        effect(ui, &mut open[8], "Echo", "Repeats that fade and darken", &note, &mut fx.delay.on, |ui| {
            log_row(ui, "Time", &mut fx.delay.time_ms, 10.0..=2000.0, 350.0, MS);
            slider_row(ui, "Feedback", &mut fx.delay.feedback, 0.0..=0.95, 0.45, pc);
            log_row(ui, "Darkening", &mut fx.delay.damp_hz, 500.0..=20_000.0, 6000.0, HZ);
            slider_row(ui, "Mix", &mut fx.delay.mix, 0.0..=1.0, 0.35, pc);
            toggle_row(ui, "From side to side", &mut fx.delay.ping_pong);
        });
        let note = format!("Size {:.0}%", fx.reverb.room * 100.0);
        effect(ui, &mut open[9], "Reverb", "A room around the sound", &note, &mut fx.reverb.on, |ui| {
            slider_row(ui, "Size", &mut fx.reverb.room, 0.0..=1.0, 0.7, pc);
            slider_row(ui, "Damping", &mut fx.reverb.damping, 0.0..=1.0, 0.4, pc);
            slider_row(ui, "Width", &mut fx.reverb.width, 0.0..=1.0, 1.0, pc);
            slider_row(ui, "Delay", &mut fx.reverb.predelay_ms, 0.0..=200.0, 20.0, MS);
            slider_row(ui, "Mix", &mut fx.reverb.mix, 0.0..=1.0, 0.3, pc);
        });
        let note = format!("Width {:.0}%", fx.stereo.width * 100.0);
        effect(ui, &mut open[10], "Stereo", "How wide it is and which side it comes from", &note, &mut fx.stereo.on, |ui| {
            slider_row(ui, "Width", &mut fx.stereo.width, 0.0..=2.0, 1.0, pc);
            slider_row(ui, "Left to right", &mut fx.stereo.pan, -1.0..=1.0, 0.0, pc);
        });

        section_label(ui, "Loudness");
        let note = if fx.level.normalize { "Normalised".into() } else { format!("{:+.1} dB", fx.level.gain_db) };
        effect(ui, &mut open[11], "Level", "Gain and fades", &note, &mut fx.level.on, |ui| {
            toggle_row(ui, "As loud as it can be", &mut fx.level.normalize);
            slider_row(ui, "Gain", &mut fx.level.gain_db, -24.0..=24.0, 0.0, DB);
            slider_row(ui, "Fade in", &mut fx.level.fade_in_s, 0.0..=10.0, 0.0, SECS);
            slider_row(ui, "Fade out", &mut fx.level.fade_out_s, 0.0..=10.0, 0.0, SECS);
        });
    }
}

fn filter_name(k: FilterKind) -> &'static str {
    match k {
        FilterKind::LowPass => "Low",
        FilterKind::HighPass => "High",
        FilterKind::BandPass => "Middle",
    }
}

pub fn choose(prefs: &mut AudioPrefs, name: &str, fx: FxSettings) {
    prefs.fx = fx;
    prefs.preset = name.to_owned();
}

/// One effect: its name, what it is set to and a switch. The row opens its sliders.
fn effect(ui: &mut egui::Ui, open: &mut bool, name: &str, about: &str, note: &str, on: &mut bool, body: impl FnOnce(&mut egui::Ui)) {
    let p = palette();
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), height::ROW), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, *open, name));
    if r.clicked() {
        *open = !*open;
    }
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect.expand2(vec2(4.0, 0.0)), 3.0, p.widget);
    }
    let chevron = Rect::from_center_size(pos2(rect.left() + 6.0, rect.center().y), vec2(12.0, 12.0));
    paint_icon(ui.painter(), chevron, if *open { Icon::ChevronDown } else { Icon::ChevronRight }, p.text_weak);
    let ink = if *on { p.text } else { p.text_weak };
    let at = paint_text(ui.painter(), pos2(rect.left() + 20.0, rect.center().y), name, Type::Body.font(), ink, rect.width() * 0.5);
    let switch = Rect::from_min_size(pos2(rect.right() - 30.0, rect.center().y - 8.0), vec2(30.0, 16.0));
    if *on && !note.is_empty() {
        let right = switch.left() - space::M;
        let w = ui.painter().layout_no_wrap(note.to_owned(), Type::Caption.font(), p.text_weak).size().x.min(right - at.right() - space::S);
        paint_text(ui.painter(), pos2(right - w, rect.center().y), note, Type::Caption.font(), p.text_weak, w + 1.0);
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(switch).id_salt(name));
    let s = toggle_switch(&mut child, on);
    s.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, format!("{name} on")));
    r.on_hover_text(about);
    if *open {
        // Several effects have a row of the same name.
        ui.push_id(name, |ui| inset(ui, body));
    }
}

/// The sliders under an effect, in line with its name.
fn inset(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 0, top: 0, bottom: 8 }).show(ui, add);
}

/// `name  [slider]  [value]` on fixed places, so the column never grows with what the values say.
/// Double-click the name to go back to `default`.
fn slider_row(ui: &mut egui::Ui, key: &str, value: &mut f32, range: RangeInclusive<f32>, default: f32, format: ValueFormat) {
    number_row(ui, key, value, range, default, format, false);
}

/// [`slider_row`] for pitches and times, where each doubling takes the same way.
fn log_row(ui: &mut egui::Ui, key: &str, value: &mut f32, range: RangeInclusive<f32>, default: f32, format: ValueFormat) {
    number_row(ui, key, value, range, default, format, true);
}

fn number_row(ui: &mut egui::Ui, key: &str, value: &mut f32, range: RangeInclusive<f32>, default: f32, format: ValueFormat, log: bool) {
    const VALUE: f32 = 64.0;
    property_row(ui, |ui| {
        let row = ui.max_rect();
        let name = Rect::from_min_size(ui.cursor().min, vec2(PROPERTY_KEY_WIDTH, height::CONTROL));
        property_key(ui, key);
        let r = ui.interact(name, ui.scope_id().with(("reset", key)), Sense::click());
        if r.on_hover_text(format!("Double-click to reset to {}", format.show(default))).double_clicked() {
            *value = default;
        }
        let mid = name.center().y;
        let field = Rect::from_min_max(pos2(row.right() - VALUE, mid - 10.0), pos2(row.right(), mid + 10.0));
        let track = Rect::from_min_max(pos2(name.right() + space::S, mid - 10.0), pos2(field.left() - space::S, mid + 10.0));
        ui.spacing_mut().slider_width = track.width();
        ui.spacing_mut().button_padding.x = 4.0;
        ui.put(track, egui::Slider::new(value, range.clone()).logarithmic(log).show_value(false).clamping(egui::SliderClamping::Never));
        let speed = if log { f64::from(*value) * 0.01 } else { f64::from(range.end() - range.start()) / 300.0 };
        ui.put(field, format.drag(value, range).speed(speed));
    });
}

/// The toggle beside the transport: hear the sound without effects for a moment.
pub fn compare(ui: &mut egui::Ui, deck: &mut Deck, fx: &FxSettings) {
    let on = !fx.is_clean();
    let tip = if on { "Hear it without effects (B)" } else { "No effect is on" };
    if ui.add_enabled_ui(on, |ui| icon_toggle(ui, deck.bypass && on, Icon::Compare, tip)).inner.clicked() {
        deck.bypass = !deck.bypass;
    }
}

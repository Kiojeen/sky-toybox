//! The panels on the right that belong to the sheet: what it is, how it is recorded and how it
//! is practised.

use super::desk::Home;
use super::stand::Practice;
use super::{Room, computer_keys_text};
use crate::core::Cx;
use egui::{Align2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use music::pad::TONICS;
use music::sheet::{Grid, TEMPO};
use ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{ValueFormat, hint, paint_text, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};

/// Slowest and fastest that a sheet is played for practice.
pub const SPEED: std::ops::RangeInclusive<f32> = 0.25..=1.5;

/// Taps on the tempo button, in seconds of the app's clock.
#[derive(Default)]
pub struct Taps(Vec<f64>);

impl Taps {
    /// Takes a tap and returns the tempo once there are enough of them.
    pub fn tap(&mut self, now: f64) -> Option<f32> {
        if self.0.last().is_some_and(|l| now - l > 2.5) {
            self.0.clear();
        }
        self.0.push(now);
        if self.0.len() > 9 {
            self.0.remove(0);
        }
        let n = self.0.len();
        let secs = now - self.0[0];
        (n >= 3 && secs > 0.1).then(|| ((60.0 * (n - 1) as f64 / secs) as f32).round().clamp(*TEMPO.start(), *TEMPO.end()))
    }
}

impl Room {
    pub fn sheet_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        scroll_body(ui, "sheet", |ui| {
            self.show_remarks(ui, true);
            section_label(ui, "About");
            let sheet = std::sync::Arc::clone(self.desk.sheet());
            type Field = fn(&mut music::Sheet) -> &mut String;
            let fields: [(&str, &str, &str, Field); 4] = [
                ("Name", "Untitled", "rename", |s| &mut s.name),
                ("Music by", "Composer or band", "composer", |s| &mut s.author),
                ("Arranged by", "Who fitted it to the pad", "arranger", |s| &mut s.arranger),
                ("Sheet by", "Who wrote it down", "writer", |s| &mut s.transcriber),
            ];
            for (label, empty, step, field) in fields {
                property_with(ui, label, |ui| {
                    let mut text = field(&mut (*sheet).clone()).clone();
                    let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(empty).desired_width(f32::INFINITY));
                    if r.changed() {
                        self.desk.slide(&r, step, |s| *field(s) = text);
                    }
                });
            }

            section_label(ui, "Time and key");
            property_with(ui, "Tempo", |ui| {
                self.tempo_field(ui);
                if icon_text_button(ui, Icon::Metronome, "Tap").on_hover_text("Tap it in time with the music, at least three times").clicked()
                    && let Some(bpm) = self.taps.tap(cx.now)
                {
                    self.desk.edit("tempo", |s| s.bpm = bpm);
                }
            });
            property_with(ui, "Bar", |ui| {
                let mut n = u32::from(sheet.beats_per_bar);
                egui::ComboBox::from_id_salt("bar").selected_text(format!("{n} beats")).width(96.0).show_ui(ui, |ui| {
                    for k in 1..=12 {
                        ui.selectable_value(&mut n, k, if k == 1 { "1 beat".into() } else { format!("{k} beats") });
                    }
                });
                if n != u32::from(sheet.beats_per_bar) {
                    self.desk.edit("beats in a bar", |s| s.beats_per_bar = n as u8);
                }
            });
            property_with(ui, "Musical key", |ui| self.key_stepper(ui));
            hint(ui, "Raises every note. The keys stay the same.");

            section_label(ui, "Kept");
            match &self.desk.home {
                Home::New => hint(ui, "Saves itself once there is a note in it."),
                Home::Own(_) => hint(ui, "Saves itself, for use in any project."),
                Home::Project(_) => hint(ui, "Part of this project and saved with it (Ctrl+S)."),
            };
            if !matches!(self.desk.home, Home::Project(_)) && icon_text_button(ui, Icon::Copy, "Put a copy in the project").on_hover_text("The project's own file then holds it, to pass on with a film").clicked() {
                self.open_to_project(cx);
            }
        });
    }

    /// The tempo as a field to type in or drag.
    pub fn tempo_field(&mut self, ui: &mut egui::Ui) {
        let mut bpm = self.desk.sheet().bpm;
        let field = egui::DragValue::new(&mut bpm).speed(0.4).range(TEMPO).custom_formatter(|v, _| if v.fract() < 0.05 { format!("{v:.0}") } else { format!("{v:.1}") });
        let r = ui.add_sized([52.0, 24.0], field).on_hover_text("Beats a minute. Drag, or click to type");
        if r.changed() {
            self.desk.slide(&r, "tempo", |s| s.bpm = bpm);
        }
    }

    /// The musical key with a step down and up, as in the game.
    pub fn key_stepper(&mut self, ui: &mut egui::Ui) {
        let now = self.desk.sheet().tonic;
        let mut to = now;
        ui.spacing_mut().item_spacing.x = 2.0;
        if icon_button(ui, Icon::ChevronLeft, "Musical key down").clicked() {
            to = (now + 11) % 12;
        }
        egui::ComboBox::from_id_salt("tonic").selected_text(TONICS[usize::from(now) % 12]).width(48.0).height(320.0).show_ui(ui, |ui| {
            for (t, name) in TONICS.iter().enumerate() {
                ui.selectable_value(&mut to, t as u8, *name);
            }
        });
        if icon_button(ui, Icon::ChevronRight, "Musical key up").clicked() {
            to = (now + 1) % 12;
        }
        if to != now {
            self.desk.edit("musical key", |s| s.tonic = to);
        }
    }

    pub fn record_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        scroll_body(ui, "record", |ui| {
            section_label(ui, "Record");
            let on = self.stand.is_recording();
            let name = self.layer_name(self.desk.layer);
            hint(ui, format!("What you play goes into the selected layer: {name}. The other layers play along."));
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                let (icon, text) = if on { (Icon::Stop, "Stop and keep it") } else { (Icon::Record, "Record") };
                let b = if on { primary_button(ui, icon, text) } else { icon_text_button(ui, icon, text) };
                if b.on_hover_text("R").clicked() {
                    self.toggle_record(cx);
                }
                if on && ui.button("Throw away").on_hover_text("Stop without keeping it").clicked() {
                    self.throw_away(cx);
                }
            });

            section_label(ui, "Before and during");
            let set = &mut cx.prefs.music;
            property_with(ui, "Count in", |ui| {
                segmented(ui, &mut set.count_in, &[(0, "None"), (1, "1 bar"), (2, "2 bars")]);
            });
            toggle_row(ui, "Metronome", &mut set.click);
            toggle_row(ui, "Replace what is there", &mut set.replace);
            hint(ui, if set.replace { "Notes of this layer give way to the new ones where you play." } else { "New notes are added to those of this layer." });

            section_label(ui, "Afterwards");
            property_with(ui, "Pull to grid", |ui| {
                let says = |g: Grid| if g == Grid::Free { "As played" } else { g.label() };
                egui::ComboBox::from_id_salt("tidy").selected_text(says(set.tidy)).width(110.0).show_ui(ui, |ui| {
                    for g in [Grid::Free, Grid::Beat, Grid::Half, Grid::Triplet, Grid::Quarter, Grid::Sextuplet, Grid::Eighth] {
                        ui.selectable_value(&mut set.tidy, g, says(g));
                    }
                });
            });
            hint(ui, "Quantise above the timeline does the same later, to a selection or the whole layer.");

            section_label(ui, "How to play");
            let by_hand = "Tap a key, or slide from key to key.";
            hint(ui, if phone::HERE { by_hand.to_owned() } else { format!("Computer keys, by their place on the keyboard: {}. The mouse slides from key to key. A MIDI keyboard connects by itself.", computer_keys_text(self.pad_now())) });
            if let Some(d) = cx.audio.player.delay() {
                hint(ui, format!("Your sound output answers after about {:.0} ms. Recordings allow for it.", f64::from(d) * 1000.0));
            }
        });
    }

    pub fn practice_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        scroll_body(ui, "practice", |ui| {
            section_label(ui, "Who plays this layer");
            let before = self.stand.practice;
            for (how, name, tip) in [
                (Practice::Listen, "The app", "Listen to the whole sheet. The pad shows what this layer plays"),
                (Practice::Follow, "You, in time", "The sheet goes on at its speed. Coming notes close in on their keys"),
                (Practice::Wait, "You, and it waits", "The sheet stands still until the right keys are pressed"),
            ] {
                let r = ui.radio(self.stand.practice == how, name);
                if r.clicked() {
                    self.stand.practice = how;
                }
                ui.indent(name, |ui| hint(ui, tip));
            }
            if self.stand.practice != before && self.stand.is_playing() && !self.stand.is_recording() {
                self.stop(cx);
            }

            section_label(ui, "Speed and part");
            slider_row(ui, "Speed", &mut self.stand.speed, SPEED, 1.0, ValueFormat::PERCENT);
            toggle_row(ui, "Go round", &mut self.stand.looping);
            let bar = f64::from(self.desk.sheet().bar());
            match self.stand.round {
                Some((a, b)) => {
                    ui.horizontal(|ui| {
                        hint(ui, format!("Bars {} to {}.", (f64::from(a) / bar) as u32 + 1, (f64::from(b) / bar - 1e-6).max(0.0) as u32 + 1));
                        if ui.small_button("The whole sheet").clicked() {
                            self.stand.round = None;
                        }
                    });
                }
                None => {
                    hint(ui, "Drag on the ruler of the timeline to go round in a part of the sheet.");
                }
            }
            ui.add_space(space::S);
            let playing = self.stand.is_playing();
            let some = !self.desk.now().notes.is_empty();
            let listen = self.stand.practice == Practice::Listen;
            let text = if playing { "Stop" } else if listen { "Play" } else { "Begin" };
            let icon = if playing { Icon::Stop } else { Icon::Play };
            let r = ui.add_enabled_ui(some || playing, |ui| icon_text_button(ui, icon, text)).inner;
            if r.on_hover_text(cx.prefs.keys.play.clone()).on_disabled_hover_text("This layer has no notes").clicked() {
                self.toggle_play(cx);
            }

            let Some(l) = self.stand.lesson().or(self.stand.last.as_ref()) else { return };
            section_label(ui, if self.stand.lesson().is_some() { "So far" } else { "Last time" });
            let s = *l.score();
            let p = palette();
            let w = (ui.available_width() - 2.0 * space::S) / 3.0;
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
            for (i, (n, what, ink)) in [(s.hit, "right", p.success()), (s.missed, "missed", p.warn()), (s.extra, "not in it", p.error())].into_iter().enumerate() {
                let r = Rect::from_min_size(all.min + vec2(i as f32 * (w + space::S), 0.0), vec2(w, all.height()));
                ui.painter().rect(r, 4.0, p.widget, Stroke::new(1.0, p.hairline), StrokeKind::Inside);
                ui.painter().text(pos2(r.center().x, r.top() + 20.0), Align2::CENTER_CENTER, n, Type::Title.font(), if n > 0 { ink } else { p.text_weak });
                ui.painter().text(pos2(r.center().x, r.bottom() - 14.0), Align2::CENTER_CENTER, what, Type::Caption.font(), p.text_weak);
            }
            let waits = l.waits;
            let mut lines = Vec::new();
            if let Some(share) = s.share() {
                lines.push(format!("{:.0}% right, {} in a row.", share * 100.0, s.row));
            }
            if s.hit > 2 && !waits {
                let ms = (s.late * 1000.0).round();
                lines.push(match ms {
                    m if m > 15.0 => format!("On average {m:.0} ms late."),
                    m if m < -15.0 => format!("On average {:.0} ms early.", -m),
                    _ => "In time.".into(),
                });
            }
            for t in lines {
                hint(ui, t);
            }
        });
    }
}

/// One line in the middle of a bar, cut where there is no room.
pub fn line_in(ui: &egui::Ui, rect: Rect, text: &str) -> Rect {
    paint_text(ui.painter(), rect.left_center(), text, Type::Body.font(), palette().text_weak, rect.width())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_give_a_tempo() {
        let mut t = Taps::default();
        assert_eq!([0.0, 0.5].map(|s| t.tap(10.0 + s)), [None, None]);
        assert_eq!(t.tap(11.0), Some(120.0));
        assert_eq!(t.tap(11.5), Some(120.0));
        assert_eq!(t.tap(30.0), None, "a new try after a pause");
        assert_eq!((t.tap(30.001), t.tap(30.002)), (None, None), "nobody taps that fast");
    }
}

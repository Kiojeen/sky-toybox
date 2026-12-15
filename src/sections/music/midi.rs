//! The MIDI panel: which keyboard is connected, whether anything comes from it, and what its
//! keys play.

use super::Room;
use super::pad::{glyph, glyph_filled};
use crate::core::Cx;
use egui::{Align, Align2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use music::midi::{Keyboard, Keys, System, Wanted};
use music::pad::note_name;
use ui::icon::{Icon, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, hint, property_with, scroll_body, section_label, status_box, text_row, toggle_row};

/// Seconds the light shows that something came.
const LIT: f32 = 0.25;

#[derive(Default)]
pub struct Midi {
    pub keyboard: Option<Keyboard>,
    /// The device that was asked for last.
    wanted: Option<Wanted>,
    pub pedal: bool,
    /// The pad key that waits for a note, and whether to go on to the next one after it.
    pub learning: Option<(u8, bool)>,
    /// The keys to set were just asked for and should come into view.
    reveal: bool,
    /// What other threads were told about the pad.
    told: Option<(music::midi::Map, u8, usize)>,
}

#[cfg(test)]
impl Midi {
    /// Plays with a keyboard of a test's own.
    pub fn put_in(&mut self, k: Keyboard) {
        self.keyboard = Some(k);
        self.told = None;
    }
}

impl Room {
    /// Starts looking for keyboards the first time, and passes the settings on. Every frame.
    pub fn work_midi(&mut self, cx: &mut Cx) {
        let Some(band) = &self.stand.band else { return };
        let set = &cx.prefs.music;
        let k = self.midi.keyboard.get_or_insert_with(|| {
            let ctx = cx.ctx.clone();
            self.midi.wanted = Some(set.device.clone());
            // Tests plug in devices of their own.
            let ports = || if cfg!(test) { Ok(Box::new(Nothing) as Box<dyn music::midi::Ports>) } else { System::ports(crate::core::APP_NAME) };
            Keyboard::new(ports, band.hands().clone(), cx.audio.player.clone(), set.device.clone(), move || ctx.request_repaint())
        });
        k.set_active(true);
        if self.midi.wanted.as_ref() != Some(&set.device) {
            k.want(set.device.clone());
            self.midi.wanted = Some(set.device.clone());
        }
        let now = (set.map.clone(), self.desk.sheet().tonic, self.stand.pad(&self.desk.now().instrument).keys());
        if self.midi.told.as_ref() != Some(&now) {
            k.set_map(&now.0, now.1, now.2);
            self.midi.told = Some(now);
        }
        // Learning takes the next note, whatever it played before.
        if let (Some((key, on)), Some(note)) = (self.midi.learning, self.pad.heard_note.take()) {
            cx.prefs.music.map.learn(note, key);
            let next = key + 1;
            self.midi.learning = (on && usize::from(next) < self.pad_now().keys()).then_some((next, true));
        }
        self.pad.heard_note = None;
    }

    pub fn is_midi_lit(&self) -> bool {
        self.midi.keyboard.as_ref().and_then(Keyboard::quiet).is_some_and(|s| s < LIT)
    }

    pub fn midi_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(status) = self.midi.keyboard.as_ref().map(Keyboard::status) else { return };
        let lit = self.is_midi_lit();
        scroll_body(ui, "midi", |ui| {
            // What is connected, with a light that flickers as keys are pressed.
            let p = palette();
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
            ui.painter().rect(r, 4.0, p.widget, Stroke::new(1.0, p.hairline), StrokeKind::Inside);
            paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(22.0, 22.0)), Icon::Piano, if status.connected.is_some() { p.text } else { p.text_weak });
            let lamp = pos2(r.right() - 20.0, r.center().y);
            let colour = if lit { p.accent } else if status.connected.is_some() { p.success() } else { p.widget_active };
            if lit {
                ui.painter().circle_filled(lamp, 9.0, p.accent.gamma_multiply(0.25));
            }
            ui.painter().circle_filled(lamp, 4.5, colour);
            let x = r.left() + 48.0;
            let room = lamp.x - 14.0 - x;
            let (head, under) = match (&status.connected, status.ports.is_empty()) {
                (Some(n), _) => (n.as_str(), if self.midi.pedal { "Connected, pedal down" } else if lit { "Playing" } else { "Connected" }),
                (None, true) => ("No keyboard found", "Plug one in and it connects by itself"),
                (None, false) => ("Not connected", "Choose a device below"),
            };
            ui::widgets::paint_text(ui.painter(), pos2(x, r.top() + 17.0), head, Type::Strong.font(), p.text, room);
            ui::widgets::paint_text(ui.painter(), pos2(x, r.top() + 36.0), under, Type::Caption.font(), p.text_weak, room);
            if let Some(e) = &status.error {
                ui.add_space(space::XS);
                status_box(ui, StatusKind::Warning, e);
            }

            section_label(ui, "Device");
            let device = &mut cx.prefs.music.device;
            ui.spacing_mut().item_spacing.y = 1.0;
            if text_row(ui, *device == Wanted::Any, None, "Whatever is plugged in", "").clicked() {
                *device = Wanted::Any;
            }
            for port in &status.ports {
                let on = matches!(device, Wanted::Named(n) if *n == port.name);
                let note = if status.connected.as_ref() == Some(&port.name) { "connected" } else { "" };
                if text_row(ui, on, None, &port.name, note).on_hover_text(if port.is_loop() { "Not a keyboard: other programs on this computer can send notes through it" } else { "Use this one" }).clicked() {
                    *device = Wanted::Named(port.name.clone());
                }
            }
            if let Wanted::Named(n) = device
                && !status.ports.iter().any(|p| p.name == *n)
            {
                text_row(ui, true, None, n, "not plugged in");
            }
            if text_row(ui, *device == Wanted::None, None, "None", "").clicked() {
                *device = Wanted::None;
            }
            ui.spacing_mut().item_spacing.y = space::XS;

            section_label(ui, "What its keys play");
            let pad = self.pad_now();
            let map = &mut cx.prefs.music.map;
            for (k, name, tip) in [
                (Keys::White, "White keys are the pad's keys", "The white keys play the fifteen keys in order, in any musical key"),
                (Keys::Pitch, "Each key plays its own note", "For songs you know from the piano. Notes outside the musical key stay silent"),
                (Keys::Row, "Neighbours in a row", "Black keys too, one after the other. For boards with drum pads"),
                (Keys::Learned, "Keys you choose", "Set any key or drum pad for each key of the pad"),
            ] {
                if ui.radio(map.keys == k, name).on_hover_text(tip).clicked() {
                    map.keys = k;
                    map.low = None;
                    self.midi.learning = None;
                    self.midi.reveal = true;
                }
            }
            let low = self.midi.keyboard.as_ref().map_or(60, Keyboard::low);
            if map.keys == Keys::Learned {
                self.learn(ui, cx, pad);
            } else {
                self.midi.reveal = false;
                ui.add_space(space::XS);
                keyboard_picture(ui, cx.prefs.music.map.keys, low, self.desk.sheet().tonic, pad, &self.lit_keys());
                let map = &mut cx.prefs.music.map;
                property_with(ui, "Lowest key", |ui| {
                    let mut follows = map.low.is_none();
                    let text = if follows { "Follows your hands".to_owned() } else { note_name(i32::from(low)) };
                    egui::ComboBox::from_id_salt("low").selected_text(text).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
                        if ui.selectable_label(follows, "Follows your hands").on_hover_text("Moves by octaves to where you play").clicked() {
                            map.low = None;
                            follows = true;
                        }
                        for n in (24..=84).step_by(if map.keys == Keys::Row { 4 } else { 12 }) {
                            if ui.selectable_label(!follows && map.low == Some(n), note_name(i32::from(n))).clicked() {
                                map.low = Some(n);
                            }
                        }
                    });
                });
            }

            section_label(ui, "Playing");
            let map = &mut cx.prefs.music.map;
            toggle_row(ui, "Softer when pressed softly", &mut map.velocity);
            toggle_row(ui, "Sustain pedal", &mut map.pedal);
            hint(ui, "The game knows neither: there every note is equally loud and ends when you let go.");
        });
    }

    /// Pad keys that are held, for the picture of the keyboard.
    fn lit_keys(&self) -> Vec<bool> {
        (0..self.pad_now().keys()).map(|k| self.is_held(k)).collect()
    }

    fn learn(&mut self, ui: &mut egui::Ui, cx: &mut Cx, pad: music::Pad) {
        let p = palette();
        ui.add_space(space::XS);
        let size = pad.keys();
        let learned = |k: usize| cx.prefs.music.map.learned.iter().find(|l| usize::from(l.1) == k).map(|l| l.0);
        let side = ((ui.available_width() - 4.0 * 6.0) / 5.0).min(48.0);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), pad.rows() as f32 * (side + 6.0)), Sense::hover());
        let mut pick = None;
        for k in 0..size {
            let (row, column) = pad.place(k);
            let r = Rect::from_min_size(area.min + vec2(column as f32 * (side + 6.0), row as f32 * (side + 6.0)), vec2(side, side));
            let resp = ui.interact(r, ui.scope_id().with(("learn", k)), Sense::click());
            let waits = self.midi.learning.is_some_and(|l| usize::from(l.0) == k);
            ui.painter().rect(r, 4.0, if waits { p.select_bg } else if resp.hovered() { p.widget_hover } else { p.widget }, if waits { Stroke::new(2.0, p.accent) } else { Stroke::new(1.0, p.hairline) }, StrokeKind::Inside);
            glyph(ui.painter(), r.center() - vec2(0.0, 6.0), side * 0.17, pad.face(k), Stroke::new(1.2, if waits { p.accent } else { p.text_weak }));
            let text = learned(k).map_or_else(|| if waits { "?".into() } else { "\u{2013}".to_owned() }, |n| note_name(i32::from(n)));
            ui.painter().text(pos2(r.center().x, r.bottom() - 4.0), Align2::CENTER_BOTTOM, text, Type::Caption.font(), if learned(k).is_some() { p.text } else { p.text_weak });
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, waits, format!("Set {}", pad.label(k))));
            if resp.on_hover_text("Click, then press the key on your keyboard that should play it").clicked() {
                pick = Some(k as u8);
            }
        }
        if let Some(k) = pick {
            self.midi.learning = if self.midi.learning.is_some_and(|l| l.0 == k) { None } else { Some((k, false)) };
        }
        ui.horizontal(|ui| {
            if self.midi.learning.is_some() {
                if ui.button("Stop").clicked() {
                    self.midi.learning = None;
                }
                ui.label(Type::Body.weak("Press a key on your keyboard"));
            } else {
                if ui.button("Set all in order").on_hover_text("Press one key after the other, from the pad's first to its last").clicked() {
                    self.midi.learning = Some((0, true));
                }
                if !cx.prefs.music.map.learned.is_empty() && ui.button("Clear").clicked() {
                    cx.prefs.music.map.learned.clear();
                }
            }
        });
        if std::mem::take(&mut self.midi.reveal) {
            ui.scroll_to_rect(Rect::from_min_max(area.min, pos2(area.right(), ui.min_rect().bottom())), Some(Align::BOTTOM));
        }
    }
}

/// Two octaves and a bit of piano keys, with the pad's shape on those that play.
fn keyboard_picture(ui: &mut egui::Ui, keys: Keys, low: u8, tonic: u8, pad: music::Pad, held: &[bool]) {
    let p = palette();
    const WHITE: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    let is_white = |n: i32| WHITE.contains(&n.rem_euclid(12));
    let pitch = keys == Keys::Pitch && pad == music::Pad::Fifteen;
    let low = i32::from(low);
    // From the C at or below the first key that plays.
    let first = low - low.rem_euclid(12);
    let whites = if pitch && tonic > 0 { 22 } else { 15 };
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let w = area.width() / whites as f32;
    let plays = |n: i32| -> Option<usize> {
        let k = match keys {
            Keys::Row => n - low,
            _ => {
                let above = n - low;
                let step = WHITE.iter().position(|s| *s == above.rem_euclid(12))? as i32;
                above.div_euclid(12) * 7 + step
            }
        };
        usize::try_from(k).ok().filter(|k| *k < pad.keys())
    };
    let (ivory, ebony) = if p.is_light() { (p.region, p.text.gamma_multiply(0.85)) } else { (p.text.gamma_multiply(0.9), p.window) };
    let mark = |r: Rect, n: i32, on: egui::Color32| {
        if let Some(k) = plays(n) {
            let lit = held.get(k).copied().unwrap_or(false);
            let c = pos2(r.center().x, r.bottom() - w * 0.5 - 2.0);
            let ink = if lit { p.accent } else { on };
            if lit {
                glyph_filled(ui.painter(), c, w * 0.26, pad.face(k), ink);
            } else {
                glyph(ui.painter(), c, w * 0.24, pad.face(k), Stroke::new(1.2, ink));
            }
        }
    };
    let dim = |c: egui::Color32, n: i32| if plays(n).is_some() { c } else { c.lerp_to_gamma(p.region, if p.is_light() { 0.5 } else { 0.62 }) };
    let place = |n: i32| {
        let octave = (n - first).div_euclid(12);
        let within = (n - first).rem_euclid(12);
        let white = WHITE.iter().rposition(|s| *s <= within).unwrap_or(0) as i32;
        area.left() + (octave * 7 + white) as f32 * w
    };
    let last = first + whites / 7 * 12 + if whites % 7 == 1 { 1 } else { 0 };
    for n in (first..last).filter(|n| is_white(*n)) {
        let r = Rect::from_min_size(pos2(place(n), area.top()), vec2(w, area.height())).shrink2(vec2(0.5, 0.0));
        ui.painter().rect(r, 2.0, dim(ivory, n), Stroke::new(1.0, p.outline), StrokeKind::Inside);
        mark(r, n, if p.is_light() { p.text } else { p.window });
    }
    for n in (first..last).filter(|n| !is_white(*n)) {
        let r = Rect::from_min_size(pos2(place(n) + w * 0.68, area.top()), vec2(w * 0.64, area.height() * 0.6));
        ui.painter().rect(r, 1.5, dim(ebony, n), Stroke::new(1.0, p.outline), StrokeKind::Inside);
        mark(r, n, if p.is_light() { p.region } else { p.text });
    }
}

/// No devices, in tests that bring none.
struct Nothing;

impl music::midi::Ports for Nothing {
    fn list(&mut self) -> anyhow::Result<Vec<music::midi::Port>> {
        Ok(Vec::new())
    }

    fn open(&mut self, port: &music::midi::Port, _: music::midi::Sink) -> anyhow::Result<Box<dyn music::midi::Connection>> {
        anyhow::bail!("{} is not there", port.name)
    }
}

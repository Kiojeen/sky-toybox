//! The panel "In the game", and the small window that can stay above the game.

use super::game::{COUNTS, From, View, describe, notes_from, place};
use super::{Room, layer_colour};
use crate::core::Cx;
use egui::{Color32, Rect, Sense, Vec2, ViewportBuilder, ViewportCommand, vec2};
use music::autoplay::schedule::{SPEED, TAP};
use music::autoplay::{Control, Learn, State, Why};
use music::Pad;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{ValueFormat, hint, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};

const WINDOW: Vec2 = vec2(344.0, 118.0);

/// Text in the colour of a refusal or of a result.
fn said(ui: &mut egui::Ui, bad: bool, text: &str) {
    let p = palette();
    ui.add(egui::Label::new(Type::Caption.text(text).color(if bad { p.warn() } else { p.success() })).wrap());
}

impl Room {
    pub fn game_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        self.game_sync();
        let running = self.game.running();
        scroll_body(ui, "game", |ui| {
            section_label(ui, "Play in the game");
            hint(ui, "Sends the key presses that play this sheet, so that your character plays it. Open the instrument in the game first.");
            let p = palette();
            ui.add(egui::Label::new(Type::Caption.text("Automating input in an online game may be against its rules. Using it is your own responsibility.").color(p.warn())).wrap());
            ui.add_space(space::XS);

            self.game_controls(ui, cx);
            if let Some((bad, text)) = self.game.said.clone() {
                said(ui, bad, &text);
            }
            ui.add_enabled_ui(!running, |ui| {
                self.game_layers(ui);
                self.game_timing(ui, cx);
            });
            self.game_screen(ui, cx);

            section_label(ui, "Keys sent");
            ui.add_enabled_ui(!running, |ui| self.game_keys(ui, cx));

            section_label(ui, "Small window");
            self.game_window_switch(ui, cx);
        });
    }

    /// The button of the transport: sends the sheet to the game, or pauses and stops what is being
    /// sent. The choices behind it are in the panel, which a right click opens.
    pub fn game_transport(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if phone::HERE {
            return;
        }
        let tip = if self.game.running() { "" } else { "Play the sheet in the game" };
        if let Some(play) = &self.game.playing {
            let paused = play.is_paused();
            let (icon, what) = if paused { (Icon::Play, "Go on sending to the game") } else { (Icon::Pause, "Pause sending to the game") };
            if icon_toggle(ui, true, icon, what).clicked() {
                play.pause(!paused);
            }
            if icon_button(ui, Icon::Stop, "Stop sending to the game (Esc)").clicked() {
                play.stop();
            }
            return;
        }
        let ready = self.game_ready(cx);
        let r = ui.add_enabled_ui(ready.is_ok() && !self.game.busy(), |ui| icon_button(ui, Icon::Piano, tip)).inner;
        let r = match &ready {
            Ok(_) => r.on_hover_text("Play the sheet in the game: its keys are pressed after a short count. Right click for the settings"),
            Err(why) => r.on_disabled_hover_text(format!("{why}. Right click for the settings")),
        };
        if r.clicked() {
            self.game_start(cx);
        }
        let want = &mut self.want;
        r.context_menu(|ui| {
            if ui.button("Settings for the game").clicked() {
                *want = Some(super::P::Game);
                ui.close();
            }
        });
    }

    /// Start or stop, the state, and what stops it from starting.
    fn game_controls(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        if let Some(play) = &self.game.playing {
            let status = play.status();
            let view = &self.game.view;
            ui.horizontal_wrapped(|ui| {
                let paused = play.is_paused();
                let (icon, text) = if paused { (Icon::Play, "Go on") } else { (Icon::Pause, "Pause") };
                if icon_text_button(ui, icon, text).on_hover_text("Stops sending the keys, and goes on from the same place").clicked() {
                    play.pause(!paused);
                }
                if primary_button(ui, Icon::Stop, "Stop").on_hover_text("Esc").clicked() {
                    play.stop();
                }
            });
            ui.add(egui::Label::new(Type::Body.text(describe(&status.state))).wrap());
            if !matches!(status.state, State::CountIn { .. }) {
                hint(ui, format!("{}. Layers: {}", place(status.tick, view.bpm, view.bar), view.layers));
            }
            return;
        }
        let ready = self.game_ready(cx);
        let r = ui.add_enabled_ui(ready.is_ok() && !self.game.busy(), |ui| primary_button(ui, Icon::Play, "Play in the game")).inner;
        let r = match &ready {
            Ok(_) => r.on_hover_text("Starts after a short count, to bring the game window to the front"),
            Err(why) => r.on_disabled_hover_text(why.clone()),
        };
        if r.clicked() {
            self.game_start(cx);
        }
        match (&ready, &self.game.ended) {
            (Err(why), _) => {
                ui.add(egui::Label::new(Type::Caption.weak(why)).wrap());
            }
            (Ok(_), Some(end)) => {
                ui.add(egui::Label::new(Type::Body.text(describe(end)).color(if matches!(end, State::Failed(_)) { p.warn() } else { p.text })).wrap());
            }
            (Ok(_), None) => {
                let layers = self.chosen_layers();
                let from = self.game_from(cx);
                let n = notes_from(self.desk.sheet(), &layers, from);
                hint(ui, format!("{n} notes to send. There is a count of {} seconds first. Esc stops, and so does the end of the sheet.", cx.prefs.music.game.count_in));
            }
        }
    }

    fn game_layers(&mut self, ui: &mut egui::Ui) {
        section_label(ui, "Layers to send");
        let mut chosen = self.game.chosen.clone();
        for (i, on) in chosen.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                ui.painter().rect_filled(dot, 2.0, layer_colour(i));
                ui.checkbox(on, self.layer_name(i));
            });
        }
        self.game.chosen = chosen;
        hint(ui, "Notes that start together press their keys together. Layers that are not ticked are not sent. The app itself makes no sound while it sends.");
    }

    fn game_timing(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let set = &mut cx.prefs.music.game;
        section_label(ui, "Timing");
        property_with(ui, "From", |ui| {
            segmented(ui, &mut set.from, &[(From::Playhead, "Playhead"), (From::Beginning, "Beginning"), (From::Loop, "Loop start")]);
        });
        slider_row(ui, "Speed", &mut set.speed, SPEED, 1.0, ValueFormat::PERCENT);
        let mut tap = set.tap_ms as f32;
        if slider_row(ui, "Key down for", &mut tap, *TAP.start() as f32..=*TAP.end() as f32, 45.0, ValueFormat::unit(0, " ms")) {
            set.tap_ms = tap.round() as u32;
        }
        hint(ui, "How long a key is held for a note that is not held in the game. Notes of instruments that hold them are held for their length.");
        property_with(ui, "Count in", |ui| {
            let options: Vec<(u32, String)> = COUNTS.iter().map(|c| (*c, format!("{c} s"))).collect();
            let options: Vec<(u32, &str)> = options.iter().map(|(c, t)| (*c, t.as_str())).collect();
            segmented(ui, &mut set.count_in, &options);
        });
    }

    /// Looking at the screen: whether it can, what was learnt, and learning.
    fn game_screen(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        section_label(ui, "The instrument on the screen");
        let pad = self.game_parts_pad().unwrap_or_else(|| self.pad_now());
        let why_not = self.game.support().screen.clone();
        if let Some(why) = why_not {
            cx.prefs.music.game.watch = false;
            hint(ui, format!("It cannot look at the screen here: {why}."));
            hint(ui, "It sends the keys until you pause or stop it, so pause it when the instrument is closed.");
            self.game_system(ui);
            return;
        }
        let busy = self.game.busy();
        let running = self.game.running();
        ui.add_enabled_ui(!running, |ui| {
            toggle_row(ui, "Pause when it is not shown", &mut cx.prefs.music.game.watch);
        });
        hint(ui, "It looks at the part of the screen where the keys are. When they are gone or covered it lets go of every key, and it goes on from the same place once they are back.");
        if let Some((l, learning_pad)) = &self.game.learning {
            let text = match l.state() {
                Learn::Counting { step: 1, left } => format!("Picture 1 in {left}: show the instrument in the game, and keep still"),
                Learn::Counting { left, .. } => format!("Picture 2 in {left}: close the instrument, and keep everything else as it was"),
                _ => "Working it out".to_owned(),
            };
            ui.add(egui::Label::new(Type::Body.text(format!("{} keys. {text}", learning_pad.keys()))).wrap());
            if ui.button("Cancel").clicked() {
                l.cancel();
            }
            return;
        }
        let learnt = self.game.learnt(pad);
        hint(ui, if learnt { format!("Learnt for instruments with {} keys.", pad.keys()) } else { format!("Not learnt yet for instruments with {} keys.", pad.keys()) });
        ui.horizontal_wrapped(|ui| {
            let ok = !busy && !running;
            let learn = ui.add_enabled_ui(ok, |ui| icon_text_button(ui, Icon::Eye, if learnt { "Learn again" } else { "Learn the instrument" })).inner;
            if learn.on_hover_text("Takes two pictures of the screen, five seconds apart: with the instrument open, then closed").clicked() {
                self.game_learn(cx, pad);
            }
            if learnt {
                let check = ui.add_enabled_ui(ok, |ui| icon_text_button(ui, Icon::Search, "Check now")).inner;
                if check.on_hover_text("Looks once and says whether the instrument is shown").clicked() {
                    self.game_check(cx, pad);
                }
            }
        });
        if self.game.checking.is_some() {
            hint(ui, "Looking.");
        }
        self.game_system(ui);
    }

    /// What the system is and what it asks of the user.
    fn game_system(&mut self, ui: &mut egui::Ui) {
        let s = self.game.support().clone();
        let mut note = format!("System: {}.", s.system);
        if let Some(c) = &s.caveat {
            note.push(' ');
            note.push_str(c);
            note.push('.');
        }
        hint(ui, note);
    }

    /// The pad of the chosen layers, if there are any.
    fn game_parts_pad(&self) -> Option<Pad> {
        let first = *self.chosen_layers().first()?;
        self.stand.all.as_ref()?;
        Some(self.stand.pad(&self.desk.sheet().layers[first].instrument))
    }

    fn game_keys(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let now = self.pad_now();
        let pad = *self.game.pad_tab.get_or_insert(now);
        let mut tab = pad;
        segmented(ui, &mut tab, &[(Pad::Fifteen, "15 keys"), (Pad::Eight, "8 keys"), (Pad::Four, "4 keys")]);
        self.game.pad_tab = Some(tab);
        if tab != pad {
            self.game.rebinding = None;
        }
        let waiting = self.game.rebinding;
        let width = ((ui.available_width() - 4.0 * 4.0) / tab.columns() as f32).clamp(28.0, 52.0);
        for row in 0..tab.rows() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for col in 0..tab.columns() {
                    let key = row * tab.columns() + col;
                    let label = if waiting == Some((tab, key)) { "...".to_owned() } else { cx.prefs.music.game.keys.key(tab, key).map_or("?".into(), |k| k.name().to_owned()) };
                    let r = ui.add_sized([width, 30.0], egui::Button::new(label).selected(waiting == Some((tab, key))));
                    if r.on_hover_text(format!("{}: press a key to send for it", tab.label(key))).clicked() {
                        self.game.rebinding = Some((tab, key));
                    }
                }
            });
        }
        if self.game.rebinding.is_some() {
            hint(ui, "Press the key to send. Esc leaves it as it was.");
        } else {
            hint(ui, "The game reads keys by their place on a US keyboard, as these are named. Click a key to send another.");
        }
        if !cx.prefs.music.game.keys.is_standard(tab) && ui.button("Use the game's keys").clicked() {
            cx.prefs.music.game.keys.reset(tab);
            self.game.rebinding = None;
        }
    }

    fn game_window_switch(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        toggle_row(ui, "Show it over the game", &mut cx.prefs.music.game.window);
        hint(ui, "A small window of this app with the state, the layers, the place, Pause and Stop. Drag it over a corner of the game. Nothing is drawn into the game itself.");
        let s = self.game.support().clone();
        match s.on_top {
            Some(why) => said(ui, true, &format!("It cannot stay above other windows here. {why}.")),
            None => {
                hint(ui, "It stays above the game when that is in a window or in borderless full screen. Keep this window open behind it, not minimised.");
            }
        }
        hint(ui, "A click on the small window gives it the keyboard, and the keys wait until you click the game again.");
    }

    /// The small window, while something is being sent.
    pub fn game_window(&self, ctx: &egui::Context, cx: &Cx) {
        let Some(play) = &self.game.playing else { return };
        if !cx.prefs.music.game.window {
            return;
        }
        let control = play.control();
        let (view, focus, at) = (Arc::clone(&self.game.view), Arc::clone(&self.game.window_focus), Arc::clone(&self.game.window_at));
        let mut builder = ViewportBuilder::default().with_title("Sky Toybox: in the game").with_inner_size(WINDOW).with_decorations(false).with_transparent(true).with_always_on_top().with_resizable(false).with_taskbar(false);
        if let Some(pos) = *at.lock().unwrap_or_else(|e| e.into_inner()) {
            builder = builder.with_position(pos);
        }
        ctx.show_viewport_deferred(egui::ViewportId::from_hash_of("autoplay-window"), builder, move |ui, _class| {
            let ctx = ui.ctx().clone();
            ctx.request_repaint_after(Duration::from_millis(100));
            focus.store(ctx.input(|i| i.focused), Ordering::Relaxed);
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                *at.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.min);
            }
            small_window(ui, &control, &view);
        });
    }
}

/// What is in the small window.
pub fn small_window(ui: &mut egui::Ui, control: &Control, view: &View) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 8.0, Color32::from_black_alpha(200));
    let drag = ui.interact(rect, ui.scope_id().with("drag"), Sense::click_and_drag());
    if drag.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let status = control.status();
    let inner = Rect::from_min_max(rect.min + vec2(12.0, 10.0), rect.max - vec2(12.0, 10.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    let ink = match &status.state {
        State::Playing => Color32::from_rgb(120, 220, 140),
        State::Held { why: Why::NoPicture(_), .. } | State::Failed(_) => Color32::from_rgb(240, 130, 110),
        State::Held { .. } | State::CountIn { .. } => Color32::from_rgb(245, 200, 100),
        _ => Color32::from_gray(200),
    };
    let text = describe(&status.state);
    c.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 4.5, ink);
        ui.add(egui::Label::new(Type::Body.text(text).color(Color32::WHITE)).truncate());
    });
    let line = if matches!(status.state, State::CountIn { .. }) { "Drag this window over the game".to_owned() } else { format!("{}. {}", place(status.tick, view.bpm, view.bar), view.layers) };
    c.add(egui::Label::new(Type::Caption.text(line).color(Color32::from_gray(210))).truncate());
    c.add_space(space::XS);
    c.horizontal(|ui| {
        let over = status.state.is_over();
        let paused = control.hand.load(Ordering::Relaxed);
        let (icon, name) = if paused { (Icon::Play, "Go on") } else { (Icon::Pause, "Pause") };
        if ui.add_enabled_ui(!over, |ui| icon_text_button(ui, icon, name)).inner.clicked() {
            control.hold(!paused);
        }
        if ui.add_enabled_ui(!over, |ui| primary_button(ui, Icon::Stop, "Stop")).inner.clicked() {
            control.end();
        }
    });
}

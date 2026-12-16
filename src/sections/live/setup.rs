//! The Game panel: what is known of the running game, and the add-on that shows everything in
//! it, step by step.

use super::link::Tie;
use super::prefs::Pace;
use super::view::dot;
use super::Live;
use crate::core::{Action, Cx};
use egui::{Align, Layout, Rect, Sense, pos2, vec2};
use live::session::{Connected, Status};
use live::setup::{self, Obstacle, State};
use std::time::Duration;
use ui::icon::{Icon, icon_button, paint_icon, primary_button};
use ui::palette;
use ui::theme::{Type, inset, space};
use ui::widgets::{StatusKind, hint, property, scroll_body, section_label, segmented, status_box, toggle_row};

/// A note the add-on left this recently is of the game that runs now.
const RECENT: Duration = Duration::from_secs(6 * 3600);

impl Live {
    pub(super) fn game_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        scroll_body(ui, "live-game", |ui| {
            self.where_it_is(ui, cx);
            section_label(ui, "The add-on");
            match (self.link.obstacle, self.link.tie()) {
                (Some(Obstacle::System), _) => {
                    ui.label("On this system the app can only follow the game. Sky draws with Metal here, and the system lets no program look into another one's graphics.");
                }
                (Some(Obstacle::Sandbox), _) => {
                    ui.label("Your Steam runs in a sandbox (Flatpak or Snap) with a home folder of its own, where the add-on cannot reach. Following the game works all the same.");
                }
                (Some(Obstacle::OwnSandbox), _) => {
                    ui.label("This copy of the app runs in Flatpak's sandbox, from where it cannot put the add-on in place. Following the game works all the same. For the add-on, use the AppImage or the plain download instead.");
                }
                (None, Tie::Live(c)) => self.connected(ui, cx, &c),
                (None, _) => self.steps(ui, cx),
            }
        });
    }

    fn where_it_is(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let (ink, short) = self.standing(cx);
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            dot(ui, ink);
            ui.label(Type::Strong.text(short));
        });
        let level = self.link.level();
        let info = level.as_ref().and_then(|id| cx.lib.install.as_ref()?.level(id));
        let off = self.link.tie() == Tie::Off;
        let text = match (info, level) {
            (Some(l), _) => {
                let place = if l.title == l.realm { l.title.clone() } else { format!("{}, {}", l.title, l.realm) };
                if off { format!("It was last in {place}.") } else { format!("In {place}.") }
            }
            (None, Some(id)) => format!("In a level called {id}, which the app does not know."),
            (None, None) if off => "The app has not seen it open a level.".into(),
            (None, None) => "It has not opened a level yet.".into(),
        };
        ui.add(egui::Label::new(Type::Body.weak(text)).wrap());
        ui.add_space(space::S);
        toggle_row(ui, "Follow the game", &mut cx.prefs.live.follow);
        hint(ui, "Opens each level Sky opens. Only the level's name is read, from the game's own log. Nothing of the game is touched.");
    }

    fn connected(&mut self, ui: &mut egui::Ui, cx: &mut Cx, c: &Connected) {
        ui.label("Connected. You see what the game has loaded: you, the people around you, creatures, effects and the light.");
        ui.add_space(space::S);
        ui.horizontal(|ui| {
            segmented(ui, &mut cx.prefs.live.pace, &Pace::ALL);
            if cx.prefs.live.pace == Pace::Paused && ui.button("Look once").clicked() {
                self.link.look();
            }
        });
        hint(ui, cx.prefs.live.pace.about());
        ui.add_space(space::S);
        if c.looks > 0 {
            property(ui, "Cost to Sky", format!("{:.2} ms a look", c.cost.as_secs_f64() * 1000.0));
            property(ui, "Copied", format!("{:.1} MB a look", c.copied as f64 / (1 << 20) as f64));
        }
        property(ui, "Graphics", c.card.clone());
        ui.add_space(space::M);
        self.take_away(ui, cx);
    }

    /// What to do until the add-on answers.
    fn steps(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(a) = &self.link.add_on else {
            ui.label("There is no folder on this computer the add-on could go to.");
            return;
        };
        let (state, places) = (a.state, a.places.list());
        ui.label("With a small add-on inside Sky, this also shows what the game itself has loaded: you and the people around you, creatures, effects, the light, and whatever has been switched on or moved.");
        ui.add_space(space::S);
        let text = "This is unofficial. Sky's terms may not allow hooking into the game, and your account could be restricted for it. Following the game without the add-on is the gentler choice.";
        status_box(ui, StatusKind::Warning, text);
        ui.add_space(space::S);

        step(ui, 1, state == State::Ready, "Put the add-on in place", |ui| {
            hint(ui, if places.len() > 2 { "Makes two files and a note for Vulkan, for you only and outside the game's folder:" } else { "Makes two files, for you only and outside the game's folder:" });
            for p in &places {
                path(ui, p);
            }
            ui.add_space(2.0);
            match state {
                State::Absent => {
                    if primary_button(ui, Icon::Import, "Install the add-on").clicked() {
                        self.put(cx);
                    }
                }
                State::Old => {
                    hint(ui, "What is there is from another version of this app.");
                    if primary_button(ui, Icon::Import, "Update the add-on").clicked() {
                        self.put(cx);
                    }
                }
                State::Ready => self.take_away(ui, cx),
            }
        });
        step(ui, 2, false, "Tell Steam to use it", |ui| {
            hint(ui, "In Steam, right-click Sky, open Properties, and put this under Launch options:");
            let line = setup::launch_options();
            ui.horizontal(|ui| {
                let w = ui.available_width() - 32.0;
                egui::Frame::new().fill(inset()).stroke(egui::Stroke::new(1.0, palette().hairline)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                    ui.set_width(w - 18.0);
                    ui.add(egui::Label::new(egui::RichText::new(&line).monospace()).truncate());
                });
                if icon_button(ui, Icon::Copy, "Copy").clicked() {
                    ui.ctx().copy_text(line.clone());
                    cx.notes.info("Copied. Paste it under Launch options in Steam");
                }
            });
            if cfg!(windows) {
                hint(ui, "If something is there already, keep it behind %command%, inside the quotes.");
            } else {
                hint(ui, "If something is there already, put TOYBOX_LIVE=1 in front of it.");
            }
        });
        let running = self.link.tie() == Tie::Log;
        step(ui, 3, false, if running { "Close Sky and start it again" } else { "Start Sky" }, |ui| {
            hint(ui, "The add-on is only loaded when Sky starts. Nothing else on this computer uses it.");
        });
        self.trouble(ui, cx);
    }

    fn trouble(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let says = match self.link.status() {
            Some(Status::Taken) => Some((StatusKind::Info, "Another window of this app is connected to Sky. Close it to connect here.".to_owned())),
            Some(Status::Failed(e)) => Some((StatusKind::Error, format!("The app cannot listen for the add-on: {e}"))),
            _ if self.link.is_missing(cx.now) => Some((
                StatusKind::Warning,
                if loaded_lately() {
                    "Sky has loaded the add-on, but it has not called yet. If this stays, start Sky again.".to_owned()
                } else {
                    "Sky runs, but without the add-on. Check the line in step 2, then close Sky and start it again.".to_owned()
                },
            )),
            _ => None,
        };
        if let Some((kind, text)) = says {
            ui.add_space(space::S);
            status_box(ui, kind, &text);
        }
    }

    fn put(&mut self, cx: &mut Cx) {
        match self.link.install() {
            Ok(()) => cx.notes.info("The add-on is in place"),
            Err(e) => cx.notes.error(format!("The add-on was not installed: {e:#}")),
        }
    }

    fn take_away(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if ui.button("Remove the add-on").on_hover_text("Deletes everything step 1 made. The line in Steam then does nothing and can stay or go").clicked() {
            match self.link.remove() {
                Ok(()) => cx.notes.info("The add-on is gone"),
                Err(e) if cfg!(windows) => cx.notes.error(format!("Close Sky first, then remove the add-on: {e:#}")),
                Err(e) => cx.notes.error(format!("The add-on was not removed: {e:#}")),
            }
        }
    }

    /// For parts that need the add-on: why they are grey, and the way to it.
    pub(super) fn needs_add_on(&mut self, ui: &mut egui::Ui, what: &str) {
        ui.add_space(space::XS);
        let ways = match self.link.obstacle {
            Some(_) => "which cannot be used on this system.",
            None if self.link.is_installed() => "which answers once Sky runs with it.",
            None => "which you can set up in the Game panel.",
        };
        hint(ui, format!("{what} come from the game through the add-on, {ways}"));
        if self.link.obstacle.is_none() && !self.link.is_installed() && !self.dock.is_showing(super::P::Game) && ui.button("Set it up").clicked() {
            self.reveal_game = true;
        }
    }
}

/// Whether a program has loaded the add-on in the last hours.
fn loaded_lately() -> bool {
    let at = capture::channel::mark().and_then(|m| std::fs::metadata(m).ok()?.modified().ok());
    at.is_some_and(|t| t.elapsed().is_ok_and(|e| e < RECENT))
}

/// A numbered step; the number turns into a tick when it is done.
fn step(ui: &mut egui::Ui, n: usize, done: bool, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    const INDENT: f32 = 28.0;
    let p = palette();
    ui.add_space(space::S);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let c = pos2(r.left() + 10.0, r.center().y);
    if done {
        ui.painter().circle_filled(c, 10.0, p.success());
        paint_icon(ui.painter(), Rect::from_center_size(c, vec2(12.0, 12.0)), Icon::Check, p.region);
    } else {
        ui.painter().circle(c, 9.5, p.inset, egui::Stroke::new(1.0, p.outline));
        ui.painter().text(c, egui::Align2::CENTER_CENTER, n.to_string(), Type::Caption.font(), p.text);
    }
    ui.painter().text(pos2(r.left() + INDENT, r.center().y), egui::Align2::LEFT_CENTER, title, Type::Strong.font(), p.text);
    let w = ui.available_width() - INDENT;
    ui.horizontal_top(|ui| {
        ui.add_space(INDENT);
        ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_max_width(w);
            ui.set_min_width(w);
            add(ui);
        });
    });
}

/// A long path. It may break anywhere, as it has no spaces.
fn path(ui: &mut egui::Ui, text: &str) {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), egui::FontId::monospace(Type::Caption.font().size), palette().text, ui.available_width());
    job.wrap.break_anywhere = true;
    ui.add(egui::Label::new(job).selectable(true));
}

pub(super) fn use_level(cx: &mut Cx, id: &str) {
    cx.act(Action::UseLevel(id.to_owned()));
    cx.act(Action::Go(crate::core::Section::World));
}

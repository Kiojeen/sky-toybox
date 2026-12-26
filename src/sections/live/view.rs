//! The picture of the game's world, with what floats over it: tools, where things stand, and
//! what the game and the app are doing.

use super::fly::{Eye, FOV, Flight, Fly, SPEED};
use super::light::Lamp;
use super::link::Tie;
use super::shown::{Loaded, wanted};
use super::{Live, P};
use crate::core::prefs::Keys;
use crate::core::{Action, Cx};
use crate::stage::Stage;
use egui::{Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use glam::{Vec2, Vec3};
use live::world::Camera;
use live::world::who::Sort;
use std::time::Duration;
use ui::dock::Edge;
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{ValueFormat, centered_card, empty_state, floating_frame, hint, key_hint, progress_bar, slider_row};

/// Tip in [`Prefs::seen`](crate::core::Prefs::seen) once the user knows how to fly.
const KNOWS_FLYING: &str = "live-fly";
/// How far the outline of the game's camera reaches, in metres: a mark, not a wall.
const DEEP: f32 = 0.45;
/// How high a kid's head is above its feet.
const HEAD: f32 = 1.5;

impl Live {
    /// Fills the middle of the section.
    pub(super) fn world(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, palette().window);
        if cx.lib.install.is_none() || cx.lib.levels.is_empty() {
            stage.waiting(ui, rect, cx);
            return;
        }
        let response = ui.interact(rect, ui.scope_id().with("world"), Sense::click_and_drag());
        if response.clicked() || response.drag_started() {
            // Letters typed from now on fly, they no longer search.
            ui.memory_mut(|m| m.stop_text_input());
        }
        let game = self.link.moment.as_ref().filter(|_| self.link.is_live()).and_then(|m| m.view);
        let here = self.shown.loaded().is_some();
        let mut moving = false;
        if here {
            self.keys(cx, game.map(|v| v.camera));
            moving = self.flight.steer(ui, &response, &mut cx.prefs.live, cx.dt);
            self.placed |= moving;
            if let Some(v) = game.filter(|_| self.flight.riding) {
                self.flight.ride(&v.camera, cx.dt);
                moving = true;
            }
        }
        // Along with the game the opening is the game's too, or the two pictures would not match.
        let fov = game.filter(|_| self.flight.riding).map_or(cx.prefs.live.fov, |v| v.camera.fov().to_degrees());
        let eye = Eye::new(self.flight.now, fov, rect);
        let lamp = self.shown.loaded().map(|l| match &game {
            Some(v) if cx.prefs.live.game_light => Lamp::now(&l.level, eye.fly.eye, v),
            _ => Lamp::at(&l.level, eye.fly.eye),
        });
        let texture = match lamp {
            Some(lamp) => self.shown.draw(cx, &eye, &lamp, &cx.prefs.live.clone(), game.is_some(), self.link.tie() != Tie::Off),
            None => self.shown.texture,
        };
        if let Some(t) = texture {
            // The last picture of one level waits, dimmed, for the next.
            let ink = if here { Color32::WHITE } else { Color32::from_gray(70) };
            ui.painter().image(t, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), ink);
        }
        if here {
            if response.double_clicked()
                && let Some(p) = response.interact_pointer_pos()
            {
                self.fly_to(cx, &eye, p);
            }
            if cx.prefs.live.marks {
                self.marks(ui, cx, &eye);
            }
            self.repaint(cx, moving);
            self.tools(ui, rect, cx, game.map(|v| v.camera));
            self.how_to_fly(ui, rect, cx);
            self.notice(ui, rect, cx);
        } else {
            self.nothing_yet(ui, rect, cx);
        }
        self.pill(ui, rect, cx);
    }

    /// Water, clouds and grass move by themselves. While the user is in the game, and while
    /// nobody flies, the card is left to the game.
    fn repaint(&self, cx: &Cx, moving: bool) {
        let focused = cx.ctx.input(|i| i.focused);
        if cx.prefs.live.gentle && self.link.tie() != Tie::Off {
            let gap = self.shown.share.gap();
            cx.ctx.request_repaint_after(Duration::from_secs_f64(if moving { gap } else { gap.max(0.1) }));
            return;
        }
        match (focused, moving) {
            (true, true) => cx.ctx.request_repaint(),
            (true, false) => cx.ctx.request_repaint_after(Duration::from_millis(30)),
            (false, _) => cx.ctx.request_repaint_after(Duration::from_millis(100)),
        }
    }

    fn keys(&mut self, cx: &mut Cx, game: Option<Camera>) {
        if Keys::hit(cx.ctx, &cx.prefs.keys.frame) {
            self.go_to_kid(cx);
        }
        if Keys::hit(cx.ctx, "G") && let Some(c) = game {
            self.flight.go(Flight::of_game(&c));
        }
        if Keys::hit(cx.ctx, "R") && game.is_some() {
            self.flight.riding = !self.flight.riding;
        }
        if Keys::hit(cx.ctx, "M") {
            cx.prefs.live.marks = !cx.prefs.live.marks;
        }
    }

    /// To a little before the place that was double-clicked.
    fn fly_to(&mut self, cx: &Cx, eye: &Eye, p: egui::Pos2) {
        let uv = (p - eye.rect.min) / eye.rect.size();
        let Some(at) = self.shown.surface_at(cx, Vec2::new(uv.x, uv.y)) else { return };
        let way = at - eye.fly.eye;
        let stop = (way.length() * 0.2).clamp(1.5, 12.0);
        self.placed = true;
        self.flight.go(Fly { eye: at - way.normalize_or_zero() * stop.min(way.length()), ..eye.fly });
    }

    /// To the player's kid, from behind it as the game sees it.
    pub(super) fn go_to_kid(&mut self, cx: &Cx) {
        let Some(v) = self.link.moment.as_ref().and_then(|m| m.view) else { return };
        let Some(feet) = v.player else { return };
        let mut back = -v.camera.forward();
        back.y = 0.0;
        let head = feet + Vec3::Y * HEAD * 0.7;
        self.placed = true;
        self.flight.go(Fly::looking(head + back.normalize_or(Vec3::Z) * 4.2 + Vec3::Y * 1.1, head));
        cx.ctx.request_repaint();
    }

    fn marks(&self, ui: &egui::Ui, cx: &Cx, eye: &Eye) {
        let Some(view) = self.link.moment.as_ref().and_then(|m| m.view).filter(|_| self.link.is_live()) else { return };
        let painter = ui.painter_at(eye.rect);
        let p = palette();
        for f in &self.found {
            let far = f.middle().distance(eye.fly.eye);
            if !matches!(f.sort, Sort::Person) || !wanted(f.sort, &cx.prefs.live) || far < 3.0 {
                continue;
            }
            if let Some((at, _)) = eye.screen(Vec3::new(f.middle().x, f.max.y + 0.35, f.middle().z)) {
                painter.circle(at, 3.5, p.region, Stroke::new(1.5, p.text));
            }
        }
        if let Some(feet) = view.player
            && let Some((at, _)) = eye.screen(feet + Vec3::Y * (HEAD + 0.35))
        {
            label(&painter, at, "You", p.accent, p.on_accent());
        }
        if !self.flight.riding && view.camera.eye.distance(eye.fly.eye) > 2.5 {
            let ink = Stroke::new(1.5, p.accent);
            for [a, b] in frustum(&view.camera) {
                if let Some(l) = eye.line(a, b) {
                    painter.line_segment(l, ink);
                }
            }
            if let Some((at, _)) = eye.screen(view.camera.eye + Vec3::Y * 0.3) {
                label(&painter, at, "Game's camera", p.region, p.text);
            }
        }
    }

    fn tools(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx, game: Option<Camera>) {
        let player = self.link.moment.as_ref().and_then(|m| m.view).and_then(|v| v.player).filter(|_| game.is_some());
        let why = if self.link.is_live() { "The game has not said where it is yet" } else { "This needs the add-on. The Game panel says how" };
        egui::Area::new(egui::Id::unique("live-tools"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.left_top() + vec2(space::S, space::S))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.add_enabled_ui(player.is_some(), |ui| {
                            if icon_toggle(ui, false, Icon::Kid, &format!("Go to your kid ({})", cx.prefs.keys.frame)).on_disabled_hover_text(why).clicked() {
                                self.go_to_kid(cx);
                            }
                        });
                        ui.add_enabled_ui(game.is_some(), |ui| {
                            if icon_toggle(ui, false, Icon::Camera, "Go where the game's camera is (G)").on_disabled_hover_text(why).clicked()
                                && let Some(c) = &game
                            {
                                self.flight.go(Flight::of_game(c));
                            }
                            if icon_toggle(ui, self.flight.riding, Icon::Link, "Ride along with the game's camera (R)").on_disabled_hover_text(why).clicked() {
                                self.flight.riding = !self.flight.riding;
                            }
                        });
                        ui.separator();
                        if icon_toggle(ui, cx.prefs.live.marks, Icon::Marker, "Show where you, others and the game's camera are (M)").clicked() {
                            cx.prefs.live.marks = !cx.prefs.live.marks;
                        }
                        let speed = ValueFormat::unit(if cx.prefs.live.speed < 10.0 { 1 } else { 0 }, " m/s").show(cx.prefs.live.speed);
                        let r = icon_text_button(ui, Icon::Fly, &speed).on_hover_text("How fast you fly, and the lens. Turning the wheel while you look around changes the speed too");
                        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                            ui.set_width(260.0);
                            speed_and_lens(ui, cx);
                        });
                    });
                });
            });
    }

    /// Top right: where the picture comes from.
    fn pill(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        let (ink, short) = self.standing(cx);
        let name = self.shown.id().and_then(|id| cx.lib.install.as_ref()?.level(id)).map(|l| l.title.clone());
        // Beside the tools, or not at all in a narrow view: the Game panel says the same.
        if rect.width() < 480.0 {
            return;
        }
        egui::Area::new(egui::Id::unique("live-pill"))
            .order(egui::Order::Middle)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(rect.right_top() + vec2(-space::S, space::S))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        // As tall as the tools on the other side.
                        ui.set_min_height(26.0);
                        ui.spacing_mut().item_spacing.x = space::S;
                        dot(ui, ink);
                        ui.label(Type::Strong.text(short));
                        if let Some(n) = name {
                            ui.label(Type::Body.weak(n));
                        }
                    });
                });
            });
    }

    /// How it stands, as a colour and two words.
    pub(super) fn standing(&self, cx: &Cx) -> (Color32, &'static str) {
        let p = palette();
        match self.link.tie() {
            Tie::Live(c) if c.idle => (p.warn(), "Sky is hidden"),
            Tie::Live(_) if cx.prefs.live.pace.every().is_none() => (p.warn(), "Paused"),
            Tie::Live(_) => (p.success(), "Live"),
            Tie::Log if cx.prefs.live.follow => (p.accent, "Following Sky"),
            Tie::Log => (p.accent, "Sky is running"),
            Tie::Off => (p.text_weak, "Sky is not running"),
        }
    }

    /// The keys, until the user says they know them.
    fn how_to_fly(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        if cx.prefs.seen.contains(KNOWS_FLYING) || rect.width() < 560.0 {
            return;
        }
        egui::Area::new(egui::Id::unique("live-keys"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(rect.center_bottom() - vec2(0.0, space::M))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (keys, what) in [("Drag", "look around"), ("W A S D", "fly"), ("Q  E", "down, up"), ("Shift", "faster"), ("Double-click", "fly there")] {
                            key_hint(ui, keys);
                            ui.label(Type::Caption.weak(what));
                            ui.add_space(2.0);
                        }
                        if icon_button(ui, Icon::Close, "Got it. The keys are under F1 too").clicked() {
                            cx.prefs.seen.insert(KNOWS_FLYING.into());
                        }
                    });
                });
            });
    }

    /// Something the user may want to know or do, at the top.
    fn notice(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        let elsewhere = self.link.level().filter(|l| self.link.tie() != Tie::Off && self.shown.id().is_some_and(|id| !id.eq_ignore_ascii_case(l)));
        let there = elsewhere.as_ref().and_then(|id| cx.lib.install.as_ref()?.level(id)).cloned();
        let missing = self.link.is_missing(cx.now) && !self.dock.is_showing(P::Game);
        if there.is_none() && !missing {
            return;
        }
        egui::Area::new(egui::Id::unique("live-notice"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(rect.center_top() + vec2(0.0, 56.0))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                floating_frame().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(l) = there {
                            ui.label(format!("Sky is in {} now", l.title));
                            if ui.button("Go there").clicked() {
                                self.asked = Some(l.id);
                            }
                        } else {
                            ui.label("Sky runs without the add-on");
                            if ui.button("Show what to do").clicked() {
                                self.dock.reveal(P::Game, Edge::Left);
                            }
                        }
                    });
                });
            });
    }

    /// In place of the world: loading it, why it is not there, or how to get one.
    fn nothing_yet(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx) {
        if let Some((info, at, doing)) = self.shown.loading() {
            let title = info.title.clone();
            let mut stop = false;
            centered_card(ui, rect, "live-loading", |ui| {
                ui.set_width(280.0);
                ui.label(Type::Strong.text(format!("Loading {title}")));
                ui.add_space(space::S);
                progress_bar(ui, 280.0, (at > 0.0).then_some(at));
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    hint(ui, if doing.is_empty() { "Starting".to_owned() } else { doing });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| stop = ui.button("Stop").clicked());
                });
            });
            if stop {
                self.shown.cancel();
            }
            return;
        }
        if let Some(why) = self.shown.failed().map(str::to_owned) {
            centered_card(ui, rect, "live-failed", |ui| {
                ui.set_width(300.0);
                ui.label(Type::Strong.text("The level is not loaded"));
                ui.add_space(space::XS);
                ui.label(Type::Body.weak(why));
                ui.add_space(space::S);
                if ui.button("Try again").clicked() {
                    self.again = true;
                }
            });
            return;
        }
        let last = self.link.level().and_then(|id| cx.lib.install.as_ref()?.level(&id).cloned());
        if self.link.tie() != Tie::Off {
            match last.filter(|_| !cx.prefs.live.follow) {
                Some(l) => {
                    let body = "The app does not follow the game at the moment, so it has not gone there.";
                    if empty_state(ui, Icon::Live, &format!("Sky is in {}", l.title), body, Some("Go there")) {
                        self.asked = Some(l.id);
                    }
                }
                None => {
                    empty_state(ui, Icon::Live, "Waiting for a level", "Sky is running and has not opened a level yet. It appears here as soon as it does.", None);
                }
            }
            return;
        }
        ui.vertical_centered(|ui| {
            ui.add_space((rect.height() * 0.5 - 130.0).clamp(16.0, 260.0));
            let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            ui::icon::paint_icon(ui.painter(), r, Icon::Live, palette().accent);
            ui.add_space(space::S);
            ui.label(Type::Title.text("See the world your game is in"));
            ui.add_space(2.0);
            ui.scope(|ui| {
                ui.set_max_width(400.0_f32.min(ui.available_width() - 2.0 * space::M));
                ui.label(Type::Body.weak("Start Sky and this shows the level it opens. You fly through it as you like while your kid stays where it is, and the app goes along when you travel on."));
            });
            ui.add_space(space::M);
            match last {
                Some(l) => {
                    if primary_button(ui, Icon::World, &format!("Show {}", l.title)).on_hover_text("The level Sky had open last").clicked() {
                        self.asked = Some(l.id);
                    }
                    ui.add_space(space::XS);
                    ui.label(Type::Caption.weak("Where you were last"));
                }
                None => {
                    if ui.button("Browse the levels in World").clicked() {
                        cx.act(Action::Go(crate::core::Section::World));
                    }
                }
            }
        });
    }
}

pub(super) fn speed_and_lens(ui: &mut egui::Ui, cx: &mut Cx) {
    let l = &mut cx.prefs.live;
    // Equal steps feel equal.
    let mut log = l.speed.log2();
    let stops = SPEED.start().log2()..=SPEED.end().log2();
    if speed_row(ui, &mut log, stops) {
        l.speed = log.exp2();
    }
    slider_row(ui, "Field of view", &mut l.fov, FOV, 55.0, ValueFormat::DEGREES);
}

/// A slider in powers of two that shows metres per second.
fn speed_row(ui: &mut egui::Ui, log: &mut f32, stops: std::ops::RangeInclusive<f32>) -> bool {
    let before = *log;
    ui::widgets::property_with(ui, "Speed", |ui| {
        ui.spacing_mut().button_padding.x = 4.0;
        ui.spacing_mut().slider_width = (ui.available_width() - 58.0 - space::S).max(32.0);
        ui.add(egui::Slider::new(log, stops.clone()).show_value(false));
        let mut v = log.exp2();
        let field = ValueFormat::unit(1, " m/s").drag(&mut v, SPEED);
        if ui.add_sized([58.0, ui::theme::control()], field).changed() {
            *log = v.max(*SPEED.start()).log2();
        }
    });
    *log != before
}

/// A filled spot of colour, as tall as a line of text.
pub(super) fn dot(ui: &mut egui::Ui, ink: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, ink);
}

/// A name above a point, with its foot on it.
fn label(painter: &egui::Painter, at: egui::Pos2, text: &str, fill: Color32, ink: Color32) {
    let g = painter.layout_no_wrap(text.to_owned(), Type::Caption.font(), ink);
    let r = Rect::from_center_size(at - vec2(0.0, 6.0 + g.size().y * 0.5), g.size() + vec2(12.0, 4.0));
    if !painter.clip_rect().intersects(r) {
        return;
    }
    painter.add(egui::Shape::convex_polygon(vec![pos2(at.x - 4.0, r.bottom() - 0.5), pos2(at.x + 4.0, r.bottom() - 0.5), at], fill, Stroke::NONE));
    painter.rect_filled(r, 4.0, fill);
    painter.galley(r.center() - g.size() * 0.5, g, ink);
}

/// The edges of what the game's camera sees, up to a metre away.
fn frustum(c: &Camera) -> [[Vec3; 2]; 8] {
    let back = c.view.inverse();
    let up = (c.fov() * 0.5).tan();
    let aspect = (c.proj.y_axis.y / c.proj.x_axis.x).abs().clamp(0.2, 5.0);
    let corner = |x: f32, y: f32| back.transform_point3(Vec3::new(x * up * aspect, y * up, -1.0) * DEEP);
    let [a, b, d, e] = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    [[c.eye, a], [c.eye, b], [c.eye, d], [c.eye, e], [a, b], [b, d], [d, e], [e, a]]
}

/// Where to stand in a level nobody has been seen in: a little above its start, looking at the
/// middle of it.
pub(super) fn first_look(l: &Loaded) -> Fly {
    let eye = l.start + Vec3::Y * 2.4;
    let mut to = l.middle - eye;
    to.y = 0.0;
    let to = to.normalize_or(Vec3::Z);
    Fly::looking(eye - to * 3.0, eye + to * 6.0 - Vec3::Y * 0.4)
}

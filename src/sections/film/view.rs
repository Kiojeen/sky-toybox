//! The film's picture: framed, with the titles on it, the camera to move and paths to walk.

use super::{Film, Sel, titles};
use crate::core::Cx;
use crate::stage::detail::Detail;
use crate::stage::gizmo::Lens;
use crate::stage::place::Dragged;
use crate::stage::view::ViewOpts;
use crate::stage::{Stage, film as staged};
use egui::{Align2, Color32, CursorIcon, PointerButton, Rect, Sense, Stroke, pos2, vec2};
use glam::Vec3;
use film::Mark;
use render::stage::ray_box;
use ui::icon::{Icon, icon_text_button, icon_toggle};
use ui::theme::{Type, space};
use ui::widgets::{centered_card, floating_frame, hint, progress_bar, segmented};
use ui::palette;

#[derive(Default)]
pub struct View {
    /// The mark being dragged: shot, kid, index.
    held: Option<(u64, u64, usize)>,
    /// The camera's hand was on the picture last frame.
    steering: bool,
}

impl Film {
    pub(super) fn picture(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let film_empty = cx.session.project.film.is_empty();
        if film_empty || cx.lib.outfits.is_none() || !stage.render.is_ready() {
            stage.few_tools = true;
            stage.view(ui, cx, ViewOpts { tools: film_empty, ..Default::default() });
            return;
        }
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, palette().window);
        let aspect = cx.session.project.film.aspect.ratio();
        let frame = {
            let room = area.shrink(space::S);
            let w = room.width().min(room.height() * aspect);
            Rect::from_center_size(room.center(), vec2(w, w / aspect)).round()
        };
        let r = ui.interact(frame, ui.scope_id().with("film-picture"), Sense::click_and_drag());

        self.settle(cx, stage);
        if !self.playing && !self.export.is_running() && !self.walking {
            self.steer(ui, cx, stage, &r);
        }
        let ppp = ui.ctx().pixels_per_point();
        let pixels = [(frame.width() * ppp).round() as u32, (frame.height() * ppp).round() as u32].map(|v| v.clamp(64, 3840));
        if !self.export.is_running() {
            // Time that ran on moves the wind; after a jump it is played from the start of the
            // shot, as an export has it.
            let Cx { gpu, lib, session, ctx, jobs, .. } = cx;
            let dt = match self.drawn {
                Some(was) if (0.0..0.25).contains(&(self.at - was)) => self.at - was,
                Some(was) if was == self.at => 0.0,
                _ => {
                    stage.film_replay(gpu, lib, &session.project, &session.project.film, self.at);
                    0.0
                }
            };
            self.drawn = Some(self.at);
            let mut layers = stage.film_at(gpu, lib, &session.project, &session.project.film, self.at, dt, self.loose);
            // A film that begins in black would look like one that does not work.
            if !self.playing && self.at == 0.0
                && let Some(l) = layers.last_mut()
            {
                l.show.finish.dip = None;
            }
            // A film that stands still is shown with every pixel.
            let drawn = stage.drawn_size(pixels, if self.playing { cx.prefs.detail } else { Detail::Full }, cx.dt, self.playing);
            stage.film_draw(gpu, lib, &session.project, &layers, drawn, ctx, jobs);
        }
        let p = ui.painter_at(area);
        p.image(stage.render.texture_id, frame, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        titles::paint(ui, frame, &cx.session.project.film, self.at);
        if self.thirds {
            let line = Stroke::new(1.0, Color32::from_white_alpha(70));
            for k in [1.0 / 3.0, 2.0 / 3.0] {
                p.vline(egui::lerp(frame.x_range(), k), frame.y_range(), line);
                p.hline(frame.x_range(), egui::lerp(frame.y_range(), k), line);
            }
        }
        if self.export.is_running() {
            return;
        }
        if !self.playing {
            self.kids_and_paths(ui, cx, stage, frame, &r);
        }
        self.drop_on_picture(ui, cx, &r);
        self.strip(ui, cx, area);
        self.loose_bar(ui, cx, area);
        self.unfilmed_bar(ui, cx, area);
        loading(ui, cx, stage, frame);
    }

    /// Puts a level that has just loaded where its scene expects it.
    fn settle(&mut self, cx: &mut Cx, stage: &mut Stage) {
        if stage.set().is_ready() {
            cx.session.record();
            if stage.settle_level(&mut cx.session.project) {
                self.carry_waiting(&mut cx.session.project);
                cx.session.absorb();
                cx.ctx.request_repaint();
            }
        }
        if stage.set().loading().is_some() {
            cx.ctx.request_repaint();
        }
        // Not during a drag, which is one step of the history.
        if !self.export.is_running()
            && !cx.ctx.input(|i| i.pointer.any_down())
            && let Some(scene) = stage.film_next(&cx.session.project, self.at)
        {
            cx.session.record();
            stage.film_ahead(cx.gpu, cx.lib, &mut cx.session.project, scene, cx.ctx, cx.jobs);
            self.carry_waiting(&mut cx.session.project);
            cx.session.absorb();
        }
    }

    /// Dragging the picture moves the camera of the shot.
    fn steer(&mut self, ui: &egui::Ui, cx: &mut Cx, stage: &mut Stage, r: &egui::Response) {
        let Some((_, pose)) = self.pose_now(cx) else { return };
        let mut camera = staged::camera_at(&pose);
        std::mem::swap(&mut stage.camera, &mut camera);
        let moved = stage.steer(ui, r);
        std::mem::swap(&mut stage.camera, &mut camera);
        if moved {
            let new = staged::pose_of(&camera);
            self.aim_shot(cx, film::Pose { f_stop: pose.f_stop, focus: pose.focus, roll_deg: pose.roll_deg, focal_mm: pose.focal_mm, ..new });
            ui.ctx().request_repaint();
        }
        self.view.steering = moved || r.dragged();
    }

    /// Kids can be picked, and the selected one's path is drawn and changed on the ground.
    fn kids_and_paths(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, frame: Rect, r: &egui::Response) {
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        let Some((scene_id, pose)) = self.pose_now(cx) else { return };
        let lens = Lens::new(&staged::camera_at(&pose), frame, ui, r.contains_pointer(), self.view.held.is_some());
        let painter = ui.painter().with_clip_rect(frame);
        let project = &mut cx.session.project;
        let Some(scene) = project.scenes.iter_mut().find(|s| s.id == scene_id) else { return };
        let film = &mut project.film;
        let shot = &mut film.shots[i];

        if r.clicked() && !self.walking
            && let Some(p) = r.interact_pointer_pos()
        {
            let (from, dir) = lens.ray(p);
            let hit = scene
                .kids
                .iter()
                .filter(|k| k.visible && !shot.hides(k.id))
                .filter_map(|k| {
                    let at = staged::place_of(shot.role(k.id), k, t);
                    let (o, s) = (Vec3::from(at.offset), at.scale.max(0.2));
                    Some((ray_box(from, dir, o + Vec3::new(-2.4, 0.0, -2.4) * s, o + Vec3::new(2.4, 15.0, 2.4) * s)?, k.id))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, id)) = hit {
                scene.active = id;
                self.sel = Sel::Kid(id);
                self.reveal = true;
            } else {
                self.sel = Sel::Shot;
            }
        }
        let Some(kid) = scene.active_kid() else { return };
        let shown = self.walking || matches!(self.sel, Sel::Kid(_) | Sel::Mark { .. } | Sel::Act { .. });
        if !shown {
            return;
        }
        let accent = palette().accent;
        let here = staged::place_of(shot.role(kid.id), kid, t);
        if scene.kids.len() > 1 {
            let ring = crate::stage::gizmo::ring(&lens, Vec3::from(here.offset) + Vec3::Y * 0.1, Vec3::Y, 4.2 * here.scale);
            crate::stage::gizmo::draw_ring(&painter, &ring, accent.gamma_multiply(0.8));
        }
        // The way, as it is walked.
        let mut over = None;
        if let Some(role) = shot.role(kid.id)
            && let (Some(a), Some(b)) = (role.path.first(), role.path.last())
        {
            let lift = Vec3::Y * 0.12;
            let pts: Vec<_> = (0..=64).filter_map(|n| role.place(a.t + (b.t - a.t) * n as f32 / 64.0)).map(|p| lens.screen(Vec3::from(p.pos) + lift)).collect();
            for w in pts.windows(2) {
                if let [Some(x), Some(y)] = w {
                    painter.line_segment([*x, *y], Stroke::new(3.0, Color32::from_black_alpha(90)));
                    painter.line_segment([*x, *y], Stroke::new(1.5, accent));
                }
            }
            for (n, m) in role.path.iter().enumerate() {
                let Some(c) = lens.screen(Vec3::from(m.pos) + lift) else { continue };
                let near = lens.near(c, 11.0);
                if near {
                    over = Some(n);
                }
                let on = self.sel == Sel::Mark { shot: shot.id, kid: kid.id, i: n };
                painter.circle(c, if near || on { 9.0 } else { 7.5 }, if on { accent } else { palette().header }, Stroke::new(1.5, accent));
                painter.text(c, Align2::CENTER_CENTER, n + 1, Type::Caption.font(), if on { palette().on_accent() } else { palette().text });
            }
        }
        if over.is_some() || self.view.held.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        let (kid_id, kid_at, shot_id) = (kid.id, kid.at, shot.id);
        if lens.pressed
            && let Some(n) = over
        {
            self.view.held = Some((shot_id, kid_id, n));
            self.sel = Sel::Mark { shot: shot_id, kid: kid_id, i: n };
        }
        if let Some((s, k, n)) = self.view.held {
            if !lens.down {
                self.view.held = None;
            } else if let (Some(p), Some(m)) = (lens.pointer, film.shot_mut(s).and_then(|s| s.role_mut(k).path.get_mut(n)))
                && lens.delta != egui::Vec2::ZERO
            {
                m.pos = stage.ground_at(&lens, p, m.pos[1]);
            }
            return;
        }
        if self.walking {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if r.clicked()
                && over.is_none()
                && let Some(p) = r.interact_pointer_pos()
            {
                let shot = &mut film.shots[i];
                let role = shot.role_mut(kid_id);
                let to = stage.ground_at(&lens, p, role.path.last().map_or(kid_at.offset[1], |m| m.pos[1]));
                if role.path.is_empty() {
                    role.path.push(Mark { t, pos: kid_at.offset, yaw_deg: None });
                }
                let last = role.path[role.path.len() - 1];
                let far = (Vec3::from(to) - Vec3::from(last.pos)).length();
                let pace = if ui.input(|i| i.modifiers.shift) { super::RUN_PACE } else { role.pace.unwrap_or(self.pace) };
                let mark = Mark { t: last.t + (far / pace).max(0.2), pos: to, yaw_deg: None };
                role.path.push(mark);
                self.sel = Sel::Mark { shot: shot_id, kid: kid_id, i: role.path.len() - 1 };
                // The shot waits for the kid to arrive.
                shot.secs = shot.secs.max(mark.t + 0.5);
            }
        }
    }

    /// Emotes go to the selected kid, sounds to the timeline.
    fn drop_on_picture(&mut self, ui: &egui::Ui, cx: &mut Cx, r: &egui::Response) {
        if let Some(d) = r.dnd_hover_payload::<Dragged>() {
            let takes = matches!(&*d, Dragged::Emote { .. } | Dragged::Sound(_));
            ui.ctx().set_cursor_icon(if takes { CursorIcon::Grabbing } else { CursorIcon::NoDrop });
        }
        let Some(d) = r.dnd_release_payload::<Dragged>() else { return };
        let Some((i, t)) = self.now(&cx.session.project.film) else { return };
        match &*d {
            Dragged::Emote { label, clips, effects } => {
                if let Some(kid) = cx.session.project.kid().map(|k| k.id) {
                    self.add_act(cx, i, kid, t, label, clips.clone(), *effects);
                }
            }
            Dragged::Sound(s) => cx.act(crate::core::Action::SoundToFilm(s.clone())),
            _ => {}
        }
    }

    /// Tools at the top left of the picture.
    fn strip(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        egui::Area::new(egui::Id::unique("film-tools"))
            .order(egui::Order::Middle)
            .fixed_pos(area.left_top() + vec2(space::S, space::S))
            .constrain_to(area)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let name = cx.session.project.kid().map_or("the kid", |k| k.name.as_str()).to_owned();
                        if icon_toggle(ui, self.walking, Icon::Walk, &format!("Walk a path: click the ground where {name} should go")).clicked() {
                            self.walking = !self.walking;
                            self.pause(cx);
                        }
                        if self.walking
                            && let Some((i, _)) = self.now(&cx.session.project.film)
                            && let Some(kid) = cx.session.project.kid().map(|k| k.id)
                        {
                            let shot = &mut cx.session.project.film.shots[i];
                            let pace = super::edit::pace_of(shot.role(kid), self.pace);
                            let mut at = super::PACES.iter().position(|p| (p.1 - pace).abs() < 0.05).unwrap_or(usize::MAX);
                            let ways: Vec<(usize, &str)> = super::PACES.iter().enumerate().map(|(i, p)| (i, p.0)).collect();
                            if segmented(ui, &mut at, &ways) {
                                self.pace = super::PACES[at].1;
                                super::edit::walk_at(shot, kid, self.pace);
                            }
                        }
                        if icon_toggle(ui, self.thirds, Icon::Grid, "Guide lines at thirds").clicked() {
                            self.thirds = !self.thirds;
                        }
                    });
                });
            });
    }

    /// A camera moved between keys: keep it or let it go.
    fn loose_bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let Some((id, pose)) = self.loose else { return };
        if self.playing || ui.input(|i| i.pointer.button_down(PointerButton::Primary)) && self.view.steering {
            return;
        }
        let still = cx.session.project.film.shot(id).is_some_and(|s| s.camera.keys.len() == 1);
        egui::Area::new(egui::Id::unique("loose-camera"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(area.center_bottom() - vec2(0.0, space::L))
            .constrain_to(area)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(Type::Body.weak("The camera moved"));
                        if icon_text_button(ui, Icon::Key, "Add a key here").on_hover_text(format!("The camera travels to this view  {}", cx.prefs.keys.key_frame)).clicked() {
                            self.key(cx);
                        }
                        if still && ui.button("Use for the whole shot").clicked() {
                            if let Some(s) = cx.session.project.film.shot_mut(id) {
                                s.camera.keys[0].pose = pose;
                            }
                            self.loose = None;
                        }
                        if ui.button("Put it back").clicked() {
                            self.loose = None;
                        }
                    });
                });
            });
    }
}

impl Film {
    /// A scene with no shot yet, as one made by choosing a map in World: a shot there is one click.
    fn unfilmed_bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let Some(id) = self.unfilmed else { return };
        let project = &cx.session.project;
        let Some(scene) = project.scene_by_id(id) else { return };
        if self.playing {
            return;
        }
        let place = super::places::place_name(cx.lib, &super::places::place_of(scene));
        let name = if scene.name == place { place } else { format!("{} in {place}", scene.name) };
        egui::Area::new(egui::Id::unique("unfilmed-scene"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(area.center_top() + vec2(0.0, space::L))
            .constrain_to(area)
            .show(ui.ctx(), |ui| {
                floating_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(Type::Body.weak(format!("{name} has no shot yet")));
                        let add = icon_text_button(ui, Icon::Plus, "Add a shot there");
                        if add.on_hover_text("A new shot after this one, filmed in that scene. The shots before keep their map").clicked() {
                            self.pause(cx);
                            self.add_shot_in(cx, id);
                        }
                        if ui.button("Not now").clicked() {
                            self.unfilmed = None;
                        }
                    });
                });
            });
    }
}

/// A level of the film on its way, or one that did not come.
fn loading(ui: &mut egui::Ui, cx: &Cx, stage: &mut Stage, rect: Rect) {
    if let Some((at, doing)) = stage.set().loading() {
        centered_card(ui, rect, "film-level", |ui| {
            ui.set_width(260.0);
            ui.label(Type::Strong.text("Loading the level of this shot"));
            ui.add_space(space::S);
            progress_bar(ui, 260.0, (at > 0.0).then_some(at));
            ui.add_space(space::XS);
            hint(ui, if doing.is_empty() { "Starting".to_owned() } else { doing });
        });
    } else if let Some(why) = stage.set().failed().map(str::to_owned) {
        centered_card(ui, rect, "film-level-failed", |ui| {
            ui.set_width(280.0);
            ui.label(Type::Strong.text("The level of this shot is not loaded"));
            ui.label(Type::Body.weak(why));
            ui.add_space(space::S);
            if ui.button("Try again").clicked() {
                stage.retry_level();
                cx.ctx.request_repaint();
            }
        });
    }
}

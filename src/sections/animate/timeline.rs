//! Poses over time: a ruler, the poses, what lies underneath, and how the picked joint turns.

use super::{Animate, base};
use crate::core::Cx;
use crate::sections::studio::pose::label;
use data::kid::motion::{Ease, MAX_FRAMES, Motion, RATE, degrees_of};
use egui::{Align2, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{empty_state, paint_text};

const NAMES: f32 = 124.0;
const RULER: f32 = 22.0;
const POSES: f32 = 34.0;
const BELOW: f32 = 22.0;
/// Points per frame, most.
const CLOSEST: f32 = 40.0;

enum Grab {
    Keys(Vec<u32>),
    End,
}

/// A drag, worked out from where it began, so nothing drifts and poses pass over each other.
struct Held {
    what: Grab,
    from: Pos2,
    motion: Motion,
}

pub struct Timeline {
    /// Points per frame, and the frame at the left edge.
    px: f32,
    left: f32,
    /// Shows the whole animation, whatever its length.
    fitted: bool,
    held: Option<Held>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { px: 8.0, left: 0.0, fitted: true, held: None }
    }
}

impl Timeline {
    /// Points per frame.
    #[cfg(test)]
    pub fn px(&self) -> f32 {
        self.px
    }

    pub fn fit(&mut self) {
        self.fitted = true;
    }

    fn look(&mut self, ui: &egui::Ui, area: Rect, frames: f32) {
        let whole = ((area.width() - 28.0) / frames.max(1.0)).min(CLOSEST);
        if self.fitted && self.held.is_none() {
            (self.left, self.px) = (0.0, whole);
        }
        if !ui.rect_contains_pointer(area) {
            return;
        }
        let (zoom, scroll, pointer) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta().x + if i.pointer.middle_down() { i.pointer.delta().x } else { 0.0 }, i.pointer.hover_pos()));
        if zoom != 1.0
            && let Some(p) = pointer
        {
            let f = self.left + (p.x - area.left()) / self.px;
            self.px = (self.px * zoom).clamp(whole.min(CLOSEST), CLOSEST);
            self.fitted = self.px <= whole * 1.001;
            self.left = f - (p.x - area.left()) / self.px;
        }
        self.left -= scroll / self.px;
        self.left = self.left.clamp(0.0, (frames - (area.width() - 28.0) / self.px).max(0.0));
    }

    fn x(&self, area: Rect, frame: f32) -> f32 {
        area.left() + 10.0 + (frame - self.left) * self.px
    }

    fn frame(&self, area: Rect, x: f32) -> f32 {
        self.left + (x - area.left() - 10.0) / self.px
    }
}

impl Animate {
    pub(super) fn timeline(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        if self.motion(cx).is_none() {
            if empty_state(ui, Icon::Animate, "Your own animations", "Set a few poses over time and the kid moves from one to the next.", Some("New animation")) {
                self.make(cx);
            }
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            self.transport(ui, cx);
            ui.add_space(space::XS);
            self.lanes(ui, cx);
        });
    }

    fn transport(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let keys = cx.prefs.keys.clone();
        ui::form::bar(ui, "animate-bar", |ui| {
            let playing = self.running.is_some();
            if icon_button(ui, Icon::ToStart, "To the start  Home").clicked() {
                self.seek(0, cx);
            }
            if icon_button(ui, Icon::StepBack, "To the pose before  Up").clicked() {
                self.step(cx, false);
            }
            if icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, &format!("{}  {}", if playing { "Pause" } else { "Play" }, keys.play)).clicked() {
                self.toggle(cx);
            }
            if icon_button(ui, Icon::StepForward, "To the pose after  Down").clicked() {
                self.step(cx, true);
            }
            if let Some(m) = cx.session.project.animation_mut(self.open)
                && icon_toggle(ui, m.looping, Icon::Loop, "Repeat").clicked()
            {
                m.looping = !m.looping;
            }
            ui.separator();
            if icon_text_button(ui, Icon::Key, "Add pose").on_hover_text(format!("Keeps what the kid does at the playhead  {}", keys.key_frame)).clicked() {
                self.key(cx);
            }
            if icon_button(ui, Icon::Copy, "Copy the pose at the playhead  Ctrl+C").clicked() {
                self.copy(cx);
            }
            ui.add_enabled_ui(self.copied.is_some(), |ui| {
                ui.menu_button("Paste", |ui| {
                    if ui.button("As it is").on_hover_text("Ctrl+V").clicked() {
                        self.paste(cx, false);
                        ui.close();
                    }
                    if ui.button("Mirrored").on_hover_text("The same pose with left and right changed over").clicked() {
                        self.paste(cx, true);
                        ui.close();
                    }
                })
                .response
                .on_hover_text("Puts the copied pose at the playhead");
            });
            let Some(m) = self.motion(cx) else { return };
            let chosen = self.chosen(m);
            ui.add_enabled_ui(!chosen.is_empty(), |ui| {
                if icon_button(ui, Icon::Trash, "Remove the selected poses  Delete").clicked() {
                    self.delete(cx);
                }
                ui.separator();
                self.easing(ui, cx, &chosen);
            });
        });
    }

    /// How the selected poses go on to the next.
    fn easing(&mut self, ui: &mut egui::Ui, cx: &mut Cx, chosen: &[u32]) {
        let Some(m) = cx.session.project.animation_mut(self.open) else { return };
        let mut kinds: Vec<Ease> = m.keys.iter().filter(|k| chosen.contains(&k.frame)).map(|k| k.ease).collect();
        kinds.dedup();
        let shown = match kinds[..] {
            [one] => one.label(),
            [] => "Flowing",
            _ => "Several",
        };
        let mut to = None;
        egui::ComboBox::from_id_salt("ease")
            .width(112.0)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for e in Ease::ALL {
                    if ui.selectable_label(kinds == [e], e.label()).on_hover_text(e.about()).clicked() {
                        to = Some(e);
                    }
                }
            })
            .response
            .on_hover_text("How the kid moves from this pose to the next");
        if let Some(e) = to {
            m.keys.iter_mut().filter(|k| chosen.contains(&k.frame)).for_each(|k| k.ease = e);
        }
    }

    fn lanes(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let (all, _) = ui.allocate_exact_size(ui.available_size().max(vec2(NAMES + 80.0, RULER + POSES + BELOW)), Sense::hover());
        let area = all.with_min_x(all.left() + NAMES);
        let Some(m) = self.motion(cx).cloned() else { return };
        self.line.look(ui, area, m.frames as f32);

        let ruler = Rect::from_min_size(area.min, vec2(area.width(), RULER));
        let poses = Rect::from_min_size(ruler.left_bottom(), vec2(area.width(), POSES));
        let below = Rect::from_min_size(poses.left_bottom() + vec2(0.0, 2.0), vec2(area.width(), BELOW));
        let curves = Rect::from_min_max(below.left_bottom() + vec2(0.0, 2.0), area.right_bottom());

        // Pressing the ruler or empty space moves the playhead.
        let scrub = ui.interact(area, ui.scope_id().with("scrub"), Sense::click_and_drag());
        scrub.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Playhead"));
        if scrub.double_clicked() {
            self.key(cx);
        } else if let Some(q) = scrub.interact_pointer_pos().filter(|_| scrub.is_pointer_button_down_on() || scrub.clicked()) {
            let f = self.line.frame(area, q.x).round().max(0.0) as u32;
            if scrub.clicked() || scrub.drag_started() {
                self.sel.clear();
            }
            self.seek(f, cx);
        }

        let paint = ui.painter_at(area);
        let names = ui.painter_at(all);
        let name = |r: Rect, text: &str| paint_text(&names, pos2(all.left() + space::S, r.center().y), text, Type::Body.font(), p.text_weak, NAMES - 2.0 * space::S);
        for r in [poses, below] {
            paint.rect_filled(r, 3.0, p.inset);
        }
        self.ruler(&paint, ruler, curves.bottom(), &m);
        let time = Rect::from_min_max(pos2(all.left(), ruler.top()), ruler.left_bottom());
        name(time, &format!("{:.2} of {:.2} s", self.at as f32 / RATE, m.secs()));
        ui.interact(time, ui.scope_id().with("time"), Sense::hover()).on_hover_text(format!("Frame {} of {}", self.at, m.frames));
        name(poses, "Poses");
        name(below, "Start from");

        // What lies underneath, with a line at each new round of it.
        let end = self.line.x(area, m.frames as f32);
        let start = self.line.x(area, 0.0);
        let bar = Rect::from_min_max(pos2(start, below.top() + 2.0), pos2(end, below.bottom() - 2.0));
        paint.rect_filled(bar, 3.0, p.widget);
        if let Some(secs) = base::round(&m.base, cx) {
            let every = secs * RATE * self.line.px;
            let mut x = start + (secs - m.base.from / m.base.speed).rem_euclid(secs) * RATE * self.line.px;
            while every > 6.0 && x < end - 1.0 {
                paint.vline(x, bar.y_range(), Stroke::new(1.0, p.text_weak));
                x += every;
            }
        }
        paint_text(&paint.with_clip_rect(bar.intersect(area)), pos2(bar.left().max(area.left()) + space::S, bar.center().y), &base::name(&m.base), Type::Caption.font(), p.text_weak, bar.width() - 2.0 * space::S);

        if curves.height() > 36.0 {
            self.curves(&paint, area, curves, &m);
            name(Rect::from_min_size(curves.min, vec2(10.0, 22.0)), label(&self.joint));
            for (i, text) in ["Nod", "Turn", "Tilt"].into_iter().enumerate() {
                let y = curves.top() + 30.0 + i as f32 * 15.0;
                if y + 6.0 < curves.bottom() {
                    names.circle_filled(pos2(all.left() + space::S + 4.0, y), 3.0, crate::stage::gizmo::AXES[i].1);
                    names.text(pos2(all.left() + space::S + 14.0, y), Align2::LEFT_CENTER, text, Type::Caption.font(), p.text_weak);
                }
            }
        }

        self.end(ui, cx, area, poses, &m);
        self.diamonds(ui, cx, area, poses, &m);
        self.drag(ui, cx);

        let x = self.line.x(area, self.running.unwrap_or(self.at as f32));
        paint.vline(x, area.y_range(), Stroke::new(1.5, p.accent));
        paint.add(Shape::convex_polygon(vec![pos2(x - 5.0, ruler.top() + 2.0), pos2(x + 5.0, ruler.top() + 2.0), pos2(x, ruler.top() + 10.0)], p.accent, Stroke::NONE));
    }

    fn ruler(&self, paint: &egui::Painter, r: Rect, bottom: f32, m: &Motion) {
        let p = palette();
        let per_sec = self.line.px * RATE;
        let step = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0].into_iter().find(|s| s * per_sec >= 46.0).unwrap_or(60.0);
        for i in 0..=(m.secs() / step + 1e-3) as usize {
            let t = i as f32 * step;
            let x = self.line.x(r, t * RATE);
            if x < r.left() - 40.0 || x > r.right() {
                continue;
            }
            paint.vline(x, r.bottom() - 5.0..=bottom, Stroke::new(1.0, p.hairline));
            let text = if step < 1.0 { format!("{t:.1}") } else { format!("{t:.0} s") };
            paint.text(pos2(x + 3.0, r.top() + 10.0), Align2::LEFT_CENTER, text, Type::Caption.font(), p.text_weak);
        }
    }

    /// The end of the animation, which can be dragged.
    fn end(&mut self, ui: &mut egui::Ui, cx: &Cx, area: Rect, lane: Rect, m: &Motion) {
        let p = palette();
        let x = self.line.x(area, m.frames as f32);
        ui.painter_at(area).rect_filled(area.with_min_x(x), 0.0, p.window.gamma_multiply(0.6));
        let r = ui.interact(Rect::from_min_max(pos2(x + 7.0, area.top()), pos2(x + 15.0, lane.bottom())), ui.scope_id().with("end"), Sense::drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "End of the animation"));
        let on = r.hovered() || r.dragged();
        ui.painter_at(area).vline(x + 10.0, lane.y_range(), Stroke::new(if on { 3.0 } else { 2.0 }, if on { p.text } else { p.text_weak }));
        if r.drag_started()
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
        {
            self.stop(cx);
            self.line.held = Some(Held { what: Grab::End, from, motion: m.clone() });
        }
        r.on_hover_cursor(CursorIcon::ResizeHorizontal).on_hover_text("Drag to change the length, with Shift to stretch the poses along");
    }

    fn diamonds(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect, lane: Rect, m: &Motion) {
        let p = palette();
        let paint = ui.painter_at(area);
        let at = |f: u32| pos2(self.line.x(area, f as f32), lane.center().y);
        for w in m.keys.windows(2) {
            let weight = if w[0].ease == Ease::Hold { 0.35 } else { 1.0 };
            paint.line_segment([at(w[0].frame), at(w[1].frame)], Stroke::new(2.0, p.widget_active.gamma_multiply(weight)));
        }
        let places: Vec<(u32, Pos2)> = m.keys.iter().map(|k| (k.frame, at(k.frame))).collect();
        for (i, (frame, c)) in places.into_iter().enumerate() {
            let hit = Rect::from_center_size(c, vec2(15.0f32.min((self.line.px * 1.0).max(7.0)), lane.height()));
            if !hit.intersects(area) {
                continue;
            }
            let r = ui.interact(hit.intersect(area), ui.scope_id().with(("pose", frame)), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Pose {}", i + 1)));
            let on = self.sel.contains(&frame);
            let fill = if on { p.accent } else if r.hovered() || frame == self.at { p.text } else { p.text_weak };
            paint_icon(&paint, Rect::from_center_size(c, vec2(20.0, 20.0)), Icon::KeyFilled, fill);
            let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
            if r.drag_started()
                && let Some(from) = ui.input(|i| i.pointer.press_origin())
            {
                if !on {
                    self.sel = vec![frame];
                }
                self.stop(cx);
                self.line.held = Some(Held { what: Grab::Keys(self.sel.clone()), from, motion: m.clone() });
            } else if r.clicked() {
                match (more, on) {
                    (true, true) => self.sel.retain(|f| *f != frame),
                    (true, false) => self.sel.push(frame),
                    _ => self.sel = vec![frame],
                }
                self.seek(frame, cx);
            }
            if r.secondary_clicked() && !on {
                self.sel = vec![frame];
                self.seek(frame, cx);
            }
            r.context_menu(|ui| {
                if ui.button("Copy").clicked() {
                    self.copy(cx);
                    ui.close();
                }
                if ui.button("Mirror").on_hover_text("Changes left and right over").clicked() {
                    let chosen = self.sel.clone();
                    if let Some(m) = cx.session.project.animation_mut(self.open) {
                        m.keys.iter_mut().filter(|k| chosen.contains(&k.frame)).for_each(|k| k.pose = k.pose.mirrored());
                    }
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    self.delete(cx);
                    ui.close();
                }
            });
            let k = &m.keys[i];
            r.on_hover_text(format!("{:.2} s. {}: {}", frame as f32 / RATE, k.ease.label(), k.ease.about().to_lowercase()));
        }
    }

    fn drag(&mut self, ui: &egui::Ui, cx: &mut Cx) {
        let Some(h) = &self.line.held else { return };
        let (down, at, shift) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), i.modifiers.shift));
        let Some(m) = cx.session.project.animation_mut(self.open).filter(|_| down) else {
            self.line.held = None;
            return;
        };
        let Some(at) = at else { return };
        let by = ((at.x - h.from.x) / self.line.px).round() as i32;
        let mut new = h.motion.clone();
        match &h.what {
            Grab::Keys(frames) => {
                self.sel = new.move_keys(frames, by);
                if let [one] = self.sel[..] {
                    self.at = one;
                }
            }
            Grab::End => {
                new.set_frames(new.frames.saturating_add_signed(by).clamp(1, MAX_FRAMES), shift);
                self.at = self.at.min(new.frames);
                self.sel.clear();
            }
        }
        if *m != new {
            *m = new;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    }

    /// How far the picked joint is turned, over time.
    fn curves(&self, paint: &egui::Painter, area: Rect, r: Rect, m: &Motion) {
        let p = palette();
        paint.rect_filled(r, 3.0, p.inset);
        let paint = paint.with_clip_rect(r.intersect(area));
        let wide = (self.line.x(area, m.frames as f32) - self.line.x(area, 0.0)).max(1.0);
        let n = ((wide / 3.0) as usize).clamp(2, 1200);
        let mut lines: [Vec<[f32; 2]>; 3] = Default::default();
        let mut most = 20.0f32;
        for i in 0..=n {
            let f = i as f32 / n as f32 * m.frames as f32;
            let x = self.line.x(area, f);
            if x < r.left() - 8.0 || x > r.right() + 8.0 {
                continue;
            }
            let e = m.bend(f).turns.iter().find(|(b, _)| *b == self.joint).map_or([0.0; 3], |(_, q)| degrees_of(*q));
            for (line, v) in lines.iter_mut().zip(e) {
                line.push([x, v]);
                most = most.max(v.abs());
            }
        }
        let y = |v: f32| r.center().y - v / most * (r.height() * 0.5 - 6.0);
        paint.hline(r.x_range(), r.center().y, Stroke::new(1.0, p.hairline));
        for (line, (_, color)) in lines.into_iter().zip(crate::stage::gizmo::AXES) {
            // Angles that come round from 180 to -180 are not joined across the panel.
            for part in line.chunk_by(|a, b| (a[1] - b[1]).abs() < 180.0) {
                paint.add(Shape::line(part.iter().map(|[x, v]| pos2(*x, y(*v))).collect(), Stroke::new(1.5, color)));
            }
        }
        paint.text(r.left_top() + vec2(4.0, 3.0), Align2::LEFT_TOP, format!("{most:.0}°"), Type::Caption.font(), p.text_weak);
    }
}

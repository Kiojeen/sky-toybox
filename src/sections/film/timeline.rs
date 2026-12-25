//! The timeline: lanes of shots, camera keys, emotes, titles and sounds under one ruler.
//!
//! Drawing only reports what the pointer did. A drag starts from a copy of the film and works
//! everything out from the distance moved, so nothing drifts and clips pass over each other.

use super::lanes::{Ask, Axis, End, Grab, Lane, Sheet};
use super::{Film, Sel};
use crate::core::{Action, Cx};
use crate::stage::Stage;
use crate::stage::{film as staged, place::Dragged};
use egui::{CursorIcon, Pos2, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use film::edit::MIN_CLIP;
use film::model::MIN_SHOT;
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle};
use ui::palette;
use ui::theme::{Type, space};

/// Width of the lane names.
pub(super) const NAMES: f32 = 124.0;
const RULER: f32 = 22.0;
/// How near an edge pulls, in points.
const PULL: f32 = 7.0;
/// Points per second, least and most.
const ZOOM: (f32, f32) = (2.0, 900.0);

struct Held {
    what: Grab,
    /// Where the pointer went down, and the film and view as they were.
    from: Pos2,
    film: film::Film,
    left: f32,
}

pub struct Timeline {
    /// Sound files whose length is not known until they are decoded.
    pub(super) unmeasured: Vec<u64>,
    /// Points per second.
    px: f32,
    /// The film time at the left edge.
    left: f32,
    /// Shows the whole film, whatever its length.
    fitted: bool,
    snap: bool,
    held: Option<Held>,
    /// Time an edge was pulled to, to draw a line there.
    caught: Option<f32>,
    /// Where a dragged shot would land: the index it would have.
    landing: Option<usize>,
    /// The lanes' part of the panel, right of their names.
    area: Rect,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { unmeasured: Vec::new(), px: 60.0, left: 0.0, fitted: true, snap: true, held: None, caught: None, landing: None, area: Rect::ZERO }
    }
}

impl Timeline {
    pub(super) fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    /// Where time `t` is on the screen.
    #[cfg(test)]
    pub(super) fn place(&self, t: f32) -> f32 {
        self.axis(self.area).x(t)
    }

    fn axis(&self, area: Rect) -> Axis {
        Axis { x: area.x_range(), left: self.left, px: self.px }
    }

    /// Fits, scrolls and zooms the view of the film.
    fn look(&mut self, ui: &egui::Ui, area: Rect, secs: f32, at: f32, playing: bool) {
        if self.held.is_none() && self.fitted {
            (self.left, self.px) = (0.0, ((area.width() - 28.0) / secs.max(4.0)).clamp(ZOOM.0, ZOOM.1));
        }
        if ui.rect_contains_pointer(area) {
            let (zoom, scroll, middle, pointer) = ui.input(|i| {
                let drag = if i.pointer.middle_down() { i.pointer.delta().x } else { 0.0 };
                (i.zoom_delta(), i.smooth_scroll_delta().x, drag, i.pointer.hover_pos())
            });
            if zoom != 1.0
                && let Some(p) = pointer
            {
                self.zoom(zoom, area, p.x);
            }
            if scroll + middle != 0.0 {
                self.fitted = false;
                self.left -= (scroll + middle) / self.px;
            }
        }
        if playing && !self.fitted {
            let wide = area.width() / self.px;
            if at > self.left + wide * 0.96 || at < self.left {
                self.left = at - wide * 0.04;
            }
        }
        if self.held.is_none() {
            self.left = self.left.clamp(0.0, (secs - area.width() / self.px * 0.5).max(0.0));
        }
    }

    /// Zooms by `by`, keeping the time at `x` in place.
    fn zoom(&mut self, by: f32, area: Rect, x: f32) {
        let t = self.axis(area).t(x);
        self.fitted = false;
        self.px = (self.px * by).clamp(ZOOM.0, ZOOM.1);
        self.left = (t - (x - area.left()) / self.px).max(0.0);
    }

    /// `t` pulled to the nearest of `edges`.
    fn pulled(&mut self, t: f32, edges: &[f32], free: bool) -> f32 {
        if !self.snap || free {
            return t;
        }
        match edges.iter().copied().min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs())) {
            Some(e) if (e - t).abs() * self.px < PULL => {
                self.caught = Some(e);
                e
            }
            _ => t,
        }
    }

    /// A start moved so that the thing's start or its end meets an edge.
    fn pulled_whole(&mut self, t: f32, secs: f32, edges: &[f32], free: bool) -> f32 {
        let (a, b) = (self.pulled(t, edges, free), self.pulled(t + secs, edges, free) - secs);
        if a != t && (b == t || (a - t).abs() <= (b - t).abs()) { a } else { b }
    }

    /// The film with the held thing where the pointer has taken it.
    fn dragged(&mut self, p: Pos2, at: f32, lanes: &[(Lane, Rect)], free: bool) -> Option<film::Film> {
        let h = self.held.as_ref()?;
        let (what, left) = (h.what, h.left);
        let by = (p.x - h.from.x) / self.px;
        let mut f = h.film.clone();
        let starts = f.starts();
        // Shots only meet sounds, titles and the playhead: their own edges move along.
        let loose_edges = |f: &film::Film| {
            let mut e = film::Film { shots: Vec::new(), ..f.clone() }.edges(0);
            e.push(at);
            e
        };
        match what {
            Grab::Shot(i, End::Body) => {
                let t = self.axis(self.area).t(p.x);
                let others = (0..f.shots.len()).filter(|n| *n != i);
                self.landing = Some(others.filter(|n| starts[*n] + f.shots[*n].secs * 0.5 < t).count());
            }
            Grab::Shot(i, End::Back) => {
                let edges = loose_edges(&f);
                let end = self.pulled(starts[i] + f.shots[i].secs + by, &edges, free);
                f.shots[i].secs = (end - starts[i]).max(MIN_SHOT);
            }
            Grab::Shot(i, End::Front) => {
                let was = f.shots[i].secs;
                // The end stays still on screen and everything before it follows the pointer.
                f.shots[i].pull_front(-by);
                self.left = left + f.shots[i].secs - was;
            }
            Grab::Key(i, k) => {
                let keys = &f.shots[i].camera.keys;
                let least = if k > 0 { keys[k - 1].t + 0.04 } else { 0.0 };
                let most = keys.get(k + 1).map_or(f.shots[i].secs, |n| n.t - 0.04).max(least);
                let edges = [starts[i], starts[i] + f.shots[i].secs, at];
                let t = self.pulled(starts[i] + f.shots[i].camera.keys[k].t + by, &edges, free) - starts[i];
                f.shots[i].camera.keys[k].t = t.clamp(least, most);
            }
            Grab::Mark { shot, kid, i } => {
                let secs = f.shots[shot].secs;
                let path = &mut f.shots[shot].role_mut(kid).path;
                let least = if i > 0 { path[i - 1].t + 0.05 } else { 0.0 };
                let most = path.get(i + 1).map_or(secs, |n| n.t - 0.05).max(least);
                let t = self.pulled(starts[shot] + path[i].t + by, &[starts[shot], starts[shot] + secs, at], free) - starts[shot];
                path[i].t = t.clamp(least, most);
            }
            Grab::Act { shot, kid, id, end } => {
                let (from, secs) = (starts[shot], f.shots[shot].secs);
                let mut edges = f.edges(0);
                edges.push(at);
                edges.extend(f.shots[shot].role_mut(kid).acts.iter().filter(|a| a.id != id).flat_map(|a| [from + a.start, from + a.start + a.secs]));
                let a = f.shots[shot].role_mut(kid).acts.iter_mut().find(|a| a.id == id)?;
                match end {
                    End::Body => a.start = (self.pulled_whole(from + a.start + by, a.secs, &edges, free) - from).clamp(0.0, (secs - MIN_CLIP).max(0.0)),
                    End::Front => a.pull_front(self.pulled(from + a.start + by, &edges, free) - from - a.start),
                    End::Back => a.secs = (self.pulled(from + a.start + a.secs + by, &edges, free) - from - a.start).max(MIN_CLIP),
                }
            }
            Grab::Sound(id, end) => {
                let mut edges = f.edges(id);
                edges.push(at);
                let c = f.sound_mut(id)?;
                match end {
                    End::Body => c.start = self.pulled_whole(c.start + by, c.secs, &edges, free).max(0.0),
                    End::Front => c.pull_front(self.pulled(c.start + by, &edges, free) - c.start),
                    End::Back => c.secs = (self.pulled(c.start + c.secs + by, &edges, free) - c.start).max(MIN_CLIP),
                }
                let over = lanes.iter().find_map(|(l, r)| if let Lane::Sound(n) = l { r.y_range().contains(p.y).then_some(*n) } else { None });
                if end == End::Body && let Some(n) = over {
                    f.move_sound(id, n);
                }
            }
            Grab::Fade(id, end) => {
                let c = f.sound_mut(id)?;
                let most = c.secs;
                match end {
                    End::Front => c.fade_in = (c.fade_in + by).clamp(0.0, (most - c.fade_out).max(0.0)),
                    _ => c.fade_out = (c.fade_out - by).clamp(0.0, (most - c.fade_in).max(0.0)),
                }
            }
            Grab::Title(id, end) => {
                let mut edges = f.edges(id);
                edges.push(at);
                let t = f.title_mut(id)?;
                match end {
                    End::Body => t.start = self.pulled_whole(t.start + by, t.secs, &edges, free).max(0.0),
                    End::Front => {
                        let to = self.pulled(t.start + by, &edges, free).clamp(0.0, t.start + t.secs - 0.2);
                        (t.start, t.secs) = (to, t.start + t.secs - to);
                    }
                    End::Back => t.secs = (self.pulled(t.start + t.secs + by, &edges, free) - t.start).max(0.2),
                }
            }
        }
        Some(f)
    }
}

impl Film {
    pub(super) fn timeline(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let film = &cx.session.project.film;
        if film.is_empty() && film.sounds.is_empty() && film.titles.is_empty() {
            self.beginning(ui, cx, stage);
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        self.transport(ui, cx, stage);
        let area = ui.available_rect_before_wrap();
        let (ruler, body) = area.split_top_bottom_at_y(area.top() + RULER);
        let right = |r: Rect| r.with_min_x(r.left() + NAMES);
        let film = &cx.session.project.film;
        self.line.area = right(body);
        self.line.look(ui, right(area), film.secs(), self.at, self.playing);
        let axis = self.line.axis(right(body));

        let mut asks = Vec::new();
        let lanes = Lane::of(&cx.session.project);
        let tall: f32 = lanes.iter().map(|l| l.height()).sum();
        let mut inner = ui.new_child(UiBuilder::new().id_salt("lanes").max_rect(body));
        inner.set_clip_rect(body.intersect(ui.clip_rect()));
        let mut placed = Vec::with_capacity(lanes.len());
        egui::ScrollArea::vertical().id_salt("film-lanes").auto_shrink(false).show(&mut inner, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall.max(body.height())), Sense::hover());
            let mut y = all.top();
            for l in &lanes {
                placed.push((*l, Rect::from_min_size(pos2(all.left(), y), vec2(all.width(), l.height()))));
                y += l.height();
            }
            let sheet = Sheet { axis, at: self.at, sel: self.sel, project: &cx.session.project, shot: self.now(film).map(|n| n.0), sound: &self.sound, thumbs: &self.thumbs, landing: self.line.landing };
            sheet.ground(ui, all, &placed, &mut asks);
            for (l, r) in &placed {
                sheet.lane(ui, *l, *r, &mut asks);
            }
        });
        self.ruler(ui, right(ruler), cx, axis);
        self.drop_on_lanes(ui, cx, right(body), axis, &placed);
        self.heads(ui, right(area), axis);
        for a in asks {
            self.answer(cx, stage, a);
        }
        self.pull(ui, cx, &placed);
    }

    /// What a film is made of and where to begin, while there is none.
    fn beginning(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &Stage) {
        const STEPS: [(Icon, &str, &str); 4] = [
            (Icon::Camera, "1  Frame", "Turn the picture above until you like the view."),
            (Icon::Film, "2  Add the shot", "It keeps the view for four seconds."),
            (Icon::Key, "3  Bring it to life", "Camera moves and emotes are on the left, titles and sound in the bar here."),
            (Icon::Export, "4  Export", "Add more shots, then save the film as a video."),
        ];
        let p = palette();
        let wide = (ui.available_width() - 2.0 * space::XL).min(900.0);
        let each = ((wide - 3.0 * space::L) / 4.0).floor();
        let small = each < 130.0;
        let tall = if small { 0.0 } else { 92.0 };
        ui.add_space(((ui.available_height() - tall - 90.0) * 0.45).clamp(space::M, 120.0));
        ui.vertical_centered(|ui| ui.label(Type::Title.text("Your film starts here")));
        ui.add_space(space::M);
        if !small {
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
            let left = (all.center().x - wide * 0.5).round();
            for (i, (icon, title, text)) in STEPS.into_iter().enumerate() {
                let r = Rect::from_min_size(pos2(left + i as f32 * (each + space::L), all.top()), vec2(each, tall));
                ui::icon::paint_icon(ui.painter(), Rect::from_min_size(r.min, vec2(18.0, 18.0)), icon, p.accent);
                ui.painter().text(pos2(r.left() + 26.0, r.top() + 9.0), egui::Align2::LEFT_CENTER, title, Type::Strong.font(), p.text);
                let words = ui.painter().layout(text.to_owned(), Type::Body.font(), p.text_weak, each);
                ui.painter().galley(r.min + vec2(0.0, 26.0), words, p.text_weak);
            }
        }
        // What does not fit beside the first button goes below it.
        let narrow = ui.available_width() < 450.0;
        let row = |ui: &mut egui::Ui| {
            let gap = ui.spacing().item_spacing.x;
            let id = ui.scope_id().with("begin-width");
            // As wide as it was in the last frame, to stand in the middle.
            let was: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(430.0);
            if !narrow {
                ui.add_space(((ui.available_width() - was) * 0.5 - gap).max(0.0));
            }
            let start = ui.cursor().left();
            if ui::icon::primary_button(ui, Icon::Plus, "Add this view as a shot").clicked() {
                let scene = cx.session.project.scene().id;
                self.add_shot(cx, scene, staged::pose_of(&stage.camera), true);
            }
            if icon_text_button(ui, Icon::Help, "Show me how").on_hover_text("A tutorial, step by step").clicked() {
                cx.act(Action::Guide("film"));
            }
            super::example::menu(ui, &mut |a| cx.act(a));
            let now = ui.min_rect().right() - start;
            ui.data_mut(|d| d.insert_temp(id, now));
        };
        if narrow {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(space::M as i8, 0)).show(ui, |ui| ui.horizontal_wrapped(row));
        } else {
            ui.horizontal(row);
        }
    }

    /// Playing, cutting, adding and zooming.
    fn transport(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let bar = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover()).0;
        let middle = egui::Layout::left_to_right(egui::Align::Center);
        let mut l = ui.new_child(UiBuilder::new().id_salt("transport").max_rect(bar.shrink2(vec2(space::S, 0.0))).layout(middle));
        l.spacing_mut().item_spacing.x = 2.0;
        ui::form::bar(&mut l, "film-bar", |ui| self.transport_row(ui, cx, stage, bar.width()));
    }

    fn transport_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, width: f32) {
        let some = !cx.session.project.film.is_empty();
        ui.add_enabled_ui(some, |ui| {
            if icon_button(ui, Icon::ToStart, "To the start  Home").clicked() {
                self.seek(0.0, cx);
            }
            let (icon, what) = if self.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
            if icon_button(ui, icon, &format!("{what}  {}", cx.prefs.keys.play)).clicked() {
                self.toggle(cx);
            }
            if icon_toggle(ui, self.round, Icon::Loop, "Play again from the start at the end").clicked() {
                self.round = !self.round;
            }
            let fps = cx.session.project.film.fps.max(1);
            let secs = cx.session.project.film.secs();
            ui.add_space(space::S);
            let mono = |s: String, c| egui::RichText::new(s).font(egui::FontId::monospace(Type::Body.font().size)).color(c);
            let ink = palette();
            ui.add(egui::Label::new(mono(timecode(self.at, fps), ink.text)).selectable(false)).on_hover_text("Minutes, seconds and frames at the playhead");
            ui.add(egui::Label::new(mono(format!(" / {}", timecode(secs, fps)), ink.text_weak)).selectable(false)).on_hover_text("Length of the film");
            ui.add_space(space::S);
            if icon_button(ui, Icon::Cut, &format!("Cut the shot, or the selected sound, at the playhead  {}", cx.prefs.keys.cut)).clicked() {
                self.cut(cx);
            }
            if icon_button(ui, Icon::Key, &format!("Camera key at the playhead  {}", cx.prefs.keys.key_frame)).clicked() {
                self.pause(cx);
                self.key(cx);
            }
        });
        ui.add_space(space::S);
        if icon_text_button(ui, Icon::Plus, "Shot").on_hover_text("A new shot after this one, from the view you see").clicked() {
            let (scene, pose) = self.pose_now(cx).unwrap_or_else(|| (cx.session.project.scene().id, staged::pose_of(&stage.camera)));
            self.add_shot(cx, scene, pose, false);
        }
        let b = icon_button(ui, Icon::World, "A new shot in another place, with the same kids");
        let mut picked = None;
        egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.label(Type::Strong.text("New shot in"));
            picked = super::places::place_list(ui, cx.lib, &cx.session.project, "new-shot-place", None);
        });
        if let Some(p) = picked {
            self.pause(cx);
            self.add_shot_at(cx, &p);
        }
        // A narrow panel keeps the pictures and drops the words.
        let short = width < 660.0;
        let title = ui.add_enabled_ui(some, |ui| if short { icon_button(ui, Icon::Text, "Title") } else { icon_text_button(ui, Icon::Text, "Title") }).inner;
        if title.on_hover_text("A title or caption at the playhead").on_disabled_hover_text("Add a shot first").clicked() {
            self.add_title(cx);
        }
        self.add_sound_button(ui, cx, short);
        ui::form::bar_end(ui, |ui| {
            let area = self.line.area;
            if icon_toggle(ui, self.line.fitted, Icon::Focus, "Show the whole film").clicked() {
                self.line.fitted = !self.line.fitted;
            }
            for (icon, by, what) in [(Icon::Plus, 1.4, "Zoom in  Ctrl+wheel"), (Icon::Minus, 1.0 / 1.4, "Zoom out  Ctrl+wheel")] {
                if icon_button(ui, icon, what).clicked() {
                    let x = self.line.axis(area).x(self.at);
                    self.line.zoom(by, area, if area.x_range().contains(x) { x } else { area.center().x });
                }
            }
            if icon_toggle(ui, self.line.snap, Icon::Magnet, "Edges pull to each other and to the playhead. Hold Alt to move freely").clicked() {
                self.line.snap = !self.line.snap;
            }
        });
    }

    fn ruler(&mut self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx, axis: Axis) {
        let r = ui.interact(rect, ui.scope_id().with("film-ruler"), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, palette().region);
        let fps = cx.session.project.film.fps.max(1);
        let (step, parts) = ticks(self.line.px, fps);
        let first = (self.line.left / step).floor() as i64;
        let last = (axis.t(rect.right()) / step).ceil() as i64;
        for n in first.max(0)..=last {
            let x = axis.x(n as f32 * step);
            p.vline(x, (rect.bottom() - 8.0)..=rect.bottom(), Stroke::new(1.0, palette().outline));
            p.text(pos2(x + 7.0, rect.top() + 2.0), egui::Align2::LEFT_TOP, stamp(n as f32 * step, step, fps), Type::Caption.font(), palette().text_weak);
            for k in 1..parts {
                let x = axis.x((n as f32 + k as f32 / parts as f32) * step);
                p.vline(x, (rect.bottom() - 4.0)..=rect.bottom(), Stroke::new(1.0, palette().hairline));
            }
        }
        if r.is_pointer_button_down_on()
            && let Some(at) = r.interact_pointer_pos()
        {
            let t = axis.t(at.x);
            if self.playing && !r.dragged() && !ui.input(|i| i.pointer.any_pressed()) {
                return;
            }
            if (t - self.at).abs() > 0.4 / fps as f32 {
                self.seek(t, cx);
            }
        }
    }

    /// The playhead, and the line where something was pulled to.
    fn heads(&self, ui: &egui::Ui, rect: Rect, axis: Axis) {
        let p = ui.painter_at(rect);
        if let Some(t) = self.line.caught.filter(|_| self.line.is_busy()) {
            p.vline(axis.x(t), (rect.top() + RULER)..=rect.bottom(), Stroke::new(1.0, palette().text_weak));
        }
        let x = axis.x(self.at).round();
        let c = palette().accent;
        p.vline(x, rect.y_range(), Stroke::new(1.5, c));
        let top = rect.top() + 3.0;
        p.add(egui::Shape::convex_polygon(vec![pos2(x - 5.5, top), pos2(x + 5.5, top), pos2(x + 5.5, top + 6.0), pos2(x, top + 12.0), pos2(x - 5.5, top + 6.0)], c, Stroke::NONE));
    }

    fn drop_on_lanes(&mut self, ui: &mut egui::Ui, cx: &mut Cx, rect: Rect, axis: Axis, lanes: &[(Lane, Rect)]) {
        let Some(d) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) else { return };
        let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p) && ui.rect_contains_pointer(rect)) else { return };
        let film = &cx.session.project.film;
        let t = axis.t(p.x).max(0.0);
        let place = match &*d {
            Dragged::Sound(_) => Some((0, 0, t)),
            Dragged::Emote { .. } => {
                let kid = lanes.iter().find_map(|(l, r)| if let Lane::Kid(k) = l { r.y_range().contains(p.y).then_some(*k) } else { None });
                kid.or(cx.session.project.kid().map(|k| k.id)).zip(film.at(t)).filter(|_| t < film.secs()).map(|(k, m)| (m.main.shot, k, m.main.t))
            }
            _ => None,
        };
        ui.ctx().set_cursor_icon(if place.is_some() { CursorIcon::Grabbing } else { CursorIcon::NoDrop });
        let Some((shot, kid, at)) = place else { return };
        ui.painter_at(rect).vline(p.x, rect.y_range(), Stroke::new(1.5, palette().text));
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        egui::DragAndDrop::clear_payload(ui.ctx());
        match &*d {
            Dragged::Sound(s) => {
                let film = &mut cx.session.project.film;
                let id = film.new_id();
                film.place_sound(s.clip(id, at));
                self.sel = Sel::Sound(id);
            }
            Dragged::Emote { label, clips, effects } => self.add_act(cx, shot, kid, at, label, clips.clone(), *effects),
            _ => {}
        }
    }

    /// Moves what is held, and lets it go.
    fn pull(&mut self, ui: &egui::Ui, cx: &mut Cx, lanes: &[(Lane, Rect)]) {
        if self.line.held.is_none() {
            return;
        }
        let (down, pointer, free, cancel) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos(), i.modifiers.alt, i.key_pressed(egui::Key::Escape)));
        self.line.caught = None;
        if cancel {
            if let Some(h) = self.line.held.take() {
                cx.session.project.film = h.film;
                self.line.left = h.left;
            }
            self.line.landing = None;
            return;
        }
        if down {
            if let Some(p) = pointer
                && let Some(f) = self.line.dragged(p, self.at, lanes, free)
            {
                cx.session.project.film = f;
                self.drawn = None;
            }
            ui.ctx().request_repaint();
            return;
        }
        let Some(h) = self.line.held.take() else { return };
        match (h.what, self.line.landing.take()) {
            (Grab::Shot(i, End::Body), Some(to)) if to != i => {
                cx.session.project.film.move_shot(i, to);
                let at = cx.session.project.film.starts()[to];
                self.seek(at, cx);
            }
            (Grab::Sound(id, _), _) => cx.session.project.film.untangle(id),
            (Grab::Act { shot, kid, .. }, _) => {
                if let Some(s) = cx.session.project.film.shots.get_mut(shot) {
                    s.role_mut(kid).acts.sort_by(|a, b| a.start.total_cmp(&b.start));
                }
            }
            _ => {}
        }
        ui.ctx().request_repaint();
    }

    fn answer(&mut self, cx: &mut Cx, _stage: &mut Stage, ask: Ask) {
        match ask {
            Ask::Pick(sel, at) => {
                if let Some(t) = at {
                    self.pause(cx);
                    self.seek(t, cx);
                }
                if let Sel::Act { kid, .. } | Sel::Mark { kid, .. } | Sel::Kid(kid) = sel {
                    cx.session.project.scene_mut().active = kid;
                }
                self.sel = sel;
                self.reveal = sel != Sel::Shot;
            }
            Ask::Take(what, from) => {
                self.pause(cx);
                self.line.held = Some(Held { what, from, film: cx.session.project.film.clone(), left: self.line.left });
            }
            Ask::Seek(t) => {
                self.pause(cx);
                self.seek(t, cx);
            }
            Ask::Cut => self.cut(cx),
            Ask::Duplicate => self.duplicate(cx),
            Ask::Delete => self.delete(cx),
            Ask::Join(i, j) => {
                if let Some(s) = cx.session.project.film.shots.get_mut(i) {
                    s.join = j;
                }
            }
            Ask::TitleAt(t) => {
                self.seek(t, cx);
                self.add_title(cx);
            }
            Ask::Key => self.key(cx),
            Ask::Mute(n) => {
                if let Some(t) = cx.session.project.film.sounds.get_mut(n) {
                    t.mute = !t.mute;
                }
            }
        }
    }

    /// Gives a sound file its own length once it is known.
    pub(super) fn measure(&mut self, cx: &mut Cx) {
        if self.line.unmeasured.is_empty() || self.line.is_busy() {
            return;
        }
        cx.session.record();
        let film = &mut cx.session.project.film;
        let sound = &self.sound;
        self.line.unmeasured.retain(|id| {
            let Some(c) = film.sound_mut(*id) else { return false };
            match sound.sound(c) {
                Some(s) => {
                    c.secs = (s.peaks.secs() as f32).max(MIN_CLIP);
                    false
                }
                None => sound.problem(c).is_none(),
            }
        });
        cx.session.absorb();
    }
}

/// Minutes, seconds and frames.
pub(super) fn timecode(t: f32, fps: u32) -> String {
    let n = (t.max(0.0) * fps as f32).round() as u32;
    let s = n / fps;
    format!("{}:{:02}.{:02}", s / 60, s % 60, n % fps)
}

/// Seconds between the ruler's numbers and into how many parts they are divided.
fn ticks(px: f32, fps: u32) -> (f32, usize) {
    let frame = 1.0 / fps as f32;
    let steps = [(frame, 1), (frame * 5.0, 5), (0.5, 5), (1.0, 4), (2.0, 4), (5.0, 5), (10.0, 5), (15.0, 3), (30.0, 3), (60.0, 4), (120.0, 4), (300.0, 5), (600.0, 5)];
    steps.into_iter().find(|(s, _)| s * px >= 62.0).unwrap_or((1800.0, 6))
}

fn stamp(t: f32, step: f32, fps: u32) -> String {
    let s = t.round() as u32;
    if step >= 1.0 { format!("{}:{:02}", s / 60, s % 60) } else { timecode(t, fps) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_is_told_in_frames() {
        assert_eq!(timecode(0.0, 30), "0:00.00");
        assert_eq!(timecode(61.5, 30), "1:01.15");
        assert_eq!(timecode(1.9999, 24), "0:02.00");
        assert_eq!(ticks(60.0, 30).0, 2.0);
        assert!(ticks(900.0, 30).0 * 900.0 >= 62.0);
    }

    #[test]
    fn edges_pull_when_near() {
        let mut l = Timeline { px: 100.0, ..Timeline::default() };
        assert_eq!(l.pulled(1.05, &[1.0, 3.0], false), 1.0);
        assert_eq!(l.pulled(1.05, &[1.0, 3.0], true), 1.05);
        assert_eq!(l.pulled(1.2, &[1.0, 3.0], false), 1.2);
        assert_eq!(l.pulled_whole(0.97, 2.0, &[1.0, 3.5], false), 1.0);
        assert!((l.pulled_whole(1.46, 2.0, &[1.0, 3.5], false) - 1.5).abs() < 1e-5);
    }
}

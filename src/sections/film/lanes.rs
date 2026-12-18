//! What the timeline's lanes look like and what the pointer asks of them.

use super::thumbs::Thumb;
use super::timeline::NAMES;
use super::Sel;
use crate::core::Project;
use crate::core::audio::FilmSound;
use egui::{Color32, CornerRadius, CursorIcon, Pos2, Rangef, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2};
use film::{Join, Shot, SoundClip};
use ui::icon::{Icon, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::paint_text;
use std::collections::HashMap;

/// Film time across the panel.
#[derive(Clone, Copy)]
pub struct Axis {
    pub x: Rangef,
    pub left: f32,
    pub px: f32,
}

impl Axis {
    pub fn x(self, t: f32) -> f32 {
        self.x.min + (t - self.left) * self.px
    }

    pub fn t(self, x: f32) -> f32 {
        self.left + (x - self.x.min) / self.px
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lane {
    Shots,
    Camera,
    Kid(u64),
    Titles,
    Sound(usize),
}

impl Lane {
    pub fn of(project: &Project) -> Vec<Lane> {
        let mut out = vec![Lane::Shots, Lane::Camera];
        out.extend(project.scene().kids.iter().map(|k| Lane::Kid(k.id)));
        out.push(Lane::Titles);
        out.extend((0..project.film.sounds.len()).map(Lane::Sound));
        out
    }

    pub fn height(self) -> f32 {
        match self {
            Self::Shots => 50.0,
            Self::Camera => 24.0,
            Self::Kid(_) | Self::Titles => 28.0,
            Self::Sound(_) => 42.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Front,
    Body,
    Back,
}

/// What a drag moves. Shots and keys by index, as the film was when it began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    Shot(usize, End),
    Key(usize, usize),
    Mark { shot: usize, kid: u64, i: usize },
    Act { shot: usize, kid: u64, id: u64, end: End },
    Sound(u64, End),
    Fade(u64, End),
    Title(u64, End),
}

pub enum Ask {
    /// Select this, and go to a time.
    Pick(Sel, Option<f32>),
    Take(Grab, Pos2),
    Seek(f32),
    Cut,
    Duplicate,
    Delete,
    Join(usize, Join),
    TitleAt(f32),
    Key,
    Mute(usize),
}

pub struct Sheet<'a> {
    pub axis: Axis,
    pub at: f32,
    pub sel: Sel,
    pub project: &'a Project,
    /// The shot under the playhead.
    pub shot: Option<usize>,
    pub sound: &'a FilmSound,
    pub thumbs: &'a HashMap<u64, Thumb>,
    pub landing: Option<usize>,
}

const ROUND: CornerRadius = CornerRadius::same(3);

impl Sheet<'_> {
    /// The lanes' background: their names, the space between them and where the film ends.
    pub fn ground(&self, ui: &mut egui::Ui, all: Rect, lanes: &[(Lane, Rect)], asks: &mut Vec<Ask>) {
        let ink = palette();
        let (names, time) = all.split_left_right_at_x(all.left() + NAMES);
        let r = ui.interact(time, ui.scope_id().with("film-ground"), Sense::click());
        let p = ui.painter_at(all);
        p.rect_filled(time, 0.0, ink.inset);
        p.rect_filled(names, 0.0, ink.region);
        let end = self.axis.x(self.project.film.secs()).max(time.left());
        if end < time.right() {
            p.rect_filled(time.with_min_x(end), 0.0, ink.region.gamma_multiply(0.75));
            p.vline(end, time.y_range(), Stroke::new(1.0, ink.hairline));
        }
        for (_, l) in lanes {
            p.hline(all.x_range(), l.bottom() - 0.5, Stroke::new(1.0, ink.hairline));
        }
        p.vline(names.right() - 0.5, all.y_range(), Stroke::new(1.0, ink.hairline));
        let Some(at) = r.interact_pointer_pos() else { return };
        let t = self.axis.t(at.x).max(0.0);
        let lane = lanes.iter().find(|(_, l)| l.y_range().contains(at.y)).map(|l| l.0);
        if r.double_clicked() && lane == Some(Lane::Titles) && t < self.project.film.secs() {
            asks.push(Ask::TitleAt(t));
        } else if r.clicked() {
            asks.push(Ask::Pick(Sel::Shot, None));
            asks.push(Ask::Seek(t));
        }
    }

    pub fn lane(&self, ui: &mut egui::Ui, lane: Lane, rect: Rect, asks: &mut Vec<Ask>) {
        let (name, time) = rect.split_left_right_at_x(rect.left() + NAMES);
        self.name(ui, lane, name, asks);
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(time));
        let body = time.shrink2(vec2(0.0, 2.0)).with_max_y(time.bottom() - 3.0);
        ui.push_id(format!("{lane:?}"), |ui| match lane {
            Lane::Shots => self.shots(ui, body, asks),
            Lane::Camera => self.camera(ui, body, asks),
            Lane::Kid(k) => self.kid(ui, k, body, asks),
            Lane::Titles => self.titles(ui, body, asks),
            Lane::Sound(n) => self.sounds(ui, n, body, asks),
        });
        ui.set_clip_rect(clip);
    }

    fn name(&self, ui: &mut egui::Ui, lane: Lane, rect: Rect, asks: &mut Vec<Ask>) {
        let ink = palette();
        let (icon, text) = match lane {
            Lane::Shots => (Icon::Film, "Shots"),
            Lane::Camera => (Icon::Video, "Camera"),
            Lane::Kid(k) => (Icon::Kid, self.project.find_kid(k).map_or("", |k| k.name.as_str())),
            Lane::Titles => (Icon::Text, "Titles"),
            Lane::Sound(n) => (Icon::Sound, self.project.film.sounds[n].name.as_str()),
        };
        let r = ui.interact(rect, ui.scope_id().with(("lane-name", format!("{lane:?}"))), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
        let on = matches!((lane, self.sel), (Lane::Kid(a), Sel::Kid(b)) if a == b);
        let p = ui.painter_at(rect);
        if on || r.hovered() && matches!(lane, Lane::Kid(_)) {
            p.rect_filled(rect.shrink2(vec2(3.0, 2.0)), ROUND, if on { ink.select_bg } else { ink.widget });
        }
        let c = rect.left_center() + vec2(space::S, 0.0);
        paint_icon(&p, Rect::from_center_size(c + vec2(7.0, 0.0), vec2(14.0, 14.0)), icon, ink.text_weak);
        let side = if matches!(lane, Lane::Sound(_) | Lane::Camera | Lane::Titles) { 26.0 } else { 6.0 };
        paint_text(&p, c + vec2(21.0, 0.0), text, Type::Body.font(), ink.text, rect.width() - 21.0 - space::S - side);
        if let Lane::Kid(k) = lane
            && r.on_hover_text("What this kid does in the shot").clicked()
        {
            asks.push(Ask::Pick(Sel::Kid(k), None));
        }
        let button = Rect::from_center_size(rect.right_center() - vec2(15.0, 0.0), vec2(20.0, 20.0));
        let small = |icon: Icon, tip: &str, dim: bool| {
            let b = ui.interact(button, ui.scope_id().with(("lane-button", format!("{lane:?}"))), Sense::click());
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
            if b.hovered() {
                ui.painter().rect_filled(button, ROUND, ink.widget_hover);
            }
            paint_icon(ui.painter(), button.shrink(3.0), icon, if dim && !b.hovered() { ink.text_weak } else { ink.text });
            b.on_hover_text(tip).clicked()
        };
        match lane {
            Lane::Camera if self.shot.is_some() => {
                if small(Icon::Plus, "Add a camera key at the playhead", true) {
                    asks.push(Ask::Key);
                }
            }
            Lane::Titles if self.shot.is_some() => {
                if small(Icon::Plus, "Add a title at the playhead", true) {
                    asks.push(Ask::TitleAt(self.at));
                }
            }
            Lane::Sound(n) => {
                let mute = self.project.film.sounds[n].mute;
                if small(if mute { Icon::Mute } else { Icon::Speaker }, if mute { "Let this track be heard" } else { "Silence this track" }, !mute) {
                    asks.push(Ask::Mute(n));
                }
            }
            _ => {}
        }
    }

    fn span(&self, body: Rect, start: f32, secs: f32) -> Rect {
        let (a, b) = (self.axis.x(start), self.axis.x(start + secs));
        Rect::from_x_y_ranges(a..=b.max(a + 2.0), body.y_range())
    }

    /// Shot `i`'s own part of a lane. A crossfade belongs to both shots, so each gives up half.
    fn room(&self, body: Rect, i: usize, start: f32, secs: f32) -> Rect {
        let film = &self.project.film;
        let r = self.span(body, start, secs);
        let (a, b) = (film.overlap(i) * 0.5 * self.axis.px, film.overlap(i + 1) * 0.5 * self.axis.px + 1.0);
        Rect::from_x_y_ranges((r.left() + a)..=(r.right() - b).max(r.left() + a + 1.0), body.y_range())
    }

    fn seen(&self, r: Rect) -> bool {
        r.right() >= self.axis.x.min && r.left() <= self.axis.x.max
    }

    /// A block's body and its two edges, as the pointer finds them.
    fn block(&self, ui: &egui::Ui, rect: Rect, id: u64, grab: impl Fn(End) -> Grab, asks: &mut Vec<Ask>) -> Response {
        let id = ui.scope_id().with(id);
        let r = ui.interact(rect, id, Sense::click_and_drag());
        let mut take = |r: &Response, g: Grab| {
            if r.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                asks.push(Ask::Take(g, p));
            }
        };
        take(&r, grab(End::Body));
        // Short blocks keep some body to hold.
        let w = (rect.width() * 0.25).min(7.0);
        if w >= 2.0 {
            // Edges go by words: egui numbers a widget's hints from 0, and `false` makes the same id as 0.
            for (end, edge, x) in [(End::Front, "front", rect.left()), (End::Back, "back", rect.right() - w)] {
                let e = ui.interact(Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height())), id.with(edge), Sense::drag());
                if e.hovered() || e.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let bar = Rect::from_center_size(pos2(if end == End::Front { rect.left() + 3.0 } else { rect.right() - 3.0 }, rect.center().y), vec2(2.0, rect.height() * 0.5));
                    ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(ui.clip_rect()).rect_filled(bar, 1.0, palette().text);
                }
                take(&e, grab(end));
            }
        }
        r
    }

    fn frame(&self, ui: &egui::Ui, rect: Rect, on: bool, hovered: bool, fill: Color32) {
        let ink = palette();
        let p = ui.painter();
        p.rect_filled(rect, ROUND, if hovered && !on { blend(fill, ink.text, 0.08) } else { fill });
        let s = if on { Stroke::new(1.5, ink.accent) } else { Stroke::new(1.0, ink.outline) };
        p.rect_stroke(rect, ROUND, s, StrokeKind::Inside);
    }

    /// Words inside a block, kept in view while its start is scrolled away.
    fn words(&self, ui: &egui::Ui, rect: Rect, inset: f32, text: &str, color: Color32) {
        let left = (rect.left() + inset).max(self.axis.x.min + 6.0);
        let room = rect.right() - 6.0 - left;
        if room > 14.0 {
            paint_text(&ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())), pos2(left, rect.center().y), text, Type::Caption.font(), color, room);
        }
    }

    fn shots(&self, ui: &mut egui::Ui, body: Rect, asks: &mut Vec<Ask>) {
        let film = &self.project.film;
        let starts = film.starts();
        let ink = palette();
        for (i, s) in film.shots.iter().enumerate() {
            let rect = self.room(body, i, starts[i], s.secs);
            if !self.seen(rect) {
                continue;
            }
            let r = self.block(ui, rect, s.id, |e| Grab::Shot(i, e), asks);
            let on = self.shot == Some(i);
            self.frame(ui, rect, on && self.sel == Sel::Shot, r.hovered(), if on { ink.widget_hover } else { ink.widget });
            let mut inset = 8.0;
            if let Some(t) = self.thumbs.get(&s.id) {
                let pic = rect.shrink(3.0);
                let w = (pic.height() * film.aspect.ratio()).min(84.0).min(pic.width());
                if w > 10.0 {
                    let show = Rect::from_min_size(pic.min, vec2(w, pic.height()));
                    // What does not fit is cut off, not squeezed.
                    let (pw, ph) = (pic.height() * film.aspect.ratio(), w / film.aspect.ratio());
                    let (u, v) = if w < pw { ((1.0 - w / pw) * 0.5, 0.0) } else { (0.0, ((1.0 - pic.height() / ph) * 0.5).max(0.0)) };
                    egui::Image::new((t.image.id(), show.size())).uv(Rect::from_min_max(pos2(u, v), pos2(1.0 - u, 1.0 - v))).corner_radius(2).paint_at(ui, show);
                    inset = w + 10.0;
                }
            }
            let (up, down) = rect.split_top_bottom_at_fraction(0.5);
            self.words(ui, up.with_min_y(up.top() + 6.0), inset, &s.name, ink.text);
            // Where it is filmed, once the film goes to more than one scene.
            let under = match self.project.scene_by_id(s.scene).filter(|_| film.shots.iter().any(|o| o.scene != s.scene)) {
                Some(c) => format!("{:.1} s  {}", s.secs, c.name),
                None => format!("{:.1} s", s.secs),
            };
            self.words(ui, down.with_max_y(down.bottom() - 6.0), inset, &under, ink.text_weak);
            let tip = if film.shots.len() > 1 { "Drag to reorder, drag its ends to trim" } else { "Drag its ends to trim" };
            self.serve(&r, if on { None } else { Some(self.axis.t(r.interact_pointer_pos().map_or(0.0, |p| p.x)).clamp(starts[i], starts[i] + s.secs - 0.01)) }, Sel::Shot, asks);
            r.context_menu(|ui| self.shot_menu(ui, i, s, asks));
            if !self.is_dragging(ui) {
                r.on_hover_text_at_pointer(tip);
            }
        }
        for (i, s) in film.shots.iter().enumerate().skip(1) {
            if s.join != Join::Cut {
                self.join(ui, body, i, s, &starts, asks);
            }
        }
        if let Some(to) = self.landing {
            // Counted without the dragged shot, so the mark goes by what lies left of it.
            let x = starts.get(to).copied().unwrap_or(film.secs());
            ui.painter().vline(self.axis.x(x), body.y_range(), Stroke::new(3.0, ink.accent));
        }
    }

    /// The mark where one shot passes into the next.
    fn join(&self, ui: &egui::Ui, body: Rect, i: usize, s: &Shot, starts: &[f32], asks: &mut Vec<Ask>) {
        let ink = palette();
        let x = self.axis.x(starts[i] + self.project.film.overlap(i) * 0.5);
        let mark = Rect::from_center_size(pos2(x, body.center().y), vec2(20.0, 20.0));
        if !self.seen(mark) {
            return;
        }
        let r = ui.interact(mark, ui.scope_id().with(("join", s.id)), Sense::click());
        let half = s.join.secs() * 0.5 * self.axis.px;
        let span = Rect::from_center_size(pos2(x, body.bottom() - 2.0), vec2(half * 2.0, 3.0));
        ui.painter().rect_filled(span, 1.0, ink.accent);
        ui.painter().rect(mark, 4.0, if r.hovered() { ink.widget_active } else { ink.header }, Stroke::new(1.0, ink.outline), StrokeKind::Inside);
        paint_icon(ui.painter(), mark.shrink(4.0), Icon::Transition, ink.text);
        let r = r.on_hover_text(format!("{}, {:.1} s", s.join.label(), s.join.secs()));
        if r.clicked() {
            asks.push(Ask::Pick(Sel::Shot, Some(starts[i] + s.join.secs().min(s.secs) + 0.01)));
        }
        r.context_menu(|ui| join_menu(ui, i, s.join, asks));
    }

    fn shot_menu(&self, ui: &mut egui::Ui, i: usize, s: &Shot, asks: &mut Vec<Ask>) {
        if ui.button("Cut at the playhead").clicked() {
            asks.push(Ask::Cut);
        }
        if ui.button("Duplicate").clicked() {
            asks.push(Ask::Duplicate);
        }
        if i > 0 {
            ui.menu_button("Starts with", |ui| join_menu(ui, i, s.join, asks));
        }
        ui.separator();
        if ui.button("Delete").clicked() {
            asks.push(Ask::Delete);
        }
    }

    /// Clicks select, and open what the menu is about.
    fn serve(&self, r: &Response, at: Option<f32>, sel: Sel, asks: &mut Vec<Ask>) {
        if r.clicked() || r.secondary_clicked() {
            asks.push(Ask::Pick(sel, at));
        }
    }

    fn is_dragging(&self, ui: &egui::Ui) -> bool {
        ui.input(|i| i.pointer.any_down())
    }

    fn clip_menu(r: &Response, asks: &mut Vec<Ask>, cut: bool) {
        r.context_menu(|ui| {
            if cut && ui.button("Cut at the playhead").clicked() {
                asks.push(Ask::Cut);
            }
            if ui.button("Duplicate").clicked() {
                asks.push(Ask::Duplicate);
            }
            ui.separator();
            if ui.button("Delete").clicked() {
                asks.push(Ask::Delete);
            }
        });
    }

    fn camera(&self, ui: &mut egui::Ui, body: Rect, asks: &mut Vec<Ask>) {
        let film = &self.project.film;
        let ink = palette();
        for (i, (s, start)) in film.shots.iter().zip(film.starts()).enumerate() {
            let keys = &s.camera.keys;
            let y = body.center().y;
            let room = self.room(body, i, start, s.secs).x_range();
            // Keys at both ends stay inside their shot, so the next one's first is apart.
            let x = |t: f32| self.axis.x(start + t).clamp(room.min + 7.0, (room.max - 7.0).max(room.min + 7.0));
            if let [a, .., b] = keys.as_slice() {
                ui.painter().hline(x(a.t)..=x(b.t.min(s.secs)), y, Stroke::new(2.0, ink.outline));
            }
            for (k, key) in keys.iter().enumerate().filter(|(_, k)| k.t <= s.secs + 0.001) {
                let c = pos2(x(key.t), y);
                let hit = Rect::from_center_size(c, vec2(14.0, body.height()));
                if !self.seen(hit) {
                    continue;
                }
                let r = ui.interact(hit, ui.scope_id().with((s.id, k)), Sense::click_and_drag());
                if r.drag_started()
                    && let Some(p) = ui.input(|i| i.pointer.press_origin())
                {
                    asks.push(Ask::Pick(Sel::Key(s.id, k), None));
                    asks.push(Ask::Take(Grab::Key(i, k), p));
                }
                let on = self.sel == Sel::Key(s.id, k);
                let color = if on { ink.accent } else if r.hovered() { ink.text } else { ink.text_weak };
                paint_icon(ui.painter(), Rect::from_center_size(c, vec2(15.0, 15.0)), Icon::KeyFilled, color);
                self.serve(&r, Some(start + key.t.min(s.secs - 0.01)), Sel::Key(s.id, k), asks);
                if keys.len() > 1 {
                    r.context_menu(|ui| {
                        if ui.button("Delete key").clicked() {
                            asks.push(Ask::Delete);
                        }
                    });
                }
                if !self.is_dragging(ui) {
                    r.on_hover_text(format!("Camera key {} of {}, {:.0} mm", k + 1, keys.len(), key.pose.focal_mm));
                }
            }
        }
    }

    fn kid(&self, ui: &mut egui::Ui, kid: u64, body: Rect, asks: &mut Vec<Ask>) {
        let film = &self.project.film;
        let ink = palette();
        for (i, (s, start)) in film.shots.iter().zip(film.starts()).enumerate() {
            let whole = self.span(body, start, s.secs);
            if !self.seen(whole) {
                continue;
            }
            let away = s.hides(kid) || self.project.scene_by_id(s.scene).is_none_or(|c| c.kid(kid).is_none());
            if away {
                let p = ui.painter().with_clip_rect(whole.intersect(ui.clip_rect()));
                p.rect_filled(whole, 0.0, ink.region.gamma_multiply(0.6));
                self.words(ui, whole, 8.0, "Not in this shot", ink.text_weak);
                continue;
            }
            let Some(role) = s.role(kid) else { continue };
            if role.path.len() > 1 {
                let x = |t: f32| self.axis.x(start + t.clamp(0.0, s.secs));
                let (a, b) = (role.path[0].t, role.path[role.path.len() - 1].t);
                ui.painter().hline(x(a)..=x(b), body.bottom() - 2.0, Stroke::new(2.0, ink.text_weak));
            }
            for (n, a) in role.acts.iter().enumerate().filter(|(_, a)| a.start < s.secs) {
                // It ends where the next one takes over, or with the shot.
                let until = role.acts.get(n + 1).map_or(s.secs, |b| b.start.min(s.secs)).max(a.start);
                let rect = self.span(body, start + a.start, a.secs.min(until - a.start)).with_max_y(body.bottom() - if role.path.len() > 1 { 5.0 } else { 0.0 });
                if !self.seen(rect) {
                    continue;
                }
                let r = self.block(ui, rect, a.id, |end| Grab::Act { shot: i, kid, id: a.id, end }, asks);
                let sel = Sel::Act { shot: s.id, kid, id: a.id };
                let on = self.sel == sel;
                self.frame(ui, rect, on, r.hovered(), blend(ink.region, ink.accent, if on { 0.42 } else { 0.26 }));
                self.words(ui, rect, 7.0, &a.label, ink.text);
                // The panels follow the shot under the playhead, so it comes along.
                self.serve(&r, (self.shot != Some(i)).then_some(start + a.start), sel, asks);
                Self::clip_menu(&r, asks, false);
            }
            for (n, m) in role.path.iter().enumerate().filter(|(_, m)| m.t <= s.secs) {
                let c = pos2(self.axis.x(start + m.t).clamp(whole.left() + 5.0, (whole.right() - 6.0).max(whole.left() + 5.0)), body.bottom() - 2.0);
                let r = ui.interact(Rect::from_center_size(c, vec2(11.0, 11.0)), ui.scope_id().with(("mark", s.id, n)), Sense::click_and_drag());
                let sel = Sel::Mark { shot: s.id, kid, i: n };
                if r.drag_started()
                    && let Some(p) = ui.input(|i| i.pointer.press_origin())
                {
                    asks.push(Ask::Pick(sel, None));
                    asks.push(Ask::Take(Grab::Mark { shot: i, kid, i: n }, p));
                }
                let on = self.sel == sel;
                ui.painter().circle(c - vec2(0.0, 1.0), if r.hovered() || on { 4.5 } else { 3.5 }, if on { ink.accent } else { ink.text }, Stroke::new(1.0, ink.inset));
                self.serve(&r, Some(start + m.t.min(s.secs - 0.01)), sel, asks);
                if !self.is_dragging(ui) {
                    r.on_hover_text(format!("Mark {} of the path: when the kid is there", n + 1));
                }
            }
        }
    }

    fn titles(&self, ui: &mut egui::Ui, body: Rect, asks: &mut Vec<Ask>) {
        let ink = palette();
        for t in &self.project.film.titles {
            let rect = self.span(body, t.start, t.secs);
            if !self.seen(rect) {
                continue;
            }
            let r = self.block(ui, rect, t.id, |e| Grab::Title(t.id, e), asks);
            self.frame(ui, rect, self.sel == Sel::Title(t.id), r.hovered(), ink.widget);
            let text = if t.text.trim().is_empty() { "Empty title" } else { t.text.lines().next().unwrap_or_default() };
            self.words(ui, rect, 7.0, text, ink.text);
            self.serve(&r, None, Sel::Title(t.id), asks);
            Self::clip_menu(&r, asks, false);
        }
    }

    fn sounds(&self, ui: &mut egui::Ui, n: usize, body: Rect, asks: &mut Vec<Ask>) {
        let ink = palette();
        let track = &self.project.film.sounds[n];
        for c in &track.clips {
            let rect = self.span(body, c.start, c.secs);
            if !self.seen(rect) {
                continue;
            }
            let r = self.block(ui, rect, c.id, |e| Grab::Sound(c.id, e), asks);
            let on = self.sel == Sel::Sound(c.id);
            self.frame(ui, rect, on, r.hovered(), blend(ink.inset, ink.text, 0.07));
            let wave = rect.intersect(ui.clip_rect()).shrink2(vec2(1.0, 2.0)).with_min_y(rect.top() + 13.0);
            let dim = track.mute || track.volume <= 0.0 || c.volume <= 0.0;
            let note = match (self.sound.sound(c), self.sound.problem(c)) {
                (Some(s), _) => {
                    self.wave(ui, rect, wave, c, s, if dim { ink.outline } else { ink.accent.gamma_multiply(0.85) });
                    None
                }
                (None, Some(_)) => Some((format!("{}: cannot be read", c.label), ink.error())),
                (None, None) => Some((format!("{}: reading", c.label), ink.text_weak)),
            };
            let head = rect.with_max_y(rect.top() + 14.0);
            match &note {
                Some((t, color)) => self.words(ui, head, 7.0, t, *color),
                None => self.words(ui, head, 7.0, &c.label, if dim { ink.text_weak } else { ink.text }),
            }
            self.serve(&r, None, Sel::Sound(c.id), asks);
            Self::clip_menu(&r, asks, true);
            if let Some(why) = self.sound.problem(c) {
                r.on_hover_text(why);
            }
            if on {
                self.fades(ui, rect, c, asks);
            }
        }
    }

    /// The sound as it will be heard, with its fades and loudness.
    fn wave(&self, ui: &egui::Ui, rect: Rect, shown: Rect, c: &SoundClip, s: &audio::Sound, color: Color32) {
        if shown.width() < 2.0 {
            return;
        }
        let rate = s.peaks.sample_rate as f32;
        let whole = s.peaks.secs() as f32;
        let (mid, half) = (shown.center().y, shown.height() * 0.5);
        let dot = 1.0 / ui.ctx().pixels_per_point();
        let step = dot.max(1.0);
        let mut mesh = egui::Mesh::default();
        let mut x = shown.left();
        while x < shown.right() {
            let t = (x - rect.left()) / self.axis.px;
            let mut at = c.trim + t;
            if c.looping && whole > 0.05 {
                at %= whole;
            }
            let a = (at.max(0.0) * rate) as usize;
            let b = a + ((step / self.axis.px * rate) as usize).max(1);
            if at < whole {
                let (l, r) = (s.peaks.range(&s.pcm, 0, a, b), s.peaks.range(&s.pcm, 1, a, b));
                let loud = l.max.max(-l.min).max(r.max).max(-r.min) * c.gain_at(t);
                let h = (loud.min(1.0) * half).max(0.5);
                mesh.add_colored_rect(Rect::from_min_max(pos2(x, mid - h), pos2(x + step, mid + h)), color);
            }
            x += step;
        }
        ui.painter().add(mesh);
        if c.looping && whole > 0.05 {
            let mut t = whole - c.trim % whole;
            while t < c.secs && whole * self.axis.px > 6.0 {
                ui.painter().with_clip_rect(shown).vline(rect.left() + t * self.axis.px, shown.y_range(), Stroke::new(1.0, palette().text_weak));
                t += whole;
            }
        }
    }

    /// Handles at the ends of a selected sound's fades.
    fn fades(&self, ui: &egui::Ui, rect: Rect, c: &SoundClip, asks: &mut Vec<Ask>) {
        if rect.width() < 44.0 {
            return;
        }
        let ink = palette();
        let y = rect.top() + 14.0;
        let (a, b) = (rect.left() + c.fade_in * self.axis.px, rect.right() - c.fade_out * self.axis.px);
        for (end, x, corner) in [(End::Front, a, rect.left()), (End::Back, b, rect.right())] {
            let at = pos2(x.clamp(rect.left() + 12.0, rect.right() - 12.0), y);
            if (x - corner).abs() > 1.0 {
                ui.painter().line_segment([pos2(corner, rect.bottom()), pos2(x, y)], Stroke::new(1.0, ink.text));
            }
            let r = ui.interact(Rect::from_center_size(at, vec2(12.0, 12.0)), ui.scope_id().with(("fade", c.id, end == End::Front)), Sense::drag());
            ui.painter().circle(at, if r.hovered() { 4.5 } else { 3.5 }, ink.text, Stroke::new(1.0, ink.inset));
            if r.drag_started()
                && let Some(p) = ui.input(|i| i.pointer.press_origin())
            {
                asks.push(Ask::Take(Grab::Fade(c.id, end), p));
            }
            if !self.is_dragging(ui) {
                r.on_hover_text(if end == End::Front { "Fade in" } else { "Fade out" });
            }
        }
    }
}

fn join_menu(ui: &mut egui::Ui, i: usize, now: Join, asks: &mut Vec<Ask>) {
    let secs = if now.secs() > 0.0 { now.secs() } else { 1.0 };
    for j in [Join::Cut, Join::Crossfade(secs), Join::FadeBlack(secs), Join::FadeWhite(secs)] {
        if ui.selectable_label(std::mem::discriminant(&now) == std::mem::discriminant(&j), j.label()).clicked() {
            asks.push(Ask::Join(i, j));
            ui.close();
        }
    }
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t)
}

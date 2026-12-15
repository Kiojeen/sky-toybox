//! The sound as a picture: waveform or spectrogram with a time ruler, the selected part, the loop
//! and the playhead, and a strip of the whole sound below.

use super::deck::{Deck, Part};
use super::{length, time};
use crate::core::jobs::{Job, Jobs};
use egui::{Align2, Color32, ColorImage, CursorIcon, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use sky_audio::Player;
use sky_audio::dsp::analysis::{Spectrogram, spectrogram};
use sky_audio::{Sound, bank::Pcm};
use sky_ui::palette;
use sky_ui::theme::Type;
use std::sync::Arc;

pub const RULER: f32 = 20.0;
pub const OVERVIEW: f32 = 36.0;
/// How near the pointer has to be to an edge of the selection to take hold of it, in points.
const GRIP: f32 = 5.0;
/// Columns of a spectrogram. More than a wide window has, so a little zoom stays sharp.
const COLUMNS: usize = 2048;
const ROWS: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Waveform,
    Spectrogram,
}

/// The visible part of the sound, in frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    start: f64,
    /// 0 shows everything.
    span: f64,
}

impl View {
    /// First frame and number of frames on screen.
    pub fn of(self, frames: f64) -> (f64, f64) {
        if self.span <= 0.0 || self.span >= frames { (0.0, frames.max(1.0)) } else { (self.start.clamp(0.0, frames - self.span), self.span) }
    }

    pub fn is_whole(self, frames: f64) -> bool {
        self.of(frames).1 >= frames
    }

    /// Below 1 zooms in. `anchor` stays where it is on screen; `None` is the middle.
    pub fn zoom(&mut self, factor: f64, anchor: Option<f64>, frames: f64) {
        let (start, span) = self.of(frames);
        let new = (span * factor).clamp(32f64.min(frames), frames.max(1.0));
        let anchor = anchor.unwrap_or(start + span / 2.0);
        self.start = (anchor - (anchor - start) / span * new).clamp(0.0, (frames - new).max(0.0));
        self.span = if new >= frames { 0.0 } else { new };
    }

    pub fn pan(&mut self, by: f64, frames: f64) {
        let (start, span) = self.of(frames);
        if span < frames {
            *self = Self { start: (start + by).clamp(0.0, frames - span), span };
        }
    }

    /// Fills the view with `part`, with a little room on both sides.
    pub fn show(&mut self, part: Part, frames: f64) {
        let room = (part.1 - part.0) * 0.04;
        let (a, b) = ((part.0 - room).max(0.0), (part.1 + room).min(frames));
        *self = if b - a >= frames { Self::default() } else { Self { start: a, span: (b - a).max(32.0) } };
    }
}

/// Frames on screen against points.
#[derive(Clone, Copy)]
struct Scale {
    view: (f64, f64),
    rect: Rect,
}

impl Scale {
    fn frame(&self, x: f32) -> f64 {
        self.view.0 + f64::from((x - self.rect.left()) / self.rect.width().max(1.0)) * self.view.1
    }

    fn x(&self, frame: f64) -> f32 {
        self.rect.left() + ((frame - self.view.0) / self.view.1) as f32 * self.rect.width()
    }

    /// Where `part` is on screen, if any of it is.
    fn span(&self, part: Part) -> Option<Rect> {
        let (a, b) = (self.x(part.0).max(self.rect.left()), self.x(part.1).min(self.rect.right()));
        (b > a).then(|| Rect::from_x_y_ranges(a..=b, self.rect.y_range()))
    }
}

/// What a drag does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Selects from here to the pointer.
    Select { from: f64 },
    /// Moves the playhead.
    Scrub,
}

/// What a drawn waveform depends on.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    serial: u64,
    view: (f64, f64),
    rect: Rect,
    ink: [Color32; 2],
}

struct Picture {
    serial: u64,
    /// The part of the sound it shows.
    part: (f64, f64),
    colours: [Color32; 3],
    texture: egui::TextureHandle,
}

#[derive(Default)]
pub struct Wave {
    pub look: Look,
    pub view: View,
    drag: Option<Drag>,
    /// The playhead was on screen a frame ago, so the view follows when it runs out of it.
    in_view: bool,
    drawn: Option<(Key, Vec<Shape>)>,
    strip: Option<(Key, Vec<Shape>)>,
    picture: Option<Picture>,
    #[allow(clippy::type_complexity)]
    painting: Option<(u64, (f64, f64), Job<Spectrogram>)>,
    jobs: Jobs,
    /// The view of the last frame and when it last moved.
    rested: ((f64, f64), f64),
    serial: u64,
}

impl Wave {
    /// Starts over with the whole sound when another one is open.
    pub fn follow(&mut self, deck: &Deck, frames: f64) {
        if self.serial != deck.serial {
            let fresh = deck.open.as_ref().is_none_or(|o| o.changes == 0 && o.history() == [None, None]);
            if fresh || self.view.span > frames {
                self.view = View::default();
            }
            self.serial = deck.serial;
            self.drag = None;
        }
    }

    /// The ruler and the large picture.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: Rect, deck: &mut Deck, player: &Player, looping: bool, dimmed: bool) {
        let Some(o) = &deck.open else { return };
        let p = palette();
        let (sound, frames, rate) = (Arc::clone(&o.sound), o.frames(), o.rate());
        let loop_points = o.loop_points();
        let playing = player.sound.is_playing();
        let head = player.sound.position().clamp(0.0, frames);

        let ruler = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + RULER));
        let body = Rect::from_min_max(pos2(rect.left(), ruler.bottom()), rect.max);
        let resp = ui.interact(rect, ui.scope_id().with("wave"), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Waveform"));
        self.steer(ui, &resp, ruler, body, deck, player, frames);
        self.chase(playing && self.drag.is_none(), head, frames);

        let view = self.view.of(frames);
        let at = Scale { view, rect: body };
        let paint = ui.painter_at(rect);
        paint.rect_filled(ruler, 0.0, p.region);
        paint.rect_filled(body, 0.0, p.inset);
        let step = ticks(&paint, &at, ruler, view.1 / rate, rate);

        if let Some(r) = deck.part.and_then(|part| at.span(part)) {
            paint.rect_filled(r, 0.0, p.select_bg.gamma_multiply(0.55));
        }
        match self.look {
            Look::Waveform => {
                let ink = if dimmed { [p.text_weak.gamma_multiply(0.45), p.text_weak] } else { [p.accent.gamma_multiply(0.5), p.accent] };
                let key = Key { serial: self.serial, view, rect: body, ink };
                let shapes = cached(&mut self.drawn, key, || draw(&sound, body, view, ink, true, ui.pixels_per_point()));
                paint.extend(shapes.iter().cloned());
                let gain = height_gain(&sound);
                if gain > 1.05 {
                    paint.text(body.right_top() + vec2(-8.0, 6.0), Align2::RIGHT_TOP, format!("Drawn {gain:.0} times taller"), Type::Caption.font(), p.text_weak);
                }
                if sound.peaks.channels > 1 && body.height() > 90.0 {
                    for (c, name) in ["L", "R"].into_iter().enumerate() {
                        let y = body.top() + body.height() * 0.5 * c as f32 + 5.0;
                        paint.text(pos2(body.left() + 8.0, y), Align2::LEFT_TOP, name, Type::Caption.font(), p.text_weak);
                    }
                }
            }
            Look::Spectrogram => self.heat(ui, &paint, body, view, &sound),
        }
        if let Some(part) = deck.part {
            if self.look == Look::Spectrogram && let Some(r) = at.span(part) {
                paint.rect_filled(r, 0.0, p.accent.gamma_multiply(0.16));
            }
            for x in [at.x(part.0), at.x(part.1)] {
                if body.x_range().contains(x) {
                    paint.vline(x, rect.y_range(), Stroke::new(1.0, p.accent));
                }
            }
        }
        if let Some(points) = loop_points {
            for (x, name, side) in [(at.x(points.0), "Loop start", Align2::LEFT_BOTTOM), (at.x(points.1), "Loop end", Align2::RIGHT_BOTTOM)] {
                if body.x_range().contains(x) {
                    paint.extend(Shape::dashed_line(&[pos2(x, body.top()), pos2(x, body.bottom())], Stroke::new(1.0, p.text_weak), 3.0, 4.0));
                    let off = if side == Align2::LEFT_BOTTOM { 4.0 } else { -4.0 };
                    paint.text(pos2(x + off, body.bottom() - 4.0), side, name, Type::Caption.font(), p.text_weak);
                }
            }
        }
        // Where it goes round, along the foot of the ruler.
        if looping && let Some(r) = at.span(deck.part.or(loop_points).unwrap_or((0.0, frames))) {
            paint.rect_filled(Rect::from_x_y_ranges(r.x_range(), ruler.bottom() - 3.0..=ruler.bottom()), 0.0, p.accent);
        }
        paint.hline(rect.x_range(), ruler.bottom() - 0.5, Stroke::new(1.0, p.hairline));

        let x = at.x(head);
        if rect.x_range().expand(6.0).contains(x) {
            paint.vline(x, ruler.center().y..=body.bottom(), Stroke::new(1.0, p.text));
            let top = ruler.center().y - 5.0;
            paint.add(Shape::convex_polygon(vec![pos2(x - 5.0, top), pos2(x + 5.0, top), pos2(x, top + 8.0)], p.text, Stroke::NONE));
        }
        if let Some(h) = resp.hover_pos().filter(|h| body.contains(*h))
            && self.drag.is_none()
        {
            let f = at.frame(h.x).clamp(0.0, frames);
            paint.vline(h.x, body.y_range(), Stroke::new(1.0, p.text_weak.gamma_multiply(0.5)));
            let left = h.x + 70.0 < body.right();
            let (a, x) = if left { (Align2::LEFT_TOP, h.x + 5.0) } else { (Align2::RIGHT_TOP, h.x - 5.0) };
            paint.text(pos2(x, body.top() + 6.0), a, time(f / rate, if step < 0.1 { 3 } else { 2 }), Type::Caption.font(), p.text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn steer(&mut self, ui: &egui::Ui, resp: &egui::Response, ruler: Rect, body: Rect, deck: &mut Deck, player: &Player, frames: f64) {
        let at = Scale { view: self.view.of(frames), rect: body };
        let width = f64::from(body.width().max(1.0));
        if let Some(h) = resp.hover_pos() {
            let (scroll, pinch, mods) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers));
            let along = if mods.shift && scroll.x == 0.0 { scroll.y } else { scroll.x };
            if along != 0.0 {
                self.view.pan(-f64::from(along) / width * at.view.1, frames);
            } else if scroll.y != 0.0 && !mods.shift {
                self.view.zoom(0.9f64.powf(f64::from(scroll.y) / 24.0), Some(at.frame(h.x)), frames);
            }
            if pinch != 1.0 {
                self.view.zoom(1.0 / f64::from(pinch), Some(at.frame(h.x)), frames);
            }
        }
        if resp.dragged_by(PointerButton::Middle) {
            self.view.pan(-f64::from(resp.drag_delta().x) / width * at.view.1, frames);
            ui.set_cursor_icon(CursorIcon::Grabbing);
        }
        let at = Scale { view: self.view.of(frames), rect: body };
        // An edge of the selection near `x`: the other edge stays.
        let grip = |x: f32, part: Option<Part>| {
            let (a, b) = part?;
            let (da, db) = ((at.x(a) - x).abs(), (at.x(b) - x).abs());
            (da.min(db) <= GRIP).then_some(if da < db { b } else { a })
        };
        let press = ui.input(|i| i.pointer.press_origin());
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(h) = press.or(resp.interact_pointer_pos())
        {
            let f = at.frame(h.x).clamp(0.0, frames);
            let shift = ui.input(|i| i.modifiers.shift);
            self.drag = Some(if ruler.contains(h) {
                Drag::Scrub
            } else if let Some(stay) = grip(h.x, deck.part) {
                Drag::Select { from: stay }
            } else if let (true, Some((a, b))) = (shift, deck.part) {
                Drag::Select { from: if (f - a).abs() < (f - b).abs() { b } else { a } }
            } else {
                Drag::Select { from: f }
            });
        }
        if let (Some(drag), Some(h)) = (self.drag, resp.interact_pointer_pos()) {
            let f = at.frame(h.x).clamp(0.0, frames);
            match drag {
                Drag::Scrub => player.sound.seek(f),
                Drag::Select { from } => {
                    deck.part = Some((from.min(f), from.max(f)));
                    ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
            }
            // Dragging past an edge brings more of the sound in.
            let over = (h.x - body.right()).max(0.0) - (body.left() - h.x).max(0.0);
            if over != 0.0 && !self.view.is_whole(frames) {
                self.view.pan(f64::from(over.clamp(-60.0, 60.0)) / width * at.view.1 * 0.1, frames);
                ui.ctx().request_repaint();
            }
            if resp.drag_stopped() {
                self.drag = None;
                if let (Drag::Select { .. }, Some((a, b))) = (drag, deck.part) {
                    if at.x(b) - at.x(a) < 3.0 || b - a < 1.0 {
                        deck.part = None;
                    }
                    player.sound.seek(a);
                }
            }
        } else if let Some(h) = resp.hover_pos().filter(|h| body.contains(*h))
            && grip(h.x, deck.part).is_some()
        {
            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if resp.double_clicked() {
            deck.part = Some((at.view.0, at.view.0 + at.view.1));
            player.sound.seek(at.view.0);
        } else if resp.clicked()
            && let Some(h) = resp.interact_pointer_pos()
        {
            let f = at.frame(h.x).clamp(0.0, frames);
            match deck.part {
                Some((a, b)) if ui.input(|i| i.modifiers.shift) => deck.part = Some((a.min(f), b.max(f))),
                // Inside the selection, or on the ruler, it stays: only the playhead moves.
                Some((a, b)) if !(a..=b).contains(&f) && body.contains(h) => deck.part = None,
                _ => {}
            }
            player.sound.seek(f);
        }
    }

    /// Turns the page when the playhead leaves the view, unless the user looked elsewhere.
    fn chase(&mut self, playing: bool, head: f64, frames: f64) {
        let (start, span) = self.view.of(frames);
        let inside = (start..=start + span).contains(&head);
        if playing && !inside && self.in_view {
            self.view = View { start: (head - span * 0.05).clamp(0.0, (frames - span).max(0.0)), span };
            self.in_view = true;
        } else {
            self.in_view = inside;
        }
    }

    /// The whole sound, small. Drag to move the view, click to go there.
    pub fn strip(&mut self, ui: &mut egui::Ui, rect: Rect, deck: &Deck, player: &Player) {
        let Some(o) = &deck.open else { return };
        let p = palette();
        let frames = o.frames();
        let resp = ui.interact(rect, ui.scope_id().with("strip"), Sense::click_and_drag());
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 0.0, p.inset);
        let whole = (0.0, frames.max(1.0));
        let at = Scale { view: whole, rect };
        if let Some(r) = deck.part.and_then(|part| at.span(part)) {
            paint.rect_filled(r, 0.0, p.select_bg.gamma_multiply(0.55));
        }
        let ink = [p.text_weak.gamma_multiply(0.45), p.text_weak.gamma_multiply(0.8)];
        let key = Key { serial: self.serial, view: whole, rect, ink };
        let shapes = cached(&mut self.strip, key, || draw(&o.sound, rect.shrink2(vec2(0.0, 3.0)), whole, ink, false, ui.pixels_per_point()));
        paint.extend(shapes.iter().cloned());
        let view = self.view.of(frames);
        if !self.view.is_whole(frames) {
            let (a, b) = (at.x(view.0), at.x(view.0 + view.1));
            let window = Rect::from_x_y_ranges(a..=b.max(a + 4.0), rect.y_range());
            for side in [Rect::from_min_max(rect.min, window.left_bottom()), Rect::from_min_max(window.right_top(), rect.max)] {
                paint.rect_filled(side, 0.0, p.region.gamma_multiply(0.6));
            }
            paint.rect_stroke(window, 2.0, Stroke::new(1.0, p.text_weak), egui::StrokeKind::Inside);
        }
        paint.vline(at.x(player.sound.position().clamp(0.0, frames)), rect.y_range(), Stroke::new(1.0, p.text));
        if let Some(h) = resp.interact_pointer_pos().filter(|_| resp.dragged_by(PointerButton::Primary) || resp.clicked()) {
            let f = at.frame(h.x).clamp(0.0, frames);
            if view.1 < frames {
                self.view = View { start: (f - view.1 / 2.0).clamp(0.0, frames - view.1), span: view.1 };
                self.in_view = false;
            } else {
                player.sound.seek(f);
            }
        }
        resp.on_hover_text(if view.1 < frames { "The whole sound. Drag to move the view" } else { "The whole sound. Click to play from there" });
    }

    // ---- spectrogram ----

    fn heat(&mut self, ui: &egui::Ui, paint: &Painter, body: Rect, view: (f64, f64), sound: &Arc<Sound>) {
        let p = palette();
        let colours = [p.inset, p.accent, p.text];
        let frames = sound.pcm.frames() as f64;
        if let Some((serial, part, job)) = &self.painting
            && let Some(done) = job.poll()
        {
            if let Ok(s) = done {
                let image = heat_image(&s, colours);
                let texture = ui.ctx().load_texture("spectrogram", image, egui::TextureOptions::LINEAR);
                self.picture = Some(Picture { serial: *serial, part: *part, colours, texture });
            }
            self.painting = None;
        }
        let now = ui.input(|i| i.time);
        if self.rested.0 != view {
            self.rested = (view, now);
        }
        let have = self.picture.as_ref().filter(|k| k.serial == self.serial && k.colours == colours);
        // Zoomed in far enough for the columns to show, it is made again for what is on screen.
        let coarse = have.is_some_and(|k| {
            let covers = k.part.0 <= view.0 + 1.0 && k.part.0 + k.part.1 >= view.0 + view.1 - 1.0;
            !covers || (k.part.1 > view.1 * 1.01 && view.1 / k.part.1 * COLUMNS as f64 <= f64::from(body.width()) * 0.5)
        });
        const REST: f64 = 0.15;
        let rested = now - self.rested.1 >= REST;
        if coarse && !rested {
            ui.ctx().request_repaint_after_secs(REST as f32);
        }
        if self.painting.is_none() && (have.is_none() || coarse && rested) {
            let part = if have.is_none() { (0.0, frames) } else { view };
            let sound = Arc::clone(sound);
            let job = Job::start(&mut self.jobs, ui.ctx(), "Drawing a spectrogram", move |_| {
                let (a, b) = (part.0 as usize, (part.0 + part.1).ceil() as usize);
                let cut: Pcm = sound.pcm.slice(a, b.min(sound.pcm.frames()));
                Ok(spectrogram(&cut, COLUMNS.min(cut.frames().max(1)), ROWS))
            });
            self.painting = Some((self.serial, part, job));
        }
        let Some(k) = self.picture.as_ref().filter(|k| k.serial == self.serial) else {
            paint.text(body.center(), Align2::CENTER_CENTER, "Drawing the spectrogram", Type::Body.font(), p.text_weak);
            return;
        };
        let u = |f: f64| ((f - k.part.0) / k.part.1) as f32;
        // The picture may cover less than the view for a moment after zooming out.
        let at = Scale { view, rect: body };
        if let Some(r) = at.span((k.part.0, k.part.0 + k.part.1)) {
            let uv = Rect::from_min_max(pos2(u(at.frame(r.left())), 0.0), pos2(u(at.frame(r.right())), 1.0));
            paint.image(k.texture.id(), r, uv, Color32::WHITE);
        }
        let top = f32::max(sound.pcm.sample_rate as f32 / 2.0, 60.0);
        for (hz, name) in [(100.0f32, "100 Hz"), (1000.0, "1 kHz"), (10_000.0, "10 kHz")] {
            if hz < top {
                let y = body.bottom() - (hz / 30.0).ln() / (top / 30.0).ln() * body.height();
                paint.hline(body.left()..=body.left() + 6.0, y, Stroke::new(1.0, p.text_weak));
                paint.text(pos2(body.left() + 10.0, y), Align2::LEFT_CENTER, name, Type::Caption.font(), p.text);
            }
        }
    }
}

/// The shapes drawn last time if nothing about them changed.
fn cached(slot: &mut Option<(Key, Vec<Shape>)>, key: Key, make: impl FnOnce() -> Vec<Shape>) -> &[Shape] {
    if slot.as_ref().is_none_or(|(k, _)| *k != key) {
        *slot = Some((key, make()));
    }
    slot.as_ref().map_or(&[], |(_, s)| s)
}

/// Quiet sounds are drawn taller so that their shape shows.
fn height_gain(s: &Sound) -> f32 {
    let g = (0.9 / s.peaks.peak().max(1e-4)).clamp(1.0, 16.0);
    if g < 1.5 { 1.0 } else { g.floor() }
}

/// Highest and lowest sample of every column in `ink[0]`, the mean level in `ink[1]`. Zoomed in so
/// far that samples are wider than a column, a line through them.
fn draw(sound: &Sound, rect: Rect, view: (f64, f64), ink: [Color32; 2], split: bool, ppp: f32) -> Vec<Shape> {
    let (pcm, peaks) = (&sound.pcm, &sound.peaks);
    let lanes = if split { peaks.channels.max(1) } else { 1 };
    let gain = height_gain(sound);
    let lane_h = rect.height() / lanes as f32;
    let columns = (rect.width() * ppp).round().max(1.0) as usize;
    let step = rect.width() / columns as f32;
    let per = view.1 / columns as f64;
    let mut out = Vec::new();
    let mut mesh = egui::Mesh::default();
    for lane in 0..lanes {
        let top = rect.top() + lane_h * lane as f32;
        let mid = (top + lane_h * 0.5).round();
        let amp = lane_h * 0.5 - if split { 6.0 } else { 0.0 };
        let y = |v: f32| mid - (v * gain).clamp(-1.0, 1.0) * amp;
        if split {
            let line = palette().hairline;
            out.push(Shape::hline(rect.x_range(), mid, Stroke::new(1.0, line)));
            if lane > 0 {
                out.push(Shape::hline(rect.x_range(), top, Stroke::new(1.0, line)));
            }
        }
        if per < 1.5 {
            let ch = usize::from(pcm.channels.max(1));
            let (a, b) = (view.0.floor().max(0.0) as usize, ((view.0 + view.1).ceil() as usize + 1).min(pcm.frames()));
            let x = |f: usize| rect.left() + ((f as f64 - view.0) / view.1) as f32 * rect.width();
            let points: Vec<Pos2> = (a..b).map(|f| pos2(x(f), y(pcm.samples[f * ch + lane.min(ch - 1)]))).collect();
            if per < 0.15 {
                out.extend(points.iter().map(|&c| Shape::circle_filled(c, 2.0, ink[1])));
            }
            out.push(Shape::line(points, Stroke::new(1.25, ink[1])));
            continue;
        }
        for i in 0..columns {
            let a = view.0 + i as f64 * per;
            let mut s = peaks.range(pcm, lane, a.max(0.0) as usize, (a + per).ceil() as usize);
            if !split && peaks.channels > 1 {
                let r = peaks.range(pcm, 1, a.max(0.0) as usize, (a + per).ceil() as usize);
                s.min = s.min.min(r.min);
                s.max = s.max.max(r.max);
                s.rms = s.rms.max(r.rms);
            }
            let x0 = rect.left() + i as f32 * step;
            let mut bar = |hi: f32, lo: f32, c: Color32| mesh.add_colored_rect(Rect::from_min_max(pos2(x0, y(hi) - 0.5), pos2(x0 + step, y(lo) + 0.5)), c);
            bar(s.max, s.min, ink[0]);
            let body = s.rms.min(s.max).min(-s.min);
            if body > 0.0 {
                bar(body, -body, ink[1]);
            }
        }
    }
    if !mesh.is_empty() {
        out.push(Shape::mesh(mesh));
    }
    out
}

/// Marks and times along the ruler, with faint lines through the picture. Returns the seconds
/// between marks.
fn ticks(paint: &Painter, at: &Scale, ruler: Rect, secs: f64, rate: f64) -> f64 {
    const STEPS: [f64; 19] = [0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0];
    let p = palette();
    let per_point = secs / f64::from(at.rect.width().max(1.0));
    let step = STEPS.into_iter().find(|s| s / per_point >= 84.0).unwrap_or(600.0);
    let digits = if step >= 1.0 { 0 } else { (-step.log10()).ceil() as usize };
    let first = (at.view.0 / rate / step).floor() as i64;
    for i in first.. {
        let t = i as f64 * step;
        let x = at.x(t * rate);
        if x > at.rect.right() {
            break;
        }
        for k in 1..5 {
            let x = at.x((t + step * f64::from(k) / 5.0) * rate);
            paint.vline(x, ruler.bottom() - 3.0..=ruler.bottom(), Stroke::new(1.0, p.hairline));
        }
        paint.vline(x, ruler.bottom() - 7.0..=ruler.bottom(), Stroke::new(1.0, p.text_weak.gamma_multiply(0.7)));
        if i > 0 {
            paint.vline(x, at.rect.y_range(), Stroke::new(1.0, p.hairline.gamma_multiply(0.5)));
        }
        let label = paint.layout_no_wrap(time(t, digits), Type::Caption.font(), p.text_weak);
        // A time cut off at the edge would read as another one.
        if x >= ruler.left() && x + 4.0 + label.size().x <= ruler.right() {
            paint.galley(pos2(x + 4.0, ruler.top() + 8.0 - label.size().y * 0.5), label, p.text_weak);
        }
    }
    step
}

/// Quiet to loud from the background over the accent to the text colour, so it belongs to the
/// theme. Squared, since most of a sound sits in the lower half of the range.
fn heat_image(s: &Spectrogram, [low, mid, high]: [Color32; 3]) -> ColorImage {
    let table: Vec<Color32> = (0..256)
        .map(|i| {
            let v = i as f32 / 255.0;
            let v = v * v;
            if v < 0.6 { low.lerp_to_gamma(mid, v / 0.6) } else { mid.lerp_to_gamma(high, (v - 0.6) / 0.4) }
        })
        .collect();
    ColorImage::new([s.width, s.height], s.data.iter().map(|v| table[(v * 255.0) as usize & 255]).collect())
}

/// The selection in words, for the transport.
pub fn part_text(part: Part, rate: f64) -> String {
    format!("{} to {}, {}", time(part.0 / rate, 2), time(part.1 / rate, 2), length((part.1 - part.0) / rate))
}

impl Wave {
    /// A spectrogram is still being worked out.
    #[cfg(test)]
    pub fn is_drawing(&self) -> bool {
        self.painting.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_stays_on_the_sound() {
        let mut v = View::default();
        assert_eq!(v.of(1000.0), (0.0, 1000.0));
        v.zoom(0.5, Some(1000.0), 1000.0);
        assert_eq!(v.of(1000.0), (500.0, 500.0), "the anchor stays put");
        v.pan(900.0, 1000.0);
        assert_eq!(v.of(1000.0), (500.0, 500.0));
        v.pan(-100.0, 1000.0);
        assert_eq!(v.of(1000.0), (400.0, 500.0));
        v.zoom(1e-9, None, 1000.0);
        assert_eq!(v.of(1000.0).1, 32.0);
        v.zoom(1e9, None, 1000.0);
        assert!(v.is_whole(1000.0));
        v.show((100.0, 200.0), 1000.0);
        assert_eq!(v.of(1000.0), (96.0, 108.0));
        // Sounds shorter than the closest zoom.
        let mut v = View::default();
        v.zoom(0.5, None, 10.0);
        assert!(v.is_whole(10.0));
        v.zoom(0.5, None, 0.0);
        assert_eq!(v.of(0.0), (0.0, 1.0));
    }

    #[test]
    fn heat_runs_over_the_palette() {
        let c = [Color32::BLACK, Color32::from_rgb(90, 150, 210), Color32::WHITE];
        let s = Spectrogram { width: 3, height: 1, data: vec![0.0, 0.775, 1.0] };
        let i = heat_image(&s, c);
        assert_eq!((i.pixels[0], i.pixels[2]), (c[0], c[2]));
        assert!(i.pixels[1].b().abs_diff(210) < 6, "{:?}", i.pixels[1]);
    }
}

//! The timeline: the notes of every layer under one ruler, and the tools that edit those of the
//! selected one.
//!
//! The highest key is on top, as on a stave. Instruments that cannot hold a note show the shape
//! of its key; the others show how long it is held.

use super::pad::{glyph, glyph_filled};
use super::{Room, layer_colour, part};
use crate::core::Cx;
use egui::{Align, Align2, Color32, CursorIcon, Layout, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2};
use music::sheet::{FULL, Grid, Picked, Place, round_to};
use music::{BEAT, Note, Pad};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle};
use ui::palette;
use ui::theme::{Type, space};

const TOOLS: f32 = 34.0;
const RULER: f32 = 22.0;
/// Width of the key shapes beside the rows.
const GUTTER: f32 = 34.0;
/// Points per beat, least and most.
const ZOOM: (f32, f32) = (1.5, 420.0);
/// Height of a row of notes, least and most.
const ROW: (f32, f32) = (7.0, 26.0);
/// Room before the first tick, so that its notes and the position are seen whole.
const LEAD: f32 = 12.0;
/// How near its end a note is taken hold of to change its length, in points.
const HANDLE: f32 = 6.0;
/// Seconds a note sounds when it is drawn or moved.
const TASTE: f32 = 0.3;
/// Longest note that still shows while its start is out of sight.
const REACH: u32 = 16 * BEAT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Draw,
    Erase,
}

/// What the pointer holds.
enum Held {
    Move { gesture: u64, from: Pos2, note: Note, picked: Picked },
    Stretch { gesture: u64, from: Pos2, note: Note, picked: Picked },
    Draw { gesture: u64, start: u32, key: u8 },
    Erase { gesture: u64, gone: Picked, last: Pos2 },
    /// A frame around notes, from a tick and a height.
    Frame { tick: f64, y: f32, before: Picked },
    /// The position, taken by its marker and dragged along.
    Scrub,
    /// The stretch to go round in, from the end that stays.
    Round { anchor: f64, from: Pos2, began: bool },
}

pub struct Roll {
    pub tool: Tool,
    /// Points per beat.
    px: f32,
    /// The tick at the left edge, below 0 for the room before the first.
    left: f64,
    /// What to show in the next frame: the beginning, or all of it.
    show: Option<bool>,
    held: Option<Held>,
    /// The notes' part of the panel.
    pub area: Rect,
    row: f32,
    /// The position was in sight a frame ago.
    saw: bool,
    /// A key that sounds because its note was touched, and for how long still.
    taste: Option<(u8, f32)>,
    /// Where the menu was opened.
    menu_at: Option<(u32, u8)>,
}

impl Default for Roll {
    fn default() -> Self {
        Self { tool: Tool::Select, px: 48.0, left: 0.0, show: Some(false), held: None, area: Rect::ZERO, row: 12.0, saw: true, taste: None, menu_at: None }
    }
}

impl Roll {
    /// Shows the beginning of a sheet that was opened.
    pub fn fit(&mut self) {
        self.show = Some(false);
        self.held = None;
    }

    pub fn whole(&mut self) {
        self.show = Some(true);
    }

    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    pub fn x(&self, tick: f64) -> f32 {
        self.area.left() + ((tick - self.left) / f64::from(BEAT)) as f32 * self.px
    }

    fn tick(&self, x: f32) -> f64 {
        self.left + f64::from((x - self.area.left()) / self.px) * f64::from(BEAT)
    }

    /// Where a row lies.
    fn band(&self, key: u8, keys: usize) -> Rect {
        let up = keys.saturating_sub(1 + usize::from(key)) as f32;
        Rect::from_min_size(pos2(self.area.left(), self.area.top() + up * self.row), vec2(self.area.width(), self.row))
    }

    fn key(&self, y: f32, keys: usize) -> u8 {
        let up = ((y - self.area.top()) / self.row).floor().clamp(0.0, keys as f32 - 1.0) as usize;
        (keys - 1 - up) as u8
    }

    /// What a note covers. Those that cannot be held are a shape on their tick.
    pub fn place(&self, n: &Note, keys: usize, holds: bool) -> Rect {
        let band = self.band(n.key, keys);
        let x = self.x(f64::from(n.start));
        if holds {
            let end = self.x(f64::from(n.end()));
            Rect::from_x_y_ranges(x..=end.max(x + 4.0), band.y_range()).shrink2(vec2(0.5, (self.row * 0.08).min(1.5)))
        } else {
            Rect::from_center_size(pos2(x, band.center().y), vec2(self.row.max(9.0), self.row))
        }
    }

    pub fn zoom(&mut self, by: f32, x: Option<f32>) {
        let x = x.unwrap_or(self.area.center().x);
        let at = self.tick(x);
        self.px = (self.px * by).clamp(ZOOM.0, ZOOM.1);
        self.left = (at - f64::from((x - self.area.left()) / self.px) * f64::from(BEAT)).max(self.first());
        self.show = None;
    }

    /// Scrolls, zooms and follows the position.
    fn look(&mut self, ui: &egui::Ui, sheet: &music::Sheet, at: f64, playing: bool) {
        let (bar, whole) = (f64::from(sheet.bar()), f64::from(sheet.whole()));
        let wide = self.area.width().max(40.0);
        if let Some(all) = self.show.take() {
            let bars = if all { (whole / bar).max(4.0) } else { (whole / bar).clamp(4.0, 8.0) };
            let beats = bars * bar / f64::from(BEAT);
            self.px = ((wide - LEAD - 14.0) / beats as f32).clamp(ZOOM.0, if all { 96.0 } else { ZOOM.1 });
            self.left = self.first();
        }
        let over = self.area.with_min_y(self.area.top() - RULER);
        if ui.rect_contains_pointer(over) {
            let (zoom, scroll, pan, pointer) = ui.input(|i| {
                let pan = if i.pointer.button_down(PointerButton::Middle) { i.pointer.delta().x } else { 0.0 };
                (i.zoom_delta(), i.smooth_scroll_delta(), pan, i.pointer.hover_pos())
            });
            if zoom != 1.0 {
                self.zoom(zoom, pointer.map(|p| p.x));
            }
            let by = scroll.x + scroll.y + pan;
            if by != 0.0 {
                self.left -= f64::from(by / self.px) * f64::from(BEAT);
            }
        }
        let x = self.x(at);
        let seen = self.area.x_range().contains(x);
        if playing && at >= 0.0 && !seen && self.saw && self.held.is_none() {
            self.left = at - f64::from(wide / self.px * 0.06) * f64::from(BEAT);
        }
        self.saw = self.area.x_range().contains(self.x(at)) || !playing;
        let view = f64::from(wide / self.px) * f64::from(BEAT);
        // Room after the end to go on writing.
        self.left = self.left.clamp(self.first(), (whole.max(at) + 4.0 * bar - view * 0.5).max(0.0));
    }

    /// How far left the view goes.
    fn first(&self) -> f64 {
        -f64::from(LEAD / self.px) * f64::from(BEAT)
    }
}

/// What the timeline is drawn from, so that drawing needs nothing of the room.
struct View<'a> {
    sheet: &'a music::Sheet,
    layer: usize,
    pads: Vec<Pad>,
    holds: Vec<bool>,
    picked: &'a Picked,
    grid: u32,
    around: Option<(u32, u32)>,
    position: f64,
    recording: bool,
}

impl Room {
    pub fn timeline(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.spacing_mut().item_spacing.y = 0.0;
        // In a very narrow window the panels cover a part of the middle.
        let all = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let (tools, rest) = all.split_top_bottom_at_y(all.top() + TOOLS);
        let names = match all.width() {
            w if w < 200.0 => super::layers::TINY,
            w if w < 480.0 => (w * 0.42).clamp(super::layers::TINY, super::layers::NARROW),
            w if w < 760.0 => 222.0,
            _ => super::layers::WIDTH,
        };
        let (left, right) = rest.split_left_right_at_x(rest.left() + names);
        self.roll_tools(&mut part(ui, "tools", tools), cx);
        self.layers_column(&mut part(ui, "layers", left), cx, RULER);

        let p = palette();
        let ruler = Rect::from_min_max(pos2(right.left() + GUTTER, right.top()), pos2(right.right(), right.top() + RULER));
        let area = Rect::from_min_max(ruler.left_bottom(), right.max);
        let pad = self.pad_now();
        self.roll.area = area;
        self.roll.row = (area.height() / pad.keys() as f32).clamp(ROW.0, ROW.1 + if pad == Pad::Fifteen { 0.0 } else { 8.0 });
        let position = self.stand.position();
        let sheet = std::sync::Arc::clone(self.desk.sheet());
        self.roll.look(ui, &sheet, position, self.stand.is_playing());

        self.ruler(ui, ruler, &sheet);
        self.hands_on(ui, cx, area, &sheet);

        let sheet = std::sync::Arc::clone(self.desk.sheet());
        let view = View {
            sheet: &sheet,
            layer: self.desk.layer,
            pads: sheet.layers.iter().map(|l| self.stand.pad(&l.instrument)).collect(),
            holds: sheet.layers.iter().map(|l| self.stand.instrument(&l.instrument).is_some_and(|i| i.sustain)).collect(),
            picked: &self.desk.picked,
            grid: cx.prefs.music.grid.ticks(sheet.bar()),
            around: self.stand.around(&sheet).filter(|_| self.stand.round.is_some()),
            position,
            recording: self.stand.is_recording(),
        };
        self.roll.ground(ui, &view);
        self.roll.gutter(ui, &view, Rect::from_min_max(pos2(right.left(), area.top()), area.left_bottom()));
        self.roll.notes(ui, &view);
        if let super::stand::Mode::Recording(take) = &self.stand.mode {
            let ink = p.error();
            let painter = ui.painter_at(area);
            for n in take.notes(position) {
                self.roll.note(&painter, &n, view.pads[view.layer], view.holds[view.layer], ink, None);
            }
        }
        self.roll.heads(ui, &view, ruler);
        if sheet.count() == 0 && !self.stand.is_playing() && self.roll.held.is_none() && area.width() > 130.0 {
            let say = [("Nothing here yet", Type::Strong, p.text), (if area.width() > 300.0 { "Press Record (R) and play on the pad, or take the pencil (B) and put notes into the grid." } else { "Record with R, or draw with B" }, Type::Body, p.text_weak)];
            let room = (area.width() - 2.0 * space::L).max(60.0);
            let laid: Vec<_> = say.into_iter().map(|(t, ty, ink)| (ui.painter().layout(t.to_owned(), ty.font(), ink, room), ink)).collect();
            let tall: f32 = laid.iter().map(|g| g.0.size().y + 4.0).sum();
            let wide = laid.iter().map(|g| g.0.size().x).fold(0.0, f32::max);
            let mut y = area.center().y - tall * 0.5;
            ui.painter().rect_filled(Rect::from_center_size(area.center(), vec2(wide + 24.0, tall + 16.0)), 6.0, p.region);
            for (g, ink) in laid {
                let at = pos2(area.center().x - g.size().x * 0.5, y);
                y += g.size().y + 4.0;
                ui.painter().galley(at, g, ink);
            }
        }
        ui.painter().vline(left.right(), rest.y_range(), Stroke::new(1.0, p.hairline));
        ui.painter().hline(all.x_range(), tools.bottom() - 0.5, Stroke::new(1.0, p.hairline));
    }

    /// Ends the sound of a note that was touched.
    pub fn work_taste(&mut self, dt: f32) {
        let Some((key, left)) = &mut self.roll.taste else { return };
        *left -= dt;
        if *left <= 0.0 {
            if let Some(b) = &self.stand.band {
                b.hands().release(*key);
            }
            self.roll.taste = None;
        }
    }

    /// Lets a note be heard while it is put somewhere. Not over the sheet itself.
    fn taste(&mut self, key: u8, loud: u8) {
        if self.stand.is_playing() || self.is_held(usize::from(key)) {
            return;
        }
        let Some(b) = &self.stand.band else { return };
        if let Some((old, _)) = self.roll.taste.take() {
            b.hands().release(old);
        }
        b.hands().press(key, loud);
        self.roll.taste = Some((key, TASTE));
        self.pad.flash(key);
    }

    // ---- the tools above ----

    fn roll_tools(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let rect = ui.max_rect().shrink2(vec2(space::S, 0.0));
        let wide = rect.width();
        let mut l = ui.new_child(UiBuilder::new().id_salt("row").max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut l;
        ui.spacing_mut().item_spacing.x = 2.0;
        for (t, icon, tip) in [
            (Tool::Select, Icon::Select, "Select and move notes (V). Drag a frame around several, double-click to add or remove one"),
            (Tool::Draw, Icon::Pencil, "Draw notes (B)"),
            (Tool::Erase, Icon::Eraser, "Erase notes (E)"),
        ] {
            if icon_toggle(ui, self.roll.tool == t, icon, tip).clicked() {
                self.roll.tool = t;
            }
        }
        if wide < 190.0 {
            return;
        }
        ui.add_space(space::S);
        let grid = &mut cx.prefs.music.grid;
        egui::ComboBox::from_id_salt("grid")
            .selected_text(grid.label())
            .width(if wide < 320.0 { 76.0 } else { 104.0 })
            .show_ui(ui, |ui| {
                for g in Grid::ALL {
                    ui.selectable_value(grid, g, g.label());
                }
            })
            .response
            .on_hover_text("The grid that notes are drawn and pulled to. Hold Alt to move freely");
        let free = *grid == Grid::Free;
        let some = !self.desk.now().notes.is_empty();
        let what = if self.desk.picked.is_empty() { "Pulls every note of this layer to the grid (Q)" } else { "Pulls the selected notes to the grid (Q)" };
        let r = ui.add_enabled_ui(some && !free, |ui| if wide < 620.0 { icon_button(ui, Icon::Quantise, "Quantise") } else { icon_text_button(ui, Icon::Quantise, "Quantise") }).inner;
        if r.on_hover_text(what).on_disabled_hover_text(if free { "Choose a grid first" } else { "This layer has no notes" }).clicked() {
            self.quantise(cx);
        }

        if wide < 270.0 {
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Focus, "Show the whole sheet (Z)").clicked() {
                self.roll.whole();
            }
            if icon_button(ui, Icon::Plus, "Zoom in (+ or Ctrl+wheel)").clicked() {
                self.roll.zoom(1.4, None);
            }
            if icon_button(ui, Icon::Minus, "Zoom out (- or Ctrl+wheel)").clicked() {
                self.roll.zoom(1.0 / 1.4, None);
            }
            let n = self.desk.picked.len();
            if n == 0 || ui.available_width() < 64.0 {
                return;
            }
            ui.add_space(space::S);
            if icon_button(ui, Icon::Trash, "Delete the selected notes (Delete)").clicked() {
                self.delete_picked();
            }
            if icon_button(ui, Icon::Copy, "Copy them (Ctrl+C)").clicked() {
                self.copy_picked(cx);
            }
            let mut loud = self.desk.picked.iter().filter_map(|p| self.desk.sheet().note(*p)).map(|n| n.loud).max().unwrap_or(FULL);
            if ui.available_width() > 150.0 {
                ui.spacing_mut().slider_width = 64.0;
                let r = ui.add(egui::Slider::new(&mut loud, 10..=FULL).show_value(false)).on_hover_text(format!("How loud they are: {loud}%. The game plays every note at 100%"));
                if r.changed() {
                    let picked = self.desk.picked.clone();
                    self.desk.slide(&r, "loudness", |s| {
                        s.set_loudness(&picked, loud);
                    });
                }
                let spot = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover()).0;
                ui::icon::paint_icon(ui.painter(), spot.shrink(2.0), Icon::Speaker, palette().text_weak);
            }
            if ui.available_width() > 60.0 {
                ui.label(Type::Caption.weak(format!("{n} selected")));
            }
        });
    }

    pub fn quantise(&mut self, cx: &Cx) {
        let step = cx.prefs.music.grid.ticks(self.desk.sheet().bar());
        if step <= 1 {
            return;
        }
        let target = self.desk.target();
        let all = self.desk.picked.is_empty();
        let now = self.desk.edit("quantise", |s| s.quantise(&target, step, 1.0, true));
        if !all {
            self.desk.picked = now;
        }
    }

    pub fn delete_picked(&mut self) {
        let picked = std::mem::take(&mut self.desk.picked);
        if !picked.is_empty() {
            self.desk.edit("delete notes", |s| s.remove(&picked));
        }
    }

    /// Copies the selected notes, also as note text for chats and other apps.
    pub fn copy_picked(&mut self, cx: &mut Cx) {
        if self.desk.picked.is_empty() {
            return;
        }
        self.desk.clip = self.desk.sheet().copy(&self.desk.picked);
        let mut only = (**self.desk.sheet()).clone();
        let picked = &self.desk.picked;
        for (i, l) in only.layers.iter_mut().enumerate() {
            l.notes.retain(|n| picked.contains(&Place::of(i, n)));
        }
        only.layers.retain(|l| !l.notes.is_empty());
        let (text, _) = music::formats::letters::write(&only, |id| self.stand.pad(id));
        self.desk.clip_text.clone_from(&text);
        cx.ctx.copy_text(text);
        let n = self.desk.picked.len();
        cx.notes.info(format!("Copied {n} {}", if n == 1 { "note" } else { "notes" }));
    }

    /// Puts the copied notes down where the sheet stands, or where the menu was opened.
    pub fn paste(&mut self, at: u32) {
        if self.desk.clip.is_empty() {
            return;
        }
        let keys = self.key_counts();
        let (clip, layer) = (std::mem::take(&mut self.desk.clip), self.desk.layer);
        self.desk.picked = self.desk.edit("paste", |s| s.paste(&clip, at, layer, |l| keys[l]));
        self.desk.clip = clip;
    }

    /// Puts the selection down once more, right after itself.
    pub fn duplicate(&mut self) {
        let picked = &self.desk.picked;
        let Some(first) = picked.iter().map(|p| p.start).min() else { return };
        let clip = self.desk.sheet().copy(picked);
        let at = first / BEAT * BEAT + clip.span;
        let keys = self.key_counts();
        let layer = self.desk.layer;
        self.desk.picked = self.desk.edit("duplicate", |s| s.paste(&clip, at, layer, |l| keys[l]));
    }

    /// How many keys each layer's pad has.
    fn key_counts(&self) -> Vec<usize> {
        self.desk.sheet().layers.iter().map(|l| self.stand.pad(&l.instrument).keys()).collect()
    }

    /// Moves the selection with the arrow keys: by the grid, or by keys of the pad.
    pub fn nudge(&mut self, cx: &Cx, steps: i64, by_keys: i32) {
        let step = match cx.prefs.music.grid.ticks(self.desk.sheet().bar()) {
            0 | 1 => i64::from(BEAT / 16),
            s => i64::from(s),
        };
        let (picked, keys) = (self.desk.picked.clone(), self.key_counts());
        if picked.is_empty() {
            return;
        }
        self.desk.picked = self.desk.edit("move notes", |s| s.shift(&picked, steps * step, by_keys, |l| keys[l]));
        if by_keys != 0
            && let Some(p) = self.desk.picked.first().copied()
        {
            self.taste(p.key, FULL);
        }
    }

    pub fn stretch(&mut self, cx: &Cx, steps: i64) {
        let step = cx.prefs.music.grid.ticks(self.desk.sheet().bar()).max(BEAT / 16);
        let picked = self.desk.picked.clone();
        if !picked.is_empty() {
            self.desk.picked = self.desk.edit("note length", |s| s.stretch(&picked, steps * i64::from(step), step.min(BEAT / 4)));
        }
    }

    /// Goes round in what is selected.
    pub fn round_selection(&mut self) {
        let sheet = self.desk.sheet();
        let notes: Vec<Note> = self.desk.picked.iter().filter_map(|p| sheet.note(*p).copied()).collect();
        let (Some(a), Some(b)) = (notes.iter().map(|n| n.start).min(), notes.iter().map(Note::end).max()) else { return };
        let from = a / BEAT * BEAT;
        self.stand.round = Some((from, b.div_ceil(BEAT).max(from / BEAT + 1) * BEAT));
        self.stand.looping = true;
    }

    // ---- the ruler ----

    fn ruler(&mut self, ui: &mut egui::Ui, rect: Rect, sheet: &music::Sheet) {
        let p = palette();
        let r = ui.interact(rect, ui.scope_id().with("ruler"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Ruler"));
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.region);
        let bar = f64::from(sheet.bar());
        let px = (bar / f64::from(BEAT)) as f32 * self.roll.px;
        // Numbers stand at least this far apart.
        let every = [1u32, 2, 4, 8, 16, 32, 64, 128].into_iter().find(|n| *n as f32 * px >= 38.0).unwrap_or(256);
        let first = (self.roll.left / bar).floor().max(0.0) as u32 / every * every;
        let beats = u32::from(sheet.beats_per_bar);
        for n in (first..).step_by(every as usize) {
            let x = self.roll.x(f64::from(n) * bar);
            if x > rect.right() {
                break;
            }
            painter.vline(x, (rect.bottom() - 9.0)..=rect.bottom(), Stroke::new(1.0, p.outline));
            painter.text(pos2(x + 4.0, rect.top() + 3.0), Align2::LEFT_TOP, n + 1, Type::Caption.font(), p.text_weak);
            if every == 1 && px / beats as f32 > 7.0 {
                for b in 1..beats {
                    let x = self.roll.x(f64::from(n) * bar + f64::from(b * BEAT));
                    painter.vline(x, (rect.bottom() - 4.0)..=rect.bottom(), Stroke::new(1.0, p.outline));
                }
            }
        }
        if let Some((a, b)) = self.stand.round {
            let on = self.stand.looping;
            let ink = if on { p.accent } else { p.text_weak.gamma_multiply(0.6) };
            let (x0, x1) = (self.roll.x(f64::from(a)), self.roll.x(f64::from(b)));
            painter.rect_filled(Rect::from_x_y_ranges(x0..=x1, rect.bottom() - 4.0..=rect.bottom()), 0.0, ink);
            for (x, dir) in [(x0, 1.0), (x1, -1.0)] {
                let tip = vec![pos2(x, rect.bottom() - 11.0), pos2(x + dir * 6.0, rect.bottom() - 4.0), pos2(x, rect.bottom() - 4.0)];
                painter.add(egui::Shape::convex_polygon(tip, ink, Stroke::NONE));
            }
        }
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.hairline));

        let edges = self.stand.round.map(|(a, b)| ((a, self.roll.x(f64::from(a))), (b, self.roll.x(f64::from(b)))));
        let near = |at: Pos2| {
            let ((a, xa), (b, xb)) = edges?;
            [(xa, b), (xb, a)].into_iter().find(|(x, _)| (x - at.x).abs() < HANDLE).map(|(_, other)| f64::from(other))
        };
        // The marker of the position can be taken and dragged, to go forward and back.
        let marker = self.roll.x(self.stand.position().max(0.0));
        let on_marker = |at: Pos2| (at.x - marker).abs() < 9.0 && at.y > rect.bottom() - 14.0;
        if r.hover_pos().is_some_and(on_marker) || matches!(self.roll.held, Some(Held::Scrub)) {
            ui.set_cursor_icon(CursorIcon::Grab);
        } else if r.hover_pos().and_then(near).is_some() {
            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let Some(at) = r.interact_pointer_pos() else {
            r.on_hover_text_at_pointer("Click to go there. Drag the marker to move along, or drag the ruler to choose a part to go round in");
            return;
        };
        if ui.input(|i| i.pointer.primary_pressed()) && on_marker(at) {
            self.roll.held = Some(Held::Scrub);
        }
        if matches!(self.roll.held, Some(Held::Scrub)) {
            let free = ui.input(|i| i.modifiers.alt);
            let step = if free || self.roll.px < 12.0 { 1.0 } else { f64::from(BEAT) / 4.0 };
            let to = (self.roll.tick(at.x).max(0.0) / step).round() * step;
            if (to - self.stand.position()).abs() >= 0.5 {
                self.stand.seek(to);
            }
            if r.drag_stopped() || r.clicked() || !ui.input(|i| i.pointer.primary_down()) {
                self.roll.held = None;
            }
            return;
        }
        if ui.input(|i| i.pointer.primary_pressed()) {
            let edge = near(at);
            self.roll.held = Some(Held::Round { anchor: edge.unwrap_or_else(|| self.roll.tick(at.x)), from: at, began: edge.is_some() });
        }
        let beat = f64::from(BEAT);
        if let Some(Held::Round { anchor, from, began }) = &mut self.roll.held {
            *began |= (at.x - from.x).abs() > 4.0;
            let (anchor, began) = (*anchor, *began);
            if began {
                let free = ui.input(|i| i.modifiers.alt);
                let pull = |t: f64| if free { t } else { (t / beat).round() * beat };
                let (a, b) = (pull(anchor), pull(self.roll.tick(at.x)));
                let (a, b) = (a.min(b).max(0.0), a.max(b));
                if b - a >= beat * 0.5 {
                    self.stand.round = Some((a as u32, b as u32));
                    self.stand.looping = true;
                }
            }
            if r.drag_stopped() || r.clicked() {
                self.roll.held = None;
                if !began {
                    let free = ui.input(|i| i.modifiers.alt);
                    let step = if free || self.roll.px < 12.0 { 1.0 } else { beat / 4.0 };
                    self.stand.seek((self.roll.tick(at.x).max(0.0) / step).round() * step);
                }
            }
        }
    }

    // ---- the notes ----

    /// What is under the pointer: a note of the selected layer, and whether its end is.
    fn under(&self, at: Pos2) -> Option<(Note, bool)> {
        let (keys, holds) = (self.pad_now().keys(), self.holds());
        let from = (self.roll.left - f64::from(REACH)).max(0.0) as u32;
        let to = self.roll.tick(self.roll.area.right() + 20.0).max(1.0) as u32;
        let hit = self.desk.now().within(from, to).iter().rev().find(|n| self.roll.place(n, keys, holds).expand2(vec2(1.0, 0.0)).contains(at))?;
        let r = self.roll.place(hit, keys, holds);
        Some((*hit, holds && at.x > r.right() - HANDLE.min(r.width() * 0.4)))
    }

    /// Whether the selected layer's instrument sounds for as long as a key is held.
    fn holds(&self) -> bool {
        self.stand.instrument(&self.desk.now().instrument).is_some_and(|i| i.sustain)
    }

    /// Everything the mouse does to the notes.
    fn hands_on(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect, sheet: &music::Sheet) {
        let r = ui.interact(area, ui.scope_id().with("notes"), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, "Notes"));
        let layer = self.desk.layer;
        let keys = self.pad_now().keys();
        let grid = cx.prefs.music.grid.ticks(sheet.bar());
        let (alt, add) = ui.input(|i| (i.modifiers.alt, i.modifiers.command || i.modifiers.shift));
        let step = if alt { 1 } else { grid };
        let holds = self.holds();

        if let Some(at) = r.hover_pos().filter(|_| self.roll.held.is_none()) {
            let hit = self.under(at);
            ui.set_cursor_icon(match (self.roll.tool, hit) {
                (Tool::Erase, _) => CursorIcon::Default,
                (_, Some((_, true))) => CursorIcon::ResizeHorizontal,
                (_, Some(_)) => CursorIcon::Grab,
                (Tool::Draw, _) => CursorIcon::Crosshair,
                _ => CursorIcon::Default,
            });
        }

        let Some(at) = r.interact_pointer_pos() else {
            if !ui.input(|i| i.pointer.any_down()) && !matches!(self.roll.held, Some(Held::Round { .. })) {
                self.roll.held = None;
            }
            self.notes_menu(&r, cx);
            return;
        };
        if ui.input(|i| i.pointer.primary_pressed()) && area.contains(at) {
            self.take(at, add, step, layer, keys, holds);
        }
        if r.double_clicked() && self.roll.tool == Tool::Select {
            self.roll.held = None;
            match self.under(at) {
                Some((n, _)) => {
                    let one = Picked::from([Place::of(layer, &n)]);
                    self.desk.edit("delete note", |s| s.remove(&one));
                }
                None => self.draw(at, step, layer, keys, holds),
            }
        }
        self.pull(at, step, layer, keys, sheet);
        if ui.input(|i| i.pointer.primary_released()) {
            self.roll.held = None;
        }
        if r.secondary_clicked() {
            self.roll.menu_at = Some((round_to(self.roll.tick(at.x).max(0.0) as u32, grid), self.roll.key(at.y, keys)));
            if let Some((n, _)) = self.under(at) {
                let place = Place::of(layer, &n);
                if !self.desk.picked.contains(&place) {
                    self.desk.picked = [place].into();
                }
            }
        }
        self.notes_menu(&r, cx);
    }

    /// The button went down at `at`.
    fn take(&mut self, at: Pos2, add: bool, step: u32, layer: usize, keys: usize, holds: bool) {
        let hit = self.under(at);
        if self.roll.tool == Tool::Erase {
            let gesture = self.desk.grab();
            self.desk.picked.clear();
            self.roll.held = Some(Held::Erase { gesture, gone: Picked::new(), last: at });
            return;
        }
        match hit {
            Some((note, end)) => {
                let place = Place::of(layer, &note);
                if add {
                    if !self.desk.picked.remove(&place) {
                        self.desk.picked.insert(place);
                    }
                } else if !self.desk.picked.contains(&place) {
                    self.desk.picked = [place].into();
                }
                self.taste(note.key, note.loud);
                if self.desk.picked.contains(&place) {
                    let (gesture, picked) = (self.desk.grab(), self.desk.picked.clone());
                    self.roll.held = Some(if end { Held::Stretch { gesture, from: at, note, picked } } else { Held::Move { gesture, from: at, note, picked } });
                }
            }
            None if self.roll.tool == Tool::Draw => self.draw(at, step, layer, keys, holds),
            None => {
                if !add {
                    self.desk.picked.clear();
                }
                self.roll.held = Some(Held::Frame { tick: self.roll.tick(at.x), y: at.y, before: self.desk.picked.clone() });
            }
        }
    }

    /// A new note at the pointer, held on to for its length.
    fn draw(&mut self, at: Pos2, step: u32, layer: usize, keys: usize, holds: bool) {
        let tick = self.roll.tick(at.x).max(0.0) as u32;
        // A bar begins in the cell that was clicked, a shape stands on the line next to it.
        let start = if holds { tick / step.max(1) * step.max(1) } else { round_to(tick, step) };
        let key = self.roll.key(at.y, keys);
        let gesture = self.desk.grab();
        let len = if step > 1 { step } else { BEAT / 4 };
        let place = self.desk.drag(gesture, "add note", |s| s.put(layer, Note::new(start, key, len)));
        self.desk.picked = place.into_iter().collect();
        self.taste(key, FULL);
        self.roll.held = Some(Held::Draw { gesture, start, key });
    }

    /// The button is down and the pointer is at `at`.
    fn pull(&mut self, at: Pos2, step: u32, layer: usize, keys: usize, sheet: &music::Sheet) {
        let Some(held) = self.roll.held.take() else { return };
        let per = f64::from(BEAT) / f64::from(self.roll.px);
        let counts = self.key_counts();
        let held = match held {
            Held::Move { gesture, from, note, picked } => {
                // A click is not a move.
                if (at - from).length() > 3.0 || self.desk.picked != picked {
                    let to = (f64::from(note.start) + f64::from(at.x - from.x) * per).max(0.0) as u32;
                    let by = if (at.x - from.x).abs() > 3.0 { i64::from(round_to(to, step)) - i64::from(note.start) } else { 0 };
                    let by_keys = i32::from(self.roll.key(at.y, keys)) - i32::from(self.roll.key(from.y, keys));
                    let before = self.desk.picked.iter().next().map(|p| p.key);
                    self.desk.picked = self.desk.drag(gesture, "move notes", |s| s.shift(&picked, by, by_keys, |l| counts[l]));
                    let now = self.desk.picked.iter().next().map(|p| p.key);
                    if now != before
                        && let Some(k) = now
                    {
                        self.taste(k, note.loud);
                    }
                }
                Held::Move { gesture, from, note, picked }
            }
            Held::Stretch { gesture, from, note, picked } => {
                if (at.x - from.x).abs() > 2.0 {
                    let to = (f64::from(note.end()) + f64::from(at.x - from.x) * per).max(0.0) as u32;
                    let by = i64::from(round_to(to, step)) - i64::from(note.end());
                    self.desk.picked = self.desk.drag(gesture, "note length", |s| s.stretch(&picked, by, step.clamp(BEAT / 16, BEAT / 4)));
                }
                Held::Stretch { gesture, from, note, picked }
            }
            Held::Draw { gesture, start, key } => {
                let cell = if step > 1 { step } else { BEAT / 4 };
                let end = self.roll.tick(at.x).max(0.0) as u32;
                let len = end.saturating_sub(start).div_ceil(cell).max(1) * cell;
                let now = self.roll.key(at.y, keys);
                if now != key {
                    self.taste(now, FULL);
                }
                let place = self.desk.drag(gesture, "add note", |s| s.put(layer, Note::new(start, now, len)));
                self.desk.picked = place.into_iter().collect();
                Held::Draw { gesture, start, key: now }
            }
            Held::Erase { gesture, mut gone, last } => {
                // Quick strokes skip pixels, not notes.
                let steps = ((at - last).length() / 4.0).ceil().max(1.0) as usize;
                for i in 0..=steps {
                    let p = last + (at - last) * (i as f32 / steps as f32);
                    if let Some((n, _)) = self.under(p) {
                        gone.insert(Place::of(layer, &n));
                    }
                }
                if !gone.is_empty() {
                    self.desk.drag(gesture, "erase notes", |s| s.remove(&gone));
                }
                Held::Erase { gesture, gone, last: at }
            }
            Held::Frame { tick, y, before } => {
                let frame = Rect::from_two_pos(pos2(self.roll.x(tick), y), at);
                if frame.width() > 3.0 || frame.height() > 3.0 {
                    let holds = self.holds();
                    let ticks = (self.roll.tick(frame.left()) - f64::from(REACH)).max(0.0) as u32..self.roll.tick(frame.right() + 20.0).max(1.0) as u32;
                    let found = sheet.layers[layer].within(ticks.start, ticks.end).iter().filter(|n| self.roll.place(n, keys, holds).intersects(frame));
                    self.desk.picked = before.iter().copied().chain(found.map(|n| Place::of(layer, n))).collect();
                }
                Held::Frame { tick, y, before }
            }
            other => other,
        };
        self.roll.held = Some(held);
    }

    fn notes_menu(&mut self, r: &egui::Response, cx: &mut Cx) {
        let some = !self.desk.picked.is_empty();
        let others: Vec<(usize, String)> = (0..self.desk.sheet().layers.len()).filter(|i| *i != self.desk.layer).map(|i| (i, self.layer_name(i))).collect();
        r.context_menu(|ui| {
            let item = |ui: &mut egui::Ui, on: bool, text: &str, keys: &str| ui.add_enabled(on, egui::Button::new(text).shortcut_text(keys)).clicked();
            if item(ui, some, "Cut", "Ctrl+X") {
                self.copy_picked(cx);
                self.delete_picked();
            }
            if item(ui, some, "Copy", "Ctrl+C") {
                self.copy_picked(cx);
            }
            if item(ui, !self.desk.clip.is_empty(), "Paste here", "") {
                let at = self.roll.menu_at.map_or(0, |m| m.0);
                self.paste(at);
            }
            if item(ui, some, "Duplicate", "Ctrl+D") {
                self.duplicate();
            }
            if item(ui, some, "Delete", "Delete") {
                self.delete_picked();
            }
            ui.separator();
            if item(ui, true, "Select all of this layer", "Ctrl+A") {
                self.desk.picked = self.desk.all_of_layer();
            }
            if item(ui, some, "Go round in the selection", "") {
                self.round_selection();
            }
            if some && !others.is_empty() {
                ui.menu_button("Move to layer", |ui| {
                    for (i, name) in &others {
                        if ui.button(name).clicked() {
                            let (picked, keys) = (self.desk.picked.clone(), self.key_counts()[*i]);
                            let now = self.desk.edit("move to layer", |s| s.to_layer(&picked, *i, keys));
                            self.desk.layer = *i;
                            self.desk.picked = now;
                        }
                    }
                });
            }
            ui.separator();
            let bar = self.desk.sheet().bar();
            let at = self.roll.menu_at.map_or(0, |m| m.0) / bar * bar;
            if item(ui, true, "Insert an empty bar here", "") {
                self.desk.edit("insert a bar", |s| s.insert_time(at, i64::from(bar)));
            }
            if item(ui, true, "Take this bar out", "") {
                self.desk.edit("take out a bar", |s| s.insert_time(at, -i64::from(bar)));
            }
        });
    }
}

impl Roll {
    /// Rows, bars and beats.
    fn ground(&self, ui: &egui::Ui, v: &View) {
        let p = palette();
        let painter = ui.painter_at(self.area);
        painter.rect_filled(self.area, 0.0, p.inset);
        let pad = v.pads[v.layer];
        let keys = pad.keys();
        let foot = self.band(0, keys).bottom();
        let rows = self.area.with_max_y(foot.min(self.area.bottom()));
        for k in 0..keys {
            // The rows of the pad alternate, so that a note is found on it at once.
            if pad.place(k).0 % 2 == 1 {
                painter.rect_filled(self.band(k as u8, keys), 0.0, p.region.gamma_multiply(0.55));
            }
        }
        if let Some((a, b)) = v.around {
            let band = Rect::from_x_y_ranges(self.x(f64::from(a))..=self.x(f64::from(b)), rows.y_range());
            painter.rect_filled(band, 0.0, p.accent.gamma_multiply(0.07));
        }
        let beat = f64::from(BEAT);
        let bar = f64::from(v.sheet.bar());
        let gap = |ticks: f64| (ticks / beat) as f32 * self.px;
        let lines = |every: f64, ink: Color32| {
            let first = (self.left / every).floor().max(0.0) as u64;
            for n in first.. {
                let x = self.x(n as f64 * every);
                if x > rows.right() {
                    break;
                }
                painter.vline(x.round() + 0.5, rows.y_range(), Stroke::new(1.0, ink));
            }
        };
        let grid = f64::from(v.grid);
        if v.grid > 1 && grid < beat && gap(grid) >= 7.0 {
            lines(grid, p.hairline.gamma_multiply(0.35));
        }
        if gap(beat) >= 7.0 {
            lines(beat, p.hairline.gamma_multiply(0.8));
        }
        let every = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0].into_iter().find(|n| gap(bar * n) >= 10.0).unwrap_or(64.0);
        lines(bar * every, p.outline);
        painter.hline(self.area.x_range(), foot, Stroke::new(1.0, p.hairline));
    }

    /// The shapes of the keys beside their rows.
    fn gutter(&self, ui: &egui::Ui, v: &View, rect: Rect) {
        let p = palette();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.region);
        let pad = v.pads[v.layer];
        for k in 0..pad.keys() {
            let y = self.band(k as u8, pad.keys()).center().y;
            glyph(&painter, pos2(rect.center().x, y), (self.row * 0.34).min(6.0), pad.face(k), Stroke::new(1.0, p.text_weak));
        }
        painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, p.hairline));
    }

    fn note(&self, painter: &egui::Painter, n: &Note, pad: Pad, holds: bool, ink: Color32, picked: Option<Color32>) {
        let r = self.place(n, pad.keys(), holds);
        if holds {
            let round = (r.height() * 0.25).min(3.0);
            painter.rect_filled(r, round, ink);
            if let Some(c) = picked {
                painter.rect_stroke(r, round, Stroke::new(1.5, c), StrokeKind::Inside);
            }
        } else {
            let size = (r.height() * 0.42).clamp(3.0, 8.0);
            glyph_filled(painter, r.center(), size, pad.face(usize::from(n.key)), ink);
            if let Some(c) = picked {
                glyph(painter, r.center(), size, pad.face(usize::from(n.key)), Stroke::new(1.5, c));
            }
        }
    }

    fn notes(&self, ui: &egui::Ui, v: &View) {
        let p = palette();
        let painter = ui.painter_at(self.area);
        let from = (self.left - f64::from(REACH)).max(0.0) as u32;
        let to = self.tick(self.area.right() + 20.0).max(1.0) as u32;
        let now = v.layer;
        for (i, l) in v.sheet.layers.iter().enumerate().filter(|(i, l)| *i != now && !l.muted) {
            // The others lie behind, dim. Those with another number of keys share the same height.
            let ink = layer_colour(i).lerp_to_gamma(p.inset, 0.55);
            let shown = Roll { row: self.row * v.pads[now].keys() as f32 / v.pads[i].keys() as f32, ..Roll { px: self.px, left: self.left, area: self.area, ..Roll::default() } };
            for n in l.within(from, to) {
                shown.note(&painter, n, v.pads[i], v.holds[i], ink, None);
            }
        }
        let l = &v.sheet.layers[now];
        let colour = layer_colour(now);
        let base = if l.muted { colour.lerp_to_gamma(p.inset, 0.5) } else { colour };
        for n in l.within(from, to) {
            let picked = v.picked.contains(&Place::of(now, n));
            let ink = base.lerp_to_gamma(p.inset, 0.6 * (1.0 - f32::from(n.loud) / f32::from(FULL)));
            let sounds = v.position >= f64::from(n.start) && v.position < f64::from(n.end()) && !v.recording;
            let ink = if sounds { ink.lerp_to_gamma(p.text, 0.45) } else { ink };
            self.note(&painter, n, v.pads[now], v.holds[now], ink, picked.then_some(p.text));
        }
    }

    /// The position, and the frame that is being drawn around notes.
    fn heads(&self, ui: &egui::Ui, v: &View, ruler: Rect) {
        let p = palette();
        let x = self.x(v.position.max(0.0));
        let all = self.area.union(ruler);
        let ink = if v.recording { p.error() } else { p.text };
        if all.x_range().contains(x) {
            let painter = ui.painter_at(all.expand2(vec2(6.0, 0.0)));
            painter.vline(x, ruler.bottom()..=all.bottom(), Stroke::new(1.5, ink));
            let y = ruler.bottom();
            painter.add(egui::Shape::convex_polygon(vec![pos2(x - 5.0, y - 9.0), pos2(x + 5.0, y - 9.0), pos2(x + 5.0, y - 4.0), pos2(x, y + 1.0), pos2(x - 5.0, y - 4.0)], ink, Stroke::NONE));
        }
        if let Some(Held::Frame { tick, y, .. }) = &self.held
            && let Some(at) = ui.input(|i| i.pointer.latest_pos())
        {
            let frame = Rect::from_two_pos(pos2(self.x(*tick), *y), at).intersect(self.area);
            ui.painter_at(self.area).rect(frame, 0.0, p.accent.gamma_multiply(0.12), Stroke::new(1.0, p.accent), StrokeKind::Inside);
        }
    }
}

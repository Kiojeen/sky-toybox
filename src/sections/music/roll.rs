//! The timeline: the notes of every layer under one ruler, and the tools that edit those of the
//! selected one.
//!
//! The highest key is on top, as on a stave. Instruments that cannot hold a note show the shape
//! of its key; the others show how long it is held.
//!
//! This file holds the timeline's state and layout and its tools; [`edit`] is what the tools do
//! to the selection, [`ruler`] the ruler, [`pointer`] the mouse on the notes and [`paint`] the drawing.

use super::pad::{glyph, glyph_filled};
use super::{Room, layer_colour, part};
use crate::core::Cx;
use egui::{Align, Align2, Color32, CursorIcon, Layout, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2};
use music::sheet::{FULL, Grid, Picked, Place, round_to};
use music::{BEAT, Note, Pad};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle};
use ui::palette;
use ui::theme::{Type, space};

mod edit;
mod paint;
mod pointer;
mod ruler;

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
        self.roll.look(ui, &sheet, position, self.moving());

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
            let say = [("Nothing here yet", Type::Strong, p.text), (if area.width() > 300.0 && !ui::form::touch(ui.ctx()) { "Press Record (R) and play on the pad, or take the pencil (B) and put notes into the grid." } else { if ui::form::touch(ui.ctx()) { "Record, or draw with the pencil" } else { "Record with R, or draw with B" } }, Type::Body, p.text_weak)];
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
            // Two fingers do that on the notes themselves, and the selection needs the room.
            let small = ui::Form::now(ui.ctx()) == ui::Form::Tall;
            if !small && icon_button(ui, Icon::Plus, "Zoom in (+ or Ctrl+wheel)").clicked() {
                self.roll.zoom(1.4, None);
            }
            if !small && icon_button(ui, Icon::Minus, "Zoom out (- or Ctrl+wheel)").clicked() {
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
}

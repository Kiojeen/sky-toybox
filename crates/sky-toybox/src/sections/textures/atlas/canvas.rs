//! The sheet with its regions: tools, zoom and pan, selecting, moving, resizing and drawing
//! regions, names, unused space and found sprites.

use super::jobs::Wants;
use super::{Ask, Editor, Tool, sprites};
use crate::core::Cx;
use crate::sections::textures::gpu::{self, Uniforms, ViewCallback};
use crate::sections::textures::parts::swatch;
use crate::sections::textures::prefs::{AtlasPrefs, Backdrop};
use crate::sections::textures::view::{ZOOM, line, tag_at};
use egui::{Align, Align2, Color32, CursorIcon, Layout, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, UiBuilder, Vec2, pos2, vec2};
use sky_data::game::texture::atlas::PixelRect;
use sky_data::game::texture::atlas::doc::{ImageSource, Merge, new_id};
use sky_ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, paint_icon};
use sky_ui::palette;
use sky_ui::theme::{RADIUS, Type, space};
use sky_ui::widgets::{empty_state, paint_text};

const BAR: f32 = 36.0;
const FOOT: f32 = 26.0;
/// Around the sheet, as in the viewer.
const SURROUND: Color32 = Color32::from_rgb(19, 20, 22);
/// How close to a handle counts as on it, in points.
const GRAB: f32 = 7.0;
/// Regions narrower than this on screen have only corner handles, so those stay easy to hit.
const EDGE_HANDLES: f32 = 26.0;
/// Checker shades that show both white and dark sprites.
const CHECKER: [f32; 4] = [0.27, 0.205, 0.0, 0.0];

#[derive(Clone, Copy)]
pub struct View {
    pub zoom: f32,
    /// Sheet pixel at the centre of the canvas.
    pub center: Vec2,
    pub fit: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 1.0, center: Vec2::ZERO, fit: true }
    }
}

impl View {
    pub fn zoom_by(&mut self, k: f32) {
        self.zoom = (self.zoom * k).clamp(*ZOOM.start(), *ZOOM.end());
    }

    pub fn texel(&self, area: Rect, p: Pos2) -> Vec2 {
        self.center + (p - area.center()) / self.zoom
    }

    pub fn screen(&self, area: Rect, t: Vec2) -> Pos2 {
        area.center() + (t - self.center) * self.zoom
    }

    fn rect(&self, area: Rect, px: [f64; 4]) -> Rect {
        Rect::from_min_max(self.screen(area, vec2(px[0] as f32, px[1] as f32)), self.screen(area, vec2(px[2] as f32, px[3] as f32)))
    }
}

/// What the pointer is doing.
pub enum Drag {
    Pan,
    /// Moving regions from where they were.
    Move { from: Vec2, was: Vec<(u64, [f64; 4])>, key: u64 },
    /// Moving edges: -1 left or top, 1 right or bottom, 0 not that axis.
    Resize { id: u64, x: i8, y: i8, from: Vec2, was: [f64; 4], key: u64 },
    New { from: Vec2 },
    /// Selecting by a frame, on top of what was selected.
    Frame { from: Vec2, had: Vec<u64> },
    /// Escape during a drag: nothing more until the button is released.
    Cancelled,
}

/// A rectangle moved by (dx, dy), kept on the sheet; on whole pixels with `snap`.
pub fn moved(px: [f64; 4], dx: f64, dy: f64, snap: bool, size: (u32, u32)) -> [f64; 4] {
    let axis = |lo: f64, hi: f64, d: f64, max: f64| {
        let len = hi - lo;
        let a = if snap { (lo + d).round() } else { lo + d };
        let a = a.clamp(0.0, (max - len).max(0.0));
        (a, a + len)
    };
    let (x0, x1) = axis(px[0], px[2], dx, f64::from(size.0));
    let (y0, y1) = axis(px[1], px[3], dy, f64::from(size.1));
    [x0, y0, x1, y1]
}

/// A rectangle with the edges named by `x` and `y` moved, at least a pixel large.
pub fn resized(px: [f64; 4], x: i8, y: i8, dx: f64, dy: f64, snap: bool, size: (u32, u32)) -> [f64; 4] {
    let axis = |lo: f64, hi: f64, which: i8, d: f64, max: f64| {
        let s = |v: f64| if snap { v.round() } else { v };
        match which {
            -1 => (s(lo + d).clamp(0.0, (hi - 1.0).max(0.0)), hi),
            1 => (lo, s(hi + d).clamp((lo + 1.0).min(max), max)),
            _ => (lo, hi),
        }
    };
    let (x0, x1) = axis(px[0], px[2], x, dx, f64::from(size.0));
    let (y0, y1) = axis(px[1], px[3], y, dy, f64::from(size.1));
    [x0, y0, x1, y1]
}

/// The pixels a dragged frame covers, on the sheet; `None` while it is empty.
fn framed(a: Vec2, b: Vec2, snap: bool, size: (u32, u32)) -> Option<[f64; 4]> {
    let axis = |a: f32, b: f32, max: u32| {
        let (lo, hi) = (f64::from(a.min(b)), f64::from(a.max(b)));
        let (lo, hi) = if snap { (lo.floor(), hi.ceil()) } else { (lo, hi) };
        (lo.clamp(0.0, f64::from(max)), hi.clamp(0.0, f64::from(max)))
    };
    let (x0, x1) = axis(a.x, b.x, size.0);
    let (y0, y1) = axis(a.y, b.y, size.1);
    (x1 - x0 >= 1.0 && y1 - y0 >= 1.0).then_some([x0, y0, x1, y1])
}

const HANDLES: [(i8, i8); 8] = [(-1, -1), (1, -1), (1, 1), (-1, 1), (0, -1), (1, 0), (0, 1), (-1, 0)];

fn handle_pos(r: Rect, x: i8, y: i8) -> Pos2 {
    let at = |lo: f32, hi: f32, w: i8| match w {
        -1 => lo,
        1 => hi,
        _ => (lo + hi) * 0.5,
    };
    pos2(at(r.left(), r.right(), x), at(r.top(), r.bottom(), y))
}

fn handle_shown(r: Rect, (x, y): (i8, i8)) -> bool {
    (x != 0 || r.width() > EDGE_HANDLES) && (y != 0 || r.height() > EDGE_HANDLES)
}

fn handle_cursor(x: i8, y: i8) -> CursorIcon {
    match (x, y) {
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        _ if x == y => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

fn handle_at(r: Rect, p: Pos2) -> Option<(i8, i8)> {
    HANDLES
        .into_iter()
        .filter(|&h| handle_shown(r, h))
        .map(|(x, y)| (handle_pos(r, x, y).distance(p), (x, y)))
        .filter(|(d, _)| *d <= GRAB)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, h)| h)
}

fn corners(r: &PixelRect) -> [f64; 4] {
    [r.x, r.y, r.x + r.w, r.y + r.h].map(f64::from)
}

impl Editor {
    pub(super) fn viewport(&mut self, ui: &mut egui::Ui, cx: &mut Cx, full: Rect, asked: &mut Option<Ask>) {
        let p = palette();
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR));
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOT), full.max);
        let area = Rect::from_min_max(pos2(full.left(), bar.bottom()), pos2(full.right(), foot.top()));
        ui.painter().rect_filled(bar, 0.0, p.region);
        ui.scope_builder(UiBuilder::new().id_salt("atlas-tools").max_rect(bar.shrink2(vec2(space::S, 0.0))), |ui| self.tools(ui, cx));
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        ui.scope_builder(UiBuilder::new().id_salt("atlas-sheet-view").max_rect(area), |ui| {
            ui.set_clip_rect(area.intersect(ui.clip_rect()));
            ui.painter().rect_filled(area, 0.0, if self.project.sheet().is_some() { SURROUND } else { p.window });
            if self.project.sheet().is_some() {
                self.canvas(ui, cx, area, asked);
            } else {
                self.nothing_open(ui, cx, area);
            }
        });
        ui.painter().rect_filled(foot, 0.0, p.region);
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, p.hairline));
        self.caption(ui, foot.shrink2(vec2(space::M, 0.0)));
    }

    /// Nothing open: the ways to start.
    fn nothing_open(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        (self.canvas_hover, self.pointer) = (None, None);
        if self.game_loading {
            ui.put(Rect::from_center_size(area.center(), Vec2::splat(22.0)), egui::Spinner::new().size(20.0));
            return;
        }
        // The text keeps clear of the two buttons under it.
        let wide = 360.0f32.min(area.width());
        let upper = Rect::from_min_max(pos2(area.center().x - wide * 0.5, area.top()), pos2(area.center().x + wide * 0.5, area.bottom() - 40.0));
        ui.scope_builder(UiBuilder::new().max_rect(upper), |ui| {
            empty_state(ui, Icon::Atlas, "Open an atlas", "Pick one of the game's from the list on the left, or bring a picture of your own and the Lua file that cuts it up. Files can be dropped here too.", None);
            ui.add_space(space::M);
            let (open, pack) = ("Open files\u{2026}", "Pack pictures\u{2026}");
            let w = 132.0;
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - 2.0 * w - space::S) * 0.5).max(0.0));
                ui.spacing_mut().item_spacing.x = space::S;
                if ui.add_sized([w, 26.0], egui::Button::new(open)).on_hover_text("A picture, its Lua, or both  Ctrl+O").clicked() {
                    self.ask(Wants::Open, cx);
                }
                if ui.add_sized([w, 26.0], egui::Button::new(pack)).on_hover_text("Make a new atlas from loose pictures").clicked() {
                    self.pack.open = true;
                }
            });
        });
    }

    fn tools(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let row = ui.max_rect();
        let has_image = self.has_image();
        // Names beside the icons only where there is room for them.
        let wide = row.width() > 620.0;
        let mut right = ui.new_child(UiBuilder::new().id_salt("make").max_rect(row).layout(Layout::right_to_left(Align::Center)));
        right.spacing_mut().item_spacing.x = space::XS;
        let tip = "Make an atlas from loose pictures, or add them to this one";
        let hit = if wide { icon_text_button(&mut right, Icon::Atlas, "Pack\u{2026}").on_hover_text(tip) } else { icon_button(&mut right, Icon::Atlas, tip) };
        if hit.clicked() {
            self.pack.open = true;
        }
        right.add_enabled_ui(has_image, |ui| {
            let tip = "Find sprites by the transparent space around them";
            let hit = if wide { icon_text_button(ui, Icon::Wand, "Find sprites\u{2026}").on_hover_text(tip) } else { icon_button(ui, Icon::Wand, tip) };
            if hit.clicked() {
                self.detect.open = !self.detect.open;
            }
        });
        let row = Rect::from_min_max(row.min, pos2(right.min_rect().left() - space::S, row.bottom()));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("tools").max_rect(row).layout(Layout::left_to_right(Align::Center)));
        ui.set_clip_rect(row.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = 2.0;
        if self.project.sheet().is_none() {
            ui.disable();
        }
        let ui = &mut ui;
        if icon_button(ui, Icon::Focus, "Fit the sheet  F").clicked() {
            self.view.fit = true;
        }
        if icon_toggle(ui, ui.is_enabled() && (self.view.zoom - 1.0).abs() < 1e-3, Icon::OneToOne, "Actual size  0").clicked() {
            self.view.zoom = 1.0;
        }
        let zoom = self.view.zoom * 100.0;
        let zoom = if zoom >= 100.0 { format!("{zoom:.0}%") } else { format!("{zoom:.1}%") };
        let (r, _) = ui.allocate_exact_size(vec2(48.0, 24.0), Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, zoom, Type::Caption.font(), p.text_weak);
        line(ui);
        if icon_toggle(ui, self.tool == Tool::Select, Icon::Select, "Select, move and resize  V").clicked() {
            self.tool = Tool::Select;
        }
        if icon_toggle(ui, self.tool == Tool::Add, Icon::AddRegion, "Add a sprite: drag a frame around it  N").clicked() {
            self.tool = if self.tool == Tool::Add { Tool::Select } else { Tool::Add };
        }
        line(ui);
        let prefs = &mut cx.prefs.textures.atlas;
        if icon_toggle(ui, prefs.tints, Icon::Droplet, "Sprites in their Lua colour  T").clicked() {
            prefs.tints = !prefs.tints;
        }
        if icon_toggle(ui, self.show_unused, Icon::Unused, "Mark space no sprite uses  U").clicked() {
            self.show_unused = !self.show_unused;
        }
        let r = icon_button(ui, Icon::Eye, "Outlines, names, grid and backdrop");
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(250.0);
            self.display_toggles(ui, cx);
        });
    }

    /// What is drawn over and behind the sheet. Also in the View menu.
    pub(super) fn display_toggles(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let prefs = &mut cx.prefs.textures.atlas;
        let row = |ui: &mut egui::Ui, on: &mut bool, text: &str, key: &str| {
            if ui.add(egui::Button::selectable(*on, text).shortcut_text(key).min_size(vec2(ui.available_width(), 24.0))).clicked() {
                *on = !*on;
            }
        };
        row(ui, &mut prefs.outlines, "Sprite outlines", "O");
        row(ui, &mut prefs.names, "Sprite names", "L");
        row(ui, &mut prefs.tints, "Lua colours", "T");
        row(ui, &mut self.show_unused, "Unused space", "U");
        row(ui, &mut prefs.grid, "Pixel grid from 800%", "P");
        row(ui, &mut prefs.snap, "Snap to whole pixels", "");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(Type::Body.weak("Backdrop"));
            ui.add_space(space::S);
            backdrops(ui, prefs);
        });
    }

    fn uniforms(&self, cx: &Cx, area: Rect) -> Uniforms {
        let ppp = cx.ctx.pixels_per_point();
        let prefs = &cx.prefs.textures.atlas;
        let v = &self.view;
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        let bg = backdrop_colour(prefs.backdrop, prefs.custom).to_normalized_gamma_f32();
        Uniforms {
            rect: [area.min.x * ppp, area.min.y * ppp, area.width() * ppp, area.height() * ppp],
            view: [v.center.x, v.center.y, v.zoom * ppp, 1.0],
            sizes: [0.0; 4],
            channels: [1.0; 4],
            bg: [bg[0], bg[1], bg[2], if prefs.backdrop == Backdrop::Checker { 10.0 * ppp } else { 0.0 }],
            tone: [1.0, 1.0, 0.0, 0.0],
            // The upload is premultiplied.
            mode: [1.0, 0.0, 0.0, 0.0],
            light: [0.0, 0.0, 1.0, 0.0],
            extra: [0.0, on(prefs.grid), -1.0, 0.0],
            extra2: [0.0, on(cx.gpu.target_format.is_srgb()), 1.0, 0.0],
            checker: CHECKER,
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect, asked: &mut Option<Ask>) {
        let p = palette();
        let Some(size) = self.project.sheet().map(|s| s.size) else { return };
        let resp = ui.interact(area, ui.scope_id().with("atlas-canvas"), Sense::click_and_drag());
        self.frame_view(area, size);
        self.drawn = area;

        // Zoom around the pointer.
        let pointer = resp.hover_pos().or_else(|| if resp.dragged() { cx.ctx.pointer_latest_pos() } else { None });
        if let Some(pos) = pointer.filter(|_| resp.hovered()) {
            let k = ui.input(|i| (i.smooth_scroll_delta.y * 0.0025).exp() * i.zoom_delta());
            if (k - 1.0).abs() > 1e-4 {
                let v = &mut self.view;
                let before = v.texel(area, pos);
                v.zoom_by(k);
                if (v.zoom - 1.0).abs() < 0.03 {
                    v.zoom = 1.0;
                }
                v.center = before - (pos - area.center()) / v.zoom;
            }
        }
        self.pointer(ui, cx, area, &resp, pointer, size, asked);

        let v = self.view;
        let painter = ui.painter_at(area);
        let Some(s) = self.project.sheet() else { return };
        let (uid, source, name, error) = (s.uid, s.source.clone(), s.name.clone(), s.error.clone());
        let ready = s.pixels().is_some() && self.uploaded.0 == uid;
        let sheet_rect = v.rect(area, [0.0, 0.0, f64::from(size.0), f64::from(size.1)]);
        if ready {
            painter.add(ViewCallback::shape(area, gpu::ATLAS_SLOT, self.uniforms(cx, area)));
        } else {
            painter.rect_filled(sheet_rect, 0.0, p.inset);
        }
        painter.rect_stroke(sheet_rect, 0.0, Stroke::new(1.0, Color32::from_gray(70)), StrokeKind::Outside);
        self.overlays(&painter, cx, area, size);
        self.hover_tag(&painter, &resp, pointer);

        if let Some(e) = error {
            let missing = source == ImageSource::Missing;
            let title = if missing { "The sheet's picture is missing".to_owned() } else { format!("{name} could not be shown") };
            let text = if missing {
                format!("There is no picture called {name} next to the Lua file or in the game. Positions assume {} \u{d7} {} pixels.", size.0, size.1)
            } else {
                e
            };
            let card = Rect::from_center_size(area.center(), vec2(380.0f32.min(area.width() - 24.0), 190.0f32.min(area.height() - 24.0)));
            painter.rect(card, 6.0, p.region, Stroke::new(1.0, p.outline), StrokeKind::Inside);
            ui.scope_builder(UiBuilder::new().id_salt("no-image").max_rect(card.shrink(space::M)), |ui| {
                if empty_state(ui, Icon::Warning, &title, &text, Some("Choose the picture\u{2026}")) {
                    self.ask(Wants::Image(uid), cx);
                }
            });
        } else if !ready {
            ui.put(Rect::from_center_size(area.center(), Vec2::splat(22.0)), egui::Spinner::new().size(20.0));
        }
        let note = match (&self.drag, self.tool) {
            (Some(Drag::Frame { .. }), _) => Some("Release to select every sprite inside the frame"),
            (_, Tool::Add) => Some("Drag a frame around the sprite. Right-drag moves the sheet, Esc stops."),
            _ => None,
        };
        if let Some(text) = note {
            let g = painter.layout_no_wrap(text.into(), Type::Body.font(), p.text);
            let r = Rect::from_center_size(pos2(area.center().x, area.top() + 24.0), g.size() + vec2(20.0, 10.0));
            painter.rect(r, RADIUS, p.region, Stroke::new(1.0, p.accent), StrokeKind::Inside);
            painter.galley(r.center() - g.size() * 0.5, g, p.text);
        }
    }

    /// Applies a pending fit, or brings the selection into view.
    fn frame_view(&mut self, area: Rect, size: (u32, u32)) {
        let selected = std::mem::take(&mut self.focus_selection)
            .then(|| {
                let s = self.project.sheet()?;
                let rects = self.selected.iter().filter_map(|&id| s.region(id)).map(|r| r.def.px(size.0, size.1));
                rects.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
            })
            .flatten();
        let v = &mut self.view;
        let room = |w: f32, h: f32, margin: f32| ((area.width() - margin).max(16.0) / w.max(1.0)).min((area.height() - margin).max(16.0) / h.max(1.0));
        if std::mem::take(&mut v.fit) {
            let z = room(size.0 as f32, size.1 as f32, 32.0);
            // Below the zoom at which the pixel grid starts.
            let z = if z >= 1.0 { z.floor().min(7.0) } else { z };
            v.zoom = z.clamp(*ZOOM.start(), *ZOOM.end());
            v.center = vec2(size.0 as f32, size.1 as f32) * 0.5;
        }
        if let Some(px) = selected {
            let shown = v.rect(area, px);
            // Already in view and large enough to see: leave the canvas alone.
            if area.shrink(8.0).contains_rect(shown) && shown.width().max(shown.height()) > 40.0 {
                return;
            }
            let biggest = room((px[2] - px[0]) as f32, (px[3] - px[1]) as f32, 64.0);
            v.zoom = v.zoom.max((biggest * 0.5).min(4.0)).min(biggest.max(*ZOOM.start())).clamp(*ZOOM.start(), *ZOOM.end());
            v.center = vec2((px[0] + px[2]) as f32, (px[1] + px[3]) as f32) * 0.5;
        }
    }

    /// The smallest region under a point of the sheet; a selected one wins ties in size.
    fn region_at(&self, t: Vec2) -> Option<u64> {
        let s = self.project.sheet()?;
        s.regions()
            .iter()
            .map(|r| (r.id, r.def.px(s.size.0, s.size.1)))
            .filter(|(_, p)| (p[0]..p[2]).contains(&f64::from(t.x)) && (p[1]..p[3]).contains(&f64::from(t.y)))
            .min_by(|(i, a), (j, b)| {
                let area = |p: &[f64; 4]| (p[2] - p[0]) * (p[3] - p[1]);
                let other = |i: &u64| !self.selected.contains(i);
                area(a).total_cmp(&area(b)).then(other(i).cmp(&other(j)))
            })
            .map(|(id, _)| id)
    }

    #[allow(clippy::too_many_arguments)]
    fn pointer(&mut self, ui: &egui::Ui, cx: &Cx, area: Rect, resp: &egui::Response, pointer: Option<Pos2>, size: (u32, u32), asked: &mut Option<Ask>) {
        let snap = cx.prefs.textures.atlas.snap;
        let v = self.view;
        let typing = cx.ctx.egui_wants_keyboard_input();
        let (pan_button, mods, space) = ui.input(|i| (i.pointer.middle_down() || i.pointer.secondary_down(), i.modifiers, i.key_down(egui::Key::Space) && !typing));
        let adding_up = mods.shift || mods.command;
        let texel = pointer.map(|pos| v.texel(area, pos));
        let on_sheet = |t: &Vec2| t.x >= 0.0 && t.y >= 0.0 && t.x < size.0 as f32 && t.y < size.1 as f32;
        self.pointer = texel.filter(|t| resp.hovered() && on_sheet(t)).map(|t| (t.x as u32, t.y as u32));
        let hit = texel.filter(|_| resp.hovered()).and_then(|t| self.region_at(t));
        let select = self.tool == Tool::Select;
        self.canvas_hover = hit.filter(|_| self.drag.is_none() && select);

        // The handle of the one selected region under the pointer.
        let single = match self.selected.as_slice() {
            [id] => self.project.sheet().and_then(|s| s.region(*id)).map(|r| (r.id, r.def.px(size.0, size.1))),
            _ => None,
        };
        let handle_of = |pos: Pos2| single.filter(|_| select && !space).and_then(|(id, px)| handle_at(v.rect(area, px), pos).map(|h| (id, px, h)));

        if resp.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin()).or(pointer)
        {
            let from = v.texel(area, pos);
            let hit = self.region_at(from);
            self.drag = Some(if pan_button || space {
                Drag::Pan
            } else if !select {
                Drag::New { from }
            } else if let Some((id, was, (x, y))) = handle_of(pos) {
                Drag::Resize { id, x, y, from, was, key: new_id() }
            } else if adding_up {
                Drag::Frame { from, had: self.selected.clone() }
            } else if hit.is_some_and(|id| self.selected.contains(&id)) {
                let s = self.project.sheet();
                let was = self.selected.iter().filter_map(|&id| Some((id, s?.region(id)?.def.px(size.0, size.1)))).collect();
                Drag::Move { from, was, key: new_id() }
            } else {
                // Only selected regions move, so a slip never shifts a sprite.
                Drag::Pan
            });
        }
        if resp.dragged()
            && let Some(t) = texel
        {
            self.drag_to(t, resp.drag_delta(), snap, size);
        }
        if resp.drag_stopped() {
            match self.drag.take() {
                Some(Drag::New { from }) => {
                    let end = texel.or_else(|| cx.ctx.pointer_latest_pos().map(|p| v.texel(area, p)));
                    if let Some(px) = end.and_then(|t| framed(from, t, snap, size)) {
                        self.add_region(px);
                        self.tool = Tool::Select;
                    }
                }
                Some(Drag::Frame { .. }) => self.reveal = true,
                _ => {}
            }
        }
        if resp.clicked() && select {
            match hit {
                Some(id) => {
                    self.select(id, adding_up);
                    self.reveal = true;
                }
                None if !adding_up => self.selected.clear(),
                None => {}
            }
        }
        if resp.double_clicked() && select {
            if let Some(px) = hit.and(self.primary()).map(|r| r.def.px(size.0, size.1)) {
                let (w, h) = ((px[2] - px[0]).max(1.0) as f32, (px[3] - px[1]).max(1.0) as f32);
                let z = ((area.width() - 80.0) / w).min((area.height() - 80.0) / h);
                self.view.zoom = z.clamp(*ZOOM.start(), 64.0);
                self.view.center = vec2((px[0] + px[2]) as f32, (px[1] + px[3]) as f32) * 0.5;
            } else {
                self.view.fit = true;
            }
        }
        if resp.secondary_clicked() {
            match hit {
                Some(id) if !self.selected.contains(&id) => self.select(id, false),
                Some(_) => {}
                None => self.selected.clear(),
            }
        }
        if !self.selected.is_empty() {
            resp.context_menu(|ui| self.region_menu(ui, asked));
        }

        let cursor = match &self.drag {
            Some(Drag::Pan) => Some(CursorIcon::Grabbing),
            Some(Drag::Move { .. }) => Some(CursorIcon::Move),
            Some(Drag::Resize { x, y, .. }) => Some(handle_cursor(*x, *y)),
            Some(Drag::New { .. } | Drag::Frame { .. }) => Some(CursorIcon::Crosshair),
            Some(Drag::Cancelled) => None,
            None if !resp.hovered() => None,
            None if space => Some(CursorIcon::Grab),
            None if !select => Some(CursorIcon::Crosshair),
            None => match pointer.and_then(handle_of) {
                Some((_, _, (x, y))) => Some(handle_cursor(x, y)),
                None if hit.is_some_and(|id| self.selected.contains(&id)) => Some(CursorIcon::Move),
                None if hit.is_some() => Some(CursorIcon::PointingHand),
                None => None,
            },
        };
        if let Some(c) = cursor {
            cx.ctx.set_cursor_icon(c);
        }
    }

    /// Carries the drag on to a point of the sheet.
    fn drag_to(&mut self, t: Vec2, by: Vec2, snap: bool, size: (u32, u32)) {
        match &self.drag {
            Some(Drag::Pan) => self.view.center -= by / self.view.zoom,
            Some(Drag::Move { from, was, key }) => {
                // The group moves together and stops at the sheet's edge together.
                let (mut dx, mut dy) = (f64::from(t.x - from.x), f64::from(t.y - from.y));
                if snap {
                    (dx, dy) = (dx.round(), dy.round());
                }
                for (_, p) in was {
                    dx = dx.clamp(-p[0], (f64::from(size.0) - p[2]).max(-p[0]));
                    dy = dy.clamp(-p[1], (f64::from(size.1) - p[3]).max(-p[1]));
                }
                let (was, key) = (was.clone(), *key);
                let Some(s) = self.project.sheet_mut() else { return };
                s.edit("Move", Merge::Drag(key), |regions| {
                    for (id, p) in &was {
                        if let Some(r) = regions.iter_mut().find(|r| r.id == *id) {
                            r.def.set_px(moved(*p, dx, dy, snap && was.len() == 1, size), size.0, size.1);
                        }
                    }
                });
            }
            Some(Drag::Resize { id, x, y, from, was, key }) => {
                let (id, key) = (*id, *key);
                let px = resized(*was, *x, *y, f64::from(t.x - from.x), f64::from(t.y - from.y), snap, size);
                let Some(s) = self.project.sheet_mut() else { return };
                s.edit("Resize", Merge::Drag(key), |regions| {
                    if let Some(r) = regions.iter_mut().find(|r| r.id == id) {
                        r.def.set_px(px, size.0, size.1);
                    }
                });
            }
            Some(Drag::Frame { from, had }) => {
                let (lo, hi) = (from.min(t), from.max(t));
                let mut now = had.clone();
                for r in self.project.sheet().map(|s| s.regions()).unwrap_or_default() {
                    let p = r.def.px(size.0, size.1).map(|v| v as f32);
                    if p[0] >= lo.x && p[1] >= lo.y && p[2] <= hi.x && p[3] <= hi.y && !now.contains(&r.id) {
                        now.push(r.id);
                    }
                }
                self.selected = now;
            }
            _ => {}
        }
    }

    /// Menu of the selected regions, on the canvas and in the list.
    pub(super) fn region_menu(&mut self, ui: &mut egui::Ui, asked: &mut Option<Ask>) {
        let n = self.selected.len();
        let image = self.has_image();
        ui.set_min_width(200.0);
        if n > 1 {
            ui.label(Type::Caption.weak(sprites(n)));
        }
        let mut item = |ui: &mut egui::Ui, on: bool, text: &str, keys: &str, what: Ask| {
            if ui.add_enabled(on, egui::Button::new(text).shortcut_text(keys)).clicked() {
                *asked = Some(what);
                ui.close();
            }
        };
        item(ui, true, "Show on the sheet", "Shift+F", Ask::Show);
        item(ui, n == 1, "Rename", "F2", Ask::Rename);
        item(ui, true, "Duplicate", "Ctrl+D", Ask::Duplicate);
        item(ui, image, "Trim to what is visible", "", Ask::Trim);
        ui.separator();
        item(ui, true, if n == 1 { "Copy its Lua line" } else { "Copy their Lua lines" }, "Ctrl+C", Ask::CopyLua);
        item(ui, image, "Export as PNG", "", Ask::Export);
        ui.separator();
        item(ui, true, "Delete", "Delete", Ask::Delete);
    }

    fn overlays(&mut self, painter: &Painter, cx: &Cx, area: Rect, size: (u32, u32)) {
        let p = palette();
        let v = self.view;
        let prefs = &cx.prefs.textures.atlas;
        if self.show_unused
            && let Some(u) = self.unused()
        {
            let warn = p.warn();
            for r in &u.rects {
                let s = v.rect(area, corners(r)).intersect(area);
                if s.is_positive() {
                    painter.rect_filled(s, 0.0, warn.gamma_multiply(0.2));
                    hatch(painter, s, warn.gamma_multiply(0.35));
                }
            }
            if let Some(l) = u.largest {
                let s = v.rect(area, corners(&l));
                painter.rect_stroke(s, 0.0, Stroke::new(1.5, warn), StrokeKind::Inside);
                let text = if s.width() > 170.0 { format!("Largest gap: {} \u{d7} {}", l.w, l.h) } else { format!("{} \u{d7} {}", l.w, l.h) };
                tag_under(painter, s.center() - vec2(0.0, 10.0), &text);
            }
        }
        let hovered = self.hovered();
        let Some(sheet) = self.project.sheet() else { return };
        let quiet = Stroke::new(1.0, p.accent.gamma_multiply(0.7));
        for r in sheet.regions() {
            let s = v.rect(area, r.def.px(size.0, size.1));
            if !s.intersects(area) {
                continue;
            }
            if prefs.outlines {
                painter.rect_stroke(s, 0.0, quiet, StrokeKind::Inside);
            }
            if prefs.names && s.width() > 34.0 && s.height() > 18.0 {
                let mut job = egui::text::LayoutJob::simple_singleline(r.def.name.clone(), Type::Caption.font(), p.text);
                job.wrap = egui::text::TextWrapping::truncate_at_width(s.width() - 8.0);
                let g = painter.layout_job(job);
                let back = Rect::from_min_size(s.min + vec2(1.0, 1.0), g.size() + vec2(6.0, 1.0));
                painter.rect_filled(back, 0.0, p.window.gamma_multiply(0.85));
                painter.galley(back.min + vec2(3.0, 0.5), g, p.text);
            }
        }
        // Found sprites, not added yet.
        if self.detect.open {
            let ok = p.success();
            for r in &self.detect.rects {
                painter.rect(v.rect(area, corners(r)), 0.0, ok.gamma_multiply(0.14), Stroke::new(1.0, ok), StrokeKind::Outside);
            }
        }
        if let Some(r) = hovered.filter(|id| !self.selected.contains(id)).and_then(|id| sheet.region(id)) {
            let s = v.rect(area, r.def.px(size.0, size.1));
            painter.rect(s, 0.0, p.accent.gamma_multiply(0.1), Stroke::new(1.5, p.focus), StrokeKind::Outside);
        }
        for r in self.selected.iter().filter_map(|&id| sheet.region(id)) {
            let s = v.rect(area, r.def.px(size.0, size.1));
            // A dark edge keeps the frame visible on light sprites.
            painter.rect_stroke(s, 0.0, Stroke::new(3.5, Color32::from_black_alpha(140)), StrokeKind::Outside);
            painter.rect_stroke(s, 0.0, Stroke::new(2.0, p.accent), StrokeKind::Outside);
        }
        if let [id] = self.selected.as_slice()
            && let Some(r) = sheet.region(*id)
        {
            let s = v.rect(area, r.def.px(size.0, size.1));
            for (x, y) in HANDLES.into_iter().filter(|&h| handle_shown(s, h)) {
                let h = Rect::from_center_size(handle_pos(s, x, y), Vec2::splat(8.0));
                painter.rect(h, 1.5, Color32::WHITE, Stroke::new(1.5, p.accent), StrokeKind::Inside);
            }
            if matches!(self.drag, Some(Drag::Move { .. } | Drag::Resize { .. })) {
                let q = sheet.rect(r);
                tag_under(painter, s.center_bottom(), &format!("{}, {}   {} \u{d7} {}", q.x, q.y, q.w, q.h));
            }
        }
        // The frame being dragged.
        let Some(end) = painter.ctx().pointer_latest_pos().map(|q| v.texel(area, q)) else { return };
        match &self.drag {
            Some(Drag::New { from }) => {
                if let Some(f) = framed(*from, end, prefs.snap, size) {
                    let s = v.rect(area, f);
                    painter.rect(s, 0.0, p.accent.gamma_multiply(0.14), Stroke::new(1.5, p.accent), StrokeKind::Outside);
                    tag_under(painter, s.center_bottom(), &format!("{:.0} \u{d7} {:.0}", f[2] - f[0], f[3] - f[1]));
                }
            }
            Some(Drag::Frame { from, .. }) => {
                let s = Rect::from_two_pos(v.screen(area, *from), v.screen(area, end));
                painter.rect(s, 0.0, p.accent.gamma_multiply(0.1), Stroke::new(1.0, p.focus), StrokeKind::Inside);
            }
            _ => {}
        }
    }

    /// Name and size of the sprite under the pointer, next to it.
    fn hover_tag(&self, painter: &Painter, resp: &egui::Response, pointer: Option<Pos2>) {
        if resp.dragged() || self.tool != Tool::Select || resp.context_menu_opened() {
            return;
        }
        let Some(sheet) = self.project.sheet() else { return };
        let Some((pos, r)) = pointer.zip(self.canvas_hover.and_then(|id| sheet.region(id))) else { return };
        let q = sheet.rect(r);
        tag_at(painter, pos + vec2(16.0, 18.0), &format!("{}\n{} \u{d7} {} at {}, {}", r.def.name, q.w, q.h, q.x, q.y));
    }

    /// The sheet and its size at the left, the pixel under the pointer at the right.
    fn caption(&self, ui: &egui::Ui, rect: Rect) {
        let p = palette();
        let Some(s) = self.project.sheet() else { return };
        let mut end = rect.right();
        if let Some((x, y)) = self.pointer {
            let mut text = format!("{x}, {y}");
            if let Some(px) = s.pixels() {
                let i = (y as usize * px.width as usize + x as usize) * 4;
                if let Some(&[r, g, b, a]) = px.px.get(i..i + 4).and_then(|c| <&[u8; 4]>::try_from(c).ok()) {
                    text = format!("{text}   {}", crate::sections::textures::parts::hex([r, g, b, a]));
                }
            }
            let g = ui.painter().layout_no_wrap(text, egui::FontId::monospace(Type::Caption.font().size), p.text);
            let at = pos2(rect.right() - g.size().x, rect.center().y - g.size().y * 0.5);
            end = at.x - space::M;
            ui.painter().galley(at, g, p.text);
        }
        let name = paint_text(ui.painter(), rect.left_center(), &s.name, Type::Caption.font(), p.text, (end - rect.left()) * 0.6);
        let mut x = name.right() + space::S;
        if s.edited() {
            paint_icon(ui.painter(), Rect::from_center_size(pos2(x + 6.0, rect.center().y), Vec2::splat(12.0)), Icon::Pencil, p.accent);
            x += 12.0 + space::S;
        }
        let mut facts = if s.size_known { format!("{} \u{d7} {}, {}", s.size.0, s.size.1, sprites(s.regions().len())) } else { sprites(s.regions().len()) };
        if self.selected.len() > 1 {
            facts = format!("{facts}, {} selected", self.selected.len());
        }
        paint_text(ui.painter(), pos2(x, rect.center().y), &facts, Type::Caption.font(), p.text_weak, end - x);
    }
}

/// Swatches for what sprites are shown on.
pub fn backdrops(ui: &mut egui::Ui, prefs: &mut AtlasPrefs) {
    ui.spacing_mut().item_spacing.x = space::XS;
    for (b, name) in [(Backdrop::Checker, "Checker"), (Backdrop::Dark, "Dark"), (Backdrop::Light, "Light"), (Backdrop::Custom, "Your colour")] {
        if swatch(ui, backdrop_colour(b, prefs.custom), prefs.backdrop == b, name) {
            prefs.backdrop = b;
        }
    }
    if prefs.backdrop == Backdrop::Custom {
        ui.color_edit_button_srgb(&mut prefs.custom).on_hover_text("Choose your colour");
    }
}

pub fn backdrop_colour(b: Backdrop, custom: [u8; 3]) -> Color32 {
    match b {
        Backdrop::Checker => Color32::from_gray(60),
        Backdrop::Dark => Color32::from_rgb(24, 25, 29),
        Backdrop::Light => Color32::from_rgb(226, 228, 232),
        Backdrop::Custom => Color32::from_rgb(custom[0], custom[1], custom[2]),
    }
}

/// A label centred under a point.
fn tag_under(painter: &Painter, at: Pos2, text: &str) {
    let w = painter.layout_no_wrap(text.to_owned(), Type::Caption.font(), Color32::WHITE).size().x + 12.0;
    tag_at(painter, at + vec2(-w * 0.5, 8.0), text);
}

/// Diagonal lines across a rectangle, in step over the whole canvas.
fn hatch(painter: &Painter, r: Rect, c: Color32) {
    const STEP: f32 = 12.0;
    let painter = painter.with_clip_rect(r.intersect(painter.clip_rect()));
    let first = ((r.left() + r.top()) / STEP).ceil() as i32;
    let last = ((r.right() + r.bottom()) / STEP).floor() as i32;
    for k in first..=last {
        let sum = k as f32 * STEP;
        painter.line_segment([pos2(sum - r.top(), r.top()), pos2(sum - r.bottom(), r.bottom())], Stroke::new(1.0, c));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (100, 50);

    #[test]
    fn moving_and_resizing_stay_on_the_sheet() {
        let r = [10.0, 10.0, 30.0, 20.0];
        assert_eq!(moved(r, 4.4, -2.6, true, SIZE), [14.0, 7.0, 34.0, 17.0]);
        assert_eq!(moved(r, 500.0, -500.0, true, SIZE), [80.0, 0.0, 100.0, 10.0]);
        assert_eq!(moved([10.25, 0.0, 12.0, 1.0], 0.5, 0.0, false, SIZE)[0], 10.75);
        assert_eq!(resized(r, 1, 0, 3.4, 9.0, true, SIZE), [10.0, 10.0, 33.0, 20.0]);
        assert_eq!(resized(r, -1, -1, 999.0, -999.0, true, SIZE), [29.0, 0.0, 30.0, 20.0]);
        assert_eq!(resized(r, 1, 1, 999.0, -999.0, true, SIZE), [10.0, 10.0, 100.0, 11.0]);
        assert_eq!(resized(r, 1, 0, 0.5, 0.0, false, SIZE)[2], 30.5);
    }

    #[test]
    fn frames_cover_whole_pixels() {
        assert_eq!(framed(vec2(5.5, 5.5), vec2(2.2, 9.1), true, SIZE), Some([2.0, 5.0, 6.0, 10.0]));
        assert_eq!(framed(vec2(-5.0, -5.0), vec2(200.0, 200.0), true, SIZE), Some([0.0, 0.0, 100.0, 50.0]));
        assert_eq!(framed(vec2(-5.0, 5.0), vec2(-1.0, 9.0), true, SIZE), None);
        assert_eq!(framed(vec2(5.0, 5.0), vec2(5.4, 5.4), false, SIZE), None);
    }

    #[test]
    fn handles_are_found() {
        let r = Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 160.0));
        assert_eq!(handle_at(r, pos2(98.0, 103.0)), Some((-1, -1)));
        assert_eq!(handle_at(r, pos2(150.0, 158.0)), Some((0, 1)));
        assert_eq!(handle_at(r, pos2(150.0, 130.0)), None);
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(12.0, 12.0));
        assert_eq!(handle_at(small, pos2(6.0, 0.0)).map(|(x, y)| x != 0 && y != 0), Some(true), "only corners on tiny regions");
    }
}

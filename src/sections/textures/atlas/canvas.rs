//! The sheet with its regions: tools, zoom and pan, selecting, moving, resizing and drawing
//! regions, names, unused space and found sprites.

use super::jobs::Wants;
use super::gallery::Tiles;
use super::{Ask, Editor, SURROUND, Tool, sprites};
use crate::core::Cx;
use crate::sections::textures::gpu::{self, Uniforms, ViewCallback};
use crate::sections::textures::parts::swatch;
use crate::sections::textures::prefs::{AtlasPrefs, Backdrop};
use crate::sections::textures::view::{ZOOM, line, tag_at};
use egui::{Align, Align2, Color32, CursorIcon, Layout, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, UiBuilder, Vec2, pos2, vec2};
use data::game::texture::atlas::PixelRect;
use data::game::texture::atlas::doc::{ImageSource, Merge, new_id};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, paint_icon};
use ui::palette;
use ui::theme::{Type, radius, space};
use ui::widgets::{empty_state, paint_text};

mod geometry;
mod overlays;

pub use geometry::{Drag, View, moved, resized};
use geometry::{framed, handle_at, handle_cursor};
pub(super) use overlays::{backdrop_colour, backdrops};

const BAR: f32 = 36.0;
const FOOT: f32 = 26.0;
/// How close to a handle counts as on it, in points.
const GRAB: f32 = 7.0;
/// Regions narrower than this on screen have only corner handles, so those stay easy to hit.
const EDGE_HANDLES: f32 = 26.0;
/// Checker shades that show both white and dark sprites.
const CHECKER: [f32; 4] = [0.27, 0.205, 0.0, 0.0];

impl Editor {
    pub(super) fn viewport(&mut self, ui: &mut egui::Ui, cx: &mut Cx, full: Rect, asked: &mut Option<Ask>, tiles: &mut Tiles) {
        let p = palette();
        if self.browsing() {
            ui.painter().rect_filled(full, 0.0, p.window);
            self.gallery(ui, cx, full, tiles);
            return;
        }
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR));
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOT), full.max);
        let area = Rect::from_min_max(pos2(full.left(), bar.bottom()), pos2(full.right(), foot.top()));
        ui.painter().rect_filled(bar, 0.0, p.region);
        ui.scope_builder(UiBuilder::new().id_salt("atlas-tools").max_rect(bar.shrink2(vec2(space::S, 0.0))), |ui| self.tools(ui, cx));
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        ui.scope_builder(UiBuilder::new().id_salt("atlas-sheet-view").max_rect(area), |ui| {
            ui.set_clip_rect(area.intersect(ui.clip_rect()));
            ui.painter().rect_filled(area, 0.0, SURROUND);
            self.canvas(ui, cx, area, asked);
        });
        ui.painter().rect_filled(foot, 0.0, p.region);
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, p.hairline));
        self.caption(ui, foot.shrink2(vec2(space::M, 0.0)));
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
        let ui = &mut ui;
        if icon_button(ui, Icon::Grid, "All atlases  G").clicked() {
            self.gallery.on = true;
        }
        line(ui);
        if icon_button(ui, Icon::Focus, "Fit the sheet  F").clicked() {
            self.view.fit = true;
        }
        if icon_toggle(ui, (self.view.zoom - 1.0).abs() < 1e-3, Icon::OneToOne, "Actual size  0").clicked() {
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
            painter.rect(r, radius(), p.region, Stroke::new(1.0, p.accent), StrokeKind::Inside);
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
}

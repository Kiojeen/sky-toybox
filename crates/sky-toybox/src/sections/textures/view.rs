//! The viewer's middle: tools, the picture with zoom, pan, compare and crop, and a line that
//! says what is shown and what is under the pointer.

use super::gpu::{self, Uniforms, ViewCallback};
use super::load::{AlphaMode, CompareMode, CompareSource, Hover, NormalView};
use super::parts::{CHANNELS, hex, menu_item, mono};
use super::{Mode, Textures};
use crate::core::Cx;
use egui::{Align, Align2, Color32, CursorIcon, Layout, Popup, Pos2, Rect, Sense, Stroke, UiBuilder, Vec2, pos2, vec2};
use sky_data::game::texture::decode;
use sky_data::game::texture::items::sprite_key;
use sky_ui::icon::{Icon, icon_button, icon_toggle, paint_icon};
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{empty_state, paint_text, segmented};
use sky_ui::{palette, theme};

pub const ZOOM: std::ops::RangeInclusive<f32> = 1.0 / 64.0..=256.0;
const BAR: f32 = 36.0;
const FOOT: f32 = 26.0;
/// Around the picture, the same in every theme so colours are judged against one grey.
const SURROUND: Color32 = Color32::from_rgb(19, 20, 22);

impl Textures {
    pub(super) fn viewport(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let p = palette();
        let bar = Rect::from_min_size(area.min, vec2(area.width(), BAR));
        let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - FOOT), area.max);
        let mut top = bar.bottom();
        ui.painter().rect_filled(bar, 0.0, p.region);
        ui.scope_builder(UiBuilder::new().id_salt("viewer-tools").max_rect(bar.shrink2(vec2(space::S, 0.0))), |ui| self.tools(ui, cx));
        if self.picture_of_selected(cx).is_some() {
            let strip = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), BAR));
            self.repaint_strip(ui, cx, strip);
            top = strip.bottom();
        }
        ui.painter().hline(area.x_range(), top - 0.5, Stroke::new(1.0, p.hairline));
        let image = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), foot.top()));
        ui.scope_builder(UiBuilder::new().id_salt("viewer-image").max_rect(image), |ui| {
            ui.set_clip_rect(image.intersect(ui.clip_rect()));
            self.image(ui, cx, image);
        });
        ui.painter().rect_filled(foot, 0.0, p.region);
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, p.hairline));
        self.caption(ui, foot.shrink2(vec2(space::M, 0.0)));
    }

    fn tools(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let row = ui.max_rect();
        // Mip and layer first, at the right: the tools get what is left.
        let mut right = ui.new_child(UiBuilder::new().id_salt("mips").max_rect(row).layout(Layout::right_to_left(Align::Center)));
        self.mips(&mut right, cx);
        let end = if right.min_rect().width() > 1.0 { right.min_rect().left() - space::S } else { row.right() };
        let row = Rect::from_min_max(row.min, pos2(end, row.bottom()));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("tools").max_rect(row).layout(Layout::left_to_right(Align::Center)));
        ui.set_clip_rect(row.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = 2.0;
        if self.current.is_none() {
            ui.disable();
        }
        let ui = &mut ui;
        if icon_button(ui, Icon::Focus, "Fit  F").clicked() {
            self.view.fit_pending = true;
        }
        let actual = self.current.is_some() && (self.view.zoom - 1.0).abs() < 1e-3;
        if icon_toggle(ui, actual, Icon::OneToOne, "Actual size  0").clicked() {
            self.view.zoom = 1.0;
        }
        let zoom = self.view.zoom * 100.0;
        let zoom = if zoom >= 100.0 { format!("{zoom:.0}%") } else { format!("{zoom:.1}%") };
        let (r, _) = ui.allocate_exact_size(vec2(48.0, 24.0), Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, zoom, Type::Caption.font(), p.text_weak);
        line(ui);
        for (c, (name, ink)) in CHANNELS.into_iter().enumerate() {
            let on = self.view.channels[c];
            let (rect, r) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
            let alone = self.view.single_channel() == Some(c);
            let fill = if alone { p.select_bg } else if r.hovered() { p.widget_hover } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, theme::RADIUS, fill);
            let ink = if on { ink } else { p.text_weak.gamma_multiply(0.5) };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, Type::Strong.font(), ink);
            let r = r.on_hover_text(format!("Only {name}  {name}\nShift-click adds or removes it"));
            if r.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    self.view.channels[c] = !on;
                    if self.view.channels == [false; 4] {
                        self.view.channels = [true; 4];
                    }
                } else {
                    self.view.isolate(c);
                }
            }
        }
        line(ui);
        if icon_toggle(ui, self.view.tile, Icon::Tile, "Repeat 3 \u{d7} 3  T").clicked() {
            self.toggle_tile();
        }
        if icon_toggle(ui, self.view.grid, Icon::PixelGrid, "Pixel grid from 800%  P").clicked() {
            self.toggle_grid(cx);
        }
        let r = icon_toggle(ui, self.view.compare != CompareMode::Off, Icon::Compare, "Compare");
        Popup::menu(&r).show(|ui| {
            ui.set_min_width(230.0);
            self.compare_menu(ui);
        });
        let sprites = self.sprites_here();
        if sprites > 0 && icon_toggle(ui, self.view.outlines, Icon::Atlas, &format!("Show its {sprites} sprites")).clicked() {
            self.view.outlines = !self.view.outlines;
        }
        line(ui);
        if icon_toggle(ui, self.view.crop_tool, Icon::Crop, "Crop: drag on the picture").clicked() {
            (self.view.crop_tool, self.view.pick_key) = (!self.view.crop_tool, false);
        }
        if icon_toggle(ui, self.view.pick_key, Icon::Pipette, "Pick a colour to remove").clicked() {
            (self.view.pick_key, self.view.crop_tool) = (!self.view.pick_key, false);
        }
    }

    fn mips(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.spacing_mut().item_spacing.x = space::XS;
        let Some(c) = &self.current else { return };
        let d = &c.decoded;
        if d.mip_count > 1 {
            let name = |i: usize| d.mip_sizes.get(i).map_or(format!("Mip {i}"), |(w, h)| format!("Mip {i}  {w} \u{d7} {h}"));
            let mut m = self.view.mip;
            let r = egui::ComboBox::from_id_salt("mip").selected_text(name(m)).width(132.0).show_ui(ui, |ui| {
                for i in 0..d.mip_count {
                    ui.selectable_value(&mut m, i, name(i));
                }
            });
            r.response.on_hover_text("Smaller copies the game draws from far away  [ ]");
            let by = m as i64 - self.view.mip as i64;
            if by != 0 {
                self.change_mip(by, cx);
            }
        }
        let Some(c) = &self.current else { return };
        let d = &c.decoded;
        if d.surface_count > 1 {
            let mut s = self.view.surface;
            let name = |i: usize| d.surface_labels.get(i).cloned().unwrap_or_default();
            let r = egui::ComboBox::from_id_salt("layer").selected_text(name(s)).width(96.0).show_ui(ui, |ui| {
                for i in 0..d.surface_count {
                    ui.selectable_value(&mut s, i, name(i));
                }
            });
            r.response.on_hover_text("Layers and faces  Page up, Page down");
            let by = s as i64 - self.view.surface as i64;
            if by != 0 {
                self.change_surface(by, cx);
            }
        }
    }

    /// Before and after, and the way back, while the project has its own picture.
    fn repaint_strip(&mut self, ui: &mut egui::Ui, cx: &mut Cx, rect: Rect) {
        let p = palette();
        let Some(path) = self.picture_of_selected(cx) else { return };
        ui.painter().rect_filled(rect, 0.0, p.header);
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.hairline));
        let inner = rect.shrink2(vec2(space::M, 0.0));
        ui.scope_builder(UiBuilder::new().id_salt("repaint-strip").max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            if ui.button("Put back").on_hover_text("Use the game's picture again. Your file stays where it is.").clicked() {
                self.put_back(cx);
            }
            if icon_button(ui, Icon::Pencil, "Open your picture in an image editor. The app reloads it when you save.").clicked() {
                self.edit_outside(cx);
            }
            if icon_button(ui, Icon::Folder, "Show your picture in its folder").clicked() {
                cx.act(crate::core::Action::Reveal(path.clone()));
            }
            let mut before = self.view.before;
            if segmented(ui, &mut before, &[(true, "Game's"), (false, "Yours")]) {
                self.view.before = before;
                self.reload(cx);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let r = ui.available_rect_before_wrap();
                paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), vec2(15.0, 15.0)), Icon::Brush, p.accent);
                let t = paint_text(ui.painter(), pos2(r.left() + 24.0, r.center().y), "Repainted", Type::Strong.font(), p.text, r.width() - 24.0);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let x = t.right() + space::S;
                paint_text(ui.painter(), pos2(x, r.center().y), &name, Type::Caption.font(), p.text_weak, r.right() - x);
            });
        });
    }

    pub(super) fn compare_menu(&mut self, ui: &mut egui::Ui) {
        let (mode, source) = (self.view.compare, self.view.compare_source);
        for (m, text) in [(CompareMode::Off, "Off"), (CompareMode::SideBySide, "Side by side"), (CompareMode::Swipe, "With a divider to drag")] {
            if menu_item(ui, mode == m, text) {
                self.set_compare(m, source);
            }
        }
        ui.separator();
        let on = if mode == CompareMode::Off { CompareMode::Swipe } else { mode };
        if menu_item(ui, mode != CompareMode::Off && source == CompareSource::Original, "With the game's picture") {
            self.set_compare(on, CompareSource::Original);
        }
        if let CompareSource::Item(i) = source
            && let Some(name) = self.items.as_ref().and_then(|l| l.items.get(i)).map(|it| it.name.clone())
            && menu_item(ui, mode != CompareMode::Off, &format!("With {name}"))
        {
            self.set_compare(on, source);
        }
        ui.label(Type::Caption.weak("Right-click another texture in the list to compare with it."));
    }

    /// Sprites the game cuts from the texture in the viewer.
    pub(super) fn sprites_here(&self) -> usize {
        let (Some(c), Some(l)) = (&self.current, &self.items) else { return 0 };
        let it = &l.items[c.item];
        if it.is_sprite() { 0 } else { l.catalog.entries[it.entry].sprite_count }
    }

    fn size(&self) -> Option<Vec2> {
        self.current.as_ref().map(|c| vec2(c.shown().width.max(1) as f32, c.shown().height.max(1) as f32))
    }

    fn fit(&mut self, rect: Rect) {
        let Some(size) = self.size() else { return };
        let k = if self.view.tile { 3.0 } else { 1.0 };
        let mut room = rect.size() - vec2(32.0, 32.0);
        if self.view.compare == CompareMode::SideBySide {
            room.x = room.x * 0.5 - 8.0;
        }
        let z = (room.x / (size.x * k)).min(room.y / (size.y * k));
        // Whole texels while there is room for that; below, any size that fills the view.
        let z = if z >= 1.0 { z.floor().min(32.0) } else { z };
        self.view.zoom = z.clamp(*ZOOM.start(), *ZOOM.end());
        self.view.center = size * 0.5;
        self.view.fit_pending = false;
    }

    fn uniforms(&self, cx: &Cx, rect: Rect, ppp: f32, b: bool, swipe: Option<f32>) -> Uniforms {
        let v = &self.view;
        let c = self.current.as_ref();
        let single = c.is_some_and(super::load::Current::single);
        let float = c.is_some_and(|c| decode::is_float(&c.decoded.image) && c.edited.is_none());
        let (az, el) = (v.light_az.to_radians(), v.light_el.to_radians());
        let f = |b: bool| if b { 1.0 } else { 0.0 };
        let bg = v.bg.to_normalized_gamma_f32();
        Uniforms {
            rect: [rect.min.x * ppp, rect.min.y * ppp, rect.width() * ppp, rect.height() * ppp],
            view: [v.center.x, v.center.y, v.zoom * ppp, 1.0],
            sizes: [0.0; 4],
            channels: v.channels.map(f),
            bg: [bg[0], bg[1], bg[2], if v.checker && v.alpha != AlphaMode::Ignore { 8.0 * ppp } else { 0.0 }],
            tone: [2f32.powf(v.exposure), v.gamma, f(v.invert), f(v.linear || float)],
            mode: [
                match v.alpha {
                    AlphaMode::Straight => 0.0,
                    AlphaMode::Premultiplied => 1.0,
                    AlphaMode::Ignore => 2.0,
                },
                f(v.false_color),
                match v.normal {
                    NormalView::Off => 0.0,
                    NormalView::Rebuilt => 1.0,
                    NormalView::Lit => 2.0,
                },
                match (if b { self.single_b } else { single }, v.mask_as_alpha) {
                    (false, _) => 0.0,
                    (true, false) => 1.0,
                    (true, true) => 2.0,
                },
            ],
            light: [az.cos() * el.cos(), az.sin() * el.cos(), el.sin(), f(v.flip_green)],
            extra: [f(v.tile), f(v.grid), swipe.map_or(-1.0, |x| x * ppp), f(b)],
            extra2: [f(v.smooth), f(cx.gpu.target_format.is_srgb()), 1.0, f(v.tile && v.seams)],
            checker: if v.mask_as_alpha && single { gpu::CHECKER_DARK } else { gpu::CHECKER },
        }
    }

    /// Texel under a point of a view rectangle, before repeats are folded back.
    fn texel_at(&self, rect: Rect, at: Pos2) -> Vec2 {
        self.view.center + (at - rect.center()) / self.view.zoom
    }

    fn screen_of(&self, rect: Rect, texel: Vec2) -> Pos2 {
        rect.center() + (texel - self.view.center) * self.view.zoom
    }

    fn image(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let p = palette();
        ui.painter().rect_filled(area, 0.0, SURROUND);
        if self.current.is_none() {
            self.hover = None;
            self.no_picture(ui, cx, area);
            return;
        }
        if self.view.fit_pending {
            self.fit(area);
        }
        let ppp = ui.ctx().pixels_per_point();
        let resp = ui.interact(area, ui.scope_id().with("picture"), Sense::click_and_drag());
        let two = self.view.compare == CompareMode::SideBySide && self.compare.is_some();
        let mid = area.center().x.round();
        let rects = if two {
            vec![Rect::from_min_max(area.min, pos2(mid, area.bottom())), Rect::from_min_max(pos2(mid, area.top()), area.max)]
        } else {
            vec![area]
        };
        let pointer = resp.hover_pos().or_else(|| resp.interact_pointer_pos());
        let under = pointer.and_then(|at| rects.iter().copied().find(|r| r.contains(at))).unwrap_or(rects[0]);

        if let Some(at) = pointer.filter(|_| resp.hovered()) {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (scroll * 0.0025).exp() * pinch;
            if (factor - 1.0).abs() > 1e-4 {
                self.zoom_at(factor, under, at);
            }
        }

        let swipe = self.view.compare == CompareMode::Swipe && self.compare.is_some();
        let split = area.left() + area.width() * self.view.swipe.clamp(0.0, 1.0);
        let mut swiping = false;
        if swipe {
            let grip = Rect::from_center_size(pos2(split, area.center().y), vec2(14.0, area.height()));
            let h = ui.interact(grip, ui.scope_id().with("divider"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            swiping = h.dragged();
            if let Some(at) = h.interact_pointer_pos().filter(|_| swiping) {
                self.view.swipe = ((at.x - area.left()) / area.width()).clamp(0.0, 1.0);
            }
        }

        let tool = (self.view.crop_tool || self.view.pick_key) && !swiping;
        let pan = ui.input(|i| i.pointer.middle_down() || i.pointer.secondary_down());
        if resp.dragged() && !swiping && (!tool || pan) {
            self.view.center -= resp.drag_delta() / self.view.zoom;
        }
        if resp.double_clicked() && !tool {
            if self.view.zoom == 1.0 {
                self.view.fit_pending = true;
            } else if let Some(at) = pointer {
                self.view.center = self.texel_at(under, at);
                self.view.zoom = 1.0;
            }
        }
        if self.view.crop_tool {
            self.drag_crop(ui, cx, &resp, under, pan);
        }
        if self.view.pick_key
            && resp.clicked()
            && let Some(h) = self.hover
        {
            self.edits.key_color = [h.shown[0], h.shown[1], h.shown[2]];
            self.edits.remove_bg = true;
            self.view.pick_key = false;
            self.adjust(cx);
        }

        let paint = ui.painter_at(area);
        for (n, r) in rects.iter().enumerate() {
            let u = self.uniforms(cx, *r, ppp, n == 1, swipe.then_some(split));
            paint.add(ViewCallback::shape(*r, n, u));
        }
        if two {
            paint.vline(mid, area.y_range(), Stroke::new(2.0, p.hairline));
        }
        if swipe {
            paint.vline(split, area.y_range(), Stroke::new(2.0, Color32::WHITE));
            let knob = Rect::from_center_size(pos2(split, area.center().y), vec2(10.0, 36.0));
            paint.rect(knob, 5.0, p.window, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
        }
        if two || swipe {
            let at = if two { mid } else { split };
            let (a, b) = self.compared_names(cx);
            tag(&paint, Rect::from_min_max(area.min, pos2(at, area.bottom())), &a);
            tag(&paint, Rect::from_min_max(pos2(at, area.top()), area.max), &b);
        }
        for r in &rects {
            self.overlays(&paint, *r);
        }

        self.hover = pointer.and_then(|at| self.hover_at(under, at, (two && under == rects[1]) || (swipe && at.x >= split)));
        self.sprite_under(ui, cx, &paint, &resp, under, pointer);
        if tool {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            let text = if self.view.crop_tool { "Drag a rectangle to crop. Right-drag moves the picture, Esc stops." } else { "Click the colour to make transparent. Esc stops." };
            let g = paint.layout_no_wrap(text.into(), Type::Body.font(), p.text);
            let r = Rect::from_center_size(pos2(area.center().x, area.top() + 24.0), g.size() + vec2(20.0, 10.0));
            paint.rect(r, theme::RADIUS, p.region, Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
            paint.galley(r.center() - g.size() * 0.5, g, p.text);
        } else if resp.dragged() && !swiping {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if self.loads.as_ref().is_some_and(super::load::Loads::busy) {
            ui.put(Rect::from_center_size(area.right_top() + vec2(-20.0, 20.0), vec2(16.0, 16.0)), egui::Spinner::new().size(14.0));
        }
    }

    fn no_picture(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        if self.loads.as_ref().is_some_and(super::load::Loads::loading) {
            ui.put(Rect::from_center_size(area.center(), vec2(22.0, 22.0)), egui::Spinner::new().size(20.0));
            return;
        }
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| match &self.trouble {
            Some(e) => {
                let e = e.clone();
                if empty_state(ui, Icon::Warning, "This texture could not be shown", &e, Some("Try again")) {
                    self.reload(cx);
                }
            }
            None => {
                if empty_state(ui, Icon::Image, "No texture open", "Pick one from the list, or look through them all.", Some("Browse the library")) {
                    self.set_mode(Mode::Library, cx);
                }
            }
        });
    }

    fn compared_names(&self, cx: &Cx) -> (String, String) {
        let name = |i: usize| self.items.as_ref().and_then(|l| l.items.get(i)).map_or(String::new(), |it| it.name.clone());
        let mut a = self.selected.map(name).unwrap_or_default();
        if !self.edits.is_identity() {
            a.push_str(", adjusted");
        } else if self.picture_of_selected(cx).is_some() && !self.view.before {
            a.push_str(", yours");
        }
        let b = match self.view.compare_source {
            CompareSource::Original => "The game's".into(),
            CompareSource::Item(i) => name(i),
        };
        (a, b)
    }

    pub(super) fn zoom_at(&mut self, factor: f32, rect: Rect, at: Pos2) {
        let texel = self.texel_at(rect, at);
        self.view.zoom = (self.view.zoom * factor).clamp(*ZOOM.start(), *ZOOM.end());
        // Actual size is easy to hit.
        if (self.view.zoom - 1.0).abs() < 0.02 {
            self.view.zoom = 1.0;
        }
        self.view.center = texel - (at - rect.center()) / self.view.zoom;
    }

    /// Sprite outlines and the crop being drawn.
    fn overlays(&self, paint: &egui::Painter, r: Rect) {
        let p = palette();
        let Some(c) = &self.current else { return };
        let paint = paint.with_clip_rect(r.intersect(paint.clip_rect()));
        let s = c.shown();
        if self.view.outlines
            && c.edited.is_none()
            && let Some(l) = &self.items
            && !l.items[c.item].is_sprite()
        {
            for reg in l.catalog.sprites_of(l.items[c.item].entry) {
                let q = reg.pixel_rect(s.width, s.height);
                let a = self.screen_of(r, vec2(q.x as f32, q.y as f32));
                let b = self.screen_of(r, vec2((q.x + q.w) as f32, (q.y + q.h) as f32));
                paint.rect_stroke(Rect::from_two_pos(a, b), 0.0, Stroke::new(1.0, p.accent.gamma_multiply(0.8)), egui::StrokeKind::Inside);
            }
        }
        if self.view.crop_tool
            && let Some(start) = self.crop_from
            && let Some(at) = paint.ctx().pointer_latest_pos()
        {
            let end = self.texel_at(r, at);
            let (x0, y0, x1, y1) = crop_bounds(start, end, s.width, s.height);
            let cr = Rect::from_two_pos(self.screen_of(r, vec2(x0 as f32, y0 as f32)), self.screen_of(r, vec2(x1 as f32, y1 as f32)));
            paint.rect(cr, 0.0, p.accent.gamma_multiply(0.14), Stroke::new(1.5, p.accent), egui::StrokeKind::Outside);
            tag_at(&paint, cr.left_top() + vec2(0.0, -26.0), &format!("{} \u{d7} {}", x1 - x0, y1 - y0));
        }
    }

    fn drag_crop(&mut self, ui: &egui::Ui, cx: &mut Cx, resp: &egui::Response, r: Rect, pan: bool) {
        if resp.drag_started()
            && !pan
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
        {
            self.crop_from = Some(self.texel_at(r, at));
        }
        if !resp.drag_stopped() {
            return;
        }
        let (Some(start), Some(at), Some(c)) = (self.crop_from.take(), ui.ctx().pointer_latest_pos(), &self.current) else { return };
        let s = c.shown();
        let (x0, y0, x1, y1) = crop_bounds(start, self.texel_at(r, at), s.width, s.height);
        if x1 <= x0 + 1 || y1 <= y0 + 1 {
            return;
        }
        let e = &mut self.edits;
        if !e.rotate.is_multiple_of(4) || e.flip_h || e.flip_v || e.resize.is_some() {
            cx.notes.error("Cropping comes before turning, flipping and resizing. Undo those first.");
            return;
        }
        let (ox, oy) = e.crop.map_or((0, 0), |c| (c[0], c[1]));
        e.crop = Some([ox + x0, oy + y0, x1 - x0, y1 - y0]);
        self.view.crop_tool = false;
        self.adjust(cx);
    }

    fn hover_at(&self, r: Rect, at: Pos2, b: bool) -> Option<Hover> {
        let c = self.current.as_ref()?;
        let s = c.shown();
        let (w, h) = (s.width as f32, s.height as f32);
        let t = self.texel_at(r, at);
        let (mut x, mut y) = (t.x, t.y);
        if self.view.tile {
            if x < -w || y < -h || x >= 2.0 * w || y >= 2.0 * h {
                return None;
            }
            (x, y) = (x.rem_euclid(w), y.rem_euclid(h));
        }
        if x < 0.0 || y < 0.0 || x >= w || y >= h {
            return None;
        }
        if b {
            // Both pictures fill the same frame, whatever their sizes.
            let img = self.compare.as_ref()?;
            let (x, y) = ((x / w * img.width as f32) as u32, (y / h * img.height as f32) as u32);
            let mut shown = img.pixel(x, y)?;
            if self.single_b {
                shown = [shown[0], shown[0], shown[0], 255];
            }
            return Some(Hover { x, y, shown, raw: shown.map(|v| f32::from(v) / 255.0) });
        }
        let (x, y) = (x as u32, y as u32);
        let mut shown = s.pixel(x, y)?;
        if c.single() {
            shown = [shown[0], shown[0], shown[0], 255];
        }
        let raw = c.decoded.image.pixel(x, y).filter(|_| c.edited.is_none()).unwrap_or(shown.map(|v| f32::from(v) / 255.0));
        Some(Hover { x, y, shown, raw })
    }

    /// Names the sprite under the pointer while outlines are on; Ctrl-click opens it.
    fn sprite_under(&mut self, ui: &egui::Ui, cx: &mut Cx, paint: &egui::Painter, resp: &egui::Response, r: Rect, pointer: Option<Pos2>) {
        let (Some(at), Some(c), Some(l)) = (pointer, &self.current, &self.items) else { return };
        if !self.view.outlines || c.edited.is_some() || l.items[c.item].is_sprite() {
            return;
        }
        let t = self.texel_at(r, at);
        let s = c.shown();
        // Regions can sit inside each other; the smallest is the one meant.
        let found = l
            .catalog
            .sprites_of(l.items[c.item].entry)
            .into_iter()
            .map(|reg| (reg, reg.pixel_rect(s.width, s.height)))
            .filter(|(_, q)| t.x >= q.x as f32 && t.y >= q.y as f32 && t.x < (q.x + q.w) as f32 && t.y < (q.y + q.h) as f32)
            .min_by_key(|(_, q)| u64::from(q.w) * u64::from(q.h));
        let Some((reg, q)) = found else { return };
        let a = self.screen_of(r, vec2(q.x as f32, q.y as f32));
        let b = self.screen_of(r, vec2((q.x + q.w) as f32, (q.y + q.h) as f32));
        paint.rect_stroke(Rect::from_two_pos(a, b), 0.0, Stroke::new(2.0, palette().accent), egui::StrokeKind::Outside);
        if !resp.dragged() {
            tag_at(paint, at + vec2(14.0, 18.0), &format!("{}   Ctrl-click opens it", reg.name));
        }
        if resp.clicked()
            && ui.input(|i| i.modifiers.command)
            && let Some(i) = l.index(&sprite_key(&reg.name))
        {
            self.select(i, cx);
            self.reveal = true;
        }
    }

    /// Under the picture: what it is on the left, the pixel under the pointer on the right.
    fn caption(&self, ui: &mut egui::Ui, rect: Rect) {
        let p = palette();
        let Some((c, l)) = self.current.as_ref().zip(self.items.as_ref()) else { return };
        let mut end = rect.right();
        if let Some(h) = self.hover {
            let text = format!("{}, {}   {}", h.x, h.y, hex(h.shown));
            let g = ui.painter().layout_no_wrap(mono(text).text().to_owned(), egui::FontId::monospace(Type::Caption.font().size), p.text);
            let at = pos2(rect.right() - g.size().x, rect.center().y - g.size().y * 0.5);
            ui.painter().galley(at, g, p.text);
            let [r, gr, b, _] = h.shown;
            let dot = Rect::from_center_size(pos2(at.x - 12.0, rect.center().y), vec2(12.0, 12.0));
            ui.painter().rect(dot, 2.0, Color32::from_rgb(r, gr, b), Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
            end = dot.left() - space::M;
        }
        let s = c.shown();
        let mut facts = vec![format!("{} \u{d7} {}", s.width, s.height)];
        if c.decoded.mip > 0 {
            facts.push(format!("mip {}", c.decoded.mip));
        }
        if self.view.normal != NormalView::Off {
            facts.push(if self.view.normal == NormalView::Lit { "lit" } else { "Z rebuilt" }.into());
        }
        if self.view.false_color {
            facts.push("heat colours".into());
        }
        if c.edited.is_some() {
            facts.push("adjusted".into());
        }
        let name = paint_text(ui.painter(), rect.left_center(), &l.items[c.item].name, Type::Caption.font(), p.text, (end - rect.left()) * 0.65);
        let x = name.right() + space::M;
        paint_text(ui.painter(), pos2(x, rect.center().y), &facts.join(", "), Type::Caption.font(), p.text_weak, end - x);
    }

    pub(super) fn toggle_tile(&mut self) {
        self.view.tile = !self.view.tile;
        self.view.fit_pending = true;
    }

    pub(super) fn toggle_grid(&mut self, cx: &mut Cx) {
        self.view.grid = !self.view.grid;
        cx.prefs.textures.pixel_grid = self.view.grid;
    }
}

/// A thin gap between groups of tools.
pub fn line(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 18.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, palette().hairline));
}

/// A name in the top left corner of a view, or nothing where it would not fit.
fn tag(paint: &egui::Painter, view: Rect, text: &str) {
    if view.width() > 80.0 {
        tag_at(&paint.with_clip_rect(view.intersect(paint.clip_rect())), view.left_top() + vec2(8.0, 8.0), text);
    }
}

/// A small label over the picture, pushed back inside the view.
pub fn tag_at(paint: &egui::Painter, at: Pos2, text: &str) {
    let p = palette();
    let view = paint.clip_rect().shrink(4.0);
    let g = paint.layout_no_wrap(text.to_owned(), Type::Caption.font(), p.text);
    let mut r = Rect::from_min_size(at, g.size() + vec2(12.0, 6.0));
    if r.right() > view.right() {
        r = r.translate(vec2(view.right() - r.right(), 0.0));
    }
    if r.bottom() > view.bottom() {
        r = r.translate(vec2(0.0, view.bottom() - r.bottom()));
    }
    r = r.translate((view.min - r.min).max(Vec2::ZERO));
    paint.rect(r, 3.0, p.region.gamma_multiply(0.94), Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
    paint.galley(r.min + vec2(6.0, 3.0), g, p.text);
}

/// A drag in texels as pixel bounds inside the picture: left, top, right, bottom.
fn crop_bounds(a: Vec2, b: Vec2, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let c = |v: f32, most: u32| (v.round().max(0.0) as u32).min(most);
    (c(a.x.min(b.x), w), c(a.y.min(b.y), h), c(a.x.max(b.x), w), c(a.y.max(b.y), h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_stays_inside() {
        assert_eq!(crop_bounds(vec2(-5.0, 3.2), vec2(9.6, -1.0), 8, 8), (0, 0, 8, 3));
        assert_eq!(crop_bounds(vec2(2.0, 2.0), vec2(2.0, 2.0), 8, 8), (2, 2, 2, 2));
    }
}

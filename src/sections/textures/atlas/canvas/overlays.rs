//! What is drawn over the sheet: region frames and handles, names, the caption, and the backdrops.

use super::geometry::{Drag, HANDLES, corners, framed, handle_shown, handle_pos};
use super::*;

impl Editor {
    pub(super) fn overlays(&mut self, painter: &Painter, cx: &Cx, area: Rect, size: (u32, u32)) {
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
    pub(super) fn hover_tag(&self, painter: &Painter, resp: &egui::Response, pointer: Option<Pos2>) {
        if resp.dragged() || self.tool != Tool::Select || resp.context_menu_opened() {
            return;
        }
        let Some(sheet) = self.project.sheet() else { return };
        let Some((pos, r)) = pointer.zip(self.canvas_hover.and_then(|id| sheet.region(id))) else { return };
        let q = sheet.rect(r);
        tag_at(painter, pos + vec2(16.0, 18.0), &format!("{}\n{} \u{d7} {} at {}, {}", r.def.name, q.w, q.h, q.x, q.y));
    }

    /// The sheet and its size at the left, the pixel under the pointer at the right.
    pub(super) fn caption(&self, ui: &egui::Ui, rect: Rect) {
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
pub(super) fn tag_under(painter: &Painter, at: Pos2, text: &str) {
    let w = painter.layout_no_wrap(text.to_owned(), Type::Caption.font(), Color32::WHITE).size().x + 12.0;
    tag_at(painter, at + vec2(-w * 0.5, 8.0), text);
}

/// Diagonal lines across a rectangle, in step over the whole canvas.
pub(super) fn hatch(painter: &Painter, r: Rect, c: Color32) {
    const STEP: f32 = 12.0;
    let painter = painter.with_clip_rect(r.intersect(painter.clip_rect()));
    let first = ((r.left() + r.top()) / STEP).ceil() as i32;
    let last = ((r.right() + r.bottom()) / STEP).floor() as i32;
    for k in first..=last {
        let sum = k as f32 * STEP;
        painter.line_segment([pos2(sum - r.top(), r.top()), pos2(sum - r.bottom(), r.bottom())], Stroke::new(1.0, c));
    }
}

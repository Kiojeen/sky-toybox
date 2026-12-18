//! Drawing the timeline: rows, bars, the gutter, the notes and the heads that play them.

use super::*;

impl Roll {
    /// Rows, bars and beats.
    pub(super) fn ground(&self, ui: &egui::Ui, v: &View) {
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
    pub(super) fn gutter(&self, ui: &egui::Ui, v: &View, rect: Rect) {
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

    pub(super) fn note(&self, painter: &egui::Painter, n: &Note, pad: Pad, holds: bool, ink: Color32, picked: Option<Color32>) {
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

    pub(super) fn notes(&self, ui: &egui::Ui, v: &View) {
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
    pub(super) fn heads(&self, ui: &egui::Ui, v: &View, ruler: Rect) {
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

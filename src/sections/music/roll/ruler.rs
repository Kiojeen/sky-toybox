//! The ruler above the notes: bars and beats, the loop and the playing position.

use super::*;

impl Room {
    pub(super) fn ruler(&mut self, ui: &mut egui::Ui, rect: Rect, sheet: &music::Sheet) {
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
}

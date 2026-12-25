//! Floating panels, and dragging a tab to a new place.
use super::*;

impl<T: Panel> Dock<T> {
    /// Floating panels and the panel being dragged. Call after the centre view, so they lie on top.
    pub fn show_floats(&mut self, ui: &mut egui::Ui, area: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) {
        // On a phone they are among the names in the strip.
        if self.small.active {
            return;
        }
        let p = palette();
        let ctx = ui.ctx().clone();
        let top = self.float_top.take();
        for i in 0..self.layout.floats.len() {
            let Some(f) = self.layout.floats.get(i).cloned() else { break };
            let h = if f.collapsed { height::HEADER } else { f.size[1].clamp(160.0, (area.height() - 16.0).max(160.0)) };
            let size = vec2(f.size[0].clamp(SIDE_MIN, SIDE_MAX), h);
            // Always reachable, also after the window shrank.
            let limit = (area.max - vec2(size.x, height::HEADER)).max(area.min);
            let pos = (area.min + Vec2::from(f.pos)).clamp(area.min, limit);
            let rect = Rect::from_min_size(pos, size);
            let id = egui::Id::unique(("dock-float", f.panel));
            let mut close = false;
            let area_r = egui::Area::new(id).order(egui::Order::Middle).fixed_pos(pos).constrain(false).show(&ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().add(ui.visuals().window_shadow.as_shape(rect, 6));
                ui.painter().rect(rect, 6.0, p.region, Stroke::new(1.0, p.hairline), egui::StrokeKind::Outside);
                let header = Rect::from_min_size(rect.min, vec2(rect.width(), height::HEADER));
                let round = if f.collapsed { egui::CornerRadius::same(6) } else { egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 } };
                ui.painter().rect_filled(header, round, p.header);
                let r = ui
                    .interact(header, id.with("head"), Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::Grab);
                paint_text(ui.painter(), pos2(header.left() + 10.0, header.center().y), f.panel.title(), Type::Strong.font(), p.text, header.width() - 70.0);
                let mut bx = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_max(pos2(header.right() - 54.0, header.top() + 2.0), header.max))
                        .layout(egui::Layout::left_to_right(egui::Align::Min)),
                );
                bx.spacing_mut().item_spacing.x = 0.0;
                let (icon, tip) = if f.collapsed { (Icon::ChevronDown, "Expand") } else { (Icon::ChevronUp, "Collapse") };
                let toggle = icon_button(&mut bx, icon, tip).clicked() || r.double_clicked();
                close = icon_button(&mut bx, Icon::Close, "Close panel").clicked();
                if toggle && let Some(f) = self.layout.floats.get_mut(i) {
                    f.collapsed = !f.collapsed;
                    self.changed = true;
                }
                if r.drag_started() {
                    let grab = r.interact_pointer_pos().map_or(vec2(36.0, 14.0), |q| q - rect.min);
                    self.drag = Some(Drag { panel: f.panel, grab });
                }
                r.context_menu(|ui| self.tab_menu(ui, f.panel));
                if !f.collapsed {
                    let content = Rect::from_min_max(header.left_bottom(), rect.max - vec2(0.0, 4.0));
                    panel_body(ui, f.panel, content, body);
                    let corner = Rect::from_min_max(rect.max - vec2(14.0, 14.0), rect.max);
                    let g = ui.interact(corner, id.with("size"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeNwSe);
                    for k in [4.0, 8.0] {
                        let ink = if g.hovered() { p.text } else { p.text_weak };
                        ui.painter().line_segment([rect.max - vec2(k + 3.0, 3.0), rect.max - vec2(3.0, k + 3.0)], Stroke::new(1.0, ink));
                    }
                    if g.dragged()
                        && let (Some(q), Some(f)) = (g.interact_pointer_pos(), self.layout.floats.get_mut(i))
                    {
                        f.size = [(q.x - rect.left()).clamp(SIDE_MIN, SIDE_MAX), (q.y - rect.top()).max(160.0)];
                    }
                    if g.drag_stopped() {
                        self.changed = true;
                    }
                }
            });
            if top == Some(f.panel) {
                ctx.move_to_top(area_r.response.layer_id);
            }
            if close {
                self.close(f.panel);
                break;
            }
        }
        self.carry(&ctx, area);
    }

    pub(super) fn drop_at(&self, area: Rect, pointer: Pos2, grab: Vec2) -> Drop {
        for &(edge, i, rect) in &self.stack_rects {
            if !rect.contains(pointer) {
                continue;
            }
            if edge == Edge::Bottom || self.side(edge).collapsed {
                return Drop::Join(edge, i);
            }
            let t = (pointer.y - rect.top()) / rect.height().max(1.0);
            return match t {
                t if t > 0.72 => Drop::Split(edge, i + 1),
                t if t < 0.12 && pointer.y > rect.top() + height::HEADER => Drop::Split(edge, i),
                _ => Drop::Join(edge, i),
            };
        }
        if area.contains(pointer) {
            // An empty edge takes the panel too.
            if self.layout.left.empty() && pointer.x < area.left() + DOCK_ZONE {
                return Drop::Split(Edge::Left, 0);
            }
            if self.layout.right.empty() && pointer.x > area.right() - DOCK_ZONE {
                return Drop::Split(Edge::Right, 0);
            }
            if self.layout.bottom.empty() && pointer.y > area.bottom() - DOCK_ZONE {
                return Drop::Split(Edge::Bottom, 0);
            }
        }
        Drop::Float(pointer - grab)
    }

    pub(super) fn drop_rect(&self, area: Rect, drop: Drop) -> Option<Rect> {
        let of = |edge: Edge, i: usize| self.stack_rects.iter().find(|s| s.0 == edge && s.1 == i).map(|s| s.2);
        match drop {
            Drop::Join(edge, i) => of(edge, i),
            Drop::Split(edge, i) => Some(match (edge, of(edge, i.saturating_sub(1)).or(of(edge, 0))) {
                (Edge::Left | Edge::Right, Some(r)) if i > 0 => Rect::from_min_max(pos2(r.left(), r.center().y), r.max),
                (Edge::Left | Edge::Right, Some(r)) => Rect::from_min_max(r.min, pos2(r.right(), r.center().y)),
                (Edge::Bottom, Some(r)) => r,
                (Edge::Left, None) => Rect::from_min_size(area.min, vec2(300.0, area.height())),
                (Edge::Right, None) => Rect::from_min_max(pos2(area.right() - 300.0, area.top()), area.max),
                (Edge::Bottom, None) => Rect::from_min_max(pos2(area.left(), area.bottom() - 240.0), area.max),
            }),
            Drop::Float(_) => None,
        }
    }

    /// The panel in the user's hand: a ghost of its tab, the place it would go, the drop.
    pub(super) fn carry(&mut self, ctx: &egui::Context, area: Rect) {
        let Some(drag) = self.drag else { return };
        let Some(pointer) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            return;
        }
        let drop = self.drop_at(area, pointer, drag.grab);
        if ctx.input(|i| i.pointer.any_released()) || !ctx.input(|i| i.pointer.any_down()) {
            self.drag = None;
            let drop = match drop {
                Drop::Float(at) => Drop::Float(at - area.min.to_vec2()),
                d => d,
            };
            self.place(drag.panel, drop);
            return;
        }
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        let p = palette();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dock-carry")));
        if let Some(r) = self.drop_rect(area, drop) {
            painter.rect(r, 2.0, p.accent.gamma_multiply(0.16), Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
        }
        let galley = painter.layout_no_wrap(drag.panel.title().to_owned(), Type::Body.font(), p.text);
        let tag = Rect::from_min_size(pointer + vec2(12.0, 10.0), galley.size() + vec2(18.0, 10.0));
        painter.rect(tag, 4.0, p.header, Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
        painter.galley(tag.min + vec2(9.0, 5.0), galley, p.text);
        ctx.request_repaint();
    }

    pub(super) fn place(&mut self, panel: T, drop: Drop) {
        // Dropped back where it is: nothing changes.
        if let (Some((edge, i, _)), Drop::Join(e, k)) = (self.find(panel), drop)
            && edge == e
            && i == k
        {
            self.reveal(panel, edge);
            return;
        }
        let size = self.layout.floats.iter().find(|f| f.panel == panel).map_or([320.0, 420.0], |f| f.size);
        // Indices move when the panel's old stack empties, so remember the target by content.
        let anchor = match drop {
            Drop::Join(e, i) => self.side(e).stacks.get(i).and_then(|s| s.tabs.iter().find(|t| **t != panel)).copied(),
            _ => None,
        };
        self.remove(panel);
        match drop {
            Drop::Join(edge, _) => {
                let target = anchor.and_then(|a| self.find(a)).map(|(_, i, _)| i);
                self.open(edge);
                let side = self.side_mut(edge);
                match target.and_then(|i| side.stacks.get_mut(i)) {
                    Some(s) => {
                        s.tabs.push(panel);
                        s.front = s.tabs.len() - 1;
                    }
                    None => side.stacks.push(Stack::new([panel])),
                }
            }
            Drop::Split(edge, i) => {
                self.open(edge);
                let side = self.side_mut(edge);
                let i = i.min(side.stacks.len());
                side.stacks.insert(i, Stack::new([panel]));
            }
            Drop::Float(at) => {
                self.layout.floats.push(Float { panel, pos: [at.x, at.y], size, collapsed: false });
                self.float_top = Some(panel);
            }
        }
        self.tidy();
        self.changed = true;
    }
}

//! Where the sides and their stacks go in the window, and dragging their edges.
use super::*;

impl<T: Panel> Dock<T> {
    /// Which sides have to fold in this area, and the sizes of left, right and bottom.
    pub(super) fn fit(&self, area: Vec2) -> (Vec<Edge>, [f32; 3]) {
        let l = &self.layout;
        let mut folded = Vec::new();
        let mut open: Vec<Edge> = [Edge::Left, Edge::Right].into_iter().filter(|e| !self.side(*e).empty() && !self.side(*e).collapsed).collect();
        let rails = [&l.left, &l.right].iter().filter(|s| !s.empty() && s.collapsed).count() as f32 * RAIL;
        if open.len() == 2 && rails + 2.0 * SIDE_MIN + CENTRE_MIN.x > area.x {
            let gone = if self.wanted == Some(Edge::Right) { Edge::Left } else { Edge::Right };
            open.retain(|e| *e != gone);
            folded.push(gone);
        }
        let rails = rails + folded.len() as f32 * RAIL;
        // One side may take room from the centre, but only when the user asks for it.
        if let [edge] = open[..]
            && rails + SIDE_MIN + CENTRE_MIN.x > area.x
            && self.wanted != Some(edge)
        {
            open.clear();
            folded.push(edge);
        }
        let room = area.x - rails - CENTRE_MIN.x;
        let wish = |e: Edge| self.side(e).size.clamp(SIDE_MIN, SIDE_MAX);
        // Too narrow for what both ask: what each has above the least shrinks in proportion.
        let least = SIDE_MIN * open.len() as f32;
        let above: f32 = open.iter().map(|e| wish(*e) - SIDE_MIN).sum();
        let k = if above > 0.0 { ((room - least) / above).clamp(0.0, 1.0) } else { 0.0 };
        let width = |e: Edge| {
            if self.side(e).empty() {
                0.0
            } else if !open.contains(&e) {
                RAIL
            } else {
                (SIDE_MIN + (wish(e) - SIDE_MIN) * k).min((area.x - rails).max(0.0)).round()
            }
        };
        let (left, right) = (width(Edge::Left), width(Edge::Right));
        let bottom = if l.bottom.empty() {
            0.0
        } else if l.bottom.collapsed {
            height::HEADER
        } else if area.y < BOTTOM_MIN + CENTRE_MIN.y * 0.5 && self.wanted != Some(Edge::Bottom) {
            folded.push(Edge::Bottom);
            height::HEADER
        } else {
            let most = (area.y - CENTRE_MIN.y).max(BOTTOM_MIN);
            l.bottom.size.clamp(BOTTOM_MIN, most).min(area.y).round()
        };
        (folded, [left, right, bottom])
    }

    /// The sides' rectangles and the centre for a given area. Pure: same inputs, same output.
    pub(super) fn arrange(&self, area: Rect) -> (Rect, Rect, Rect, Rect) {
        let (_, [lw, rw, bh]) = self.fit(area.size());
        let left = Rect::from_min_size(area.min, vec2(lw, area.height()));
        let right = Rect::from_min_max(pos2((area.right() - rw).max(left.right()), area.top()), area.max);
        let mid = Rect::from_min_max(left.right_top(), right.left_bottom());
        let bottom = Rect::from_min_max(pos2(mid.left(), mid.bottom() - bh), mid.max);
        let centre = Rect::from_min_max(mid.min, pos2(mid.right(), bottom.top()));
        (left, right, bottom, centre)
    }

    pub(super) fn resize(&mut self, ui: &mut egui::Ui, edge: Edge, rect: Rect) {
        if rect.width() < 1.0 || rect.height() < 1.0 || self.is_folded(edge) {
            return;
        }
        let line = match edge {
            Edge::Left => Rect::from_x_y_ranges(rect.right() - SPLIT_GRAB * 0.5..=rect.right() + SPLIT_GRAB * 0.5, rect.y_range()),
            Edge::Right => Rect::from_x_y_ranges(rect.left() - SPLIT_GRAB * 0.5..=rect.left() + SPLIT_GRAB * 0.5, rect.y_range()),
            Edge::Bottom => Rect::from_x_y_ranges(rect.x_range(), rect.top() - SPLIT_GRAB * 0.5..=rect.top() + SPLIT_GRAB * 0.5),
        };
        let id = ui.scope_id().with(("dock-split", edge));
        // The grab zone reaches into the centre view, so it goes on its own layer above it.
        let r = egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(line.min)
            .constrain(false)
            .show(ui.ctx(), |ui| ui.allocate_exact_size(line.size(), Sense::drag()).1)
            .inner;
        let r = r.on_hover_cursor(if edge == Edge::Bottom { CursorIcon::ResizeVertical } else { CursorIcon::ResizeHorizontal });
        if r.dragged()
            && let Some(p) = r.interact_pointer_pos()
        {
            let side = self.side_mut(edge);
            side.size = match edge {
                Edge::Left => (p.x - rect.left()).clamp(SIDE_MIN, SIDE_MAX),
                Edge::Right => (rect.right() - p.x).clamp(SIDE_MIN, SIDE_MAX),
                Edge::Bottom => (rect.bottom() - p.y).max(BOTTOM_MIN),
            };
        }
        if r.drag_stopped() {
            self.changed = true;
        }
        if r.hovered() || r.dragged() {
            let x = palette().accent;
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, id.with("line")));
            match edge {
                Edge::Left => painter.vline(rect.right(), rect.y_range(), Stroke::new(2.0, x)),
                Edge::Right => painter.vline(rect.left(), rect.y_range(), Stroke::new(2.0, x)),
                Edge::Bottom => painter.hline(rect.x_range(), rect.top(), Stroke::new(2.0, x)),
            };
        }
    }

}

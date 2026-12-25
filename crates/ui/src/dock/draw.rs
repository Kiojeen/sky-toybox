//! Drawing the sides, stacks, tabs and rails.
use super::*;

impl<T: Panel> Dock<T> {
    /// Draws the docks in `area` with `body` drawing each visible panel, and returns the centre
    /// rectangle for the caller's own view. Call [`Dock::show_floats`] after the centre is drawn.
    pub fn show(&mut self, ui: &mut egui::Ui, area: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) -> Rect {
        let form = crate::form::Form::now(ui.ctx());
        self.small.active = form.is_small();
        if form.is_small() {
            return self.show_small(ui, area, form, body);
        }
        let (left, right, bottom, _) = self.arrange(area);
        self.folded = self.fit(area.size()).0;
        self.resize(ui, Edge::Left, left);
        self.resize(ui, Edge::Right, right);
        self.resize(ui, Edge::Bottom, bottom);
        // A drag above takes effect in this same frame.
        let (left, right, bottom, centre) = self.arrange(area);
        self.folded = self.fit(area.size()).0;
        self.centre = centre;
        self.stack_rects.clear();
        for (edge, rect) in [(Edge::Left, left), (Edge::Right, right), (Edge::Bottom, bottom)] {
            if rect.width() < 1.0 || rect.height() < 1.0 {
                continue;
            }
            self.draw_side(ui, edge, rect, body);
        }
        centre
    }

    pub(super) fn draw_side(&mut self, ui: &mut egui::Ui, edge: Edge, rect: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) {
        let p = palette();
        ui.painter().rect_filled(rect, 0.0, p.region);
        let hair = Stroke::new(1.0, p.hairline);
        match edge {
            Edge::Left => ui.painter().vline(rect.right() - 0.5, rect.y_range(), hair),
            Edge::Right => ui.painter().vline(rect.left() + 0.5, rect.y_range(), hair),
            Edge::Bottom => ui.painter().hline(rect.x_range(), rect.top() + 0.5, hair),
        };
        if self.is_folded(edge) && edge != Edge::Bottom {
            self.draw_rail(ui, edge, rect);
            return;
        }
        let inner = match edge {
            Edge::Left => Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, rect.bottom())),
            Edge::Right => Rect::from_min_max(pos2(rect.left() + 1.0, rect.top()), rect.max),
            Edge::Bottom => Rect::from_min_max(pos2(rect.left(), rect.top() + 1.0), rect.max),
        };
        let side = self.side(edge);
        let collapsed = self.is_folded(edge);
        let total: f32 = side.stacks.iter().map(|s| s.share).sum();
        let count = side.stacks.len();
        let mut at = if edge == Edge::Bottom { inner.left() } else { inner.top() };
        for i in 0..count {
            let share = self.side(edge).stacks.get(i).map_or(1.0, |s| s.share) / total;
            let cell = if edge == Edge::Bottom {
                let w = if i + 1 == count { inner.right() - at } else { (inner.width() * share).round() };
                Rect::from_min_size(pos2(at, inner.top()), vec2(w, inner.height()))
            } else {
                let h = if i + 1 == count { inner.bottom() - at } else { (inner.height() * share).round() };
                Rect::from_min_size(pos2(inner.left(), at), vec2(inner.width(), h))
            };
            at = if edge == Edge::Bottom { cell.right() } else { cell.bottom() };
            self.stack_rects.push((edge, i, cell));
            self.draw_stack(ui, edge, i, cell, collapsed, body);
            if i + 1 < count && !collapsed {
                self.split_stacks(ui, edge, i, cell, if edge == Edge::Bottom { inner.width() } else { inner.height() }, total);
            }
        }
    }

    /// The line between two stacks of one side.
    pub(super) fn split_stacks(&mut self, ui: &mut egui::Ui, edge: Edge, i: usize, cell: Rect, length: f32, total: f32) {
        let vertical = edge == Edge::Bottom;
        let p = palette();
        let line = if vertical {
            ui.painter().vline(cell.right() - 0.5, cell.y_range(), Stroke::new(1.0, p.hairline));
            Rect::from_x_y_ranges(cell.right() - 4.0..=cell.right() + 4.0, cell.y_range())
        } else {
            ui.painter().hline(cell.x_range(), cell.bottom() - 0.5, Stroke::new(1.0, p.hairline));
            Rect::from_x_y_ranges(cell.x_range(), cell.bottom() - 4.0..=cell.bottom() + 4.0)
        };
        let r = ui
            .interact(line, ui.scope_id().with(("stack-split", edge, i)), Sense::drag())
            .on_hover_cursor(if vertical { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical });
        if r.dragged() {
            let d = r.drag_delta();
            let delta = (if vertical { d.x } else { d.y }) / length * total;
            let least = 0.12 * total;
            let stacks = &mut self.side_mut(edge).stacks;
            let sum = stacks[i].share + stacks[i + 1].share;
            stacks[i].share = (stacks[i].share + delta).clamp(least.min(sum * 0.5), (sum - least).max(sum * 0.5));
            stacks[i + 1].share = sum - stacks[i].share;
        }
        if r.drag_stopped() {
            self.changed = true;
        }
    }

    pub(super) fn draw_stack(
        &mut self,
        ui: &mut egui::Ui,
        edge: Edge,
        i: usize,
        rect: Rect,
        collapsed: bool,
        body: &mut dyn FnMut(&mut egui::Ui, T),
    ) {
        let p = palette();
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), height::HEADER));
        ui.painter().rect_filled(header, 0.0, p.header);
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        let Some(stack) = self.side(edge).stacks.get(i).cloned() else { return };
        // The collapse button sits in the first stack's header.
        let button_w = if i == 0 { 26.0 } else { 0.0 };
        let mut strip = Rect::from_min_max(header.min, pos2(header.right() - button_w, header.bottom()));

        let font = Type::Body.font();
        let widths: Vec<f32> = stack
            .tabs
            .iter()
            .map(|t| ui.painter().layout_no_wrap(t.title().to_owned(), font.clone(), p.text).size().x + 18.0)
            .collect();
        // Tabs that do not fit go into a menu at the end; the front tab always fits.
        let natural: f32 = widths.iter().sum();
        let overflow = natural > strip.width();
        if overflow {
            strip.max.x -= 24.0;
        }
        let mut order: Vec<usize> = Vec::new();
        let mut used = widths.get(stack.front).copied().unwrap_or(0.0);
        for j in 0..stack.tabs.len() {
            if j == stack.front {
                order.push(j);
            } else if !overflow || used + widths[j] <= strip.width() {
                used += widths[j];
                order.push(j);
            }
        }

        let mut x = strip.left();
        let mut pick = None;
        for &j in &order {
            let tab = stack.tabs[j];
            let cell = Rect::from_min_size(pos2(x, strip.top()), vec2(widths[j].min(strip.right() - x), strip.height()));
            x = cell.right();
            let front = j == stack.front && !collapsed;
            let r = ui
                .interact(cell, ui.scope_id().with(("dock-tab", tab)), Sense::click_and_drag())
                .on_hover_text(tab.purpose());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, front, tab.title()));
            if front {
                ui.painter().rect_filled(Rect::from_min_max(cell.min, pos2(cell.right(), cell.bottom())), 0.0, p.region);
                ui.painter().hline(cell.x_range(), cell.top() + 1.0, Stroke::new(2.0, p.accent));
            }
            let ink = if front || r.hovered() { p.text } else { p.text_weak };
            paint_text(ui.painter(), pos2(cell.left() + 9.0, cell.center().y), tab.title(), font.clone(), ink, cell.width() - 14.0);
            if r.has_focus() {
                ui.painter().rect_stroke(cell.shrink(2.0), 3.0, Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
            }
            if r.clicked() {
                pick = Some(j);
            }
            if r.double_clicked() {
                if collapsed {
                    self.open(edge);
                } else {
                    self.fold(edge);
                }
            }
            if r.drag_started() {
                self.drag = Some(Drag { panel: tab, grab: vec2(36.0, height::HEADER * 0.5) });
            }
            r.context_menu(|ui| self.tab_menu(ui, tab));
        }
        if overflow {
            let more = Rect::from_min_size(pos2(strip.right(), strip.top()), vec2(24.0, strip.height()));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(more));
            let r = icon_button(&mut child, Icon::More, "More panels");
            egui::Popup::menu(&r).show(|ui| {
                for (j, tab) in stack.tabs.iter().enumerate() {
                    if !order.contains(&j) && ui.button(tab.title()).on_hover_text(tab.purpose()).clicked() {
                        pick = Some(j);
                        ui.close();
                    }
                }
            });
        }
        if i == 0 {
            let b = Rect::from_min_size(pos2(header.right() - 26.0, header.top() + 2.0), vec2(24.0, 24.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b));
            let icon = match (edge, collapsed) {
                (Edge::Left, _) => Icon::ChevronLeft,
                (Edge::Right, _) => Icon::ChevronRight,
                (Edge::Bottom, false) => Icon::ChevronDown,
                (Edge::Bottom, true) => Icon::ChevronUp,
            };
            if icon_button(&mut child, icon, if collapsed { "Expand" } else { "Collapse" }).clicked() {
                if collapsed {
                    self.open(edge);
                } else {
                    self.fold(edge);
                }
            }
        }
        if let Some(j) = pick {
            if let Some(s) = self.side_mut(edge).stacks.get_mut(i) {
                s.front = j;
            }
            self.open(edge);
        }
        if collapsed {
            return;
        }
        let Some(&tab) = stack.tabs.get(stack.front) else { return };
        let content = Rect::from_min_max(header.left_bottom(), rect.max);
        panel_body(ui, tab, content, body);
    }

    /// Where a tab can go without dragging.
    pub(super) fn tab_menu(&mut self, ui: &mut egui::Ui, panel: T) {
        for (edge, label) in [(Edge::Left, "Dock left"), (Edge::Right, "Dock right"), (Edge::Bottom, "Dock at the bottom")] {
            let here = self.find(panel).is_some_and(|(e, ..)| e == edge);
            if ui.add_enabled(!here, egui::Button::new(label)).clicked() {
                self.place(panel, Drop::Join(edge, 0));
                ui.close();
            }
        }
        if ui.button("Float").clicked() {
            let c = self.centre.center() - vec2(150.0, 180.0);
            self.place(panel, Drop::Float(c));
            ui.close();
        }
        ui.separator();
        if ui.button("Close panel").clicked() {
            self.close(panel);
            ui.close();
        }
    }

    /// A collapsed side: a thin rail with the tab names turned on their side.
    pub(super) fn draw_rail(&mut self, ui: &mut egui::Ui, edge: Edge, rect: Rect) {
        let p = palette();
        self.stack_rects.push((edge, 0, rect));
        let b = Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(24.0, 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b));
        let icon = if edge == Edge::Left { Icon::ChevronRight } else { Icon::ChevronLeft };
        if icon_button(&mut child, icon, "Expand").clicked() {
            self.open(edge);
        }
        let mut y = rect.top() + height::HEADER + space::XS;
        let stacks = self.side(edge).stacks.clone();
        for (i, stack) in stacks.iter().enumerate() {
            for (j, tab) in stack.tabs.iter().enumerate() {
                let galley = ui.painter().layout_no_wrap(tab.title().to_owned(), Type::Body.font(), p.text);
                let cell = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), galley.size().x + 18.0));
                y = cell.bottom();
                let r = ui
                    .interact(cell, ui.scope_id().with(("dock-rail", *tab)), Sense::click_and_drag())
                    .on_hover_text(tab.purpose());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, false, tab.title()));
                if r.hovered() {
                    ui.painter().rect_filled(cell, 0.0, p.widget);
                }
                let ink = if r.hovered() || j == stack.front { p.text } else { p.text_weak };
                let galley = ui.painter().layout_no_wrap(tab.title().to_owned(), Type::Body.font(), ink);
                // A quarter turn clockwise: the text runs down from its top-right corner.
                let pos = pos2(cell.center().x + galley.size().y * 0.5, cell.top() + 9.0);
                ui.painter().add(egui::epaint::TextShape::new(pos, galley, ink).with_angle(std::f32::consts::FRAC_PI_2));
                if r.clicked() {
                    self.side_mut(edge).stacks[i].front = j;
                    self.open(edge);
                }
                if r.drag_started() {
                    self.drag = Some(Drag { panel: *tab, grab: vec2(36.0, height::HEADER * 0.5) });
                }
            }
            y += space::S;
        }
    }
}

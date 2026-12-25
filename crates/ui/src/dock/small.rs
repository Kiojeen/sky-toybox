//! The docks on a phone: one panel at a time, below the view or beside it, with all their names in
//! a strip to tap. Upright it is a sheet that a finger pulls up over the view or down out of the
//! way. The arrangement for large windows is left as it is.
use super::*;
use crate::form::Form;

/// The strip with the names, tall enough for a finger.
const STRIP: f32 = 40.0;
/// The sheet's upper edge with the mark that says it can be pulled.
const HANDLE: f32 = 14.0;
/// Where the sheet stops: half of the height, or nearly all of it.
const HALF: f32 = 0.5;
const FULL: f32 = 0.86;
/// Points per second that send the sheet to its next stop wherever it was let go.
const FLICK: f32 = 500.0;
/// What the view keeps of the height or width, however far the panel is pulled.
const VIEW_MIN: f32 = 96.0;
/// The strip's end when the panel is closed on a phone held sideways.
const CLOSED: f32 = 40.0;

#[derive(Clone, Debug)]
pub(super) struct Small<T> {
    /// The window had a phone's shape in the last frame.
    pub active: bool,
    pub front: Option<T>,
    pub closed: bool,
    /// The panel's part of the height, and of the width when held sideways.
    share: [f32; 2],
    /// The sheet is under the finger, which took it this far below its upper edge.
    pulled: Option<f32>,
}

impl<T> Default for Small<T> {
    fn default() -> Self {
        Self { active: false, front: None, closed: false, share: [HALF, 0.48], pulled: None }
    }
}

impl<T: Panel> Dock<T> {
    /// Every open panel, in the order of the sides.
    fn all(&self) -> Vec<T> {
        let sides = [&self.layout.left, &self.layout.right, &self.layout.bottom];
        let docked = sides.into_iter().flat_map(|s| &s.stacks).flat_map(|s| &s.tabs).copied();
        docked.chain(self.layout.floats.iter().map(|f| f.panel)).collect()
    }

    /// The panel to begin with: what the user would see on the side that is open first.
    fn first(&self) -> Option<T> {
        let side = self.side(self.wanted.unwrap_or(Edge::Left));
        side.stacks.first().and_then(|s| s.tabs.get(s.front)).copied().or_else(|| self.all().first().copied())
    }

    /// The view, the strip and the panel. Pure, as the arrangement for large windows is.
    pub(super) fn arrange_small(&self, area: Rect, form: Form) -> (Rect, Rect, Rect) {
        if self.all().is_empty() {
            return (area, Rect::NOTHING, Rect::NOTHING);
        }
        let closed = self.small.closed;
        if form == Form::Low {
            let most = (area.width() - VIEW_MIN).max(0.0);
            let w = if closed { CLOSED } else { (area.width() * self.small.share[1]).max(SIDE_MIN).min(most) };
            let panel = Rect::from_min_max(pos2((area.right() - w).round(), area.top()), area.max);
            let view = Rect::from_min_max(area.min, panel.left_bottom());
            let strip = Rect::from_min_size(panel.min, vec2(panel.width(), if closed { panel.height() } else { STRIP }));
            return (view, strip, if closed { Rect::NOTHING } else { Rect::from_min_max(strip.left_bottom(), panel.max) });
        }
        // While the keyboard is up there is little room, and it is the panel that is typed into.
        let head = HANDLE + STRIP;
        let most = (area.height() - VIEW_MIN).max(head);
        let h = match (closed, self.small.pulled) {
            (true, None) => head,
            (_, Some(_)) => (area.height() * self.small.share[0]).clamp(head, most),
            (false, None) => (area.height() * self.small.share[0]).max(190.0).min(most),
        };
        let top = (area.bottom() - h).round();
        let strip = Rect::from_min_size(pos2(area.left(), top + HANDLE), vec2(area.width(), STRIP));
        let view = Rect::from_min_max(area.min, pos2(area.right(), top));
        let shut = closed && self.small.pulled.is_none();
        (view, strip, if shut { Rect::NOTHING } else { Rect::from_min_max(strip.left_bottom(), area.max) })
    }

    pub(super) fn show_small(&mut self, ui: &mut egui::Ui, area: Rect, form: Form, body: &mut dyn FnMut(&mut egui::Ui, T)) -> Rect {
        let all = self.all();
        if !self.small.front.is_some_and(|f| all.contains(&f)) {
            self.small.front = self.first();
        }
        self.stack_rects.clear();
        let (view, strip, panel) = self.arrange_small(area, form);
        self.centre = view;
        let Some(front) = self.small.front else { return view };
        let p = palette();
        let head = if form == Form::Low { strip } else { strip.with_min_y(strip.top() - HANDLE) };
        ui.painter().rect_filled(strip.union(panel), 0.0, p.region);
        ui.painter().rect_filled(head, 0.0, p.header);
        let edge = Stroke::new(1.0, p.hairline);
        if form == Form::Low {
            ui.painter().vline(strip.left() + 0.5, area.y_range(), edge);
        } else {
            ui.painter().hline(head.x_range(), head.top() + 0.5, edge);
        }
        self.strip(ui, strip, form, &all, front);
        if panel.is_positive() {
            if front.flows() {
                panel_body(ui, front, panel, &mut |ui, t| crate::form::flowing(ui, "all", |ui| body(ui, t)));
            } else {
                panel_body(ui, front, panel, body);
            }
        }
        if form == Form::Low {
            self.pull_aside(ui, area, strip);
        } else {
            self.pull(ui, area, head);
        }
        view
    }

    /// The names of the panels, sliding sideways where there is no room for all, and the button
    /// that closes the panel.
    fn strip(&mut self, ui: &mut egui::Ui, rect: Rect, form: Form, all: &[T], front: T) {
        let p = palette();
        let closed = self.small.closed;
        let end = Rect::from_min_max(pos2(rect.right() - CLOSED, rect.top()), pos2(rect.right(), rect.top() + STRIP));
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("fold").max_rect(end).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)));
        let icon = match (form, closed) {
            (Form::Low, false) => Icon::ChevronRight,
            (Form::Low, true) => Icon::ChevronLeft,
            (_, false) => Icon::ChevronDown,
            (_, true) => Icon::ChevronUp,
        };
        if icon_button(&mut c, icon, if closed { "Show the panel" } else { "Only the view" }).clicked() {
            self.small.closed = !closed;
        }
        if closed && form == Form::Low {
            return;
        }
        let names = Rect::from_min_max(rect.min, end.left_bottom());
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("names").max_rect(names).layout(egui::Layout::left_to_right(egui::Align::Min)));
        c.set_clip_rect(names.intersect(ui.clip_rect()));
        let bar = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
        egui::ScrollArea::horizontal().id_salt("panel-names").scroll_bar_visibility(bar).show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for &tab in all {
                let font = Type::Body.font();
                let w = ui.painter().layout_no_wrap(tab.title().to_owned(), font.clone(), p.text).size().x + 24.0;
                let (cell, r) = ui.allocate_exact_size(vec2(w, STRIP), Sense::click());
                let on = tab == front && !closed;
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, tab.title()));
                if on {
                    ui.painter().rect_filled(cell, 0.0, p.region);
                    ui.painter().hline(cell.x_range(), cell.top() + 1.0, Stroke::new(2.0, p.accent));
                }
                let ink = if on || r.hovered() { p.text } else { p.text_weak };
                paint_text(ui.painter(), pos2(cell.left() + 12.0, cell.center().y), tab.title(), font, ink, w);
                if r.clicked() {
                    // A tap on the open one closes it, as the button at the end does.
                    self.small.closed = on;
                    self.small.front = Some(tab);
                    r.scroll_to_me(None);
                }
            }
        });
    }

    /// The sheet follows a finger that began on its handle or on the names and goes up or down.
    /// Let go, it stays at the nearest of its stops, or the next one after a flick.
    fn pull(&mut self, ui: &mut egui::Ui, area: Rect, head: Rect) {
        let id = ui.scope_id().with("pull");
        let r = ui.interact(head.with_max_y(head.top() + HANDLE), id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Pull the panel up or down"));
        let p = palette();
        let ink = if self.small.pulled.is_some() { p.accent } else { p.text_weak.gamma_multiply(0.7) };
        let mark = Rect::from_center_size(pos2(head.center().x, head.top() + 7.0), vec2(36.0, 4.0));
        ui.painter().rect_filled(mark, 2.0, ink);
        if r.clicked() {
            self.small.closed = !self.small.closed;
            return;
        }
        let (from, at, down, speed) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity().y));
        if self.small.pulled.is_none() {
            let (Some(from), Some(at)) = (from, at) else { return };
            let by = at - from;
            let begins = down && by.y.abs() > 8.0 && by.y.abs() > by.x.abs() * 1.2 && head.contains(from);
            // Not under a menu or a dialog that lies over the panel.
            if !begins || ui.ctx().layer_id_at(from).is_some_and(|l| l != ui.layer_id()) {
                return;
            }
            self.small.pulled = Some(from.y - head.top());
        }
        let Some(off) = self.small.pulled else { return };
        if let Some(at) = at.filter(|_| down) {
            self.small.share[0] = ((area.bottom() - at.y + off) / area.height().max(1.0)).clamp(0.0, FULL);
            ui.ctx().request_repaint();
            return;
        }
        self.small.pulled = None;
        let stops = [0.0, HALF, FULL];
        let share = self.small.share[0];
        let to = if speed < -FLICK {
            stops.into_iter().find(|s| *s > share).unwrap_or(FULL)
        } else if speed > FLICK {
            stops.into_iter().rev().find(|s| *s < share).unwrap_or(0.0)
        } else {
            stops.into_iter().min_by(|a, b| (a - share).abs().total_cmp(&(b - share).abs())).unwrap_or(HALF)
        };
        self.small.closed = to == 0.0;
        // Opened again by a tap, it comes back to half.
        self.small.share[0] = if to == 0.0 { HALF } else { to };
        phone::feel(phone::Touch::Tick);
        ui.ctx().request_repaint();
    }

    /// The edge between the view and the panel beside it, to pull.
    fn pull_aside(&mut self, ui: &mut egui::Ui, area: Rect, strip: Rect) {
        if self.small.closed {
            return;
        }
        // Wider than what is seen of it, and mostly on the view's side: the names are next to it.
        let grip = Rect::from_center_size(pos2(strip.left() - 6.0, area.center().y), vec2(20.0, 72.0));
        let r = egui::Area::new(ui.scope_id().with("pull"))
            .order(egui::Order::Middle)
            .fixed_pos(grip.min)
            .constrain(false)
            .show(ui.ctx(), |ui| ui.allocate_exact_size(grip.size(), Sense::drag()).1)
            .inner;
        let p = palette();
        let painter = ui.ctx().layer_painter(r.layer_id);
        let ink = if r.dragged() { p.accent } else { p.text_weak.gamma_multiply(0.7) };
        painter.rect_filled(Rect::from_center_size(grip.center(), vec2(4.0, 32.0)), 2.0, ink);
        if r.dragged()
            && let Some(at) = r.interact_pointer_pos()
        {
            self.small.share[1] = ((area.right() - at.x) / area.width()).clamp(0.2, 0.9);
        }
    }
}

//! The docks on a phone: one panel at a time, below the view or beside it, with all their names in
//! a strip to tap. The arrangement for large windows is left as it is.
use super::*;
use crate::form::Form;

/// The strip with the names, tall enough for a finger.
const STRIP: f32 = 38.0;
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
}

impl<T> Default for Small<T> {
    fn default() -> Self {
        Self { active: false, front: None, closed: false, share: [0.5, 0.48] }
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
        let most = (area.height() - VIEW_MIN).max(STRIP);
        let h = if closed { STRIP } else { (area.height() * self.small.share[0]).max(190.0).min(most) };
        let strip = Rect::from_min_size(pos2(area.left(), (area.bottom() - h).round()), vec2(area.width(), STRIP));
        let view = Rect::from_min_max(area.min, strip.right_top());
        (view, strip, if closed { Rect::NOTHING } else { Rect::from_min_max(strip.left_bottom(), area.max) })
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
        ui.painter().rect_filled(strip.union(panel), 0.0, p.region);
        ui.painter().rect_filled(strip, 0.0, p.header);
        let edge = Stroke::new(1.0, p.hairline);
        if form == Form::Low {
            ui.painter().vline(strip.left() + 0.5, area.y_range(), edge);
        } else {
            ui.painter().hline(strip.x_range(), strip.top() + 0.5, edge);
        }
        self.strip(ui, strip, form, &all, front);
        if panel.is_positive() {
            panel_body(ui, front, panel, body);
        }
        self.pull(ui, area, strip, form);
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

    /// The edge between the view and the panel, to pull.
    fn pull(&mut self, ui: &mut egui::Ui, area: Rect, strip: Rect, form: Form) {
        if self.small.closed {
            return;
        }
        // Wider than what is seen of it, and mostly on the view's side: the names are next to it.
        let grip = if form == Form::Low {
            Rect::from_center_size(pos2(strip.left() - 6.0, area.center().y), vec2(20.0, 72.0))
        } else {
            Rect::from_center_size(pos2(area.center().x, strip.top() - 6.0), vec2(96.0, 20.0))
        };
        let r = egui::Area::new(ui.scope_id().with("pull"))
            .order(egui::Order::Middle)
            .fixed_pos(grip.min)
            .constrain(false)
            .show(ui.ctx(), |ui| ui.allocate_exact_size(grip.size(), Sense::drag()).1)
            .inner;
        let p = palette();
        let bar = if form == Form::Low { vec2(4.0, 32.0) } else { vec2(36.0, 4.0) };
        let painter = ui.ctx().layer_painter(r.layer_id);
        let ink = if r.dragged() { p.accent } else { p.text_weak.gamma_multiply(0.7) };
        painter.rect_filled(Rect::from_center_size(grip.center(), bar), 2.0, ink);
        if r.dragged()
            && let Some(at) = r.interact_pointer_pos()
        {
            if form == Form::Low {
                self.small.share[1] = ((area.right() - at.x) / area.width()).clamp(0.2, 0.9);
            } else {
                self.small.share[0] = ((area.bottom() - at.y) / area.height()).clamp(0.2, 0.9);
            }
        }
    }
}

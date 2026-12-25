//! The docks on a phone: one panel at a time. Upright, the panels are a row of tools below the
//! view, and the one that is tapped comes up as a sheet that a finger pulls higher or away. Held
//! sideways, it is beside the view with the names above it. The arrangement for large windows is
//! left as it is.

use super::*;
use crate::form::Form;

/// The strip with the names beside the view, tall enough for a finger.
const STRIP: f32 = 40.0;
/// The row of tools below the view.
const TOOLS: f32 = 62.0;
/// What a row of tools that lies on the view keeps from its edges.
const INSET: f32 = 8.0;
/// The least width of a tool. A part of one more is seen where not all fit, which says that the
/// row slides.
const TOOL: f32 = 55.0;
/// The sheet's head: the mark that says it can be pulled, its name and its own buttons.
const HEAD: f32 = 52.0;
/// How round the sheet's upper corners are. The view goes on below them.
const ROUND: u8 = 16;
/// Seconds the sheet takes to come and go.
const SLIDE: f32 = 0.18;
/// Where the sheet stops: half of the height, or nearly all of it.
const HALF: f32 = 0.54;
const FULL: f32 = 0.9;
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
    /// The view goes on behind the tools.
    pub over: bool,
    /// The part of the view without tools on it.
    pub clear: Rect,
    /// Neither tools nor sheet, for a moment that belongs to the view.
    pub hidden: bool,
    /// The sheet is under the finger, which took it this far below its upper edge.
    pulled: Option<f32>,
}

impl<T> Default for Small<T> {
    fn default() -> Self {
        Self { active: false, front: None, closed: false, share: [HALF, 0.48], over: false, clear: Rect::NOTHING, hidden: false, pulled: None }
    }
}

fn open_id() -> egui::Id {
    egui::Id::unique("sheet-is-open")
}

/// Whether a sheet was open in the last frame. What is asked is forgotten, so a section without
/// sheets does not go on with the answer of another.
pub fn take_open(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(open_id())).unwrap_or(false)
}

impl<T: Panel> Dock<T> {
    /// Every open panel, in the order of the sides, or the ones chosen for a phone.
    fn all(&self) -> Vec<T> {
        if self.small.active
            && let Some(t) = self.phone
        {
            // A panel that is opened from elsewhere has its place for as long as it is open.
            let guest = self.small.front.filter(|f| !self.small.closed && !t.contains(f));
            return t.iter().copied().filter(|t| t.is_here()).chain(guest).collect();
        }
        let sides = [&self.layout.left, &self.layout.right, &self.layout.bottom];
        let docked = sides.into_iter().flat_map(|s| &s.stacks).flat_map(|s| &s.tabs).copied();
        docked.chain(self.layout.floats.iter().map(|f| f.panel)).collect()
    }

    /// The panel to begin with: what the user would see on the side that is open first.
    fn first(&self) -> Option<T> {
        if let Some(t) = self.phone {
            return t.iter().copied().find(|t| t.is_here());
        }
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
        let row = Rect::from_min_max(pos2(area.left(), area.bottom() - TOOLS), area.max);
        // While the keyboard is up there is little room, and it is the panel that is typed into.
        let most = (row.top() - area.top() - VIEW_MIN).max(HEAD);
        let h = match (closed, self.small.pulled) {
            (true, None) => 0.0,
            (_, Some(_)) => (area.height() * self.small.share[0]).clamp(0.0, most),
            (false, None) => (area.height() * self.small.share[0]).max(240.0).min(most),
        };
        self.arrange_sheet(area, row, h)
    }

    /// The view, the tools and the sheet when the sheet is `h` tall.
    fn arrange_sheet(&self, area: Rect, row: Rect, h: f32) -> (Rect, Rect, Rect) {
        if h < 1.0 {
            let low = if self.small.over { area.bottom() } else { row.top() };
            return (area.with_max_y(low), row, Rect::NOTHING);
        }
        let sheet = Rect::from_min_max(pos2(area.left(), (row.top() - h).round()), row.right_top());
        // A picture shows through above the round corners; what is worked in ends where they begin.
        let below = if self.small.over { f32::from(ROUND) } else { 0.0 };
        (area.with_max_y(sheet.top() + below), row, sheet)
    }

    pub(super) fn show_small(&mut self, ui: &mut egui::Ui, area: Rect, form: Form, body: &mut dyn FnMut(&mut egui::Ui, T)) -> Rect {
        let all = self.all();
        if !self.small.front.is_some_and(|f| all.contains(&f)) {
            self.small.front = self.first();
        }
        self.stack_rects.clear();
        if self.small.hidden || all.is_empty() {
            (self.centre, self.small.clear) = (area, area);
            return area;
        }
        let Some(front) = self.small.front else { return area };
        if form == Form::Low {
            return self.show_aside(ui, area, &all, front, body);
        }
        // Back closes the sheet, unless something lies over it.
        let over = ui.ctx().memory(|m| m.top_modal_layer().is_some()) || egui::Popup::is_any_open(ui.ctx());
        if !self.small.closed && !over && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.small.closed = true;
        }
        let (_, row, sheet) = self.arrange_small(area, form);
        let slide = if self.small.pulled.is_some() { 0.0 } else { SLIDE };
        let want = if sheet.is_positive() { sheet.height() } else { 0.0 };
        let h = ui.ctx().animate_value_with_time(ui.scope_id().with("sheet"), want, slide);
        let (view, row, sheet) = self.arrange_sheet(area, row, h);
        self.centre = view;
        let card = self.small.over && !sheet.is_positive();
        self.small.clear = if card { view.with_max_y(row.top() - INSET) } else { view };
        if !self.small.closed || self.small.pulled.is_some() {
            ui.data_mut(|d| d.insert_temp(open_id(), true));
        }
        if card {
            // On the view, which the section draws afterwards.
            let id = ui.scope_id().with("tools-layer");
            egui::Area::new(id).order(egui::Order::Middle).fixed_pos(row.min).constrain(false).show(ui.ctx(), |ui| {
                let card = row.translate(vec2(0.0, -INSET)).shrink2(vec2(INSET, 0.0));
                ui.set_clip_rect(card);
                let p = palette();
                ui.painter().rect(card, ROUND, p.region, Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
                ui.interact(card, id.with("back"), Sense::click_and_drag());
                self.tools(ui, card.shrink2(vec2(6.0, 0.0)), &all, front);
            });
        } else {
            let p = palette();
            ui.painter().rect_filled(row, 0.0, p.header);
            ui.painter().hline(row.x_range(), row.top() + 0.5, Stroke::new(1.0, p.hairline));
            self.tools(ui, row, &all, front);
        }
        if sheet.is_positive() {
            // The sheet lies over the view, which is drawn after it by the section.
            let id = ui.scope_id().with("sheet-layer");
            let p = palette();
            egui::Area::new(id).order(egui::Order::Middle).fixed_pos(sheet.min).constrain(false).movable(false).show(ui.ctx(), |ui| {
                ui.set_clip_rect(sheet);
                ui.set_min_size(sheet.size());
                // What is behind it gets neither taps nor swipes.
                ui.interact(sheet, id.with("back"), Sense::click_and_drag());
                let round = egui::CornerRadius { nw: ROUND, ne: ROUND, sw: 0, se: 0 };
                ui.painter().rect(sheet, round, p.region, Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
                let head = sheet.with_max_y(sheet.top() + HEAD);
                let inner = sheet.with_min_y(head.bottom());
                let buttons = self.head(ui, head, front);
                let before = crate::form::set_head(Some(buttons));
                if front.flows() {
                    panel_body(ui, front, inner, &mut |ui, t| crate::form::flowing(ui, "all", |ui| body(ui, t)));
                } else {
                    panel_body(ui, front, inner, body);
                }
                crate::form::set_head(before);
                self.pull(ui, area, head);
            });
        }
        view
    }

    /// Held sideways: the panel at the right, its names above it.
    fn show_aside(&mut self, ui: &mut egui::Ui, area: Rect, all: &[T], front: T, body: &mut dyn FnMut(&mut egui::Ui, T)) -> Rect {
        let form = Form::Low;
        let (view, strip, panel) = self.arrange_small(area, form);
        (self.centre, self.small.clear) = (view, view);
        let p = palette();
        ui.painter().rect_filled(strip.union(panel), 0.0, p.region);
        ui.painter().rect_filled(strip, 0.0, p.header);
        ui.painter().vline(strip.left() + 0.5, area.y_range(), Stroke::new(1.0, p.hairline));
        self.strip(ui, strip, form, all, front);
        if panel.is_positive() {
            if front.flows() {
                panel_body(ui, front, panel, &mut |ui, t| crate::form::flowing(ui, "all", |ui| body(ui, t)));
            } else {
                panel_body(ui, front, panel, body);
            }
        }
        self.pull_aside(ui, area, strip);
        view
    }

    /// The sheet's name and the button that closes it. Returns the room between them, where the
    /// panel can put buttons of its own.
    fn head(&mut self, ui: &mut egui::Ui, rect: Rect, front: T) -> Rect {
        let p = palette();
        let y = rect.center().y + 5.0;
        let close = Rect::from_center_size(pos2(rect.right() - 28.0, y), vec2(44.0, 40.0));
        let r = ui.interact(close, ui.scope_id().with("close"), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
        ui.painter().circle_filled(close.center(), 14.0, if r.is_pointer_button_down_on() { p.widget_active } else { p.widget });
        paint_icon(ui.painter(), Rect::from_center_size(close.center(), vec2(13.0, 13.0)), Icon::Close, p.text_weak);
        if r.clicked() {
            self.small.closed = true;
        }
        let name = ui.painter().text(pos2(rect.left() + 16.0, y), egui::Align2::LEFT_CENTER, front.title(), Type::Title.font(), p.text);
        Rect::from_min_max(pos2(name.right() + space::S, y - 20.0), pos2(close.left(), y + 20.0))
    }

    /// The panels as tools: a picture and a word each. The open one is lit, and a tap on it closes
    /// its sheet.
    fn tools(&mut self, ui: &mut egui::Ui, rect: Rect, all: &[T], front: T) {
        let p = palette();
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("tools").max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Min)));
        c.set_clip_rect(rect.intersect(ui.clip_rect()));
        let fit = (rect.width() / TOOL).floor().max(1.0);
        let w = if all.len() as f32 <= fit { rect.width() / all.len() as f32 } else { rect.width() / (fit - 0.5).max(1.0) };
        let bar = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
        egui::ScrollArea::horizontal().id_salt("panel-names").scroll_bar_visibility(bar).show(&mut c, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for &tab in all {
                let (cell, r) = ui.allocate_exact_size(vec2(w, TOOLS), Sense::click());
                let on = tab == front && !self.small.closed;
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, tab.title()));
                let ink = if on { p.accent } else if r.is_pointer_button_down_on() { p.text_weak } else { p.text };
                let icon = Rect::from_center_size(pos2(cell.center().x, cell.top() + 23.0), vec2(21.0, 21.0));
                paint_icon(ui.painter(), icon, tab.icon(), ink);
                let font = Type::Caption.font();
                ui.painter().text(pos2(cell.center().x, cell.bottom() - 15.0), egui::Align2::CENTER_CENTER, tab.title(), font, if on { p.accent } else { p.text_weak });
                if r.clicked() {
                    self.small.closed = on;
                    self.small.front = Some(tab);
                    r.scroll_to_me(None);
                }
            }
        });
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
        let r = ui.interact(head.with_max_y(head.top() + 16.0), id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Pull the panel up or down"));
        let p = palette();
        let ink = if self.small.pulled.is_some() { p.accent } else { p.text_weak.gamma_multiply(0.5) };
        let mark = Rect::from_center_size(pos2(head.center().x, head.top() + 7.0), vec2(36.0, 4.0));
        ui.painter().rect_filled(mark, 2.0, ink);
        if r.clicked() {
            self.small.closed = true;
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
            self.small.share[0] = ((area.bottom() - TOOLS - at.y + off) / area.height().max(1.0)).clamp(0.0, FULL);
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

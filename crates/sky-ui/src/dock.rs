//! Docked panels around a centre view.
//!
//! Panels are tabs. Tabs sit in stacks on the left, right and bottom edges (a side can hold two
//! stacks, one above the other) or float. Dragging a tab floats it, joins it to another stack or
//! splits a side; every arrangement serialises, so a section opens the way it was left.
//!
//! Sizes are decided here, before any content runs: a panel's rectangle is a function of the
//! window and the stored layout, never of what the panel draws. egui's own panels size
//! themselves from their content, which is why panels used to creep to their width over several
//! frames when opened.

use super::icon::{Icon, icon_button, paint_icon};
use super::theme::{Type, height, palette, space};
use super::widgets::paint_text;
use egui::{CursorIcon, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::hash::Hash;

/// A panel the dock can hold.
pub trait Panel: Copy + Eq + Hash + Debug + Serialize + for<'de> Deserialize<'de> + 'static {
    const ALL: &'static [Self];
    fn title(self) -> &'static str;
    /// One line for the tab's tooltip: what the panel is for.
    fn purpose(self) -> &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edge {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stack<T> {
    pub tabs: Vec<T>,
    #[serde(default)]
    pub front: usize,
    /// Share of the edge's length, relative to the other stacks there.
    #[serde(default = "one")]
    pub share: f32,
}

fn one() -> f32 {
    1.0
}

impl<T> Stack<T> {
    pub fn new(tabs: impl Into<Vec<T>>) -> Self {
        Self { tabs: tabs.into(), front: 0, share: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side<T> {
    pub stacks: Vec<Stack<T>>,
    /// Width of a left or right side, height of the bottom.
    pub size: f32,
    #[serde(default)]
    pub collapsed: bool,
}

impl<T> Side<T> {
    pub fn new(size: f32, stacks: impl Into<Vec<Stack<T>>>) -> Self {
        Self { stacks: stacks.into(), size, collapsed: false }
    }
    fn empty(&self) -> bool {
        self.stacks.iter().all(|s| s.tabs.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Float<T> {
    pub panel: T,
    /// Top-left corner, relative to the dock area.
    pub pos: [f32; 2],
    pub size: [f32; 2],
    #[serde(default)]
    pub collapsed: bool,
}

/// Where every panel is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: for<'a> Deserialize<'a>"))]
pub struct DockLayout<T> {
    pub left: Side<T>,
    pub right: Side<T>,
    pub bottom: Side<T>,
    #[serde(default = "Vec::new")]
    pub floats: Vec<Float<T>>,
}

const SIDE_MIN: f32 = 248.0;
const SIDE_MAX: f32 = 560.0;
const BOTTOM_MIN: f32 = 120.0;
/// The centre view keeps at least this much.
const CENTRE_MIN: Vec2 = vec2(320.0, 200.0);
const RAIL: f32 = 28.0;
/// Grab width of the line between a dock and the centre.
const SPLIT_GRAB: f32 = 7.0;
/// How close to an edge a dragged tab must be let go to dock there.
const DOCK_ZONE: f32 = 72.0;

#[derive(Clone, Copy, Debug)]
struct Drag<T> {
    panel: T,
    grab: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drop {
    /// Join the stack at this index of the edge.
    Join(Edge, usize),
    /// A new stack at this index of the edge.
    Split(Edge, usize),
    Float(Pos2),
}

/// A layout on screen.
#[derive(Clone, Debug)]
pub struct Dock<T: Panel> {
    pub layout: DockLayout<T>,
    drag: Option<Drag<T>>,
    stack_rects: Vec<(Edge, usize, Rect)>,
    centre: Rect,
    /// Set when the user changed the arrangement; cleared by [`Dock::take_changed`].
    changed: bool,
    float_top: Option<T>,
}

impl<T: Panel> Dock<T> {
    pub fn new(layout: DockLayout<T>) -> Self {
        let mut dock =
            Self { layout, drag: None, stack_rects: Vec::new(), centre: Rect::NOTHING, changed: false, float_top: None };
        dock.tidy();
        dock
    }

    /// True once after the user moved, resized, opened or closed something.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// The centre view's rectangle in the last frame.
    /// Has the layout saved, after it was replaced from outside.
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub fn centre(&self) -> Rect {
        self.centre
    }

    pub fn side(&self, edge: Edge) -> &Side<T> {
        match edge {
            Edge::Left => &self.layout.left,
            Edge::Right => &self.layout.right,
            Edge::Bottom => &self.layout.bottom,
        }
    }

    pub fn side_mut(&mut self, edge: Edge) -> &mut Side<T> {
        match edge {
            Edge::Left => &mut self.layout.left,
            Edge::Right => &mut self.layout.right,
            Edge::Bottom => &mut self.layout.bottom,
        }
    }

    /// Drops duplicates and empty stacks, and repairs a layout from an older version or an
    /// edited file.
    fn tidy(&mut self) {
        let mut seen: Vec<T> = Vec::new();
        for edge in [Edge::Left, Edge::Right, Edge::Bottom] {
            let side = self.side_mut(edge);
            for s in &mut side.stacks {
                s.tabs.retain(|t| {
                    let fresh = !seen.contains(t);
                    if fresh {
                        seen.push(*t);
                    }
                    fresh
                });
                s.front = s.front.min(s.tabs.len().saturating_sub(1));
                if !s.share.is_finite() || s.share <= 0.0 {
                    s.share = 1.0;
                }
            }
            side.stacks.retain(|s| !s.tabs.is_empty());
            if !side.size.is_finite() {
                side.size = 300.0;
            }
        }
        self.layout.floats.retain(|f| {
            let fresh = !seen.contains(&f.panel);
            if fresh {
                seen.push(f.panel);
            }
            fresh
        });
    }

    fn find(&self, panel: T) -> Option<(Edge, usize, usize)> {
        [Edge::Left, Edge::Right, Edge::Bottom].into_iter().find_map(|edge| {
            self.side(edge)
                .stacks
                .iter()
                .enumerate()
                .find_map(|(i, s)| s.tabs.iter().position(|t| *t == panel).map(|j| (edge, i, j)))
        })
    }

    /// In the layout at all, docked or floating.
    pub fn contains(&self, panel: T) -> bool {
        self.find(panel).is_some() || self.layout.floats.iter().any(|f| f.panel == panel)
    }

    /// Its content is on screen.
    pub fn is_showing(&self, panel: T) -> bool {
        if let Some((edge, i, j)) = self.find(panel) {
            let side = self.side(edge);
            return !side.collapsed && side.stacks[i].front == j;
        }
        self.layout.floats.iter().any(|f| f.panel == panel && !f.collapsed)
    }

    /// Brings a panel to the front, opening its side; a panel that was closed docks on `home`.
    pub fn reveal(&mut self, panel: T, home: Edge) {
        if let Some((edge, i, j)) = self.find(panel) {
            let side = self.side_mut(edge);
            side.collapsed = false;
            side.stacks[i].front = j;
        } else if let Some(f) = self.layout.floats.iter_mut().find(|f| f.panel == panel) {
            f.collapsed = false;
            self.float_top = Some(panel);
        } else {
            let side = self.side_mut(home);
            side.collapsed = false;
            match side.stacks.first_mut() {
                Some(s) => {
                    s.tabs.push(panel);
                    s.front = s.tabs.len() - 1;
                }
                None => side.stacks.push(Stack::new([panel])),
            }
        }
        self.changed = true;
    }

    /// Takes a panel off the screen.
    pub fn close(&mut self, panel: T) {
        self.remove(panel);
        self.changed = true;
    }

    fn remove(&mut self, panel: T) {
        for edge in [Edge::Left, Edge::Right, Edge::Bottom] {
            for s in &mut self.side_mut(edge).stacks {
                if let Some(j) = s.tabs.iter().position(|t| *t == panel) {
                    s.tabs.remove(j);
                    if s.front >= j && s.front > 0 {
                        s.front -= 1;
                    }
                }
            }
        }
        self.layout.floats.retain(|f| f.panel != panel);
        self.tidy();
    }

    /// Every side open, or every side collapsed.
    pub fn set_all_collapsed(&mut self, collapsed: bool) {
        for edge in [Edge::Left, Edge::Right, Edge::Bottom] {
            self.side_mut(edge).collapsed = collapsed;
        }
        self.changed = true;
    }

    /// The sides' rectangles and the centre for a given area. Pure: same inputs, same output.
    fn arrange(&self, area: Rect) -> (Rect, Rect, Rect, Rect) {
        let width_of = |side: &Side<T>| {
            if side.empty() {
                0.0
            } else if side.collapsed {
                RAIL
            } else {
                side.size.clamp(SIDE_MIN, SIDE_MAX)
            }
        };
        let (mut lw, mut rw) = (width_of(&self.layout.left), width_of(&self.layout.right));
        // Too narrow for both: the sides give way in proportion, so the centre stays usable.
        let room = (area.width() - CENTRE_MIN.x).max(0.0);
        if lw + rw > room && lw + rw > 0.0 {
            let k = room / (lw + rw);
            lw *= k;
            rw *= k;
        }
        let (lw, rw) = (lw.round(), rw.round());
        let bh = if self.layout.bottom.empty() {
            0.0
        } else if self.layout.bottom.collapsed {
            height::HEADER
        } else {
            let most = (area.height() - CENTRE_MIN.y).max(BOTTOM_MIN);
            self.layout.bottom.size.clamp(BOTTOM_MIN, most).round()
        };
        let left = Rect::from_min_size(area.min, vec2(lw, area.height()));
        let right = Rect::from_min_max(pos2(area.right() - rw, area.top()), area.max);
        let mid = Rect::from_min_max(left.right_top(), right.left_bottom());
        let bottom = Rect::from_min_max(pos2(mid.left(), mid.bottom() - bh), mid.max);
        let centre = Rect::from_min_max(mid.min, pos2(mid.right(), bottom.top()));
        (left, right, bottom, centre)
    }

    /// Draws the docks in `area` with `body` drawing each visible panel, and returns the centre
    /// rectangle for the caller's own view. Call [`Dock::show_floats`] after the centre is drawn.
    pub fn show(&mut self, ui: &mut egui::Ui, area: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) -> Rect {
        let (left, right, bottom, _) = self.arrange(area);
        self.resize(ui, Edge::Left, left);
        self.resize(ui, Edge::Right, right);
        self.resize(ui, Edge::Bottom, bottom);
        // A drag above takes effect in this same frame.
        let (left, right, bottom, centre) = self.arrange(area);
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

    fn resize(&mut self, ui: &mut egui::Ui, edge: Edge, rect: Rect) {
        if rect.width() < 1.0 || rect.height() < 1.0 || self.side(edge).collapsed {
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

    fn draw_side(&mut self, ui: &mut egui::Ui, edge: Edge, rect: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) {
        let p = palette();
        ui.painter().rect_filled(rect, 0.0, p.region);
        let hair = Stroke::new(1.0, p.hairline);
        match edge {
            Edge::Left => ui.painter().vline(rect.right() - 0.5, rect.y_range(), hair),
            Edge::Right => ui.painter().vline(rect.left() + 0.5, rect.y_range(), hair),
            Edge::Bottom => ui.painter().hline(rect.x_range(), rect.top() + 0.5, hair),
        };
        if self.side(edge).collapsed && edge != Edge::Bottom {
            self.draw_rail(ui, edge, rect);
            return;
        }
        let inner = match edge {
            Edge::Left => Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, rect.bottom())),
            Edge::Right => Rect::from_min_max(pos2(rect.left() + 1.0, rect.top()), rect.max),
            Edge::Bottom => Rect::from_min_max(pos2(rect.left(), rect.top() + 1.0), rect.max),
        };
        let side = self.side(edge);
        let collapsed = side.collapsed;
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
    fn split_stacks(&mut self, ui: &mut egui::Ui, edge: Edge, i: usize, cell: Rect, length: f32, total: f32) {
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

    fn draw_stack(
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
                self.side_mut(edge).collapsed = !collapsed;
                self.changed = true;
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
                self.side_mut(edge).collapsed = !collapsed;
                self.changed = true;
            }
        }
        if let Some(j) = pick {
            let side = self.side_mut(edge);
            side.collapsed = false;
            if let Some(s) = side.stacks.get_mut(i) {
                s.front = j;
            }
            self.changed = true;
        }
        if collapsed {
            return;
        }
        let Some(&tab) = stack.tabs.get(stack.front) else { return };
        let content = Rect::from_min_max(header.left_bottom(), rect.max);
        panel_body(ui, tab, content, body);
    }

    /// Where a tab can go without dragging.
    fn tab_menu(&mut self, ui: &mut egui::Ui, panel: T) {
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
    fn draw_rail(&mut self, ui: &mut egui::Ui, edge: Edge, rect: Rect) {
        let p = palette();
        self.stack_rects.push((edge, 0, rect));
        let b = Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(24.0, 24.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b));
        let icon = if edge == Edge::Left { Icon::ChevronRight } else { Icon::ChevronLeft };
        if icon_button(&mut child, icon, "Expand").clicked() {
            self.side_mut(edge).collapsed = false;
            self.changed = true;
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
                if r.hovered() {
                    ui.painter().rect_filled(cell, 0.0, p.widget);
                }
                let ink = if r.hovered() || j == stack.front { p.text } else { p.text_weak };
                let galley = ui.painter().layout_no_wrap(tab.title().to_owned(), Type::Body.font(), ink);
                // A quarter turn clockwise: the text runs down from its top-right corner.
                let pos = pos2(cell.center().x + galley.size().y * 0.5, cell.top() + 9.0);
                ui.painter().add(egui::epaint::TextShape::new(pos, galley, ink).with_angle(std::f32::consts::FRAC_PI_2));
                if r.clicked() {
                    let side = self.side_mut(edge);
                    side.collapsed = false;
                    side.stacks[i].front = j;
                    self.changed = true;
                }
                if r.drag_started() {
                    self.drag = Some(Drag { panel: *tab, grab: vec2(36.0, height::HEADER * 0.5) });
                }
            }
            y += space::S;
        }
    }

    /// Floating panels and the panel being dragged. Call after the centre view, so they lie on top.
    pub fn show_floats(&mut self, ui: &mut egui::Ui, area: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) {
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

    fn drop_at(&self, area: Rect, pointer: Pos2, grab: Vec2) -> Drop {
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

    fn drop_rect(&self, area: Rect, drop: Drop) -> Option<Rect> {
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
    fn carry(&mut self, ctx: &egui::Context, area: Rect) {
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

    fn place(&mut self, panel: T, drop: Drop) {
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
                let side = self.side_mut(edge);
                side.collapsed = false;
                match target.and_then(|i| side.stacks.get_mut(i)) {
                    Some(s) => {
                        s.tabs.push(panel);
                        s.front = s.tabs.len() - 1;
                    }
                    None => side.stacks.push(Stack::new([panel])),
                }
            }
            Drop::Split(edge, i) => {
                let side = self.side_mut(edge);
                side.collapsed = false;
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

/// Runs a panel's content in exactly `rect`, whatever it tries to take.
fn panel_body<T: Panel>(ui: &mut egui::Ui, panel: T, rect: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("panel", panel))
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    body(&mut child, panel);
}

/// A "Panels" menu: every panel of the dock with a check mark, in order.
pub fn panels_menu<T: Panel>(ui: &mut egui::Ui, dock: &mut Dock<T>, home: impl Fn(T) -> Edge) {
    for &panel in T::ALL {
        let on = dock.contains(panel);
        let r = ui.add(egui::Button::new(format!("      {}", panel.title())).min_size(vec2(180.0, height::CONTROL)));
        if on {
            let c = pos2(r.rect.left() + 16.0, r.rect.center().y);
            paint_icon(ui.painter(), Rect::from_center_size(c, vec2(12.0, 12.0)), Icon::Check, palette().text);
        }
        if r.on_hover_text(panel.purpose()).clicked() {
            if on {
                dock.close(panel);
            } else {
                dock.reveal(panel, home(panel));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    enum P {
        A,
        B,
        C,
        D,
    }

    impl Panel for P {
        const ALL: &'static [P] = &[P::A, P::B, P::C, P::D];
        fn title(self) -> &'static str {
            ["Alpha", "Beta", "Gamma", "Delta"][self as usize]
        }
        fn purpose(self) -> &'static str {
            "test"
        }
    }

    fn layout() -> DockLayout<P> {
        DockLayout {
            left: Side::new(300.0, [Stack::new([P::A, P::B])]),
            right: Side::new(320.0, [Stack::new([P::C])]),
            bottom: Side::new(200.0, [Stack::new([P::D])]),
            floats: vec![],
        }
    }

    fn frame(ctx: &egui::Context, dock: &mut Dock<P>, seen: &mut Vec<(P, Rect)>, size: Vec2) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let area = ui.max_rect();
            let mut body = |ui: &mut egui::Ui, p: P| {
                seen.push((p, ui.max_rect()));
                // Content that asks for far more room than the panel has.
                ui.label("a very long line that does not fit into any sensible panel ".repeat(6));
                ui.add_sized([900.0, 20.0], egui::Button::new("wide"));
            };
            dock.show(ui, area, &mut body);
            dock.show_floats(ui, area, &mut body);
        });
        out.textures_delta.clear();
    }

    /// A panel has its remembered size on the first frame it is open and keeps it.
    #[test]
    fn panels_open_at_their_size_and_never_settle() {
        let ctx = egui::Context::default();
        super::super::theme::install_fonts(&ctx);
        let mut dock = Dock::new(layout());
        dock.side_mut(Edge::Left).collapsed = true;
        for _ in 0..3 {
            frame(&ctx, &mut dock, &mut Vec::new(), vec2(1280.0, 720.0));
        }
        dock.reveal(P::B, Edge::Left);
        let mut first = None;
        for n in 0..10 {
            let mut seen = Vec::new();
            frame(&ctx, &mut dock, &mut seen, vec2(1280.0, 720.0));
            let rect = seen.iter().find(|(p, _)| *p == P::B).expect("panel shown").1;
            assert_eq!(*first.get_or_insert(rect), rect, "frame {n}");
        }
        assert_eq!(first.unwrap().width(), 299.0, "remembered width less its hairline");
    }

    #[test]
    fn the_centre_keeps_room_in_a_small_window() {
        let dock = Dock::new(layout());
        for w in [700.0, 1000.0, 1600.0, 2560.0] {
            let (l, r, b, c) = dock.arrange(Rect::from_min_size(Pos2::ZERO, vec2(w, 640.0)));
            assert!(c.width() >= CENTRE_MIN.x - 1.0, "{w}: {c:?}");
            assert!(c.height() >= CENTRE_MIN.y);
            assert_eq!(l.right(), c.left());
            assert_eq!(r.left(), c.right());
            assert_eq!(b.top(), c.bottom());
        }
    }

    #[test]
    fn panels_move_between_stacks_and_survive_saving() {
        let mut dock = Dock::new(layout());
        dock.place(P::C, Drop::Join(Edge::Left, 0));
        assert!(dock.layout.right.empty());
        assert!(dock.is_showing(P::C));
        dock.place(P::C, Drop::Split(Edge::Left, 1));
        assert_eq!(dock.layout.left.stacks.len(), 2);
        dock.place(P::D, Drop::Float(pos2(40.0, 40.0)));
        assert!(dock.is_showing(P::D) && dock.layout.bottom.empty());
        dock.close(P::A);
        assert!(!dock.contains(P::A));
        dock.reveal(P::A, Edge::Right);
        assert!(dock.is_showing(P::A));
        let json = serde_json::to_string(&dock.layout).unwrap();
        let back: DockLayout<P> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, dock.layout);
        // Every panel is somewhere exactly once.
        let dup = Dock::new(DockLayout { right: Side::new(300.0, [Stack::new([P::A, P::A])]), ..layout() });
        assert!(dup.layout.right.empty());
    }
}

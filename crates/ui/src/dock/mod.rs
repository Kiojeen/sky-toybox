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
//!
//! A window of a phone's shape shows one panel at a time ([`small`]).

use super::icon::{Icon, icon_button, paint_icon};
use super::theme::{Type, height, palette, space};
use super::widgets::paint_text;
use egui::{CursorIcon, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::hash::Hash;

mod arrange;
mod draw;
mod floating;
mod small;

pub use small::take_open;

/// A panel the dock can hold.
pub trait Panel: Copy + Eq + Hash + Debug + Serialize + for<'de> Deserialize<'de> + 'static {
    const ALL: &'static [Self];
    fn title(self) -> &'static str;
    /// What stands for it in the row of tools on a phone.
    fn icon(self) -> Icon {
        Icon::List
    }
    /// One line for the tab's tooltip: what the panel is for.
    fn purpose(self) -> &'static str;
    /// Whether this device can do what the panel is for. One that cannot does not show it.
    fn is_here(self) -> bool {
        true
    }
    /// Whether the panel is a list with things above it. On a phone all of that scrolls as one,
    /// or the list would have no room. Its body asks [`crate::form::flows`].
    fn flows(self) -> bool {
        false
    }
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
/// The centre view keeps at least this much, unless the user opens a panel over it.
const CENTRE_MIN: Vec2 = vec2(320.0, 200.0);
/// The least a panel's content is laid out in. A smaller window cuts it off instead, so
/// content never has to cope with no room at all.
const BODY_MIN: Vec2 = vec2(SIDE_MIN - 1.0, 64.0);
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
    /// Sides folded to their rails because the window is too small. Not part of the layout: they
    /// come back with the room.
    folded: Vec<Edge>,
    /// The side opened last, which stays when there is not room for all.
    wanted: Option<Edge>,
    small: small::Small<T>,
    /// The panels a phone shows, in its order, where not all of them make sense there.
    phone: Option<&'static [T]>,
}

impl<T: Panel> Dock<T> {
    pub fn new(layout: DockLayout<T>) -> Self {
        let mut dock =
            Self { layout, drag: None, stack_rects: Vec::new(), centre: Rect::NOTHING, changed: false, float_top: None, folded: Vec::new(), wanted: None, small: Default::default(), phone: None };
        dock.tidy();
        dock
    }

    /// Names the side that stays open where there is not room for all.
    pub fn keeping(mut self, edge: Edge) -> Self {
        self.wanted = Some(edge);
        self
    }

    /// The panels for a phone, the one most people come for first.
    pub fn on_phones(mut self, tools: &'static [T]) -> Self {
        self.phone = Some(tools);
        self
    }

    /// On a phone no panel is open until one is asked for: the view is what the section is about.
    pub fn shut_on_phones(mut self) -> Self {
        self.small.closed = true;
        self
    }

    /// On a phone the view goes on behind the tools, for a picture that fills the screen.
    pub fn over_the_view(mut self) -> Self {
        self.small.over = true;
        self
    }

    /// The part of the view that no tool lies on, on a phone.
    pub fn clear(&self) -> Rect {
        self.small.clear
    }

    /// Whether a panel is open on a phone.
    pub fn is_open(&self) -> bool {
        self.small.active && !self.small.closed
    }

    /// Leaves the whole area to the view on a phone, or gives the tools back.
    pub fn hide(&mut self, hidden: bool) {
        self.small.hidden = hidden;
    }

    /// Puts the panel on a phone away. Does nothing to the arrangement for large windows.
    pub fn shut(&mut self) {
        self.small.closed = true;
    }

    /// True once after the user moved, resized, opened or closed something.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Has the layout saved, after it was replaced from outside.
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    /// The centre view's rectangle in the last frame.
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
                    let fresh = !seen.contains(t) && t.is_here();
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
            let fresh = !seen.contains(&f.panel) && f.panel.is_here();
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
        if self.small.active {
            return !self.small.closed && self.small.front == Some(panel);
        }
        if let Some((edge, i, j)) = self.find(panel) {
            let side = self.side(edge);
            return !self.is_folded(edge) && side.stacks[i].front == j;
        }
        self.layout.floats.iter().any(|f| f.panel == panel && !f.collapsed)
    }

    /// Only a rail or a header, by choice or for want of room.
    fn is_folded(&self, edge: Edge) -> bool {
        self.side(edge).collapsed || self.folded.contains(&edge)
    }

    fn open(&mut self, edge: Edge) {
        self.side_mut(edge).collapsed = false;
        self.folded.retain(|e| *e != edge);
        self.wanted = Some(edge);
        self.changed = true;
    }

    fn fold(&mut self, edge: Edge) {
        self.side_mut(edge).collapsed = true;
        if self.wanted == Some(edge) {
            self.wanted = None;
        }
        self.changed = true;
    }

    /// Brings a panel to the front, opening its side; a panel that was closed docks on `home`.
    pub fn reveal(&mut self, panel: T, home: Edge) {
        (self.small.front, self.small.closed) = (Some(panel), false);
        if let Some((edge, i, j)) = self.find(panel) {
            self.side_mut(edge).stacks[i].front = j;
            self.open(edge);
        } else if let Some(f) = self.layout.floats.iter_mut().find(|f| f.panel == panel) {
            f.collapsed = false;
            self.float_top = Some(panel);
        } else {
            self.open(home);
            let side = self.side_mut(home);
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
}

/// Runs a panel's content in exactly `rect`, whatever it tries to take.
fn panel_body<T: Panel>(ui: &mut egui::Ui, panel: T, rect: Rect, body: &mut dyn FnMut(&mut egui::Ui, T)) {
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let r = ui.interact(rect, ui.scope_id().with(("panel-body", panel)), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TabPanel, true, panel.title()));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("panel", panel))
            .max_rect(Rect::from_min_size(rect.min, rect.size().max(BODY_MIN)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    body(&mut child, panel);
}

/// A "Panels" menu: every panel of the dock with a check mark, in order.
pub fn panels_menu<T: Panel>(ui: &mut egui::Ui, dock: &mut Dock<T>, home: impl Fn(T) -> Edge) {
    for &panel in T::ALL.iter().filter(|p| p.is_here()) {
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
mod tests;

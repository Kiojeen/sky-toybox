//! Where the controls on screen are, by the names a screen reader would say.
//!
//! The names come from egui's accessibility tree, so a guide points at a control by what it is
//! called, and a control that a guide can find is one that a screen reader can too.

use crate::core::Section;
use egui::accesskit::Role;
use egui::{Context, FullOutput, Rect, pos2};

/// Something a guide points at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// A control called exactly this.
    Named(&'static str),
    /// A control whose name starts like this; buttons carry their keys in the name.
    Starts(&'static str),
    /// The tab of a panel.
    Tab(&'static str),
    /// A panel that is open.
    Panel(&'static str),
    /// A section in the bar on the left.
    Rail(Section),
}

struct Spot {
    role: Role,
    name: String,
    rect: Rect,
}

/// Keeps the names and places of the last frame while [`Finder::watch`] is on.
#[derive(Default)]
struct Finder {
    spots: Vec<Spot>,
    /// The tree was off before a guide asked for it, so it goes off again afterwards.
    own: bool,
    on: bool,
}

impl egui::Plugin for Finder {
    fn debug_name(&self) -> &'static str {
        "guide-finder"
    }

    fn output_hook(&mut self, _ctx: &Context, output: &mut FullOutput) {
        self.spots.clear();
        if !self.on {
            return;
        }
        let Some(tree) = &output.platform_output.accesskit_update else { return };
        self.spots.extend(tree.nodes.iter().filter_map(|(_, n)| {
            let name = n.label().or(n.value()).filter(|s| !s.is_empty())?;
            let b = n.bounds()?;
            let rect = Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32));
            (n.role() != Role::Label && n.role() != Role::TextRun).then(|| Spot { role: n.role(), name: name.to_owned(), rect })
        }));
    }
}

/// Turns the search for controls on while a guide runs, and off after it.
pub fn watch(ctx: &Context, on: bool) {
    if !on && ctx.plugin_opt::<Finder>().is_none() {
        return;
    }
    let handle = ctx.plugin_or_default::<Finder>();
    let mut f = handle.lock();
    if on == f.on {
        return;
    }
    f.on = on;
    if on {
        let already = ctx.accesskit_node_builder(egui::accesskit_root_id(), |_| ()).is_some();
        f.own = !already;
        ctx.enable_accesskit();
    } else if std::mem::take(&mut f.own) {
        ctx.disable_accesskit();
    }
}

/// The first of `places` that is on screen inside `area`, as of the last frame.
pub fn find(ctx: &Context, places: &[At], area: Rect) -> Option<Rect> {
    let handle = ctx.plugin_opt::<Finder>()?;
    let f = handle.lock();
    places.iter().find_map(|at| {
        let fits = |s: &&Spot| match at {
            At::Named(n) => s.name == *n && !matches!(s.role, Role::Tab | Role::TabPanel),
            At::Starts(n) => s.name.starts_with(n) && !matches!(s.role, Role::Tab | Role::TabPanel),
            At::Tab(n) => s.role == Role::Tab && s.name == *n,
            At::Panel(n) => s.role == Role::TabPanel && s.name == *n,
            // The rail is the leftmost place that says the section's name.
            At::Rail(section) => s.role == Role::Button && s.name == section.title() && (s.rect.right() < area.left() + 80.0 || s.rect.top() > area.bottom() - 60.0),
        };
        let seen = |s: &&Spot| s.rect.is_positive() && area.expand(1.0).contains_rect(s.rect);
        f.spots.iter().filter(fits).filter(seen).map(|s| s.rect).min_by(|a, b| a.min.y.total_cmp(&b.min.y))
    })
}

/// The open panel that `r` lies in, or whose tab it is.
pub fn panel_of(ctx: &Context, r: Rect) -> Option<Rect> {
    let handle = ctx.plugin_opt::<Finder>()?;
    let f = handle.lock();
    // Tabs sit right above their panel.
    let under = pos2(r.center().x, r.bottom() + 8.0);
    f.spots.iter().filter(|s| s.role == Role::TabPanel && (s.rect.contains(r.center()) || s.rect.contains(under))).map(|s| s.rect).min_by(|a, b| a.area().total_cmp(&b.area()))
}

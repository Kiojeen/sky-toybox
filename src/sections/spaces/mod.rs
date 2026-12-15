//! Shared spaces, shared memories and messages: made here, traded as files, and for the spaces
//! posted to the game.
//!
//! A design of a space or a memory is a scene of the project like any other, with a little more
//! noted on it. So it can be opened in World, filmed, undone and saved with everything else.

mod about;
mod account;
mod check;
mod files;
mod items;
mod layout;
mod memories;
mod messages;
mod model;
pub mod prefs;
mod places;
mod selected;
#[cfg(test)]
mod tests;
mod transfer;

use super::studio::{emotes::Emotes, tiles};
use super::{Pane, load_dock, store_dock};
use crate::core::cx::{Action, Cx};
use crate::core::prefs::Keys;
use crate::core::project::Space;
use crate::core::{Library, Prefs, Scene};
use crate::stage::build::Build;
use crate::stage::gizmo::Lens;
use crate::stage::view::ViewOpts;
use crate::stage::Stage;
use egui::{Align, Key, Layout, Modifiers, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use glam::Vec3;
use prefs::Mode;
use serde::{Deserialize, Serialize};
use spaces::{Origin, Place};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack, panels_menu};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, primary_button};
use ui::theme::{Type, height, space};
use ui::widgets::{StatusKind, floating_frame, segmented};
use ui::palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Items,
    Sets,
    Designs,
    Layout,
    Selected,
    Check,
    Notes,
}

impl Panel for P {
    const ALL: &'static [P] = &[P::Items, P::Sets, P::Designs, P::Layout, P::Selected, P::Check, P::Notes];

    fn title(self) -> &'static str {
        match self {
            P::Items => "Items",
            P::Sets => "Sets",
            P::Designs => "Designs",
            P::Layout => "Layout",
            P::Selected => "Selected",
            P::Check => "Check",
            P::Notes => "Notes",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Items => "Everything the game lets you place",
            P::Sets => "Small arrangements to start from",
            P::Designs => "The spaces in this project",
            P::Layout => "Every item of this space, in groups",
            P::Selected => "Place, turn and align what is selected",
            P::Check => "Points, copies and whether the game would take it",
            P::Notes => "Your notes, and what is known about this place",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum M {
    Steps,
    Memories,
    Step,
    Emotes,
}

impl Panel for M {
    const ALL: &'static [M] = &[M::Steps, M::Memories, M::Step, M::Emotes];

    fn title(self) -> &'static str {
        match self {
            M::Steps => "Steps",
            M::Memories => "Memories",
            M::Step => "Step",
            M::Emotes => "Emotes",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            M::Steps => "What the kid does, one after the other",
            M::Memories => "The memories in this project",
            M::Step => "Length, words and place of the selected step",
            M::Emotes => "The emote of the selected step",
        }
    }
}

const SPACES_DOCK: &str = "spaces-1";
const MEMORIES_DOCK: &str = "memories-1";

fn spaces_layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(316.0, [Stack::new([P::Items, P::Sets, P::Designs])]),
        right: Side::new(316.0, [Stack::new([P::Selected, P::Notes]), Stack::new([P::Layout, P::Check])]),
        bottom: Side { collapsed: true, ..Side::new(132.0, []) },
        floats: Vec::new(),
    }
}

fn memories_layout() -> DockLayout<M> {
    DockLayout {
        left: Side::new(316.0, [Stack::new([M::Steps, M::Memories])]),
        right: Side::new(316.0, [Stack::new([M::Step]), Stack::new([M::Emotes])]),
        bottom: Side { collapsed: true, ..Side::new(132.0, []) },
        floats: Vec::new(),
    }
}

fn home(p: P) -> Edge {
    if matches!(p, P::Items | P::Sets | P::Designs) { Edge::Left } else { Edge::Right }
}

fn memory_home(m: M) -> Edge {
    if matches!(m, M::Steps | M::Memories) { Edge::Left } else { Edge::Right }
}

pub struct Spaces {
    dock: Dock<P>,
    memory_dock: Dock<M>,
    items: items::Browser,
    sets: items::Sets,
    layout: layout::Outline,
    selected: selected::Selected,
    places: places::PlacePage,
    memories: memories::Memories,
    emotes: Emotes,
    messages: messages::Messages,
    account: account::Account,
    transfer: transfer::Transfer,
    files: files::Files,
    /// Choosing a place for a new design or memory, though one is open.
    choosing: bool,
    /// A scene that was just made: the kid is put on its ground once the level stands.
    arriving: Option<u64>,
}

/// What a panel asks the section for.
enum Ask {
    New,
    Open(u64),
    Arrive(u64),
    Export(u64),
    Import,
    Load(Option<Place>),
}

impl Spaces {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            dock: load_dock(prefs, SPACES_DOCK, spaces_layout()),
            memory_dock: load_dock(prefs, MEMORIES_DOCK, memories_layout()),
            items: Default::default(),
            sets: Default::default(),
            layout: Default::default(),
            selected: Default::default(),
            places: Default::default(),
            memories: Default::default(),
            emotes: Default::default(),
            messages: messages::Messages::new(prefs),
            account: Default::default(),
            transfer: Default::default(),
            files: Default::default(),
            choosing: false,
            arriving: None,
        }
    }

    fn answer(&mut self, ask: Option<Ask>, cx: &mut Cx) {
        match ask {
            Some(Ask::New) => self.choosing = true,
            Some(Ask::Open(id)) => {
                self.choosing = false;
                cx.act(Action::OpenScene(id));
            }
            Some(Ask::Arrive(id)) => {
                self.choosing = false;
                self.arriving = Some(id);
            }
            Some(Ask::Export(id)) => self.files.export(cx, id),
            Some(Ask::Import) => self.files.import(cx),
            Some(Ask::Load(place)) => self.transfer.ask_load(cx, place),
            None => {}
        }
    }

    /// The bar over the panels: what is being made, and what it adds up to.
    fn strip(&mut self, ui: &mut egui::Ui, cx: &mut Cx, bar: Rect) -> Option<Ask> {
        let p = palette();
        ui.painter().rect_filled(bar, 0.0, p.header);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("strip").max_rect(bar.shrink2(vec2(space::S, 0.0))).layout(Layout::left_to_right(Align::Center)));
        ui.spacing_mut().item_spacing.x = space::S;
        let mut ask = None;
        let was = cx.prefs.spaces.mode;
        if segmented(&mut ui, &mut cx.prefs.spaces.mode, &[(Mode::Spaces, "Spaces"), (Mode::Memories, "Memories"), (Mode::Messages, "Messages")]) && was != cx.prefs.spaces.mode {
            self.choosing = false;
        }
        match cx.prefs.spaces.mode {
            Mode::Spaces => self.space_strip(&mut ui, cx, &mut ask),
            Mode::Memories => self.memory_strip(&mut ui, cx, &mut ask),
            Mode::Messages => {
                ui.label(Type::Body.weak("Written here, put up in the game by hand"));
            }
        }
        ask
    }

    fn space_strip(&mut self, ui: &mut egui::Ui, cx: &mut Cx, ask: &mut Option<Ask>) {
        let scene = cx.session.project.scene();
        let Some(sp) = scene.space.as_ref().filter(|_| !self.choosing) else {
            ui.label(Type::Body.weak("Choose where to build"));
            if scene.space.is_some() && ui.button("Back to the design").clicked() {
                self.choosing = false;
            }
            return;
        };
        ui.separator();
        ui.label(title_of(cx.lib, &sp.place));
        if icon_text_button(ui, Icon::Plus, "New space").on_hover_text("Choose a place for another design. This one stays in the project").clicked() {
            *ask = Some(Ask::New);
        }
        let tally = cx.lib.items.as_ref().map(|i| model::tally(scene, sp, i));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let snap = &mut cx.prefs.spaces.snap;
            if icon_toggle(ui, *snap, Icon::Magnet, "Move and turn in the game's steps. Hold Ctrl for the opposite").clicked() {
                *snap = !*snap;
            }
            let bright = &mut cx.prefs.spaces.work_light;
            if icon_toggle(ui, *bright, Icon::Sun, "Work light: items and kids stay easy to see in a dark room. World and Film keep the light of the level").clicked() {
                *bright = !*bright;
            }
            if let Some(t) = tally {
                let stops = t.problems.iter().filter(|p| p.stops()).count();
                let r = meter(ui, t.used, t.limit, 150.0);
                let r = r.on_hover_text(format!("{} of {} points used. Every item takes some of what a place can hold.", t.used, t.limit));
                let mut hit = r.clicked();
                if stops > 0 {
                    let text = if stops == 1 { "1 thing to fix".to_owned() } else { format!("{stops} things to fix") };
                    hit |= ui.add(egui::Button::new(egui::RichText::new(text).color(StatusKind::Warning.color(palette()))).frame(false)).on_hover_text("Show them under Check").clicked();
                }
                if hit {
                    self.dock.reveal(P::Check, Edge::Right);
                }
            }
        });
    }

    fn memory_strip(&mut self, ui: &mut egui::Ui, cx: &mut Cx, ask: &mut Option<Ask>) {
        let scene = cx.session.project.scene();
        let Some(m) = scene.memory.as_ref().filter(|_| !self.choosing) else {
            ui.label(Type::Body.weak("Choose where it plays"));
            if scene.memory.is_some() && ui.button("Back to the memory").clicked() {
                self.choosing = false;
            }
            return;
        };
        ui.separator();
        ui.label(scene.level.as_ref().map_or_else(|| "Studio".to_owned(), |l| level_title(cx.lib, &l.id)));
        ui.label(Type::Body.weak(format!("{}, {:.0} seconds", memories::steps_text(m.steps.len()), m.secs())));
        if icon_text_button(ui, Icon::Plus, "New memory").on_hover_text("Choose a level for another memory. This one stays in the project").clicked() {
            *ask = Some(Ask::New);
        }
    }

    /// The stage with the rules of the place on it.
    fn build(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, area: Rect) -> Option<Ask> {
        let mut ask = None;
        let scene = cx.session.project.scene();
        stage.build = cx.lib.items.clone().map(|items| Build { snap: cx.prefs.spaces.snap, grid: model::grid(scene), bright: cx.prefs.spaces.work_light, items });
        if stage.build.is_some() && stage.tool == crate::stage::Tool::Size {
            stage.tool = crate::stage::Tool::Move;
        }
        let (items, sets, layout, selected, places) = (&mut self.items, &mut self.sets, &mut self.layout, &mut self.selected, &mut self.places);
        let mut draw = |ui: &mut egui::Ui, p: P, cx: &mut Cx, stage: &mut Stage, ask: &mut Option<Ask>| match p {
            P::Items => tiles::margin(ui, |ui| items.show(ui, cx, stage)),
            P::Sets => sets.show(ui, cx, stage),
            P::Designs => places.designs(ui, cx, ask),
            P::Layout => layout.show(ui, cx, stage),
            P::Selected => selected.show(ui, cx, stage),
            P::Check => check::show(ui, cx, stage),
            P::Notes => about::show(ui, cx),
        };
        let centre = self.dock.show(ui, area, &mut |ui, p| draw(ui, p, cx, stage, &mut ask));
        let mut view = ui.new_child(UiBuilder::new().id_salt("view").max_rect(centre));
        view.set_clip_rect(centre);
        stage.keys(cx);
        keys(cx, stage);
        let out = stage.view(&mut view, cx, ViewOpts::default());
        marks(&view, out.rect, cx, stage);
        see_in(&view, out.rect, cx, stage);
        self.dock.show_floats(ui, area, &mut |ui, p| draw(ui, p, cx, stage, &mut ask));
        ask
    }

    fn act_out(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, area: Rect) -> Option<Ask> {
        let mut ask = None;
        stage.build = None;
        let (memories, emotes) = (&mut self.memories, &mut self.emotes);
        memories.follow(cx, stage);
        let mut draw = |ui: &mut egui::Ui, p: M, cx: &mut Cx, stage: &mut Stage, ask: &mut Option<Ask>| match p {
            M::Steps => memories.steps(ui, cx, stage),
            M::Memories => memories.list(ui, cx, ask),
            M::Step => memories.step(ui, cx, stage),
            M::Emotes => tiles::margin(ui, |ui| emotes.show(ui, cx, stage)),
        };
        let centre = self.memory_dock.show(ui, area, &mut |ui, p| draw(ui, p, cx, stage, &mut ask));
        let mut view = ui.new_child(UiBuilder::new().id_salt("view").max_rect(centre));
        view.set_clip_rect(centre);
        stage.keys(cx);
        let (memories, emotes) = (&mut self.memories, &mut self.emotes);
        self.memory_dock.show_floats(ui, area, &mut |ui, p| match p {
            M::Steps => memories.steps(ui, cx, stage),
            M::Memories => memories.list(ui, cx, &mut ask),
            M::Step => memories.step(ui, cx, stage),
            M::Emotes => tiles::margin(ui, |ui| emotes.show(ui, cx, stage)),
        });
        // Last, so that the step learns of everything that happened to the kid in this frame.
        self.memories.view(&mut view, cx, stage);
        ask
    }

    /// Once the level of a new scene stands: the kid steps onto its ground, and a layout from the
    /// game shows what it is measured from.
    fn arrive(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let project = &mut cx.session.project;
        let Some(id) = self.arriving else { return };
        if project.open != id {
            if project.scene_by_id(id).is_none() {
                self.arriving = None;
            }
            return;
        }
        if stage.shows(project.scene()) && stage.set().failed().is_some() || project.scene().level.is_none() {
            self.arriving = None;
            return;
        }
        // Not yet drawn means not yet there to stand on.
        if !stage.is_set_up(project.scene()) {
            return;
        }
        self.arriving = None;
        cx.session.record();
        let project = &mut cx.session.project;
        find_origin(project, stage, cx.prefs);
        let scene = project.scene();
        let mid = model::middle(scene);
        let (near, look) = match &scene.space {
            Some(s) => ((Vec3::from(s.place.shrine) - mid) * data::scene::LEVEL_SCALE, (s.place.middle() - mid) * data::scene::LEVEL_SCALE),
            None => return,
        };
        stage.stand_by(project, near, look);
        cx.session.absorb();
    }
}

/// What a layout of the game's for `place` is measured from, by how it stands on the ground of
/// `scene`, which is on the stage.
fn fit(place: &Place, layout: &spaces::Layout, scene: &Scene, stage: &Stage) -> Option<Origin> {
    if !stage.is_set_up(scene) {
        return None;
    }
    let (mid, k) = (model::middle(scene), data::scene::LEVEL_SCALE);
    let skip: Vec<usize> = (0..scene.props.len()).collect();
    place.fit(layout, |x, z, y| stage.floor_without((x - mid.x) * k, (z - mid.z) * k, (y - mid.y) * k, &skip).map(|y| y / k + mid.y))
}

/// Finds out what a design loaded from the game is measured from, and remembers it for the place.
fn find_origin(project: &mut crate::core::Project, stage: &Stage, prefs: &mut Prefs) {
    let scene = project.scene();
    let Some(sp) = scene.space.as_ref().filter(|s| s.from_game && s.origin.is_none()) else { return };
    let Some(layout) = sp.place.origins().first().and_then(|o| model::layout_of(scene, *o)) else { return };
    if let Some(o) = fit(&sp.place, &layout, scene, stage) {
        prefs.spaces.origins.insert(prefs::key(&sp.place), o);
        model::measure(project.scene_mut(), o);
    }
}

/// What the positions of a design are measured from in the game; `None` while that is not known.
/// A design from the game was built on one answer, so what was learnt since does not count for it.
fn origin_of(sp: &Space, prefs: &Prefs) -> Option<Origin> {
    let known = sp.origin.or_else(|| prefs.spaces.origins.get(&prefs::key(&sp.place)).copied().filter(|_| !sp.from_game));
    known.or(match sp.place.origins()[..] {
        [only] => Some(only),
        _ => None,
    })
}

/// Points used, as a number and a bar that turns when there are too many.
fn meter(ui: &mut egui::Ui, used: u32, limit: u32, width: f32) -> egui::Response {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(width, height::CONTROL), Sense::click());
    let share = used as f32 / limit.max(1) as f32;
    let color = if share > 1.0 { StatusKind::Error.color(p) } else if share > 0.9 { StatusKind::Warning.color(p) } else { p.accent };
    let text = format!("{used} / {limit}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{used} of {limit} points")));
    let t = ui.painter().text(r.left_top() + vec2(0.0, 7.0), egui::Align2::LEFT_CENTER, "Points", Type::Caption.font(), p.text_weak);
    let _ = t;
    ui.painter().text(pos2(r.right(), r.top() + 7.0), egui::Align2::RIGHT_CENTER, text, Type::Caption.font(), if share > 1.0 { color } else { p.text });
    let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - 7.0), pos2(r.right(), r.bottom() - 3.0));
    ui.painter().rect_filled(bar, 2.0, p.widget);
    ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * share.min(1.0), bar.height())), 2.0, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What people call a place: the level's name.
fn title_of(lib: &Library, p: &Place) -> String {
    level_title(lib, &p.level)
}

pub fn level_title(lib: &Library, level: &str) -> String {
    let said = lib.world.as_ref().and_then(|w| w.strings.level_name(level));
    said.or_else(|| lib.level(level).map(|l| l.title.clone())).unwrap_or_else(|| level.to_owned())
}

/// The edge of the area and the items that are outside it.
fn marks(ui: &egui::Ui, rect: Rect, cx: &Cx, stage: &Stage) {
    if !stage.overlays || stage.walk.is_some() || !stage.set().is_ready() {
        return;
    }
    let scene = cx.session.project.scene();
    let Some(sp) = &scene.space else { return };
    let painter = ui.painter_at(rect);
    let lens = Lens::new(&stage.camera, rect, ui, false, false);
    let mid = model::middle(scene);
    if let Some(a) = sp.place.area {
        let c = a.corners().map(|c| (c - mid) * data::scene::LEVEL_SCALE);
        Stage::draw_box(&painter, &lens, &c, palette().accent.gamma_multiply(0.9));
    }
    let Some(items) = &cx.lib.items else { return };
    let warn = StatusKind::Warning.color(palette());
    for p in model::tally(scene, sp, items).problems {
        if let (true, Some(i)) = (p.stops(), p.index())
            && let Some(at) = scene.props.get(i).and_then(|p| lens.screen(Vec3::from(p.offset)))
        {
            painter.circle(at, 8.0, palette().region, Stroke::new(1.5, warn));
            ui::icon::paint_icon(&painter, Rect::from_center_size(at - vec2(0.0, 1.0), vec2(10.0, 10.0)), Icon::Warning, warn);
        }
    }
}

/// Offers to take away walls that hide the room the camera looks into, and to put them back.
fn see_in(ui: &egui::Ui, rect: Rect, cx: &mut Cx, stage: &mut Stage) {
    if stage.walk.is_some() || stage.fly {
        return;
    }
    let scene = cx.session.project.scene();
    let pieces = stage.in_the_way(scene).to_vec();
    let hidden = scene.level.as_ref().map_or(0, |l| l.hidden.len());
    if pieces.is_empty() && hidden == 0 {
        return;
    }
    egui::Area::new(egui::Id::unique("see-in")).order(egui::Order::Middle).fixed_pos(rect.left_top() + vec2(space::S, 50.0)).constrain_to(rect).show(ui.ctx(), |ui| {
        floating_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let Some(level) = &mut cx.session.project.scene_mut().level else { return };
                if !pieces.is_empty() && icon_text_button(ui, Icon::EyeClosed, "Hide what is in the way").on_hover_text("Takes the walls or ceiling between you and the room out of the picture. Only here, not in the game").clicked() {
                    level.hidden.extend(pieces);
                }
                if hidden > 0 && icon_text_button(ui, Icon::Eye, "Show all walls").on_hover_text(format!("Pieces of the level that are hidden: {hidden}")).clicked() {
                    level.hidden.clear();
                }
            });
        });
    });
}

/// Keys for building, beside those of the stage.
fn keys(cx: &mut Cx, stage: &mut Stage) {
    let dialog = cx.ctx.memory(|m| m.top_modal_layer().is_some());
    if dialog || stage.walk.is_some() || stage.fly || cx.ctx.egui_wants_keyboard_input() {
        return;
    }
    let hit = |m: Modifiers, k: Key| cx.ctx.input_mut(|i| i.consume_key(m, k));
    if hit(Modifiers::COMMAND, Key::A) {
        let all: Vec<usize> = (0..cx.session.project.scene().props.len()).collect();
        stage.choose(&all);
    }
    let scene = cx.session.project.scene_mut();
    if hit(Modifiers::COMMAND, Key::G) {
        layout::group(scene, stage);
    }
    if stage.selection != crate::stage::Selection::Kid && hit(Modifiers::NONE, Key::Escape) {
        stage.choose(&[]);
    }
    let (right, _, back) = stage.camera.basis();
    let axis = |v: Vec3| if v.x.abs() > v.z.abs() { Vec3::X * v.x.signum() } else { Vec3::Z * v.z.signum() };
    let moves = [
        (Key::ArrowRight, axis(right)),
        (Key::ArrowLeft, -axis(right)),
        (Key::ArrowUp, -axis(back)),
        (Key::ArrowDown, axis(back)),
        (Key::PageUp, Vec3::Y),
        (Key::PageDown, -Vec3::Y),
    ];
    for (k, by) in moves {
        if hit(Modifiers::NONE, k) {
            selected::shift(scene, stage, by * crate::stage::build::STEP);
        }
    }
    for (k, by) in [(Key::Comma, 1.0), (Key::Period, -1.0)] {
        if hit(Modifiers::NONE, k) {
            selected::turn(scene, stage, by * crate::stage::build::TURN);
        }
    }
}

impl Pane for Spaces {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let all = ui.max_rect();
        if let Some(id) = self.files.work(cx) {
            self.answer(Some(Ask::Arrive(id)), cx);
        }
        if let Some(id) = self.transfer.work(cx, stage, &mut self.messages) {
            self.answer(Some(Ask::Arrive(id)), cx);
        }
        self.arrive(cx, stage);
        self.places.watch(cx, stage);
        let (bar, body) = all.split_top_bottom_at_y(all.top() + 40.0);
        let mut ask = self.strip(ui, cx, bar);
        let mut c = ui.new_child(UiBuilder::new().id_salt("body").max_rect(body));
        c.set_clip_rect(body);
        let scene = cx.session.project.scene();
        let (space, memory) = (scene.space.is_some() && !self.choosing, scene.memory.is_some() && !self.choosing);
        let more = match cx.prefs.spaces.mode {
            Mode::Spaces if space => self.build(&mut c, cx, stage, body),
            Mode::Spaces => {
                stage.build = None;
                self.places.spaces(&mut c, cx, stage)
            }
            Mode::Memories if memory => self.act_out(&mut c, cx, stage, body),
            Mode::Memories => {
                stage.build = None;
                self.places.memories(&mut c, cx)
            }
            Mode::Messages => {
                stage.build = None;
                self.messages.show(&mut c, cx, &mut self.transfer);
                None
            }
        };
        ask = ask.or(more);
        self.answer(ask, cx);
        // The account window covers the other one. The Escape that closes it must not close both.
        let covered = self.account.open;
        self.account.show(cx, &self.transfer.service);
        if !covered {
            self.transfer.show(cx, &mut self.account);
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let scene = cx.session.project.scene();
        let (mode, id) = (cx.prefs.spaces.mode, scene.id);
        let here = scene.space.as_ref().filter(|_| !self.choosing).map(|s| s.place.clone());
        let open = match mode {
            Mode::Spaces => here.is_some(),
            Mode::Memories => scene.memory.is_some() && !self.choosing,
            Mode::Messages => false,
        };
        let on = self.account.session.is_some();
        let tip = match &self.account.session {
            Some(s) => format!("Signed in with the user id that ends in {}", s.ending()),
            None => "Your user id and session, to load from the game and post to it".to_owned(),
        };
        // In a narrow window only the main button keeps its words, or the menus have no room.
        let narrow = cx.ctx.content_rect().width() < 1000.0;
        let button = |ui: &mut egui::Ui, icon: Icon, text: &str, tip: &str| {
            if narrow { icon_button(ui, icon, &format!("{text}: {tip}")) } else { icon_text_button(ui, icon, text).on_hover_text(tip) }
        };
        if button(ui, if on { Icon::Check } else { Icon::Kid }, "Account", &tip).clicked() {
            self.account.open = !self.account.open;
        }
        if mode == Mode::Spaces {
            if ui.add_enabled_ui(open, |ui| primary_button(ui, Icon::Export, "Post to the game")).inner.on_hover_text("Puts this layout in your own space, after you have seen what changes").clicked() {
                self.transfer.ask_post(cx, id);
            }
            if button(ui, Icon::Import, "Load from the game", "Reads the layout of one of your own spaces").clicked() {
                self.transfer.ask_load(cx, here);
            }
        }
        if (open || mode == Mode::Messages && self.messages.is_open(cx)) && button(ui, Icon::Save, "Share", "Save it as a small file that others can open  Ctrl+E").clicked() {
            if mode == Mode::Messages { self.messages.export(cx, &mut self.files) } else { self.files.export(cx, id) }
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        match cx.prefs.spaces.mode {
            Mode::Spaces => {
                ui.menu_button("Panels", |ui| panels_menu(ui, &mut self.dock, home));
                if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
                    self.dock = Dock::new(spaces_layout());
                    self.dock.mark_changed();
                }
            }
            Mode::Memories => {
                ui.menu_button("Panels", |ui| panels_menu(ui, &mut self.memory_dock, memory_home));
                if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
                    self.memory_dock = Dock::new(memories_layout());
                    self.memory_dock.mark_changed();
                }
            }
            Mode::Messages => {
                self.messages.view_menu(ui);
                return;
            }
        }
        ui.checkbox(&mut stage.overlays, "Handles and marks");
    }

    fn hint(&self, cx: &Cx, stage: &Stage) -> String {
        if stage.walk.is_some() {
            return "W A S D walk, Space jumps and glides, Shift runs, Esc stops".into();
        }
        let scene = cx.session.project.scene();
        match cx.prefs.spaces.mode {
            Mode::Spaces if self.choosing || scene.space.is_none() => "Pick a place to start a design there".into(),
            Mode::Spaces if stage.chosen().is_empty() => "Click an item in the list to place it, or drag it into the view. Ctrl+click selects several".into(),
            Mode::Spaces => "Drag the item to move it, arrow keys move by one step, comma and full stop turn it".into(),
            Mode::Memories if self.choosing || scene.memory.is_none() => "Pick a level for the memory".into(),
            Mode::Memories => "Select a step, then move the kid or pick an emote for it".into(),
            Mode::Messages => "Messages are saved with the project".into(),
        }
    }

    fn act(&mut self, action: Action, cx: &mut Cx, _stage: &mut Stage) {
        match action {
            Action::OpenDesign(path) => {
                self.choosing = false;
                self.files.read(cx, &path);
            }
            Action::ShowDesigns(mode) => {
                self.choosing = false;
                cx.prefs.spaces.mode = mode;
            }
            _ => {}
        }
    }

    fn leave(&mut self, _cx: &mut Cx, stage: &mut Stage) {
        stage.build = None;
        self.memories.stop();
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            ("Click", "Select an item"),
            ("Ctrl+Click", "Add to the selection"),
            ("Drag an item", "Move it over the ground"),
            ("Drag", "Turn the view"),
            ("Right-drag", "Slide the view"),
            ("Wheel", "Zoom"),
            (&k.select, "Select"),
            (&k.move_tool, "Move"),
            (&k.turn, "Turn"),
            ("Arrow keys", "Move by one step of the grid"),
            ("Page Up, Page Down", "Up and down by one step"),
            ("Comma, full stop", "Turn by one step"),
            ("Ctrl", "Move freely, or in steps when steps are off"),
            ("Ctrl+D", "Duplicate"),
            ("Ctrl+G", "Group"),
            ("Ctrl+A", "Select everything"),
            ("Delete", "Remove"),
            (&k.frame, "Frame the selection"),
            (&k.walk, "Walk through it as the kid"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        match cx.prefs.spaces.mode {
            Mode::Messages => self.messages.export(cx, &mut self.files),
            _ => {
                let id = cx.session.project.open;
                self.files.export(cx, id);
            }
        }
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, SPACES_DOCK, &mut self.dock);
        store_dock(prefs, MEMORIES_DOCK, &mut self.memory_dock);
        self.messages.store(prefs);
    }
}

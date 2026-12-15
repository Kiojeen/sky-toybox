//! Live: the world the running game has loaded, to fly through while the game goes on.
//!
//! Without help from the game the app knows one thing, the name of the level that is open, from
//! the game's log. It shows that level from the install. With the add-on, a small layer between
//! the game and the graphics card that the user puts in place themselves, it also knows the
//! game's camera and light, what of the level is switched on or moved, and all that is not part
//! of the level: people, creatures, effects. The crate `live` works all of that out.
//!
//! `link` is the connection, `shown` the world on the card, `light` what lights it, `fly` the
//! user's camera, `view` the picture and what floats over it, `setup` and `panels` the docks,
//! `keep` makes a scene of a moment.

mod fly;
mod keep;
mod light;
mod link;
mod panels;
pub mod prefs;
mod setup;
mod share;
mod shown;
#[cfg(test)]
mod tests;
mod view;

use super::{Pane, load_dock, store_dock};
use crate::core::jobs::{Job, take};
use crate::core::prefs::Keys;
use crate::core::session::projects_dir;
use crate::core::{Action, Cx, Prefs, Section};
use crate::stage::Stage;
use egui::UiBuilder;
use live::session::Level;
use live::world::who::{Found, found};
use serde::{Deserialize, Serialize};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack, panels_menu};
use ui::icon::{Icon, primary_button};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Game,
    View,
    Loaded,
}

impl Panel for P {
    const ALL: &'static [Self] = &[P::Game, P::View, P::Loaded];

    fn title(self) -> &'static str {
        match self {
            P::Game => "Game",
            P::View => "View",
            P::Loaded => "Loaded",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Game => "Whether Sky runs, where it is, and how the app is connected to it",
            P::View => "What is shown of the world, its light and your camera",
            P::Loaded => "What is in the level now, and what the game has added to it",
        }
    }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(312.0, [Stack::new([P::Game])]),
        right: Side::new(304.0, [Stack::new([P::View, P::Loaded])]),
        bottom: Side::new(200.0, []),
        floats: Vec::new(),
    }
}

/// Where a panel goes when it is opened from the menu.
fn home(p: P) -> Edge {
    if p == P::Game { Edge::Left } else { Edge::Right }
}

pub struct Live {
    dock: Dock<P>,
    link: link::Link,
    shown: shown::Shown,
    flight: fly::Flight,
    /// What the game has put into the level, from the moment shown.
    found: Vec<Found>,
    /// Frame of the moment `found` is of.
    found_in: Option<u64>,
    /// The camera stands where the user, or the game, has put it in this level.
    placed: bool,
    /// A level the user asked for, whatever the game does.
    asked: Option<String>,
    /// Load the failed level once more.
    again: bool,
    /// Version of `shown` the link has been told of.
    told: u64,
    /// The entry of the list clicked last, and how many times in a row.
    visited: (String, usize),
    reveal_game: bool,
    keeping: Option<Job<keep::Kept>>,
}

impl Live {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            dock: load_dock(prefs, "live", layout()),
            link: Default::default(),
            shown: Default::default(),
            flight: Default::default(),
            found: Vec::new(),
            found_in: None,
            placed: false,
            asked: None,
            again: false,
            told: 0,
            visited: Default::default(),
            reveal_game: false,
            keeping: None,
        }
    }

    /// Goes where the game is, or where the user wants to be.
    fn travel(&mut self, cx: &mut Cx) {
        let Some(install) = cx.lib.install.clone() else { return };
        let follow = self.link.tie() != link::Tie::Off && cx.prefs.live.follow;
        let game = self.link.level().filter(|_| follow);
        let again = std::mem::take(&mut self.again).then(|| self.shown.id().map(str::to_owned)).flatten();
        let want = again.clone().or(game).or_else(|| self.asked.take());
        self.asked = None;
        let Some(want) = want.filter(|w| again.is_some() || self.shown.id().is_none_or(|id| !id.eq_ignore_ascii_case(w))) else { return };
        match install.level(&want).cloned() {
            Some(info) => self.shown.load(cx, install, info),
            None => self.shown.refuse(want.clone(), format!("This copy of Sky has no level called {want}.")),
        }
        (self.placed, self.flight.riding) = (false, false);
    }

    /// Takes in what has arrived: a loaded level, a moment of the game.
    fn catch_up(&mut self, cx: &mut Cx) {
        if self.shown.poll()
            && let Some(l) = self.shown.loaded()
        {
            self.flight.put(view::first_look(l));
        }
        if self.told != self.shown.version {
            self.told = self.shown.version;
            (self.found_in, self.found) = (None, Vec::new());
            self.link.set_level(self.shown.loaded().map_or(Level::Loading, |l| Level::Known(l.index.clone())));
        }
        let live = self.link.is_live();
        let moment = self.link.moment.clone().filter(|_| live);
        if let Some(view) = moment.as_ref().and_then(|m| m.view)
            && !self.placed
            && self.shown.loaded().is_some()
        {
            // Begin with what the game shows, so the user knows where they are.
            self.flight.put(fly::Flight::of_game(&view.camera));
            self.placed = true;
        }
        if let Some(m) = moment.as_ref().filter(|m| self.found_in != Some(m.frame)) {
            self.found_in = Some(m.frame);
            self.found = found(m);
        }
        if !live {
            self.flight.riding = false;
            self.found.clear();
            self.found_in = None;
        }
        self.shown.take(cx.gpu, moment.as_deref());
        if let Some(install) = cx.lib.install.clone() {
            let prefs = cx.prefs.live.clone();
            self.shown.take_guests(cx, &install, moment.as_ref(), &prefs);
        }
        match take(&mut self.keeping) {
            Some(Ok(kept)) => self.settle(cx, kept),
            Some(Err(e)) if e.to_string() == "cancelled" => {}
            Some(Err(e)) => cx.notes.error(format!("The moment was not kept: {e:#}")),
            None => {}
        }
    }

    fn can_keep(&self) -> bool {
        self.shown.loaded().is_some() && self.keeping.is_none()
    }

    /// Makes a scene of what is shown now.
    fn keep(&mut self, cx: &mut Cx) {
        let (Some(l), Some(install)) = (self.shown.loaded().filter(|_| self.keeping.is_none()), cx.lib.install.clone()) else { return };
        let moment = self.link.moment.clone().filter(|_| self.link.is_live());
        let view = moment.as_ref().and_then(|m| m.view);
        let origin = view.and_then(|v| v.player).unwrap_or(l.start);
        let on = self.shown.switched_on();
        let sun = view.and_then(|v| v.light).filter(|_| cx.prefs.live.game_light).map(|l| l.derived.to_sun);
        let ask = keep::Ask {
            install,
            level: l.info.id.clone(),
            title: l.info.title.clone(),
            origin,
            look: keep::look(&l.level, &on, sun, view.map_or(origin, |v| v.camera.eye)),
            fly: self.flight.now,
            fov: cx.prefs.live.fov,
            moment: moment.map(|m| (m, self.found.clone())),
            prefs: cx.prefs.live.clone(),
            folder: keep::folder(&projects_dir(cx.prefs), &l.info.title),
        };
        self.keeping = Some(ask.start(cx.jobs, cx.ctx));
    }

    /// Puts a kept moment into the project and goes there.
    fn settle(&mut self, cx: &mut Cx, kept: keep::Kept) {
        let project = &mut cx.session.project;
        let mut scene = kept.scene;
        scene.id = project.new_id();
        let first = scene.name.clone();
        scene.name = (1..).map(|n| if n == 1 { first.clone() } else { format!("{first} {n}") }).find(|n| !project.scenes.iter().any(|s| &s.name == n)).unwrap_or(first);
        let (id, name) = (scene.id, scene.name.clone());
        project.scenes.push(scene);
        cx.notes.info(match kept.models {
            0 => format!("Kept as the scene \u{201c}{name}\u{201d}"),
            1 => format!("Kept as the scene \u{201c}{name}\u{201d}, with one model"),
            n => format!("Kept as the scene \u{201c}{name}\u{201d}, with {n} models"),
        });
        cx.act(Action::OpenScene(id));
        cx.go(Section::World);
    }
}

impl Pane for Live {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if self.link.follow(cx, self.flight.riding) {
            self.shown.clear(cx.gpu);
        }
        self.travel(cx);
        self.catch_up(cx);
        let area = ui.max_rect();
        // The dock is taken out so panels can use the rest of the section.
        let mut dock = std::mem::replace(&mut self.dock, Dock::new(DockLayout { floats: Vec::new(), ..layout() }));
        let panel = |live: &mut Self, ui: &mut egui::Ui, p: P, cx: &mut Cx| match p {
            P::Game => live.game_panel(ui, cx),
            P::View => live.view_panel(ui, cx),
            P::Loaded => live.loaded_panel(ui, cx),
        };
        let centre = dock.show(ui, area, &mut |ui, p| panel(self, ui, p, cx));
        std::mem::swap(&mut self.dock, &mut dock);
        let mut view = ui.new_child(UiBuilder::new().id_salt("live-view").max_rect(centre));
        view.set_clip_rect(centre);
        self.world(&mut view, cx, stage);
        std::mem::swap(&mut self.dock, &mut dock);
        dock.show_floats(ui, area, &mut |ui, p| panel(self, ui, p, cx));
        self.dock = dock;
        if std::mem::take(&mut self.reveal_game) {
            self.dock.reveal(P::Game, Edge::Left);
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        ui.add_enabled_ui(self.can_keep(), |ui| {
            let r = primary_button(ui, Icon::Bookmark, "Keep this moment")
                .on_hover_text("Makes a scene of this place and everything in it, for World, Film and model files  Ctrl+E")
                .on_disabled_hover_text(if self.keeping.is_some() { "A moment is being kept" } else { "No level is open here yet" });
            if r.clicked() {
                self.keep(cx);
            }
        });
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        ui.menu_button("Panels", |ui| panels_menu(ui, &mut self.dock, home));
        if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
            self.dock = Dock::new(layout());
            self.dock.mark_changed();
        }
        ui.checkbox(&mut cx.prefs.live.marks, "Marks for you, others and the game's camera");
        ui.checkbox(&mut cx.prefs.live.fog, "Fog and haze");
    }

    fn hint(&self, cx: &Cx, _stage: &Stage) -> String {
        if self.shown.loaded().is_none() {
            return "Shows the level Sky has open. Nothing is changed in the game".into();
        }
        if self.flight.riding {
            return "Riding along with the game's camera. Drag or fly to go your own way".into();
        }
        let kid = if self.link.is_live() { format!(", {} goes to your kid", cx.prefs.keys.frame) } else { String::new() };
        format!("Drag to look around, W A S D to fly, Q and E down and up, Shift for faster, double-click to fly there{kid}")
    }

    fn act(&mut self, _action: Action, _cx: &mut Cx, _stage: &mut Stage) {}

    fn leave(&mut self, _cx: &mut Cx, _stage: &mut Stage) {
        self.link.rest();
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            ("Drag", "Look around"),
            ("W A S D", "Fly"),
            ("Q and E", "Down and up"),
            ("Shift", "Fly faster"),
            ("Wheel", "Forward and back"),
            ("Wheel while dragging", "Change how fast you fly"),
            ("Right-drag", "Slide the view"),
            ("Double-click", "Fly there"),
            (&k.frame, "Go to your kid"),
            ("G", "Go to the game's camera"),
            ("R", "Ride along with the game's camera"),
            ("M", "Show or hide the marks"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        self.keep(cx);
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "live", &mut self.dock);
    }
}

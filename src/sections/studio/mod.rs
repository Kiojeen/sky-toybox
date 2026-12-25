//! Avatar and World: the shared stage with panels around it. Both use the same panels; each
//! section opens with the ones it is about, and remembers its own arrangement.

mod arrange;
mod card;
pub mod capture;
mod cast;
pub mod closet;
pub mod cutscenes;
pub mod emote_levels;
pub mod emotes;
mod export;
mod furnish;
#[cfg(test)]
mod furnish_tests;
mod held;
mod level_music;
pub mod levels;
pub mod light;
mod looks;
pub use looks::{dress_as, dressed};
mod outfit;
mod pieces;
mod place;
pub mod playback;
pub mod pose;
mod props;
pub mod spots;
mod stars;
pub mod style;
mod suggest;
pub mod tiles;
mod worlds;

use super::{Pane, load_dock, store_dock};
use crate::core::prefs::Keys;
use crate::core::{Action, Cx, Prefs, Section};
use crate::stage::{Selection, Stage, view::ViewOpts};
use egui::UiBuilder;
use serde::{Deserialize, Serialize};
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack};
use ui::icon::{Icon, ROUND, icon_text_button};
use ui::form::Form;
use ui::widgets::{empty_state, progress_bar};
use ui::theme::{Type, space};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Closet,
    Outfit,
    Suggest,
    Looks,
    Emotes,
    Pose,
    Style,
    Light,
    Capture,
    Levels,
    Items,
    Props,
    Scene,
    Selected,
    Camera,
    CutScenes,
    Playback,
}

impl Panel for P {
    const ALL: &'static [P] = &[
        P::Closet,
        P::Outfit,
        P::Suggest,
        P::Looks,
        P::Emotes,
        P::Pose,
        P::Style,
        P::Light,
        P::Capture,
        P::Levels,
        P::Items,
        P::Props,
        P::Scene,
        P::Selected,
        P::Camera,
        P::CutScenes,
        P::Playback,
    ];

    fn title(self) -> &'static str {
        match self {
            P::Closet => "Closet",
            P::Outfit => "Outfit",
            P::Suggest => "Suggest",
            P::Looks => "Looks",
            P::Emotes => "Emotes",
            P::Pose => "Pose",
            P::Style => "Style",
            P::Light => "Light",
            P::Capture => "Capture",
            P::Levels => "Levels",
            P::Items => "Items",
            P::Props => "Props",
            P::Scene => "Scene",
            P::Selected => "Selected",
            P::Camera => "Camera",
            P::CutScenes => "Cut scenes",
            P::Playback => "Playback",
        }
    }

    fn icon(self) -> Icon {
        match self {
            P::Closet => Icon::Hanger,
            P::Outfit => Icon::Droplet,
            P::Suggest => Icon::Sparkle,
            P::Looks => Icon::Bookmark,
            P::Emotes => Icon::Smile,
            P::Pose => Icon::Animate,
            P::Style => Icon::Brush,
            P::Light => Icon::Sun,
            P::Capture => Icon::Camera,
            P::Levels => Icon::World,
            P::Items => Icon::Nest,
            P::Props => Icon::Cube,
            P::Scene => Icon::Layers,
            P::Selected => Icon::Sliders,
            P::Camera => Icon::Aperture,
            P::CutScenes => Icon::Film,
            P::Playback => Icon::Play,
        }
    }

    fn flows(self) -> bool {
        matches!(self, P::Closet | P::Suggest | P::Looks | P::Emotes | P::Levels | P::Items | P::Props | P::Scene | P::CutScenes)
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Closet => "Every piece of clothing in the game",
            P::Outfit => "What the kid wears: dyes, height and size",
            P::Suggest => "Outfits that go together, and what would suit this one",
            P::Looks => "Outfits you saved, and those of Sky's spirits",
            P::Emotes => "Emotes, stances and calls to play",
            P::Pose => "Pose joint by joint",
            P::Style => "How the picture is drawn",
            P::Light => "Light, background and wind",
            P::Capture => "Pictures and short recordings",
            P::Levels => "Sky's realms and levels",
            P::Items => "Furniture, lights, plants and pictures to place anywhere",
            P::Props => "Scenery, held props and your own models",
            P::Scene => "Everything in the scene",
            P::Selected => "Place, size and material of the selected thing",
            P::Camera => "Lens, angles, saved views and the game's own cameras",
            P::CutScenes => "The level's cut scenes and sequences, to watch and to make into films",
            P::Playback => "Play and scrub emotes",
        }
    }
}

/// Where a panel opens when it is not on screen.
fn home(p: P) -> Edge {
    match p {
        P::Closet | P::Outfit | P::Suggest | P::Looks | P::Levels | P::Items | P::Props | P::Scene => Edge::Left,
        P::Playback => Edge::Bottom,
        _ => Edge::Right,
    }
}

/// Names the arrangements are stored under. Change them when the panels move for good, so that
/// everyone gets the new places.
const AVATAR_DOCK: &str = "avatar-2";
const WORLD_DOCK: &str = "world-4";

fn avatar_layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(324.0, [Stack::new([P::Closet, P::Outfit, P::Suggest, P::Looks])]),
        right: Side::new(324.0, [Stack::new([P::Emotes, P::Pose, P::Style, P::Light, P::Capture])]),
        bottom: Side::new(132.0, [Stack::new([P::Playback])]),
        floats: Vec::new(),
    }
}

fn world_layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(308.0, [Stack::new([P::Levels, P::Items, P::Props, P::Scene])]),
        right: Side::new(324.0, [Stack::new([P::Light, P::Camera, P::CutScenes, P::Selected, P::Style, P::Capture])]),
        bottom: Side { collapsed: true, ..Side::new(132.0, [Stack::new([P::Playback])]) },
        floats: Vec::new(),
    }
}

/// What a phone has at hand, the things most people come for first.
const AVATAR_TOOLS: &[P] = &[P::Closet, P::Outfit, P::Emotes, P::Looks, P::Capture, P::Pose, P::Light, P::Style, P::Suggest, P::Playback];
const WORLD_TOOLS: &[P] = &[P::Levels, P::Items, P::Props, P::Scene, P::Light, P::Capture, P::Camera, P::CutScenes, P::Style, P::Emotes];

/// A dock as phones have it: the view fills the screen, and a tool opens when it is tapped.
fn on_phones(dock: Dock<P>, world: bool) -> Dock<P> {
    dock.on_phones(if world { WORLD_TOOLS } else { AVATAR_TOOLS }).over_the_view().shut_on_phones()
}

#[derive(Default)]
struct Panels {
    closet: closet::Closet,
    worn: outfit::Worn,
    suggest: suggest::Suggest,
    looks: looks::Looks,
    emotes: emotes::Emotes,
    pose: pose::Pose,
    styles: style::Styles,
    capture: capture::Capture,
    levels: levels::Levels,
    furnish: furnish::Furnish,
    props: props::Props,
    cast: cast::Cast,
    spots: spots::Spots,
    cutscenes: cutscenes::CutScenes,
    export: export::Export,
}

pub struct Studio {
    panels: Panels,
    avatar: Dock<P>,
    world: Dock<P>,
    pub now: Section,
    /// On a phone World begins with the places one can go to.
    at_places: bool,
    showing_places: bool,
    /// Plays the sounds of the kid's emote in time with it.
    sound: crate::core::emote_sound::EmoteSound,
}

impl Studio {
    pub fn is_recording(&self) -> bool {
        self.panels.capture.is_recording()
    }

    pub fn new(prefs: &Prefs) -> Self {
        Self {
            panels: Panels::default(),
            avatar: on_phones(load_dock(prefs, AVATAR_DOCK, avatar_layout()), false),
            world: on_phones(load_dock(prefs, WORLD_DOCK, world_layout()), true),
            now: Section::Avatar,
            at_places: true,
            showing_places: false,
            sound: Default::default(),
        }
    }

    /// Whether the page of places is shown instead of the view.
    pub fn at_places(&self) -> bool {
        self.now == Section::World && self.showing_places
    }

    /// The panel of the level's timelines, for the tutorial to follow.
    pub fn cut_scenes(&self) -> &cutscenes::CutScenes {
        &self.panels.cutscenes
    }

    fn ask_export(&mut self, cx: &Cx) {
        let level = self.now == Section::World && cx.session.project.scene().level.is_some();
        self.panels.export.ask(level);
    }

    fn dock(&mut self) -> &mut Dock<P> {
        if self.now == Section::World { &mut self.world } else { &mut self.avatar }
    }
}

impl Panels {
    fn draw(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx, stage: &mut Stage) {
        match p {
            P::Closet => tiles::margin(ui, |ui| self.dressing(ui, cx)),
            P::Outfit => self.worn.show(ui, cx, &mut self.closet.slot),
            P::Suggest => self.suggest.show(ui, cx, self.closet.slot, &self.worn.locked, self.closet.hidden),
            P::Looks => self.looks.show(ui, cx),
            P::Emotes => tiles::margin(ui, |ui| self.emotes.show(ui, cx, stage)),
            P::Pose => self.pose.show(ui, cx, stage),
            P::Style => self.styles.show(ui, cx, stage),
            P::Light => light::show(ui, cx, stage),
            P::Capture => self.capture.show(ui, cx),
            P::Levels => self.levels.show(ui, cx, stage),
            P::Items => self.furnish.show(ui, cx, stage),
            P::Props => self.props.show(ui, cx, stage),
            P::Scene => self.cast.show(ui, cx, stage),
            P::Selected => place::show(ui, cx, stage),
            P::Camera => self.spots.show(ui, cx, stage),
            P::CutScenes => self.cutscenes.show(ui, cx, stage),
            P::Playback => {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| playback::show(ui, cx, stage));
            }
        }
    }

    /// The closet under the kid's name and the buttons that change everything at once.
    fn dressing(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let quick = if ui::form::has_head() {
            self.closet.head(ui, cx)
        } else {
            let quick = closet::kid_bar(ui, cx);
            ui.add_space(space::XS);
            quick
        };
        if let Some(q) = quick
            && let Some(kid) = cx.session.project.kid_mut()
        {
            match q {
                closet::Quick::Dice => {
                    if let Some(title) = self.suggest.roll(cx.lib, kid, &self.worn.locked, self.closet.hidden) {
                        cx.notes.info(title);
                    }
                }
                closet::Quick::Starter => suggest::Suggest::starter(kid, &self.worn.locked),
            }
        }
        self.closet.show(ui, cx);
    }
}

impl Pane for Studio {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let area = ui.max_rect();
        let tall = Form::now(cx.ctx) == Form::Tall;
        self.showing_places = tall && self.now == Section::World && self.places(ui, cx, stage);
        if self.showing_places {
            return;
        }
        let going = stage.walk.is_some() || stage.fly;
        let dock = if self.now == Section::World { &mut self.world } else { &mut self.avatar };
        let panels = &mut self.panels;
        // Walking and flying, the whole screen is the world.
        dock.hide(tall && going);
        // Panels first: what they change is in the picture of the same frame.
        let centre = dock.show(ui, area, &mut |ui, p| panels.draw(ui, p, cx, stage));
        if self.now == Section::World {
            panels.cutscenes.follow(cx, stage);
        } else {
            panels.cutscenes.stop(cx, stage);
        }
        let mut view = ui.new_child(UiBuilder::new().id_salt("view").max_rect(centre));
        view.set_clip_rect(centre);
        stage.keys(cx);
        arrange::keys(cx, stage);
        let k = cx.prefs.keys.clone();
        if Keys::hit(cx.ctx, &k.play) && stage.walk.is_none()
            && let Some(kid) = cx.session.project.kid_mut()
        {
            playback::toggle(kid, stage, cx.lib);
        }
        if Keys::hit(cx.ctx, &k.capture) {
            panels.capture.shoot();
        }
        props::take_files(cx, stage);
        let frozen = panels.capture.frozen(&cx.session.project);
        let recording = frozen.is_some();
        // The user's hand would fight a timeline's camera, which puts it back every frame.
        let steer = !recording && !panels.cutscenes.holds_view();
        let opts = ViewOpts { tools: !recording, pose: pose::posing(&cx.session.project), steer, actor: None, show: frozen };
        stage.few_tools = self.now == Section::Avatar;
        let picked = stage.selection;
        if tall {
            // Below the buttons that the frame has at the top.
            let top = cx.ctx.content_rect().top() + if going { 0.0 } else { ROUND + space::S };
            stage.room = Some(dock.clear().with_min_y(top));
        }
        let out = stage.view(&mut view, cx, opts);
        // A thing or a piece of the level clicked in the picture brings its panel forward, so
        // that what can be done with it is in sight.
        if std::mem::take(&mut stage.details) {
            dock.reveal(P::Selected, home(P::Selected));
        }
        if !tall && out.response.clicked() && stage.selection != picked && stage.selection != Selection::Kid && dock.contains(P::Selected) && !dock.is_showing(P::Selected) {
            dock.reveal(P::Selected, home(P::Selected));
        }
        if dock.is_showing(P::Items) && !recording {
            furnish::see_in(&view, out.rect, cx, stage);
        }
        panels.cutscenes.overlay(&view, out.rect, &stage.camera);
        if dock.is_showing(P::Capture) {
            panels.capture.draw_frame(&view, out.rect, &cx.prefs.capture);
        }
        panels.capture.work(cx, stage, out.rect, out.show.as_ref());
        panels.export.work(cx, stage, out.show.as_ref());
        panels.levels.watch(cx, stage);
        if panels.cutscenes.is_on() {
            self.sound.give_way();
        } else {
            self.sound.follow(cx, stage);
        }
        dock.show_floats(ui, area, &mut |ui, p| panels.draw(ui, p, cx, stage));
        panels.export.show(cx);
        if tall && self.now == Section::World && !going && !self.world.is_open() && !cx.session.project.scene().level.is_none() {
            self.whereabouts(ui, cx);
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if cx.session.project.scene().level.is_some() && icon_text_button(ui, Icon::Home, "Studio").on_hover_text("Leave the level and go back to the studio").clicked() {
            levels::to_studio(cx, stage);
        }
        if icon_text_button(ui, Icon::Export, "Export").on_hover_text("Save the kid or the scene as a 3D model  Ctrl+E").clicked() {
            self.ask_export(cx);
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, _cx: &mut Cx, stage: &mut Stage) {
        let world = self.now == Section::World;
        crate::sections::dock_menu(ui, self.dock(), home, || on_phones(Dock::new(if world { world_layout() } else { avatar_layout() }), world));
        ui.checkbox(&mut stage.overlays, "Handles and marks");
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            ("Drag", "Turn the view"),
            ("Right-drag", "Slide the view"),
            ("Right-click", "What can be done with the thing or the ground there"),
            ("Wheel", "Zoom"),
            ("Double-click", "Look at what is selected"),
            (&k.play, "Play or pause the emote"),
            (&k.select, "Select"),
            (&k.move_tool, "Move"),
            (&k.turn, "Turn"),
            (&k.size, "Size"),
            (&k.frame, "Frame the selection"),
            (&k.walk, "Walk as the kid"),
            (&k.fly, "Fly the camera"),
            ("W A S D", "Walk or fly"),
            ("Shift", "Run, or fly faster"),
            (&k.capture, "Take a picture"),
            ("Ctrl+Click", "Select several things"),
            ("Ctrl+A", "Select everything placed"),
            ("Arrow keys", "Move the selected thing by one step"),
            ("Page Up, Page Down", "Up and down by one step"),
            ("Comma, full stop", "Turn it by one step"),
            ("Ctrl+D", "Duplicate"),
            ("Ctrl+G", "Group, or take a group apart"),
            ("Delete", "Remove what is selected"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        self.ask_export(cx);
    }

    fn hint(&self, cx: &Cx, stage: &Stage) -> String {
        if stage.walk.is_some() {
            return "W A S D run, Shift walks, Space jumps and flies, Esc stops".into();
        }
        if stage.fly {
            return "W A S D fly, Q and E down and up, drag to look around".into();
        }
        if pose::posing(&cx.session.project) {
            return "Click a joint and drag its rings. Drag elsewhere to turn the view".into();
        }
        "Drag to turn, right-drag to slide, wheel to zoom, right-click a thing for what you can do with it".into()
    }

    fn leave(&mut self, cx: &mut Cx, stage: &mut Stage) {
        self.panels.cutscenes.stop(cx, stage);
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, AVATAR_DOCK, &mut self.avatar);
        store_dock(prefs, WORLD_DOCK, &mut self.world);
    }
}

/// What a panel shows until its part of the game is read, or when there is no game.
pub fn waiting(ui: &mut egui::Ui, cx: &mut Cx) {
    if cx.lib.root.is_none() {
        if empty_state(ui, Icon::Folder, "Sky was not found", "Sky Toybox reads clothes, levels and sounds from your own copy of the game.", Some(crate::shell::FIND_GAME)) {
            cx.act(Action::ChooseGameFolder);
        }
        return;
    }
    if let Some(e) = cx.lib.error.clone() {
        if empty_state(ui, Icon::Warning, "This part of the game could not be read", &e, Some("Choose another folder")) {
            cx.act(Action::ChooseGameFolder);
        }
        return;
    }
    let h = ui.available_height();
    ui.vertical_centered(|ui| {
        ui.add_space((h * 0.4).min(160.0));
        ui.label(Type::Body.weak("Reading the game"));
        ui.add_space(space::S);
        progress_bar(ui, 120.0, None);
    });
}

pub fn no_kid(ui: &mut egui::Ui, cx: &mut Cx) {
    if empty_state(ui, Icon::Kid, "No kid here", "Add one to dress, pose and animate it.", Some("Add a kid")) {
        let project = &mut cx.session.project;
        let name = project.scene().free_kid_name();
        let kid = project.new_kid(name);
        let scene = project.scene_mut();
        scene.active = kid.id;
        scene.kids.push(kid);
    }
}

#[cfg(test)]
mod tests;

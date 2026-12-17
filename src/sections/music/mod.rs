//! Music: the game's instruments to play on its own pad, and sheets to record, edit, practise
//! and share.
//!
//! The pad is in the middle with everything that plays above it. Instruments and sheets are on
//! the left, what belongs to the open sheet on the right, its notes on a timeline below.

mod desk;
mod engraving;
mod files;
mod game;
mod game_ui;
mod head;
mod instruments;
mod layers;
mod midi;
mod pad;
mod pages;
mod panels;
pub mod prefs;
mod roll;
mod score;
pub mod shelf;
mod stand;
#[cfg(test)]
mod game_tests;
#[cfg(test)]
mod tests;

use super::{Pane, load_dock, store_dock};
use crate::core::prefs::Keys;
use crate::core::{Action, Cx, Prefs};
use crate::stage::Stage;
use desk::{Desk, Home};
use egui::{Align2, Color32, Key, Modifiers, Rect, UiBuilder, vec2};
use music::{Pad, Sheet};
use roll::Tool;
use serde::{Deserialize, Serialize};
use stand::{Mode, Practice, Stand};
use std::path::Path;
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack, panels_menu};
use ui::icon::{Icon, icon_button, icon_text_button};
use ui::palette;
use ui::theme::{semibold, space};
use ui::widgets::{empty_state, progress_bar};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Instruments,
    Sheets,
    Timeline,
    Sheet,
    Export,
    Record,
    Practice,
    Midi,
    Game,
}

impl Panel for P {
    const ALL: &'static [P] = &[P::Instruments, P::Sheets, P::Timeline, P::Sheet, P::Export, P::Record, P::Practice, P::Midi, P::Game];

    fn title(self) -> &'static str {
        match self {
            P::Instruments => "Instruments",
            P::Sheets => "Sheets",
            P::Timeline => "Timeline",
            P::Sheet => "Sheet",
            P::Export => "Export",
            P::Record => "Record",
            P::Practice => "Practice",
            P::Midi => "MIDI",
            P::Game => "In the game",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Instruments => "Every instrument of the game, for the selected layer",
            P::Sheets => "Your sheets, those of the project and a few to begin with",
            P::Timeline => "The notes of the sheet, layer by layer",
            P::Sheet => "Name, composer, tempo and musical key of the open sheet",
            P::Export => "Save the sheet for others, as a picture or as a sound",
            P::Record => "Play on the pad and keep it",
            P::Practice => "Learn a layer: slower, in parts, with the sheet waiting for you",
            P::Midi => "Play with a keyboard that is plugged in",
            P::Game => "Play the sheet in the game by sending its key presses, and stop when its instrument is not shown",
        }
    }
}

fn home(p: P) -> Edge {
    match p {
        P::Instruments | P::Sheets => Edge::Left,
        P::Timeline => Edge::Bottom,
        _ => Edge::Right,
    }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(272.0, [Stack::new([P::Instruments]), Stack::new([P::Sheets])]),
        right: Side::new(292.0, [Stack::new([P::Sheet, P::Export]), Stack::new([P::Record, P::Practice, P::Midi, P::Game])]),
        bottom: Side::new(276.0, [Stack::new([P::Timeline])]),
        floats: Vec::new(),
    }
}

/// What the middle shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Pad,
    Pages,
    /// The sheet as staff notation.
    Score,
}

/// Something that waits until the instruments are read.
#[derive(Clone, Copy, PartialEq)]
enum Wait {
    Play,
    Record,
}

pub struct Room {
    desk: Desk,
    shelf: shelf::Shelf,
    stand: Stand,
    pad: pad::PadView,
    midi: midi::Midi,
    chooser: instruments::Chooser,
    roll: roll::Roll,
    naming: layers::Naming,
    files: files::Files,
    pages: pages::Pages,
    score: score::ScoreView,
    taps: panels::Taps,
    game: game::Game,
    starters: Vec<Sheet>,
    show: Show,
    /// A panel to bring to the front.
    want: Option<P>,
    wait: Option<Wait>,
    /// What other sections asked for, until the instruments are read.
    asked: Option<Action>,
    /// The sheet of the last time was opened.
    begun: bool,
    /// The volume to go back to from silence.
    loud: f32,
}

pub struct Music {
    dock: Dock<P>,
    room: Room,
}

impl Music {
    pub fn new(prefs: &Prefs) -> Self {
        let room = Room {
            desk: Desk::default(),
            shelf: shelf::Shelf::default(),
            stand: Stand::new(),
            pad: pad::PadView::default(),
            midi: midi::Midi::default(),
            chooser: instruments::Chooser::default(),
            roll: roll::Roll::default(),
            naming: layers::Naming::default(),
            files: files::Files::default(),
            pages: pages::Pages::default(),
            score: score::ScoreView::default(),
            taps: panels::Taps::default(),
            game: game::Game::default(),
            starters: music::tunes::all(),
            show: Show::Pad,
            want: None,
            wait: None,
            asked: None,
            begun: false,
            loud: 0.8,
        };
        Self { dock: load_dock(prefs, "music", layout()).keeping(Edge::Left), room }
    }

    /// The user's sheets, for the search. Empty until the section was open.
    pub fn sheets(&self) -> &[shelf::Entry] {
        &self.room.shelf.list
    }

    /// The instruments, for the search.
    pub fn instruments(&self) -> &[music::Instrument] {
        self.room.stand.all.as_ref().map_or(&[], |a| &a.list)
    }

    /// Reads both, without opening the section.
    pub fn read_lists(&mut self, cx: &mut Cx) {
        self.room.shelf.read(cx);
        self.room.stand.read(cx);
    }

    // For the tutorial: what happened so far.

    pub fn notes(&self) -> usize {
        self.room.desk.sheet().count()
    }

    pub fn instrument(&self) -> &str {
        &self.room.desk.now().instrument
    }

    pub fn shows_score(&self) -> bool {
        self.room.show == Show::Score
    }

    pub fn has_played(&self) -> bool {
        self.room.pad.last.is_some()
    }
}

/// Colours that tell layers apart, the first being the accent.
pub fn layer_colour(n: usize) -> Color32 {
    let p = palette();
    if n == 0 { p.accent } else { colour_on(n, p.is_light()) }
}

/// The same on white or dark ground of their own.
fn colour_on(n: usize, light: bool) -> Color32 {
    const HUES: [f32; 12] = [0.57, 0.1, 0.4, 0.92, 0.74, 0.03, 0.48, 0.15, 0.84, 0.3, 0.65, 0.98];
    let hue = HUES[n % HUES.len()];
    if light { egui::ecolor::Hsva::new(hue, 0.82, 0.68, 1.0).into() } else { egui::ecolor::Hsva::new(hue, 0.58, 0.93, 1.0).into() }
}

/// The computer's keys of a pad, row by row.
fn computer_keys_text(pad: Pad) -> String {
    let keys: Vec<String> = pad::computer_keys(pad).iter().map(|k| pad::cap(*k)).collect();
    keys.chunks(pad.columns()).map(|r| r.join(" ")).collect::<Vec<_>>().join("  \u{b7}  ")
}

fn part(ui: &mut egui::Ui, name: &str, rect: Rect) -> egui::Ui {
    let mut c = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
    c.set_clip_rect(rect.intersect(ui.clip_rect()));
    c
}

impl Room {
    /// The keys of the instrument that is being played.
    pub fn pad_now(&self) -> Pad {
        self.stand.pad(&self.desk.now().instrument)
    }

    // ---- playing ----

    fn finish(&self, cx: &Cx) -> music::record::Finish {
        stand::finish(cx.prefs.music.tidy, cx.prefs.music.replace, self.desk.sheet())
    }

    /// Stops whatever runs. A recording is kept and selected.
    pub fn stop(&mut self, cx: &Cx) {
        self.wait = None;
        let how = self.finish(cx);
        if let Some(notes) = self.stand.stop(&mut self.desk, how) {
            self.desk.picked = notes;
        }
    }

    pub fn toggle_play(&mut self, cx: &mut Cx) {
        if self.stand.is_playing() || self.wait.is_some() {
            self.stop(cx);
            return;
        }
        if self.stand.practice == Practice::Listen {
            if self.desk.sheet().count() == 0 {
                cx.notes.info("There is nothing to play yet. Record something with R, or open one of the sheets on the left");
                return;
            }
        } else if self.desk.now().notes.is_empty() {
            cx.notes.info("This layer has no notes to practise. Choose another one beside the timeline");
            return;
        }
        self.wait = Some(Wait::Play);
        self.begin(cx);
    }

    pub fn toggle_record(&mut self, cx: &mut Cx) {
        let on = self.stand.is_recording() || self.wait == Some(Wait::Record);
        if self.stand.is_playing() || on {
            self.stop(cx);
        }
        if !on {
            self.wait = Some(Wait::Record);
            self.begin(cx);
        }
    }

    /// Starts what waits, once the recordings of the instruments are there.
    fn begin(&mut self, cx: &mut Cx) {
        let Some(what) = self.wait else { return };
        if self.stand.all.is_none() || self.desk.sheet().layers.iter().any(|l| self.stand.is_loading(&l.instrument)) {
            if self.stand.problem.is_some() || cx.lib.root.is_none() {
                self.wait = None;
            }
            return;
        }
        self.wait = None;
        // One thing at a time is heard.
        cx.audio.player.sound.pause();
        cx.audio.player.mix.pause();
        match what {
            Wait::Play => self.stand.play(&self.desk, cx.prefs.music.click),
            Wait::Record => {
                self.desk.picked.clear();
                self.stand.record(&self.desk, cx.prefs.music.count_in);
            }
        }
    }

    /// To the start of the part to go round in, or of the sheet.
    pub fn to_start(&mut self) {
        let at = self.stand.around(self.desk.sheet()).map_or(0, |r| r.0);
        self.stand.seek(f64::from(at));
    }

    // ---- keys ----

    fn keys(&mut self, cx: &mut Cx) {
        let ctx = cx.ctx;
        if ctx.egui_wants_keyboard_input() || ctx.any_popup_open() || self.files.is_asking() || self.game.rebinding.is_some() {
            return;
        }
        let key = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let with = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if Keys::hit(ctx, &cx.prefs.keys.play) {
            self.toggle_play(cx);
        }
        // Longer chords first: egui matches a chord even when more modifiers are held.
        if with(Modifiers::COMMAND, Key::A) {
            self.desk.picked = self.desk.all_of_layer();
        }
        if with(Modifiers::COMMAND, Key::D) {
            self.duplicate();
        }
        for (k, steps) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if with(Modifiers::SHIFT, k) {
                self.stretch(cx, steps);
            }
            if key(k) {
                self.nudge(cx, steps, 0);
            }
        }
        for (k, by) in [(Key::ArrowUp, 1), (Key::ArrowDown, -1)] {
            if key(k) {
                self.nudge(cx, 0, by);
            }
        }
        if key(Key::Delete) || key(Key::Backspace) {
            self.delete_picked();
        }
        if key(Key::R) {
            self.toggle_record(cx);
        }
        if key(Key::G) {
            self.stand.looping = !self.stand.looping;
        }
        if key(Key::T) {
            cx.prefs.music.click = !cx.prefs.music.click;
        }
        if key(Key::Q) {
            self.quantise(cx);
        }
        for (k, t) in [(Key::V, Tool::Select), (Key::B, Tool::Draw), (Key::E, Tool::Erase)] {
            if key(k) {
                self.roll.tool = t;
            }
        }
        if key(Key::Z) {
            self.roll.whole();
        }
        if key(Key::Plus) || key(Key::Equals) {
            self.roll.zoom(1.4, None);
        }
        if key(Key::Minus) {
            self.roll.zoom(1.0 / 1.4, None);
        }
        if key(Key::Home) {
            self.to_start();
        }
        if key(Key::Escape) {
            if self.midi.learning.is_some() {
                self.midi.learning = None;
            } else if self.stand.is_recording() {
                self.throw_away(cx);
            } else if !self.desk.picked.is_empty() {
                self.desk.picked.clear();
            } else {
                self.stop(cx);
            }
        }
        let mut text = None;
        let (mut copy, mut cut) = (false, false);
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut = true,
                    egui::Event::Paste(t) => text = Some(t.clone()),
                    _ => {}
                }
            }
        });
        if copy || cut {
            self.copy_picked(cx);
        }
        if cut {
            self.delete_picked();
        }
        if let Some(t) = text {
            let mine = |s: &str| s.split_whitespace().collect::<String>();
            if !self.desk.clip.is_empty() && mine(&t) == mine(&self.desk.clip_text) {
                self.paste(self.stand.position().max(0.0) as u32);
            } else {
                self.paste_text(cx, &t);
            }
        }
    }

    /// Ends a recording without keeping it.
    pub fn throw_away(&mut self, cx: &Cx) {
        if self.stand.is_recording() {
            self.stand.mode = Mode::Playing;
            self.stop(cx);
            self.stand.rewind();
        }
    }

    // ---- what other sections ask for ----

    fn answer(&mut self, cx: &mut Cx) {
        match &self.asked {
            None => {}
            Some(Action::OpenSheet(p)) => {
                let p = p.clone();
                self.asked = None;
                self.open_path(cx, &p);
            }
            Some(Action::OpenProjectSheet(id)) => {
                let id = *id;
                self.asked = None;
                self.open_in_project(cx, id);
            }
            Some(_) if self.stand.all.is_none() => {
                if self.stand.problem.is_some() || cx.lib.root.is_none() {
                    self.asked = None;
                }
            }
            Some(Action::Instrument(id)) => {
                let id = id.clone();
                self.asked = None;
                self.choose(cx, &id);
                self.want = Some(P::Instruments);
            }
            Some(Action::PlayOnPad { bank, name }) => {
                let all = self.stand.all.clone();
                let found = all.as_ref().and_then(|a| a.playing(a.index().find(bank, name)?).map(|(i, key)| (i.id.clone(), i.title.clone(), key)));
                self.asked = None;
                match found {
                    Some((id, title, key)) => {
                        self.choose(cx, &id);
                        self.show = Show::Pad;
                        self.want = Some(P::Instruments);
                        if let Some(k) = key {
                            self.pad.last = Some(k as u8);
                            self.pad.flash(k as u8);
                        }
                        cx.notes.info(format!("{title} is on the pad"));
                    }
                    None => cx.notes.info("No instrument plays this sound"),
                }
            }
            Some(_) => self.asked = None,
        }
    }

    // ---- drawing ----

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx) {
        match p {
            P::Instruments => self.instruments_panel(ui, cx),
            P::Sheets => self.library(ui, cx),
            P::Timeline => self.timeline(ui, cx),
            P::Sheet => self.sheet_panel(ui, cx),
            P::Export => self.export_panel(ui, cx),
            P::Record => self.record_panel(ui, cx),
            P::Practice => self.practice_panel(ui, cx),
            P::Midi => self.midi_panel(ui, cx),
            P::Game => self.game_panel(ui, cx),
        }
    }

    fn centre(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        // In a very narrow window the panels cover a part of the middle.
        let rect = ui.max_rect().intersect(ui.clip_rect());
        ui.painter().rect_filled(rect, 0.0, p.region);
        let rest = self.head(ui, cx, rect);
        if self.show == Show::Pages {
            ui.painter().rect_filled(rest, 0.0, p.window);
            self.show_pages(ui, cx, rest);
            return;
        }
        if self.show == Show::Score {
            ui.painter().rect_filled(rest, 0.0, p.window);
            self.show_score(ui, cx, rest);
            return;
        }
        if self.stand.all.is_none() {
            let ui = &mut part(ui, "no-pad", rest);
            if let Some(why) = &self.stand.problem {
                empty_state(ui, Icon::Warning, "The instruments could not be read", why, None);
            } else if cx.lib.root.is_none() {
                if empty_state(ui, Icon::Music, "Sky was not found", "The pad plays with the recordings of your own copy of the game. Sheets can be opened and edited without it.", Some("Choose the Sky folder")) {
                    cx.act(Action::ChooseGameFolder);
                }
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(rest.height() * 0.42);
                    progress_bar(ui, 120.0, None);
                    ui.add_space(space::S);
                    ui.label(ui::theme::Type::Body.weak("Reading the instruments"));
                });
            }
            return;
        }
        let margin = (rest.height() * 0.05).clamp(6.0, 28.0);
        self.show_pad(ui, cx, Rect::from_min_max(rest.min + vec2(space::L, margin * 0.4), rest.max - vec2(space::L, margin)));
        // The count before a recording, large over the pad.
        let at = self.stand.position();
        if self.stand.is_playing() && at < 0.0 {
            let n = (-at / f64::from(music::BEAT)).ceil() as u32;
            let size = (rest.height() * 0.34).clamp(60.0, 160.0);
            ui.painter().circle_filled(rest.center(), size * 0.72, p.region.gamma_multiply(0.92));
            ui.painter().circle_stroke(rest.center(), size * 0.72, egui::Stroke::new(2.0, if self.stand.is_recording() { p.error() } else { p.accent }));
            ui.painter().text(rest.center(), Align2::CENTER_CENTER, n, egui::FontId::new(size, semibold()), p.text);
        }
    }
}

impl Pane for Music {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let area = ui.max_rect();
        let room = &mut self.room;
        if !room.begun {
            room.begun = true;
            if let Some(p) = cx.prefs.music.last.clone().filter(|p| p.exists())
                && let Some(s) = shelf::read_own(Path::new(&p))
            {
                room.desk.open(s, Home::Own(p));
            }
        }
        // Keys are to be heard at once, which takes an output that is open already.
        cx.audio.player.hold(true);
        let sheet = std::sync::Arc::clone(room.desk.sheet());
        room.stand.work(cx, &sheet);
        let before = room.stand.before;
        room.stand.follow(&room.desk);
        room.work_midi(cx);
        room.follow_midi();
        room.work_files(cx);
        room.answer(cx);
        room.begin(cx);
        // Before the keys, so that Escape stops what is sent and a key being chosen is not played.
        room.game_tick(cx);
        room.game_rebind(cx);
        room.keys(cx);
        if !room.files.is_asking() {
            room.play_computer_keys(cx);
        }
        room.light(cx.dt, before);
        room.work_taste(cx.dt);

        let dock = &mut self.dock;
        let centre = dock.show(ui, area, &mut |ui, p| room.panel(ui, p, cx));
        room.centre(&mut part(ui, "centre", centre), cx);
        dock.show_floats(ui, area, &mut |ui, p| room.panel(ui, p, cx));
        room.game_window(cx.ctx, cx);
        room.fitting(cx);
        if let Some(p) = room.want.take() {
            self.dock.reveal(p, home(p));
            cx.ctx.request_repaint();
        }
        // Last, so that what was changed above is heard from this frame on.
        room.shelf.work(cx, &mut room.desk);
        let (click, replace) = (cx.prefs.music.click, cx.prefs.music.replace);
        room.stand.tell(&room.desk, click, replace);
        if room.stand.is_playing() || room.is_lit() || room.is_midi_lit() || room.roll.is_busy() {
            cx.ctx.request_repaint();
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let room = &mut self.room;
        let some = room.desk.sheet().count() > 0;
        let r = ui.add_enabled_ui(some && !room.files.is_busy(), |ui| icon_text_button(ui, Icon::Export, "Export")).inner;
        if r.on_hover_text(format!("Save the open sheet as the Export panel is set: {}  Ctrl+E", cx.prefs.music.format.label())).on_disabled_hover_text("This sheet has no notes yet").clicked() {
            room.ask_export(cx);
        }
        let r = ui.add_enabled_ui(some, |ui| icon_text_button(ui, Icon::Film, "Add to film")).inner;
        if r.on_hover_text("Put the sheet on the film's timeline as a sound").on_disabled_hover_text("This sheet has no notes yet").clicked() {
            room.to_film(cx);
        }
        if icon_button(ui, Icon::Import, "Import sheets and MIDI files").clicked() {
            room.ask_import(cx);
        }
        if icon_text_button(ui, Icon::Piano, "In the game").on_hover_text(P::Game.purpose()).clicked() {
            room.want = Some(P::Game);
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        ui.menu_button("Panels", |ui| panels_menu(ui, &mut self.dock, home));
        if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
            self.dock = Dock::new(layout()).keeping(Edge::Left);
            self.dock.mark_changed();
        }
        ui.radio_value(&mut self.room.show, Show::Pad, "The pad");
        ui.radio_value(&mut self.room.show, Show::Pages, "The sheet as pages");
        ui.radio_value(&mut self.room.show, Show::Score, "The sheet as music notation");
        ui.menu_button("Written on the keys", |ui| {
            for (l, text) in head::LABELS {
                ui.radio_value(&mut cx.prefs.music.labels, l, text);
            }
        });
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        let mut rows = vec![(computer_keys_text(Pad::Fifteen), "The fifteen keys of the pad"), (computer_keys_text(Pad::Eight), "Drums and bells with eight keys")];
        rows.extend(super::keys_and_moves(&[
            (&k.play, "Play or pause"),
            ("R", "Record, and stop to keep it"),
            ("Esc", "Stop, or throw a recording away"),
            ("Home", "To the start"),
            ("G", "Go round"),
            ("T", "Metronome"),
            ("V, B, E", "Select, draw, erase notes"),
            ("Q", "Pull notes to the grid"),
            ("Arrow keys", "Move the selected notes"),
            ("Shift+Left and Right", "Make them shorter or longer"),
            ("Delete", "Delete them"),
            ("Ctrl+A, C, X, V", "Select all, copy, cut, paste"),
            ("Ctrl+D", "Duplicate the selection"),
            ("Alt+drag", "Move without the grid"),
            ("Ctrl+wheel, + and -", "Zoom the timeline"),
            ("Z", "Show the whole sheet"),
            ("Ctrl+E", "Export"),
        ]));
        rows
    }

    fn export(&mut self, cx: &mut Cx) {
        self.room.ask_export(cx);
    }

    fn hint(&self, _cx: &Cx, _stage: &Stage) -> String {
        let room = &self.room;
        if room.midi.learning.is_some() {
            "Press a key on your MIDI keyboard, Esc ends".into()
        } else if room.show == Show::Score && !room.stand.is_recording() {
            "Space plays, click a note to go there. Export writes MusicXML, PDF or pictures of these pages".into()
        } else if room.stand.is_recording() {
            "R or Space ends the recording and keeps it, Esc throws it away".into()
        } else if !room.desk.picked.is_empty() {
            "Arrow keys move the notes, Shift+arrows change their length, Q pulls them to the grid, Delete removes them".into()
        } else if room.roll.tool == Tool::Draw {
            "Click in the timeline to put a note there, drag for a longer one, V goes back to selecting".into()
        } else if room.roll.tool == Tool::Erase {
            "Drag over notes to erase them, V goes back to selecting".into()
        } else {
            "Space plays, R records, the letters on the keys play the pad".into()
        }
    }

    fn act(&mut self, action: Action, cx: &mut Cx, _stage: &mut Stage) {
        self.room.asked = Some(action);
        cx.ctx.request_repaint();
    }

    fn history(&self) -> Option<[Option<String>; 2]> {
        Some(self.room.desk.steps().map(|s| s.map(str::to_owned)))
    }

    fn step_history(&mut self, redo: bool, cx: &mut Cx) {
        let room = &mut self.room;
        if room.stand.is_recording() {
            room.stop(cx);
        }
        if let Some(what) = room.desk.step(redo) {
            cx.notes.info(format!("{} {what}", if redo { "Redid" } else { "Undid" }));
        }
    }

    fn leave(&mut self, cx: &mut Cx, _stage: &mut Stage) {
        let room = &mut self.room;
        room.stop(cx);
        // Dropping what sends the keys stops it and lets go of them.
        room.game.playing = None;
        room.game.learning = None;
        room.lift_all(cx);
        room.shelf.keep(cx, &mut room.desk);
        if let Some(k) = &room.midi.keyboard {
            k.set_active(false);
        }
        if let Some(b) = &room.stand.band {
            b.hush();
        }
        cx.audio.player.hold(false);
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "music", &mut self.dock);
        let room = &mut self.room;
        if let Err(e) = room.shelf.keep_own(&mut room.desk) {
            eprintln!("the sheet was not saved: {e}");
        }
        if let Home::Own(p) = &room.desk.home {
            prefs.music.last = Some(p.clone());
        }
    }
}

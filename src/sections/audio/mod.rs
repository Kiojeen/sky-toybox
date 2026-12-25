//! Audio: every sound of the game to find, hear, change and save.
//!
//! The list is on the left, the open sound in the middle, effects, details and export on the
//! right. Leaving the section lets the sound play to its end, without going round again; the
//! film's sound, or another sound, takes over when it starts.

mod about;
mod curve;
mod deck;
mod effects;
mod level;
pub mod list;
pub mod names;
mod output;
pub mod prefs;
#[cfg(test)]
mod tests;
mod wave;

use super::{Pane, load_dock, store_dock, studio};
use crate::core::jobs::{Job, Jobs};
use crate::core::pick::{self, Pick};
use crate::core::prefs::Keys;
use crate::core::{Action, Cx, Prefs};
use crate::stage::Stage;
use deck::{Deck, Item};
use egui::{Align, Key, Layout, Modifiers, Rect, Sense, UiBuilder, pos2, vec2};
use list::{Ask, List};
use names::{Emote, Names, Plan};
use serde::{Deserialize, Serialize};
use audio::bank::AudioIndex;
use audio::files;
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{empty_state, paint_text, progress_bar, segmented};
use std::sync::Arc;
use wave::{Look, Wave};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Sounds,
    Effects,
    About,
    Export,
}

impl Panel for P {
    const ALL: &'static [P] = &[P::Sounds, P::Effects, P::About, P::Export];

    fn title(self) -> &'static str {
        match self {
            P::Sounds => "Sounds",
            P::Effects => "Effects",
            P::About => "About",
            P::Export => "Export",
        }
    }

    fn icon(self) -> Icon {
        match self {
            P::Sounds => Icon::Sound,
            P::Effects => Icon::Sliders,
            P::About => Icon::Info,
            P::Export => Icon::Export,
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Sounds => "Every sound and piece of music in the game",
            P::Effects => "Change how the sound is heard",
            P::About => "What the sound is and where the game plays it",
            P::Export => "Save sounds as WAV files",
        }
    }
}

fn home(p: P) -> Edge {
    if p == P::Sounds { Edge::Left } else { Edge::Right }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(332.0, [Stack::new([P::Sounds])]),
        right: Side::new(324.0, [Stack::new([P::Effects, P::About, P::Export])]),
        bottom: Side::new(120.0, []),
        floats: Vec::new(),
    }
}

const TOP: f32 = 52.0;
const TRANSPORT: f32 = 44.0;

/// What names were built from: the list of sounds, and whether the world and emotes were there.
type Built = (usize, bool, bool);

struct Room {
    list: List,
    deck: Deck,
    wave: Wave,
    levels: level::Levels,
    effects: effects::Effects,
    output: output::Output,
    names: Option<Arc<Names>>,
    naming: Option<(Built, Job<Names>)>,
    built: Option<Built>,
    quiet: Jobs,
    /// A sound another section wants to see, until the list is read.
    wanted: Option<(String, String)>,
    file: Option<Pick>,
    /// The volume to go back to from silence.
    loud: f32,
}

pub struct Sounds {
    dock: Dock<P>,
    room: Room,
}

impl Sounds {
    pub fn new(prefs: &Prefs) -> Self {
        let room = Room {
            list: List::default(),
            deck: Deck::default(),
            wave: Wave::default(),
            levels: level::Levels::default(),
            effects: effects::Effects::default(),
            output: output::Output::default(),
            names: None,
            naming: None,
            built: None,
            quiet: Jobs::default(),
            wanted: None,
            file: None,
            loud: 0.8,
        };
        Self { dock: load_dock(prefs, "audio", layout()).keeping(Edge::Left), room }
    }

    /// A sound is open.
    pub fn is_open(&self) -> bool {
        self.room.deck.open.is_some()
    }
}

/// The list of sounds and their names, once both are read.
struct Game {
    index: Arc<AudioIndex>,
    names: Arc<Names>,
}

impl Room {
    /// Builds the names when the sounds are read, and again when the world and emotes are.
    fn name(&mut self, cx: &mut Cx) -> Option<Game> {
        let index = Arc::clone(cx.lib.sounds.as_ref()?);
        let now: Built = (Arc::as_ptr(&index) as usize, cx.lib.world.is_some(), cx.lib.anims.is_some());
        if self.built.is_some_and(|b| b.0 != now.0) {
            // Another copy of the game.
            (self.names, self.built) = (None, None);
        }
        if let Some((built, job)) = &self.naming
            && let Some(done) = job.poll()
        {
            match done {
                Ok(n) if built.0 == now.0 => {
                    self.list.first(&n);
                    self.names = Some(Arc::new(n));
                    self.built = Some(*built);
                }
                Ok(_) => {}
                Err(e) => eprintln!("sounds could not be named: {e:#}"),
            }
            self.naming = None;
        }
        if self.naming.is_none() && self.built != Some(now) {
            let emotes = cx.lib.anims.as_ref().map(|a| a.browser_items.iter().map(|i| Emote { name: i.display_name().into(), clips: studio::emotes::clips_of(i) }).collect());
            let plan = Plan {
                index: Arc::clone(&index),
                world: cx.lib.world.clone(),
                emotes: emotes.unwrap_or_default(),
                levels: cx.lib.levels.iter().map(|l| l.id.clone()).collect(),
            };
            self.naming = Some((now, Job::start(&mut self.quiet, cx.ctx, "Naming the sounds", move |_| Ok(Names::build(plan)))));
        }
        Some(Game { index, names: Arc::clone(self.names.as_ref()?) })
    }

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx, game: Option<&Game>) {
        match p {
            P::Sounds => {
                let Some(g) = game else {
                    studio::waiting(ui, cx);
                    return;
                };
                let now = self.sound();
                if let Some(ask) = self.list.show(ui, cx, &g.index, &g.names, now) {
                    self.answer(ask, cx, g);
                }
            }
            P::Effects => self.effects.show(ui, cx, &mut self.deck),
            P::About => {
                if let Some(text) = about::show(ui, cx, &self.deck, game.map(|g| (&*g.index, &*g.names))) {
                    self.list.text = text;
                }
            }
            P::Export => self.output.show(ui, cx, &self.deck, &self.list, game.map(|g| (&g.index, &*g.names))),
        }
    }

    /// The game's sound that is open or about to be.
    fn sound(&self) -> Option<usize> {
        match self.deck.item() {
            Some(Item::Game(i)) => Some(*i),
            _ => None,
        }
    }

    fn answer(&mut self, ask: Ask, cx: &mut Cx, g: &Game) {
        match ask {
            Ask::Pick(i) => self.deck.open_game(&g.index, &g.names, i, cx.prefs.audio.autoplay),
            Ask::Play(i) => self.deck.open_game(&g.index, &g.names, i, true),
            Ask::ExportMarked => self.output.ask_many(cx, self.list.marked.iter().copied().collect()),
            Ask::ExportBank(b) => self.output.ask_many(cx, g.names.banks[b].sounds.clone().collect()),
            Ask::ToFilm(i) => cx.act(Action::SoundToFilm(g.names.pick(&g.index, i))),
        }
    }

    fn ask_file(&mut self, cx: &Cx) {
        if self.file.is_none() {
            let dir = data::paths::home_dir().unwrap_or_default();
            self.file = Some(Pick::open(cx.ctx, &dir, "Open a sound of your own", Some(("Sounds", &files::EXTENSIONS))));
        }
    }

    fn centre(&mut self, ui: &mut egui::Ui, cx: &mut Cx, game: Option<&Game>) {
        let p = palette();
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, p.region);
        if self.deck.open.is_none() {
            if let Some((_, why)) = &self.deck.problem {
                empty_state(ui, Icon::Warning, "This sound cannot be opened", why, None);
            } else if self.deck.is_reading() {
                ui.vertical_centered(|ui| {
                    ui.add_space(rect.height() * 0.45);
                    progress_bar(ui, 120.0, None);
                });
            } else if empty_state(ui, Icon::Sound, "Nothing is open", if phone::HERE { "Pick a sound in the list, or open a WAV, Ogg Vorbis or MP3 file." } else { "Pick a sound in the list, or drop a WAV, Ogg Vorbis or MP3 file here." }, Some("Open a file")) {
                self.ask_file(cx);
            }
            return;
        }
        let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + TOP));
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - TRANSPORT), rect.max);
        // A low window loses the spectrum first, then the overview.
        let mut y = foot.top();
        let mut band = |h: f32, room: f32| {
            (y - top.bottom() - h >= room).then(|| {
                y -= h;
                Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + h))
            })
        };
        let spectrum = band(level::HEIGHT, 190.0);
        let strip = band(wave::OVERVIEW, 110.0);
        let main = Rect::from_min_max(top.left_bottom(), pos2(rect.right(), y));

        self.heading(&mut part(ui, "heading", top), cx, game);
        let frames = self.deck.open.as_ref().map_or(0.0, deck::Open::frames);
        self.wave.follow(&self.deck, frames);
        let player = &cx.audio.player;
        let silent = self.deck.bypass && !cx.prefs.audio.fx.is_clean();
        self.wave.show(ui, main, &mut self.deck, player, cx.prefs.audio.looping, silent);
        let line = egui::Stroke::new(1.0, p.hairline);
        if let Some(r) = strip {
            self.wave.strip(ui, r, &self.deck, player);
            ui.painter().hline(r.x_range(), r.top(), line);
        }
        if let Some(r) = spectrum {
            self.levels.show(ui, r, &self.deck, player, cx.dt);
            ui.painter().hline(r.x_range(), r.top(), line);
        }
        ui.painter().hline(foot.x_range(), foot.top(), line);
        self.transport(&mut part(ui, "transport", foot), cx);
    }

    fn heading(&mut self, ui: &mut egui::Ui, cx: &mut Cx, game: Option<&Game>) {
        let p = palette();
        let Some(o) = &self.deck.open else { return };
        let rect = ui.max_rect();
        let mut tools = ui.new_child(UiBuilder::new().id_salt("tools").max_rect(rect.shrink2(vec2(space::M, 0.0))).layout(Layout::right_to_left(Align::Center)));
        let frames = o.frames();
        tools.spacing_mut().item_spacing.x = space::XS;
        if icon_button(&mut tools, Icon::Plus, "Zoom in (+)").clicked() {
            self.wave.view.zoom(0.5, None, frames);
        }
        if icon_button(&mut tools, Icon::Minus, "Zoom out (-)").clicked() {
            self.wave.view.zoom(2.0, None, frames);
        }
        let whole = self.wave.view.is_whole(frames);
        if tools.add_enabled_ui(!whole, |ui| icon_button(ui, Icon::Focus, "Show the whole sound")).inner.clicked() {
            self.wave.view = wave::View::default();
        }
        tools.add_space(space::S);
        segmented(&mut tools, &mut self.wave.look, &[(Look::Waveform, "Waveform"), (Look::Spectrogram, "Spectrogram")]);
        let end = tools.min_rect().left() - space::M;

        let mut x = rect.left() + space::M;
        if let (Some(g), Item::Game(i)) = (game, &o.item) {
            let fav = cx.prefs.favourite_sounds.contains(&g.names.favourite(&g.index, *i));
            let spot = Rect::from_center_size(pos2(x + 8.0, rect.top() + 19.0), vec2(24.0, 24.0));
            let r = ui.interact(spot, ui.scope_id().with("star"), Sense::click());
            let ink = if fav { p.accent } else if r.hovered() { p.text } else { p.text_weak };
            paint_icon(ui.painter(), spot.shrink(4.0), if fav { Icon::StarFilled } else { Icon::Star }, ink);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, fav, "Favourite"));
            if r.on_hover_text(if fav { "Remove from favourites (F)" } else { "Add to favourites (F)" }).clicked() {
                list::toggle_favourite(cx, &g.index, &g.names, *i);
            }
            x += 26.0;
        }
        let title = paint_text(ui.painter(), pos2(x, rect.top() + 19.0), &o.title, Type::Title.font(), p.text, end - x);
        if o.changes > 0 {
            let note = format!("changed {}", if o.changes == 1 { "once".into() } else { format!("{} times", o.changes) });
            paint_text(ui.painter(), pos2(title.right() + space::S, rect.top() + 20.0), &note, Type::Caption.font(), p.text_weak, (end - title.right() - space::S).max(4.0));
        }
        let mut facts = Vec::new();
        if let (Some(g), Item::Game(i)) = (game, &o.item) {
            let s = &g.index.sounds[*i];
            facts.extend([s.info.name.clone(), g.names.banks[s.group].title.clone(), g.names.banks[s.group].realm.to_owned()]);
        } else {
            facts.push("Your own file".into());
        }
        facts.push(about::kilohertz(o.sound.pcm.sample_rate));
        facts.push(about::channels(o.sound.pcm.channels));
        paint_text(ui.painter(), pos2(rect.left() + space::M, rect.top() + 39.0), &facts.join("  \u{b7}  "), Type::Caption.font(), p.text_weak, end - rect.left() - space::M);
    }

    fn transport(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let player = cx.audio.player.clone();
        let Some(o) = &self.deck.open else { return };
        let (rate, frames, points) = (o.rate(), o.frames(), o.loop_points());
        let playing = player.sound.is_playing();
        let rect = ui.max_rect().shrink2(vec2(space::M, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            if icon_button(ui, Icon::ToStart, "To the start (Home)").clicked() {
                player.sound.seek(self.deck.part.map_or(0.0, |p| p.0));
            }
            let tip = format!("{} ({})", if playing { "Pause" } else { "Play" }, cx.prefs.keys.play);
            if play_button(ui, playing, &tip).clicked() {
                self.deck.toggle(&player);
            }
            if icon_button(ui, Icon::Stop, "Stop (Esc)").clicked() {
                player.sound.stop();
            }
            ui.add_space(space::XS);
            let what = if self.deck.part.is_some() {
                "Go round in the selection (L)"
            } else if points.is_some() {
                "Go round at the sound's loop points (L)"
            } else {
                "Go round from end to start (L)"
            };
            if icon_toggle(ui, cx.prefs.audio.looping, Icon::Loop, what).clicked() {
                cx.prefs.audio.looping = !cx.prefs.audio.looping;
            }
            effects::compare(ui, &mut self.deck, &cx.prefs.audio.fx);
            ui.add_space(space::S);

            // A fixed width, so that nothing beside it moves while the time runs.
            // On a phone the ruler above says how long the sound is.
            let roomy = rect.width() > 400.0;
            let (clock, _) = ui.allocate_exact_size(vec2(if roomy { 124.0 } else { 52.0 }, 24.0), Sense::hover());
            let now = ui.painter().text(clock.left_center(), egui::Align2::LEFT_CENTER, time(player.sound.position().clamp(0.0, frames) / rate, 2), Type::Strong.font(), p.text);
            if roomy {
                ui.painter().text(pos2(now.right() + 6.0, clock.center().y), egui::Align2::LEFT_CENTER, format!("of {}", time(frames / rate, 2)), Type::Body.font(), p.text_weak);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let v = &mut cx.prefs.volume;
                ui.spacing_mut().slider_width = if roomy { 96.0 } else { 56.0 };
                ui::widgets::slider(ui, v, 0.0..=1.0, false).on_hover_text(format!("Volume {:.0}%", *v * 100.0));
                let muted = *v <= 0.0;
                if icon_button(ui, if muted { Icon::Mute } else { Icon::Speaker }, if muted { "Sound on" } else { "Silence" }).clicked() {
                    if muted {
                        *v = self.loud;
                    } else {
                        (self.loud, *v) = (*v, 0.0);
                    }
                }
                if let Some(why) = player.status().problem {
                    ui.label(Type::Caption.text("No sound output").color(p.warn())).on_hover_text(why);
                }
                let Some(part) = self.deck.part else { return };
                ui.add_space(space::S);
                if icon_button(ui, Icon::Close, "Clear the selection (Esc)").clicked() {
                    self.deck.part = None;
                }
                if icon_button(ui, Icon::Focus, "Zoom to the selection (Z)").clicked() {
                    self.wave.view.show(part, frames);
                }
                // All of it or only its length: half a time says nothing.
                let font = Type::Caption.font();
                let wide = |ui: &egui::Ui, s: &str| ui.painter().layout_no_wrap(s.to_owned(), font.clone(), p.text).size().x;
                let full = wave::part_text(part, rate);
                let short = length((part.1 - part.0) / rate);
                if wide(ui, &full) < ui.available_width() {
                    ui.label(Type::Caption.weak(full));
                } else if wide(ui, &short) < ui.available_width() {
                    ui.label(Type::Caption.weak(short)).on_hover_text(full);
                }
            });
        });
    }

    fn keys(&mut self, ui: &egui::Ui, cx: &mut Cx, game: Option<&Game>) {
        let ctx = cx.ctx;
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ctx.memory_mut(|m| m.request_focus(list::search_id()));
        }
        // A field has lost the keyboard by the time Escape is read, so naming is asked for itself.
        if ctx.egui_wants_keyboard_input() || ui.ctx().any_popup_open() || self.effects.is_naming() {
            return;
        }
        let player = &cx.audio.player;
        let key = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if Keys::hit(ctx, &cx.prefs.keys.play) {
            self.deck.toggle(player);
        }
        if key(Key::Enter) {
            player.sound.seek(self.deck.part.map_or(0.0, |p| p.0));
            if self.deck.open.is_some() {
                player.sound.play();
            }
        }
        if key(Key::Escape) {
            if !self.list.marked.is_empty() {
                self.list.marked.clear();
            } else if self.deck.part.is_some() {
                self.deck.part = None;
            } else {
                player.sound.stop();
            }
        }
        if key(Key::Home) {
            player.sound.seek(self.deck.part.map_or(0.0, |p| p.0));
        }
        if key(Key::L) {
            cx.prefs.audio.looping = !cx.prefs.audio.looping;
        }
        if key(Key::B) && !cx.prefs.audio.fx.is_clean() {
            self.deck.bypass = !self.deck.bypass;
        }
        if key(Key::F) && let (Some(g), Some(i)) = (game, self.sound()) {
            list::toggle_favourite(cx, &g.index, &g.names, i);
        }
        let Some(o) = &self.deck.open else { return };
        let frames = o.frames();
        if key(Key::Plus) || key(Key::Equals) {
            self.wave.view.zoom(0.5, None, frames);
        }
        if key(Key::Minus) {
            self.wave.view.zoom(2.0, None, frames);
        }
        if key(Key::Z) {
            match self.deck.part {
                Some(part) => self.wave.view.show(part, frames),
                None => self.wave.view = wave::View::default(),
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            self.deck.part = Some((0.0, frames));
        }
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            ctx.copy_text(o.file_stem.clone());
            cx.notes.info(format!("Copied {}", o.file_stem));
        }
    }
}

fn part(ui: &mut egui::Ui, name: &str, rect: Rect) -> egui::Ui {
    let mut c = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
    c.set_clip_rect(rect);
    c
}

/// The one accented button of the section.
fn play_button(ui: &mut egui::Ui, playing: bool, tip: &str) -> egui::Response {
    let p = palette();
    let (rect, r) = ui.allocate_exact_size(vec2(40.0, 28.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if playing { "Pause" } else { "Play" }));
    ui.painter().rect_filled(rect, 4.0, if r.hovered() { p.accent_hover() } else { p.accent });
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Outside);
    }
    paint_icon(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), if playing { Icon::Pause } else { Icon::Play }, p.on_accent());
    r.on_hover_text(tip)
}

impl Pane for Sounds {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let area = ui.max_rect();
        let room = &mut self.room;
        room.deck.away = false;
        let game = room.name(cx);
        if let (Some(g), Some((bank, name))) = (&game, &room.wanted) {
            if let Some(i) = g.index.find(bank, name) {
                room.deck.open_game(&g.index, &g.names, i, cx.prefs.audio.autoplay);
                room.list.reveal(&g.index, &g.names, i);
            } else {
                cx.notes.error(format!("There is no sound called {name} in this version of the game"));
            }
            room.wanted = None;
        }
        let dropped = cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| files::is_sound(p)));
        if let Some(path) = dropped.or_else(|| pick::chosen(&mut room.file)) {
            room.deck.open_file(path, cx.prefs.audio.autoplay);
        }
        room.deck.work(cx);
        room.output.work(cx, &room.deck, game.as_ref().map(|g| &g.index));
        room.keys(ui, cx, game.as_ref());

        let dock = &mut self.dock;
        let centre = dock.show(ui, area, &mut |ui, p| room.panel(ui, p, cx, game.as_ref()));
        room.centre(&mut part(ui, "centre", centre), cx, game.as_ref());
        dock.show_floats(ui, area, &mut |ui, p| room.panel(ui, p, cx, game.as_ref()));
        // Last, so that what was changed above is heard from this frame on.
        room.deck.work(cx);
        room.deck.sync(&cx.audio.player, &cx.prefs.audio.fx, cx.prefs.audio.looping);
        if cx.audio.player.sound.is_playing() {
            cx.ctx.request_repaint();
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let room = &mut self.room;
        let open = room.deck.open.is_some();
        let r = ui.add_enabled_ui(open && !room.output.is_busy(), |ui| icon_text_button(ui, Icon::Export, "Export")).inner;
        if r.on_hover_text("Save the open sound as a WAV file, as the Export panel is set  Ctrl+E").on_disabled_hover_text("Pick a sound first").clicked() {
            room.output.ask_open(cx, &room.deck);
        }
        let r = ui.add_enabled_ui(open, |ui| icon_text_button(ui, Icon::Film, "Add to film")).inner;
        if r.on_hover_text("Put the selected part, or all of it, on the film's timeline with the effects that are on").on_disabled_hover_text("Pick a sound first").clicked() {
            room.output.to_film(cx, &room.deck);
        }
        if icon_button(ui, Icon::Open, "Open a sound file of your own").clicked() {
            room.ask_file(cx);
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        crate::sections::dock_menu(ui, &mut self.dock, home, || Dock::new(layout()).keeping(Edge::Left));
        ui.checkbox(&mut cx.prefs.audio.file_names, "The game's own names in the list");
        ui.checkbox(&mut cx.prefs.audio.autoplay, "Play sounds as they are picked");
    }

    fn shortcuts(&self, k: &Keys) -> Vec<(String, &'static str)> {
        super::keys_and_moves(&[
            (&k.play, "Play or pause"),
            ("Enter", "Play from the start"),
            ("Esc", "Stop"),
            ("Up and Down", "Sound before or after"),
            ("L", "Repeat"),
            ("B", "Hear it without effects"),
            ("F", "Mark as a favourite"),
            ("Home", "To the start"),
            ("Drag", "Select a part of the wave"),
            ("Shift+drag", "Make the part longer or shorter"),
            ("Ctrl+A", "Select all of it"),
            ("Z", "Zoom to the part"),
            ("+ and -", "Zoom"),
            ("Ctrl+F", "Search"),
            ("Ctrl+C", "Copy its name"),
        ])
    }

    fn export(&mut self, cx: &mut Cx) {
        self.room.output.ask_open(cx, &self.room.deck);
    }

    fn hint(&self, _cx: &Cx, _stage: &Stage) -> String {
        if self.room.deck.open.is_none() {
            "Up and down go through the list, Ctrl+F searches".into()
        } else if self.room.deck.part.is_some() {
            "Drag an edge to change the selection, Z zooms to it, Esc clears it, L goes round in it".into()
        } else {
            "Click to play from there, drag to select, wheel to zoom, Shift+wheel to move along".into()
        }
    }

    fn act(&mut self, action: Action, _cx: &mut Cx, _stage: &mut Stage) {
        if let Action::ShowSound { bank, name } = action {
            self.room.wanted = Some((bank, name));
        }
    }

    fn history(&self) -> Option<[Option<String>; 2]> {
        self.room.deck.open.as_ref().map(deck::Open::history)
    }

    fn step_history(&mut self, redo: bool, cx: &mut Cx) {
        self.room.deck.step(redo, &cx.audio.player);
    }

    fn leave(&mut self, cx: &mut Cx, _stage: &mut Stage) {
        let deck = &mut self.room.deck;
        deck.away = true;
        deck.hush();
        deck.sync(&cx.audio.player, &cx.prefs.audio.fx, cx.prefs.audio.looping);
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "audio", &mut self.dock);
    }
}

/// `1:02.45`, or `62.450` split into minutes whatever the number of digits.
pub fn time(secs: f64, digits: usize) -> String {
    let unit = 10f64.powi(digits as i32);
    let t = (secs.max(0.0) * unit).round() as u64;
    let unit = unit as u64;
    let (whole, part) = (t / unit, t % unit);
    let (m, s) = (whole / 60, whole % 60);
    let tail = if digits > 0 { format!(".{part:0digits$}") } else { String::new() };
    if m >= 60 { format!("{}:{:02}:{s:02}{tail}", m / 60, m % 60) } else { format!("{m}:{s:02}{tail}") }
}

/// How long something is, at a glance: `0.4 s`, `42 s`, `3:05`.
pub fn length(secs: f64) -> String {
    if secs < 9.95 {
        format!("{secs:.1} s")
    } else if secs < 59.5 {
        format!("{secs:.0} s")
    } else {
        time(secs, 0)
    }
}

pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    match b {
        _ if b < 1e6 => format!("{:.0} kB", (b / 1e3).max(1.0)),
        _ if b < 1e9 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.1} GB", b / 1e9),
    }
}

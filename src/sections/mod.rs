//! One module per section. Each draws its own part of the window and shares the stage, the
//! project and the library through [`Cx`].

pub mod animate;
pub mod audio;
pub mod film;
pub mod home;
pub mod live;
pub mod music;
pub mod print;
pub mod studio;
pub mod textures;

use crate::core::prefs::Keys;
use crate::core::{Action, Cx, Prefs, Section};
use crate::stage::Stage;
use ui::Form;
use ui::dock::{Dock, DockLayout, Edge, Panel, panels_menu};

pub trait Pane {
    /// Draws the section into the whole of `ui`.
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage);

    /// The section's own buttons, at the right of the top bar. Laid out right to left.
    fn bar(&mut self, _ui: &mut egui::Ui, _cx: &mut Cx, _stage: &mut Stage) {}

    /// The section's part of the View menu.
    fn view_menu(&mut self, _ui: &mut egui::Ui, _cx: &mut Cx, _stage: &mut Stage) {}

    /// What the mouse and keys do right now, for the status bar.
    fn hint(&self, _cx: &Cx, _stage: &Stage) -> String {
        String::new()
    }

    /// Takes an action addressed to this section. The app has already switched to it.
    fn act(&mut self, _action: Action, _cx: &mut Cx, _stage: &mut Stage) {}

    /// What undo and redo would do, while the section edits a document of its own. `None`
    /// leaves both to the project.
    fn history(&self) -> Option<[Option<String>; 2]> {
        None
    }

    /// Undo or redo in the section's own document.
    fn step_history(&mut self, _redo: bool, _cx: &mut Cx) {}

    /// Another section is about to be shown.
    fn leave(&mut self, _cx: &mut Cx, _stage: &mut Stage) {}

    /// Keys and mouse moves of the section, for the Shortcuts window: what to press, what it does.
    fn shortcuts(&self, _keys: &Keys) -> Vec<(String, &'static str)> {
        Vec::new()
    }

    /// Exports what the section makes, or asks how (Ctrl+E).
    fn export(&mut self, _cx: &mut Cx) {}

    /// Writes panel arrangements into the preferences, if they changed.
    fn store(&mut self, _prefs: &mut Prefs) {}
}

pub struct Sections {
    pub animate: animate::Animate,
    pub audio: audio::Sounds,
    pub home: home::Home,
    pub live: live::Live,
    pub music: music::Music,
    pub studio: studio::Studio,
    pub film: film::Film,
    pub print: print::Print,
    pub textures: textures::Textures,
}

impl Sections {
    pub fn new(prefs: &Prefs) -> Self {
        Self { animate: animate::Animate::new(prefs), audio: audio::Sounds::new(prefs), home: home::Home::default(), live: live::Live::new(prefs), music: music::Music::new(prefs), studio: studio::Studio::new(prefs), film: film::Film::new(prefs), print: print::Print::new(prefs), textures: textures::Textures::new(prefs) }
    }

    pub fn get(&mut self, section: Section) -> &mut dyn Pane {
        match section {
            Section::Avatar | Section::World => {
                self.studio.now = section;
                &mut self.studio
            }
            Section::Live => &mut self.live,
            Section::Animate => &mut self.animate,
            Section::Film => &mut self.film,
            Section::Textures => &mut self.textures,
            Section::Audio => &mut self.audio,
            Section::Music => &mut self.music,
            Section::Print => &mut self.print,
            Section::Home => &mut self.home,
        }
    }

    /// Whether something runs that a screen going dark would spoil.
    pub fn need_the_screen(&self) -> bool {
        self.film.is_playing() || self.film.is_exporting() || self.studio.is_recording()
    }

    pub fn store(&mut self, prefs: &mut Prefs) {
        for s in Section::ALL {
            self.get(s).store(prefs);
        }
    }
}

/// A section's panels as the user left them, or `layout` the first time and after panels the
/// saved arrangement does not know were added.
pub fn load_dock<T: Panel>(prefs: &Prefs, key: &str, layout: DockLayout<T>) -> Dock<T> {
    let saved = prefs.docks.get(key).and_then(|v| serde_json::from_value::<DockLayout<T>>(v.clone()).ok());
    Dock::new(saved.unwrap_or(layout))
}

pub fn store_dock<T: Panel>(prefs: &mut Prefs, key: &str, dock: &mut Dock<T>) {
    if dock.take_changed()
        && let Ok(v) = serde_json::to_value(&dock.layout)
    {
        prefs.docks.insert(key.to_owned(), v);
    }
}

/// The two entries every view menu starts with: which panels are open, and putting them all
/// back as `fresh` makes them.
pub fn dock_menu<T: Panel>(ui: &mut egui::Ui, dock: &mut Dock<T>, home: impl Fn(T) -> Edge, fresh: impl FnOnce() -> Dock<T>) {
    if Form::now(ui.ctx()) == Form::Tall {
        // The tools below the view are all of them.
        return;
    }
    ui.menu_button("Panels", |ui| panels_menu(ui, dock, home));
    put_back(ui, dock, fresh);
}

/// "Put panels back", for a view menu whose list of panels is its own.
pub fn put_back<T: Panel>(ui: &mut egui::Ui, dock: &mut Dock<T>, fresh: impl FnOnce() -> Dock<T>) {
    if Form::now(ui.ctx()) == Form::Tall {
        return;
    }
    if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
        *dock = fresh();
        dock.mark_changed();
    }
}

fn keys_and_moves(rows: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
    rows.iter().map(|(k, what)| ((*k).to_owned(), *what)).collect()
}

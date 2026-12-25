//! What a section works with, and how sections hand things to each other.

use super::jobs::Jobs;
use super::{Audio, Library, Prefs, Session, SoundPick};
use serde::{Deserialize, Serialize};
use film::ClipRef;
use ui::Icon;
use ui::widgets::StatusMessage;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Section {
    #[default]
    Home,
    Avatar,
    /// Furnishing was a section of its own up to 0.6.
    #[serde(alias = "Spaces")]
    World,
    Live,
    Animate,
    Film,
    Textures,
    Audio,
    Music,
    Print,
}

impl Section {
    pub const ALL: [Section; 10] =
        [Self::Home, Self::Avatar, Self::World, Self::Live, Self::Animate, Self::Film, Self::Textures, Self::Audio, Self::Music, Self::Print];

    /// What the app begins with. A phone has no room to spend on a page of ways in.
    pub const FIRST: Section = if phone::HERE { Self::Avatar } else { Self::Home };

    /// Live follows a game that runs beside the app, through a layer for the PC version. A phone
    /// has neither.
    pub fn is_here(self) -> bool {
        !phone::HERE || !matches!(self, Self::Live | Self::Home)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Avatar => "Avatar",
            Self::World => "World",
            Self::Live => "Live",
            Self::Animate => "Animate",
            Self::Film => "Film",
            Self::Textures => "Textures",
            Self::Audio => "Audio",
            Self::Music => "Music",
            Self::Print => "Print",
        }
    }

    /// One line: what the section is for.
    pub fn purpose(self) -> &'static str {
        match self {
            Self::Home => "Your projects and a starting point for each section",
            Self::Avatar => "Dress, dye and pose kids, pick emotes, take pictures, export models",
            Self::World => "Explore Sky's levels, place kids, furniture and scenery, save camera spots",
            Self::Live => "See the world your game has loaded right now and fly through it",
            Self::Animate => "Make your own animations pose by pose, for kids and films, import and export them",
            Self::Film => "Cut shots, move the camera, lay music and titles, export a video",
            Self::Textures => "View, edit and export textures, cut up and pack icon atlases",
            Self::Audio => "Listen to the game's sounds and music, change them, save them",
            Self::Music => "Play the game's instruments, record and edit sheets, practise them",
            Self::Print => "Put a kid on a stand and make a solid model for a 3D printer",
        }
    }

    /// What a file dragged over the window is taken for, besides a project.
    pub fn drop_text(self) -> &'static str {
        match self {
            Self::Home | Self::Live | Self::Print => "Drop a project to open it",
            Self::Avatar | Self::World => "Drop a project or a model to open it",
            Self::Animate => "Drop a project or an animation",
            Self::Film => "Drop a project, or a sound for the timeline",
            Self::Textures => "Drop a project, a picture or an atlas",
            Self::Audio => "Drop a project or a sound",
            Self::Music => "Drop a project, a sheet or a MIDI file",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::Home,
            Self::Avatar => Icon::Kid,
            Self::World => Icon::World,
            Self::Live => Icon::Live,
            Self::Animate => Icon::Animate,
            Self::Film => Icon::Film,
            Self::Textures => Icon::Image,
            Self::Audio => Icon::Sound,
            Self::Music => Icon::Music,
            Self::Print => Icon::Print,
        }
    }

    /// Shows the shared 3D stage.
    pub fn uses_stage(self) -> bool {
        matches!(self, Self::Avatar | Self::World | Self::Animate | Self::Film)
    }

    /// On a phone held upright its view is the whole screen, with controls on it.
    pub fn fills_the_screen(self) -> bool {
        matches!(self, Self::Avatar | Self::World)
    }

    /// Shows a world that is worth the whole window.
    pub fn has_view(self) -> bool {
        self.uses_stage() || self == Self::Live
    }
}

/// Films that come with the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Example {
    Travellers,
    Carried,
    Wordless,
}

impl Example {
    pub const ALL: [Self; 3] = [Self::Travellers, Self::Carried, Self::Wordless];

    pub fn title(self) -> &'static str {
        match self {
            Self::Travellers => "Two travellers",
            Self::Carried => "The One Who Carried Me",
            Self::Wordless => "Without a word",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Travellers => "18 seconds, four shots: a first look at shots, paths, emotes and titles",
            Self::Carried => "Two and a half minutes, 27 shots in seven levels: a whole story with music and sound",
            Self::Wordless => "Five minutes, 43 shots in seven levels: two kids meet, lose each other and find each other again",
        }
    }
}

/// Something one part of the app asks another to do. Queued while drawing, done between frames.
#[derive(Clone, Debug)]
pub enum Action {
    Go(Section),
    NewProject,
    OpenDialog,
    Open(PathBuf),
    Save { as_new: bool },
    Undo,
    Redo,
    Preferences,
    Shortcuts,
    /// The list of tutorials.
    Tutorials,
    /// Start the tutorial with this id.
    Guide(&'static str),
    /// Open a film to play and take apart.
    ExampleFilm(Example),
    About,
    Palette,
    ChooseGameFolder,
    HideUi,
    /// Export what the open section makes.
    Export,
    Quit,

    /// Load a level into the open scene.
    UseLevel(String),
    /// Wear an item (by name) on the selected kid.
    Wear(String),
    /// Play clips on the selected kid.
    Emote { label: String, clips: Vec<ClipRef>, effects: bool },
    /// Select a piece of the level on the stage and look at it.
    ShowPiece(usize),
    /// Put a world mesh (by name) in front of the camera.
    PlaceProp(String),
    /// Put an item (by the game's name) where the camera looks.
    PlaceItem(String),
    OpenScene(u64),
    NewScene,
    SelectKid(u64),
    /// Open a game texture (by name) in Textures.
    ShowTexture(String),
    /// Open a sound in Audio.
    ShowSound { bank: String, name: String },
    /// Play the instrument that a sound belongs to, on the pad in Music.
    PlayOnPad { bank: String, name: String },
    /// Take up an instrument in Music, by its id.
    Instrument(String),
    /// Open a sheet of the user's, or one kept in the project, in Music.
    OpenSheet(PathBuf),
    OpenProjectSheet(u64),
    /// Put a sound on the film's timeline at the playhead.
    SoundToFilm(SoundPick),
    /// Open an animation of the user's in Animate.
    OpenAnimation(u64),
    /// Let the selected kid play clips at the film's playhead, in a first shot if there is none.
    ActInFilm { label: String, clips: Vec<ClipRef>, looping: bool },
    /// A new shot from what the stage shows now.
    ShotFromView,
    /// Put a kid on the print stand.
    PrintKid(u64),
    /// Show a written file in the file manager.
    Reveal(PathBuf),
}

/// Handed to every section while it draws.
pub struct Cx<'a> {
    pub ctx: &'a egui::Context,
    pub gpu: &'a egui_wgpu::RenderState,
    pub lib: &'a mut Library,
    pub session: &'a mut Session,
    pub prefs: &'a mut Prefs,
    pub jobs: &'a mut Jobs,
    pub notes: &'a mut Notes,
    pub actions: &'a mut Vec<Action>,
    /// The sound output and decoded sounds, shared by Audio and Film.
    pub audio: &'a Audio,
    /// Seconds since the last frame, at most 0.1.
    pub dt: f32,
    /// Seconds since the app started.
    pub now: f64,
}

impl Cx<'_> {
    pub fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn go(&mut self, section: Section) {
        self.actions.push(Action::Go(section));
    }
}

/// The message at the top right of the work area.
#[derive(Default)]
pub struct Notes {
    pub message: Option<StatusMessage>,
    /// The file the message is about; the toast offers to show it.
    pub file: Option<PathBuf>,
}

impl Notes {
    pub fn info(&mut self, text: impl Into<String>) {
        (self.message, self.file) = (Some(StatusMessage::info(text)), None);
    }

    pub fn saved(&mut self, text: impl Into<String>, file: PathBuf) {
        phone::feel(phone::Touch::Done);
        (self.message, self.file) = (Some(StatusMessage::success(text)), Some(file));
    }

    pub fn error(&mut self, text: impl Into<String>) {
        let text = text.into();
        eprintln!("{text}");
        phone::feel(phone::Touch::Failed);
        (self.message, self.file) = (Some(StatusMessage::error(text)), None);
    }
}

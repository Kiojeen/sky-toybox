//! Preferences: what the app remembers about the user, not about a project.

use super::level_music::LevelMusicPrefs;
use super::{DIRS, Section};
use crate::sections::audio::prefs::AudioPrefs;
use crate::sections::film::FilmOutput;
use crate::sections::live::prefs::LivePrefs;
use crate::sections::music::prefs::MusicPrefs;
use crate::sections::print::Printing;
use crate::sections::studio::capture::CaptureSettings;
use crate::sections::textures::prefs::TexturePrefs;
use crate::stage::detail::Detail;
use exchange::BlendStyles;
use serde::{Deserialize, Serialize};
use ui::UiThemeId;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const RECENT: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// The game's folder; `None` looks in Steam's libraries.
    #[serde(alias = "sky_path")]
    pub game_path: Option<PathBuf>,
    pub theme: UiThemeId,
    /// An accent colour instead of the theme's own.
    pub accent: Option<[u8; 3]>,
    pub font_size: f32,
    pub ui_scale: f32,
    /// A phone's motor answers touches.
    pub haptics: bool,
    /// How many pixels the 3D picture is drawn with while it moves.
    pub detail: Detail,
    pub recent: Vec<PathBuf>,
    /// The section that was open.
    pub section: Section,
    /// Things on the stage move and turn in the steps of the game's building grid.
    pub grid: bool,
    /// Panel arrangements by section, as the docks store them.
    pub docks: HashMap<String, serde_json::Value>,
    pub keys: Keys,
    /// Walking as the kid: the cape's light never runs out.
    pub endless_flaps: bool,
    /// Footsteps, flaps and wind while walking and flying as the kid: the speaker on the walk's
    /// bar, over the switches of [`MoveSounds`].
    pub movement_sounds: bool,
    pub move_sounds: MoveSounds,
    /// The card of the walk's keys is shown on the stage.
    pub walk_keys: bool,
    /// How fast the free camera flies, times its usual speed (which grows with the zoom).
    pub camera_speed: f32,
    /// Where pictures, films and models go unless the user picks a place.
    pub export_dir: Option<PathBuf>,
    /// The project that was open when a phone's app was left.
    pub open_project: Option<PathBuf>,
    /// The render styles a Blender export puts in the file.
    pub blend_styles: BlendStyles,
    pub volume: f32,
    /// An emote plays its sounds with it.
    pub emote_sounds: bool,
    pub favourite_emotes: BTreeSet<String>,
    /// The emotes last played from the emote menu, newest first, by name.
    pub recent_emotes: Vec<String>,
    pub favourite_sounds: BTreeSet<String>,
    /// Tips the user has dismissed.
    pub seen: BTreeSet<String>,
    pub window: Option<[f32; 2]>,
    pub capture: CaptureSettings,
    pub film: FilmOutput,
    pub live: LivePrefs,
    pub audio: AudioPrefs,
    pub music: MusicPrefs,
    pub textures: TexturePrefs,
    pub print: Printing,

    // The music of the level on the stage.
    pub level_music: LevelMusicPrefs,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            game_path: None,
            theme: UiThemeId::default(),
            accent: None,
            font_size: 13.0,
            // Fingers need larger things than a mouse.
            ui_scale: if phone::HERE { 1.2 } else { 1.0 },
            haptics: true,
            detail: Detail::Auto,
            recent: Vec::new(),
            section: Section::FIRST,
            grid: false,
            docks: HashMap::new(),
            keys: Keys::default(),
            endless_flaps: false,
            movement_sounds: true,
            move_sounds: MoveSounds::default(),
            walk_keys: true,
            camera_speed: 1.0,
            export_dir: None,
            open_project: None,
            blend_styles: BlendStyles::All,
            volume: 0.8,
            emote_sounds: true,
            favourite_emotes: BTreeSet::new(),
            recent_emotes: Vec::new(),
            favourite_sounds: BTreeSet::new(),
            seen: BTreeSet::new(),
            window: None,
            capture: CaptureSettings::default(),
            film: FilmOutput::default(),
            live: LivePrefs::default(),
            audio: AudioPrefs::default(),
            music: MusicPrefs::default(),
            textures: TexturePrefs::default(),
            print: Printing::default(),

            level_music: LevelMusicPrefs::default(),
        }
    }
}

/// Which sounds of walking and flying are heard, and how loud.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MoveSounds {
    /// Footsteps, landings and jumps; also the steps of walkers in an exported film.
    pub footsteps: bool,
    /// Flaps, the take-off, wind, boosts and dives.
    pub flight: bool,
    /// The slide's loop, its start and its sharp turns.
    pub slides: bool,
    /// 0 to 1.
    pub volume: f32,
}

impl Default for MoveSounds {
    fn default() -> Self {
        Self { footsteps: true, flight: true, slides: true, volume: 1.0 }
    }
}

/// The part of an older app's preferences that still means something here.
#[derive(Default, Deserialize)]
#[serde(default)]
struct OldPrefs {
    #[serde(rename = "sky_path")]
    game_path: Option<PathBuf>,
    theme: Option<serde_json::Value>,
    recent_scenes: Vec<PathBuf>,
}

impl Prefs {
    /// The saved preferences; on the first start, the game folder, theme and recent scenes of
    /// the apps this one grew out of.
    pub fn load() -> Self {
        if DIRS.config_file().exists() {
            return DIRS.load_prefs(&[]);
        }
        let mut p = Self::default();
        let Some(base) = data::paths::config_base() else { return p };
        for dir in ["sky-kid-studio", "sky-map-loader", "audio-loader", "sky-texture-loader"] {
            let text = ["config.json", "prefs.json"].iter().find_map(|f| std::fs::read_to_string(base.join(dir).join(f)).ok());
            let Some(old) = text.and_then(|t| serde_json::from_str::<OldPrefs>(&t).ok()) else { continue };
            p.game_path = p.game_path.or(old.game_path);
            if let Some(t) = old.theme.and_then(|t| serde_json::from_value(t).ok()) {
                p.theme = t;
            }
            p.recent.extend(old.recent_scenes.into_iter().filter(|f| f.exists()));
        }
        p.recent.truncate(RECENT);
        p
    }

    pub fn save(&self) {
        if let Err(e) = DIRS.save_prefs(self) {
            eprintln!("could not save preferences: {e:#}");
        }
    }

    pub fn push_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(RECENT);
    }

    /// Where exports start; created when something is written.
    pub fn exports(&self) -> PathBuf {
        self.export_dir.clone().unwrap_or_else(|| DIRS.pictures_dir())
    }
}

macro_rules! keys {
    ($($id:ident, $label:literal, $default:literal;)*) => {
        /// Single-key shortcuts the user can change. Key names as egui spells them.
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Keys { $(pub $id: String,)* }

        impl Default for Keys {
            fn default() -> Self {
                Self { $($id: $default.into(),)* }
            }
        }

        impl Keys {
            /// (id, what it does, key).
            pub fn rows(&self) -> Vec<(&'static str, &'static str, &str)> {
                vec![$((stringify!($id), $label, self.$id.as_str()),)*]
            }

            pub fn set(&mut self, id: &str, key: String) {
                match id { $(stringify!($id) => self.$id = key,)* _ => {} }
            }
        }
    };
}

keys! {
    play, "Play or pause", "Space";
    select, "Select", "Q";
    move_tool, "Move", "G";
    turn, "Turn", "R";
    size, "Size", "S";
    frame, "Frame the selection", "F";
    walk, "Walk as the kid", "P";
    fly, "Fly the camera", "V";
    capture, "Capture", "F12";
    hide_ui, "Hide the interface", "H";
    key_frame, "Add a camera key", "K";
    cut, "Cut the shot or clip here", "C";
}

/// Keys with a fixed meaning.
pub const FIXED: &[(egui::Key, &str)] =
    &[(egui::Key::Escape, "closes and cancels"), (egui::Key::Tab, "moves the focus"), (egui::Key::F1, "lists the shortcuts"), (egui::Key::Delete, "deletes")];

impl Keys {
    /// `key` pressed this frame without modifiers, and no text field has the keyboard.
    pub fn hit(ctx: &egui::Context, key: &str) -> bool {
        let Some(key) = egui::Key::from_name(key) else { return false };
        !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.modifiers.is_none() && i.key_pressed(key))
    }

    /// What else uses `key`, if it were given to action `id`.
    pub fn conflict(&self, id: &str, key: &str) -> Option<String> {
        if let Some((_, label, _)) = self.rows().into_iter().find(|(i, _, k)| *i != id && k.eq_ignore_ascii_case(key)) {
            return Some(format!("Also {}", label.to_lowercase()));
        }
        let k = egui::Key::from_name(key)?;
        FIXED.iter().find(|(f, _)| *f == k).map(|(_, what)| format!("Always {what}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_parse_and_do_not_clash() {
        let k = Keys::default();
        for (id, label, key) in k.rows() {
            assert!(egui::Key::from_name(key).is_some(), "{label}: {key}");
            assert_eq!(k.conflict(id, key), None, "{label}");
        }
        assert!(k.conflict("play", "G").is_some());
        assert!(k.conflict("play", "Escape").is_some());
    }

    #[test]
    fn unknown_fields_and_missing_ones_load() {
        let p: Prefs = serde_json::from_str(r#"{"ui_scale":1.5,"gone":3}"#).unwrap();
        assert_eq!((p.ui_scale, p.font_size), (1.5, 13.0));
    }
}

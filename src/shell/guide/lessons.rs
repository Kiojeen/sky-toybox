//! What the tutorials say and point at, as plain data.

use super::find::At;
use crate::app::App;
use crate::core::Section;
use serde::Serialize;
use std::hash::{DefaultHasher, Hash, Hasher};

/// A walk through one job, done with the real controls on the user's own project.
pub struct Guide {
    /// Kept in the preferences once it is finished, so it never changes.
    pub id: &'static str,
    pub title: &'static str,
    /// One line for the list of tutorials.
    pub about: &'static str,
    pub section: Section,
    pub steps: &'static [Step],
}

pub struct Step {
    pub title: &'static str,
    /// `{play}` and the other names in [`crate::core::prefs::Keys`] stand for the user's keys.
    pub text: &'static str,
    /// Places to point at: the first one on screen.
    pub at: &'static [At],
    pub done: Done,
}

/// What finishes a step. Whatever is asked for can be skipped.
pub enum Done {
    /// Reading it.
    Read,
    /// Something is so.
    When(fn(&App) -> bool),
    /// There is more of something than when the step began.
    More(fn(&App) -> usize),
    /// Something is no longer as it was when the step began.
    Changed(fn(&App) -> u64),
}

/// A number that differs when `v` does.
fn mark(v: &impl Serialize) -> u64 {
    let mut h = DefaultHasher::new();
    serde_json::to_string(v).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn shots(app: &App) -> usize {
    app.session.project.film.shots.len()
}

fn acts(app: &App) -> usize {
    app.session.project.film.shots.iter().flat_map(|s| &s.roles).map(|r| r.acts.len()).sum()
}

fn animations(app: &App) -> usize {
    app.session.project.animations.len()
}

fn poses(app: &App) -> u64 {
    mark(&app.session.project.animations.iter().map(|m| &m.keys).collect::<Vec<_>>())
}

fn sounds(app: &App) -> usize {
    app.session.project.film.sounds.iter().map(|t| t.clips.len()).sum()
}

/// The scene each shot is filmed in.
fn filmed_in(app: &App) -> u64 {
    mark(&app.session.project.film.shots.iter().map(|s| s.scene).collect::<Vec<_>>())
}

fn cameras(app: &App) -> u64 {
    mark(&app.session.project.film.shots.iter().map(|s| &s.camera).collect::<Vec<_>>())
}

pub const GUIDES: &[Guide] = &[
    Guide {
        id: "around",
        title: "Find your way around",
        about: "The sections, the search, and panels you can move. Start here.",
        section: Section::Avatar,
        steps: &[
            Step {
                title: "Each section does one job",
                text: "Dress kids in Avatar, explore levels in World, furnish your nest in Spaces, watch your game in Live, make movements in Animate and films in Film, look into Textures and Audio, play instruments in Music, and print figures in Print. They share one project: the kid you dress here is the one you film.",
                at: &[At::Rail(Section::Avatar)],
                done: Done::Read,
            },
            Step {
                title: "Look around",
                text: "Drag the picture to turn it, drag with the right button to slide it, and use the wheel to go closer. The line at the bottom of the window always says what the mouse does.",
                at: &[],
                done: Done::Read,
            },
            Step {
                title: "Panels sit at the sides",
                text: "Click a tab to open its panel. Drag a tab to put the panel anywhere, even floating. View > Put panels back undoes all of it.",
                at: &[At::Tab("Emotes")],
                done: Done::Read,
            },
            Step {
                title: "Search finds everything",
                text: "Outfits, emotes, levels, props, textures, sounds and commands, from any section. Ctrl+K opens it.",
                at: &[At::Named("Search")],
                done: Done::Read,
            },
            Step {
                title: "Nothing is lost",
                text: "Ctrl+Z undoes any change, in every section. Ctrl+S saves the whole project in one file. If the app ever closes badly, Home offers your work again.",
                at: &[At::Starts("Undo"), At::Named("Nothing to undo")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "animate",
        title: "Make your own animation",
        about: "A few poses over time, on their own or on top of an emote, for your kids and your films.",
        section: Section::Animate,
        steps: &[
            Step {
                title: "Start one",
                text: "An animation is a few poses over time. The kid moves from one to the next by itself.",
                at: &[At::Named("New animation"), At::Tab("Animations")],
                done: Done::More(animations),
            },
            Step {
                title: "Choose what it starts from",
                text: "Open Start from. The kid can stand still, or do one of the game's emotes while you change only a part of it, for example where it looks.",
                at: &[At::Tab("Start from")],
                done: Done::Read,
            },
            Step {
                title: "Go to a moment",
                text: "Press anywhere on the timeline to move the playhead, the upright line. The kid shows that moment.",
                at: &[At::Panel("Timeline")],
                done: Done::Read,
            },
            Step {
                title: "Pose the kid",
                text: "Click a joint on the kid and drag one of its rings, or use the sliders in Pose. That puts a pose at the playhead. Do it at two or three moments.",
                at: &[At::Panel("Pose"), At::Tab("Pose")],
                done: Done::Changed(poses),
            },
            Step {
                title: "Watch and adjust",
                text: "{play} plays it. Drag the diamonds on the timeline to change when a pose comes, and drag the end of the timeline to change the length.",
                at: &[At::Panel("Timeline")],
                done: Done::Read,
            },
            Step {
                title: "Use it",
                text: "Give it to the kid, or put it in the film. It is also with the emotes everywhere, under Your own. Export animation writes a file to share, or one for Blender.",
                at: &[At::Named("Put it in the film"), At::Tab("Animations")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "film",
        title: "Make your first film",
        about: "Two shots, a moving camera, an emote, a title, and a video file at the end.",
        section: Section::Film,
        steps: &[
            Step {
                title: "Start a film",
                text: "A film is only there once you start it. Press New film, and Close film in the bar above puts it away again.",
                at: &[At::Named("New film")],
                done: Done::When(|app| app.session.project.has_film()),
            },
            Step {
                title: "A film is a row of shots",
                text: "A shot is a few seconds of one scene, seen by a camera that you place. Put several after each other and you have a film. The timeline at the bottom shows them from left to right.",
                at: &[At::Panel("Timeline")],
                done: Done::Read,
            },
            Step {
                title: "Frame the picture",
                text: "Drag the picture to turn around the kid, and use the wheel to go closer. What you see is what the camera will film. Press Next when you like it.",
                at: &[],
                done: Done::Read,
            },
            Step {
                title: "Add the shot",
                text: "This keeps the view as a shot of four seconds. You can make it longer or shorter later by dragging its end on the timeline.",
                at: &[At::Named("Add this view as a shot"), At::Named("Shot")],
                done: Done::More(shots),
            },
            Step {
                title: "Let the camera move",
                text: "Pick one of the moves, for example Push in. The camera travels from the view you framed while the shot plays.",
                at: &[At::Named("Push in"), At::Tab("Cameras")],
                done: Done::Changed(cameras),
            },
            Step {
                title: "Give the kid something to do",
                text: "Open Emotes and click one. It starts where the playhead is, the upright line on the timeline.",
                at: &[At::Panel("Emotes"), At::Tab("Emotes")],
                done: Done::More(acts),
            },
            Step {
                title: "Play it",
                text: "Press {play} or this button. Drag along the numbers above the shots to look at any moment.",
                at: &[At::Starts("Play  ")],
                done: Done::When(|app| app.sections.film.is_playing()),
            },
            Step {
                title: "Add a second shot",
                text: "The new shot starts from the view you see. Then drag the picture to film from another side, or pick one of the angles in Cameras.",
                at: &[At::Named("Shot")],
                done: Done::More(shots),
            },
            Step {
                title: "Write a title",
                text: "It appears at the playhead. Type the words in Details on the right; a title can also be a caption at the bottom of the picture.",
                at: &[At::Named("Title")],
                done: Done::More(|app| app.session.project.film.titles.len()),
            },
            Step {
                title: "Add sound",
                text: "Use a file of your own, or go to Audio, find any sound or music of the game there, and press Add to film.",
                at: &[At::Named("Add sound")],
                done: Done::More(sounds),
            },
            Step {
                title: "Make the video",
                text: "Choose the size and the format, then where to save it. Every picture is drawn in full, so the file is smooth even if playing here was not.",
                at: &[At::Named("Choose where to save"), At::Named("Export film")],
                done: Done::When(|app| app.sections.film.is_exporting()),
            },
            Step {
                title: "That is a film",
                text: "Click anything on the timeline to change it in Details. Look sets the light, colour and drawing style of each shot, so one film can go from a painting to a comic.",
                at: &[At::Tab("Look")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "film-places",
        title: "Film in more than one place",
        about: "Shots in different levels, each keeping its own map.",
        section: Section::Film,
        steps: &[
            Step {
                title: "Start from a shot",
                text: "Start a film and keep a view as a shot, if there is none yet. A shot is filmed in a scene, and the scene holds the map, so the shots of one scene share it.",
                at: &[At::Named("New film"), At::Named("Add this view as a shot"), At::Named("Shot")],
                done: Done::When(|app| !app.session.project.film.is_empty()),
            },
            Step {
                title: "A shot in another map",
                text: "This button adds a shot after the playhead in another level, with copies of your kids dressed the same. Search for a level and click it. The shots before keep their own map.",
                at: &[At::Named("A new shot in another place, with the same kids")],
                done: Done::More(shots),
            },
            Step {
                title: "Let the level come",
                text: "The level loads in the picture and puts the kids at its start, and the camera goes with them. Drag the picture to frame the shot, or pick a move in Cameras.",
                at: &[],
                done: Done::Read,
            },
            Step {
                title: "Move one shot elsewhere",
                text: "Click a shot on the timeline and choose its Place in Details. Only that shot moves: its walks stay behind and the camera starts again in front of the kids. Filmed in picks one of your scenes.",
                at: &[At::Named("Place"), At::Tab("Details")],
                done: Done::Changed(filmed_in),
            },
            Step {
                title: "Or choose the map in World",
                text: "A level picked in World while its scene is in the film opens as a scene of its own, so the shots you have keep their map. Back in Film, press Add a shot there, above the picture.",
                at: &[At::Rail(Section::World)],
                done: Done::Read,
            },
            Step {
                title: "Watch it go from place to place",
                text: "Press {play}. Starts with, in the Details of a shot, sets how one place gives way to the next: a cut, a crossfade or a fade through black.",
                at: &[At::Starts("Play  ")],
                done: Done::When(|app| app.sections.film.is_playing()),
            },
        ],
    },
    Guide {
        id: "kid",
        title: "Dress and pose a kid",
        about: "Clothes, dyes, emotes, drawing styles, and a picture to keep.",
        section: Section::Avatar,
        steps: &[
            Step {
                title: "Pick something to wear",
                text: "The closet holds every piece in the game, sorted by where it is worn. Click a picture to put it on.",
                at: &[At::Panel("Closet"), At::Tab("Closet")],
                done: Done::Changed(|app| mark(&app.session.project.kid().map(|k| &k.outfit.items))),
            },
            Step {
                title: "Dye it",
                text: "Outfit lists what the kid wears. Open Dyes on a piece and choose a colour. Height and form are further down.",
                at: &[At::Named("Dyes"), At::Tab("Outfit")],
                done: Done::Changed(|app| mark(&app.session.project.kid().map(|k| (&k.outfit.primary, &k.outfit.secondary)))),
            },
            Step {
                title: "Choose an emote",
                text: "Click one to play it. Hold the moment you like with {play}, or bend single joints under Pose.",
                at: &[At::Panel("Emotes"), At::Tab("Emotes")],
                done: Done::Changed(|app| mark(&app.session.project.kid().map(|k| &k.play.clips))),
            },
            Step {
                title: "Change how it is drawn",
                text: "Style redraws the whole scene, from the game's own look to ink, paint and pixels.",
                at: &[At::Panel("Style"), At::Tab("Style")],
                done: Done::Changed(|app| mark(&app.session.project.scene().style)),
            },
            Step {
                title: "Take a picture",
                text: "Capture saves pictures up to 8K, with or without the background, and records a turn around the kid as a video. {capture} takes one at any time.",
                at: &[At::Named("Take a picture"), At::Tab("Capture")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "level",
        title: "Explore a level",
        about: "Open a place from the game, walk through it, change its light and furnish it.",
        section: Section::World,
        steps: &[
            Step {
                title: "Open a level",
                text: "They are sorted by realm. Open a realm and click a place; it takes a moment to load the first time.",
                at: &[At::Panel("Levels"), At::Tab("Levels")],
                done: Done::When(|app| app.session.project.scene().level.is_some()),
            },
            Step {
                title: "Walk through it",
                text: "{walk} lets you be the kid: W A S D to run, Shift to walk, Space to jump and again to fly, hold it to climb, C to dive, and drag to look around. The keys are on the stage. Press {walk} again to stop. {fly} flies the camera alone.",
                at: &[At::Starts("Walk and fly as the kid")],
                done: Done::When(|app| app.stage.walk.is_some()),
            },
            Step {
                title: "Change the light",
                text: "Light moves the sun, changes the sky, the haze and the clouds, and can show what the level holds for events and seasons.",
                at: &[At::Panel("Light"), At::Tab("Light")],
                done: Done::Changed(|app| mark(&app.session.project.scene().level_look)),
            },
            Step {
                title: "Put something there",
                text: "Props has the scenery of the whole game. Click a piece or drag it into the picture, then move it with the arrows on it.",
                at: &[At::Panel("Props"), At::Tab("Props")],
                done: Done::More(|app| app.session.project.scene().props.len()),
            },
            Step {
                title: "Keep the view",
                text: "Save a view to come back to it. Make a shot sends it to Film at once.",
                at: &[At::Named("Save this view"), At::Tab("Camera")],
                done: Done::More(|app| app.session.project.scene().bookmarks.len()),
            },
        ],
    },
    Guide {
        id: "level-pieces",
        title: "Find, move and hide things in a level",
        about: "Pick out one tree, rock or candle, go to it, move it or hide it.",
        section: Section::World,
        steps: &[
            Step {
                title: "Open a level",
                text: "Click a place in Levels; it takes a moment to load the first time.",
                at: &[At::Panel("Levels"), At::Tab("Levels")],
                done: Done::When(|app| app.session.project.scene().level.is_some()),
            },
            Step {
                title: "Find a piece",
                text: "Scene lists the level's pieces. Open the level's name: things of one kind are one row with their number, which opens. Click a piece, or click it in the picture. Ctrl+K finds one by its name.",
                at: &[At::Panel("Scene"), At::Tab("Scene")],
                done: Done::When(|app| matches!(app.stage.selection, crate::stage::Selection::Piece(_))),
            },
            Step {
                title: "Go to it",
                text: "Look at brings it into view, and Take the kid there stands the kid beside it. A right-click on it in the picture offers these too, with copying and hiding.",
                at: &[At::Named("Take the kid there"), At::Tab("Selected")],
                done: Done::Read,
            },
            Step {
                title: "Move it",
                text: "Press {move_tool} or the arrows in the bar over the picture, then drag an arrow or the dot. {turn} turns it and {size} sizes it. The level in the game is not changed.",
                at: &[At::Starts("Move ("), At::Tab("Selected")],
                done: Done::Changed(|app| mark(&app.session.project.scene().level.as_ref().map(|l| &l.moved))),
            },
            Step {
                title: "Hide it, or put it back",
                text: "The eye beside a row hides a piece, and the eye of a group hides every piece in it. Put back returns a moved piece to its place.",
                at: &[At::Named("Hide"), At::Tab("Selected")],
                done: Done::Changed(|app| mark(&app.session.project.scene().level.as_ref().map(|l| &l.hidden))),
            },
        ],
    },
    Guide {
        id: "cut-scenes",
        title: "Play a level's cut scene",
        about: "Watch the game's own cut scenes in a level, then make one into a film.",
        section: Section::World,
        steps: &[
            Step {
                title: "Open a level",
                text: "Click a place in Levels; it takes a moment to load the first time.",
                at: &[At::Panel("Levels"), At::Tab("Levels")],
                done: Done::When(|app| app.session.project.scene().level.is_some()),
            },
            Step {
                title: "Find a cut scene",
                text: "Cut scenes lists the level's timelines: cut scenes, spirits coming in, gates lighting up. Each says how long it is and what it holds. Those with something to see come first. Click one.",
                at: &[At::Panel("Cut scenes"), At::Tab("Cut scenes")],
                done: Done::When(|app| app.sections.studio.cut_scenes().is_chosen()),
            },
            Step {
                title: "Watch it",
                text: "Play runs it on the stage. The camera goes through the game's cameras, things come and go, and your kid and kids dressed as the spirits play their parts. Drag the bar to go through it.",
                at: &[At::Named("Play"), At::Tab("Cut scenes")],
                done: Done::When(|app| app.sections.studio.cut_scenes().is_playing()),
            },
            Step {
                title: "Give the level back",
                text: "Stop puts the camera, the level and the kid back as they were; nothing of it is kept in your project. What is not shown lists what the app leaves out.",
                at: &[At::Named("Stop and give the level and the camera back"), At::Tab("Cut scenes")],
                done: Done::Read,
            },
            Step {
                title: "Make it a film",
                text: "Make a film adds its cameras, your kid's emotes and its sounds to the film as shots, to change like any other.",
                at: &[At::Named("Make a film"), At::Tab("Cut scenes")],
                done: Done::More(shots),
            },
        ],
    },
    Guide {
        id: "textures",
        title: "View, paint over and export textures",
        about: "Find a picture, change it, use your own in its place, and save it.",
        section: Section::Textures,
        steps: &[
            Step {
                title: "Find a texture",
                text: "Type part of a name, or narrow the list down by kind, realm or size. Double-click a picture to open it.",
                at: &[],
                done: Done::When(|app| app.sections.textures.is_viewing()),
            },
            Step {
                title: "Look closely",
                text: "The wheel zooms, and Info reads the colour under the pointer. View shows single channels, the alpha and how a normal map would be lit.",
                at: &[At::Tab("View")],
                done: Done::Read,
            },
            Step {
                title: "Change it",
                text: "Adjust has colour, levels, size and transparency. The game's own file is never touched.",
                at: &[At::Panel("Adjust"), At::Tab("Adjust")],
                done: Done::Read,
            },
            Step {
                title: "Save it",
                text: "Export writes the open picture, the marked ones, or everything the list shows, as PNG and other formats.",
                at: &[At::Panel("Export"), At::Tab("Export")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "atlas",
        title: "Cut up and pack atlases",
        about: "The game's icons with their names, crops and colours, and an atlas of your own.",
        section: Section::Textures,
        steps: &[
            Step {
                title: "Open Atlases",
                text: "An atlas is one picture that holds many small ones, called sprites. A Lua file beside it says what each is called, where it is cut out and which colour it gets.",
                at: &[At::Named("Atlases")],
                done: Done::When(|app| app.sections.textures.is_on_atlases()),
            },
            Step {
                title: "Pick an atlas",
                text: "These are the game's own, already cut. Click one to open it. The search on the left finds every sprite by its name, whichever atlas it is on.",
                at: &[],
                done: Done::When(|app| app.sections.textures.atlas_open().is_some()),
            },
            Step {
                title: "Select a sprite",
                text: "Click one on the sheet or in the list. Shift-drag over the sheet selects several.",
                at: &[],
                done: Done::When(|app| app.sections.textures.atlas_open().is_some_and(|n| n > 0)),
            },
            Step {
                title: "Change how it is cut",
                text: "Drag the frame or its handles, or type the numbers here. The colour multiplies the sprite, as the game does. Your changes stay in a project of your own; Ctrl+S saves it.",
                at: &[At::Panel("Sprite"), At::Tab("Sprite")],
                done: Done::Read,
            },
            Step {
                title: "Take it out",
                text: "Export saves sprites as pictures of their own, and all crops and colours as Lua or JSON.",
                at: &[At::Panel("Export"), At::Tab("Export")],
                done: Done::Read,
            },
            Step {
                title: "Make your own",
                text: "Pack takes loose pictures, fits them on one sheet and writes the Lua that cuts them out again. Each sprite is named after its file.",
                at: &[At::Named("Pack\u{2026}"), At::Starts("Make an atlas from loose pictures"), At::Named("Pack pictures\u{2026}")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "sound",
        title: "Hear and change the game's sounds",
        about: "Listen, cut out a part, add effects, then save it or use it in a film.",
        section: Section::Audio,
        steps: &[
            Step {
                title: "Pick a sound",
                text: "The list is sorted by where the game plays it. Click one to hear it, or search for a word such as rain or piano.",
                at: &[At::Panel("Sounds"), At::Tab("Sounds")],
                done: Done::When(|app| app.sections.audio.is_open()),
            },
            Step {
                title: "Select a part",
                text: "Drag across the waveform to keep only that part for playing, going round and exporting. Esc clears it.",
                at: &[],
                done: Done::Read,
            },
            Step {
                title: "Add effects",
                text: "Switch one on and turn its settings while the sound plays. Original and With effects let you compare.",
                at: &[At::Panel("Effects"), At::Tab("Effects")],
                done: Done::Changed(|app| mark(&app.prefs.audio.fx)),
            },
            Step {
                title: "Use it",
                text: "Add to film puts it on the timeline as you hear it. Export saves one sound, the marked ones or a whole bank as WAV files.",
                at: &[At::Named("Add to film"), At::Tab("Export")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "spaces",
        title: "Furnish your nest",
        about: "Build a shared space within the game's limits, share it, and put it into the game.",
        section: Section::Spaces,
        steps: &[
            Step {
                title: "Choose a place",
                text: "Your nests and every shrine where the game lets you build. Each says how many points it holds. Click one to begin; your design is kept in the project.",
                at: &[At::Starts("Nest"), At::Named("Spaces")],
                done: Done::When(|app| app.session.project.scene().space.is_some()),
            },
            Step {
                title: "Put something in",
                text: "Click an item or drag it into the picture. The number on it is what it takes from the points of the place. Things for walls hang where you drop them. Sets has whole corners to begin with.",
                at: &[At::Panel("Items"), At::Tab("Items")],
                done: Done::More(|app| app.session.project.scene().props.len()),
            },
            Step {
                title: "Move it",
                text: "Drag it, or press an arrow key for one step of the game's grid. Comma and full stop turn it. With several selected, this panel lines them up, spreads them and turns them to each other.",
                at: &[At::Panel("Selected"), At::Tab("Selected")],
                done: Done::Changed(|app| mark(&app.session.project.scene().props.iter().map(|p| (p.offset, p.rot_y_deg)).collect::<Vec<_>>())),
            },
            Step {
                title: "Walk through it",
                text: "{walk} lets you be the kid and see it at the right size. Press {walk} again to stop.",
                at: &[At::Starts("Walk and fly as the kid")],
                done: Done::When(|app| app.stage.walk.is_some()),
            },
            Step {
                title: "Keep to the game's rules",
                text: "Check lists what the game would not take, such as too many points or copies, and what looks odd. Click a line to see the thing it is about.",
                at: &[At::Panel("Check"), At::Tab("Check")],
                done: Done::Read,
            },
            Step {
                title: "Share it",
                text: "Save the design as a file for other players, or open one of theirs by dropping it on the window.",
                at: &[At::Named("Share")],
                done: Done::Read,
            },
            Step {
                title: "Put it into the game",
                text: "Account takes the session you paste and forgets it when the app closes. Post to the game then shows every change before anything is sent. This is unofficial and not tested against the live game yet, so read the note first.",
                at: &[At::Named("Post to the game"), At::Named("Account")],
                done: Done::Read,
            },
            Step {
                title: "Memories and messages",
                text: "Memories plans a shared memory step by step and plays it back, to act out at the shrine. Messages keeps the words for your boats and candles.",
                at: &[At::Named("Memories")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "live",
        title: "Watch your game",
        about: "Follow the running game, fly around in its world, and keep a moment of it.",
        section: Section::Live,
        steps: &[
            Step {
                title: "The app follows Sky",
                text: "Start Sky and go somewhere. The level you enter opens here too. Only the level's name is read, from the game's own log.",
                at: &[At::Panel("Game"), At::Tab("Game")],
                done: Done::Read,
            },
            Step {
                title: "Fly where you like",
                text: "Drag to look around, W A S D to fly, Q and E for down and up. Your kid in the game stays where it is. This panel sets the speed and what is shown.",
                at: &[At::Panel("View"), At::Tab("View")],
                done: Done::Read,
            },
            Step {
                title: "See the people too, if you want",
                text: "The add-on also shows you, the people around you, creatures and the light of the moment. It is unofficial and Sky's terms may not allow it, so read the note first. It can be removed at any time.",
                at: &[At::Panel("Game"), At::Tab("Game")],
                done: Done::Read,
            },
            Step {
                title: "Keep a moment",
                text: "Keep this moment turns what you see into a scene of your project, to take pictures of in World or to film. The button works once a level is open.",
                at: &[At::Named("Keep this moment")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "music",
        title: "Play and write music",
        about: "The game's instruments under your fingers, and sheets to record, learn and share.",
        section: Section::Music,
        steps: &[
            Step {
                title: "Play a key",
                text: "Click the keys, or use your computer's keyboard: each key says which letter plays it. They lie as in the game. Hold one to see whether the instrument sustains.",
                at: &[At::Named("Instrument pad"), At::Named("Pad")],
                done: Done::When(|app| app.sections.music.has_played()),
            },
            Step {
                title: "Take another instrument",
                text: "These are the ones in your copy of the game, with its own recordings. Drums and bells have smaller pads. The search knows the season an instrument came with, too.",
                at: &[At::Panel("Instruments"), At::Tab("Instruments")],
                done: Done::Changed(|app| mark(&app.sections.music.instrument())),
            },
            Step {
                title: "Open a sheet",
                text: "A sheet is a song for the pad. Open one of the tunes to begin with and press Space to hear it. Import reads sheets of Sky Studio and Sky Music, note text and MIDI files.",
                at: &[At::Panel("Sheets"), At::Tab("Sheets")],
                done: Done::When(|app| app.sections.music.notes() > 0),
            },
            Step {
                title: "Read it as sheet music",
                text: "Sheet music writes the open sheet on staves, as a pianist or violinist reads it: two hands, or a staff for every layer. Click a note to go there. Export makes MusicXML, a PDF or pictures of it.",
                at: &[At::Named("Sheet music"), At::Named("Score")],
                done: Done::When(|app| app.sections.music.shows_score()),
            },
            Step {
                title: "Record what you play",
                text: "Press R, wait for the count and play. Your notes appear on the timeline. R again keeps them, Esc throws them away. Begin with a new sheet, or add a layer to play along with the others.",
                at: &[At::Named("Record")],
                done: Done::Read,
            },
            Step {
                title: "Tidy it up",
                text: "Drag notes to move them, drag the end of a sustained one to make it longer, and draw new ones with the pencil. Quantise pulls them to the beat. Every layer has its own instrument and volume.",
                at: &[At::Panel("Timeline"), At::Tab("Timeline")],
                done: Done::Read,
            },
            Step {
                title: "Learn to play it",
                text: "Choose You, and it waits. The pad then shows which keys come next and goes on when you press them. Play it slower at first, or go round in the part that is hard.",
                at: &[At::Tab("Practice")],
                done: Done::Read,
            },
            Step {
                title: "Plug in a keyboard",
                text: "A MIDI keyboard connects by itself. Its white keys play the pad, and you can teach it any other key. The light shows that notes arrive.",
                at: &[At::Tab("MIDI")],
                done: Done::Read,
            },
            Step {
                title: "Use it",
                text: "Add to film puts the music under your shots. Export writes a sheet that other players can open, a picture to print, a MIDI file or a WAV.",
                at: &[At::Named("Add to film"), At::Tab("Export")],
                done: Done::Read,
            },
        ],
    },
    Guide {
        id: "print",
        title: "Print a figure",
        about: "A kid on a stand with a name on it, checked and ready for your slicer.",
        section: Section::Print,
        steps: &[
            Step {
                title: "Choose the kid and the moment",
                text: "Figure says who is printed, how tall, and which moment of the emote it holds. Clothes are made thick enough to print.",
                at: &[At::Panel("Figure"), At::Tab("Figure")],
                done: Done::Read,
            },
            Step {
                title: "Make the stand",
                text: "Pick a shape and write a name on it. The feet sink into the stand a little, so the figure holds.",
                at: &[At::Panel("Stand"), At::Tab("Stand")],
                done: Done::Changed(|app| mark(&app.session.project.print.settings.text.text)),
            },
            Step {
                title: "Read the checks",
                text: "Each line says whether the figure is closed, stands by itself, fits your printer and needs supports. Click one to see the place on the figure.",
                at: &[At::Panel("Checks"), At::Tab("Checks")],
                done: Done::Read,
            },
            Step {
                title: "Save it for the slicer",
                text: "3MF keeps the colours for printers that have several. STL works everywhere.",
                at: &[At::Named("Export figure")],
                done: Done::Read,
            },
        ],
    },
];

/// The guide that explains what `app` shows.
pub fn here(app: &App) -> &'static Guide {
    let atlas = app.section == Section::Textures && app.sections.textures.is_on_atlases();
    if atlas && let Some(g) = named("atlas") { g } else { of(app.section) }
}

/// The guide that explains `section`.
pub fn of(section: Section) -> &'static Guide {
    GUIDES.iter().find(|g| g.section == section && g.id != "around").unwrap_or(&GUIDES[0])
}

pub fn named(id: &str) -> Option<&'static Guide> {
    GUIDES.iter().find(|g| g.id == id)
}

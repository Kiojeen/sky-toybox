//! Films that come with the app, for playing and taking apart.
//!
//! "The One Who Carried Me" and "Without a word" were made in the app and are kept as they were saved,
//! in `carried.json` and `wordless.json`: names of levels, clothes, emotes and sounds, and where
//! everything stands.
//!
//! "Two travellers" is made from what the user's game has: a piece that is missing leaves its starter piece,
//! a missing emote the idle stance, and without the music the film is silent.
//!
//! It plays in two levels, a meadow at Home and the Isle of Dawn. Their origins are noted here
//! so the cameras stand where they were framed.

use crate::core::project::LevelRef;
use crate::core::{Action, Example, Kid, Library, Project, Scene, SoundPick};
use crate::sections::studio::emotes::clips_of;
use data::look::RenderStyle;
use ui::icon::{Icon, icon_text_button};
use film::camera::{CameraKey, Ease, Move, Pose};
use film::{Act, CameraTrack, Grade, Join, Mark, Role, Shot, ShotLook, SoundSource, Title, TitlePlace};

const WREN: [&str; 4] = ["CharSkyKid_Hair_AP08Braid_01", "CharSkyKid_Wing_AP11Scarf_01", "CharSkyKid_Body_AP13Tunic_01", "CharSkyKid_Mask_AP02Fox_01"];
const MOTH: [&str; 4] = ["CharSkyKid_Hair_AP18MediumBob", "CharSkyKid_Wing_AP26BlueBird", "CharSkyKid_Body_AP28BirdTunic", "CharSkyKid_Mask_BasicSleepy"];

fn dressed(mut kid: Kid, pieces: &[&str], lib: &Library) -> Kid {
    let Some(c) = &lib.outfits else { return kid };
    for name in pieces {
        if let Some(item) = c.by_name.get(*name).and_then(|&i| c.items.get(i)) {
            kid.outfit.items.insert(item.slot, item.name.clone());
        }
    }
    kid
}

/// The emote called `name` from `start` for `secs`.
fn act(id: u64, name: &str, start: f32, secs: f32, lib: &Library) -> Option<Act> {
    let item = lib.anims.as_ref()?.browser_items.iter().find(|i| i.display_name() == name)?;
    Some(Act { id, start, secs, label: name.into(), clips: clips_of(item), speed: 1.0, looping: true, trim: 0.0, effects: true })
}

fn pose(eye: [f32; 3], target: [f32; 3], focal_mm: f32) -> Pose {
    Pose { eye, target, focal_mm, ..Pose::default() }
}

fn role(kid: u64, acts: impl IntoIterator<Item = Option<Act>>, path: Vec<Mark>) -> Role {
    Role { acts: acts.into_iter().flatten().collect(), path, ..Role::new(kid) }
}

pub fn open(e: Example, lib: &Library) -> Project {
    match e {
        Example::Travellers => travellers(lib),
        Example::Carried => saved(include_str!("carried.json")),
        Example::Wordless => saved(include_str!("wordless.json")),
    }
}

/// A button that opens the list of films that come with the app.
pub fn menu(ui: &mut egui::Ui, act: &mut dyn FnMut(Action)) {
    let button = icon_text_button(ui, Icon::Film, "Example films").on_hover_text("Films to play, take apart and change");
    egui::Popup::menu(&button).show(|ui| entries(ui, act));
}

/// The films, as entries of a menu.
pub fn entries(ui: &mut egui::Ui, act: &mut dyn FnMut(Action)) {
    for e in Example::ALL {
        if ui.button(e.title()).on_hover_text(e.about()).clicked() {
            act(Action::ExampleFilm(e));
            ui.close();
        }
    }
}

/// A film kept as the app saved it. "The One Who Carried Me": two kids find each other, and one
/// carries the other until it cannot. "Without a word": two kids meet, travel together, lose each
/// other in the wasteland and find each other under the stars.
fn saved(json: &str) -> Project {
    let mut p: Project = serde_json::from_str(json).unwrap_or_default();
    p.repair();
    p
}

fn travellers(lib: &Library) -> Project {
    let mut p = Project { name: "Two travellers".into(), ..Project::default() };
    let mut wren = dressed(p.new_kid("Wren"), &WREN, lib);
    let mut moth = dressed(p.new_kid("Moth"), &MOTH, lib);
    moth.height = -1.2;
    let (a, b) = (wren.id, moth.id);
    // The second scene has kids of its own, dressed the same.
    let mut wren2 = Kid { id: p.new_id(), ..wren.clone() };
    let mut moth2 = Kid { id: p.new_id(), ..moth.clone() };
    (wren.at.offset, wren.at.yaw_deg) = ([1.0, -0.6, -6.0], 150.0);
    (moth.at.offset, moth.at.yaw_deg) = ([0.0, -0.5, 6.0], 30.0);
    (wren2.at.offset, wren2.at.yaw_deg) = ([-4.0, 1.15, 0.0], 0.0);
    (moth2.at.offset, moth2.at.yaw_deg) = ([4.0, 2.25, 0.0], 0.0);
    let (c, d) = (wren2.id, moth2.id);
    let (meadow, dawn) = (p.scenes[0].id, p.new_id());
    let level = |id: &str, origin| Some(LevelRef { origin: Some(origin), ..LevelRef::new(id) });
    p.scenes = vec![
        Scene { id: meadow, name: "Meadow".into(), level: level("DayHubCave", [-29.101_98, 57.811_53, -45.177_87]), pedestal: false, active: a, kids: vec![wren, moth], ..Scene::default() },
        Scene { id: dawn, name: "Isle of Dawn".into(), level: level("Dawn", [196.443_1, 17.746_76, 161.882_6]), pedestal: false, active: c, kids: vec![wren2, moth2], ..Scene::default() },
    ];
    p.open = meadow;

    let mark = |t, x, z| Mark { t, pos: [x, -0.6, z], yaw_deg: None };
    let shot = |id, name: &str, scene, secs, join, camera, roles, look| Shot { id, name: name.into(), scene, secs, join, camera, roles, look };
    let plain = ShotLook::default;
    let f = &mut p.film;
    f.shots = vec![
        shot(
            1,
            "Wren arrives",
            meadow,
            5.0,
            Join::Cut,
            CameraTrack { keys: Move::PushIn.keys(pose([-56.0, 9.0, 2.0], [0.0, 9.5, -2.0], 32.0), 5.0), ..CameraTrack::default() },
            vec![
                role(a, [act(10, "Wave Large", 3.0, 2.0, lib)], vec![mark(0.0, 34.0, -36.0), Mark { yaw_deg: Some(150.0), ..mark(2.9, 1.0, -6.0) }]),
                role(b, [act(11, "Yawn", 0.4, 2.4, lib)], vec![]),
            ],
            plain(),
        ),
        shot(
            2,
            "Moth looks up",
            meadow,
            3.0,
            Join::Cut,
            CameraTrack { keys: Move::OrbitRight.keys(Pose { f_stop: 2.0, ..pose([-17.0, 8.5, -6.0], [0.0, 7.0, 6.0], 45.0) }, 3.0), ..CameraTrack::default() },
            vec![role(b, [act(12, "Amazed", 0.3, 2.7, lib)], vec![])],
            ShotLook { grade: Grade { warmth: 0.25, vignette: 0.35, ..Grade::default() }, ..plain() },
        ),
        shot(
            3,
            "On to the sea",
            dawn,
            6.0,
            Join::Crossfade(1.0),
            CameraTrack {
                keys: vec![
                    CameraKey { t: 0.0, pose: pose([-22.0, 6.0, -34.0], [1.0, 9.5, 0.0], 32.0), ease: Ease::Smooth },
                    CameraKey { t: 6.0, pose: pose([-32.0, 10.0, -22.0], [1.0, 9.0, 0.0], 32.0), ease: Ease::Smooth },
                ],
                ..CameraTrack::default()
            },
            vec![role(c, [act(13, "Jolly Dance", 0.0, 6.0, lib)], vec![]), role(d, [act(14, "Jolly Dance", 0.0, 6.0, lib)], vec![])],
            plain(),
        ),
        shot(
            4,
            "As a painting",
            dawn,
            4.0,
            Join::Cut,
            CameraTrack { keys: Move::PullOut.keys(pose([8.0, 9.0, 30.0], [0.0, 10.0, 0.0], 32.0), 4.0), ..CameraTrack::default() },
            vec![role(c, [act(15, "Wave Large", 1.0, 2.6, lib)], vec![]), role(d, [], vec![])],
            ShotLook { style: Some(RenderStyle::GhibliGouache), ..plain() },
        ),
    ];
    let secs = f.secs();
    f.titles = vec![
        Title { text: "Two travellers".into(), under: "An example to take apart".into(), place: TitlePlace::Top, secs: 2.6, ..Title::new(20, 0.4) },
        Title { text: "They always find each other.".into(), place: TitlePlace::Caption, size: 0.045, secs: 3.0, ..Title::new(21, 8.4) },
    ];
    (f.open, f.close) = (0.4, 1.2);
    f.next_id = 30;
    if let Some(music) = music(lib) {
        let mut clip = music.clip(22, 0.0);
        clip.secs = clip.secs.min(secs);
        (clip.volume, clip.fade_in, clip.fade_out) = (0.8, 0.4, 1.6);
        f.place_sound(clip);
    }
    p.repair();
    p
}

/// A calm piece from the Season of Performance, or any music long enough.
fn music(lib: &Library) -> Option<SoundPick> {
    let index = lib.sounds.as_ref()?;
    let named = |bank: &str, name: &str| index.find(bank, name);
    let i = named("Music_AP19", "Sky_S19_Evening_1")
        .or_else(|| index.sounds.iter().position(|s| s.category == audio::bank::Category::Music && (20.0..60.0).contains(&s.info.duration_secs())))?;
    let s = &index.sounds[i];
    Some(SoundPick {
        source: SoundSource::Game { bank: index.groups[s.group].name.clone(), name: s.info.name.clone() },
        label: "Music".into(),
        trim: 0.0,
        secs: s.info.duration_secs() as f32,
        looping: false,
        effects: None,
    })
}

#[cfg(test)]
mod tests {
    use crate::core::{Action, Example, Section};
    use crate::dev::{SIZES, Window};

    #[test]
    fn the_example_is_a_whole_film() {
        let Some(mut w) = Window::open("example film", SIZES[1].1) else { return };
        w.settle();
        w.app.actions.push(Action::ExampleFilm(Example::Travellers));
        w.frames(3);
        w.settle();
        assert_eq!(w.app.section, Section::Film);
        let start = std::time::Instant::now();
        while w.app.session.project.scenes.iter().any(|s| !w.app.stage.has_level(s)) {
            assert!(start.elapsed().as_secs() < 60, "the levels to come load by themselves");
            w.frames(2);
        }
        w.settle();
        let p = &w.app.session.project;
        assert!(!w.app.session.is_dirty(), "opening it is not a change");
        assert_eq!(p.film.sounds.iter().map(|t| t.clips.len()).sum::<usize>(), 1);
        for s in &p.film.shots {
            assert!(p.scene_by_id(s.scene).is_some());
            assert!(s.roles.iter().any(|r| !r.acts.is_empty()), "{}: its emotes are missing", s.name);
        }
        for k in p.scenes.iter().flat_map(|s| &s.kids) {
            assert_eq!(k.outfit.items.len(), 4, "{} misses a piece", k.name);
        }
        for (i, t) in [0.6, 2.0, 4.2, 6.5, 8.4, 10.5, 14.0, 16.5].into_iter().enumerate() {
            w.app.with_cx(&w.ctx.clone(), 0.0, |cx, _, s, _| s.film.seek(t, cx));
            w.frames(30);
            w.shot(&format!("example-{i}"));
        }
        assert!(!w.app.session.is_dirty() && w.app.session.can_undo().is_none(), "looking is not a change");
    }

    /// Every shot of the long film finds what it names, and is looked at in the middle.
    #[test]
    fn the_long_example_plays_with_everything_it_names() {
        let Some(mut w) = Window::open("long example film", SIZES[1].1) else { return };
        w.settle();
        w.app.actions.push(Action::ExampleFilm(Example::Carried));
        w.frames(3);
        w.settle();
        assert_eq!(w.app.session.project.name, Example::Carried.title());
        assert!(!w.app.session.is_dirty(), "opening it is not a change");
        let p = w.app.session.project.clone();
        assert_eq!((p.film.shots.len(), p.scenes.len()), (27, 9));
        for s in &p.scenes {
            let level = s.level.as_ref().expect("a level");
            assert!(w.app.lib.levels.iter().any(|l| l.id == level.id), "{}", level.id);
        }
        let outfits = w.app.lib.outfits.as_ref().expect("clothes");
        for k in p.scenes.iter().flat_map(|s| &s.kids) {
            for piece in k.outfit.items.values() {
                assert!(outfits.by_name.contains_key(piece), "{} wears {piece}", k.name);
            }
        }
        let mut looked = 0;
        for (i, (s, start)) in p.film.shots.iter().zip(p.film.starts()).enumerate() {
            let t = start + s.secs * 0.5;
            // Levels load one after the other; a few shots from all over the film will do.
            if i % 4 != 1 && std::env::var_os("TOYBOX_SHOT_DIR").is_none() {
                continue;
            }
            w.app.with_cx(&w.ctx.clone(), 0.0, |cx, _, f, _| f.film.seek(t, cx));
            let start = std::time::Instant::now();
            let scene = p.scene_by_id(s.scene).expect("its scene").clone();
            while !w.app.stage.has_level(&scene) {
                assert!(start.elapsed().as_secs() < 90, "{} loads", s.name);
                w.frames(2);
            }
            w.frames(30);
            w.shot(&format!("carried-{i:02}"));
            looked += 1;
        }
        assert!(looked > 5 && !w.app.session.is_dirty(), "looking is not a change");
    }

    /// The five-minute film names only levels, clothes, clips and sounds the game has. Shots from all
    /// over it are looked at in the middle, every one of them when `TOYBOX_SHOT_DIR` is set.
    #[test]
    fn the_five_minute_example_names_only_what_the_game_has() {
        let Some(mut w) = Window::open("five minute example film", SIZES[1].1) else { return };
        w.settle();
        w.app.actions.push(Action::ExampleFilm(Example::Wordless));
        w.frames(3);
        w.settle();
        assert_eq!(w.app.session.project.name, Example::Wordless.title());
        assert!(!w.app.session.is_dirty(), "opening it is not a change");
        let p = w.app.session.project.clone();
        assert_eq!((p.film.shots.len(), p.scenes.len()), (43, 7));
        assert!((270.0..=330.0).contains(&p.film.secs()), "{} s", p.film.secs());
        for s in &p.scenes {
            let level = s.level.as_ref().expect("a level");
            assert!(level.origin.is_some(), "{}: the cameras were framed from its start", s.name);
            assert!(w.app.lib.levels.iter().any(|l| l.id == level.id), "{}", level.id);
        }
        let outfits = w.app.lib.outfits.as_ref().expect("clothes");
        for k in p.scenes.iter().flat_map(|s| &s.kids) {
            for piece in k.outfit.items.values() {
                assert!(outfits.by_name.contains_key(piece), "{} wears {piece}", k.name);
            }
        }
        let anims = w.app.lib.anims.as_ref().expect("animations");
        for s in &p.film.shots {
            for a in s.roles.iter().flat_map(|r| &r.acts) {
                assert!(!a.clips.is_empty(), "{}: {}", s.name, a.label);
                for c in &a.clips {
                    assert!(anims.all_entries.iter().any(|e| e.pack_name == c.pack && e.name == c.name), "{}: {} plays {}/{}", s.name, a.label, c.pack, c.name);
                }
            }
        }
        let sounds = w.app.lib.sounds.as_ref().expect("sounds");
        let clips: Vec<_> = p.film.sounds.iter().flat_map(|t| &t.clips).collect();
        assert!(clips.len() >= 3, "music and sound");
        for c in clips {
            let film::SoundSource::Game { bank, name } = &c.source else { panic!("{} is not the game's", c.label) };
            assert!(sounds.find(bank, name).is_some(), "{bank}/{name}");
        }
        let mut looked = 0;
        for (i, (s, start)) in p.film.shots.iter().zip(p.film.starts()).enumerate() {
            // Levels load one after the other; a few shots from all over the film will do.
            if i % 6 != 2 && std::env::var_os("TOYBOX_SHOT_DIR").is_none() {
                continue;
            }
            w.app.with_cx(&w.ctx.clone(), 0.0, |cx, _, f, _| f.film.seek(start + s.secs * 0.5, cx));
            let start = std::time::Instant::now();
            let scene = p.scene_by_id(s.scene).expect("its scene").clone();
            while !w.app.stage.has_level(&scene) {
                assert!(start.elapsed().as_secs() < 90, "{} loads", s.name);
                w.frames(2);
            }
            w.frames(30);
            w.shot(&format!("wordless-{i:02}"));
            looked += 1;
        }
        assert!(looked > 5 && !w.app.session.is_dirty(), "looking is not a change");
    }
}

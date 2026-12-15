//! A short film that shows what Film can do, for playing and taking apart.
//!
//! It is made from what the user's game has: a piece that is missing leaves its starter piece,
//! a missing emote the idle stance, and without the music the film is silent.
//!
//! It plays in two levels, a meadow at Home and the Isle of Dawn. Their origins are noted here
//! so the cameras stand where they were framed.

use crate::core::project::LevelRef;
use crate::core::{Kid, Library, Project, Scene, SoundPick};
use crate::sections::studio::emotes::clips_of;
use data::look::RenderStyle;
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
    Some(Act { id, start, secs, label: name.into(), clips: clips_of(item), speed: 1.0, looping: true, trim: 0.0 })
}

fn pose(eye: [f32; 3], target: [f32; 3], focal_mm: f32) -> Pose {
    Pose { eye, target, focal_mm, ..Pose::default() }
}

fn role(kid: u64, acts: impl IntoIterator<Item = Option<Act>>, path: Vec<Mark>) -> Role {
    Role { acts: acts.into_iter().flatten().collect(), path, ..Role::new(kid) }
}

pub fn project(lib: &Library) -> Project {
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
    use crate::core::{Action, Section};
    use crate::dev::{SIZES, Window};

    #[test]
    fn the_example_is_a_whole_film() {
        let Some(mut w) = Window::open("example film", SIZES[1].1) else { return };
        w.settle();
        w.app.actions.push(Action::ExampleFilm);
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
}

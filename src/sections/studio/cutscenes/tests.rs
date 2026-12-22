//! Timelines on the stage and in the film: made-up ones for the arithmetic, the game's own for the
//! panel.

use super::film::{Set, append};
use super::plan::{Cue, Go, LeftOut, Plan, Track};
use crate::core::{Action, Section};
use crate::dev::{SIZES, Window};
use data::game::timeline::{Camera, Step, Timeline, What};
use data::scene::AvatarSceneTransform;
use data::world::camera_spots::{self, CameraSpot, Focus};
use film::model::SoundTrack;
use film::{ClipRef, Film, SoundClip, SoundSource};
use glam::{Mat4, Vec3};

fn spot(x: f32) -> CameraSpot {
    let mut m = Mat4::IDENTITY.to_cols_array();
    m[12] = x;
    m[13] = 2.0;
    let focus = Focus { distance: 0.0, zone: 0.0, near_blur: 0.0, far_blur: 0.0 };
    camera_spots::from_parts(&m, 0, 40.0, Vec3::ZERO, focus).expect("a camera")
}

fn camera(x: f32) -> What {
    What::Camera(Camera { keys: vec![spot(x)], secs: 0.0, blend_in: 0.0, blend_out: 0.0, kill_prior: true, look_at_player: false, look_at: None, rail: Vec::new() })
}

/// Two cameras, a wave across the cut and a sound.
fn plan() -> Plan {
    let timeline = Timeline {
        node: 1,
        id: "TL_Test".into(),
        name: "Test".into(),
        secs: 6.0,
        looping: false,
        cutscene: true,
        skippable: false,
        holds_player: true,
        hides_player: false,
        fade_in: None,
        fade_out: None,
        steps: vec![Step { at: 0.0, what: camera(0.0) }, Step { at: 4.0, what: camera(10.0) }],
    };
    let wave = Cue { at: 3.0, until: 5.0, label: "Wave".into(), clips: vec![ClipRef { pack: "p".into(), name: "wave".into() }], looping: false, speed: 1.0, effects: true };
    let mut sounds = SoundTrack::new("Cut scene sounds");
    sounds.clips.push(SoundClip {
        id: 1,
        start: 1.0,
        trim: 0.0,
        secs: 2.0,
        label: "chime".into(),
        source: SoundSource::Game { bank: "b".into(), name: "#0".into() },
        volume: 1.0,
        fade_in: 0.0,
        fade_out: 0.0,
        looping: false,
        effects: None,
    });
    Plan {
        level: "L".into(),
        shots: timeline.shots(),
        timeline,
        to_studio: Mat4::IDENTITY,
        player: Track { cues: vec![wave], moves: Vec::new(), shown: Vec::new() },
        guests: Vec::new(),
        sounds: vec![sounds],
        captions: Vec::new(),
        left_out: LeftOut::default(),
    }
}

#[test]
fn a_timeline_becomes_shots_acts_and_sounds() {
    let plan = plan();
    let mut film = Film::default();
    let set = Set { scene: 7, kid: Some((3, AvatarSceneTransform::default())), view: Default::default() };
    assert_eq!(append(&plan, &set, &mut film), Some(0));
    assert_eq!(film.shots.iter().map(|s| s.secs).collect::<Vec<_>>(), [4.0, 2.0]);
    assert!(film.shots.iter().all(|s| s.scene == 7 && s.camera.keys.len() == 1));
    let eyes: Vec<f32> = film.shots.iter().map(|s| s.camera.keys[0].pose.eye[0]).collect();
    assert!((eyes[0] - 0.0).abs() < 1e-3 && (eyes[1] - 10.0).abs() < 1e-3, "{eyes:?}");
    // The wave goes on across the cut, the second part trimmed by what was over.
    let acts: Vec<(f32, f32, f32)> = film.shots.iter().flat_map(|s| &s.roles).flat_map(|r| &r.acts).map(|a| (a.start, a.secs, a.trim)).collect();
    assert_eq!(acts, [(3.0, 1.0, 0.0), (0.0, 1.0, 1.0)]);
    assert_eq!(film.sounds[0].clips[0].start, 1.0);

    // A second time goes after the first, sounds and all.
    assert_eq!(append(&plan, &set, &mut film), Some(2));
    assert_eq!(film.sounds[1].clips[0].start, 7.0);
    let ids: std::collections::BTreeSet<u64> = film.shots.iter().map(|s| s.id).collect();
    assert_eq!(ids.len(), 4);
}

#[test]
fn time_with_no_camera_is_the_users_view() {
    let mut plan = plan();
    plan.timeline.steps.remove(0);
    plan.shots = plan.timeline.shots();
    let mut film = Film::default();
    let mut view = render::camera::OrbitCamera::default();
    view.look(Vec3::new(0.0, 5.0, 50.0), Vec3::ZERO);
    let set = Set { scene: 1, kid: None, view: view.clone() };
    append(&plan, &set, &mut film).expect("films");
    assert_eq!(film.shots.len(), 2);
    let eye = film.shots[0].camera.keys[0].pose.eye;
    assert!(Vec3::from(eye).distance(view.eye()) < 1e-3);
    assert!(film.shots.iter().all(|s| s.roles.is_empty()), "no kid, no acts");
}

#[test]
fn a_kid_goes_where_the_timeline_sends_it() {
    let track = Track {
        cues: Vec::new(),
        moves: vec![
            Go { at: 1.0, to: Some(Vec3::new(10.0, 0.0, 0.0)), yaw: None, toward: None, secs: 2.0 },
            // Cuts the walk short, halfway.
            Go { at: 2.0, to: None, yaw: None, toward: Some(Vec3::new(5.0, 0.0, 10.0)), secs: 0.0 },
        ],
        shown: vec![(3.0, false)],
    };
    let start = AvatarSceneTransform::default();
    assert_eq!(track.place_at(0.5, start).offset, [0.0, 0.0, 0.0]);
    let walking = track.place_at(1.5, start);
    assert!((walking.offset[0] - 2.5).abs() < 1e-4);
    assert!((walking.yaw_deg + 90.0).abs() < 1e-3, "faces the way it walks: {}", walking.yaw_deg);
    let turned = track.place_at(5.0, start);
    assert!((turned.offset[0] - 5.0).abs() < 1e-4, "stopped where the turn came: {:?}", turned.offset);
    assert!((turned.yaw_deg.abs() - 180.0).abs() < 1e-3, "{}", turned.yaw_deg);
    assert!(track.there_at(2.0, true) && !track.there_at(3.5, true));
}

#[test]
fn what_is_left_out_is_said() {
    let none = LeftOut::default();
    assert!(none.lines().is_empty());
    let some = LeftOut { unseen: 12, clips: 1, ..LeftOut::default() };
    assert_eq!(some.lines(), ["1 emote or clip the kid has no animation for", "12 particles, birds, lights or markers switched"]);
}

/// The game's own: a cut scene of a level, played, stopped and made into a film.
#[test]
fn a_cut_scene_plays_on_the_stage_and_gives_it_back() {
    let Some(mut w) = Window::open("cut-scenes", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.frames(2);
    w.settle();
    w.app.actions.push(Action::UseLevel("Prairie_ButterflyFields".into()));
    let start = std::time::Instant::now();
    while !w.app.stage.set().is_ready() {
        w.frame();
        assert!(start.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    w.settle();
    w.tab("Cut scenes");
    w.settle();
    w.shot("cut-scenes-list");
    let name = "Intro (AP15)";
    w.hit(name);
    w.frames(3);
    assert!(w.app.sections.studio.cut_scenes().is_chosen());
    let before = w.app.stage.camera.clone();
    let kid = w.app.session.project.kid().unwrap().at;
    let project = serde_json::to_string(&w.app.session.project.scene().kids).unwrap();

    w.hit("Play");
    w.frames(90);
    let p = w.app.sections.studio.panels.cutscenes.player.as_ref().expect("plays");
    // Frames here take what they take, so the time moved on is not known to the second.
    assert!(p.playing && p.t > 0.0, "{}", p.t);
    let (t, guests) = (p.t, p.plan.guests.len());
    let shown = p.plan.timeline.camera_at(&p.plan.shots, t, Vec3::ZERO).is_some_and(|c| c.weight > 0.5);
    eprintln!("{guests} stand-ins, {:?} left out, {} cues of the player", p.plan.left_out, p.plan.player.cues.len());
    assert!(guests > 0, "the intro has spirits");
    assert_eq!(w.app.stage.guests.len(), guests);
    assert_eq!(w.app.stage.acting.len(), guests + 1);
    if shown {
        assert!(w.app.stage.camera.eye().distance(before.eye()) > 1.0, "the camera is the game's");
    }
    w.shot("cut-scenes-playing");
    w.app.sections.studio.panels.cutscenes.player.as_mut().unwrap().seek(24.0);
    w.frames(6);
    w.shot("cut-scenes-middle");
    // Nothing of it is in the project.
    assert_eq!(serde_json::to_string(&w.app.session.project.scene().kids).unwrap(), project);

    w.hit("Stop and give the level and the camera back");
    w.frames(3);
    assert!(!w.app.sections.studio.cut_scenes().is_on());
    assert!(w.app.stage.acting.is_empty() && w.app.stage.guests.is_empty());
    assert!(!w.app.stage.render.level.is_forced());
    assert!(w.app.stage.camera.eye().distance(before.eye()) < 1e-3);
    assert_eq!(w.app.session.project.kid().unwrap().at, kid);

    let shots = w.app.session.project.film.shots.len();
    w.hit("Make a film");
    w.frames(6);
    w.settle();
    assert_eq!(w.app.section, Section::Film);
    let film = &w.app.session.project.film;
    assert!(film.shots.len() > shots + 2, "{} shots", film.shots.len());
    assert!(film.shots.iter().all(|s| s.scene == w.app.session.project.scene().id));
    w.shot("cut-scenes-film");
}

/// Every timeline of every level made ready to play: how much of it the stage shows.
#[test]
fn the_games_timelines_are_mostly_shown() {
    use super::plan::{Ground, Kit};
    use crate::core::Library;
    use data::game::timeline::{What, Who};
    let Some(root) = data::testing::game_root("the_games_timelines_are_mostly_shown") else { return };
    let mut lib = Library::open_with(&root, &egui::Context::default(), data::cache::Cache::none());
    lib.wait();
    let kit = Kit::new(&lib);
    let infos = lib.levels.clone();
    let (mut timelines, mut worth, mut steps, mut cameras, mut shown) = (0, 0, 0, 0, 0);
    let (mut acts, mut by_npc, mut guests, mut plain, mut sounds, mut words) = (0, 0, 0, 0, 0, 0);
    let mut out = super::plan::LeftOut::default();
    for info in infos.iter() {
        let level = data::game::level::Level::load(info).expect("loads");
        for t in &level.timelines {
            timelines += 1;
            worth += usize::from(t.is_worth_watching());
            steps += t.steps.len();
            cameras += t.steps.iter().filter(|s| matches!(s.what, What::Camera(_))).count();
            shown += t.steps.iter().filter(|s| matches!(s.what, What::Show { .. } | What::Light { .. })).count();
            by_npc += t.steps.iter().filter(|s| matches!(&s.what, What::Emote { who: Who::Npc { .. }, .. } | What::Anim { who: Who::Npc { .. }, .. })).count();
            let ground = Ground { level: &info.id, origin: glam::Vec3::ZERO, characters: &level.characters, player: None };
            let plan = super::plan::Plan::new(t, &ground, &kit, &mut lib);
            acts += plan.player.cues.len() + plan.guests.iter().map(|g| g.track.cues.len()).sum::<usize>();
            guests += plan.guests.len();
            plain += plan.guests.iter().filter(|g| !g.dressed).count();
            sounds += plan.sounds.iter().map(|s| s.clips.len()).sum::<usize>();
            words += plan.captions.len();
            let l = plan.left_out;
            out = super::plan::LeftOut {
                other: out.other + l.other,
                unseen: out.unseen + l.unseen,
                carried: out.carried + l.carried,
                stances: out.stances + l.stances,
                characters: out.characters + l.characters,
                clips: out.clips + l.clips,
                sounds: out.sounds + l.sounds,
                words: out.words + l.words,
            };
        }
    }
    eprintln!("{timelines} timelines in {} levels, {worth} with something to see; {steps} steps", infos.len());
    eprintln!("{cameras} cameras, {shown} switches of the level, {acts} emotes and clips played ({by_npc} steps of characters' emotes and clips)");
    eprintln!("{guests} stand-ins, {plain} of them in the first outfit; {sounds} sounds, {words} lines of words");
    eprintln!("left out: {out:?}");
    assert!(timelines > 3000 && worth * 2 > timelines);
    // The rest are the spirits' own movements, which the kid's packs do not have.
    assert!(acts * 10 > (acts + out.clips) * 6, "{acts} played, {} not", out.clips);
    assert!(sounds > out.sounds, "{sounds} heard, {} not", out.sounds);
    assert!(words > out.words * 4, "{words} shown, {} not", out.words);
}

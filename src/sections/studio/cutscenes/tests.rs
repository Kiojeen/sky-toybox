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
        music: Vec::new(),
        captions: Vec::new(),
        pieces: Vec::new(),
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
    // They are there, not only made: the level has them all switched off until the intro.
    let there = w.app.stage.acting.iter().filter(|a| a.kid > crate::stage::GUEST_IDS - 64 && !a.hidden).count();
    assert!(there >= 4, "{there} of {guests} stand-ins shown");
    if shown {
        assert!(w.app.stage.camera.eye().distance(before.eye()) > 1.0, "the camera is the game's");
    }
    w.shot("cut-scenes-playing");
    w.app.sections.studio.panels.cutscenes.player.as_mut().unwrap().seek(24.0);
    w.frames(6);
    w.shot("cut-scenes-middle");
    // Paused on the game's camera, the user's hand leaves the picture alone: it would be put back
    // the next frame, and the picture would shake.
    w.hit("Pause");
    w.frames(2);
    let p = w.app.sections.studio.panels.cutscenes.player.as_ref().unwrap();
    assert!(p.holds_view, "the game's camera has the picture 24 s in");
    let r = p.drawn_in().expect("drawn");
    let eye = w.app.stage.camera.eye();
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    w.point(r.center());
    w.queue(button(r.center(), true));
    w.frame();
    // The picture as drawn in each frame of the drag.
    let mut moved = 0.0f32;
    for i in 1..=8 {
        w.queue(egui::Event::PointerMoved(r.center() + egui::vec2(20.0 * i as f32, 5.0 * i as f32)));
        w.frame();
        moved = moved.max(w.app.stage.camera.eye().distance(eye));
    }
    w.queue(button(r.center() + egui::vec2(160.0, 40.0), false));
    w.frames(2);
    assert!(moved < 1e-3, "the hand moved the timeline's camera by {moved}");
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
    // Timelines whose characters do something, those where a stand-in is seen, stand-ins never seen.
    let (mut with_cast, mut cast_seen, mut unseen_guests, mut crowded) = (0, 0, 0, 0);
    let (mut cues, mut music, mut placed, mut far) = (0, 0, 0, 0);
    let mut looks = std::collections::BTreeMap::<&str, usize>::new();
    let mut sizes: Vec<f32> = Vec::new();
    // Moves of pieces of the level: of something drawn, and of something that is not.
    let (mut moved, mut unmoved) = (0, 0);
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
            sizes.extend(plan.guests.iter().map(|g| g.kid.at.scale));
            for piece in &plan.pieces {
                let drawn = piece.objects.iter().any(|&o| level.objects.get(o).is_some_and(|o| !o.mesh.is_empty()));
                *if drawn { &mut moved } else { &mut unmoved } += piece.shifts.len();
            }
            sounds += plan.sounds.iter().map(|s| s.clips.len()).sum::<usize>();
            words += plan.captions.len();
            let acting = t.steps.iter().any(|s| matches!(&s.what, What::Emote { who: Who::Npc { .. }, .. } | What::Anim { who: Who::Npc { .. }, .. } | What::Move { who: Who::Npc { .. }, .. } | What::Turn { who: Who::Npc { .. }, .. }));
            let seen: Vec<bool> = plan.guests.iter().map(|g| (0..=40).any(|i| g.track.there_at(t.secs * i as f32 / 40.0, g.there))).collect();
            unseen_guests += seen.iter().filter(|s| !**s).count();
            // Stand-ins far from every camera of their timeline, when first there.
            let eyes: Vec<glam::Vec3> = plan.shots.iter().flat_map(|s| s.camera.keys.iter().map(|k| k.pos)).collect();
            for g in plan.guests.iter().filter(|_| !eyes.is_empty()) {
                let Some(t0) = (0..=40).map(|i| t.secs * i as f32 / 40.0).find(|&u| g.track.there_at(u, g.there)) else { continue };
                let at = plan.to_studio.inverse().transform_point3(glam::Vec3::from(g.track.place_at(t0, g.kid.at).offset));
                placed += 1;
                far += usize::from(eyes.iter().all(|e| e.distance(at) > 60.0));
            }
            if acting {
                with_cast += 1;
                crowded += usize::from(plan.left_out.characters > 0);
                cast_seen += usize::from(seen.iter().any(|s| *s));
            }
            cues += plan.music.len();
            music += plan.music.iter().filter(|m| m.found.is_some()).count();
            for c in &plan.captions {
                use data::game::timeline::Look;
                let look = match c.look {
                    Look::Bubble { .. } => "bubble",
                    Look::Subtitle => "subtitle",
                    Look::Hint => "hint",
                    Look::Title => "title",
                    Look::Placed(_) => "placed",
                };
                *looks.entry(look).or_default() += 1;
            }
            let l = plan.left_out;
            out = super::plan::LeftOut {
                other: out.other + l.other,
                unseen: out.unseen + l.unseen,
                carried: out.carried + l.carried,
                stances: out.stances + l.stances,
                characters: out.characters + l.characters,
                clips: out.clips + l.clips,
                sounds: out.sounds + l.sounds,
                music: out.music + l.music,
                words: out.words + l.words,
            };
        }
    }
    eprintln!("{timelines} timelines in {} levels, {worth} with something to see; {steps} steps", infos.len());
    eprintln!("{cameras} cameras, {shown} switches of the level, {acts} emotes and clips played ({by_npc} steps of characters' emotes and clips)");
    eprintln!("{guests} stand-ins, {plain} of them in the first outfit; {sounds} sounds, {words} lines of words");
    eprintln!("left out: {out:?}");
    sizes.sort_by(f32::total_cmp);
    let share = |k: f32| sizes.iter().filter(|s| **s >= k).count();
    eprintln!("stand-ins as tall as a kid or more: {}, half as tall again: {}, twice: {}; middle {:.2}", share(0.99), share(1.5), share(2.0), sizes[sizes.len() / 2]);
    eprintln!("{moved} moves of pieces of the level played, {unmoved} of things not drawn");
    assert!(moved > 1500, "{moved} moves of pieces played");
    // Spirits taken three to five times as tall as a kid filled the picture.
    assert!(sizes.iter().all(|s| (0.7..=2.25).contains(s)), "{:?} to {:?}", sizes.first(), sizes.last());
    eprintln!("{cast_seen} of {with_cast} timelines whose characters act show a stand-in, {crowded} have more than there is room for; {unseen_guests} stand-ins never seen");
    eprintln!("{music} of {cues} pieces of music found; words by look: {looks:?}");
    eprintln!("{far} of {placed} stand-ins first seen more than 60 m from every camera of their timeline");
    // Stand-ins stayed hidden when the level had their characters switched off as it starts.
    assert!(cast_seen * 100 >= with_cast * 97, "{cast_seen} of {with_cast}");
    assert!(unseen_guests * 20 < guests, "{unseen_guests} of {guests} never seen");
    // Most of the level's characters are parked under the ground until a quest sends them where
    // their cut scene is: 1,674 of 3,234 stood there before the quests' places were used.
    assert!(far * 5 < placed, "{far} of {placed} far from the cameras");
    // What is left are cues the banks have no recording for (`ap15intro` and other old intros).
    assert!(music * 100 >= cues * 95, "{music} of {cues}");
    assert!(looks.len() == 5, "every look is used: {looks:?}");
    assert!(timelines > 3000 && worth * 2 > timelines);
    // The rest are the spirits' own movements, which the kid's packs do not have.
    assert!(acts * 10 > (acts + out.clips) * 6, "{acts} played, {} not", out.clips);
    assert!(sounds > out.sounds, "{sounds} heard, {} not", out.sounds);
    assert!(words > out.words * 4, "{words} shown, {} not", out.words);
}

/// Opens a level in World and its Cut scenes tab, and picks a timeline by name.
fn open_timeline(w: &mut Window, level: &str, name: &str) {
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.frames(2);
    w.settle();
    w.app.actions.push(Action::UseLevel(level.into()));
    let start = std::time::Instant::now();
    while !w.app.stage.set().is_ready() {
        w.frame();
        assert!(start.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    w.settle();
    w.tab("Cut scenes");
    w.settle();
    w.app.sections.studio.panels.cutscenes.find = name.to_lowercase();
    w.frames(3);
    w.hit(name);
    w.frames(3);
    assert!(w.app.sections.studio.cut_scenes().is_chosen(), "{name} is listed");
}

/// Near-white pixels in a box of the picture, as a share of it.
fn white_in(shot: &(u32, u32, Vec<u8>), r: egui::Rect, ppp: f32) -> f32 {
    let (wd, ht, px) = shot;
    let (x0, y0) = ((r.left() * ppp).max(0.0) as u32, (r.top() * ppp).max(0.0) as u32);
    let (x1, y1) = (((r.right() * ppp) as u32).min(*wd), ((r.bottom() * ppp) as u32).min(*ht));
    let (mut n, mut white) = (0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * wd + x) * 4) as usize;
            n += 1;
            white += usize::from(px[i] > 225 && px[i + 1] > 225 && px[i + 2] > 225);
        }
    }
    white as f32 / n.max(1) as f32
}

/// A spirit speaks in a bubble over its stand-in, the timeline's music plays in place of the
/// level's, and both go when it stops.
#[test]
fn a_spirit_speaks_over_its_head_and_the_music_plays() {
    use crate::core::level_music::State;
    use data::game::timeline::{Look, Who};
    let Some(mut w) = Window::open("cut-scene words", SIZES[1].1) else { return };
    open_timeline(&mut w, "Rain_Cave", "Good to see you");
    w.hit("Play");
    w.frames(4);
    let p = w.app.sections.studio.panels.cutscenes.player.as_ref().expect("plays");
    let found: Vec<&str> = p.plan.music.iter().filter_map(|m| m.found.as_ref().map(|(_, l)| l.as_str())).collect();
    assert!(!found.is_empty(), "{:?}", p.plan.music);
    assert!(p.plan.sounds.iter().any(|s| s.name == super::plan::MUSIC && !s.clips.is_empty()));
    let line = p.plan.captions.iter().find(|c| matches!(c.look, Look::Bubble { .. }) && matches!(c.who, Some(Who::Npc { .. }))).expect("a spirit speaks").clone();
    eprintln!("music {found:?}; {} says {:?} from {:.1} to {:.1} s", line.who.as_ref().map_or(String::new(), |w| format!("{w:?}")), line.text, line.at, line.until);
    let start = std::time::Instant::now();
    while w.app.audio.level_music.view().state == State::Playing {
        w.frame();
        assert!(start.elapsed().as_secs() < 10, "the level's music gives way");
    }
    assert!(w.app.sections.studio.cut_scenes().has_music());

    // Halfway through the line, on a still picture.
    let mid = (line.at + line.until) * 0.5;
    let p = w.app.sections.studio.panels.cutscenes.player.as_mut().unwrap();
    p.playing = false;
    p.seek(mid);
    w.frames(8);
    let p = w.app.sections.studio.panels.cutscenes.player.as_ref().unwrap();
    let rect = p.drawn_in().expect("drawn");
    let head = p.head(line.who.as_ref().unwrap(), &w.app.stage.camera, rect).expect("the speaker is there");
    for g in &p.plan.guests {
        eprintln!("{} {:?} there {} at {:?} moves {:?} shown {:?}", g.name, g.node, g.track.there_at(mid, g.there), g.track.place_at(mid, g.kid.at), g.track.moves, g.track.shown);
    }
    eprintln!("camera {:?} -> {:?}; kid {:?}", w.app.stage.camera.eye(), w.app.stage.camera.target, w.app.session.project.kid().map(|k| k.at));
    let ppp = w.ctx.pixels_per_point();
    let shot = w.shot("cut-scene-words-bubble");
    assert!(rect.contains(head), "{head:?} in {rect:?}");
    // The bubble sits just over the head: much of the box above it is white.
    let above = egui::Rect::from_center_size(head - egui::vec2(0.0, rect.height() * 0.06), egui::vec2(rect.width() * 0.06, rect.height() * 0.03));
    let share = white_in(&shot, above, ppp);
    assert!(share > 0.5, "{share} of the box over the head is white");

    w.hit("Stop and give the level and the camera back");
    w.frames(3);
    assert!(!w.app.sections.studio.cut_scenes().has_music());
    let start = std::time::Instant::now();
    while w.app.audio.level_music.view().state != State::Playing {
        w.frame();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(start.elapsed().as_secs() < 30, "the level's music comes back: {:?}", w.app.audio.level_music.view().state);
    }
}

/// A trial's title card, in the middle of the picture in the game's type.
#[test]
fn a_title_card_shows_in_the_middle() {
    use data::game::timeline::Look;
    let Some(mut w) = Window::open("cut-scene title", SIZES[1].1) else { return };
    open_timeline(&mut w, "Dawn_TrialsEarth", "Intro cam");
    w.hit("From the start");
    w.frames(2);
    let p = w.app.sections.studio.panels.cutscenes.player.as_mut().expect("made");
    let card = p.plan.captions.iter().find(|c| c.look == Look::Title).expect("a title card").clone();
    assert!(card.second.is_some(), "{card:?}");
    p.seek(card.at + card.fade_in + 0.5);
    w.frames(6);
    let rect = w.app.sections.studio.panels.cutscenes.player.as_ref().unwrap().drawn_in().expect("drawn");
    let ppp = w.ctx.pixels_per_point();
    let shot = w.shot("cut-scene-words-title");
    let band = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + rect.height() * 0.42), egui::vec2(rect.width() * 0.5, rect.height() * 0.08));
    let share = white_in(&shot, band, ppp);
    assert!(share > 0.02, "{share} of the middle is the title's white");
}

/// The gate of a trial opens as the timeline has it, and is back where the level has it after.
#[test]
fn a_gate_opens_and_is_put_back() {
    let Some(mut w) = Window::open("cut-scene gate", SIZES[1].1) else { return };
    open_timeline(&mut w, "Dawn_TrialsEarth", "First gate");
    w.hit("Play");
    w.frames(3);
    w.hit("Pause");
    let seek = |w: &mut Window, t: f32| {
        w.app.sections.studio.panels.cutscenes.player.as_mut().expect("a player").seek(t);
        w.frames(3);
    };
    seek(&mut w, 4.3);
    assert_eq!(w.app.stage.render.level.moving(), 0, "nothing moves before the gate does");
    let shut = w.shot("cut-scene-gate-shut");
    // The camera stays where it looks at the gate: with no cameras of its own the timeline
    // leaves the view as it is.
    w.app.sections.studio.panels.cutscenes.player.as_mut().unwrap().plan.shots.clear();
    seek(&mut w, 6.8);
    let p = w.app.sections.studio.panels.cutscenes.player.as_ref().unwrap();
    let level = &w.app.stage.render.level;
    // How far each piece has gone from where the level has it, in metres.
    let gone: Vec<f32> = p.plan.pieces.iter().filter_map(|piece| {
        let own = level.group_model(&piece.objects)?;
        Some(piece.at(6.8, own).w_axis.truncate().distance(own.w_axis.truncate()))
    }).collect();
    eprintln!("pieces gone {gone:?}, {} objects moving", level.moving());
    assert!(gone.len() >= 2 && gone.iter().all(|d| *d > 0.5), "{gone:?}");
    assert!(level.moving() >= 2, "{} moving", level.moving());
    let open = w.shot("cut-scene-gate-open");
    let differ = shut.2.chunks(4).zip(open.2.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 24)).count();
    // The doors are dark against a dark passage: a few in a hundred pixels change.
    assert!(differ * 100 > shut.2.len() / 4, "the picture hardly changed: {differ} pixels");
    w.hit("Stop and give the level and the camera back");
    w.frames(3);
    assert_eq!(w.app.stage.render.level.moving(), 0, "the gate is given back");
}

/// Prints how long frames take with a cut scene chosen, playing and paused: half, 95 in 100, and
/// the longest, in milliseconds.
#[test]
#[ignore = "measures"]
fn cut_scene_frame_times() {
    use crate::dev::Times;
    let Some(mut w) = Window::open("cut-scene frame times", SIZES[1].1) else { return };
    // `TOYBOX_TIMELINE` is the level and the timeline, as `Rain_Cave/Good to see you`.
    let which = std::env::var("TOYBOX_TIMELINE").unwrap_or_else(|_| "Prairie_ButterflyFields/Intro (AP15)".into());
    let (level, name) = which.split_once('/').expect("level/timeline");
    open_timeline(&mut w, level, name);
    w.settle();
    Times::take(&mut w, 120, |_, _| ()).say("chosen, not playing");
    let at = w.find("Play").expect("a play button");
    w.point(at);
    Times::take(&mut w, 60, |w, i| {
        if i < 2 {
            w.queue(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: i == 0, modifiers: egui::Modifiers::NONE });
        }
    })
    .say("starting to play");
    // Pictures on the way, outside the frames timed.
    Times::take(&mut w, 240, |w, i| {
        if i % 60 == 30 {
            w.shot(&format!("cut-scene-timed-{i}"));
        }
    })
    .say("playing");
    w.hit("Pause");
    w.frames(3);
    Times::take(&mut w, 120, |_, _| ()).say("paused");
    let p = w.app.sections.studio.panels.cutscenes.player.as_ref().expect("a player");
    println!("{} stand-ins, {} sounds", p.plan.guests.len(), p.plan.sounds.len());
}

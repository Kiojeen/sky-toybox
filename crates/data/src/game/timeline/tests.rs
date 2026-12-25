use super::*;
use glam::Vec3;
use crate::game::events::Made;
use crate::game::tgcl::{Fields, Object, Value};
use std::collections::BTreeMap;

fn node(class: &str, fields: &[(&str, Value)]) -> Object {
    Object { class: class.into(), fields: fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
}

fn f32s(v: &[f32]) -> Value {
    Value::Raw(v.iter().flat_map(|f| f.to_le_bytes()).collect())
}

fn flag(b: bool) -> Value {
    Value::Raw(vec![b as u8])
}

fn at(time: f32, object: u32) -> Fields {
    [("time".to_string(), f32s(&[time])), ("object".to_string(), Value::Ref(object))].into()
}

/// A key frame at `x` along the level's X axis, looking along -Z.
fn key(x: f32) -> Object {
    let m = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., x, 2., 3., 1.];
    node("CameraKeyFrame", &[("transform", f32s(&m)), ("fov", f32s(&[40.0])), ("lensPreset", Value::Raw(0u32.to_le_bytes().to_vec()))])
}

/// A timeline that cuts to a camera travelling between two key frames, then through a group and a
/// pause switches a mesh off and plays an emote, plays a sound, and sets off something unknown.
fn sample() -> Vec<Object> {
    vec![
        node(
            "Timeline",
            &[
                ("debugName", Value::Str("AP28_ShrineLightup".into())),
                ("duration", f32s(&[6.0])),
                ("timelinePreset", Value::Raw(vec![1])),
                ("beginFade", flag(true)),
                ("beginFadeDur", f32s(&[0.5])),
                ("beginFadeIn", f32s(&[1.0])),
                ("beginFadeOut", f32s(&[0.0])),
                ("beginFadeType", Value::Raw(vec![0])),
                ("timeNodes", Value::Array(vec![at(0.0, 1), at(1.0, 4), at(2.0, 8), at(3.0, 9), at(9.0, 8)])),
            ],
        ),
        node("SnapToCam", &[("cameras", Value::Refs(vec![2, 3])), ("duration", f32s(&[4.0])), ("fadeInDuration", f32s(&[1.0]))]),
        key(0.0),
        key(10.0),
        node("Clump", &[("data", Value::Refs(vec![5, 7]))]),
        node("Delay", &[("delay", f32s(&[0.5])), ("events", Value::Ref(6))]),
        node("Enable", &[("enable", flag(false)), ("objects", Value::Ref(10))]),
        node("AvatarPlayEmote", &[("name", Value::Str("wave".into())), ("level", Value::Raw(2u32.to_le_bytes().to_vec())), ("npc", Value::Ref(u32::MAX))]),
        node("PlaySound2D", &[("sound", Value::Str("ShrineLight".into())), ("volume", f32s(&[0.8]))]),
        node("SomethingElse", &[]),
        node("LevelMesh", &[]),
    ]
}

fn made() -> Made {
    Made { objects: [(10, vec![0])].into(), ..Default::default() }
}

#[test]
fn a_timeline_is_laid_out_flat_in_time() {
    let t = read(&sample(), &made()).remove(0);
    assert_eq!((t.name.as_str(), t.secs, t.cutscene), ("Shrine lightup (AP28)", 6.0, true));
    assert_eq!(t.fade_in, Some(Fade { down: 0.0, hold: 0.5, up: 1.0, white: false }));
    let kinds: Vec<(f32, &str)> = t
        .steps
        .iter()
        .map(|s| {
            let k = match &s.what {
                What::Camera(_) => "camera",
                What::Show { on: false, .. } => "hide",
                What::Emote { who: Who::Player, level: 2, .. } => "emote",
                What::Sound { .. } => "sound",
                What::Other(9) => "other",
                _ => "?",
            };
            (s.at, k)
        })
        .collect();
    // The sound set off again after the end is not part of it.
    assert_eq!(kinds, [(0.0, "camera"), (1.0, "emote"), (1.5, "hide"), (2.0, "sound"), (3.0, "other")]);
    assert_eq!(t.shown_at(1.2), []);
    assert_eq!(t.shown_at(2.0), [(0, false)]);
    let h = t.holds();
    assert_eq!((h.cameras, h.shown, h.emotes, h.sounds, h.other), (1, 1, 1, 1, 1));
    assert!(t.is_worth_watching());
}

#[test]
fn the_camera_blends_in_travels_and_hands_back() {
    let t = read(&sample(), &made()).remove(0);
    let shots = t.shots();
    assert_eq!(shots.len(), 1);
    assert_eq!((shots[0].start, shots[0].end), (0.0, 4.0));
    let c = |s: f32| t.camera_at(&shots, s, Vec3::ZERO);
    // Blending in from the player's camera over the first second.
    assert_eq!(c(0.0).unwrap().weight, 0.0);
    assert!(c(0.5).unwrap().weight > 0.3 && c(0.5).unwrap().weight < 0.7);
    let mid = c(2.0).unwrap();
    assert_eq!(mid.weight, 1.0);
    assert!((mid.pos.x - 5.0).abs() < 1e-4, "halfway between the key frames: {}", mid.pos);
    assert!((mid.look - Vec3::NEG_Z).length() < 1e-4 && (mid.fov - 40.0).abs() < 1e-4);
    assert!(c(4.5).is_none(), "the player's camera again");
}

#[test]
fn the_fade_covers_the_start() {
    let t = read(&sample(), &made()).remove(0);
    assert_eq!(t.fade_at(0.2), (1.0, false));
    assert!((t.fade_at(1.0).0 - 0.5).abs() < 1e-4);
    assert_eq!(t.fade_at(2.0).0, 0.0);
}

#[test]
fn chains_that_lead_back_end() {
    let mut nodes = sample();
    // The group sets itself off again, at once and after a pause.
    nodes[4] = node("Clump", &[("data", Value::Refs(vec![5, 7, 4]))]);
    nodes[6] = node("Enable", &[("enable", flag(true)), ("objects", Value::Refs(vec![10, 4]))]);
    let t = read(&nodes, &made()).remove(0);
    assert!(t.steps.len() < 64, "{} steps", t.steps.len());
    assert!(t.steps.iter().all(|s| s.at <= t.secs));
}

#[test]
fn bad_fields_are_left_out_not_trusted() {
    let mut nodes = sample();
    nodes[2] = node("CameraKeyFrame", &[("transform", f32s(&[f32::NAN; 16]))]);
    nodes[3] = node("CameraKeyFrame", &[("transform", Value::Raw(vec![1, 2, 3]))]);
    nodes[7] = node("AvatarPlayEmote", &[("name", Value::Raw(vec![0; 2]))]);
    nodes[0].fields.insert("timeNodes".into(), Value::Array(vec![at(0.0, 1), at(1.0, 4), at(-5.0, 99), at(f32::NAN, 8)]));
    let t = read(&nodes, &made()).remove(0);
    let What::Camera(c) = &t.steps[0].what else { panic!("a camera first: {:?}", t.steps) };
    assert!(c.keys.is_empty());
    assert!(t.shots().is_empty());
    assert!(t.steps.iter().any(|s| matches!(s.what, What::Other(7))), "an emote without a name is not understood");
}

/// Every timeline of every level reads, and most of what they do is understood. Prints the counts
/// `docs/timelines.md` gives.
#[test]
fn the_games_timelines_read() {
    let Some(root) = crate::testing::game_root("the_games_timelines_read") else { return };
    let install = crate::game::install::GameInstall::open(&root).expect("install opens");
    let (mut timelines, mut worth, mut cutscenes, mut steps, mut known) = (0, 0, 0, 0, 0);
    let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut other: BTreeMap<String, usize> = BTreeMap::new();
    let (mut emotes, mut players, mut keys, mut shots) = (0, 0, 0, 0);
    let mut levels = 0;
    for info in &install.levels {
        let data = crate::files::read(info.dir.join("Objects.level.bin")).expect("reads");
        let objects = crate::game::tgcl::parse(&data).expect("parses");
        let level = crate::game::level::Level::from_objects(info.clone(), &objects);
        levels += usize::from(!level.timelines.is_empty());
        for t in &level.timelines {
            timelines += 1;
            worth += usize::from(t.is_worth_watching());
            cutscenes += usize::from(t.cutscene);
            shots += t.shots().len();
            for s in &t.steps {
                steps += 1;
                known += usize::from(s.what.is_known());
                players += usize::from(s.what.by_player());
                let k = match &s.what {
                    What::Camera(c) => {
                        keys += c.keys.len();
                        "camera"
                    }
                    What::Show { .. } => "show",
                    What::Light { .. } => "light",
                    What::Emote { .. } => {
                        emotes += 1;
                        "emote"
                    }
                    What::Anim { .. } => "anim",
                    What::Stance { .. } => "stance",
                    What::Move { .. } => "move",
                    What::Turn { .. } => "turn",
                    What::Carry { .. } => "carry",
                    What::Rail { .. } => "rail",
                    What::Sound { .. } => "sound",
                    What::Text(_) => "text",
                    What::Dress { .. } => "dress",
                    What::Appear { .. } => "appear",
                    What::Switch { .. } => "switch",
                    What::Other(n) => {
                        let o = &objects[*n];
                        let placed = o.fields.contains_key("transform") || o.fields.contains_key("pos");
                        *other.entry(format!("{}{}", o.class, if placed { "*" } else { "" })).or_default() += 1;
                        "other"
                    }
                };
                *kinds.entry(k).or_default() += 1;
            }
        }
    }
    let mut other: Vec<(String, usize)> = other.into_iter().collect();
    other.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    eprintln!("{timelines} timelines in {levels} levels, {cutscenes} cut scenes, {worth} with something to see");
    eprintln!("{steps} steps, {known} understood, {players} by the player, {emotes} emotes, {shots} shots of {keys} key frames");
    eprintln!("by kind: {kinds:?}");
    eprintln!("not understood: {:?}", &other[..other.len().min(150)]);
    assert!(timelines > 3000, "{timelines} timelines");
    assert!(worth * 2 > timelines, "{worth} of {timelines} have something to see");
    assert!(known * 10 > steps * 6, "{known} of {steps} steps understood");
    assert!(shots > 3000 && keys > 3000, "{shots} shots, {keys} key frames");
}

fn word(class: &str, fields: &[(&str, Value)]) -> Words {
    let objects = vec![
        node("Timeline", &[("duration", f32s(&[10.0])), ("timeNodes", Value::Array(vec![at(1.0, 1)]))]),
        node(class, fields),
        node("Npc", &[("defName", Value::Str("bow".into()))]),
        node("Marker", &[("pos", f32s(&[1.0, 2.0, 3.0, 1.0]))]),
    ];
    match read(&objects, &Made::default()).remove(0).steps.remove(0).what {
        What::Text(w) => w,
        other => panic!("{other:?}"),
    }
}

#[test]
fn words_are_shown_as_the_game_shows_them() {
    // A spirit says something in a bubble kept on the screen.
    let chat = word("Npc_Chat", &[("message", Value::Str("hello_key".into())), ("npc", Value::Ref(2)), ("chatType", Value::Raw(2u32.to_le_bytes().to_vec())), ("displayTime", f32s(&[6.0]))]);
    assert_eq!(chat.look, Look::Bubble { clamp: true });
    assert_eq!(chat.who, Some(Who::Npc { node: 2, def: "bow".into() }));
    assert_eq!(chat.secs, 6.0);
    // The same as a subtitle.
    let sub = word("Npc_Chat", &[("message", Value::Str("k".into())), ("chatType", Value::Raw(1u32.to_le_bytes().to_vec()))]);
    assert_eq!((sub.look, sub.who), (Look::Subtitle, None));
    // A hint, and a hint as a subtitle.
    let hint = word("DialogHintTimed", &[("text", Value::Str("k".into())), ("lifeTime", f32s(&[10.0]))]);
    assert_eq!((hint.look, hint.secs), (Look::Hint, 10.0));
    assert_eq!(word("DialogHintTimed", &[("text", Value::Str("k".into())), ("hintType", Value::Raw(2u32.to_le_bytes().to_vec()))]).look, Look::Subtitle);
    // A title card is one step of two lines.
    let title = word("DisplayTitleCard", &[("mainTitle", Value::Str("name_dawn".into())), ("subTitle", Value::Str("intro_dawn_01".into()))]);
    assert_eq!((title.look, title.key.as_str(), title.second.as_deref()), (Look::Title, "name_dawn", Some("intro_dawn_01")));
    assert!(title.secs > title.fade_in + title.fade_out);
    // Text placed low on the screen, white on a dark ground, two seconds between its fades.
    let placed = word(
        "DisplayText",
        &[
            ("text", Value::Str("home_intro_02".into())),
            ("y", f32s(&[-1.0])),
            ("scale", f32s(&[0.07])),
            ("background", flag(true)),
            ("shadow", flag(true)),
            ("fadeInTime", f32s(&[2.0])),
            ("fadeOutTime", f32s(&[5.0])),
            ("duration", f32s(&[2.0])),
            ("hAlign", Value::Raw(1u32.to_le_bytes().to_vec())),
            ("vAlign", Value::Raw(0u32.to_le_bytes().to_vec())),
        ],
    );
    let Look::Placed(p) = &placed.look else { panic!("{:?}", placed.look) };
    assert_eq!((p.at, p.align, p.ground, p.size), (Anchor::Screen([0.0, -1.0]), [0, -1], true, 0.07));
    assert_eq!((placed.fade_in, placed.fade_out, placed.secs), (2.0, 5.0, 9.0));
    // In points with `usePixelSizeFont`, and in the level at a marker.
    let world = word("DisplayText", &[("text", Value::Str("k".into())), ("worldSpace", flag(true)), ("worldSpaceAnchor", Value::Ref(3)), ("usePixelSizeFont", flag(true)), ("scale", f32s(&[18.0]))]);
    let Look::Placed(p) = &world.look else { panic!() };
    assert_eq!(p.at, Anchor::Level(Vec3::new(1.0, 2.0, 3.0)));
    assert!((p.size - 0.05).abs() < 1e-6, "{}", p.size);
    // `DisplayTextStandard` typed out at the foot of the screen, and as a title card.
    let typed = word("DisplayTextStandard", &[("text", Value::Str("k".into())), ("posType", Value::Raw(vec![2])), ("style", Value::Raw(vec![2])), ("duration", f32s(&[7.0]))]);
    assert_eq!((typed.look, typed.typed, typed.secs), (Look::Subtitle, true, 7.0));
    assert_eq!(word("DisplayTextStandard", &[("text", Value::Str("k".into())), ("style", Value::Raw(vec![4]))]).look, Look::Title);
}

#[test]
fn characters_are_made_into_someone() {
    let objects = vec![
        node("Timeline", &[("duration", f32s(&[5.0])), ("timeNodes", Value::Array(vec![at(0.0, 1), at(2.0, 4)]))]),
        node("Npc_SetDef", &[("defName", Value::Str("questap22".into())), ("npc", Value::Ref(2))]),
        node("Npc", &[("defName", Value::Str("season_03".into())), ("transform", f32s(&Mat4::IDENTITY.to_cols_array()))]),
        node("Npc_SetDef", &[("defName", Value::Str("questap23".into())), ("npcs", Value::Ref(5))]),
        node("Npc_Hide", &[("npcs", Value::Ref(5))]),
        node("Clump", &[("data", Value::Refs(vec![2]))]),
    ];
    let t = read(&objects, &Made::default()).remove(0);
    let who = Who::Npc { node: 2, def: "season_03".into() };
    assert_eq!(t.steps[0].what, What::Dress { who: who.clone(), def: "questap22".into() });
    assert_eq!(t.steps[1].what, What::Appear { who, on: false });
    let c = characters(&objects);
    assert_eq!(c[0].defs, ["questap22", "questap23"], "every name the level gives it, once");
}

/// Sampled at 30 frames a second, the camera never leaps inside one shot: a leap is only allowed
/// where the game cuts, from one shot to another. A leap is a frame that moves or turns the view
/// several times as far as the frames on either side of it; a camera that drifts fast moves far in
/// every frame and is smooth.
#[test]
fn the_games_cameras_glide_within_a_shot() {
    let Some(root) = crate::testing::game_root("the_games_cameras_glide_within_a_shot") else { return };
    let install = crate::game::install::GameInstall::open(&root).expect("install opens");
    let (mut frames, mut fast) = (0usize, 0usize);
    let mut leaps: Vec<String> = Vec::new();
    for info in &install.levels {
        let data = crate::files::read(info.dir.join("Objects.level.bin")).expect("reads");
        let objects = crate::game::tgcl::parse(&data).expect("parses");
        let level = crate::game::level::Level::from_objects(info.clone(), &objects);
        for t in &level.timelines {
            let shots = t.shots();
            // The shot on top, or the one blending back out to the player's camera.
            let shot_at = |at: f32| {
                shots.iter().rposition(|s| s.start <= at && at < s.end).or_else(|| (0..shots.len()).filter(|&i| shots[i].end <= at).max_by(|&a, &b| shots[a].end.total_cmp(&shots[b].end)))
            };
            let n = (((t.secs + 3.0) * 30.0).ceil() as usize).min(30 * 600);
            let mut run: Vec<(f32, CameraAt)> = Vec::new();
            let mut was = None;
            for f in 0..=n {
                let at = f as f32 / 30.0;
                let now = if f < n { t.camera_at(&shots, at, Vec3::ZERO).map(|c| (shot_at(at), c)) } else { None };
                if now.as_ref().map(|n| n.0) != was || now.is_none() {
                    // A run of frames of one shot ends: look for a frame unlike its neighbours.
                    let steps: Vec<(f32, f32)> = run.windows(2).map(|w| (w[0].1.pos.distance(w[1].1.pos), w[0].1.look.dot(w[1].1.look).clamp(-1.0, 1.0).acos().to_degrees())).collect();
                    frames += steps.len();
                    fast += steps.iter().filter(|s| s.0 > 3.0).count();
                    // The first frame after a cut is part of the cut.
                    for i in 1..steps.len() {
                        let near = |k: usize| [i.checked_sub(1), Some(i + 1)].into_iter().flatten().filter_map(|j| steps.get(j)).map(|s| if k == 0 { s.0 } else { s.1 }).fold(0.0f32, f32::max);
                        let (step, turn) = steps[i];
                        if (step > 0.5 && step > 4.0 * near(0)) || (turn > 5.0 && turn > 4.0 * near(1)) {
                            leaps.push(format!("{} '{}' at {:.2} s: {step:.2} m, {turn:.1} deg", info.id, t.name, run[i].0));
                        }
                    }
                    run.clear();
                }
                was = now.as_ref().map(|n| n.0);
                if let Some((_, c)) = now {
                    run.push((at, c));
                }
            }
        }
    }
    eprintln!("{frames} frames inside shots, {fast} of them faster than 90 m/s, {} leaps", leaps.len());
    for l in leaps.iter().take(40) {
        eprintln!("  {l}");
    }
    assert!(frames > 100_000, "{frames} frames");
    assert!(leaps.is_empty(), "the camera leaps inside a shot {} times", leaps.len());
}

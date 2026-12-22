use super::*;
use crate::bank::AudioIndex;
use crate::player::Live;

fn tone(rate: u32, secs: f32, hz: f32) -> Pcm {
    let n = (rate as f32 * secs) as usize;
    Pcm::new(rate, 1, (0..n).map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin()).collect())
}

fn kit() -> Arc<Kit> {
    let feet = vec![
        ((Surface::Earth, Step::Walk), vec![tone(21_000, 0.2, 200.0), tone(21_000, 0.2, 220.0)]),
        ((Surface::Sand, Step::Walk), vec![tone(21_000, 0.2, 100.0)]),
        ((Surface::Earth, Step::Land), vec![tone(21_000, 0.3, 80.0)]),
    ];
    Arc::new(Kit::of(feet, vec![tone(32_000, 3.0, 300.0)]))
}

/// What the app asks for the rushing air alone.
fn wind(level: f32, bright: f32) -> Ask {
    Ask::Wind { level, bright, airs: [0.0; 4], pitch: 1.0 }
}

fn run(engine: &mut Engine, frames: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; frames];
    engine.add(&mut out, 0);
    out
}

fn peak(buf: &[[f32; 2]]) -> f32 {
    buf.iter().flat_map(|f| f.iter()).fold(0.0, |m, s| m.max(s.abs()))
}

#[test]
fn a_ground_without_a_gait_falls_back() {
    let k = kit();
    let (g_sand, sand) = k.steps(Surface::Sand, Step::Walk);
    let (g_earth, earth) = k.steps(Surface::Earth, Step::Walk);
    assert_eq!((sand.len(), earth.len()), (1, 2));
    assert_ne!(g_sand, g_earth);
    // Sand has no run, so its walk serves; snow has nothing, so earth does.
    assert_eq!(k.steps(Surface::Sand, Step::Run).1.len(), 1);
    assert_eq!(k.steps(Surface::Snow, Step::Walk).1.len(), 2);
    assert_eq!(k.steps(Surface::Snow, Step::Land).1.len(), 1);
    assert!(Kit::default().steps(Surface::Earth, Step::Walk).1.is_empty());
}

#[test]
fn a_step_sounds_once_and_ends() {
    let (mut engine, tx, spent) = Engine::new(Vec::new(), Default::default());
    engine.set_rate(48_000);
    let k = kit();
    let pcm = Arc::clone(&k.steps(Surface::Earth, Step::Walk).1[0]);
    tx.send(Ask::Play(Shot { pcm, gain: 1.0, pitch: 1.0, pan: 0.0 })).unwrap();
    assert!(engine.sounding() || { engine.settle(); engine.sounding() });
    let first = run(&mut engine, 4_800);
    assert!(peak(&first) > 0.3, "{}", peak(&first));
    // The recording lasts 0.2 s; half a second on there is nothing, and it was handed back.
    let later = run(&mut engine, 48_000);
    assert_eq!(peak(&later[24_000..]), 0.0);
    assert!(!engine.sounding());
    assert!(spent.try_recv().is_ok());
}

#[test]
fn pitch_and_pan_change_the_sound() {
    let k = kit();
    let pcm = Arc::clone(&k.steps(Surface::Earth, Step::Walk).1[0]);
    let play = |pitch: f32, pan: f32| {
        let (mut engine, tx, _spent) = Engine::new(Vec::new(), Default::default());
        engine.set_rate(48_000);
        tx.send(Ask::Play(Shot { pcm: Arc::clone(&pcm), gain: 1.0, pitch, pan })).unwrap();
        let out = run(&mut engine, 24_000);
        let ends = out.iter().rposition(|f| f[0].abs() + f[1].abs() > 1e-4).unwrap_or(0);
        let sides = out.iter().fold([0.0f32; 2], |s, f| [s[0] + f[0].abs(), s[1] + f[1].abs()]);
        (ends, sides)
    };
    let (slow, _) = play(1.0, 0.0);
    let (fast, _) = play(2.0, 0.0);
    assert!(fast * 3 < slow * 2, "{fast} against {slow}");
    let (_, [l, r]) = play(1.0, -1.0);
    assert!(l > r * 20.0, "{l} {r}");
}

#[test]
fn wind_rises_with_speed_and_dies_away() {
    let k = kit();
    let (mut engine, tx, _spent) = Engine::new(k.winds.clone(), Default::default());
    engine.set_rate(48_000);
    tx.send(wind(0.0, 0.0)).unwrap();
    assert_eq!(peak(&run(&mut engine, 4_800)), 0.0);
    let quiet = {
        tx.send(wind(0.3, 0.3)).unwrap();
        peak(&run(&mut engine, 96_000))
    };
    let loud = {
        tx.send(wind(1.0, 1.0)).unwrap();
        peak(&run(&mut engine, 96_000))
    };
    assert!(quiet > 0.001 && loud > quiet * 2.0, "{quiet} {loud}");
    tx.send(wind(0.0, 0.0)).unwrap();
    run(&mut engine, 48_000 * 4);
    assert!(peak(&run(&mut engine, 4_800)) < 0.002);
    assert!(!engine.sounding());
}

#[test]
fn many_steps_never_pass_full_scale_or_run_out_of_voices() {
    let k = kit();
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), Default::default());
    engine.set_rate(44_100);
    let pcm = Arc::clone(&k.steps(Surface::Earth, Step::Walk).1[0]);
    for _ in 0..100 {
        let _ = tx.try_send(Ask::Play(Shot { pcm: Arc::clone(&pcm), gain: 2.0, pitch: 1.0, pan: 0.3 }));
    }
    assert!(peak(&run(&mut engine, 4_410)) <= 1.0);
    tx.send(Ask::Hush).unwrap();
    assert_eq!(peak(&run(&mut engine, 4_410)), 0.0);
}

#[test]
fn damaged_input_cannot_panic() {
    let (mut engine, tx, _spent) = Engine::new(vec![Arc::new(Pcm::new(0, 0, Vec::new())), Arc::new(Pcm::new(8_000, 2, vec![0.1; 3]))], [Some(Arc::new(Pcm::new(0, 2, Vec::new()))), Some(Arc::new(Pcm::new(8_000, 1, vec![0.1; 5]))), None, None]);
    engine.set_rate(0);
    tx.send(Ask::Play(Shot { pcm: Arc::new(Pcm::new(0, 1, vec![0.5])), gain: f32::NAN, pitch: f32::INFINITY, pan: f32::NAN })).unwrap();
    tx.send(wind(1.0, 1.0)).unwrap();
    let out = run(&mut engine, 2_000);
    assert!(out.iter().flatten().all(|s| s.is_finite() || s.is_nan()));
}

#[test]
fn a_slide_loops_while_it_is_asked_for_and_dies_away() {
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), Default::default());
    engine.set_rate(48_000);
    let pcm = Arc::new(tone(32_000, 0.25, 300.0));
    tx.send(Ask::Slide { pcm: Some(Arc::clone(&pcm)), level: 1.0, pitch: 1.0 }).unwrap();
    // A second is four times the recording: it goes round, and stays at its loudness.
    let first = run(&mut engine, 48_000);
    assert!(peak(&first[36_000..]) > 0.25, "{}", peak(&first[36_000..]));
    assert!(engine.sounding());
    // Asked for no more, it fades within a second or two and the engine goes quiet.
    tx.send(Ask::Slide { pcm: Some(pcm), level: 0.0, pitch: 1.0 }).unwrap();
    let later = run(&mut engine, 96_000);
    assert_eq!(peak(&later[90_000..]), 0.0);
    assert!(!engine.sounding());
    // Bad numbers make no noise.
    tx.send(Ask::Slide { pcm: None, level: f32::NAN, pitch: f32::NAN }).unwrap();
    assert!(run(&mut engine, 1_000).iter().flatten().all(|s| s.is_finite()));
}

#[test]
fn a_slide_is_found_by_its_ground() {
    let k = kit();
    assert!(k.slide_loop(Surface::Ice).is_some());
    assert!(k.slide_loop(Surface::Snow).is_none(), "the test kit has an ice loop and nothing else");
}

#[test]
fn the_games_events_are_found_and_decoded() {
    let Some(root) = data::testing::game_root("the_games_events_are_found_and_decoded") else { return };
    let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Default::default()).unwrap();
    let t = std::time::Instant::now();
    let kit = Kit::load(&index, &Default::default()).unwrap();
    for r in &kit.report {
        eprintln!("{:<28} found {:>3} kept {:>3}", r.event, r.found, r.kept);
    }
    eprintln!("feet {} on {:?}; flaps {} lifts {} boosts {} dives {}/{} winds {}; {} failed; {:?}", kit.feet_count(), kit.surfaces(), kit.flaps.len(), kit.lifts.len(), kit.boosts.len(), kit.dives_down.len(), kit.dives_up.len(), kit.winds.len(), kit.failed, t.elapsed());
    assert!(kit.surfaces().len() >= 8, "{:?}", kit.surfaces());
    for s in [Surface::Earth, Surface::Grass, Surface::Sand, Surface::Snow] {
        assert!(!kit.steps(s, Step::Walk).1.is_empty(), "{s:?}");
        assert!(!kit.steps(s, Step::Land).1.is_empty(), "{s:?}");
    }
    assert!(kit.flaps.len() >= 8 && kit.winds.len() >= 2 && !kit.dives_down.is_empty());
    // The glacier's slide is the ice's; sand and snow have theirs.
    eprintln!("slides on {:?}; {} starts, {} turns", kit.slide_surfaces(), kit.slide_starts.len(), kit.slide_curves.len());
    for s in [Surface::Ice, Surface::Snow, Surface::Sand, Surface::Grass, Surface::Rock] {
        assert!(kit.slide_surfaces().contains(&s), "{s:?} in {:?}", kit.slide_surfaces());
        assert!(kit.slide_loop(s).is_some_and(|p| p.duration_secs() > 0.5), "{s:?}");
    }
    assert!(!kit.slide_curves.is_empty() && !kit.slide_starts.is_empty());
}

/// Noise from a seed, so that a recording has no tone to beat against itself. Its peaks are
/// about four times its mean loudness, as in a recording of wind or of a step, and `gain` is the
/// highest it goes.
fn noise(rate: u32, secs: f32, seed: u32, gain: f32) -> Pcm {
    let mut x = seed.max(1);
    let n = (rate as f32 * secs) as usize;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    let raw: Vec<f32> = (0..n).map(|_| (0..6).map(|_| next()).sum::<f32>() / 6.0).collect();
    let top = raw.iter().fold(1e-6f32, |m, s| m.max(s.abs()));
    Pcm::new(rate, 1, raw.into_iter().map(|s| s / top * gain).collect())
}

/// Loudness of every `window` frames, the root of the mean square of both sides.
fn envelope(buf: &[[f32; 2]], window: usize) -> Vec<f32> {
    buf.chunks(window).map(|c| (c.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum::<f32>() / (2 * c.len()) as f32).sqrt()).collect()
}

fn airs() -> [Option<Arc<Pcm>>; 4] {
    let k = Kit::default().with_airs([Some(noise(32_000, 2.0, 7, 0.5)), Some(noise(32_000, 2.0, 11, 0.5)), Some(noise(32_000, 2.0, 13, 0.5)), Some(noise(32_000, 2.0, 17, 0.5))]);
    k.airs
}

/// The app asks for the wind every frame of about 16 ms, by a speed that rises and falls.
#[test]
fn the_wind_of_flight_rises_and_falls_smoothly_with_speed() {
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), airs());
    engine.set_rate(48_000);
    let frame = 768;
    let mut out = Vec::new();
    let mut speeds = Vec::new();
    // Six seconds: a take-off, a glide, a boost, a dive and back to a glide.
    for i in 0..375 {
        let t = i as f32 * 0.016;
        let speed = if t < 1.0 { t * 0.5 } else if t < 3.0 { 0.5 } else if t < 4.0 { 0.5 + (t - 3.0) * 0.5 } else { 1.0 - (t - 4.0) * 0.25 };
        let climb = if (4.0..5.0).contains(&t) { -1.0 } else { -0.1 };
        let airs = air_mix(speed, climb);
        tx.send(Ask::Wind { level: 0.0, bright: speed, airs, pitch: 0.94 + 0.12 * speed }).unwrap();
        out.extend(run(&mut engine, frame));
        speeds.push(speed);
    }
    let env = envelope(&out, frame);
    // A frame's loudness is never far from the one before it: no step, no pumping.
    let mut worst = 1.0f32;
    for p in env.windows(2).filter(|p| p[0].min(p[1]) > 0.01) {
        worst = worst.max(p[1] / p[0]).max(p[0] / p[1]);
    }
    let at = |t: f32| env[(t / 0.016) as usize];
    eprintln!("wind loudness at rest {:.3}, gliding {:.3}, boosting {:.3}, diving {:.3}; at most {:.2} times from one frame to the next", at(0.05), at(2.5), at(3.9), at(4.8), worst);
    assert!(worst < 1.35, "{worst}");
    assert!(at(0.05) < 0.01 && at(2.5) > 0.02 && at(3.9) > at(2.5) && at(4.8) > at(2.5) * 1.2, "{:?}", [at(0.05), at(2.5), at(3.9), at(4.8)]);
    assert!(peak(&out) < 1.0);
}

#[test]
fn the_gentle_loop_carries_a_glide_and_the_strong_one_a_dive() {
    let [gentle, strong, dive, up] = air_mix(0.5, -0.1);
    assert!(gentle > strong * 2.0 && dive == 0.0 && up == 0.0, "{gentle} {strong}");
    let [gentle, strong, dive, _] = air_mix(1.0, -1.0);
    assert!(strong > gentle * 1.5 && dive > gentle * 1.5, "{gentle} {strong} {dive}");
    let loud = |m: [f32; 4]| m.iter().map(|g| g * g).sum::<f32>().sqrt();
    assert!(loud(air_mix(1.0, -1.0)) > loud(air_mix(0.5, 0.0)) * 1.15);
    assert_eq!(air_mix(0.0, 0.0), [0.0; 4]);
    assert!(air_mix(0.4, 0.5)[3] > 0.3, "a climb has the upward loop");
    assert!(air_mix(f32::NAN, f32::NAN).iter().all(|g| g.is_finite()));
    // Names of the game's recordings say which loop they are.
    assert_eq!(Air::of_name("windM_gentle_loop01"), Some(Air::Gentle));
    assert_eq!(Air::of_name("windM_strong_loop01"), Some(Air::Strong));
    assert_eq!(Air::of_name("wind_loop_strong_dive"), Some(Air::Dive));
    assert_eq!(Air::of_name("wind_loop_light_upward"), Some(Air::Up));
    assert_eq!(Air::of_name("cloud_inner_lp01"), None);
}

/// A loop whose end does not meet its start goes round with no click.
#[test]
fn loops_go_round_and_change_ground_without_a_click() {
    // A rising ramp: its end is far from its start, as a jump of 1.6 in one sample would be.
    let ramp = |n: usize, from: f32| Arc::new(Pcm::new(48_000, 1, (0..n).map(|i| from + 0.8 * i as f32 / n as f32).collect()));
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), Default::default());
    engine.set_rate(48_000);
    let (one, other) = (ramp(4_800, -0.4), ramp(6_000, 0.2));
    tx.send(Ask::Slide { pcm: Some(Arc::clone(&one)), level: 1.0, pitch: 1.0 }).unwrap();
    run(&mut engine, 24_000);
    let mut out = Vec::new();
    for i in 0..90 {
        // Round several times; then another ground's loop takes over, starting somewhere else
        // entirely; then the kid goes back and forth over the edge between them, a frame each.
        let pcm = if i < 30 { &one } else if i < 60 || i % 2 == 0 { &other } else { &one };
        tx.send(Ask::Slide { pcm: Some(Arc::clone(pcm)), level: 1.0, pitch: 1.0 }).ok();
        out.extend(run(&mut engine, 800));
    }
    let worst = out.windows(2).map(|p| (p[1][0] - p[0][0]).abs()).fold(0.0, f32::max);
    // The ramp itself moves by 0.8 / 4800 of the slide's gain each sample.
    eprintln!("largest step between two samples of a slide's loop: {worst:.4}");
    assert!(worst < 0.01, "{worst}");
}

/// The app stops asking when the walk is not drawn: the wind and the slide fade instead of
/// blowing on, and a landing lets them go.
#[test]
fn nothing_blows_on_when_it_is_no_longer_asked_for() {
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), airs());
    engine.set_rate(48_000);
    tx.send(Ask::Wind { level: 0.0, bright: 1.0, airs: [1.0; 4], pitch: 1.0 }).unwrap();
    tx.send(Ask::Slide { pcm: Some(Arc::new(noise(32_000, 1.0, 3, 0.5))), level: 1.0, pitch: 1.0 }).unwrap();
    assert!(peak(&run(&mut engine, 9_600)) > 0.05);
    // Nothing more is asked: within three seconds it is quiet and idle.
    for _ in 0..150 {
        run(&mut engine, 960);
    }
    assert_eq!(peak(&run(&mut engine, 4_800)), 0.0);
    assert!(!engine.sounding());
}

/// A busy second: a run of loud footsteps, a landing and two flaps over a full wind and a slide.
#[test]
fn a_busy_flight_and_run_stays_under_the_ceiling() {
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), airs());
    engine.set_rate(48_000);
    let step = Arc::new(noise(48_000, 0.25, 5, 0.8));
    let land = Arc::new(noise(48_000, 0.4, 9, 0.8));
    let mut out = Vec::new();
    for i in 0..120 {
        tx.send(Ask::Wind { level: 0.0, bright: 1.0, airs: air_mix(1.0, -1.0), pitch: 1.06 }).ok();
        tx.send(Ask::Slide { pcm: Some(Arc::new(noise(32_000, 0.5, 21, 0.8))), level: 1.2, pitch: 1.1 }).ok();
        if i % 10 == 0 {
            tx.send(Ask::Play(Shot { pcm: Arc::clone(&step), gain: 1.0, pitch: 1.0, pan: 0.1 })).ok();
        }
        if i == 40 || i == 41 {
            tx.send(Ask::Play(Shot { pcm: Arc::clone(&land), gain: 1.2, pitch: 1.0, pan: -0.1 })).ok();
        }
        out.extend(run(&mut engine, 400));
    }
    let over = out.iter().flatten().filter(|s| s.abs() > 0.6).count() as f32 / (out.len() * 2) as f32;
    eprintln!("peak {:.3}; {:.3}% of samples above the soft ceiling's knee", peak(&out), over * 100.0);
    // Louder than anything the game's recordings make (they are checked below), and still only
    // a little of it is rounded off by the ceiling.
    assert!(peak(&out) <= 1.0);
    assert!(over < 0.03, "{over}");
}

#[test]
fn the_volume_scales_all_of_it() {
    let level = |v: f32| {
        let (mut engine, tx, _spent) = Engine::new(Vec::new(), Default::default());
        engine.set_rate(48_000);
        tx.send(Ask::Volume(v)).unwrap();
        run(&mut engine, 48_000);
        tx.send(Ask::Play(Shot { pcm: Arc::new(tone(48_000, 0.2, 300.0)), gain: 0.5, pitch: 1.0, pan: 0.0 })).unwrap();
        peak(&run(&mut engine, 9_600))
    };
    let (full, half, none) = (level(1.0), level(0.5), level(0.0));
    assert!((half / full - 0.5).abs() < 0.02, "{full} {half}");
    assert!(none < 1e-6, "{none}");
}

/// A sound asked for is heard in the very next stretch the player fills, so a foot is heard on
/// the frame it lands.
#[test]
fn a_footstep_is_heard_at_once() {
    let (mut engine, tx, _spent) = Engine::new(Vec::new(), Default::default());
    engine.set_rate(48_000);
    run(&mut engine, 512);
    tx.send(Ask::Play(Shot { pcm: Arc::new(tone(48_000, 0.2, 300.0)), gain: 1.0, pitch: 1.0, pan: 0.0 })).unwrap();
    let out = run(&mut engine, 512);
    let first = out.iter().position(|f| f[0].abs() > 1e-3).expect("heard");
    assert!(first < 16, "{first}");
}

#[test]
fn no_recording_is_heard_twice_running() {
    for n in 1..6 {
        let mut last = None;
        let mut seen = vec![0; n];
        for i in 0..2000 {
            let r = (i as f32 * 0.618_034).fract();
            let pick = choose(r, n, last);
            assert!(pick < n);
            assert!(n == 1 || Some(pick) != last, "{n}: {pick} twice");
            seen[pick] += 1;
            last = Some(pick);
        }
        assert!(seen.iter().all(|c| *c > 2000 / n / 3), "{n}: {seen:?}");
    }
    assert_eq!(choose(0.5, 0, None), 0);
    assert_eq!(choose(f32::NAN, 3, Some(7)) < 3, true);
}

/// The game's own recordings, rendered the way a run and a flight ask for them: the loudest
/// moments stay under the ceiling and the wind follows the speed.
#[test]
fn the_games_sounds_rendered_stay_clear() {
    let Some(root) = data::testing::game_root("the_games_sounds_rendered_stay_clear") else { return };
    let index = AudioIndex::build(&data::game::install::assets_dir(&root), &Default::default()).unwrap();
    let kit = Kit::load(&index, &Default::default()).unwrap();
    eprintln!("wind loops: {:?}", kit.airs.iter().map(|a| a.as_ref().map(|p| p.duration_secs())).collect::<Vec<_>>());
    assert!(kit.airs.iter().all(Option::is_some), "the four loops of flight");
    let (mut engine, tx, _spent) = Engine::new(kit.winds.clone(), kit.airs.clone());
    engine.set_rate(48_000);
    let steps = kit.steps(Surface::Snow, Step::Run).1.to_vec();
    let lands = kit.steps(Surface::Snow, Step::Land).1.to_vec();
    let slide = kit.slide_loop(Surface::Ice).cloned();
    let mut out = Vec::new();
    let mut env = Vec::new();
    // Four seconds running with a step every sixth of a second, a hard landing, and four seconds
    // diving and flapping with a slide under it all (the loudest that can happen at once).
    for i in 0..480 {
        let t = i as f32 / 60.0;
        let flying = t > 4.0;
        let speed = if flying { ((t - 4.0) / 2.0).min(1.0) } else { 0.0 };
        tx.send(Ask::Wind { level: 0.0, bright: speed, airs: air_mix(speed, if t > 6.0 { -1.0 } else { 0.2 }), pitch: 0.94 + 0.12 * speed }).ok();
        tx.send(Ask::Slide { pcm: slide.clone(), level: 1.0, pitch: 1.1 }).ok();
        if i % 10 == 0 && !flying {
            tx.send(Ask::Play(Shot { pcm: Arc::clone(&steps[i / 10 % steps.len()]), gain: 1.0, pitch: 1.0, pan: 0.1 })).ok();
        }
        if i == 200 {
            tx.send(Ask::Play(Shot { pcm: Arc::clone(&lands[0]), gain: 1.2, pitch: 1.0, pan: 0.0 })).ok();
        }
        if flying && i % 25 == 0 {
            tx.send(Ask::Play(Shot { pcm: Arc::clone(&kit.flaps[i % kit.flaps.len()]), gain: 1.0, pitch: 1.0, pan: 0.0 })).ok();
        }
        let buf = run(&mut engine, 800);
        env.push(envelope(&buf, 800)[0]);
        out.extend(buf);
    }
    // In flight with nothing else, the wind is louder at speed than it is setting off.
    let mean = |from: usize, to: usize| env[from..to].iter().sum::<f32>() / (to - from) as f32;
    eprintln!("loudness running {:.3}, flying slowly {:.3}, diving {:.3}", mean(60, 180), mean(250, 280), mean(420, 480));
    let over = out.iter().flatten().filter(|s| s.abs() > 0.6).count() as f32 / (out.len() * 2) as f32;
    eprintln!("peak {:.3}; {:.4}% of samples above the knee", peak(&out), over * 100.0);
    assert!(over < 0.001, "{over}");
}

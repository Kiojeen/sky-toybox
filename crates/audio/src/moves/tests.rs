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
    let (mut engine, tx, spent) = Engine::new(Vec::new());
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
        let (mut engine, tx, _spent) = Engine::new(Vec::new());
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
    let (mut engine, tx, _spent) = Engine::new(k.winds.clone());
    engine.set_rate(48_000);
    tx.send(Ask::Wind { level: 0.0, bright: 0.0 }).unwrap();
    assert_eq!(peak(&run(&mut engine, 4_800)), 0.0);
    let quiet = {
        tx.send(Ask::Wind { level: 0.3, bright: 0.3 }).unwrap();
        peak(&run(&mut engine, 96_000))
    };
    let loud = {
        tx.send(Ask::Wind { level: 1.0, bright: 1.0 }).unwrap();
        peak(&run(&mut engine, 96_000))
    };
    assert!(quiet > 0.001 && loud > quiet * 2.0, "{quiet} {loud}");
    tx.send(Ask::Wind { level: 0.0, bright: 0.0 }).unwrap();
    run(&mut engine, 48_000 * 4);
    assert!(peak(&run(&mut engine, 4_800)) < 0.002);
    assert!(!engine.sounding());
}

#[test]
fn many_steps_never_pass_full_scale_or_run_out_of_voices() {
    let k = kit();
    let (mut engine, tx, _spent) = Engine::new(Vec::new());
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
    let (mut engine, tx, _spent) = Engine::new(vec![Arc::new(Pcm::new(0, 0, Vec::new())), Arc::new(Pcm::new(8_000, 2, vec![0.1; 3]))]);
    engine.set_rate(0);
    tx.send(Ask::Play(Shot { pcm: Arc::new(Pcm::new(0, 1, vec![0.5])), gain: f32::NAN, pitch: f32::INFINITY, pan: f32::NAN })).unwrap();
    tx.send(Ask::Wind { level: 1.0, bright: 1.0 }).unwrap();
    let out = run(&mut engine, 2_000);
    assert!(out.iter().flatten().all(|s| s.is_finite() || s.is_nan()));
}

#[test]
fn a_slide_loops_while_it_is_asked_for_and_dies_away() {
    let (mut engine, tx, _spent) = Engine::new(Vec::new());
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

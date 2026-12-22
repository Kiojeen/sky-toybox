//! How the walk feels, measured: starts, stops and turns, the beat of the legs, flight, landing,
//! the view, and the same second at 30, 60 and 144 frames. Each test prints what it measured;
//! `docs/movement.md` has the numbers before and after.

use super::flight::{CRUISE, FLAP_COST};
use super::ground::{STAND_BELOW, gaits_at, stride_at};
use super::*;
use crate::stage::play::{JOG_CLIP_SPEED, RUN_CLIP_SPEED};

const FORWARD: Input = Input { forward: 1.0, right: 0.0, walk: false, boost: false, jump_just_pressed: false, jump_held: false, dive_held: false, endless_flaps: false, icy_ground: false };
const BACK: Input = Input { forward: -1.0, ..FORWARD };
const HIGH: Flat = Flat(-5000.0);

fn walker() -> Walk {
    Walk::new(1, Vec3::ZERO, 0.0, OrbitCamera::default())
}

fn run_for(w: &mut Walk, world: &dyn Terrain, input: Input, secs: f32, fps: f32) {
    for i in 0..((secs * fps).round() as usize).max(1) {
        let input = if i > 0 { Input { jump_just_pressed: false, ..input } } else { input };
        w.step(1.0 / fps, 0.0, 0.22, &input, world, &Feet::default());
    }
}

fn heading(w: &Walk) -> Vec3 {
    Vec3::new(w.vel.x, 0.0, w.vel.z).normalize_or_zero()
}

/// Seconds until `done`, stepping at 60 a second, at most `limit`.
fn until(w: &mut Walk, world: &dyn Terrain, input: Input, limit: f32, done: impl Fn(&Walk) -> bool) -> f32 {
    let mut t = 0.0;
    while !done(w) && t < limit {
        run_for(w, world, input, 1.0 / 60.0, 60.0);
        t += 1.0 / 60.0;
    }
    t
}

#[test]
fn a_run_starts_quickly_and_stops_once_within_its_clip() {
    let mut w = walker();
    let start = until(&mut w, &Flat(0.0), FORWARD, 3.0, |w| w.horizontal() > RUN_CLIP_SPEED * 0.95);
    run_for(&mut w, &Flat(0.0), FORWARD, 1.0, 60.0);
    let at = w.pos;
    let (mut stops, mut had, mut t) = (0, false, 0.0);
    while (w.horizontal() > 0.2 || w.stop.is_some()) && t < 4.0 {
        run_for(&mut w, &Flat(0.0), Input::default(), 1.0 / 60.0, 60.0);
        t += 1.0 / 60.0;
        stops += (w.stop.is_some() && !had) as usize;
        had = w.stop.is_some();
    }
    let slid = at.distance(w.pos);
    eprintln!("to a run {start:.2} s; stopped in {t:.2} s over {slid:.1} units with {stops} stopping clip");
    assert!(start < 0.7, "{start}");
    // One clip, which brings the kid to rest as it ends: the run's stop is 0.45 s.
    assert_eq!(stops, 1);
    assert!(t < 0.55, "{t}");
    // Losing the speed evenly over the clip covers half of what the run would have.
    assert!((slid - RUN_CLIP_SPEED * 0.45 / 2.0).abs() < 2.0, "{slid}");
}

#[test]
fn pressing_back_turns_the_kid_round_at_once() {
    let mut w = walker();
    run_for(&mut w, &Flat(0.0), FORWARD, 1.5, 60.0);
    let mut slowest = f32::MAX;
    let mut t = 0.0;
    while heading(&w).dot(Vec3::NEG_Z) < 0.87 && t < 5.0 {
        run_for(&mut w, &Flat(0.0), BACK, 1.0 / 60.0, 60.0);
        slowest = slowest.min(w.horizontal());
        t += 1.0 / 60.0;
    }
    let back_up = until(&mut w, &Flat(0.0), BACK, 3.0, |w| w.horizontal() > RUN_CLIP_SPEED * 0.9);
    eprintln!("a run turned round in {t:.2} s, slowing to {slowest:.1}, and was running again {back_up:.2} s later");
    // Before, the old way was kept for five seconds and more.
    assert!(t < 0.4, "{t}");
    assert!(back_up < 1.0, "{back_up}");
    // A quarter turn is quicker still.
    let mut w = walker();
    run_for(&mut w, &Flat(0.0), FORWARD, 1.5, 60.0);
    let quarter = until(&mut w, &Flat(0.0), Input { forward: 0.0, right: 1.0, ..FORWARD }, 2.0, |w| heading(w).dot(Vec3::NEG_X) > 0.97);
    eprintln!("a quarter turn in {quarter:.2} s");
    assert!(quarter < 0.25, "{quarter}");
}

#[test]
fn the_legs_keep_one_beat_from_a_walk_to_a_run() {
    let feet = Feet::default();
    let mut w = walker();
    let mut times: Vec<(f32, bool)> = Vec::new();
    let mut clock = 0.0;
    let plan = [(Input { walk: true, ..FORWARD }, 1.5), (FORWARD, 2.0), (Input { walk: true, ..FORWARD }, 1.5), (Input::default(), 1.0)];
    for (input, secs) in plan {
        for _ in 0..(secs * 60.0) as usize {
            let (step, bound) = (w.step, w.bound());
            w.step(1.0 / 60.0, 0.0, 0.22, &input, &Flat(0.0), &feet);
            clock += 1.0 / 60.0;
            // The run's feet fall where the walk's and the jog's do, so the clips agree.
            if w.grounded && w.horizontal() > STAND_BELOW {
                let a = feet.walk.iter().filter(|m| crossed(step, w.step, **m)).count();
                let b = feet.run.iter().filter(|m| crossed(bound, w.bound(), **m)).count();
                assert_eq!(a, b, "at {clock:.2} s and {:.1} units a second", w.horizontal());
            }
            for b in w.take_beats() {
                if let Beat::Foot { left, .. } = b {
                    times.push((clock, left));
                }
            }
        }
    }
    let gaps: Vec<f32> = times.windows(2).map(|p| p[1].0 - p[0].0).collect();
    let (least, most) = (gaps.iter().copied().fold(9.0, f32::min), gaps.iter().copied().fold(0.0, f32::max));
    eprintln!("{} feet, {least:.3} to {most:.3} s apart", times.len());
    assert!(times.windows(2).all(|p| p[0].1 != p[1].1), "left and right take turns");
    // About three steps a second at every pace: the clips have the same cadence.
    assert!(least > 0.25 && most < 0.45, "{least} {most}");
    // The mixed legs cover the ground the kid does, at every speed.
    for speed in [10.0, 20.0, JOG_CLIP_SPEED, 36.0, RUN_CLIP_SPEED] {
        let [walk, jog, run] = gaits_at(speed);
        let rate = speed / stride_at(speed);
        let covered = rate * (walk * WALK_STRIDE + jog * JOG_STRIDE + run * RUN_STRIDE / 3.0);
        assert!((covered - speed).abs() < 1e-3, "{speed}");
    }
}

#[test]
fn forward_in_flight_goes_forward_whichever_way_the_kid_faced() {
    // The kid faces the view (yaw 0 faces -z, and forward is +z), jumps on the spot and flaps.
    let mut w = walker();
    run_for(&mut w, &HIGH, Input { jump_just_pressed: true, ..Default::default() }, 0.2, 60.0);
    run_for(&mut w, &HIGH, Input { jump_just_pressed: true, ..Default::default() }, 0.2, 60.0);
    assert!(w.flying);
    let t = until(&mut w, &HIGH, FORWARD, 4.0, |w| w.vel.z > 20.0);
    eprintln!("flying away from the view after {t:.2} s");
    // Before, it flew toward the view for seconds with forward held.
    assert!(t < 1.0, "{t}");
}

#[test]
fn a_flight_comes_round_in_a_banked_curve() {
    let mut w = walker();
    run_for(&mut w, &HIGH, FORWARD, 0.5, 60.0);
    run_for(&mut w, &HIGH, Input { jump_just_pressed: true, ..FORWARD }, 0.2, 60.0);
    run_for(&mut w, &HIGH, Input { jump_just_pressed: true, ..FORWARD }, 3.0, 60.0);
    assert!(w.flying && w.horizontal() > CRUISE * 0.9, "{}", w.horizontal());
    let mut banked = 0.0f32;
    let mut t = 0.0;
    while heading(&w).dot(Vec3::NEG_Z) < 0.87 && t < 8.0 {
        run_for(&mut w, &HIGH, BACK, 1.0 / 60.0, 60.0);
        banked = banked.max(w.roll_deg.abs());
        t += 1.0 / 60.0;
    }
    eprintln!("a flight turned round in {t:.2} s, banked up to {banked:.0} degrees, at {:.0} units a second", w.horizontal());
    assert!(t > 0.8 && t < 2.0, "{t}");
    assert!(banked > 10.0, "{banked}");
    assert!(w.horizontal() > CRUISE * 0.6, "it keeps flying through the turn: {}", w.horizontal());
}

#[test]
fn holding_jump_takes_off_and_climbs_and_a_tap_only_hops() {
    let mut w = walker();
    run_for(&mut w, &Flat(0.0), Input { jump_just_pressed: true, jump_held: true, ..Default::default() }, 1.0 / 60.0, 60.0);
    let mut lifted = None;
    let mut t = 0.0;
    while t < 3.0 {
        run_for(&mut w, &Flat(0.0), Input { jump_held: true, ..FORWARD }, 1.0 / 60.0, 60.0);
        t += 1.0 / 60.0;
        if lifted.is_none() && w.take_beats().iter().any(|b| matches!(b, Beat::Lift)) {
            lifted = Some(t);
        }
    }
    let lifted = lifted.expect("a take-off");
    eprintln!("took off after {lifted:.2} s held; {:.0} units up after 3 s, {:.1} light left", w.pos.y, w.wing_energy);
    assert!(lifted > 0.25 && lifted < 0.4, "{lifted}");
    assert!(w.flying && w.pos.y > 40.0, "{}", w.pos.y);
    assert!(w.wing_energy < w.max_wing_energy - 4.0 * FLAP_COST);
    // Let go, it glides on, and a tap from the ground is only a hop.
    let mut w = walker();
    run_for(&mut w, &Flat(0.0), Input { jump_just_pressed: true, jump_held: true, ..Default::default() }, 0.12, 60.0);
    run_for(&mut w, &Flat(0.0), Input::default(), 2.0, 60.0);
    assert!(w.grounded && !w.flying);
    assert!(!w.take_beats().iter().any(|b| matches!(b, Beat::Lift | Beat::Flap { .. })));
}

#[test]
fn landings_from_a_dive_bend_the_knees_and_from_a_glide_run_on() {
    let land = |dive: bool| {
        let mut w = walker();
        w.pos.y = if dive { 300.0 } else { 80.0 };
        w.grounded = false;
        run_for(&mut w, &Flat(0.0), Input { jump_just_pressed: true, ..FORWARD }, 1.0 / 60.0, 60.0);
        run_for(&mut w, &Flat(0.0), FORWARD, 1.5, 60.0);
        let input = Input { dive_held: dive, ..FORWARD };
        let mut fall = 0.0;
        let t = until(&mut w, &Flat(0.0), input, 30.0, |w| w.grounded);
        assert!(w.grounded, "{t}");
        for b in w.take_beats() {
            if let Beat::Land { speed, .. } = b {
                fall = speed;
            }
        }
        let arrived = w.horizontal();
        run_for(&mut w, &Flat(0.0), FORWARD, 0.4, 60.0);
        (t, fall, arrived, w.crouch, w.horizontal())
    };
    let (_, fall, _, _, after) = land(true);
    eprintln!("a dive lands at {fall:.0} down and runs on at {after:.0}");
    assert!(fall > HARD_LANDING);
    let (_, fall, arrived, crouch, after) = land(false);
    eprintln!("a glide lands at {fall:.0} down and {arrived:.0} along, running at {after:.0} 0.4 s later");
    assert!(fall < HARD_LANDING && crouch == 0.0);
    assert!((after - RUN_CLIP_SPEED).abs() < 3.0, "{after}");
}

/// The same few seconds of play, stepped at three frame rates, end in the same place.
#[test]
fn a_second_is_the_same_at_30_60_and_144_frames() {
    let plan = [
        (FORWARD, 1.0),
        (Input { jump_just_pressed: true, jump_held: true, ..FORWARD }, 0.5),
        (Input { jump_just_pressed: true, ..FORWARD }, 2.0),
        (Input { right: 1.0, ..FORWARD }, 1.0),
        (Input { dive_held: true, ..FORWARD }, 0.6),
        (FORWARD, 3.0),
        (Input::default(), 1.0),
    ];
    let mut ends = Vec::new();
    for fps in [30.0f32, 60.0, 144.0] {
        let mut w = walker();
        let mut top = 0.0f32;
        // How much the picture changes between two frames, against what the speed explains.
        let mut worst_turn = 0.0f32;
        let mut prev = (w.shown(), w.yaw, w.pitch_deg, w.roll_deg);
        for (input, secs) in plan {
            for i in 0..((secs * fps).round() as usize) {
                let input = if i > 0 { Input { jump_just_pressed: false, ..input } } else { input };
                w.step(1.0 / fps, 0.0, 0.22, &input, &Flat(0.0), &Feet::default());
                top = top.max(w.pos.y);
                let now = (w.shown(), w.yaw, w.pitch_deg, w.roll_deg);
                // Degrees a second the body turns, pitches or rolls, whatever the frame rate.
                let turn = ((now.1 - prev.1).to_degrees().abs()).max((now.2 - prev.2).abs()).max((now.3 - prev.3).abs()) * fps;
                worst_turn = worst_turn.max(turn);
                prev = now;
            }
        }
        eprintln!("{fps:>3} fps: ends at {:.1} {:.1} {:.1}, highest {top:.1}, turns at most {worst_turn:.0} degrees a second", w.pos.x, w.pos.y, w.pos.z);
        assert!(w.grounded);
        assert!(worst_turn < 1200.0, "{worst_turn}");
        ends.push((w.pos, top, w.yaw));
    }
    for (pos, top, yaw) in &ends[..2] {
        let (best, best_top, best_yaw) = ends[2];
        assert!(pos.distance(best) < 4.0, "{pos} against {best}");
        assert!((top - best_top).abs() < 1.5, "{top} against {best_top}");
        assert!((yaw - best_yaw).abs() < 0.1, "{yaw} against {best_yaw}");
    }
}

/// The body never swings faster than it can be seen to, at 144 frames a second, through a run,
/// a turn back, a take-off, a glide, a dive and a landing.
#[test]
fn nothing_jumps_from_one_frame_to_the_next() {
    let fps = 144.0;
    let mut w = walker();
    let plan = [
        (FORWARD, 1.0),
        (BACK, 0.6),
        (Input { jump_just_pressed: true, jump_held: true, ..BACK }, 1.0),
        (BACK, 1.0),
        (FORWARD, 1.5),
        (Input { dive_held: true, ..FORWARD }, 0.5),
        (FORWARD, 4.0),
    ];
    let mut prev = (w.shown(), w.vel);
    let mut worst_jump = 0.0f32;
    let mut worst_weight = 0.0f32;
    for (input, secs) in plan {
        for i in 0..((secs * fps) as usize) {
            let input = if i > 0 { Input { jump_just_pressed: false, ..input } } else { input };
            let weights: Vec<(Key, f32)> = w.mix.items.iter().map(|i| (i.key, i.weight)).collect();
            w.step(1.0 / fps, 0.0, 0.22, &input, &Flat(0.0), &Feet::default());
            // How far the kid moved beyond what its speed says.
            let moved = w.shown().distance(prev.0);
            let said = (prev.1.length().max(w.vel.length())) / fps;
            worst_jump = worst_jump.max(moved - said);
            prev = (w.shown(), w.vel);
            for item in &w.mix.items {
                let was = weights.iter().find(|(k, _)| *k == item.key).map_or(0.0, |(_, w)| *w);
                worst_weight = worst_weight.max((item.weight - was).abs());
            }
        }
    }
    eprintln!("at 144 fps: moved at most {worst_jump:.3} units beyond its speed, a clip's share changed at most {worst_weight:.3} in a frame");
    assert!(worst_jump < 0.05, "{worst_jump}");
    // The quickest easing of the mix is 20 a second: 13% of the way in a frame at 144.
    assert!(worst_weight < 0.15, "{worst_weight}");
}

/// The view, turned by the walk alone, comes round behind a kid that turns and does not spin
/// when the kid runs at it.
#[test]
fn the_view_follows_behind_and_not_round_and_round() {
    let follow = |input: Input, secs: f32| {
        let mut w = walker();
        let mut yaw = 0.0f32;
        run_for(&mut w, &Flat(0.0), FORWARD, 1.0, 60.0);
        let start = yaw;
        for _ in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0, yaw, 0.22, &input, &Flat(0.0), &Feet::default());
            yaw += swing_rate(yaw, w.velocity(), 32.0, w.flying()) * follow_share(w.looked) / 60.0;
        }
        (yaw - start, w)
    };
    // Right held: the kid runs round in a wide circle with the view behind it.
    let (turned, _) = follow(Input { forward: 0.0, right: 1.0, ..FORWARD }, 3.0);
    eprintln!("with right held for 3 s the view turned {:.0} degrees", turned.to_degrees());
    assert!(turned.abs() > 1.0, "{turned}");
    // Back held: the kid runs at the view, which hardly turns.
    let (turned, _) = follow(BACK, 1.5);
    eprintln!("with back held for 1.5 s the view turned {:.0} degrees", turned.to_degrees());
    assert!(turned.abs() < 0.35, "{turned}");
}

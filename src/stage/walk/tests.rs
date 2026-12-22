use super::flight::{BOOST, CRUISE, FLAP_COST};
use super::ground::{RUN_STRIDE, START_ACCEL, WALK_STRIDE};
use super::*;
use crate::stage::play::{RUN_CLIP_SPEED, WALK_CLIP_SPEED};

fn walker() -> Walk {
    Walk::new(1, Vec3::ZERO, 0.0, OrbitCamera::default())
}

/// A floor with a wall at `x = 20` and a ledge, for tests.
struct Room {
    floor: f32,
    wall_x: Option<f32>,
    ledge: Option<(f32, f32)>,
}

impl Terrain for Room {
    fn ground(&self, x: f32, _: f32, max_y: f32) -> Option<(f32, Option<Surface>)> {
        let y = match self.ledge {
            Some((from, height)) if x > from => height,
            _ => self.floor,
        };
        (y <= max_y).then_some((y, Some(Surface::Sand)))
    }

    fn push(&self, at: Vec3) -> Option<Vec3> {
        let wall = self.wall_x?;
        (at.x + RADIUS > wall).then(|| Vec3::new(wall - RADIUS, at.y, at.z))
    }
}

fn go_in(w: &mut Walk, world: &dyn Terrain, input: Input, secs: f32) {
    for _ in 0..(secs * 60.0).round() as usize {
        w.step(1.0 / 60.0, 0.0, 0.22, &input, world, &Feet::default());
    }
}

fn go(w: &mut Walk, input: Input, secs: f32) {
    go_in(w, &Flat(0.0), input, secs);
}

/// Forward runs; with Shift it walks.
const FORWARD: Input = Input { forward: 1.0, right: 0.0, walk: false, boost: false, jump_just_pressed: false, jump_held: false, dive_held: false, endless_flaps: false, icy_ground: false };
const WALK: Input = Input { walk: true, ..FORWARD };
const TAP: Input = Input { jump_just_pressed: true, jump_held: true, ..FORWARD };

/// Jumps, lets go and flaps: the kid is in flight, going forward.
fn take_off(w: &mut Walk, world: &dyn Terrain) {
    go_in(w, world, Input { jump_just_pressed: true, ..FORWARD }, 1.0 / 60.0);
    go_in(w, world, FORWARD, 0.2);
    go_in(w, world, Input { jump_just_pressed: true, jump_held: true, ..FORWARD }, 1.0 / 60.0);
    assert!(w.flying, "the flap opens the cape");
}

#[test]
fn a_walker_reaches_the_pace_of_the_clips() {
    let mut w = walker();
    go(&mut w, WALK, 2.0);
    assert!((w.horizontal() - WALK_CLIP_SPEED).abs() < 0.5, "{}", w.horizontal());
    go(&mut w, FORWARD, 2.0);
    assert!((w.horizontal() - RUN_CLIP_SPEED).abs() < 1.0, "{}", w.horizontal());
}

#[test]
fn a_walker_sets_off_smoothly_and_stops_in_a_stride() {
    // Speed per frame never jumps: the largest step in one sixtieth of a second.
    let mut w = walker();
    let mut last = 0.0f32;
    let mut worst = 0.0f32;
    for _ in 0..120 {
        w.step(1.0 / 60.0, 0.0, 0.22, &FORWARD, &Flat(0.0), &Feet::default());
        worst = worst.max((w.horizontal() - last).abs());
        last = w.horizontal();
    }
    assert!(worst < START_ACCEL / 60.0 * 1.2, "{worst}");
    assert!(last > RUN_CLIP_SPEED - 1.0, "{last}");
    // Reaches the walk in a fifth of a second and the run in well under a second.
    let mut w = walker();
    go(&mut w, WALK, 0.25);
    assert!(w.horizontal() > WALK_CLIP_SPEED * 0.95);
    let mut w = walker();
    go(&mut w, FORWARD, 0.7);
    assert!(w.horizontal() > RUN_CLIP_SPEED * 0.95, "{}", w.horizontal());
}

#[test]
fn feet_move_with_the_ground() {
    // A step of the walk covers the stride of the clip, so the foot does not slide.
    let mut w = walker();
    go(&mut w, WALK, 1.5);
    let (from, at) = (w.step, w.pos);
    go(&mut w, WALK, 1.0);
    let went = at.distance(w.pos);
    let turns = (w.step - from).rem_euclid(1.0) + (went / WALK_STRIDE).floor();
    assert!((turns * WALK_STRIDE - went).abs() < WALK_STRIDE * 0.1, "{went} {turns}");
}

#[test]
fn each_foot_is_heard_once_where_the_clip_puts_it() {
    let mut w = walker();
    go(&mut w, WALK, 1.0);
    w.take_beats();
    go(&mut w, WALK, 4.0);
    let feet: Vec<_> = w.take_beats().into_iter().filter_map(|b| if let Beat::Foot { left, run, .. } = b { Some((left, run)) } else { None }).collect();
    // A walk covers a stride of 10.5 units a step: four seconds at 15.8 is about six strides, two feet each.
    let expect = (4.0 * WALK_CLIP_SPEED / WALK_STRIDE * 2.0).round() as usize;
    assert!(feet.len().abs_diff(expect) <= 1, "{} feet, expected {expect}", feet.len());
    assert!(feet.iter().all(|f| !f.1), "none of them a run");
    assert!(feet.windows(2).all(|p| p[0].0 != p[1].0), "left and right take turns");
    // Standing, there are none.
    go(&mut w, Input::default(), 2.0);
    w.take_beats();
    go(&mut w, Input::default(), 1.0);
    assert!(w.take_beats().is_empty());
    // A run has more, in its own bound.
    go(&mut w, FORWARD, 1.5);
    w.take_beats();
    go(&mut w, FORWARD, 2.0);
    let run = w.take_beats().into_iter().filter(|b| matches!(b, Beat::Foot { run: true, .. })).count();
    assert!(run.abs_diff((2.0 * RUN_CLIP_SPEED / RUN_STRIDE * 6.0).round() as usize) <= 1, "{run}");
}

#[test]
fn letting_go_ends_in_a_stop_and_then_standing() {
    let mut w = walker();
    go(&mut w, FORWARD, 2.0);
    go(&mut w, Input::default(), 0.1);
    assert!(w.stop.is_some(), "the stop begins");
    go(&mut w, Input::default(), 1.5);
    assert!(w.horizontal() < 0.5 && w.stop.is_none());
}

#[test]
fn a_jump_leaves_and_returns_to_the_ground() {
    let mut w = walker();
    go(&mut w, Input { jump_just_pressed: true, ..Default::default() }, 1.0 / 60.0);
    assert!(!w.grounded);
    go(&mut w, Input::default(), 0.3);
    assert!(w.pos.y > 3.0, "{}", w.pos.y);
    go(&mut w, Input::default(), 2.0);
    assert!(w.grounded && w.pos.y == 0.0);
    assert!(w.take_beats().iter().any(|b| matches!(b, Beat::Jump)));
}

#[test]
fn holding_the_key_jumps_higher_than_a_tap() {
    let top = |held: bool| {
        let mut w = walker();
        go(&mut w, Input { jump_just_pressed: true, jump_held: held, ..Default::default() }, 1.0 / 60.0);
        let mut best = 0.0f32;
        // Let go just before the key would take the kid up into flight.
        for i in 0..90 {
            let held = held && (i as f32) < HOLD_SECS * 60.0 - 2.0;
            w.step(1.0 / 60.0, 0.0, 0.22, &Input { jump_held: held, ..Default::default() }, &Flat(0.0), &Feet::default());
            best = best.max(w.pos.y);
        }
        assert!(!w.flying);
        best
    };
    let (tap, hold) = (top(false), top(true));
    assert!(hold > tap * 1.5 && hold < 20.0, "tap {tap} hold {hold}");
}

#[test]
fn a_press_just_before_the_ground_jumps_on_arrival() {
    let mut w = walker();
    go(&mut w, Input { jump_just_pressed: true, ..Default::default() }, 1.0 / 60.0);
    // No light left, so the press cannot be a flap.
    w.wing_energy = 0.0;
    go(&mut w, Input::default(), 0.48);
    assert!(!w.grounded && w.vel.y < 0.0, "{} {}", w.grounded, w.vel.y);
    w.take_beats();
    // Pressed on the way down, a little above the ground.
    let mut pressed = false;
    let mut jumped_at = None;
    for frame in 0..120 {
        let press = !pressed && w.pos.y < 3.0 && w.vel.y < 0.0;
        pressed |= press;
        w.step(1.0 / 60.0, 0.0, 0.22, &Input { jump_just_pressed: press, ..Default::default() }, &Flat(0.0), &Feet::default());
        if w.take_beats().iter().any(|b| matches!(b, Beat::Jump)) {
            jumped_at = Some(frame);
            break;
        }
    }
    assert!(pressed && jumped_at.is_some(), "the press became a jump");
    assert!(w.vel.y > 10.0, "and it is on its way up: {}", w.vel.y);
}

#[test]
fn a_flap_climbs_and_the_glide_sinks_slowly() {
    let mut w = walker();
    go(&mut w, Input { jump_just_pressed: true, ..Default::default() }, 1.0 / 60.0);
    go(&mut w, Input::default(), 0.25);
    let low = w.pos.y;
    go(&mut w, Input { jump_just_pressed: true, ..FORWARD }, 1.0 / 60.0);
    go(&mut w, FORWARD, 1.0);
    assert!(w.flying && w.pos.y > low + 8.0, "{} {}", w.pos.y, low);
    let sink = w.vel.y;
    go(&mut w, FORWARD, 1.5);
    assert!(w.vel.y > -15.0 && w.vel.y <= sink + 1.0, "{} then {}", sink, w.vel.y);
    assert!(w.horizontal() > 25.0, "the kid goes forward: {}", w.horizontal());
    assert!(w.take_beats().iter().any(|b| matches!(b, Beat::Flap { .. })));
}

#[test]
fn holding_the_key_flaps_again_and_light_is_spent() {
    let mut w = walker();
    go(&mut w, TAP, 1.0 / 60.0);
    go(&mut w, Input { jump_just_pressed: true, jump_held: true, ..FORWARD }, 1.0 / 60.0);
    w.take_beats();
    let light = w.wing_energy;
    go(&mut w, Input { jump_held: true, ..FORWARD }, 2.0);
    let flaps = w.take_beats().iter().filter(|b| matches!(b, Beat::Flap { .. })).count();
    assert!((3..=5).contains(&flaps), "{flaps} flaps in two seconds of holding");
    assert!((light - w.wing_energy - flaps as f32 * FLAP_COST).abs() < 0.5, "{light} to {} for {flaps}", w.wing_energy);
    // A cape with no light left cannot flap.
    w.wing_energy = 0.0;
    go(&mut w, Input { jump_held: true, jump_just_pressed: true, ..FORWARD }, 0.5);
    assert!(w.take_beats().iter().all(|b| !matches!(b, Beat::Flap { .. })));
    // Endless flaps never run out.
    go(&mut w, Input { jump_held: true, endless_flaps: true, ..FORWARD }, 3.0);
    assert!(w.wing_energy > 7.0);
}

#[test]
fn flight_builds_speed_quickly_and_dives_faster() {
    let (mut w, high) = (walker(), Flat(-2000.0));
    take_off(&mut w, &high);
    assert!(w.take_beats().iter().any(|b| matches!(b, Beat::Flap { .. })));
    go_in(&mut w, &high, FORWARD, 2.0);
    assert!(w.horizontal() > CRUISE * 0.9, "{}", w.horizontal());
    go_in(&mut w, &high, Input { boost: true, ..FORWARD }, 2.5);
    assert!(w.horizontal() > BOOST * 0.85, "{}", w.horizontal());
    assert!(w.take_beats().iter().any(|b| matches!(b, Beat::Boost)));
    let before = w.wing_energy;
    go_in(&mut w, &high, Input { dive_held: true, ..FORWARD }, 1.5);
    assert!(w.vel.y < -50.0 && w.horizontal() > BOOST, "{:?}", w.vel);
    assert!(w.wing_energy < before);
    assert!(w.take_beats().iter().any(|b| matches!(b, Beat::Dive { down: true })));
}

#[test]
fn the_body_lies_forward_and_leans_into_a_turn_in_flight() {
    let (mut w, high) = (walker(), Flat(-2000.0));
    take_off(&mut w, &high);
    go_in(&mut w, &high, FORWARD, 3.0);
    assert!(w.pitch_deg < -45.0, "{}", w.pitch_deg);
    assert!(w.roll_deg.abs() < 3.0, "{}", w.roll_deg);
    go_in(&mut w, &high, Input { right: 1.0, forward: 0.0, ..Default::default() }, 0.8);
    assert!(w.roll_deg.abs() > 8.0, "banking {}", w.roll_deg);
    // Banks no further than the pose can show.
    assert!(w.roll_deg.abs() <= 32.0);
}

#[test]
fn landing_from_a_fall_bends_the_knees_and_makes_a_sound() {
    let mut w = walker();
    w.pos.y = 60.0;
    w.grounded = false;
    go(&mut w, Input::default(), 2.0);
    assert!(w.grounded);
    let beats = w.take_beats();
    let land = beats.iter().find_map(|b| if let Beat::Land { speed, loud } = b { Some((*speed, *loud)) } else { None }).expect("a landing");
    assert!(land.0 > 40.0 && land.1 > 0.5, "{land:?}");
    // The knees bent at the moment of landing, for a third of a second.
    let mut w = walker();
    w.pos.y = 60.0;
    w.grounded = false;
    let mut bent = 0;
    for _ in 0..180 {
        w.step(1.0 / 60.0, 0.0, 0.22, &Input::default(), &Flat(0.0), &Feet::default());
        bent += (w.crouch > 0.0) as usize;
    }
    assert!((15..=24).contains(&bent), "{bent} frames bent");
}

#[test]
fn a_soft_landing_from_a_glide_slides_and_does_not_bend() {
    let mut w = walker();
    take_off(&mut w, &Flat(0.0));
    go(&mut w, Input { jump_held: true, ..FORWARD }, 1.5);
    // Glide until the ground: open wings sink at under 8 units a second, so it takes a while.
    for _ in 0..1800 {
        w.step(1.0 / 60.0, 0.0, 0.22, &FORWARD, &Flat(0.0), &Feet::default());
        if w.grounded {
            break;
        }
    }
    assert!(w.grounded, "the glide reaches the ground");
    assert_eq!(w.crouch, 0.0);
    let at = w.horizontal();
    assert!(at > 30.0, "arrives at speed: {at}");
    go(&mut w, Input::default(), 0.2);
    assert!(w.horizontal() > 5.0, "still sliding a moment later: {}", w.horizontal());
    go(&mut w, Input::default(), 2.0);
    assert!(w.horizontal() < 1.0);
}

#[test]
fn a_wall_stops_the_kid_and_it_slides_along_it() {
    let room = Room { floor: 0.0, wall_x: Some(20.0), ledge: None };
    let mut w = walker();
    w.yaw = (-1.0f32).atan2(0.0);
    // Walk to the right with the camera turned so that forward is +x.
    let mut best = 0.0f32;
    for _ in 0..240 {
        w.step(1.0 / 60.0, -PI / 2.0, 0.22, &FORWARD, &room, &Feet::default());
        best = best.max(w.pos.x);
    }
    assert!(best <= 20.0 - RADIUS + 0.01, "{best}");
    assert!(best > 20.0 - RADIUS - 1.0, "it reaches the wall: {best}");
    // Pushing diagonally slides along the wall instead of sticking to it.
    let z = w.pos.z;
    for _ in 0..60 {
        w.step(1.0 / 60.0, -PI / 4.0, 0.22, &FORWARD, &room, &Feet::default());
    }
    assert!((w.pos.z - z).abs() > 10.0 && w.pos.x <= 20.0 - RADIUS + 0.01, "{:?}", w.pos);
}

#[test]
fn a_step_up_is_drawn_over_a_few_frames() {
    let ledge = Room { floor: 0.0, wall_x: None, ledge: Some((10.0, 3.0)) };
    let mut w = walker();
    let mut shown = Vec::new();
    // Camera turned so that forward is +x.
    for _ in 0..90 {
        w.step(1.0 / 60.0, -PI / 2.0, 0.22, &FORWARD, &ledge, &Feet::default());
        shown.push(w.shown().y);
    }
    assert_eq!(w.pos.y, 3.0, "the kid is on the ledge");
    let start = shown.iter().position(|y| *y > 0.0).expect("it climbs");
    assert!(shown[start] < 1.9, "the first frame shows only part of the step: {}", shown[start]);
    assert!(shown[start + 20] > 2.9, "and it arrives within a third of a second");
    assert!(shown.windows(2).all(|p| (p[1] - p[0]).abs() < 2.0));
    // The ground under it is told.
    assert_eq!(w.surface, Some(Surface::Sand));
}

#[test]
fn the_mix_follows_the_state() {
    let mut w = walker();
    take_off(&mut w, &Flat(0.0));
    go(&mut w, Input { jump_held: true, ..FORWARD }, 1.0);
    assert!(w.mix.items.iter().any(|i| i.key == Key::Forward));
    let mut w = walker();
    go(&mut w, FORWARD, 2.0);
    assert!(w.mix.items.iter().any(|i| i.key == Key::Run));
}

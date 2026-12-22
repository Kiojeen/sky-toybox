//! The kid on ice. The ground is a stand-in that says what it is made of.

use super::ground::EASE_OFF;
use super::*;
use crate::stage::play::WALK_CLIP_SPEED;

fn walker() -> Walk {
    Walk::new(1, Vec3::ZERO, 0.0, OrbitCamera::default())
}

/// Flat ground of one kind everywhere, or ice up to `edge` along z and `other` past it.
struct Rink {
    edge: f32,
    other: Surface,
}

impl Terrain for Rink {
    fn ground(&self, _: f32, z: f32, max_y: f32) -> Option<(f32, Option<Surface>)> {
        (0.0 <= max_y).then_some((0.0, Some(if z < self.edge { Surface::Ice } else { self.other })))
    }

    fn push(&self, _: Vec3) -> Option<Vec3> {
        None
    }
}

const ICE: Rink = Rink { edge: f32::MAX, other: Surface::Ice };
/// Forward at a walk: the slide holds its cruise. Without Shift it holds its top speed.
const FORWARD: Input = Input { forward: 1.0, right: 0.0, walk: true, boost: false, jump_just_pressed: false, jump_held: false, dive_held: false, endless_flaps: false, icy_ground: false };

fn go_in(w: &mut Walk, world: &dyn Terrain, input: Input, secs: f32) {
    for _ in 0..(secs * 60.0).round() as usize {
        w.step(1.0 / 60.0, 0.0, 0.22, &input, world, &Feet::default());
    }
}

/// A kid sliding at `speed` along +z (the way forward is with the camera at yaw 0).
fn sliding(speed: f32) -> Walk {
    let mut w = walker();
    go_in(&mut w, &ICE, FORWARD, 0.1);
    w.vel = Vec3::new(0.0, 0.0, speed);
    w.yaw = PI;
    go_in(&mut w, &ICE, Input::default(), 0.05);
    w
}

#[test]
fn ice_under_a_walker_makes_a_slide_that_builds_slowly() {
    let mut w = walker();
    go_in(&mut w, &ICE, FORWARD, 0.25);
    // A walk reaches its pace in a fifth of a second; on ice it is still gathering speed.
    assert!(w.horizontal() < WALK_CLIP_SPEED * 0.5, "{}", w.horizontal());
    assert!(w.icy());
    go_in(&mut w, &ICE, FORWARD, 4.0);
    assert!((w.horizontal() - slide::CRUISE).abs() < 0.5, "{}", w.horizontal());
    assert!(w.sliding(), "shown crouched");
    let on = w.motion();
    assert!(on.sliding && !on.flying);
}

#[test]
fn a_slide_goes_on_when_the_stick_is_let_go() {
    let mut w = sliding(30.0);
    go_in(&mut w, &ICE, Input::default(), 1.5);
    assert!(w.horizontal() > 15.0, "{}", w.horizontal());
    assert!(w.sliding());
    // The same speed on plain ground is gone in a fraction of that.
    let mut walker_on_sand = walker();
    go_in(&mut walker_on_sand, &Rink { edge: f32::MIN, other: Surface::Sand }, Input { walk: false, ..FORWARD }, 2.0);
    go_in(&mut walker_on_sand, &Rink { edge: f32::MIN, other: Surface::Sand }, Input::default(), 0.6);
    assert!(walker_on_sand.horizontal() < 8.0, "{}", walker_on_sand.horizontal());
    // And it ends, after many seconds, with the kid standing.
    go_in(&mut w, &ICE, Input::default(), 9.0);
    assert!(w.horizontal() < 0.5 && !w.sliding());
}

#[test]
fn steering_on_ice_is_slow() {
    let mut w = sliding(30.0);
    let heading = |w: &Walk| Vec2::new(w.vel.x, w.vel.z).normalize();
    let before = heading(&w);
    // The stick points to the kid's right, a quarter turn away.
    go_in(&mut w, &ICE, Input { forward: 0.0, right: 1.0, ..FORWARD }, 0.3);
    let turned = before.angle_to(heading(&w)).abs();
    assert!(turned > 0.3 && turned < slide::TURN * 0.3 * 1.05, "{turned} radians in 0.3 s");
    assert!(w.horizontal() > 25.0, "speed kept: {}", w.horizontal());
    // On foot the same push turns the way of going within a fifth of a second.
    let mut on_foot = walker();
    go_in(&mut on_foot, &Flat(0.0), FORWARD, 1.0);
    go_in(&mut on_foot, &Flat(0.0), Input { forward: 0.0, right: 1.0, ..FORWARD }, 0.3);
    let at = Vec2::new(on_foot.vel.x, on_foot.vel.z);
    assert!(Vec2::Y.angle_to(at.normalize()).abs() > 1.2, "{at}");
}

#[test]
fn leaving_the_ice_a_slide_ends_in_about_a_second_with_the_stopping_clip() {
    let world = Rink { edge: 30.0, other: Surface::Snow };
    let mut w = walker();
    // Gather speed on the ice, with the run key.
    let mut stopped = None;
    let mut stop_key = None;
    let mut left_ice = None;
    for i in 0..1200 {
        let held = if w.pos.z < 25.0 { Input { walk: false, ..FORWARD } } else { Input::default() };
        w.step(1.0 / 60.0, 0.0, 0.22, &held, &world, &Feet::default());
        if w.pos.z > 30.0 && left_ice.is_none() {
            left_ice = Some(i);
        }
        if let Some(s) = &w.stop {
            stop_key = Some(s.key);
        }
        if left_ice.is_some() && w.horizontal() < 0.3 {
            stopped = Some(i);
            break;
        }
    }
    let (left, stopped) = (left_ice.expect("reaches the snow"), stopped.expect("stops"));
    let secs = (stopped - left) as f32 / 60.0;
    // The slide on: the speed bleeds, then the clip of 0.83 s settles the kid.
    assert!(secs > 0.8 && secs < 2.4, "{secs} s from the edge of the ice to a stop");
    assert!(matches!(stop_key, Some(Key::SlideStopL | Key::SlideStopR)), "{stop_key:?}");
    assert!(!w.sliding());
}

#[test]
fn a_held_stick_off_the_ice_hands_back_to_a_walk_with_no_jump_in_speed() {
    let world = Rink { edge: 20.0, other: Surface::Snow };
    let mut w = walker();
    let mut last = 0.0f32;
    let mut worst = 0.0f32;
    for _ in 0..600 {
        w.step(1.0 / 60.0, 0.0, 0.22, &FORWARD, &world, &Feet::default());
        worst = worst.max((w.horizontal() - last).abs());
        last = w.horizontal();
    }
    // The kid slows by about as much a frame as one that lets go of a run does, and no more.
    assert!(worst < EASE_OFF / 60.0 * 1.2, "no frame changes the speed by more than {worst}");
    assert!((last - WALK_CLIP_SPEED).abs() < 0.5, "{last}");
    assert!(!w.sliding() && w.stop.is_none());
}

#[test]
fn a_jump_out_of_a_slide_keeps_its_speed() {
    let mut w = sliding(32.0);
    go_in(&mut w, &ICE, Input { jump_just_pressed: true, ..Default::default() }, 1.0 / 60.0);
    assert!(!w.grounded && w.air_carry);
    let at = w.horizontal();
    go_in(&mut w, &ICE, Input::default(), 0.5);
    assert!(w.horizontal() > at * 0.9, "{} of {at}", w.horizontal());
    // It comes down into the slide, with no bent knees and its speed.
    go_in(&mut w, &ICE, Input::default(), 1.0);
    assert!(w.grounded && w.crouch == 0.0 && w.sliding());
    assert!(w.horizontal() > at * 0.75, "{}", w.horizontal());
    assert!(!w.air_carry);
    // A jump on plain ground does not carry.
    let mut w = walker();
    go_in(&mut w, &Flat(0.0), Input { walk: false, jump_just_pressed: true, ..FORWARD }, 1.0 / 60.0);
    assert!(!w.air_carry);
}

#[test]
fn landing_from_flight_onto_ice_slides_in_with_the_speed() {
    let mut w = walker();
    go_in(&mut w, &ICE, Input { jump_just_pressed: true, jump_held: true, ..FORWARD }, 1.0 / 60.0);
    go_in(&mut w, &ICE, Input { jump_held: true, ..FORWARD }, 1.5);
    assert!(w.flying, "holding the key took off");
    for _ in 0..600 {
        w.step(1.0 / 60.0, 0.0, 0.22, &FORWARD, &ICE, &Feet::default());
        if w.grounded {
            break;
        }
    }
    assert!(w.grounded && w.sliding(), "lands sliding");
    assert!(w.horizontal() > 28.0, "{}", w.horizontal());
    assert!(w.slide_enter > 0.1, "the clip that takes a kid into a slide plays");
    assert_eq!(w.crouch, 0.0);
    assert!(w.take_beats().iter().any(|b| matches!(b, Beat::SlideStart)));
    w.step(1.0 / 60.0, 0.0, 0.22, &FORWARD, &ICE, &Feet::default());
    assert!(w.shown.iter().any(|(k, wt)| matches!(k, Key::SlideLandL | Key::SlideLandR) && *wt > 0.5), "{:?}", w.shown);
}

#[test]
fn the_ice_toggle_slides_anywhere_and_the_slide_shows_the_game_poses() {
    let flat = Flat(0.0);
    let mut w = walker();
    go_in(&mut w, &flat, Input { icy_ground: true, ..FORWARD }, 3.0);
    assert!(w.icy() && w.sliding() && w.horizontal() > 20.0, "{}", w.horizontal());
    go_in(&mut w, &flat, Input { icy_ground: true, ..FORWARD }, 1.0);
    let shown: Vec<Key> = w.shown.iter().filter(|(_, wt)| *wt > 0.2).map(|(k, _)| *k).collect();
    assert!(shown.iter().all(|k| matches!(k, Key::SlideLoopL | Key::SlideLoopR | Key::SlideFL | Key::SlideFR)), "{shown:?}");
    assert!(w.mix.items.iter().filter(|i| matches!(i.key, Key::Walk | Key::Jog | Key::Run)).all(|i| i.weight < 0.1), "no walking clip is left in the picture");
    // No footsteps while sliding, and the stride does not advance.
    w.take_beats();
    let step = w.step;
    go_in(&mut w, &flat, Input { icy_ground: true, ..FORWARD }, 1.0);
    assert!(w.take_beats().iter().all(|b| !matches!(b, Beat::Foot { .. })));
    assert_eq!(w.step, step);
    // Without the toggle the same ground is walked on.
    let mut w = walker();
    go_in(&mut w, &flat, FORWARD, 2.0);
    assert!(!w.icy() && !w.sliding());
}

fn weight(want: &[(Key, f32)], k: &[Key]) -> f32 {
    want.iter().filter(|(a, _)| k.contains(a)).map(|(_, wt)| *wt).sum()
}

#[test]
fn a_body_that_goes_sideways_leans_toward_it() {
    let mut w = sliding(30.0);
    // The kid faces -z (yaw 0) and goes along +x, which is to its right.
    w.vel = Vec3::new(30.0, 0.0, 0.0);
    w.yaw = 0.0;
    let mut want = Vec::new();
    w.slide_poses(&mut want);
    let right = weight(&want, &[Key::SlideRL, Key::SlideRR]);
    let left = weight(&want, &[Key::SlideLL, Key::SlideLR]);
    assert!(right > 0.3 && left == 0.0, "right {right} left {left}");
    w.vel = Vec3::new(-30.0, 0.0, 0.0);
    want.clear();
    w.slide_poses(&mut want);
    assert!(weight(&want, &[Key::SlideLL, Key::SlideLR]) > 0.3 && weight(&want, &[Key::SlideRL, Key::SlideRR]) == 0.0);
    // Going straight ahead it is the plain crouch.
    w.vel = Vec3::new(0.0, 0.0, -30.0);
    want.clear();
    w.slide_poses(&mut want);
    assert!(weight(&want, &[Key::SlideBL, Key::SlideBR, Key::SlideLL, Key::SlideLR, Key::SlideRL, Key::SlideRR]) < 0.05);
}

#[test]
fn a_sharp_turn_at_pace_is_heard_once_in_a_while() {
    let mut w = sliding(40.0);
    w.take_beats();
    w.curve_wait = 0.0;
    let mut curves = 0;
    // Hard against the way of going, then hard the other way.
    for i in 0..240 {
        let right = if (i / 40) % 2 == 0 { 1.0 } else { -1.0 };
        w.step(1.0 / 60.0, 0.0, 0.22, &Input { forward: 0.0, right, walk: false, ..FORWARD }, &ICE, &Feet::default());
        curves += w.take_beats().iter().filter(|b| matches!(b, Beat::SlideCurve)).count();
    }
    assert!((1..=5).contains(&curves), "{curves} in four seconds");
}

#[test]
fn the_game_has_a_clip_for_every_part_of_a_slide() {
    let Some(root) = data::testing::game_root("the_game_has_a_clip_for_every_part_of_a_slide") else { return };
    let lib = data::kid::anim::AnimLibrary::load(&root.join("data")).expect("clips");
    let gaits = Gaits::find(&lib.all_entries);
    let slides = [
        Key::SlideLoopL, Key::SlideLoopR, Key::SlideFL, Key::SlideFR, Key::SlideBL, Key::SlideBR, Key::SlideLL, Key::SlideLR,
        Key::SlideRL, Key::SlideRR, Key::SlideLandL, Key::SlideLandR, Key::SlideLeapL, Key::SlideLeapR, Key::SlideStopL, Key::SlideStopR,
    ];
    for k in slides {
        assert!(gaits.part(k).is_some(), "{k:?} has no clip in {:?}", k.names());
    }
    // The ones played once are the right length: a landing into a slide is nine frames and a stop 25.
    // The first name, not the fallback: `jumpSmlToSlide` is the 5-frame one.
    let frames = |k: Key| {
        let (p, n) = k.names()[0];
        lib.all_entries.iter().find(|e| e.pack_name == p && e.name == n).map(|e| e.frame_count())
    };
    assert_eq!(frames(Key::SlideLandL), Some(9));
    assert_eq!(frames(Key::SlideStopL), Some(25));
    assert!((frames(Key::SlideStopL).unwrap() as f32 / 30.0 - slide::STOP_SECS).abs() < 0.01);
}

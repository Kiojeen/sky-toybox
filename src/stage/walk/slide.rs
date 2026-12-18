//! Sliding on ice: the maths of how a kid keeps its speed, how little it can steer and how it
//! stops. `docs/movement-reference.md` has what the numbers were set from, which is a recording of
//! the game; the game's own controller is not in its data.
//!
//! Speeds are studio units a second, as in the rest of the walk. Everything here is on the
//! ground plane, in x and z.

use glam::Vec2;

/// The slide's top speed, with the run key and without it. A kid walking onto ice and holding
/// forward gathers speed up to this, which is more than a walk and less than a run.
pub(super) const CRUISE: f32 = 30.0;
pub(super) const TOP: f32 = 52.0;
/// Speed gained a second by pushing along the way the kid already goes. Low, as on ice.
pub(super) const ACCEL: f32 = 15.0;
/// How fast the way of going turns toward the stick, radians a second. A kid at a slide's pace
/// goes round in a circle about as wide as itself is tall.
pub(super) const TURN: f32 = 1.7;
/// Speed lost a second by pushing against the way of going, as a skate stop.
pub(super) const BRAKE: f32 = 9.0;
/// With nothing held, what ice takes of the speed: a fixed part, and a share each second.
pub(super) const COAST: f32 = 3.0;
pub(super) const DRAG: f32 = 0.10;
/// On ice and faster than this, the kid is shown sliding; below the second it stands again.
pub(super) const BEGIN: f32 = 6.0;
pub(super) const REST: f32 = 2.5;
/// Off the ice a slide dies away in about a second: this much speed is lost a second, and this
/// share of the speed, so a fast slide is not much longer than a slow one.
pub(super) const SNOW_BRAKE: f32 = 10.0;
pub(super) const SNOW_DRAG: f32 = 2.4;
/// Below this, off the ice, the slide is over and the kid settles with its stopping clip.
pub(super) const END_SPEED: f32 = 10.0;
/// How fast the body turns to face where it goes while it slides, radians a second. Slower than
/// on foot, so a kid is seen going a little sideways through a turn.
pub(super) const BODY_TURN: f32 = 3.0;
/// The clip that brings a slide to a stop, `slideToStopSlow` at 25 frames of 30 a second.
pub(super) const STOP_SECS: f32 = 0.83;
/// The clip that takes a kid from landing into a slide, `jumpToSlide` at 9 frames.
pub(super) const ENTER_SECS: f32 = 0.30;
/// A turn at least this fast, at a slide's pace, makes the sound of a sharp turn, and not again
/// for [`CURVE_GAP`] seconds.
pub(super) const CURVE_RATE: f32 = 1.0;
pub(super) const CURVE_GAP: f32 = 0.9;

fn rotate(v: Vec2, by: f32) -> Vec2 {
    let (s, c) = by.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// The velocity of a kid on ice after `dt` seconds. `want` is the stick, no longer than 1, and
/// `top` the speed it asks for.
///
/// The way of going turns toward the stick at [`TURN`] and the speed is kept: it grows by
/// [`ACCEL`] while the stick pushes along it, falls by [`BRAKE`] when it pushes against it, and
/// with the stick let go it only falls by [`COAST`] and [`DRAG`].
pub(super) fn on_ice(vel: Vec2, want: Vec2, top: f32, dt: f32) -> Vec2 {
    let speed = vel.length();
    let held = want.length_squared() > 0.01;
    if !held {
        let left = (speed - (COAST + DRAG * speed) * dt).max(0.0);
        return if speed > 1e-3 { vel / speed * left } else { Vec2::ZERO };
    }
    let wish = want.normalize();
    if speed < 0.5 {
        // From rest the kid sets off the way the stick points.
        return wish * (speed + ACCEL * dt).min(top);
    }
    let dir = vel / speed;
    let angle = dir.angle_to(wish);
    let dir = rotate(dir, angle.clamp(-TURN * dt, TURN * dt));
    let along = dir.dot(wish);
    let new = if along < 0.0 {
        speed - BRAKE * dt
    } else if speed < top {
        (speed + ACCEL * dt * along.max(0.2)).min(top)
    } else {
        // Faster than the stick asks for: only the ice slows it, down to what the stick asks.
        (speed - (COAST + DRAG * speed) * dt).max(top)
    };
    dir * new.max(0.0)
}

/// The velocity of a kid that slides on from ice onto other ground: the speed bleeds away, and
/// the way of going can still be bent a little. `keep` is the speed a held stick lets it fall to
/// (a walk or a run), 0 for a kid whose stick is let go.
pub(super) fn off_ice(vel: Vec2, want: Vec2, keep: f32, dt: f32) -> Vec2 {
    let speed = vel.length();
    if speed < 1e-3 {
        return Vec2::ZERO;
    }
    let mut dir = vel / speed;
    if want.length_squared() > 0.01 {
        let angle = dir.angle_to(want.normalize());
        dir = rotate(dir, angle.clamp(-TURN * 1.5 * dt, TURN * 1.5 * dt));
    }
    let lost = (SNOW_BRAKE + SNOW_DRAG * speed) * dt;
    dir * (speed - lost).max(keep.min(speed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut v: Vec2, want: Vec2, top: f32, secs: f32) -> Vec2 {
        for _ in 0..(secs * 60.0) as usize {
            v = on_ice(v, want, top, 1.0 / 60.0);
        }
        v
    }

    #[test]
    fn a_slide_keeps_its_speed_and_loses_it_slowly() {
        let start = Vec2::new(0.0, -30.0);
        let after = run(start, Vec2::ZERO, CRUISE, 2.0);
        assert!(after.length() > 18.0 && after.length() < 26.0, "{}", after.length());
        // A slide takes many seconds to stop, far longer than a walk's quarter of a second.
        let late = run(start, Vec2::ZERO, CRUISE, 6.0);
        assert!(late.length() > 1.0, "{}", late.length());
        assert!(run(start, Vec2::ZERO, CRUISE, 12.0).length() < 0.5);
    }

    #[test]
    fn steering_is_limited_and_does_not_throw_the_speed_away() {
        // Going one way at 30 with the stick at right angles: after a second the way has turned
        // by no more than the turn rate allows, and most of the speed is still there.
        let v = run(Vec2::new(0.0, -30.0), Vec2::X, CRUISE, 1.0);
        let turned = Vec2::new(0.0, -1.0).angle_to(v.normalize()).abs();
        assert!(turned <= TURN * 1.02 && turned > TURN * 0.9, "{turned}");
        assert!(v.length() > 26.0, "{}", v.length());
        // And turning all the way round takes seconds.
        let early = run(Vec2::new(0.0, -30.0), Vec2::Y, CRUISE, 0.5);
        assert!(early.y < 0.0, "still going the old way after half a second: {early}");
    }

    #[test]
    fn the_stick_builds_speed_slowly_up_to_the_top() {
        let a = run(Vec2::ZERO, Vec2::NEG_Y, CRUISE, 1.0);
        assert!(a.length() > 10.0 && a.length() < 16.0, "{}", a.length());
        let b = run(Vec2::ZERO, Vec2::NEG_Y, CRUISE, 5.0);
        assert!((b.length() - CRUISE).abs() < 0.1, "{}", b.length());
        let c = run(Vec2::ZERO, Vec2::NEG_Y, TOP, 8.0);
        assert!((c.length() - TOP).abs() < 0.1, "{}", c.length());
    }

    #[test]
    fn pushing_against_the_way_brakes() {
        let v = run(Vec2::new(0.0, -30.0), Vec2::Y, CRUISE, 1.0);
        assert!(v.length() < 30.0 - BRAKE * 0.8 && v.length() > 15.0, "{}", v.length());
    }

    #[test]
    fn off_the_ice_a_slide_stops_in_about_a_second() {
        for start in [20.0f32, 30.0, 52.0] {
            let mut v = Vec2::new(0.0, -start);
            let mut t = 0.0;
            while v.length() > END_SPEED && t < 5.0 {
                v = off_ice(v, Vec2::ZERO, 0.0, 1.0 / 60.0);
                t += 1.0 / 60.0;
            }
            // Down to the speed where the stop clip takes over: well under a second, and the
            // clip's own 0.83 s brings it to rest.
            assert!(t > 0.2 && t < 1.2, "{start}: {t}");
        }
        // With the stick held it falls no lower than a walk.
        let mut v = Vec2::new(0.0, -30.0);
        for _ in 0..240 {
            v = off_ice(v, Vec2::NEG_Y, 15.8, 1.0 / 60.0);
        }
        assert!((v.length() - 15.8).abs() < 0.01, "{}", v.length());
    }
}

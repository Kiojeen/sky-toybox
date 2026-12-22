//! The view that follows a walking kid: how far it draws back for speed, and how it comes round
//! behind the kid while the user leaves it alone.

use super::flight::CRUISE;
use super::mix::{ease, smooth};
use super::Walk;
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// Seconds after the user last turned the view before it starts to come round by itself, and
/// how long it takes to come back in fully.
pub const FOLLOW_AFTER: f32 = 0.8;
pub const FOLLOW_BLEND: f32 = 0.7;

/// How fast the view turns about the kid to come round behind it, radians a second, for a view
/// looking along `cam_yaw` from `distance` at a kid going `vel` (`flying` or not).
///
/// It is as if the view were pulled along on a string: a kid going across the view drags it
/// round by its speed over the distance, and one coming toward it does not swing it at all, so
/// pressing back walks the kid to the camera instead of whipping the view about. Within a
/// quarter turn of behind it also settles straight in behind, quicker in flight, where the kid
/// goes several times as fast and the view has to keep up with its turns.
pub fn swing_rate(cam_yaw: f32, vel: Vec3, distance: f32, flying: bool) -> f32 {
    let speed = Vec3::new(vel.x, 0.0, vel.z).length();
    if speed < 3.0 {
        return 0.0;
    }
    // The yaw at which the view looks along the way the kid goes.
    let want = (-vel.x).atan2(vel.z);
    let off = (want - cam_yaw + PI).rem_euclid(TAU) - PI;
    let string = speed / distance.max(12.0) * off.sin() * if flying { 0.8 } else { 0.5 };
    let settle = if flying { 1.6 * smooth(speed / CRUISE) } else { 0.7 * smooth(speed / 20.0) };
    // Half the sine of twice the angle: the angle itself close to behind, nothing at a quarter turn.
    let behind = if off.cos() > 0.0 { settle * (2.0 * off).sin() * 0.5 } else { 0.0 };
    string + behind
}

/// How much of the view's own following to use, `idle` seconds after the user last turned it.
pub fn follow_share(idle: f32) -> f32 {
    smooth((idle - FOLLOW_AFTER) / FOLLOW_BLEND)
}

impl Walk {
    /// How much more the view should be drawn back and widened this frame (distance, degrees
    /// of field of view) for how fast the kid goes: a little on foot, up to 22 units and eight
    /// degrees in fast flight.
    pub fn camera_pull(&mut self, dt: f32) -> (f32, f32) {
        let speed = self.vel.length();
        let in_flight = self.flying && !self.grounded;
        let fast = if in_flight { smooth((speed - 25.0) / 85.0) } else { 0.25 * smooth((speed - 20.0) / 30.0) };
        // The recording has the view two to three times as far back in flight as on foot.
        let want = [fast * if in_flight { 22.0 } else { 10.0 }, fast * 8.0];
        let by = ease(2.5, dt);
        let step = [(want[0] - self.pull[0]) * by, (want[1] - self.pull[1]) * by];
        self.pull = [self.pull[0] + step[0], self.pull[1] + step[1]];
        (step[0], step[1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_comes_round_behind_and_not_toward() {
        // Looking along +z (yaw 0) at a kid going +z: nothing to do.
        assert!(swing_rate(0.0, Vec3::new(0.0, 0.0, 45.0), 32.0, false).abs() < 1e-4);
        // A kid going across the view to the right (-x is screen right at yaw 0) drags it round
        // toward that way, faster in flight.
        let across = swing_rate(0.0, Vec3::new(-45.0, 0.0, 0.0), 32.0, false);
        let want = (45.0f32).atan2(0.0);
        assert!(across * want > 0.0, "{across} turns toward {want}");
        assert!(swing_rate(0.0, Vec3::new(-45.0, 0.0, 0.0), 32.0, true).abs() > across.abs());
        // A kid coming straight at the view does not swing it.
        assert!(swing_rate(0.0, Vec3::new(0.0, 0.0, -45.0), 32.0, false).abs() < 1e-3);
        // A kid standing still does not either.
        assert_eq!(swing_rate(0.0, Vec3::new(1.0, 0.0, 0.0), 32.0, false), 0.0);
        // Close behind, it settles at a rate that grows with the angle and never overshoots.
        let a = swing_rate(0.0, Vec3::new(-45.0 * 0.1f32.sin(), 0.0, 45.0 * 0.1f32.cos()), 32.0, false);
        let b = swing_rate(0.0, Vec3::new(-45.0 * 0.3f32.sin(), 0.0, 45.0 * 0.3f32.cos()), 32.0, false);
        assert!(a > 0.0 && b > a && a < 0.1 / (1.0 / 60.0), "{a} {b}");
        // Left alone for a moment, the view takes over again.
        assert_eq!(follow_share(0.0), 0.0);
        assert_eq!(follow_share(FOLLOW_AFTER + FOLLOW_BLEND), 1.0);
    }
}

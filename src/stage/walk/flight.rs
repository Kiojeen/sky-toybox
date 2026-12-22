//! In the air: jumping, taking off, flapping, gliding, diving and boosting.
//!
//! There is no key for flight. A press of the jump key in the air flaps and opens the cape, and
//! holding the key on from a jump takes off, as holding jump does in the game. Held in flight,
//! the key flaps again and again while the cape has light. The stick steers along the view, and
//! the view's pitch lifts or drops the nose.

use super::mix::{Key, smooth};
use super::{Beat, FLARE_GAP, GRAVITY, HOLD_SECS, Input, JUMP_QUEUE, Walk, ease, swing};
use glam::{Vec2, Vec3};
use std::f32::consts::PI;

/// Speeds in flight: with the stick held, boosting, diving, and with nothing held.
pub(super) const CRUISE: f32 = 55.0;
pub(super) const BOOST: f32 = 88.0;
pub(super) const DIVE: f32 = 115.0;
pub(super) const DRIFT: f32 = 16.0;
/// How fast a diving kid falls.
const FALL: f32 = -85.0;
/// The fastest a held key climbs, units a second: the game caps its hold to rise at 2.7 m/s.
const HOLD_RISE: f32 = 27.0;
const FLAP_LIFT: f32 = 34.0;
const FLAP_PUSH: f32 = 22.0;
/// The lift of taking off with the key held, a little less than a flap's.
const TAKE_OFF_LIFT: f32 = 22.0;
/// A flap takes as long as the game's flap clips, 11 or 12 frames at 30 a second.
pub(super) const FLAP_SECS: f32 = 0.40;
/// Light spent on a flap, a second of boosting and a second of diving; and what comes back a
/// second on the ground.
pub(super) const FLAP_COST: f32 = 1.0;
const BOOST_COST: f32 = 0.5;
const DIVE_COST: f32 = 0.85;
pub(super) const RECHARGE: f32 = 0.45;
/// How fast a kid in flight can turn, radians a second: at cruising speed, a turn all the way
/// round takes 1.3 s, as a wide banked curve; hovering, it can turn on the spot.
const TURN_FAST: f32 = 2.4;
const TURN_SLOW: f32 = 5.0;

impl Walk {
    /// Jumps, takes off and flaps, as the key asks.
    pub(super) fn launch(&mut self, input: &Input, moving: bool, want_dir: Vec3) {
        if input.jump_just_pressed {
            self.jump_queue = JUMP_QUEUE;
        }
        if self.grounded || self.coyote_timer > 0.0 {
            if self.jump_queue > 0.0 && self.crouch <= 0.0 {
                self.jump(input);
            }
            return;
        }
        // Held past the high jump, the key opens the cape and takes the kid up.
        if !self.flying && self.held_since_jump && self.airborne >= HOLD_SECS && self.wing_energy >= FLAP_COST {
            self.take_off();
            return;
        }
        // Held, the key flaps again as soon as the last flap is done; pressed, it flaps at once.
        let again = input.jump_held && self.flying && self.airborne > 0.2;
        if (input.jump_just_pressed || again) && self.wing_energy >= FLAP_COST && self.flap_cooldown <= 0.0 {
            let power = (0.6 + 0.4 * self.wing_energy / self.max_wing_energy.max(1.0)).clamp(0.6, 1.0);
            self.wing_energy = (self.wing_energy - FLAP_COST).max(0.0);
            // The press in the air is the flap, not a second jump.
            self.jump_queue = 0.0;
            // A press is a sharp flap; the flaps of a held key only keep up the climb.
            let top = if input.jump_just_pressed { FLAP_LIFT * power + 6.0 } else { HOLD_RISE };
            self.vel.y = (self.vel.y.max(0.0) + FLAP_LIFT * power).min(top);
            let ahead = if moving { want_dir } else { self.facing() };
            self.vel.x += ahead.x * FLAP_PUSH * power;
            self.vel.z += ahead.z * FLAP_PUSH * power;
            self.open_cape();
            self.beats.push(Beat::Flap { power });
        }
    }

    fn take_off(&mut self) {
        self.wing_energy = (self.wing_energy - FLAP_COST).max(0.0);
        self.vel.y = (self.vel.y.max(0.0) + TAKE_OFF_LIFT).min(HOLD_RISE);
        self.held_since_jump = false;
        self.jump_queue = 0.0;
        self.open_cape();
        self.beats.push(Beat::Lift);
    }

    fn open_cape(&mut self) {
        self.flying = true;
        self.glide_mode = true;
        self.flap_timer = FLAP_SECS;
        self.flap_cooldown = FLAP_SECS * 0.9;
        self.mix.restart(Key::Flap);
    }

    /// Gliding, flapping and diving. Returns the way the kid is going.
    pub(super) fn fly(&mut self, dt: f32, input: &Input, moving: bool, want_dir: Vec3, cam_pitch: f32) -> Vec3 {
        let diving = self.glide_mode && input.dive_held;
        let boosting = !diving && moving && input.boost && self.wing_energy > 0.05;
        let speed = self.horizontal();
        // Nearly still in the air, the kid sets off the way it is asked to, whichever way it faces.
        let along = if speed > DRIFT * 0.5 {
            Vec3::new(self.vel.x, 0.0, self.vel.z) / speed
        } else if moving {
            want_dir
        } else {
            self.facing()
        };
        // Raising the view lifts the nose and lowering it drops it, from the view the walk
        // started with: a climb costs speed and a drop gains it.
        let tilt = if self.glide_mode && !diving && speed > 20.0 { (-(cam_pitch - 0.22).to_degrees() * 0.35).clamp(-14.0, 14.0) } else { 0.0 };
        let target = if diving {
            DIVE
        } else if moving {
            (if boosting { BOOST } else { CRUISE }) - tilt * 1.2
        } else {
            DRIFT
        };
        // Wings catch the air: speed builds over a second or two and is lost a little slower.
        let new_speed = speed + (target - speed) * ease(if target > speed { 1.5 } else { 0.8 }, dt);
        let way = if moving {
            let most = (TURN_SLOW + (TURN_FAST - TURN_SLOW) * smooth(speed / CRUISE)) * if diving { 0.7 } else { 1.0 };
            let turned = swing(Vec2::new(along.x, along.z), Vec2::new(want_dir.x, want_dir.z), ease(4.0, dt), 0.0, most * dt);
            Vec3::new(turned.x, 0.0, turned.y).normalize_or(want_dir)
        } else {
            along
        };
        self.vel.x = way.x * new_speed;
        self.vel.z = way.z * new_speed;
        if diving != self.was_diving {
            self.beats.push(Beat::Dive { down: diving });
            self.was_diving = diving;
        }
        if boosting && !self.was_boosting {
            self.beats.push(Beat::Boost);
        }
        self.was_boosting = boosting;
        if diving {
            self.vel.y += (FALL - self.vel.y) * ease(2.2, dt);
            if moving {
                self.wing_energy = (self.wing_energy - dt * DIVE_COST).max(0.0);
                if self.wing_energy <= 0.0 {
                    self.glide_mode = false;
                }
            }
        } else if self.glide_mode {
            if boosting {
                self.wing_energy = (self.wing_energy - dt * BOOST_COST).max(0.0);
            }
            // Open wings sink slowly, and the key held climbs while the cape has light.
            let rising = input.jump_held && self.wing_energy >= FLAP_COST;
            let want = if rising { HOLD_RISE } else { glide_sink(speed, moving) + tilt };
            self.vel.y += (want - self.vel.y) * ease(1.5, dt);
        } else {
            self.vel.y -= GRAVITY * dt;
        }
        if moving { want_dir } else { along }
    }

    /// How the body lies in flight, degrees of pitch and roll: forward the faster it goes, more
    /// again in a dive, upright to hover, to climb on a flap and to set down on the ground.
    pub(super) fn flight_lean(&self, speed: f32) -> (f32, f32) {
        let level = smooth(speed / CRUISE);
        let lean = if self.glide_mode && self.vel.y < -40.0 { -80.0 } else { -66.0 * level - 10.0 * smooth(speed / 8.0) };
        let rise = 30.0 * smooth(self.vel.y / 30.0) * (1.0 - 0.5 * level);
        let flare = if self.vel.y < 0.0 { smooth(1.0 - self.gap / FLARE_GAP) * 55.0 } else { 0.0 };
        ((lean + rise + flare).clamp(-85.0, 12.0), (self.turning * 7.0).clamp(-32.0, 32.0))
    }

    /// The poses of a flight: one in the middle, and the others as the kid moves away from it.
    pub(super) fn flight_poses(&self, want: &mut Vec<(Key, f32)>, input: &Input, moving: bool) {
        let speed = self.horizontal();
        let diving = self.glide_mode && input.dive_held;
        let forward = smooth(speed / CRUISE) * 0.9;
        let up = smooth(self.vel.y / 24.0);
        let down = if diving { 0.0 } else { smooth(-self.vel.y / 24.0) * 0.8 };
        let bank = (self.roll_deg.abs() / 26.0).clamp(0.0, 0.8);
        let (bank_left, bank_right) = if self.roll_deg > 0.0 { (bank, 0.0) } else { (0.0, bank) };
        // A flap rises and falls over its length, a little ahead of the lift it gives.
        let flap = if self.flap_timer > 0.0 { (PI * (1.0 - self.flap_timer / FLAP_SECS)).sin().max(0.0) } else { 0.0 };
        let boost = if self.was_boosting && moving { 0.6 } else { 0.0 };
        let brake = if !moving && speed > DRIFT * 1.6 { smooth((speed - DRIFT) / CRUISE) * 0.7 } else { 0.0 };
        let dive = if diving { 1.0 } else { 0.0 };
        // Close to the ground and going down, the kid sets itself for the landing.
        let flare = if self.vel.y < 0.0 && !diving { smooth(1.0 - self.gap / FLARE_GAP) * 0.9 } else { 0.0 };
        let others = [forward, up, down, bank_left, bank_right, boost, brake, dive, flare];
        let rest = (1.0 - others.iter().sum::<f32>() * 0.6).clamp(0.15, 1.0);
        want.extend([
            (Key::Hover, rest),
            (Key::Forward, forward),
            (Key::Climb, up),
            (Key::Sink, down),
            (Key::BankLeft, bank_left),
            (Key::BankRight, bank_right),
            (Key::Boost, boost),
            (Key::Brake, brake),
            (Key::Dive, dive),
            (Key::Flare, flare),
            (Key::Flap, flap * 1.4),
        ]);
    }
}

/// How fast open wings sink at a horizontal speed of `speed`, units a second. The game holds a
/// glide's fall to at most 0.5 to 5 units a second with the stick let go, more the faster it
/// goes from 10 to 25, and to at most 8 with the stick held, easing to 5 from 35 to 85.
pub(super) fn glide_sink(speed: f32, moving: bool) -> f32 {
    if moving {
        -8.0 + 3.0 * ((speed - 35.0) / 50.0).clamp(0.0, 1.0)
    } else {
        -(0.5 + 4.5 * ((speed - 10.0) / 15.0).clamp(0.0, 1.0))
    }
}

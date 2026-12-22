//! On foot: setting off, turning, stopping, the slide's state, and the legs.
//!
//! The walk, the jog and the run are mixed by speed, and all three are kept on one beat: the
//! walk and the jog are a cycle of two steps, and the run's clip is three such cycles, its feet
//! coming down at the same places in each third (frames 6 and 16 of every 20). So one place in
//! the cycle drives all of them, and a foot of the jog lands with a foot of the run.

use super::mix::{Key, smooth};
use super::{Beat, Feet, Input, Stop, Walk, crossed, ease, slide, swing};
use crate::stage::play::{JOG_CLIP_SPEED, RUN_CLIP_SPEED, WALK_CLIP_SPEED};
use glam::{Vec2, Vec3};

/// Ground covered in one pass of each clip at its own pace: its length in seconds at that pace
/// times its speed.
pub(crate) const WALK_STRIDE: f32 = WALK_CLIP_SPEED * 0.667;
pub(crate) const JOG_STRIDE: f32 = JOG_CLIP_SPEED * 0.633;
pub(crate) const RUN_STRIDE: f32 = RUN_CLIP_SPEED * 2.0;
/// The kid fully leaves its feet below this, fully stands above it.
pub(super) const STAND_BELOW: f32 = 5.0;

/// Speed gained a second when setting off, and lost a second when slowing with no clip to wait
/// for. A run is reached in 0.6 s, a walk in a fifth of a second.
pub(super) const START_ACCEL: f32 = 75.0;
pub(super) const EASE_OFF: f32 = 130.0;
/// Slowing down after a landing from flight, which is gentler than letting go of the keys.
pub(super) const SKID_EASE: f32 = 60.0;
pub(super) const SKID_SECS: f32 = 0.7;
/// How the way of going comes round to the stick: this share of the angle a second, and no less
/// than [`TURN_LEAST`] radians a second, so that a kid asked to go back turns in a quarter of a
/// second instead of carrying on the old way.
const TURN_EASE: f32 = 12.0;
const TURN_LEAST: f32 = 9.0;

/// Length of the stopping clips at their own pace: walk, jog and run.
const STOP_SECS: [f32; 3] = [0.484, 0.62, 0.45];

/// The shares of the walk, the jog and the run for a speed.
pub(crate) fn gaits_at(speed: f32) -> [f32; 3] {
    if speed <= WALK_CLIP_SPEED {
        [1.0, 0.0, 0.0]
    } else if speed < JOG_CLIP_SPEED {
        let t = (speed - WALK_CLIP_SPEED) / (JOG_CLIP_SPEED - WALK_CLIP_SPEED);
        [1.0 - t, t, 0.0]
    } else if speed < RUN_CLIP_SPEED {
        let t = (speed - JOG_CLIP_SPEED) / (RUN_CLIP_SPEED - JOG_CLIP_SPEED);
        [0.0, 1.0 - t, t]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Ground covered by one cycle of two steps at a speed: each clip's own, by its share, so the
/// mixed legs cover what the kid does.
pub(crate) fn stride_at(speed: f32) -> f32 {
    let [walk, jog, run] = gaits_at(speed);
    walk * WALK_STRIDE + jog * JOG_STRIDE + run * RUN_STRIDE / 3.0
}

/// The speed the keys ask for on foot.
pub(super) fn pace(input: &Input) -> f32 {
    if input.walk { WALK_CLIP_SPEED } else { RUN_CLIP_SPEED }
}

impl Walk {
    /// Where the run's clip is, 0 to 1 over its three cycles.
    pub(super) fn bound(&self) -> f32 {
        (f32::from(self.laps % 3) + self.step) / 3.0
    }

    /// Walking, running and falling without wings. Returns the way the kid is going.
    pub(super) fn run(&mut self, dt: f32, input: &Input, moving: bool, want_dir: Vec3) -> Vec3 {
        let speed = self.horizontal();
        let along = if speed > 0.5 { Vec3::new(self.vel.x, 0.0, self.vel.z) / speed } else { want_dir };
        if self.grounded && (self.icy || self.sliding) {
            return self.slide(dt, input, moving, want_dir, along);
        }
        if self.grounded {
            // A kid that is let go of in full stride takes a few steps to stand.
            if moving {
                self.stop = None;
            } else if self.moved && speed > STAND_BELOW * 2.0 && self.stop.is_none() && self.skid <= 0.0 {
                self.stop = Some(self.stop_clip(speed));
            }
            if let Some(stop) = &mut self.stop {
                stop.secs += dt;
                if stop.secs >= stop.length {
                    self.stop = None;
                }
            }
            let top = pace(input);
            // Facing away from where the stick points, a kid turns before it sets off.
            let facing = (-self.yaw.sin() * want_dir.x - self.yaw.cos() * want_dir.z).max(0.0);
            let bent = if self.crouch > 0.0 { 0.3 } else { 1.0 };
            let target = if moving { top * (0.4 + 0.6 * facing) * bent } else { 0.0 };
            let ease_by = match (&self.stop, moving) {
                // The stop loses its speed evenly and is still when its clip ends.
                (Some(stop), _) => stop.from / stop.length.max(0.1),
                (None, _) if self.skid > 0.0 => SKID_EASE,
                (None, true) if target < speed => EASE_OFF,
                (None, true) => START_ACCEL,
                (None, false) => EASE_OFF,
            };
            let new_speed = if target > speed { (speed + ease_by * dt).min(target) } else { (speed - ease_by * dt).max(target) };
            let way = if moving {
                let turned = swing(Vec2::new(along.x, along.z), Vec2::new(want_dir.x, want_dir.z), ease(TURN_EASE, dt), TURN_LEAST * dt, f32::MAX);
                Vec3::new(turned.x, 0.0, turned.y).normalize_or(want_dir)
            } else {
                along
            };
            self.vel.x = way.x * new_speed;
            self.vel.z = way.z * new_speed;
            self.vel.y = 0.0;
            self.moved = new_speed > 1.0;
        } else {
            // In the air the push of the stick is small beside what the kid carries, and a kid that
            // jumped out of a slide carries all of it.
            let top = if input.walk { WALK_CLIP_SPEED } else { RUN_CLIP_SPEED * 0.8 };
            let top = if self.air_carry { top.max(speed) } else { top };
            let goal = if moving { want_dir * top } else { along * speed };
            let pull = ease(if self.air_carry { 0.5 } else if moving { 3.2 } else { 0.4 }, dt);
            self.vel.x += (goal.x - self.vel.x) * pull;
            self.vel.z += (goal.z - self.vel.z) * pull;
            // The key held up keeps the rise going a little longer; gravity is back for the fall.
            let lift = if input.jump_held && self.vel.y > 0.0 && self.rise_held < super::HOLD_SECS { super::HOLD_LIFT } else { 0.0 };
            self.rise_held += if input.jump_held && self.vel.y > 0.0 { dt } else { super::HOLD_SECS };
            self.vel.y -= super::GRAVITY * (1.0 - lift) * dt;
            self.vel.y = self.vel.y.max(-110.0);
        }
        if moving { want_dir } else { along }
    }

    /// Starts the slide pose, from a landing or from ice under a walking kid.
    pub(super) fn begin_slide(&mut self, from_air: bool) {
        if !self.sliding {
            self.sliding = true;
            self.slide_left = self.step < 0.5;
            self.slide_off = 0.0;
            self.stop = None;
            self.beats.push(Beat::SlideStart);
        }
        if from_air {
            self.slide_enter = slide::ENTER_SECS;
        }
    }

    /// One frame on ice, or sliding on past it: the speed is kept, steering is slow, and off the
    /// ice the speed bleeds away until the kid stops with the game's own clip.
    fn slide(&mut self, dt: f32, input: &Input, moving: bool, want_dir: Vec3, along: Vec3) -> Vec3 {
        let vel = Vec2::new(self.vel.x, self.vel.z);
        let want = if moving { Vec2::new(want_dir.x, want_dir.z) } else { Vec2::ZERO };
        let top = if input.walk { slide::CRUISE } else { slide::TOP };
        let was = vel.length();
        let vel = if self.icy {
            self.slide_off = 0.0;
            slide::on_ice(vel, want, top, dt)
        } else {
            // A stick held lets the kid fall to a walk or a run and no lower.
            let keep = if moving { pace(input) } else { 0.0 };
            self.slide_off += dt;
            slide::off_ice(vel, want, keep, dt)
        };
        let speed = vel.length();
        self.vel = Vec3::new(vel.x, 0.0, vel.y);
        self.moved = speed > 1.0;
        if self.icy {
            if !self.sliding && speed > slide::BEGIN {
                self.begin_slide(false);
            } else if self.sliding && speed < slide::REST && !moving {
                self.sliding = false;
            }
        } else if self.sliding {
            let held_at_pace = moving && speed <= pace(input) * 1.02;
            if held_at_pace {
                // Back on foot at the pace of the stick, with no clip to wait for.
                self.sliding = false;
            } else if speed < slide::END_SPEED {
                self.sliding = false;
                if !moving {
                    let key = if self.slide_left { Key::SlideStopL } else { Key::SlideStopR };
                    self.stop = Some(Stop { key, secs: 0.0, length: slide::STOP_SECS, from: speed });
                }
            }
        }
        // A sharp turn at pace has a sound of its own.
        if self.sliding && self.curve_wait <= 0.0 && self.turning.abs() > slide::CURVE_RATE && speed > 15.0 && was > 15.0 {
            self.curve_wait = slide::CURVE_GAP;
            self.beats.push(Beat::SlideCurve);
        }
        if moving { want_dir } else { along }
    }

    /// The stop for the foot that is forward and the gait the kid was in.
    fn stop_clip(&self, speed: f32) -> Stop {
        let left = self.step < 0.5;
        let [walk, jog, _] = gaits_at(speed);
        let (key, length) = if walk >= 0.5 {
            (if left { Key::StopWalkL } else { Key::StopWalkR }, STOP_SECS[0])
        } else if jog >= 0.5 {
            (if left { Key::StopJogL } else { Key::StopJogR }, STOP_SECS[1])
        } else {
            (if left { Key::StopRunL } else { Key::StopRunR }, STOP_SECS[2])
        };
        Stop { key, secs: 0.0, length, from: speed }
    }

    /// Moves the legs on by the ground covered, and says where a foot came down.
    pub(super) fn advance(&mut self, dt: f32, feet: &Feet) {
        if !self.grounded || self.sliding {
            return;
        }
        let speed = self.horizontal();
        let (step, bound) = (self.step, self.bound());
        let on = self.step + speed * dt / stride_at(speed);
        if on >= 1.0 {
            self.laps = (self.laps + on.floor() as u8) % 3;
        }
        self.step = on.rem_euclid(1.0);
        if speed < STAND_BELOW * 0.5 || self.stop.is_some() {
            return;
        }
        let [_, _, run] = gaits_at(speed);
        let loud = (speed / RUN_CLIP_SPEED).clamp(0.2, 1.0);
        // The feet that count are the ones of the clip that is most of the picture; they are on
        // the same beat, so the change from one to the other neither drops a foot nor adds one.
        let (cycle, marks, now) = if run >= 0.5 { (bound, &feet.run, self.bound()) } else { (step, &feet.walk, self.step) };
        // Never two feet closer than a third of a step at this pace.
        let least = stride_at(speed) / speed.max(1.0) / 2.0 / 3.0;
        for (i, mark) in marks.iter().enumerate() {
            if crossed(cycle, now, *mark) && self.since_foot >= least {
                self.since_foot = 0.0;
                self.beats.push(Beat::Foot { left: i % 2 == 0, run: run >= 0.5, loud });
            }
        }
    }

    /// The walk, the jog and the run mixed by speed, leaning into a turn.
    pub(super) fn ground_poses(&self, want: &mut Vec<(Key, f32)>) {
        let speed = self.horizontal();
        let still = 1.0 - smooth(speed / STAND_BELOW);
        let [walk, jog, run] = gaits_at(speed);
        let lean = if speed > STAND_BELOW { (self.turning.abs() / 5.0).clamp(0.0, 0.7) } else { 0.0 };
        let (lean_walk, lean_jog) = if self.turning > 0.0 { (Key::WalkLeft, Key::JogLeft) } else { (Key::WalkRight, Key::JogRight) };
        let moving_share = 1.0 - still;
        want.push((Key::Idle, still));
        want.push((Key::Walk, moving_share * walk * (1.0 - lean)));
        want.push((lean_walk, moving_share * walk * lean));
        want.push((Key::Jog, moving_share * jog * (1.0 - lean)));
        want.push((lean_jog, moving_share * jog * lean));
        want.push((Key::Run, moving_share * run));
    }
}

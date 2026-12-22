//! The kid as the user steers it: walking, jumping and flying, and the game's clips that show it.
//!
//! Speeds are studio units a second; the kid is about 15 tall and a level is drawn ten times its
//! size in metres. The game's walk and run clips cover [`WALK_CLIP_SPEED`] and [`RUN_CLIP_SPEED`]
//! when played at their own pace, so the kid moves at those speeds and its feet stay on the
//! ground. In between the walk turns into a jog and the jog into a run as the speed rises, each
//! clip taking its share of the picture ([`Mix`]), all of them on one beat (`ground.rs`).
//!
//! On ice the kid slides instead (`slide.rs`): it keeps its speed, steers a little and takes
//! about a second to stop once it is off the ice.
//!
//! The kid in flight has no clip of its own: the game keeps single poses for gliding forward,
//! banking, climbing, falling and diving, and mixes them by how the kid is moving (`flight.rs`).
//! `docs/movement.md` has the numbers and what they were measured against.
//!
//! Every easing here is by `1 - e^(-rate dt)`, so a second is the same at 30 frames as at 144.

mod beats;
mod camera;
mod flight;
mod ground;
mod mix;
mod slide;
mod terrain;

pub use beats::{Beat, Feet, crossed};
pub use camera::{follow_share, swing_rate};
pub(super) use ground::{JOG_STRIDE, RUN_STRIDE, WALK_STRIDE};
pub use mix::{Key, Mix};
#[cfg(test)]
pub use terrain::Flat;
pub use terrain::{HEIGHT, RADIUS, STEP, Terrain};

use super::clips::Part;
use super::play::{Gaits, Input};
use data::world::surface::Surface;
use glam::{Vec2, Vec3};
use mix::{ease, smooth};
use render::camera::OrbitCamera;
use std::f32::consts::{PI, TAU};

/// Units a second squared. The game's kid falls at 0.6 of the Earth's gravity, 5.886 m/s², and
/// a unit is a tenth of a metre.
const GRAVITY: f32 = 58.86;
const JUMP: f32 = 25.0;
/// Holding the key keeps the kid rising a little longer, as the game's `kHoldToRise` says: this
/// share of gravity is held off for up to [`HOLD_SECS`].
const HOLD_LIFT: f32 = 0.55;
const HOLD_SECS: f32 = 0.3;
/// A press of the jump key this long before touching down still jumps (the game's
/// `kJumpQueueTime`, 0.30 s), and one this long after leaving an edge does too.
const JUMP_QUEUE: f32 = 0.30;
const COYOTE: f32 = 0.14;
/// A fall at least this fast bends the knees.
const HARD_LANDING: f32 = 32.0;
const CROUCH_SECS: f32 = 0.30;
/// The fastest the body turns, radians a second: a turn about on the spot takes a sixth of a
/// second, and is seen as a turn instead of a flick from one frame to the next.
const BODY_TURN_MOST: f32 = 20.0;
/// A change of height between two frames larger than this is a step, not a slope.
const STEP_SMOOTHED: f32 = 0.8;
/// Within this height of the ground a kid in flight sets itself to land.
const FLARE_GAP: f32 = 16.0;

/// Length of the clips that are played once, at their own pace.
const LEAP_SECS: f32 = 0.12;
const RISE_SECS: f32 = 0.48;
const DROP_SECS: f32 = 0.28;

/// A stop begun with one foot or the other forward, until it is done.
#[derive(Clone, Copy, Debug)]
struct Stop {
    key: Key,
    secs: f32,
    length: f32,
    /// The speed it began at, which it loses evenly over its length.
    from: f32,
}

/// What the kid is doing in the air, for what is drawn and heard around it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub vel: Vec3,
    pub flying: bool,
    pub diving: bool,
    pub boosting: bool,
    /// How much light the cape has left, 0 to 1.
    pub light: f32,
    /// Sliding along the ground.
    pub sliding: bool,
}

/// The kid while the user walks it.
#[derive(Clone, Debug)]
pub struct Walk {
    pub kid: u64,
    /// What the camera looked at before, to go back to.
    pub(super) before: OrbitCamera,
    pub(super) start: Vec3,
    pub pos: Vec3,
    /// How far the kid has just been lifted by a step it climbed (or dropped by one it went
    /// down), which the picture makes up smoothly: the kid is drawn at `pos.y - lag`.
    lag: f32,
    vel: Vec3,
    pub(super) yaw: f32,
    pub(super) pitch_deg: f32,
    pub(super) roll_deg: f32,
    grounded: bool,
    /// Jumping still works this long after stepping off an edge.
    coyote_timer: f32,
    /// A press of the jump key waits this long for the ground.
    jump_queue: f32,
    /// How long the key has held a rise, and whether it has been held without a break since the
    /// jump, which takes the kid up into flight.
    rise_held: f32,
    held_since_jump: bool,
    flying: bool,
    glide_mode: bool,
    /// Flaps left, as the light on a cape.
    pub wing_energy: f32,
    pub max_wing_energy: f32,
    flap_timer: f32,
    flap_cooldown: f32,
    /// How far through a cycle of two steps the legs are, 0 to 1, and which of three cycles it
    /// is: the run's clip holds three, so its place is `(laps + step) / 3`.
    step: f32,
    laps: u8,
    /// Seconds since a foot was last heard, so that none is heard twice.
    since_foot: f32,
    /// How fast the body turns, radians a second, for leaning into a turn.
    turning: f32,
    /// Seconds in the air, and since the fall began.
    airborne: f32,
    falling: f32,
    stop: Option<Stop>,
    moved: bool,
    /// Knees bent after a hard landing, and the slide that follows one from flight.
    crouch: f32,
    skid: f32,
    was_diving: bool,
    was_boosting: bool,
    /// Height over the ground below.
    gap: f32,
    /// The ground last stood on.
    pub surface: Option<Surface>,
    /// What the ground under the kid is this frame, when the scene says; and whether the kid
    /// slides on it, for it is ice or the user asked for ice everywhere.
    underfoot: Option<Surface>,
    icy: bool,
    /// Sliding: the kid is shown crouched and keeps its speed. With the foot that is forward, the
    /// time since it left the ice, how long the clip that took it into the slide has left, and
    /// time until a sharp turn may sound again.
    sliding: bool,
    slide_left: bool,
    slide_off: f32,
    slide_enter: f32,
    curve_wait: f32,
    /// A jump or a fall that began in a slide carries its speed through the air.
    air_carry: bool,
    /// How far the view has been drawn back and widened for speed, which is given back as the
    /// speed falls. The user's own zoom is kept: only changes are applied.
    pull: [f32; 2],
    /// Seconds since the user last turned the view, which comes round behind the kid by itself
    /// a moment later.
    pub(super) looked: f32,
    /// What happened since the last call of [`Walk::take_beats`].
    beats: Vec<Beat>,
    mix: Mix,
    /// Which clips were wanted, and how much, as of the last step.
    shown: Vec<(Key, f32)>,
}

impl Walk {
    pub(super) fn new(kid: u64, pos: Vec3, yaw_deg: f32, before: OrbitCamera) -> Self {
        Self {
            kid,
            before,
            start: pos,
            pos,
            lag: 0.0,
            vel: Vec3::ZERO,
            yaw: yaw_deg.to_radians(),
            pitch_deg: 0.0,
            roll_deg: 0.0,
            grounded: true,
            coyote_timer: 0.0,
            jump_queue: 0.0,
            rise_held: 0.0,
            held_since_jump: false,
            flying: false,
            glide_mode: false,
            wing_energy: 8.0,
            max_wing_energy: 8.0,
            flap_timer: 0.0,
            flap_cooldown: 0.0,
            step: 0.0,
            laps: 0,
            since_foot: 1.0,
            turning: 0.0,
            airborne: 0.0,
            falling: 0.0,
            stop: None,
            moved: false,
            crouch: 0.0,
            skid: 0.0,
            was_diving: false,
            was_boosting: false,
            gap: 0.0,
            surface: None,
            underfoot: None,
            icy: false,
            sliding: false,
            slide_left: true,
            slide_off: 0.0,
            slide_enter: 0.0,
            curve_wait: 0.0,
            air_carry: false,
            pull: [0.0; 2],
            looked: f32::MAX,
            beats: Vec::new(),
            mix: Mix::default(),
            shown: Vec::new(),
        }
    }

    /// The clips to show now, mixed.
    pub fn parts(&self, gaits: &Gaits) -> Vec<Part> {
        self.mix.parts(gaits, self.step, self.bound())
    }

    pub fn flying(&self) -> bool {
        self.flying
    }

    pub fn velocity(&self) -> Vec3 {
        self.vel
    }

    /// Whether the kid is on ice, or the scene asks for ice everywhere.
    pub fn icy(&self) -> bool {
        self.icy
    }

    /// Whether the kid is shown sliding.
    pub fn sliding(&self) -> bool {
        self.sliding && self.grounded
    }

    /// Where the kid is drawn: on the ground it follows, a step at a time, what it climbs.
    pub fn shown(&self) -> Vec3 {
        self.pos - Vec3::Y * self.lag
    }

    /// What is happening in the air.
    pub fn motion(&self) -> Motion {
        Motion {
            vel: self.vel,
            flying: self.flying && !self.grounded,
            diving: self.was_diving,
            boosting: self.was_boosting,
            light: (self.wing_energy / self.max_wing_energy.max(1.0)).clamp(0.0, 1.0),
            sliding: self.sliding(),
        }
    }

    /// What happened since the last call.
    pub fn take_beats(&mut self) -> Vec<Beat> {
        std::mem::take(&mut self.beats)
    }

    fn horizontal(&self) -> f32 {
        Vec3::new(self.vel.x, 0.0, self.vel.z).length()
    }

    /// Moves the kid by one frame of `dt` seconds. `cam_yaw` and `cam_pitch` are the view's, which
    /// the keys are relative to.
    pub fn step(&mut self, dt: f32, cam_yaw: f32, cam_pitch: f32, input: &Input, world: &dyn Terrain, feet: &Feet) {
        let dt = dt.clamp(0.001, 0.05);
        if input.endless_flaps {
            self.wing_energy = self.max_wing_energy;
        }
        self.flap_timer = (self.flap_timer - dt).max(0.0);
        self.flap_cooldown = (self.flap_cooldown - dt).max(0.0);
        self.crouch = (self.crouch - dt).max(0.0);
        self.skid = (self.skid - dt).max(0.0);
        self.slide_enter = (self.slide_enter - dt).max(0.0);
        self.curve_wait = (self.curve_wait - dt).max(0.0);
        self.since_foot += dt;
        self.icy = input.icy_ground || self.underfoot.is_some_and(Surface::slippery);
        self.jump_queue = (self.jump_queue - dt).max(0.0);
        self.coyote_timer = if self.grounded { COYOTE } else { (self.coyote_timer - dt).max(0.0) };
        self.held_since_jump &= input.jump_held;

        // The camera looks along (-sin yaw, 0, cos yaw) on the ground plane; screen right is that
        // turned a quarter to the right.
        let cam_fwd = Vec3::new(-cam_yaw.sin(), 0.0, cam_yaw.cos()).normalize_or_zero();
        let cam_right = cam_fwd.cross(Vec3::Y).normalize_or_zero();
        let want_dir = (cam_fwd * input.forward + cam_right * input.right).normalize_or_zero();
        let moving = want_dir.length_squared() > 0.01;

        self.launch(input, moving, want_dir);
        let vel_before = self.vel;
        let steered = if self.flying { self.fly(dt, input, moving, want_dir, cam_pitch) } else { self.run(dt, input, moving, want_dir) };
        self.turn_to(dt, steered, moving, want_dir);
        let (was_air, was_flying, fall) = (!self.grounded, self.flying, -self.vel.y);

        // The mean of the speeds at the start and the end of the frame: a jump goes as high at
        // 30 frames a second as at 144.
        self.pos += (vel_before + self.vel) * 0.5 * dt;
        // Walls: the kid slides along them, and what it was going into is lost.
        if let Some(to) = world.push(self.pos) {
            let by = to - self.pos;
            let out = Vec3::new(by.x, 0.0, by.z).normalize_or_zero();
            self.pos = Vec3::new(to.x, self.pos.y, to.z);
            let into = self.vel.dot(out).min(0.0);
            self.vel -= out * into;
        }
        let ground = world.ground(self.pos.x, self.pos.z, self.pos.y + STEP);
        let floor_y = ground.map_or(0.0, |g| g.0);
        if let Some((_, s)) = ground {
            self.underfoot = s;
            if s.is_some() {
                self.surface = s;
            }
        }
        let before_y = self.pos.y;
        self.land(floor_y);
        self.gap = (self.pos.y - floor_y).max(0.0);
        // The picture climbs a step over a few frames instead of jumping up it. Slopes, which
        // change the height a little every frame, are followed as they are.
        let rise = self.pos.y - before_y;
        if self.grounded && !was_air && rise.abs() > STEP_SMOOTHED {
            self.lag = (self.lag + rise).clamp(-STEP, STEP);
        }
        self.lag = if self.grounded { self.lag * (1.0 - ease(24.0, dt)) } else { 0.0 };
        if self.lag.abs() < 0.01 {
            self.lag = 0.0;
        }

        if self.grounded {
            if was_air {
                self.touch_down(fall, was_flying);
            }
            self.wing_energy = (self.wing_energy + dt * flight::RECHARGE).min(self.max_wing_energy);
            self.airborne = 0.0;
            self.falling = 0.0;
            self.flying = false;
            self.glide_mode = false;
            self.was_diving = false;
            self.was_boosting = false;
            // A press of the key just before the ground is a jump on arrival.
            if self.jump_queue > 0.0 && self.crouch <= 0.0 {
                self.jump(input);
            }
        } else {
            self.airborne += dt;
            self.falling = if self.vel.y < 0.0 { self.falling + dt } else { 0.0 };
        }
        self.advance(dt, feet);
        self.show(dt, input, moving);
    }

    /// Arriving on the ground after `fall` units a second.
    fn touch_down(&mut self, fall: f32, from_flight: bool) {
        let fall = fall.max(0.0);
        self.beats.push(Beat::Land { speed: fall, loud: (fall / 70.0).clamp(0.15, 1.0) });
        // The foot that lands is the foot that was heard: the next one waits its turn.
        self.since_foot = 0.0;
        self.air_carry = false;
        if self.icy {
            // Ice does not bend the knees or take the speed: the kid lands into a slide.
            self.vel.x *= 0.95;
            self.vel.z *= 0.95;
            if self.horizontal() > slide::BEGIN {
                self.begin_slide(true);
            }
            return;
        }
        if fall > HARD_LANDING {
            self.crouch = CROUCH_SECS;
            let keep = 0.55;
            self.vel.x *= keep;
            self.vel.z *= keep;
        }
        if from_flight {
            self.skid = ground::SKID_SECS;
        }
    }

    /// Leaves the ground by a jump.
    fn jump(&mut self, input: &Input) {
        self.vel.y = JUMP;
        self.grounded = false;
        self.air_carry = self.sliding;
        self.coyote_timer = 0.0;
        self.jump_queue = 0.0;
        self.flying = false;
        self.glide_mode = false;
        self.stop = None;
        self.airborne = 0.0;
        self.rise_held = 0.0;
        self.held_since_jump = input.jump_held;
        self.beats.push(Beat::Jump);
    }

    /// The way the kid faces, along the ground.
    fn facing(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos())
    }

    /// Turns the body toward where it is going, and leans it into the turn.
    fn turn_to(&mut self, dt: f32, going: Vec3, moving: bool, want_dir: Vec3) {
        let speed = self.horizontal();
        let aim = if speed > 2.0 { Vec3::new(self.vel.x, 0.0, self.vel.z) / speed } else if moving { want_dir } else { going };
        if aim.length_squared() > 0.01 && (moving || speed > 2.0) {
            let target = (-aim.x).atan2(-aim.z);
            let diff = (target - self.yaw + PI).rem_euclid(TAU) - PI;
            let rate = if self.flying { 5.5 } else if self.sliding && self.grounded { slide::BODY_TURN } else if speed > 2.0 { 10.0 } else { 14.0 };
            self.yaw += (diff * ease(rate, dt)).clamp(-BODY_TURN_MOST * dt, BODY_TURN_MOST * dt);
            self.turning += (diff * rate - self.turning) * ease(10.0, dt);
        } else {
            self.turning -= self.turning * ease(10.0, dt);
        }
        let (pitch, roll) = if self.grounded && self.sliding {
            // Leaning into the turn, which is slower and so deeper than on foot.
            (0.0, (self.turning * 6.0).clamp(-14.0, 14.0))
        } else if self.grounded {
            (0.0, (self.turning * 1.6).clamp(-7.0, 7.0))
        } else if self.flying {
            self.flight_lean(speed)
        } else {
            ((-self.vel.y * 0.3).clamp(-14.0, 10.0), 0.0)
        };
        let by = ease(6.0, dt);
        self.pitch_deg += (pitch - self.pitch_deg) * by;
        self.roll_deg += (roll - self.roll_deg) * by;
    }

    /// Touches down on the ground, or walks smoothly over small steps in it.
    fn land(&mut self, floor_y: f32) {
        if self.pos.y <= floor_y + 0.12 && self.vel.y <= 0.8 {
            self.pos.y = floor_y;
            self.vel.y = 0.0;
            self.grounded = true;
        } else if self.grounded && self.pos.y > floor_y && self.pos.y <= floor_y + 1.2 && self.vel.y <= 0.0 {
            // A gentle slope or stair: stay on it instead of flickering into the air.
            self.pos.y = floor_y;
        } else if self.pos.y > floor_y + 0.25 {
            self.grounded = false;
        }
    }

    /// Works out which clips are wanted and moves the mix toward them.
    fn show(&mut self, dt: f32, input: &Input, moving: bool) {
        let mut want: Vec<(Key, f32)> = Vec::new();
        let left = self.step < 0.5;
        let rate = if self.grounded {
            if self.sliding {
                self.slide_poses(&mut want);
                14.0
            } else if self.crouch > 0.0 {
                // Knees bent after a hard landing.
                want.push((if left { Key::LandL } else { Key::LandR }, 1.0));
                20.0
            } else if let Some(stop) = self.stop {
                want.push((stop.key, 1.0));
                18.0
            } else {
                self.ground_poses(&mut want);
                13.0
            }
        } else if self.flying {
            self.flight_poses(&mut want, input, moving);
            9.0
        } else if self.air_carry && self.airborne < LEAP_SECS && self.vel.y > 0.0 {
            // Leaping out of a slide.
            want.push((if self.slide_left { Key::SlideLeapL } else { Key::SlideLeapR }, 1.0));
            20.0
        } else {
            let (rise, rise_hold, drop, drop_hold) = if left { (Key::RiseL, Key::RiseHoldL, Key::DropL, Key::DropHoldL) } else { (Key::RiseR, Key::RiseHoldR, Key::DropR, Key::DropHoldR) };
            if self.vel.y > 0.0 && self.airborne < RISE_SECS {
                want.push((rise, 1.0));
            } else if self.vel.y > 0.0 {
                want.push((rise_hold, 1.0));
            } else if self.falling < DROP_SECS {
                want.push((drop, 1.0));
            } else {
                want.push((drop_hold, 1.0));
            }
            16.0
        };
        self.mix.aim(&want, rate, dt);
        self.shown = want;
    }

    /// The poses of a slide: the crouch of `slideLoop`, bent toward where the kid is going
    /// relative to where it faces (forward, back, left, right).
    fn slide_poses(&self, want: &mut Vec<(Key, f32)>) {
        let left = self.slide_left;
        if self.slide_enter > 0.0 {
            want.push((if left { Key::SlideLandL } else { Key::SlideLandR }, 1.0));
            return;
        }
        let v = Vec2::new(self.vel.x, self.vel.z);
        let face = Vec2::new(-self.yaw.sin(), -self.yaw.cos());
        let (fwd, side) = if v.length() > 1.0 { (v.normalize().dot(face), v.normalize().perp_dot(face)) } else { (1.0, 0.0) };
        // How far from straight on the body is to its way: none when it faces where it goes.
        let off = (1.0 - fwd.max(0.0)).clamp(0.0, 1.0);
        let lean = smooth(v.length() / 20.0);
        let share = |x: f32| x.max(0.0) * off * lean;
        let (back, to_left, to_right) = (share(-fwd), share(side), share(-side));
        let ahead = (1.0 - back - to_left - to_right).max(0.0) * lean;
        let key = |l: Key, r: Key| if left { l } else { r };
        want.push((key(Key::SlideLoopL, Key::SlideLoopR), 0.55 + 0.45 * (1.0 - lean)));
        want.push((key(Key::SlideFL, Key::SlideFR), ahead * 0.9));
        want.push((key(Key::SlideBL, Key::SlideBR), back));
        want.push((key(Key::SlideLL, Key::SlideLR), to_left));
        want.push((key(Key::SlideRL, Key::SlideRR), to_right));
    }
}

/// `from` turned toward `to` on the ground plane by `share` of the angle between them, by at
/// least `least` and at most `most` radians (and never past `to`).
fn swing(from: Vec2, to: Vec2, share: f32, least: f32, most: f32) -> Vec2 {
    let angle = from.angle_to(to);
    if !angle.is_finite() {
        return to;
    }
    let by = (angle.abs() * share).max(least).min(most).min(angle.abs());
    Vec2::from_angle(by * angle.signum()).rotate(from)
}

#[cfg(test)]
mod feel_tests;
#[cfg(test)]
mod slide_tests;
#[cfg(test)]
mod tests;

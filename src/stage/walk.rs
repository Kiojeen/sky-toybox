//! The kid as the user steers it: walking, jumping and flying, and the game's clips that show it.
//!
//! Speeds are studio units a second; the kid is about 15 tall and a level is drawn ten times its
//! size in metres. The game's walk and run clips cover [`WALK_CLIP_SPEED`] and [`RUN_CLIP_SPEED`]
//! when played at their own pace, so the kid moves at those speeds and its feet stay on the
//! ground. In between the walk turns into a jog and the jog into a run as the speed rises, each
//! clip taking its share of the picture ([`Mix`]).
//!
//! On ice the kid slides instead (`slide.rs`): it keeps its speed, steers a little and takes
//! about a second to stop once it is off the ice.
//!
//! The kid in flight has no clip of its own: the game keeps single poses for gliding forward,
//! banking, climbing, falling and diving, and mixes them by how the kid is moving. `docs/movement.md`
//! has the numbers and what they were measured against.

mod beats;
mod mix;
mod slide;
mod terrain;

pub use beats::{Beat, Feet, crossed};
pub use mix::{Key, Mix};
#[cfg(test)]
pub use terrain::Flat;
pub use terrain::{HEIGHT, RADIUS, STEP, Terrain};

use super::clips::Part;
use super::play::{Gaits, Input, JOG_CLIP_SPEED, RUN_CLIP_SPEED, WALK_CLIP_SPEED};
use data::world::surface::Surface;
use glam::{Vec2, Vec3};
use mix::smooth;
use render::camera::OrbitCamera;
use std::f32::consts::{PI, TAU};

/// Ground covered in one pass of each clip at its own pace: its length in seconds at that pace
/// times its speed.
pub(super) const WALK_STRIDE: f32 = WALK_CLIP_SPEED * 0.667;
pub(super) const JOG_STRIDE: f32 = JOG_CLIP_SPEED * 0.633;
pub(super) const RUN_STRIDE: f32 = RUN_CLIP_SPEED * 2.0;
/// The kid fully leaves its feet below this, fully stands above it.
const STAND_BELOW: f32 = 5.0;

const GRAVITY: f32 = 62.0;
const JUMP: f32 = 25.0;
/// Holding the key keeps the kid rising a little longer, as the game's `kHoldToRise` says: this
/// share of gravity is held off for up to [`HOLD_SECS`].
const HOLD_LIFT: f32 = 0.55;
const HOLD_SECS: f32 = 0.3;
/// A press of the jump key this long before touching down still jumps (the game's
/// `kJumpQueueTime`, 0.30 s), and one this long after leaving an edge does too.
const JUMP_QUEUE: f32 = 0.30;
const COYOTE: f32 = 0.14;
const START_ACCEL: f32 = 75.0;
const EASE_OFF: f32 = 130.0;
/// Slowing down after a landing from flight, which is gentler than letting go of the keys.
const SKID_EASE: f32 = 60.0;
const SKID_SECS: f32 = 0.7;
/// A fall at least this fast bends the knees.
const HARD_LANDING: f32 = 32.0;
const CROUCH_SECS: f32 = 0.30;

const CRUISE: f32 = 55.0;
const BOOST: f32 = 88.0;
const DIVE: f32 = 115.0;
const DRIFT: f32 = 16.0;
/// How fast a gliding kid sinks, and a diving one falls.
const SINK: f32 = -9.0;
const FALL: f32 = -85.0;
const FLAP_LIFT: f32 = 34.0;
const FLAP_PUSH: f32 = 22.0;
/// A flap takes as long as the game's flap clips, 11 or 12 frames at 30 a second.
const FLAP_SECS: f32 = 0.40;
/// Light spent on a flap, a second of boosting and a second of diving.
const FLAP_COST: f32 = 1.0;
const BOOST_COST: f32 = 0.5;
const DIVE_COST: f32 = 0.85;
const RECHARGE: f32 = 0.45;
/// A change of height between two frames larger than this is a step, not a slope.
const STEP_SMOOTHED: f32 = 0.8;
/// Within this height of the ground a kid in flight sets itself to land.
const FLARE_GAP: f32 = 16.0;

/// Length of the clips that are played once, at their own pace.
const LEAP_SECS: f32 = 0.12;
const RISE_SECS: f32 = 0.48;
const DROP_SECS: f32 = 0.28;
const STOP_SECS: [f32; 3] = [0.484, 0.62, 0.45];

/// How far the legs have turned, the shares of the walk, the jog and the run for a speed.
pub(super) fn gaits_at(speed: f32) -> [f32; 3] {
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

/// A stop begun with one foot or the other forward, until it is done.
#[derive(Clone, Copy, Debug)]
struct Stop {
    key: Key,
    secs: f32,
    length: f32,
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
    /// How long the key has held a rise.
    rise_held: f32,
    flying: bool,
    glide_mode: bool,
    /// Flaps left, as the light on a cape.
    pub wing_energy: f32,
    pub max_wing_energy: f32,
    flap_timer: f32,
    flap_cooldown: f32,
    /// How far through a step the legs are, 0 to 1 over two steps; and through a run's bound.
    step: f32,
    bound: f32,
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
    /// What happened since the last call of [`Walk::take_beats`].
    beats: Vec<Beat>,
    mix: Mix,
    /// Which clips to play, and where they are, as of the last step.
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
            flying: false,
            glide_mode: false,
            wing_energy: 8.0,
            max_wing_energy: 8.0,
            flap_timer: 0.0,
            flap_cooldown: 0.0,
            step: 0.0,
            bound: 0.0,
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
            beats: Vec::new(),
            mix: Mix::default(),
            shown: Vec::new(),
        }
    }

    /// The clips to show now, mixed.
    pub fn parts(&self, gaits: &Gaits) -> Vec<Part> {
        self.mix.parts(gaits, self.step, self.bound)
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

    /// How much more the view should be drawn back and widened this frame (distance, degrees
    /// of field of view) for how fast the kid goes: none on foot, up to a quarter again and eight
    /// degrees at a dive.
    pub fn camera_pull(&mut self, dt: f32) -> (f32, f32) {
        let speed = self.vel.length();
        let in_flight = self.flying && !self.grounded;
        let fast = if in_flight { smooth((speed - 25.0) / 85.0) } else { 0.25 * smooth((speed - 20.0) / 30.0) };
        // The recording has the view two to three times as far back in flight as on foot.
        let want = [fast * if in_flight { 22.0 } else { 10.0 }, fast * 8.0];
        let by = (dt * 2.5).min(1.0);
        let step = [(want[0] - self.pull[0]) * by, (want[1] - self.pull[1]) * by];
        self.pull = [self.pull[0] + step[0], self.pull[1] + step[1]];
        (step[0], step[1])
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
        self.icy = input.icy_ground || self.underfoot.is_some_and(Surface::slippery);
        self.jump_queue = (self.jump_queue - dt).max(0.0);
        self.coyote_timer = if self.grounded { COYOTE } else { (self.coyote_timer - dt).max(0.0) };

        // The camera looks along (-sin yaw, 0, cos yaw) on the ground plane; screen right is that
        // turned a quarter to the right.
        let cam_fwd = Vec3::new(-cam_yaw.sin(), 0.0, cam_yaw.cos()).normalize_or_zero();
        let cam_right = cam_fwd.cross(Vec3::Y).normalize_or_zero();
        let want_dir = (cam_fwd * input.forward + cam_right * input.right).normalize_or_zero();
        let moving = want_dir.length_squared() > 0.01;

        self.launch(input, moving, want_dir);
        let steered = if self.flying { self.fly(dt, input, moving, want_dir, cam_pitch) } else { self.run(dt, input, moving, want_dir) };
        self.turn_to(dt, steered, moving, want_dir);
        let (was_air, was_flying, fall) = (!self.grounded, self.flying, -self.vel.y);

        self.pos += self.vel * dt;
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
        self.lag = if self.grounded { self.lag * (1.0 - (dt * 24.0).min(1.0)) } else { 0.0 };
        if self.lag.abs() < 0.01 {
            self.lag = 0.0;
        }

        if self.grounded {
            if was_air {
                self.touch_down(fall, was_flying, input);
            }
            self.wing_energy = (self.wing_energy + dt * RECHARGE).min(self.max_wing_energy);
            self.airborne = 0.0;
            self.falling = 0.0;
            self.flying = false;
            self.glide_mode = false;
            self.was_diving = false;
            self.was_boosting = false;
            // A press of the key just before the ground is a jump on arrival.
            if self.jump_queue > 0.0 && self.crouch <= 0.0 {
                self.jump();
            }
        } else {
            self.airborne += dt;
            self.falling = if self.vel.y < 0.0 { self.falling + dt } else { 0.0 };
        }
        self.advance(dt, feet);
        self.show(dt, input, moving);
    }

    /// Arriving on the ground after `fall` units a second.
    fn touch_down(&mut self, fall: f32, from_flight: bool, input: &Input) {
        let fall = fall.max(0.0);
        self.beats.push(Beat::Land { speed: fall, loud: (fall / 70.0).clamp(0.15, 1.0) });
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
        if fall > HARD_LANDING && !input.sprint {
            self.crouch = CROUCH_SECS;
            let keep = 0.55;
            self.vel.x *= keep;
            self.vel.z *= keep;
        }
        if from_flight {
            self.skid = SKID_SECS;
        }
    }

    /// Leaves the ground by a jump.
    fn jump(&mut self) {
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
        self.beats.push(Beat::Jump);
    }

    /// Jumps, opens the cape and flaps, as the keys ask.
    fn launch(&mut self, input: &Input, moving: bool, want_dir: Vec3) {
        if input.glide_toggle_just_pressed {
            if self.grounded && self.wing_energy >= FLAP_COST {
                // F opens the cape into a glide, as a jump with the wings.
                self.vel.y = 22.0;
                self.grounded = false;
                self.coyote_timer = 0.0;
                self.flying = true;
                self.glide_mode = true;
                self.flap_timer = FLAP_SECS;
                self.wing_energy = (self.wing_energy - FLAP_COST).max(0.0);
                self.beats.push(Beat::Lift);
            } else if !self.grounded {
                self.flying = !self.flying;
                self.glide_mode = self.flying;
            }
        }
        if input.jump_just_pressed {
            self.jump_queue = JUMP_QUEUE;
        }
        if self.grounded || self.coyote_timer > 0.0 {
            if self.jump_queue > 0.0 && self.crouch <= 0.0 {
                self.jump();
            }
            return;
        }
        // Held, the key flaps again as soon as the last flap is done; pressed, it flaps at once.
        let again = input.jump_held && self.flying && self.flap_cooldown <= 0.0 && self.airborne > 0.2;
        if (input.jump_just_pressed || again) && self.wing_energy >= FLAP_COST && self.flap_cooldown <= 0.0 {
            let power = (0.6 + 0.4 * self.wing_energy / self.max_wing_energy.max(1.0)).clamp(0.6, 1.0);
            self.wing_energy = (self.wing_energy - FLAP_COST).max(0.0);
            // The press in the air is the flap, not a second jump.
            self.jump_queue = 0.0;
            self.vel.y = (self.vel.y.max(0.0) + FLAP_LIFT * power).min(FLAP_LIFT * power + 6.0);
            let ahead = if moving { want_dir } else { self.facing() };
            self.vel.x += ahead.x * FLAP_PUSH * power;
            self.vel.z += ahead.z * FLAP_PUSH * power;
            self.flying = true;
            self.glide_mode = true;
            self.flap_timer = FLAP_SECS;
            self.flap_cooldown = FLAP_SECS * 0.9;
            self.mix.restart(Key::Flap);
            self.beats.push(Beat::Flap { power });
        }
    }

    /// The way the kid faces, along the ground.
    fn facing(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos())
    }

    /// Walking, running and falling without wings. Returns the way the kid is going.
    fn run(&mut self, dt: f32, input: &Input, moving: bool, want_dir: Vec3) -> Vec3 {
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
            let top = if input.sprint { RUN_CLIP_SPEED } else { WALK_CLIP_SPEED };
            // Facing away from where the stick points, a kid turns before it sets off.
            let facing = (-self.yaw.sin() * want_dir.x - self.yaw.cos() * want_dir.z).max(0.0);
            let bent = if self.crouch > 0.0 { 0.3 } else { 1.0 };
            let target = if moving { top * (0.4 + 0.6 * facing) * bent } else { 0.0 };
            let ease = match (&self.stop, moving) {
                (Some(stop), _) => speed.max(1.0) / (stop.length * 0.8).max(0.1),
                (None, _) if self.skid > 0.0 => SKID_EASE,
                (None, true) if target < speed => EASE_OFF,
                (None, true) => START_ACCEL,
                (None, false) => EASE_OFF,
            };
            let new_speed = if target > speed { (speed + ease * dt).min(target) } else { (speed - ease * dt).max(target) };
            let way = if moving {
                // The heading swings toward the stick instead of snapping.
                (along + (want_dir - along) * (dt * 11.0).min(1.0)).normalize_or(want_dir)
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
            let top = if input.sprint { RUN_CLIP_SPEED * 0.8 } else { WALK_CLIP_SPEED };
            let top = if self.air_carry { top.max(speed) } else { top };
            let goal = if moving { want_dir * top } else { along * speed };
            let pull = if self.air_carry { 0.5 } else if moving { 3.2 } else { 0.4 };
            self.vel.x += (goal.x - self.vel.x) * (dt * pull).min(1.0);
            self.vel.z += (goal.z - self.vel.z) * (dt * pull).min(1.0);
            // The key held up keeps the rise going a little longer; gravity is back for the fall.
            let lift = if input.jump_held && self.vel.y > 0.0 && self.rise_held < HOLD_SECS { HOLD_LIFT } else { 0.0 };
            self.rise_held += if input.jump_held && self.vel.y > 0.0 { dt } else { HOLD_SECS };
            self.vel.y -= GRAVITY * (1.0 - lift) * dt;
            self.vel.y = self.vel.y.max(-110.0);
        }
        if moving { want_dir } else { along }
    }

    /// Starts the slide pose, from a landing or from ice under a walking kid.
    fn begin_slide(&mut self, from_air: bool) {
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
        let top = if input.sprint { slide::TOP } else { slide::CRUISE };
        let was = vel.length();
        let vel = if self.icy {
            self.slide_off = 0.0;
            slide::on_ice(vel, want, top, dt)
        } else {
            // A stick held lets the kid fall to a walk or a run and no lower.
            let keep = if moving { if input.sprint { RUN_CLIP_SPEED } else { WALK_CLIP_SPEED } } else { 0.0 };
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
            let held_at_pace = moving && speed <= if input.sprint { RUN_CLIP_SPEED } else { WALK_CLIP_SPEED } * 1.02;
            if held_at_pace {
                // Back on foot at the pace of the stick, with no clip to wait for.
                self.sliding = false;
            } else if speed < slide::END_SPEED {
                self.sliding = false;
                if !moving {
                    let key = if self.slide_left { Key::SlideStopL } else { Key::SlideStopR };
                    self.stop = Some(Stop { key, secs: 0.0, length: slide::STOP_SECS });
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
        Stop { key, secs: 0.0, length }
    }

    /// Gliding, flapping and diving. Returns the way the kid is going.
    fn fly(&mut self, dt: f32, input: &Input, moving: bool, want_dir: Vec3, cam_pitch: f32) -> Vec3 {
        let diving = self.glide_mode && input.dive_held;
        let boosting = !diving && moving && input.sprint && self.wing_energy > 0.05;
        let speed = self.horizontal();
        let along = if speed > 0.5 { Vec3::new(self.vel.x, 0.0, self.vel.z) / speed } else { self.facing() };
        let target = if diving {
            DIVE
        } else if moving {
            if boosting { BOOST } else { CRUISE }
        } else {
            DRIFT
        };
        // Wings catch the air: speed builds over a second or two and is lost a little slower.
        let ease = if target > speed { 1.5 } else { 0.8 };
        let new_speed = speed + (target - speed) * (dt * ease).min(1.0);
        let way = if moving { (along + (want_dir - along) * (dt * 3.8).min(1.0)).normalize_or(want_dir) } else { along };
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
            self.vel.y += (FALL - self.vel.y) * (dt * 2.2).min(1.0);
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
            // Open wings sink slowly; a flap is what climbs. Raising the view lifts the nose and
            // lowering it drops it, from the view the walk started with.
            let tilt = if speed > 20.0 { (-(cam_pitch - 0.22).to_degrees() * 0.35).clamp(-14.0, 14.0) } else { 0.0 };
            self.vel.y += (SINK + tilt - self.vel.y) * (dt * 1.5).min(1.0);
        } else {
            self.vel.y -= GRAVITY * dt;
        }
        if moving { want_dir } else { along }
    }

    /// Turns the body toward where it is going, and leans it into the turn.
    fn turn_to(&mut self, dt: f32, going: Vec3, moving: bool, want_dir: Vec3) {
        let speed = self.horizontal();
        let aim = if speed > 2.0 { Vec3::new(self.vel.x, 0.0, self.vel.z) / speed } else if moving { want_dir } else { going };
        if aim.length_squared() > 0.01 && (moving || speed > 2.0) {
            let target = (-aim.x).atan2(-aim.z);
            let diff = (target - self.yaw + PI).rem_euclid(TAU) - PI;
            let rate = if self.flying { 5.5 } else if self.sliding && self.grounded { slide::BODY_TURN } else if speed > 2.0 { 10.0 } else { 14.0 };
            self.yaw += diff * (dt * rate).min(1.0);
            self.turning += (diff * rate - self.turning) * (dt * 10.0).min(1.0);
        } else {
            self.turning += (0.0 - self.turning) * (dt * 10.0).min(1.0);
        }
        let (pitch, roll) = if self.grounded && self.sliding {
            // Leaning into the turn, which is slower and so deeper than on foot.
            (0.0, (self.turning * 6.0).clamp(-14.0, 14.0))
        } else if self.grounded {
            (0.0, (self.turning * 1.6).clamp(-7.0, 7.0))
        } else if self.flying {
            // The body lies forward the faster it goes, more again in a dive, and comes upright to
            // hover, to climb on a flap and to set down on the ground.
            let level = smooth(speed / CRUISE);
            let lean = if self.glide_mode && self.vel.y < -40.0 { -80.0 } else { -66.0 * level - 10.0 * smooth(speed / 8.0) };
            let rise = 30.0 * smooth(self.vel.y / 30.0) * (1.0 - 0.5 * level);
            let flare = if self.vel.y < 0.0 { smooth(1.0 - self.gap / FLARE_GAP) * 55.0 } else { 0.0 };
            ((lean + rise + flare).clamp(-85.0, 12.0), (self.turning * 7.0).clamp(-32.0, 32.0))
        } else {
            ((-self.vel.y * 0.3).clamp(-14.0, 10.0), 0.0)
        };
        let ease = (dt * 6.0).min(1.0);
        self.pitch_deg += (pitch - self.pitch_deg) * ease;
        self.roll_deg += (roll - self.roll_deg) * ease;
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

    /// Moves the legs on by the ground covered, and says where a foot came down.
    fn advance(&mut self, dt: f32, feet: &Feet) {
        if !self.grounded || self.sliding {
            return;
        }
        let speed = self.horizontal();
        let [walk, jog, run] = gaits_at(speed);
        let step_share = walk + jog;
        let stride = if step_share > 1e-3 { (walk * WALK_STRIDE + jog * JOG_STRIDE) / step_share } else { JOG_STRIDE };
        let (step, bound) = (self.step, self.bound);
        self.step = (self.step + speed * dt / stride).rem_euclid(1.0);
        self.bound = (self.bound + speed * dt / RUN_STRIDE).rem_euclid(1.0);
        if speed < STAND_BELOW * 0.5 || self.stop.is_some() {
            return;
        }
        let loud = (speed / RUN_CLIP_SPEED).clamp(0.2, 1.0);
        // The feet that count are the ones of the clip that is most of the picture.
        let (cycle, marks, now) = if run >= 0.5 { (bound, &feet.run, self.bound) } else { (step, &feet.walk, self.step) };
        for (i, mark) in marks.iter().enumerate() {
            if crossed(cycle, now, *mark) {
                self.beats.push(Beat::Foot { left: i % 2 == 0, run: run >= 0.5, loud });
            }
        }
    }

    /// Works out which clips are wanted and moves the mix toward them.
    fn show(&mut self, dt: f32, input: &Input, moving: bool) {
        let mut want: Vec<(Key, f32)> = Vec::new();
        let mut rate = 13.0;
        let left = self.step < 0.5;
        let speed = self.horizontal();
        if self.grounded {
            if self.sliding {
                self.slide_poses(&mut want);
                rate = 14.0;
            } else if self.crouch > 0.0 {
                // Knees bent after a hard landing.
                want.push((if left { Key::LandL } else { Key::LandR }, 1.0));
                rate = 20.0;
            } else if let Some(stop) = self.stop {
                want.push((stop.key, 1.0));
                rate = 18.0;
            } else {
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
        } else if self.flying {
            self.flight_poses(&mut want, input, moving);
            rate = 9.0;
        } else if self.air_carry && self.airborne < LEAP_SECS && self.vel.y > 0.0 {
            // Leaping out of a slide.
            want.push((if self.slide_left { Key::SlideLeapL } else { Key::SlideLeapR }, 1.0));
            rate = 20.0;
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
            rate = 16.0;
        }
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

    /// The poses of a flight: one in the middle, and the others as the kid moves away from it.
    fn flight_poses(&self, want: &mut Vec<(Key, f32)>, input: &Input, moving: bool) {
        let speed = self.horizontal();
        let diving = self.glide_mode && input.dive_held;
        let forward = smooth(speed / CRUISE) * 0.9;
        let up = smooth(self.vel.y / 24.0);
        let down = if diving { 0.0 } else { smooth(-self.vel.y / 24.0) * 0.8 };
        let bank = (self.roll_deg.abs() / 26.0).clamp(0.0, 0.8);
        let (bank_left, bank_right) = if self.roll_deg > 0.0 { (bank, 0.0) } else { (0.0, bank) };
        // A flap rises and falls over its length, a little ahead of the lift it gives.
        let flap = if self.flap_timer > 0.0 { (PI * (1.0 - self.flap_timer / FLAP_SECS)).sin().max(0.0) } else { 0.0 };
        let boost = if input.sprint && moving && self.wing_energy > 0.05 { 0.6 } else { 0.0 };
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

#[cfg(test)]
mod slide_tests;
#[cfg(test)]
mod tests;

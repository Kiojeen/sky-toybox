//! The kid as the user steers it: walking, jumping and flying, and the game's clips that show it.
//!
//! Speeds are studio units a second; the kid is about 15 tall and a level is drawn ten times its
//! size in metres. The game's walk and run clips cover [`WALK_CLIP_SPEED`] and [`RUN_CLIP_SPEED`]
//! when played at their own pace, so the kid moves at those speeds and its feet stay on the
//! ground. In between the walk turns into a jog and the jog into a run as the speed rises, each
//! clip taking its share of the picture ([`Mix`]).
//!
//! The kid in flight has no clip of its own: the game keeps single poses for gliding forward,
//! banking, climbing, falling and diving, and mixes them by how the kid is moving.

use super::clips::Part;
use super::play::{Gaits, Input, RUN_CLIP_SPEED, WALK_CLIP_SPEED};
use glam::Vec3;
use render::camera::OrbitCamera;
use std::f32::consts::{PI, TAU};

/// What a jog covers a second at its own pace.
const JOG_CLIP_SPEED: f32 = 28.0;
/// Ground covered in one pass of each clip at its own pace: its length in seconds at that pace
/// times its speed.
const WALK_STRIDE: f32 = WALK_CLIP_SPEED * 0.667;
const JOG_STRIDE: f32 = JOG_CLIP_SPEED * 0.633;
const RUN_STRIDE: f32 = RUN_CLIP_SPEED * 2.0;
/// The kid fully leaves its feet below this, fully stands above it.
const STAND_BELOW: f32 = 5.0;

const GRAVITY: f32 = 62.0;
const JUMP: f32 = 25.0;
const START_ACCEL: f32 = 75.0;
const EASE_OFF: f32 = 130.0;

const CRUISE: f32 = 55.0;
const BOOST: f32 = 88.0;
const DIVE: f32 = 115.0;
const DRIFT: f32 = 16.0;
/// How fast a gliding kid sinks, and a diving one falls.
const SINK: f32 = -9.0;
const FALL: f32 = -85.0;
const FLAP_LIFT: f32 = 34.0;
const FLAP_PUSH: f32 = 22.0;
const FLAP_SECS: f32 = 0.42;

/// Length of the clips that are played once, at their own pace.
const RISE_SECS: f32 = 0.48;
const DROP_SECS: f32 = 0.28;
const STOP_SECS: [f32; 3] = [0.484, 0.62, 0.45];

/// Each part of a movement the kid is shown with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Key {
    Walk,
    Jog,
    Run,
    WalkLeft,
    WalkRight,
    JogLeft,
    JogRight,
    StopWalkL,
    StopWalkR,
    StopJogL,
    StopJogR,
    StopRunL,
    StopRunR,
    RiseL,
    RiseR,
    RiseHoldL,
    RiseHoldR,
    DropL,
    DropR,
    DropHoldL,
    DropHoldR,
    Hover,
    Forward,
    BankLeft,
    BankRight,
    Climb,
    Sink,
    Dive,
    Boost,
    Brake,
    Flap,
    Idle,
}

impl Key {
    pub const ALL: [Key; 32] = [
        Key::Walk, Key::Jog, Key::Run, Key::WalkLeft, Key::WalkRight, Key::JogLeft, Key::JogRight,
        Key::StopWalkL, Key::StopWalkR, Key::StopJogL, Key::StopJogR, Key::StopRunL, Key::StopRunR,
        Key::RiseL, Key::RiseR, Key::RiseHoldL, Key::RiseHoldR, Key::DropL, Key::DropR, Key::DropHoldL, Key::DropHoldR,
        Key::Hover, Key::Forward, Key::BankLeft, Key::BankRight, Key::Climb, Key::Sink, Key::Dive, Key::Boost, Key::Brake,
        Key::Flap, Key::Idle,
    ];

    /// The game's clips for it, best first: pack and name.
    pub fn names(self) -> &'static [(&'static str, &'static str)] {
        const NAV: &str = "CharKidAnimGroundNav";
        const FLY: &str = "CharKidAnimFlyState";
        match self {
            Key::Walk => &[(NAV, "dPadWalk"), (NAV, "basicWalk_Action")],
            Key::Jog => &[(NAV, "dPadJog"), (NAV, "basicJog_Action")],
            Key::Run => &[(NAV, "dPadRun"), (NAV, "basicRun_Action")],
            Key::WalkLeft => &[(NAV, "dPadWalkL")],
            Key::WalkRight => &[(NAV, "dPadWalkR")],
            Key::JogLeft => &[(NAV, "dPadJogL")],
            Key::JogRight => &[(NAV, "dPadJogR")],
            Key::StopWalkL => &[(NAV, "dPadWalkStopL")],
            Key::StopWalkR => &[(NAV, "dPadWalkStopR")],
            Key::StopJogL => &[(NAV, "dPadJogStopL")],
            Key::StopJogR => &[(NAV, "dPadJogStopR")],
            Key::StopRunL => &[(NAV, "dPadRunStopL")],
            Key::StopRunR => &[(NAV, "dPadRunStopR")],
            Key::RiseL => &[(NAV, "jumpAscendFirstL")],
            Key::RiseR => &[(NAV, "jumpAscendFirstR")],
            Key::RiseHoldL => &[(NAV, "jumpAscendFirstLoopL")],
            Key::RiseHoldR => &[(NAV, "jumpAscendFirstLoopR")],
            Key::DropL => &[(NAV, "jumpDescendFirstL")],
            Key::DropR => &[(NAV, "jumpDescendFirstR")],
            Key::DropHoldL => &[(NAV, "jumpDescendFirstLoopL")],
            Key::DropHoldR => &[(NAV, "jumpDescendFirstLoopR")],
            Key::Hover => &[(FLY, "airIdle"), (FLY, "hoverA")],
            Key::Forward => &[(FLY, "forward")],
            Key::BankLeft => &[(FLY, "left")],
            Key::BankRight => &[(FLY, "right")],
            Key::Climb => &[(FLY, "up")],
            Key::Sink => &[(FLY, "down")],
            Key::Dive => &[(FLY, "dive"), (FLY, "wingDive")],
            Key::Boost => &[(FLY, "boost")],
            Key::Brake => &[(FLY, "brake")],
            Key::Flap => &[("CharKidAnimFlyAct", "flapU2"), ("CharKidAnimFlyAct", "flapPF1")],
            Key::Idle => &[("CharKidAnimGroundState", "idleStand")],
        }
    }

    /// Whether it is a movement that goes round, its place in it set by how far the kid went.
    fn cycles(self) -> Option<Cycle> {
        match self {
            Key::Walk | Key::Jog | Key::WalkLeft | Key::WalkRight | Key::JogLeft | Key::JogRight => Some(Cycle::Step),
            Key::Run => Some(Cycle::Bound),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cycle {
    Step,
    Bound,
}

/// The clips on show and how much of the picture each makes. A weight moves toward what is
/// wanted, so a clip is never swapped for another in one frame.
#[derive(Clone, Debug, Default)]
pub struct Mix {
    items: Vec<Item>,
}

#[derive(Clone, Copy, Debug)]
struct Item {
    key: Key,
    weight: f32,
    /// Seconds since a clip played once began.
    secs: f32,
}

impl Mix {
    /// Moves every weight toward `want` (a weight of 0 for what is not in it) by `rate` a second,
    /// and the clocks of the clips played once on.
    fn aim(&mut self, want: &[(Key, f32)], rate: f32, dt: f32) {
        for item in &mut self.items {
            let to = want.iter().find(|(k, _)| *k == item.key).map_or(0.0, |(_, w)| *w);
            item.weight += (to - item.weight) * (dt * rate).min(1.0);
            item.secs += dt;
        }
        for (key, w) in want {
            if *w > 1e-3 && !self.items.iter().any(|i| i.key == *key) {
                self.items.push(Item { key: *key, weight: *w * (dt * rate).min(1.0), secs: 0.0 });
            }
        }
        // A clip played once begins again from its start when it comes back.
        self.items.retain(|i| i.weight > 0.004);
    }

    /// Forgets a clip played once, so that its next showing starts at its first frame.
    fn restart(&mut self, key: Key) {
        if let Some(i) = self.items.iter_mut().find(|i| i.key == key) {
            i.secs = 0.0;
        }
    }

    fn parts(&self, gaits: &Gaits, step: f32, bound: f32) -> Vec<Part> {
        let total: f32 = self.items.iter().map(|i| i.weight).sum();
        self.items
            .iter()
            .filter_map(|i| {
                let clip = gaits.part(i.key)?.clone();
                let phase = i.key.cycles().map(|c| if c == Cycle::Step { step } else { bound });
                Some(Part { clip, weight: i.weight / total.max(1e-3), phase, secs: i.secs })
            })
            .collect()
    }
}

/// How far the legs have turned, the shares of the walk, the jog and the run for a speed.
fn gaits_at(speed: f32) -> [f32; 3] {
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

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A stop begun with one foot or the other forward, until it is done.
#[derive(Clone, Copy, Debug)]
struct Stop {
    key: Key,
    secs: f32,
    length: f32,
}

/// The kid while the user walks it.
#[derive(Clone, Debug)]
pub struct Walk {
    pub kid: u64,
    /// What the camera looked at before, to go back to.
    pub(super) before: OrbitCamera,
    pub(super) start: Vec3,
    pub pos: Vec3,
    vel: Vec3,
    pub(super) yaw: f32,
    pub(super) pitch_deg: f32,
    pub(super) roll_deg: f32,
    grounded: bool,
    /// Jumping still works this long after stepping off an edge.
    coyote_timer: f32,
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
            vel: Vec3::ZERO,
            yaw: yaw_deg.to_radians(),
            pitch_deg: 0.0,
            roll_deg: 0.0,
            grounded: true,
            coyote_timer: 0.0,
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

    fn horizontal(&self) -> f32 {
        Vec3::new(self.vel.x, 0.0, self.vel.z).length()
    }

    pub fn step(&mut self, dt: f32, cam_yaw: f32, cam_pitch: f32, input: &Input, floor_y: f32) {
        let dt = dt.clamp(0.001, 0.05);
        if input.endless_flaps {
            self.wing_energy = self.max_wing_energy;
        }
        self.flap_timer = (self.flap_timer - dt).max(0.0);
        self.flap_cooldown = (self.flap_cooldown - dt).max(0.0);
        self.coyote_timer = if self.grounded { 0.14 } else { (self.coyote_timer - dt).max(0.0) };

        // The camera looks along (-sin yaw, 0, cos yaw) on the ground plane; screen right is that
        // turned a quarter to the right.
        let cam_fwd = Vec3::new(-cam_yaw.sin(), 0.0, cam_yaw.cos()).normalize_or_zero();
        let cam_right = cam_fwd.cross(Vec3::Y).normalize_or_zero();
        let want_dir = (cam_fwd * input.forward + cam_right * input.right).normalize_or_zero();
        let moving = want_dir.length_squared() > 0.01;

        self.launch(input, moving, want_dir);
        let steered = if self.flying { self.fly(dt, input, moving, want_dir, cam_pitch) } else { self.run(dt, input, moving, want_dir) };
        self.turn_to(dt, steered, moving, want_dir);

        self.pos += self.vel * dt;
        self.land(floor_y);

        if self.grounded {
            self.wing_energy = (self.wing_energy + dt * 0.45).min(self.max_wing_energy);
            self.airborne = 0.0;
            self.falling = 0.0;
            self.flying = false;
            self.glide_mode = false;
        } else {
            self.airborne += dt;
            self.falling = if self.vel.y < 0.0 { self.falling + dt } else { 0.0 };
        }
        self.advance(dt);
        self.show(dt, input, moving);
    }

    /// Jumps, opens the cape and flaps, as the keys ask.
    fn launch(&mut self, input: &Input, moving: bool, want_dir: Vec3) {
        if input.glide_toggle_just_pressed {
            if self.grounded && self.wing_energy >= 1.0 {
                // F opens the cape into a glide, as a jump with the wings.
                self.vel.y = 22.0;
                self.grounded = false;
                self.coyote_timer = 0.0;
                self.flying = true;
                self.glide_mode = true;
                self.flap_timer = FLAP_SECS;
                self.wing_energy = (self.wing_energy - 1.0).max(0.0);
            } else if !self.grounded {
                self.flying = !self.flying;
                self.glide_mode = self.flying;
            }
        }
        if !input.jump_just_pressed {
            return;
        }
        if self.grounded || self.coyote_timer > 0.0 {
            self.vel.y = JUMP;
            self.grounded = false;
            self.coyote_timer = 0.0;
            self.flying = false;
            self.glide_mode = false;
            self.stop = None;
            self.airborne = 0.0;
        } else if self.wing_energy >= 1.0 && self.flap_cooldown <= 0.0 {
            // The press in the air is the flap, not a second jump.
            self.wing_energy = (self.wing_energy - 1.0).max(0.0);
            self.vel.y = self.vel.y.max(0.0) + FLAP_LIFT;
            self.vel.y = self.vel.y.min(FLAP_LIFT + 6.0);
            let ahead = if moving { want_dir } else { self.facing() };
            self.vel.x += ahead.x * FLAP_PUSH;
            self.vel.z += ahead.z * FLAP_PUSH;
            self.flying = true;
            self.glide_mode = true;
            self.flap_timer = FLAP_SECS;
            self.flap_cooldown = FLAP_SECS * 0.9;
            self.mix.restart(Key::Flap);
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
        if self.grounded {
            // A kid that is let go of in full stride takes a few steps to stand.
            if moving {
                self.stop = None;
            } else if self.moved && speed > STAND_BELOW * 2.0 && self.stop.is_none() {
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
            let target = if moving { top * (0.4 + 0.6 * facing) } else { 0.0 };
            let ease = match (&self.stop, moving) {
                (Some(stop), _) => speed.max(1.0) / (stop.length * 0.8).max(0.1),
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
            // In the air the push of the stick is small beside what the kid carries.
            let top = if input.sprint { RUN_CLIP_SPEED * 0.8 } else { WALK_CLIP_SPEED };
            let goal = if moving { want_dir * top } else { along * speed };
            let pull = if moving { 3.2 } else { 0.4 };
            self.vel.x += (goal.x - self.vel.x) * (dt * pull).min(1.0);
            self.vel.z += (goal.z - self.vel.z) * (dt * pull).min(1.0);
            self.vel.y -= GRAVITY * dt;
            self.vel.y = self.vel.y.max(-110.0);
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
        let speed = self.horizontal();
        let along = if speed > 0.5 { Vec3::new(self.vel.x, 0.0, self.vel.z) / speed } else { self.facing() };
        let target = if diving {
            DIVE
        } else if moving {
            if input.sprint { BOOST } else { CRUISE }
        } else {
            DRIFT
        };
        // Wings catch the air: speed builds slowly and is lost slowly.
        let ease = if target > speed { 0.9 } else { 0.6 };
        let new_speed = speed + (target - speed) * (dt * ease).min(1.0);
        let way = if moving { (along + (want_dir - along) * (dt * 3.4).min(1.0)).normalize_or(want_dir) } else { along };
        self.vel.x = way.x * new_speed;
        self.vel.z = way.z * new_speed;
        if diving {
            self.vel.y += (FALL - self.vel.y) * (dt * 2.2).min(1.0);
            if moving {
                self.wing_energy = (self.wing_energy - dt * 0.85).max(0.0);
                if self.wing_energy <= 0.0 {
                    self.glide_mode = false;
                }
            }
        } else if self.glide_mode {
            // Open wings sink slowly; a flap is what climbs. Looking up or down tilts the glide.
            let tilt = (-cam_pitch.to_degrees() * 0.08).clamp(-3.0, 3.0);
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
        let mut diff = 0.0;
        if aim.length_squared() > 0.01 && (moving || speed > 2.0) {
            let target = (-aim.x).atan2(-aim.z);
            diff = (target - self.yaw + PI).rem_euclid(TAU) - PI;
            let rate = if self.flying { 5.5 } else if speed > 2.0 { 10.0 } else { 14.0 };
            self.yaw += diff * (dt * rate).min(1.0);
            self.turning += (diff * rate - self.turning) * (dt * 10.0).min(1.0);
        } else {
            self.turning += (0.0 - self.turning) * (dt * 10.0).min(1.0);
        }
        let (pitch, roll) = if self.grounded {
            (0.0, (self.turning * 1.6).clamp(-7.0, 7.0))
        } else if self.flying {
            // The body lies forward the faster it goes, more again in a dive, and comes upright to
            // hover or to climb on a flap.
            let level = smooth(speed / CRUISE);
            let lean = if self.glide_mode && self.vel.y < -40.0 { -80.0 } else { -66.0 * level - 10.0 * smooth(speed / 8.0) };
            let rise = 30.0 * smooth(self.vel.y / 30.0) * (1.0 - 0.5 * level);
            ((lean + rise).clamp(-85.0, 12.0), (self.turning * 7.0).clamp(-32.0, 32.0))
        } else {
            ((-self.vel.y * 0.3).clamp(-14.0, 10.0), 0.0)
        };
        let ease = (dt * 6.0).min(1.0);
        self.pitch_deg += (pitch - self.pitch_deg) * ease;
        self.roll_deg += (roll - self.roll_deg) * ease;
        let _ = diff;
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

    /// Moves the legs on by the ground covered.
    fn advance(&mut self, dt: f32) {
        if !self.grounded {
            return;
        }
        let speed = self.horizontal();
        let [walk, jog, run] = gaits_at(speed);
        let step_share = walk + jog;
        let stride = if step_share > 1e-3 { (walk * WALK_STRIDE + jog * JOG_STRIDE) / step_share } else { JOG_STRIDE };
        self.step = (self.step + speed * dt / stride).rem_euclid(1.0);
        self.bound = (self.bound + speed * dt / RUN_STRIDE).rem_euclid(1.0);
        let _ = run;
    }

    /// Works out which clips are wanted and moves the mix toward them.
    fn show(&mut self, dt: f32, input: &Input, moving: bool) {
        let mut want: Vec<(Key, f32)> = Vec::new();
        let mut rate = 13.0;
        let left = self.step < 0.5;
        let speed = self.horizontal();
        if self.grounded {
            if let Some(stop) = self.stop {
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

    /// The poses of a flight: one in the middle, and the others as the kid moves away from it.
    fn flight_poses(&self, want: &mut Vec<(Key, f32)>, input: &Input, moving: bool) {
        let speed = self.horizontal();
        let diving = self.glide_mode && input.dive_held;
        let forward = smooth(speed / CRUISE) * 0.9;
        let up = smooth(self.vel.y / 24.0);
        let down = if diving { 0.0 } else { smooth(-self.vel.y / 24.0) * 0.8 };
        let bank = (self.roll_deg.abs() / 26.0).clamp(0.0, 0.8);
        let (bank_left, bank_right) = if self.roll_deg > 0.0 { (bank, 0.0) } else { (0.0, bank) };
        let flap = if self.flap_timer > 0.0 { (PI * (1.0 - self.flap_timer / FLAP_SECS)).sin().max(0.0) } else { 0.0 };
        let boost = if input.sprint && moving { 0.6 } else { 0.0 };
        let brake = if !moving && speed > DRIFT * 1.6 { smooth((speed - DRIFT) / CRUISE) * 0.7 } else { 0.0 };
        let dive = if diving { 1.0 } else { 0.0 };
        let others = [forward, up, down, bank_left, bank_right, boost, brake, dive];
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
            (Key::Flap, flap * 1.4),
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker() -> Walk {
        Walk::new(1, Vec3::ZERO, 0.0, OrbitCamera::default())
    }

    fn go(w: &mut Walk, input: Input, secs: f32) {
        for _ in 0..(secs * 60.0) as usize {
            w.step(1.0 / 60.0, 0.0, 0.0, &input, 0.0);
        }
    }

    #[test]
    fn a_walker_reaches_the_pace_of_the_clips() {
        let mut w = walker();
        go(&mut w, Input { forward: 1.0, ..Default::default() }, 2.0);
        assert!((w.horizontal() - WALK_CLIP_SPEED).abs() < 0.5, "{}", w.horizontal());
        go(&mut w, Input { forward: 1.0, sprint: true, ..Default::default() }, 2.0);
        assert!((w.horizontal() - RUN_CLIP_SPEED).abs() < 1.0, "{}", w.horizontal());
    }

    #[test]
    fn feet_move_with_the_ground() {
        // A step of the walk covers the stride of the clip, so the foot does not slide.
        let mut w = walker();
        go(&mut w, Input { forward: 1.0, ..Default::default() }, 1.5);
        let (from, at) = (w.step, w.pos);
        go(&mut w, Input { forward: 1.0, ..Default::default() }, 1.0);
        let went = at.distance(w.pos);
        let turns = (w.step - from).rem_euclid(1.0) + (went / WALK_STRIDE).floor();
        assert!((turns * WALK_STRIDE - went).abs() < WALK_STRIDE * 0.1, "{went} {turns}");
    }

    #[test]
    fn letting_go_ends_in_a_stop_and_then_standing() {
        let mut w = walker();
        go(&mut w, Input { forward: 1.0, sprint: true, ..Default::default() }, 2.0);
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
    }

    #[test]
    fn a_flap_climbs_and_the_glide_sinks_slowly() {
        let mut w = walker();
        go(&mut w, Input { jump_just_pressed: true, ..Default::default() }, 1.0 / 60.0);
        go(&mut w, Input::default(), 0.25);
        let low = w.pos.y;
        go(&mut w, Input { jump_just_pressed: true, forward: 1.0, ..Default::default() }, 1.0 / 60.0);
        go(&mut w, Input { forward: 1.0, ..Default::default() }, 1.0);
        assert!(w.flying && w.pos.y > low + 8.0, "{} {}", w.pos.y, low);
        let sink = w.vel.y;
        go(&mut w, Input { forward: 1.0, ..Default::default() }, 1.5);
        assert!(w.vel.y > -15.0 && w.vel.y <= sink + 1.0, "{} then {}", sink, w.vel.y);
        assert!(w.horizontal() > 25.0, "the kid goes forward: {}", w.horizontal());
    }

    #[test]
    fn the_mix_never_jumps_and_its_shares_add_up() {
        let mut m = Mix::default();
        m.aim(&[(Key::Walk, 1.0)], 13.0, 1.0 / 60.0);
        for _ in 0..40 {
            m.aim(&[(Key::Walk, 1.0)], 13.0, 1.0 / 60.0);
        }
        m.aim(&[(Key::Run, 1.0)], 13.0, 1.0 / 60.0);
        let walk = m.items.iter().find(|i| i.key == Key::Walk).unwrap().weight;
        assert!(walk > 0.5, "one frame later the walk is still most of it: {walk}");
        for _ in 0..90 {
            m.aim(&[(Key::Run, 1.0)], 13.0, 1.0 / 60.0);
        }
        assert!(m.items.iter().all(|i| i.key == Key::Run), "the walk has faded out");
    }
}

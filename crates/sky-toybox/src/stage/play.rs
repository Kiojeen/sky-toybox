//! Walking and flying through a scene as the kid, and flying the camera by itself.

use super::{Stage, clips::of_entry};
use crate::core::project::Project;
use crate::core::Library;
use glam::Vec3;
use sky_data::kid::anim::AnimEntryMeta;
use sky_film::ClipRef;
use sky_render::camera::OrbitCamera;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gait {
    #[default]
    Idle,
    Walk,
    Run,
    Jump,
    Flap,
    Glide,
    Dive,
}

/// The game's clips for moving about.
#[derive(Clone, Debug, Default)]
pub struct Gaits {
    idle: Option<ClipRef>,
    walk: Option<ClipRef>,
    run: Option<ClipRef>,
    jump: Option<ClipRef>,
    flap: Option<ClipRef>,
    glide: Option<ClipRef>,
    dive: Option<ClipRef>,
}

impl Gaits {
    pub fn find(entries: &[AnimEntryMeta]) -> Self {
        let first = |names: &[(&str, &str)]| {
            names.iter().find_map(|(pack, name)| entries.iter().find(|e| e.pack_name == *pack && e.name == *name)).map(of_entry)
        };
        Self {
            idle: first(&[("CharKidAnimGroundState", "idleStand")]),
            walk: first(&[("CharKidAnimGroundNav", "basicWalk_Action"), ("CharKidAnimGroundNav", "dPadWalk")]),
            run: first(&[("CharKidAnimGroundNav", "basicRun_Action"), ("CharKidAnimGroundNav", "dPadRun")]),
            jump: first(&[("CharKidAnimGroundAct", "jump"), ("CharKidAnimGroundNav", "jumpAscendFirstLoopL")]),
            flap: first(&[("CharKidAnimFlyAct", "flapU2"), ("CharKidAnimFlyAct", "flapPF1"), ("CharKidAnimFlyAct", "flap")]),
            glide: first(&[("CharKidAnimFlyState", "airIdle"), ("CharKidAnimFlyState", "hoverA")]),
            dive: first(&[("CharKidAnimFlyState", "dive"), ("CharKidAnimFlyState", "wingDive")]),
        }
    }

    pub fn clip(&self, gait: Gait) -> Option<&ClipRef> {
        match gait {
            Gait::Idle => self.idle.as_ref(),
            Gait::Walk => self.walk.as_ref().or(self.run.as_ref()),
            Gait::Run => self.run.as_ref().or(self.walk.as_ref()),
            Gait::Jump => self.jump.as_ref().or(self.glide.as_ref()),
            Gait::Flap => self.flap.as_ref().or(self.glide.as_ref()),
            Gait::Glide => self.glide.as_ref().or(self.flap.as_ref()),
            Gait::Dive => self.dive.as_ref().or(self.glide.as_ref()),
        }
    }
}

/// Stroll speed, studio units per second.
pub const WALK_SPEED: f32 = 4.2;
pub const RUN_SPEED: f32 = 12.5;
/// Ground the walk clip covers per second at its stored pace, measured from its planted foot.
pub const WALK_CLIP_SPEED: f32 = 15.8;
/// The same for the run clip, which bounds between steps.
pub const RUN_CLIP_SPEED: f32 = 45.0;
const HOP_SPEED: f32 = 11.0;
const GRAVITY: f32 = 30.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub forward: f32,
    pub right: f32,
    pub sprint: bool,
    pub jump_just_pressed: bool,
    pub glide_toggle_just_pressed: bool,
    pub dive_held: bool,
}

/// The kid while the user walks it.
#[derive(Clone, Debug)]
pub struct Walk {
    pub kid: u64,
    /// What the camera looked at before, to go back to.
    before: OrbitCamera,
    start: Vec3,
    pub pos: Vec3,
    vel: Vec3,
    yaw: f32,
    pitch_deg: f32,
    roll_deg: f32,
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
    anim_kind: Gait,
    anim_speed_mult: f32,
}

impl Walk {
    fn new(kid: u64, pos: Vec3, yaw_deg: f32, before: OrbitCamera) -> Self {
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
            anim_kind: Gait::Idle,
            anim_speed_mult: 1.0,
        }
    }

    pub fn step(
        &mut self,
        dt: f32,
        cam_yaw: f32,
        cam_pitch: f32,
        input: &Input,
        floor_y: f32,
    ) {
        let dt = dt.clamp(0.001, 0.05);
        self.flap_timer = (self.flap_timer - dt).max(0.0);
        self.flap_cooldown = (self.flap_cooldown - dt).max(0.0);
        if self.grounded {
            self.coyote_timer = 0.14;
        } else {
            self.coyote_timer = (self.coyote_timer - dt).max(0.0);
        }

        // Camera forward on XZ plane: camera eye = target + (sin(yaw), _, -cos(yaw)),
        // so forward from eye toward target on XZ is (-sin(yaw), 0, cos(yaw)).
        let cam_fwd = Vec3::new(-cam_yaw.sin(), 0.0, cam_yaw.cos()).normalize_or_zero();
        // Screen right matches the camera: forward × up, not the opposite.
        let cam_right = cam_fwd.cross(Vec3::Y).normalize_or_zero();
        let move_dir = (cam_fwd * input.forward + cam_right * input.right).normalize_or_zero();

        let moving = move_dir.length_squared() > 0.01;
        let mut yaw_diff = 0.0f32;
        if moving {
            let target_yaw = (-move_dir.x).atan2(-move_dir.z);
            let mut diff = target_yaw - self.yaw;
            while diff > std::f32::consts::PI {
                diff -= std::f32::consts::TAU;
            }
            while diff < -std::f32::consts::PI {
                diff += std::f32::consts::TAU;
            }
            yaw_diff = diff;
            let turn_rate = if self.flying { 6.5 } else { 9.0 };
            self.yaw += diff * (dt * turn_rate).min(1.0);
        }
        // A kid strides fully only when facing the way they are going, so a reversal turns
        // first and picks up speed as the body comes around.
        let facing = Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos());
        let stride = if moving {
            0.35 + 0.65 * facing.dot(move_dir).max(0.0)
        } else {
            1.0
        };

        if input.glide_toggle_just_pressed {
            if self.grounded && self.wing_energy >= 1.0 {
                // F opens the cape into a glide. Sky does not launch you like a jump.
                self.vel.y = 7.5;
                self.grounded = false;
                self.coyote_timer = 0.0;
                self.flying = true;
                self.glide_mode = true;
                self.flap_timer = 0.35;
                self.wing_energy = (self.wing_energy - 1.0).max(0.0);
            } else if !self.grounded {
                self.flying = !self.flying;
                self.glide_mode = self.flying;
            }
        }

        if input.jump_just_pressed {
            if self.grounded || self.coyote_timer > 0.0 {
                // A short hop. The next press in the air is the flap, not a double jump.
                self.vel.y = HOP_SPEED;
                self.grounded = false;
                self.coyote_timer = 0.0;
                self.flying = false;
                self.glide_mode = false;
            } else if self.wing_energy >= 1.0 && self.flap_cooldown <= 0.0 {
                self.wing_energy = (self.wing_energy - 1.0).max(0.0);
                self.vel.y = (self.vel.y.max(2.0) + 9.0).min(13.0);
                let burst_dir = if moving {
                    move_dir
                } else {
                    Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos())
                };
                self.vel.x += burst_dir.x * 3.2;
                self.vel.z += burst_dir.z * 3.2;
                self.flying = true;
                self.glide_mode = true;
                self.flap_timer = 0.4;
                self.flap_cooldown = 0.38;
            }
        }

        // Camera-pitch 3D flight thrust & dive boost
        let target_pitch_deg: f32;
        let mut target_roll_deg = (yaw_diff * 22.0).clamp(-12.0, 12.0);
        let diving_flight = self.flying && self.glide_mode && input.dive_held;

        // Speeds are in the kid mesh's units (the body is about 15 tall).
        let target_speed = if self.flying && self.glide_mode {
            if diving_flight {
                if input.sprint { 13.0 } else { 10.5 }
            } else if input.sprint {
                8.0
            } else if moving {
                6.2
            } else {
                3.6
            }
        } else if !self.grounded {
            if moving {
                if input.sprint { 6.0 } else { 4.2 }
            } else {
                0.0
            }
        } else if moving {
            (if input.sprint { RUN_SPEED } else { WALK_SPEED }) * stride
        } else {
            0.0
        };

        let cur_speed = Vec3::new(self.vel.x, 0.0, self.vel.z).length();
        let accel = if self.grounded {
            if !moving {
                // Ease to a stop over a couple of steps.
                9.0
            } else if target_speed < cur_speed {
                10.0
            } else {
                6.5
            }
        } else if self.flying {
            5.0
        } else {
            4.5
        };
        let desired_xz = if moving { move_dir * target_speed } else { Vec3::ZERO };
        self.vel.x += (desired_xz.x - self.vel.x) * (dt * accel).min(1.0);
        self.vel.z += (desired_xz.z - self.vel.z) * (dt * accel).min(1.0);

        if self.grounded {
            // Standing gives the cape back slowly. Sky does not refill a full bar in a few seconds.
            self.wing_energy = (self.wing_energy + dt * 0.45).min(self.max_wing_energy);
            self.flying = false;
            self.glide_mode = false;
            target_pitch_deg = 0.0;
        } else {
            if diving_flight {
                // A dive is its own drop. Looking around does not replace it.
                let dive_vy = -12.0;
                self.vel.y += (dive_vy - self.vel.y) * (dt * 4.0).min(1.0);
                if moving {
                    self.wing_energy = (self.wing_energy - dt * 0.85).max(0.0);
                    if self.wing_energy <= 0.0 {
                        self.glide_mode = false;
                    }
                }
            } else if self.flying && self.glide_mode {
                // Open wings sink at a steady rate. A flap is what climbs, not the camera.
                let sink = -2.6;
                self.vel.y += (sink - self.vel.y) * (dt * 2.4).min(1.0);
            } else {
                self.vel.y += -GRAVITY * dt;
            }

            let horiz_spd = Vec3::new(self.vel.x, 0.0, self.vel.z).length();
            if self.flying {
                let look = (-cam_pitch.to_degrees() * 0.12).clamp(-6.0, 6.0);
                target_pitch_deg = if diving_flight {
                    -50.0
                } else if horiz_spd > 2.0 {
                    (-14.0 + look).clamp(-28.0, 4.0)
                } else {
                    -8.0 + look
                };
                target_roll_deg = (yaw_diff * 28.0 + input.right * 10.0).clamp(-24.0, 24.0);
            } else {
                target_pitch_deg = (-self.vel.y * 0.35).clamp(-12.0, 8.0);
            }
        }

        self.pitch_deg += (target_pitch_deg - self.pitch_deg) * (dt * 6.0).min(1.0);
        self.roll_deg += (target_roll_deg - self.roll_deg) * (dt * 6.0).min(1.0);

        self.pos += self.vel * dt;

        // Ground & smooth step-up collision against loaded map floor
        if self.pos.y <= floor_y + 0.12 && self.vel.y <= 0.8 {
            self.pos.y = floor_y;
            self.vel.y = 0.0;
            self.grounded = true;
            self.flying = false;
            self.glide_mode = false;
        } else if self.grounded && self.pos.y > floor_y && self.pos.y <= floor_y + 0.65 && self.vel.y <= 0.0 {
            // Walk smoothly down gentle steps/ramps without fluttering into airborne state
            self.pos.y = floor_y;
        } else if self.pos.y > floor_y + 0.25 {
            self.grounded = false;
        }

        let horiz_spd = Vec3::new(self.vel.x, 0.0, self.vel.z).length();
        self.anim_kind = if self.grounded {
            if horiz_spd > (WALK_SPEED + RUN_SPEED) * 0.5 {
                Gait::Run
            } else if horiz_spd > 0.45 {
                Gait::Walk
            } else {
                Gait::Idle
            }
        } else if self.flap_timer > 0.0 {
            Gait::Flap
        } else if diving_flight || (self.flying && self.vel.y < -9.5) {
            Gait::Dive
        } else if self.flying {
            Gait::Glide
        } else {
            Gait::Jump
        };
        self.anim_speed_mult = match self.anim_kind {
            Gait::Idle => 1.0,
            // The clip rate follows the ground speed, so a planted foot stays planted.
            Gait::Walk => (horiz_spd / WALK_CLIP_SPEED).clamp(0.2, 0.62),
            Gait::Run => (horiz_spd / RUN_CLIP_SPEED).clamp(0.3, 0.7),
            Gait::Flap => 0.7,
            _ => 0.5,
        };
    }
}

/// Reads W A S D, Shift, Space, F and C.
fn keys(ctx: &egui::Context) -> Input {
    if ctx.egui_wants_keyboard_input() {
        return Input::default();
    }
    ctx.input(|i| {
        let axis = |plus: [egui::Key; 2], minus: [egui::Key; 2]| {
            let down = |k: [egui::Key; 2]| k.iter().any(|k| i.key_down(*k)) as i32;
            (down(plus) - down(minus)) as f32
        };
        use egui::Key::*;
        Input {
            forward: axis([W, ArrowUp], [S, ArrowDown]),
            right: axis([D, ArrowRight], [A, ArrowLeft]),
            sprint: i.modifiers.shift,
            jump_just_pressed: i.key_pressed(Space),
            glide_toggle_just_pressed: i.key_pressed(F),
            dive_held: i.key_down(C),
        }
    })
}

impl Stage {
    pub fn toggle_walk(&mut self, project: &mut Project) {
        if self.walk.is_some() {
            return self.stop_walk(project);
        }
        let Some(k) = project.kid() else { return };
        let [x, y, z] = k.at.offset;
        let ground = self.floor(x, z, y + 15.0).unwrap_or(0.0);
        self.fly = false;
        self.walk = Some(Walk::new(k.id, Vec3::new(x, ground, z), k.at.yaw_deg, self.camera.clone()));
        self.selection = super::Selection::Kid;
        self.camera.auto_rotate = false;
        self.camera.distance = 32.0;
        self.camera.pitch = 0.22;
    }

    /// Leaves the kid where it walked to and takes the camera back, moved along with it.
    pub fn stop_walk(&mut self, project: &mut Project) {
        let Some(w) = self.walk.take() else { return };
        self.camera = OrbitCamera { target: w.before.target + (w.pos - w.start), ..w.before };
        self.clock_mut(w.kid).instead = None;
        if let Some(k) = project.scene_mut().kid_mut(w.kid) {
            (k.at.pitch_deg, k.at.roll_deg) = (0.0, 0.0);
        }
    }

    /// One frame of walking, or of flying the camera.
    pub fn step_moves(&mut self, project: &mut Project, lib: &Library, ctx: &egui::Context, dt: f32) {
        if self.walk.is_some() {
            self.step_walk(project, lib, &keys(ctx), dt);
        } else if self.fly {
            self.step_fly(ctx, dt);
        }
    }

    pub fn step_walk(&mut self, project: &mut Project, lib: &Library, input: &Input, dt: f32) {
        let Some(mut w) = self.walk.take() else { return };
        let Some(k) = project.scene_mut().kid_mut(w.kid) else { return };
        let ground = self.floor(w.pos.x, w.pos.z, w.pos.y + 4.5).unwrap_or(0.0);
        w.step(dt, self.camera.yaw, self.camera.pitch, input, ground);
        k.at.offset = w.pos.to_array();
        k.at.yaw_deg = w.yaw.to_degrees();
        (k.at.pitch_deg, k.at.roll_deg) = (w.pitch_deg, w.roll_deg);
        self.camera.target = self.camera.target.lerp(w.pos + Vec3::Y * 7.2, (dt * 10.0).min(1.0));
        self.clock_mut(w.kid).instead = lib.gaits.clip(w.anim_kind).map(|c| (c.clone(), w.anim_speed_mult));
        self.walk = Some(w);
    }

    /// W A S D moves along the view, E and Q go up and down, Shift is faster. Speed grows with
    /// the zoom distance, so crossing a level and nudging a close-up both work.
    fn step_fly(&mut self, ctx: &egui::Context, dt: f32) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let i = keys(ctx);
        let up = ctx.input(|i| i.key_down(egui::Key::E) as i32 - i.key_down(egui::Key::Q) as i32) as f32;
        let (right, _, back) = self.camera.basis();
        let go = -back * i.forward + right * i.right + Vec3::Y * up;
        if go.length_squared() > 0.0 {
            let speed = self.camera.distance.clamp(12.0, 120.0) * if i.sprint { 4.0 } else { 1.0 };
            self.camera.target += go.normalize() * speed * dt;
            ctx.request_repaint();
        }
    }
}

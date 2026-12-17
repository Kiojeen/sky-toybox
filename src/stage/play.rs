//! Walking and flying through a scene as the kid, and flying the camera by itself.

use super::walk::Key;
use super::{Stage, clips::of_entry};
use crate::core::project::Project;
use crate::core::Library;
use glam::Vec3;
use data::kid::anim::AnimEntryMeta;
use film::ClipRef;
use render::camera::OrbitCamera;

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
    /// One for each [`Key`], in its order.
    table: Vec<Option<ClipRef>>,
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
            table: Key::ALL.iter().map(|k| first(k.names())).collect(),
            idle: first(&[("CharKidAnimGroundState", "idleStand")]),
            walk: first(&[("CharKidAnimGroundNav", "basicWalk_Action"), ("CharKidAnimGroundNav", "dPadWalk")]),
            run: first(&[("CharKidAnimGroundNav", "basicRun_Action"), ("CharKidAnimGroundNav", "dPadRun")]),
            jump: first(&[("CharKidAnimGroundAct", "jump"), ("CharKidAnimGroundNav", "jumpAscendFirstLoopL")]),
            flap: first(&[("CharKidAnimFlyAct", "flapU2"), ("CharKidAnimFlyAct", "flapPF1"), ("CharKidAnimFlyAct", "flap")]),
            glide: first(&[("CharKidAnimFlyState", "airIdle"), ("CharKidAnimFlyState", "hoverA")]),
            dive: first(&[("CharKidAnimFlyState", "dive"), ("CharKidAnimFlyState", "wingDive")]),
        }
    }

    /// The clip for one part of a movement.
    pub fn part(&self, key: Key) -> Option<&ClipRef> {
        self.table.get(key as usize)?.as_ref()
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

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub forward: f32,
    pub right: f32,
    pub sprint: bool,
    pub jump_just_pressed: bool,
    pub glide_toggle_just_pressed: bool,
    pub dive_held: bool,
    /// The cape never runs out of light.
    pub endless_flaps: bool,
}

/// The kid while the user walks it.
pub use super::walk::Walk;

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
            endless_flaps: false,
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
        let clock = self.clock_mut(w.kid);
        (clock.instead, clock.mix) = (None, Vec::new());
        if let Some(k) = project.scene_mut().kid_mut(w.kid) {
            (k.at.pitch_deg, k.at.roll_deg) = (0.0, 0.0);
        }
    }

    /// One frame of walking, or of flying the camera.
    pub fn step_moves(&mut self, project: &mut Project, lib: &Library, ctx: &egui::Context, endless_flaps: bool, dt: f32) {
        if self.walk.is_some() {
            self.step_walk(project, lib, &Input { endless_flaps, ..keys(ctx) }, dt);
        } else if self.fly {
            self.step_fly(ctx, dt);
        }
    }

    pub fn step_walk(&mut self, project: &mut Project, lib: &Library, input: &Input, dt: f32) {
        let Some(mut w) = self.walk.take() else { return };
        let Some(k) = project.scene_mut().kid_mut(w.kid) else { return };
        let ground = self.floor(w.pos.x, w.pos.z, w.pos.y + 4.5).unwrap_or(0.0);
        let before = w.pos;
        w.step(dt, self.camera.yaw, self.camera.pitch, input, ground);
        k.at.offset = w.pos.to_array();
        k.at.yaw_deg = w.yaw.to_degrees();
        (k.at.pitch_deg, k.at.roll_deg) = (w.pitch_deg, w.roll_deg);
        // The view keeps up with a kid in flight, which is several times as fast as one on foot.
        // The view moves with the kid by the very step it took, so that it does not trail at speed
        // (an easing alone is always one stride behind, and the kid then seems to judder on the
        // screen); only what is left of the distance eases away.
        let keep_up = if w.flying() { 16.0 } else { 10.0 };
        self.camera.target += w.pos - before;
        self.camera.target = self.camera.target.lerp(w.pos + Vec3::Y * 7.2, (dt * keep_up).min(1.0));
        let clock = self.clock_mut(w.kid);
        clock.instead = None;
        clock.mix = w.parts(&lib.gaits);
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

//! Walking and flying through a scene as the kid, and flying the camera by itself.

use super::walk::{HEIGHT, Key, RADIUS, STEP, Terrain, follow_share, swing_rate};
pub use super::walk::{Beat, Feet};
use super::feel::Heard;
use super::{Stage, clips::of_entry};
use crate::core::cx::Cx;
use crate::core::project::Project;
use crate::core::Library;
use glam::Vec3;
use data::kid::anim::AnimEntryMeta;
use data::world::surface::Surface;
use film::ClipRef;
use render::camera::OrbitCamera;
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gait {
    #[default]
    Idle,
    Walk,
    Jog,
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
            Gait::Jog => self.part(Key::Jog).or(self.walk.as_ref()),
            Gait::Run => self.run.as_ref().or(self.walk.as_ref()),
            Gait::Jump => self.jump.as_ref().or(self.glide.as_ref()),
            Gait::Flap => self.flap.as_ref().or(self.glide.as_ref()),
            Gait::Glide => self.glide.as_ref().or(self.flap.as_ref()),
            Gait::Dive => self.dive.as_ref().or(self.glide.as_ref()),
        }
    }
}

/// Ground the walk clip covers per second at its stored pace, measured from its planted foot.
/// Studio units: a kid is about 15 tall, so this is a stroll of about a body height a second.
pub const WALK_CLIP_SPEED: f32 = 15.8;
/// The same for the jog clip.
pub const JOG_CLIP_SPEED: f32 = 28.0;
/// The same for the run clip, which bounds between steps.
pub const RUN_CLIP_SPEED: f32 = 45.0;

impl Gait {
    /// The gait whose clip, played at its own pace, keeps up with a kid going `speed` studio
    /// units a second: the nearest of walk, jog and run. A kid on a path is shown in it, so the
    /// feet cover the ground as they step and the film does not look slowed down.
    pub fn for_speed(speed: f32) -> Gait {
        if speed > (JOG_CLIP_SPEED + RUN_CLIP_SPEED) * 0.5 {
            Gait::Run
        } else if speed > (WALK_CLIP_SPEED + JOG_CLIP_SPEED) * 0.5 {
            Gait::Jog
        } else {
            Gait::Walk
        }
    }

    /// Ground one second of the gait's clip covers at its own pace.
    pub fn clip_speed(self) -> f32 {
        match self {
            Gait::Jog => JOG_CLIP_SPEED,
            Gait::Run => RUN_CLIP_SPEED,
            _ => WALK_CLIP_SPEED,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub forward: f32,
    pub right: f32,
    /// On foot, walk instead of running.
    pub walk: bool,
    /// In the air, go faster for as long as the cape has light.
    pub boost: bool,
    pub jump_just_pressed: bool,
    pub jump_held: bool,
    pub dive_held: bool,
    /// The cape never runs out of light.
    pub endless_flaps: bool,
    /// All the ground is ice, as the scene's "Icy ground" says.
    pub icy_ground: bool,
}

/// The keys of the walk, as the card on the stage and the tutorial show them. The key that
/// starts and stops the walk is the user's own and is added where it is shown.
pub const KEYS: [(&str, &str); 6] = [
    ("W A S D", "run along the view"),
    ("Shift", "walk, or fly faster"),
    ("Space", "jump, and in the air flap"),
    ("Hold Space", "take off and climb"),
    ("C", "dive"),
    ("Drag", "look, scroll to zoom"),
];

/// The kid while the user walks it.
pub use super::walk::Walk;

/// Reads W A S D or the arrows, Shift, Space and C.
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
            walk: i.modifiers.shift,
            boost: i.modifiers.shift,
            jump_just_pressed: i.key_pressed(Space),
            jump_held: i.key_down(Space),
            dive_held: i.key_down(C),
            endless_flaps: false,
            icy_ground: false,
        }
    })
}

/// The slowest and fastest the free camera may be set to fly, times its usual speed.
pub const CAMERA_SPEEDS: (f32, f32) = (0.05, 10.0);

/// Seconds of the kid's speed the view looks ahead by.
const LOOK_AHEAD: f32 = 0.10;
/// How far above the ground the view keeps while following a kid, in studio units.
const CAMERA_CLEAR: f32 = 2.5;
/// The highest the view may be raised to keep clear of the ground, in radians.
const MOST_PITCH: f32 = 1.2;

/// The pitch for a camera orbiting `target_y` at `distance` that keeps it `clear` above
/// `ground`: the one it has, or higher when the ground is in the way.
pub(super) fn pitch_above(pitch: f32, target_y: f32, distance: f32, ground: f32, clear: f32) -> f32 {
    let need = ((ground + clear - target_y) / distance.max(1e-3)).clamp(-1.0, 1.0).asin();
    pitch.max(need).min(MOST_PITCH.max(pitch))
}

impl Terrain for Stage {
    fn ground(&self, x: f32, z: f32, max_y: f32) -> Option<(f32, Option<Surface>)> {
        self.render.map_ground_at(x, z, max_y)
    }

    fn push(&self, at: Vec3) -> Option<Vec3> {
        self.render.map_wall_push(at, RADIUS, STEP, HEIGHT)
    }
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
        self.render.movement.clear();
        self.walk = Some(Walk::new(k.id, Vec3::new(x, ground, z), k.at.yaw_deg, self.camera.clone()));
        self.selection = super::Selection::Kid;
        self.camera.auto_rotate = false;
        self.camera.distance = 32.0;
        self.camera.pitch = 0.22;
        // Behind the kid, so that forward is the way it faces.
        self.camera.yaw = PI - k.at.yaw_deg.to_radians();
    }

    /// Leaves the kid where it walked to and takes the camera back, moved along with it.
    pub fn stop_walk(&mut self, project: &mut Project) {
        let Some(w) = self.walk.take() else { return };
        self.feel.stop();
        self.render.movement.set(None, &[]);
        self.camera = OrbitCamera { target: w.before.target + (w.pos - w.start), ..w.before };
        let clock = self.clock_mut(w.kid);
        (clock.instead, clock.mix) = (None, Vec::new());
        if let Some(k) = project.scene_mut().kid_mut(w.kid) {
            (k.at.pitch_deg, k.at.roll_deg) = (0.0, 0.0);
        }
    }

    /// One frame of walking, or of flying the camera.
    pub fn step_moves(&mut self, cx: &mut Cx, ctx: &egui::Context) {
        if self.walk.is_some() {
            let heard = Heard::of(cx.prefs);
            self.feel.prepare(ctx, cx.jobs, cx.lib, cx.audio, heard.any());
            let input = Input { endless_flaps: cx.prefs.endless_flaps, ..self.fingers.asked.over(keys(ctx)) };
            self.step_walk(&mut cx.session.project, cx.lib, &input, heard, cx.dt);
        } else if self.fly {
            self.step_fly(ctx, cx.dt, cx.prefs.camera_speed);
        }
    }

    pub fn step_walk(&mut self, project: &mut Project, lib: &Library, input: &Input, heard: Heard, dt: f32) {
        let Some(mut w) = self.walk.take() else { return };
        let level_surface = project.scene().level.as_ref().map_or(Surface::Earth, |l| Surface::of_level(&l.id));
        let input = &Input { icy_ground: input.icy_ground || project.scene().level.as_ref().is_some_and(|l| l.icy), ..*input };
        let Some(k) = project.scene_mut().kid_mut(w.kid) else { return };
        let before = w.shown();
        w.step(dt, self.camera.yaw, self.camera.pitch, input, &*self, &lib.feet);
        let at = w.shown();
        k.at.offset = at.to_array();
        k.at.yaw_deg = w.yaw.to_degrees();
        (k.at.pitch_deg, k.at.roll_deg) = (w.pitch_deg, w.roll_deg);
        self.feel.step(&mut self.render, &mut w, level_surface, heard, dt);
        // The view keeps up with a kid in flight, which is several times as fast as one on foot.
        // The view moves with the kid by the very step it took, so that it does not trail at speed
        // (an easing alone is always one stride behind, and the kid then seems to judder on the
        // screen); only what is left of the distance eases away. It looks a little ahead of a kid
        // that goes fast, and draws back and widens as the speed rises, as the game's does.
        let keep_up = if w.flying() { 16.0 } else { 10.0 };
        let vel = w.velocity();
        let lead = Vec3::new(vel.x, 0.0, vel.z) * LOOK_AHEAD;
        self.camera.target += at - before;
        self.camera.target = self.camera.target.lerp(at + Vec3::Y * 7.2 + lead, 1.0 - (-keep_up * dt).exp());
        // Left alone, the view comes round behind the kid as it goes.
        w.looked += dt;
        self.camera.yaw += swing_rate(self.camera.yaw, vel, self.camera.distance, w.flying()) * follow_share(w.looked) * dt;
        let (dolly, widen) = w.camera_pull(dt);
        self.camera.distance = (self.camera.distance + dolly).max(2.5);
        self.camera.fov_deg = (self.camera.fov_deg + widen).clamp(20.0, 110.0);
        // Behind a kid on a rise, the view would end up in the hill: it climbs over it instead.
        let eye = self.camera.eye();
        if let Some(ground) = self.floor(eye.x, eye.z, eye.y.max(w.pos.y) + 6.0) {
            let want = pitch_above(self.camera.pitch, self.camera.target.y, self.camera.distance, ground, CAMERA_CLEAR);
            self.camera.pitch += (want - self.camera.pitch) * (1.0 - (-8.0 * dt).exp());
        }
        let clock = self.clock_mut(w.kid);
        clock.instead = None;
        clock.mix = w.parts(&lib.gaits);
        self.walk = Some(w);
    }

    /// W A S D moves along the view, E and Q go up and down, Shift is faster. Speed grows with
    /// the zoom distance, so crossing a level and nudging a close-up both work, times `speed`,
    /// the user's own setting.
    fn step_fly(&mut self, ctx: &egui::Context, dt: f32, speed: f32) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let hand = self.fingers.asked;
        let i = hand.over(keys(ctx));
        let up = ctx.input(|i| i.key_down(egui::Key::E) as i32 - i.key_down(egui::Key::Q) as i32) as f32 + f32::from(hand.up) - f32::from(hand.down);
        let (right, _, back) = self.camera.basis();
        let go = -back * i.forward + right * i.right + Vec3::Y * up;
        if go.length_squared() > 0.0 {
            let speed = self.camera.distance.clamp(12.0, 120.0) * speed.clamp(CAMERA_SPEEDS.0, CAMERA_SPEEDS.1) * if i.boost { 4.0 } else { 1.0 };
            // A stick pushed half as far goes half as fast.
            self.camera.target += go.clamp_length_max(1.0) * speed * dt;
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_climbs_over_a_hill_and_never_sinks_for_nothing() {
        // Level ground well below the kid's eyes: nothing to do.
        assert_eq!(pitch_above(0.22, 7.2, 32.0, 0.0, CAMERA_CLEAR), 0.22);
        // A rise behind the kid at the height of its eyes lifts the view a little.
        let up = pitch_above(0.1, 7.2, 32.0, 12.0, CAMERA_CLEAR);
        assert!(up > 0.2 && up < 0.3, "{up}");
        let eye_y = 7.2 + 32.0 * up.sin();
        assert!((eye_y - 14.5).abs() < 0.01, "the eye ends {} above the hill", eye_y - 12.0);
        // A wall of ground does not send the view straight up, and a high view is left alone.
        assert!(pitch_above(0.1, 7.2, 32.0, 200.0, CAMERA_CLEAR) <= MOST_PITCH);
        assert_eq!(pitch_above(1.3, 7.2, 32.0, 0.0, CAMERA_CLEAR), 1.3);
        assert!(pitch_above(0.1, 7.2, 0.0, 12.0, CAMERA_CLEAR).is_finite());
    }
}

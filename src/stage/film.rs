//! Films on the stage: a moment of one becomes pictures to draw.
//!
//! Everything but the wind is a function of film time, so scrubbing, playing and exporting
//! agree. Wind has momentum; it starts settled at each shot and an export steps it evenly, which
//! makes exports repeat exactly.

use super::capture::Picture;
use super::clips::{self, CLIP_RATE, Playing};
use super::play::Gait;
use super::{KidShow, Show, Stage};
use crate::core::{Jobs, Kid, Library, Project, Scene};
use egui_wgpu::RenderState;
use glam::{Quat, Vec3};
use data::kid::wind::rest_springs;
use data::scene::AvatarSceneTransform;
use film::camera::Pose;
use film::{Film, Role, Shot, ShotTime};
use render::camera::{OrbitCamera, focal_mm_to_fov, fov_to_focal_mm};
use render::stage::Finish;

/// How long one thing a kid does takes to hand over to the next, in seconds.
pub(crate) const FADE: f32 = 0.3;
/// Slower than this along its path, a kid stands.
pub(crate) const STANDS: f32 = 0.35;
/// Where a kid's eyes are, for cameras that look at it.
const EYES: f32 = 9.6;

/// A scene and how it is shown. A film frame is one of these, or two during a crossfade.
pub struct Layer {
    pub scene: u64,
    pub show: Show,
}

/// What a kid is busy with.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    Act(u64),
    Going(Gait),
    /// What it does in the scene.
    Own,
}

fn doing(role: Option<&Role>, t: f32) -> Doing {
    let Some(r) = role else { return Doing::Own };
    if let Some(a) = r.act_at(t) {
        return Doing::Act(a.id);
    }
    match r.place(t) {
        Some(p) if r.walk && p.speed > STANDS => Doing::Going(Gait::for_speed(p.speed)),
        _ => Doing::Own,
    }
}

/// The clip for `what`, `t` seconds into the shot; also past its end, for fading out of it.
fn playing(what: Doing, role: Option<&Role>, kid: &Kid, t: f32, lib: &mut Library) -> Option<Playing> {
    match what {
        Doing::Act(id) => {
            let a = role?.acts.iter().find(|a| a.id == id)?;
            clips::at(&a.clips, a.played(t) * CLIP_RATE, a.looping, lib).map(|p| p.with_effects(a.effects))
        }
        Doing::Going(g) => {
            let clip = lib.gaits.clip(g)?.clone();
            // By ground covered, so planted feet stay planted.
            let secs = role?.place(t)?.walked / g.clip_speed();
            clips::at(std::slice::from_ref(&clip), secs, true, lib)
        }
        Doing::Own => {
            let p = &kid.play;
            let own = lib.clips_of(p);
            let secs = match p.paused {
                Some(at) => at * clips::lengths(&own, p.looping, lib).iter().sum::<f32>(),
                None => t * CLIP_RATE * p.speed,
            };
            clips::at(&own, secs, p.looping, lib).map(|c| c.with_effects(p.effects))
        }
    }
}

/// What it did before and how much of that is left, while one thing hands over to the next.
fn fading(now: Doing, role: Option<&Role>, t: f32) -> Option<(Doing, f32)> {
    let was = |back: f32| doing(role, (t - back).max(0.0));
    const STEPS: usize = 6;
    let step = FADE / STEPS as f32;
    let i = (1..=STEPS).find(|i| was(*i as f32 * step) != now)?;
    let (mut near, mut far) = ((i - 1) as f32 * step, i as f32 * step);
    for _ in 0..6 {
        let mid = (near + far) * 0.5;
        if was(mid) == now { near = mid } else { far = mid }
    }
    Some((was(far), (1.0 - near / FADE).clamp(0.0, 1.0)))
}

/// Where a kid stands `t` seconds into a shot.
pub fn place_of(role: Option<&Role>, kid: &Kid, t: f32) -> AvatarSceneTransform {
    match role.and_then(|r| r.place(t)) {
        Some(p) => AvatarSceneTransform { offset: p.pos, yaw_deg: p.yaw.map_or(kid.at.yaw_deg, f32::to_degrees), ..kid.at },
        None => kid.at,
    }
}

/// Where a kid is and which way it faces, in radians, `t` seconds into a shot.
fn standing(role: Option<&Role>, kid: &Kid, t: f32) -> (Vec3, f32) {
    let at = place_of(role, kid, t.max(0.0));
    (Vec3::from(at.offset), at.yaw_deg.to_radians())
}

/// A kid as a camera that takes `lag` seconds to catch up sees it: where it was lately, most of
/// all just now. Only film time goes in, so the preview, a scrub and an export agree.
fn caught_up(role: Option<&Role>, kid: &Kid, t: f32, lag: f32) -> (Vec3, f32) {
    if lag <= 0.0 {
        return standing(role, kid, t);
    }
    // Weights fall off as e^(-s/lag); past four lags they add almost nothing.
    const SAMPLES: usize = 40;
    let reach = 4.0 * lag;
    let (mut pos, mut ahead, mut sum) = (Vec3::ZERO, Vec3::ZERO, 0.0);
    for k in 0..SAMPLES {
        let s = (k as f32 + 0.5) * reach / SAMPLES as f32;
        let w = (-s / lag).exp();
        let (p, yaw) = standing(role, kid, t - s);
        pos += p * w;
        // Headings are mixed as directions, so a turn past 180 degrees does not spin round.
        ahead += Vec3::new(-yaw.sin(), 0.0, -yaw.cos()) * w;
        sum += w;
    }
    let yaw = if ahead.length_squared() > 1e-8 { (-ahead.x).atan2(-ahead.z) } else { standing(role, kid, t).1 };
    (pos / sum, yaw)
}

/// How a camera that follows a kid carries its keys at one moment. Keys are framed on the kid
/// as it stands at the start of the shot.
#[derive(Clone, Copy, Debug)]
pub struct Carry {
    from: Vec3,
    to: Vec3,
    turn: Quat,
}

impl Carry {
    fn point(&self, p: [f32; 3]) -> [f32; 3] {
        (self.to + self.turn * (Vec3::from(p) - self.from)).to_array()
    }

    fn back(&self, p: [f32; 3]) -> [f32; 3] {
        (self.from + self.turn.inverse() * (Vec3::from(p) - self.to)).to_array()
    }

    /// A keyed camera as it is at that moment.
    pub fn apply(&self, p: Pose) -> Pose {
        Pose { eye: self.point(p.eye), target: self.point(p.target), ..p }
    }

    /// The key that puts the camera at `p` at that moment.
    pub fn undo(&self, p: Pose) -> Pose {
        Pose { eye: self.back(p.eye), target: self.back(p.target), ..p }
    }
}

/// What following a kid does to a shot's camera `t` seconds in; `None` when it follows nobody.
pub fn carry(shot: &Shot, scene: &Scene, t: f32) -> Option<Carry> {
    let kid = shot.camera.follow.and_then(|id| scene.kid(id))?;
    let role = shot.role(kid.id);
    let (from, yaw0) = standing(role, kid, 0.0);
    let (to, yaw) = caught_up(role, kid, t, shot.camera.lag.clamp(0.0, film::camera::MOST_LAG));
    let turn = if shot.camera.turns_with { Quat::from_rotation_y(yaw - yaw0) } else { Quat::IDENTITY };
    Some(Carry { from, to, turn })
}

/// A camera a little above and behind a kid at the start of a shot, looking over it the way it
/// goes: where a camera that follows a walk usually starts.
pub fn behind(shot: &Shot, kid: &Kid, focal_mm: f32) -> Pose {
    let (at, yaw) = standing(shot.role(kid.id), kid, 0.0);
    let ahead = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let size = kid.at.scale.max(0.2);
    let eye = at - ahead * 30.0 * size + Vec3::Y * 13.0 * size;
    let target = at + ahead * 6.0 * size + Vec3::Y * 7.0 * size;
    Pose { eye: eye.to_array(), target: target.to_array(), focal_mm, ..Pose::default() }
}

/// A shot's camera before its hands shake, `t` seconds in.
pub fn aim(shot: &Shot, scene: &Scene, t: f32) -> Pose {
    let mut p = shot.camera.at(t);
    if let Some(c) = carry(shot, scene, t) {
        p = c.apply(p);
    }
    if let Some(k) = shot.camera.look_at.and_then(|id| scene.kid(id)) {
        let at = place_of(shot.role(k.id), k, t);
        p.target = (Vec3::from(at.offset) + Vec3::Y * EYES * at.scale).to_array();
    }
    p
}

pub fn pose_of(c: &OrbitCamera) -> Pose {
    Pose { eye: c.eye().to_array(), target: c.target.to_array(), roll_deg: c.roll_deg, focal_mm: fov_to_focal_mm(c.fov_deg), f_stop: 0.0, focus: 0.0 }
}

pub fn camera_at(p: &Pose) -> OrbitCamera {
    let mut c = OrbitCamera::default();
    c.look(p.eye.into(), p.target.into());
    c.fov_deg = focal_mm_to_fov(p.focal_mm.clamp(8.0, 400.0));
    c.roll_deg = p.roll_deg;
    c
}

impl Stage {
    /// The film at `t`. `dt` is the time since the last picture, 0 when it did not run on.
    /// `by_hand` replaces the camera of one shot while the user moves it.
    pub fn film_at(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, film: &Film, t: f32, dt: f32, by_hand: Option<(u64, Pose)>) -> Vec<Layer> {
        let Some(m) = film.at(t) else { return Vec::new() };
        let mut out = vec![self.shot_at(gpu, lib, project, film, m.main, t, dt, by_hand)];
        if let Some((over, mix)) = m.over {
            out[0].show.finish.keep = true;
            let mut top = self.shot_at(gpu, lib, project, film, over, t, dt, by_hand);
            top.show.finish.over = Some(mix);
            out.push(top);
        }
        if let Some(l) = out.last_mut() {
            l.show.finish.dip = m.dip;
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn shot_at(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, film: &Film, at: ShotTime, film_t: f32, dt: f32, by_hand: Option<(u64, Pose)>) -> Layer {
        let (shot, t) = (&film.shots[at.shot], at.t);
        let scene = project.scene_by_id(shot.scene).unwrap_or(project.scene());
        self.bring(gpu, scene.id);
        let pose = match by_hand {
            Some((id, p)) if id == shot.id => p,
            _ => shot.camera.shaken(aim(shot, scene, t), t),
        };
        let wind = shot.look.wind.unwrap_or(scene.wind);
        let mut kids = Vec::with_capacity(scene.kids.len());
        for k in &scene.kids {
            let role = shot.role(k.id);
            let mut place = place_of(role, k, t);
            // Marks are put on the ground; between them the way goes over it.
            if role.is_some_and(|r| r.path.len() > 1)
                && let Some(y) = self.floor(place.offset[0], place.offset[2], place.offset[1] + 5.0).filter(|y| (y - place.offset[1]).abs() < 8.0)
            {
                place.offset[1] = y;
            }
            let now = doing(role, t);
            let clip = playing(now, role, k, t, lib);
            let fade = fading(now, role, t).and_then(|(was, left)| Some((playing(was, role, k, t, lib)?, left)));
            // Two shots of one scene can show at once, so odd and even shots have their own wind.
            let key = k.id | (1 << 62) | ((at.shot as u64 & 1) << 61);
            if self.film_winds.insert(key, shot.id) != Some(shot.id) {
                self.winds.remove(&key);
                rest_springs(key);
                self.settle_wind(key, &wind, None);
            }
            let blown = self.step_wind(key, &wind, place, dt, true);
            kids.push(KidShow { visible: k.visible && !shot.hides(k.id), clip, fade, layers: Vec::new(), at: place, wind: blown, pose: None });
        }
        let g = shot.look.grade;
        Layer {
            scene: scene.id,
            show: Show {
                camera: camera_at(&pose),
                lighting: shot.look.lighting.unwrap_or(scene.lighting),
                style: shot.look.style.unwrap_or(scene.style),
                rig: shot.look.rig.unwrap_or(scene.rig),
                level: match &shot.look.level {
                    Some(l) => scene.level_look.clone().with_light_of(l),
                    None => scene.level_look.clone(),
                },
                background: scene.background,
                pedestal: scene.pedestal,
                kids,
                active: scene.active_index().unwrap_or(0),
                time: film_t,
                transparent: false,
                bare: false,
                finish: Finish {
                    lens: super::focus::lens(shot, scene, &pose, t),
                    exposure: g.exposure,
                    contrast: g.contrast,
                    saturation: g.saturation,
                    warmth: g.warmth,
                    vignette: g.vignette,
                    grain: g.grain,
                    ..Finish::default()
                },
            },
        }
    }

    /// Starts wind and sparks afresh: before an export, and after a jump in time.
    pub fn film_rewind(&mut self) {
        self.render.clear_particles();
        for key in std::mem::take(&mut self.film_winds).into_keys() {
            self.winds.remove(&key);
            rest_springs(key);
        }
    }

    /// Draws a film frame into the viewport, `pixels` large.
    pub fn film_draw(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, layers: &[Layer], pixels: [u32; 2], ctx: &egui::Context, jobs: &mut Jobs) {
        self.render.ensure_size(gpu, pixels);
        let was = std::mem::replace(&mut self.render.level.film, true);
        for l in layers {
            let scene = project.scene_by_id(l.scene).unwrap_or(project.scene());
            self.draw(gpu, lib, project, scene, &l.show, ctx, jobs);
        }
        self.render.level.film = was;
    }

    /// A film frame as RGBA rows from the top.
    pub fn film_picture(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, layers: &[Layer], p: Picture) -> anyhow::Result<Vec<u8>> {
        let was = self.set.scene;
        let shows: Vec<(&Scene, &Show)> = layers.iter().map(|l| (project.scene_by_id(l.scene).unwrap_or(project.scene()), &l.show)).collect();
        let film = std::mem::replace(&mut self.render.level.film, true);
        let out = self.picture_of(gpu, lib, project, &shows, p);
        self.render.level.film = film;
        if was != 0 {
            self.bring(gpu, was);
        }
        out
    }

    /// The first picture of a shot by itself, as RGBA rows. The film's winds are left alone.
    pub fn film_still(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, shot: &Shot, p: Picture) -> anyhow::Result<Vec<u8>> {
        let film = Film { shots: vec![Shot { join: Default::default(), ..shot.clone() }], ..Film::default() };
        let was = self.set.scene;
        let shots = std::mem::take(&mut self.film_winds);
        let kept: Vec<_> = shots.keys().filter_map(|k| Some((*k, self.winds.remove(k)?))).collect();
        let layers = self.film_at(gpu, lib, project, &film, 0.0, 0.0, None);
        let metered = std::mem::replace(&mut self.render.level.meter_captures, true);
        let out = self.film_picture(gpu, lib, project, &layers, p);
        self.render.level.meter_captures = metered;
        self.film_rewind();
        self.film_winds = shots;
        self.winds.extend(kept);
        if was != 0 {
            self.bring(gpu, was);
        }
        out
    }

    /// Whether a scene can be drawn as it is: it has no level, or its level stands already.
    pub fn has_level(&self, scene: &Scene) -> bool {
        scene.level.is_none() || self.set.scene == scene.id && self.set.is_ready() || self.parked.iter().any(|(s, _)| s.scene == scene.id && s.is_ready())
    }

    /// Gets the scenes the film shows at `t` ready. False while a level still loads; a level that
    /// cannot load is left out, as it is on screen. `project` learns where levels start.
    pub fn film_ready(&mut self, gpu: &RenderState, lib: &mut Library, project: &mut Project, film: &Film, t: f32, ctx: &egui::Context, jobs: &mut Jobs) -> bool {
        let Some(m) = film.at(t) else { return true };
        let shots = [Some(m.main), m.over.map(|o| o.0)];
        shots.into_iter().flatten().all(|s| self.scene_ready(gpu, lib, project, film.shots[s.shot].scene, ctx, jobs))
    }

    /// Puts a scene on the stage and gets its level ready. False while that still loads.
    pub fn scene_ready(&mut self, gpu: &RenderState, lib: &mut Library, project: &mut Project, id: u64, ctx: &egui::Context, jobs: &mut Jobs) -> bool {
        let Some(scene) = project.scene_by_id(id) else { return true };
        if scene.level.is_none() {
            return true;
        }
        self.bring(gpu, id);
        self.follow_level(gpu, lib, scene, ctx, jobs);
        if self.set.failed().is_some() {
            return true;
        }
        if !self.set.is_ready() {
            return false;
        }
        if self.set.needs_composing() {
            // A small picture puts the pieces in place, so the ground is there to walk on.
            let show = self.portrait_show(OrbitCamera::default(), scene.style, scene.kids.len());
            let _ = self.picture_of(gpu, lib, project, &[(scene, &show)], Picture { oversample: 1, ..Picture::new(64, 36) });
        }
        self.settle_level(project);
        true
    }

    /// The scene of a shot to come whose level is not there yet, while nothing else loads.
    pub fn film_next(&self, project: &Project, t: f32) -> Option<u64> {
        let (here, film) = (self.set.scene, &project.film);
        if here == 0 || self.set.loading().is_some() {
            return None;
        }
        let first = film.at(t)?.main.shot;
        let mut scenes: Vec<u64> = Vec::new();
        for s in film.shots[first..].iter().chain(&film.shots[..first]) {
            if s.scene != here && !scenes.contains(&s.scene) && project.scene_by_id(s.scene).is_some_and(|s| s.level.is_some()) {
                scenes.push(s.scene);
            }
        }
        // No more than the stage keeps, or they would push each other out.
        scenes.truncate(super::PARKED);
        let waits = |id: &u64| !self.parked.iter().any(|(s, _)| s.scene == *id && (s.is_ready() || s.failed().is_some()));
        scenes.into_iter().find(waits)
    }

    /// Goes on loading the level of a scene that is not on the stage, so a cut to it does not
    /// wait. `project` learns where it starts.
    pub fn film_ahead(&mut self, gpu: &RenderState, lib: &mut Library, project: &mut Project, scene: u64, ctx: &egui::Context, jobs: &mut Jobs) {
        let here = self.set.scene;
        self.scene_ready(gpu, lib, project, scene, ctx, jobs);
        self.bring(gpu, here);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use film::{Act, ClipRef, Mark};

    fn role() -> Role {
        let act = |id, start, secs| Act { id, start, secs, label: String::new(), clips: vec![ClipRef { pack: "p".into(), name: "n".into() }], speed: 1.0, looping: true, trim: 0.0, effects: true };
        let mark = |t, z| Mark { t, pos: [0.0, 0.0, z], yaw_deg: None };
        // 12 units a second, then 50: a stroll, then a run.
        Role { acts: vec![act(5, 0.5, 1.0), act(6, 4.0, 1.0)], path: vec![mark(2.0, 0.0), mark(3.0, -12.0), mark(3.5, -37.0)], ..Role::new(1) }
    }

    #[test]
    fn a_kid_acts_walks_runs_and_stands() {
        let r = role();
        let at = |t| doing(Some(&r), t);
        assert_eq!(at(0.2), Doing::Own);
        assert_eq!(at(1.0), Doing::Act(5));
        assert_eq!(at(1.8), Doing::Own);
        assert_eq!(at(2.4), Doing::Going(Gait::Walk));
        assert_eq!(at(3.3), Doing::Going(Gait::Run));
        assert_eq!(at(4.5), Doing::Act(6));
        assert_eq!(doing(None, 1.0), Doing::Own);
    }

    #[test]
    fn a_kid_is_shown_in_the_gait_its_feet_keep_up_with() {
        // The clips cover ground at their own pace; played at much less than that the feet
        // would seem to wade through the film in slow motion.
        for (speed, gait) in [(4.0, Gait::Walk), (15.8, Gait::Walk), (20.0, Gait::Walk), (26.0, Gait::Jog), (28.0, Gait::Jog), (35.0, Gait::Jog), (40.0, Gait::Run), (60.0, Gait::Run)] {
            assert_eq!(Gait::for_speed(speed), gait, "{speed}");
            let rate = speed / gait.clip_speed();
            if speed >= 15.0 {
                assert!((0.6..=1.4).contains(&rate), "{speed} u/s in {gait:?} plays at {rate}");
            }
        }
        // What the Film section lays marks at, a walking pace and a running one, is shown right.
        for (pace, gait) in [(crate::sections::film::WALK_PACE, Gait::Walk), (crate::sections::film::RUN_PACE, Gait::Run)] {
            assert_eq!(Gait::for_speed(pace), gait);
        }
    }

    #[test]
    fn changes_fade_over_the_same_time_wherever_they_fall() {
        let r = role();
        let f = |t: f32| fading(doing(Some(&r), t), Some(&r), t);
        assert_eq!(f(0.4), None);
        let (was, left) = f(0.5 + FADE * 0.25).unwrap();
        assert_eq!(was, Doing::Own);
        assert!((left - 0.75).abs() < 0.02, "{left}");
        assert_eq!(f(1.5 + FADE * 0.5).unwrap().0, Doing::Act(5));
        assert_eq!(f(1.5 + FADE * 1.1), None);
    }

    /// A shot of one kid that walks 40 units towards -Z, then turns and walks 40 towards +X.
    fn walk_and_turn() -> (Shot, Scene) {
        let kid = Kid { id: 1, ..Kid::default() };
        let scene = Scene { id: 1, active: 1, kids: vec![kid], ..Scene::default() };
        let mark = |t, x, z| Mark { t, pos: [x, 0.0, z], yaw_deg: None };
        let role = Role { path: vec![mark(0.0, 0.0, 0.0), mark(2.0, 0.0, -40.0), mark(4.0, 40.0, -40.0)], ..Role::new(1) };
        let mut shot = Shot { id: 1, name: String::new(), scene: 1, secs: 6.0, join: Default::default(), camera: Default::default(), roles: vec![role], look: Default::default() };
        shot.camera = film::CameraTrack { follow: Some(1), ..film::CameraTrack::still(behind(&shot, &scene.kids[0], 35.0)) };
        (shot, scene)
    }

    #[test]
    fn a_following_camera_keeps_the_kid_where_it_was_framed() {
        let (mut shot, scene) = walk_and_turn();
        let kid = &scene.kids[0];
        let start = aim(&shot, &scene, 0.0);
        let role = shot.role(1).cloned();
        let gap = |p: &Pose, t: f32| Vec3::from(p.target) - Vec3::from(place_of(role.as_ref(), kid, t).offset);
        for t in [1.0, 3.0, 5.5] {
            let p = aim(&shot, &scene, t);
            assert!(gap(&p, t).distance(gap(&start, 0.0)) < 1e-3, "at {t}");
        }
        // Turning with the kid, it is behind it again once the turn is over: looking towards +X.
        shot.camera.turns_with = true;
        let p = aim(&shot, &scene, 5.5);
        let look = (Vec3::from(p.target) - Vec3::from(p.eye)).normalize();
        assert!(look.x > 0.9, "{look}");
        // Without, it keeps looking the way it did, towards -Z.
        shot.camera.turns_with = false;
        let p = aim(&shot, &scene, 5.5);
        assert!((Vec3::from(p.target) - Vec3::from(p.eye)).normalize().z < -0.9);
        // With lag it trails behind while the kid walks and settles once it stands.
        shot.camera.lag = 0.5;
        let moving = aim(&shot, &scene, 1.0);
        let behind_by = (gap(&moving, 1.0) - gap(&start, 0.0)).z;
        assert!(behind_by > 5.0 && behind_by < 25.0, "{behind_by}");
        assert!(gap(&aim(&shot, &scene, 6.0), 6.0).distance(gap(&start, 0.0)) < 0.5);
        // A key made from where the camera is lands it there again.
        let c = carry(&shot, &scene, 3.0).unwrap();
        let p = Pose { eye: [5.0, 9.0, 1.0], target: [2.0, 3.0, -7.0], ..Pose::default() };
        let back = c.apply(c.undo(p));
        assert!(Vec3::from(back.eye).distance(Vec3::from(p.eye)) < 1e-3 && Vec3::from(back.target).distance(Vec3::from(p.target)) < 1e-3);
    }

    #[test]
    fn cameras_come_back_as_they_were() {
        let c = OrbitCamera { yaw: 0.7, pitch: 0.2, distance: 22.0, target: Vec3::new(3.0, 8.0, -4.0), ..OrbitCamera::default() };
        let b = camera_at(&pose_of(&c));
        assert!(b.eye().distance(c.eye()) < 1e-2 && (b.fov_deg - c.fov_deg).abs() < 1e-2);
    }
}

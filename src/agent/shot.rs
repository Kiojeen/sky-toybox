//! Shots: where the camera is, how it moves, and what the kids do before it.

use super::cast::{Wind, named};
use super::find::at;
use super::rpc::Reply;
use super::{Director, Ref};
use crate::core::Project;
use crate::core::project::Kid;
use crate::stage::film::{aim, place_of};
use anyhow::{Context as _, Result, ensure};
use data::level_look::{LevelLight, LevelLook};
use data::look::{LightingPreset, RenderStyle};
use film::camera::{CameraKey, Ease, Move, Pose, Shake};
use film::{Act, CameraTrack, Join, Mark, Role, Shot, ShotLook};
use glam::Vec3;
use render::camera::focal_mm_to_fov;
use serde::Deserialize;
use std::fmt::Write;

/// Where a standing kid's eyes are, and the top of its hair, in units over its feet.
const EYES: f32 = 13.2;
const TOP: f32 = 15.0;
/// A framed camera is kept this far over the ground.
const CLEAR: f32 = 1.5;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    /// An area's light by name, `areas` for the game's own mix of them, or `base`.
    pub area: Option<String>,
    pub sun_height: Option<f32>,
    pub sun_direction: Option<f32>,
    pub brightness: Option<f32>,
    pub haze: Option<f32>,
    pub fog: Option<bool>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    kids: Vec<Ref>,
    size: Option<String>,
    /// Degrees round the kid: 0 sees its face, 90 its left side, 180 its back.
    #[serde(default)]
    angle: f32,
    /// Units the camera stands above (or below) what it looks at.
    #[serde(default)]
    height: f32,
    /// Units the point it looks at is raised, for a kid that flies on its belly or lies.
    #[serde(default)]
    lift: f32,
    /// Where the kids are across the picture, -1 left to 1 right.
    #[serde(default)]
    side: f32,
    /// Moment of the shot the kids are framed at.
    t: Option<f32>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PoseArg {
    /// Only for `keys`.
    t: Option<f32>,
    eye: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    frame: Option<Frame>,
    lens: Option<f32>,
    roll: Option<f32>,
    f_stop: Option<f32>,
    focus: Option<f32>,
    ease: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Camera {
    from: Option<PoseArg>,
    to: Option<PoseArg>,
    keys: Vec<PoseArg>,
    #[serde(rename = "move")]
    moves: Option<String>,
    follow: Option<Ref>,
    turns_with: Option<bool>,
    lag: Option<f32>,
    look_at: Option<Ref>,
    shake: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinArg {
    kind: String,
    secs: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkArg {
    t: f32,
    at: Vec<f32>,
    facing: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActArg {
    emote: String,
    /// The emote's level, 1 to 4.
    level: Option<u8>,
    #[serde(default)]
    start: f32,
    secs: Option<f32>,
    speed: Option<f32>,
    #[serde(rename = "loop")]
    looping: Option<bool>,
    trim: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    kid: Ref,
    #[serde(default)]
    hidden: bool,
    at: Option<Vec<f32>>,
    facing: Option<f32>,
    #[serde(default)]
    path: Vec<MarkArg>,
    walk: Option<bool>,
    #[serde(default)]
    acts: Vec<ActArg>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    style: Option<String>,
    lighting: Option<String>,
    light: Option<Light>,
    wind: Option<Wind>,
    exposure: Option<f32>,
    contrast: Option<f32>,
    saturation: Option<f32>,
    warmth: Option<f32>,
    vignette: Option<f32>,
    grain: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetShot {
    shot: Option<Ref>,
    name: Option<String>,
    scene: Option<Ref>,
    /// Place in the film, from 1.
    position: Option<usize>,
    secs: Option<f32>,
    join: Option<JoinArg>,
    camera: Option<Camera>,
    #[serde(default)]
    kids: Vec<Part>,
    look: Option<Look>,
}

/// How much taller a kid is than one of height 0.
fn grown(k: &Kid) -> f32 {
    crate::stage::size_of(k.height, k.chibi).uniform_scale()
}

/// The direction a kid with this heading faces.
fn faces(yaw_deg: f32) -> Vec3 {
    let a = yaw_deg.to_radians();
    Vec3::new(-a.sin(), 0.0, -a.cos())
}

/// Where a point is in the picture: -1 to 1 across and up, and how far away. `None` behind it.
fn seen_at(p: &Pose, aspect: f32, point: Vec3) -> Option<(f32, f32, f32)> {
    let eye = Vec3::from(p.eye);
    let f = (Vec3::from(p.target) - eye).normalize_or(Vec3::Z);
    let r = f.cross(Vec3::Y).normalize_or(Vec3::X);
    let d = point - eye;
    let z = d.dot(f);
    let k = (focal_mm_to_fov(p.focal_mm).to_radians() * 0.5).tan();
    (z > 0.1).then(|| (d.dot(r) / (z * k * aspect), d.dot(r.cross(f)) / (z * k), z))
}

impl Director {
    pub fn shot_index(&self, r: &Ref) -> Result<usize> {
        // Shots go by their place in the film, as it is counted everywhere else.
        let n = r.pick("shot", self.project.film.shots.iter().enumerate().map(|(i, s)| (i as u64 + 1, s.name.as_str())))?;
        Ok(n as usize - 1)
    }

    /// `look` with what is asked for changed. The level has to be on the stage.
    pub fn light(&self, l: Light, look: &LevelLook) -> Result<LevelLook> {
        let mut out = look.clone();
        if let Some(a) = l.area {
            out.light = match a.as_str() {
                "areas" => LevelLight::Areas,
                "base" => LevelLight::Base,
                _ => {
                    let c = self.stage.render.level.choices().context("the scene has no level, so no lights of one")?;
                    let found = c.presets.iter().find(|(n, _)| n.eq_ignore_ascii_case(&a));
                    LevelLight::Area(found.with_context(|| format!("the level has no light called {a}; find lists its lights"))?.0.clone())
                }
            };
        }
        out.sun_height = l.sun_height.or(out.sun_height);
        out.sun_direction = l.sun_direction.or(out.sun_direction);
        out.brightness = l.brightness.unwrap_or(out.brightness).clamp(-6.0, 6.0);
        out.haze = l.haze.unwrap_or(out.haze).clamp(0.0, 10.0);
        out.fog = l.fog.unwrap_or(out.fog);
        Ok(out)
    }

    fn pose(&self, shot: &Shot, arg: &PoseArg, was: Option<Pose>, t: f32) -> Result<Pose> {
        let mut p = was.unwrap_or_default();
        p.focal_mm = arg.lens.unwrap_or(p.focal_mm).clamp(8.0, 400.0);
        p.roll_deg = arg.roll.unwrap_or(p.roll_deg);
        p.f_stop = arg.f_stop.unwrap_or(p.f_stop).max(0.0);
        p.focus = arg.focus.unwrap_or(p.focus).max(0.0);
        if let Some(f) = &arg.frame {
            ensure!(arg.eye.is_none() && arg.target.is_none(), "give either `frame`, or `eye` and `target`");
            self.framed(shot, f, &mut p, f.t.unwrap_or(t))?;
        } else {
            ensure!(was.is_some() || (arg.eye.is_some() && arg.target.is_some()), "a camera needs `eye` and `target`, or `frame`");
            p.eye = arg.eye.unwrap_or(p.eye);
            p.target = arg.target.unwrap_or(p.target);
        }
        ensure!(p.eye.iter().chain(&p.target).all(|v| v.is_finite() && v.abs() < 1e5), "places have to be ordinary numbers");
        ensure!(Vec3::from(p.eye).distance(p.target.into()) > 0.01, "the camera looks at the place it stands on");
        Ok(p)
    }

    /// Puts the camera where it sees some kids at a size filmmakers have a word for.
    fn framed(&self, shot: &Shot, f: &Frame, p: &mut Pose, t: f32) -> Result<()> {
        let scene = self.scene(shot.scene)?;
        ensure!(!f.kids.is_empty(), "`frame` needs at least one kid");
        let mut at = Vec::new();
        for r in &f.kids {
            let k = scene.kid(self.kid_id(scene.id, r)?).context("the kid is gone")?;
            let mut place = place_of(shot.role(k.id), k, t);
            place.scale *= grown(k);
            at.push(place);
        }
        // How much of the picture's height shows, in units, and where its middle is over the feet.
        let sizes = [("close", 7.5f32, EYES - 0.8), ("medium", 13.0, 11.0), ("full", 21.0, 7.8), ("wide", 48.0, 11.0), ("far", 130.0, 16.0)];
        let size = f.size.as_deref().unwrap_or("medium");
        let (_, mut tall, up) = *sizes.iter().find(|s| s.0 == size).with_context(|| format!("there is no size {size}; there are close, medium, full, wide and far"))?;
        let n = at.len() as f32;
        let middle = at.iter().map(|a| Vec3::from(a.offset)).sum::<Vec3>() / n;
        // The tallest sets the size, and heads of different heights all have to fit.
        let heads = at.iter().map(|a| a.offset[1] + up * a.scale);
        let (low, high) = heads.fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
        tall = tall * at.iter().map(|a| a.scale).fold(0.0, f32::max) + (high - low);
        let toward = faces(at[0].yaw_deg + f.angle);
        let side = Vec3::new(toward.z, 0.0, -toward.x);
        // Several kids have to fit across, with air beside them.
        let spread = at.iter().map(|a| (Vec3::from(a.offset) - middle).dot(side).abs()).fold(0.0f32, f32::max);
        let aspect = self.project.film.aspect.ratio();
        if at.len() > 1 {
            tall = tall.max((spread * 2.0 + 9.0) / (aspect * 0.8));
        }
        let k = (focal_mm_to_fov(p.focal_mm).to_radians() * 0.5).tan();
        let far = tall * 0.5 / k;
        let look = Vec3::new(middle.x, (low + high) * 0.5 + f.lift, middle.z);
        let mut eye = look + toward * far + Vec3::Y * f.height;
        if let Some(y) = self.ground(eye.x, eye.z, eye.y) {
            eye.y = eye.y.max(y + CLEAR);
        }
        // The kids move across when the camera turns the other way.
        let right = (look - eye).cross(Vec3::Y).normalize_or(Vec3::X);
        let shift = right * -f.side.clamp(-1.0, 1.0) * far * k * aspect;
        p.eye = eye.to_array();
        p.target = (look + shift).to_array();
        Ok(())
    }

    /// The camera of `shot`, whose kids already have their parts.
    pub fn camera(&self, shot: &Shot, c: &Camera) -> Result<CameraTrack> {
        let ease = |a: &PoseArg| a.ease.as_deref().map_or(Ok(Ease::Smooth), |e| named("ease", e, &Ease::ALL, Ease::label));
        let mut keys = Vec::new();
        if c.keys.is_empty() {
            let from = c.from.as_ref().context("a camera needs `from`, or `keys`")?;
            let start = self.pose(shot, from, None, 0.0)?;
            keys.push(CameraKey { t: 0.0, pose: start, ease: ease(from)? });
            if let Some(m) = &c.moves {
                ensure!(c.to.is_none(), "give either `move` or `to`");
                let m = named("move", m, &Move::ALL, Move::label)?;
                keys = m.keys(start, shot.secs);
            } else if let Some(to) = &c.to {
                keys.push(CameraKey { t: shot.secs, pose: self.pose(shot, to, Some(start), shot.secs)?, ease: Ease::Smooth });
            }
        } else {
            ensure!(c.from.is_none() && c.to.is_none() && c.moves.is_none(), "`keys` goes without `from`, `to` and `move`");
            let mut was = None;
            for k in &c.keys {
                let t = k.t.context("each of `keys` needs its time `t`")?;
                ensure!(keys.last().is_none_or(|l: &CameraKey| l.t < t), "`keys` have to be in order of time");
                let pose = self.pose(shot, k, was, t)?;
                keys.push(CameraKey { t, pose, ease: ease(k)? });
                was = Some(pose);
            }
        }
        let kid = |r: &Option<Ref>| r.as_ref().map(|r| self.kid_id(shot.scene, r)).transpose();
        let follow = kid(&c.follow)?;
        Ok(CameraTrack {
            keys,
            shake: Shake { amount: c.shake.unwrap_or(0.0).clamp(0.0, 3.0), seed: shot.id as u32, ..Shake::default() },
            follow,
            turns_with: follow.is_some() && c.turns_with.unwrap_or(false),
            lag: if follow.is_some() { c.lag.unwrap_or(film::camera::FOLLOW_LAG).clamp(0.0, film::camera::MOST_LAG) } else { 0.0 },
            look_at: kid(&c.look_at)?,
            focus_on: Default::default(),
        })
    }

    fn part(&mut self, shot: &Shot, p: Part) -> Result<Role> {
        let id = self.kid_id(shot.scene, &p.kid)?;
        let mut role = Role::new(id);
        role.hidden = p.hidden;
        role.walk = p.walk.unwrap_or(true);
        let own = self.scene(shot.scene)?.kid(id).context("the kid is gone")?.at;
        ensure!(p.path.is_empty() || p.at.is_none(), "give either `at` or `path`");
        if p.at.is_some() || (p.facing.is_some() && p.path.is_empty()) {
            let pos = p.at.as_ref().map_or(Ok(own.offset), |a| self.place(shot.scene, a, own.offset[1]))?;
            role.path.push(Mark { t: 0.0, pos, yaw_deg: Some(p.facing.unwrap_or(own.yaw_deg)) });
        }
        let mut near = own.offset[1];
        for m in &p.path {
            ensure!(role.path.last().is_none_or(|l| l.t < m.t), "a path's marks have to be in order of time");
            let pos = self.place(shot.scene, &m.at, near)?;
            near = pos[1];
            role.path.push(Mark { t: m.t, pos, yaw_deg: m.facing });
        }
        for a in p.acts {
            let pick = self.emote_at(&a.emote, a.level)?;
            let (label, clips, effects) = (pick.label, pick.clips, pick.effects);
            let secs = a.secs.unwrap_or(shot.secs - a.start).max(0.05);
            ensure!(a.start.is_finite() && secs.is_finite() && a.start >= 0.0, "an act's start counts from the shot's, from 0");
            let id = self.project.film.new_id();
            role.acts.push(Act { id, start: a.start, secs, label, clips, speed: a.speed.unwrap_or(1.0).clamp(0.05, 8.0), looping: a.looping.unwrap_or(true), trim: a.trim.unwrap_or(0.0).max(0.0), effects });
        }
        role.acts.sort_by(|a, b| a.start.total_cmp(&b.start));
        Ok(role)
    }

    pub fn set_shot(&mut self, s: SetShot) -> Result<Reply> {
        let old = s.shot.as_ref().map(|r| self.shot_index(r)).transpose()?;
        let mut shot = match old {
            Some(i) => self.project.film.shots[i].clone(),
            None => {
                let scene = self.scene_id(s.scene.as_ref().context("a new shot needs a scene")?)?;
                ensure!(s.camera.is_some() && s.secs.is_some(), "a new shot needs `secs` and a `camera`");
                let name = s.name.clone().unwrap_or_else(|| self.project.film.free_name());
                Shot { id: self.project.film.new_id(), name, scene, secs: 5.0, join: Join::Cut, camera: CameraTrack::default(), roles: Vec::new(), look: ShotLook::default() }
            }
        };
        if let (Some(_), Some(r)) = (old, &s.scene) {
            let to = self.scene_id(r)?;
            ensure!(to == shot.scene || s.camera.is_some(), "places differ from scene to scene: give a camera with the new one");
            if to != shot.scene {
                (shot.scene, shot.roles) = (to, Vec::new());
            }
        }
        shot.name = s.name.unwrap_or(shot.name);
        if let Some(t) = s.secs {
            ensure!((film::MIN_SHOT..=600.0).contains(&t), "a shot lasts from {} to 600 seconds", film::MIN_SHOT);
            shot.secs = t;
        }
        if let Some(j) = s.join {
            let d = j.secs.unwrap_or(1.0).clamp(0.0, 20.0);
            shot.join = match j.kind.as_str() {
                "cut" => Join::Cut,
                "crossfade" => Join::Crossfade(d),
                "black" => Join::FadeBlack(d),
                "white" => Join::FadeWhite(d),
                k => anyhow::bail!("there is no join {k}; there are cut, crossfade, black and white"),
            };
        }
        self.ready(shot.scene)?;
        for p in s.kids {
            let role = self.part(&shot, p)?;
            let kid = role.kid;
            *shot.role_mut(kid) = role;
        }
        if let Some(c) = &s.camera {
            shot.camera = self.camera(&shot, c)?;
        }
        if let Some(l) = s.look {
            self.shot_look(&mut shot, l)?;
        }
        let at = s.position.map(|p| p.max(1) - 1);
        let film = &mut self.project.film;
        let i = match old {
            Some(i) => {
                film.shots[i] = shot;
                let to = at.unwrap_or(i).min(film.shots.len() - 1);
                let s = film.shots.remove(i);
                film.shots.insert(to, s);
                to
            }
            None => {
                let to = at.unwrap_or(film.shots.len()).min(film.shots.len());
                film.shots.insert(to, shot);
                to
            }
        };
        Ok(self.report(i)?.into())
    }

    fn shot_look(&self, shot: &mut Shot, l: Look) -> Result<()> {
        let scene = self.scene(shot.scene)?;
        if let Some(t) = l.style {
            shot.look.style = Some(named("style", &t, &RenderStyle::ALL, RenderStyle::label)?);
        }
        if let Some(t) = l.lighting {
            shot.look.lighting = Some(named("lighting", &t, &LightingPreset::ALL, LightingPreset::label)?);
        }
        if let Some(light) = l.light {
            shot.look.level = Some(self.light(light, shot.look.level.as_ref().unwrap_or(&scene.level_look))?);
        }
        if let Some(w) = l.wind {
            shot.look.wind = Some(w.onto(shot.look.wind.unwrap_or(scene.wind))?);
        }
        let g = &mut shot.look.grade;
        g.exposure = l.exposure.unwrap_or(g.exposure).clamp(-2.0, 2.0);
        g.contrast = l.contrast.unwrap_or(g.contrast).clamp(-1.0, 1.0);
        g.saturation = l.saturation.unwrap_or(g.saturation).clamp(-1.0, 1.0);
        g.warmth = l.warmth.unwrap_or(g.warmth).clamp(-1.0, 1.0);
        g.vignette = l.vignette.unwrap_or(g.vignette).clamp(0.0, 1.0);
        g.grain = l.grain.unwrap_or(g.grain).clamp(0.0, 1.0);
        Ok(())
    }

    /// What a shot came out as, in words: an agent can check the sums before it looks at pictures.
    fn report(&mut self, i: usize) -> Result<String> {
        let starts = self.project.film.starts();
        let shot = self.project.film.shots[i].clone();
        let scene = self.scene(shot.scene)?.clone();
        let mut out = format!("Shot {} of {}: {}, {:.1} s, in the film from {:.1} to {:.1} s.", i + 1, starts.len(), shot.name, shot.secs, starts[i], starts[i] + shot.secs);
        let aspect = self.project.film.aspect.ratio();
        let times = [("start", 0.0), ("middle", shot.secs * 0.5), ("end", shot.secs)];
        for k in &scene.kids {
            if shot.hides(k.id) {
                continue;
            }
            let role = shot.role(k.id);
            let mut told = Vec::new();
            for (when, t) in times {
                let pose = aim(&shot, &scene, t);
                let mut place = place_of(role, k, t);
                place.scale *= grown(k);
                let feet = Vec3::from(place.offset);
                let place = match (seen_at(&pose, aspect, feet), seen_at(&pose, aspect, feet + Vec3::Y * EYES * place.scale), seen_at(&pose, aspect, feet + Vec3::Y * TOP * place.scale)) {
                    (Some(a), Some(eyes), Some(b)) if eyes.0.abs() < 1.1 && a.1 < 1.0 && b.1 > -1.0 => {
                        format!("{}, {:.0}% tall", ["left", "centre", "right"][((eyes.0 + 1.0) * 1.5).clamp(0.0, 2.0) as usize], (b.1 - a.1) * 50.0)
                    }
                    _ => "out of frame".into(),
                };
                told.push(format!("{when} {place}"));
            }
            let _ = write!(out, "\n  {}: {}.", k.name, told.join("; "));
            if let Some(r) = role {
                let top = (0..40).filter_map(|n| r.place(shot.secs * n as f32 / 40.0)).map(|p| p.speed).fold(0.0f32, f32::max);
                if top > 0.3 {
                    let _ = write!(out, " Moves at up to {top:.0} units a second.");
                }
                for a in &r.acts {
                    let one = self.emote_length(&a.clips) / a.speed;
                    let once = if one > 0.15 { format!("once takes {one:.1} s") } else { "a pose".into() };
                    let _ = write!(out, " {} from {:.1} for {:.1} s ({once}).", a.label, a.start, a.secs);
                }
            }
        }
        for (when, t) in times {
            let eye = Vec3::from(aim(&shot, &scene, t).eye);
            // Ground right above the camera means it is inside a hill, or indoors.
            if let Some(y) = self.ground(eye.x, eye.z, eye.y).filter(|y| (*y - eye.y).abs() < 12.0 && *y > eye.y - 0.3) {
                let _ = write!(out, "\n  The camera is under the ground at the {when}: it is at {}, the ground at {y:.1}.", at(eye));
            }
        }
        out.push_str("\nCheck it with `preview`.");
        Ok(out)
    }

    /// The whole film in words.
    pub fn outline(&mut self) -> Result<Reply> {
        let p: &Project = &self.project;
        let f = &p.film;
        let [w, h] = f.aspect.pixels(1080);
        let mut out = format!("{}: {:.1} s, {} shots, {w}x{h} at {} frames a second. Fades in over {:.1} s and out over {:.1} s.", p.name, f.secs(), f.shots.len(), f.fps, f.open, f.close);
        out.push_str("\n\nScenes");
        for s in &p.scenes {
            let place = s.level.as_ref().map_or_else(|| format!("{} backdrop", s.stage), |l| l.id.clone());
            let _ = write!(out, "\n  {} ({}): {place}, {}", s.name, s.id, s.style.label());
            for k in &s.kids {
                let _ = write!(out, "\n    kid {} ({}) at {} facing {:.0}\u{b0}", k.name, k.id, at(k.at.offset.into()), k.at.yaw_deg);
            }
            for (i, x) in s.props.iter().enumerate() {
                let _ = write!(out, "\n    prop {} ({}) at {}", crate::stage::place::prop_name(x), i + 1, at(x.offset.into()));
            }
        }
        out.push_str("\n\nShots");
        for (i, (s, start)) in f.shots.iter().zip(f.starts()).enumerate() {
            let scene = p.scene_by_id(s.scene);
            let join = if i == 0 { String::new() } else { format!(", {} {:.1} s", s.join.label().to_lowercase(), s.join.secs()) };
            let _ = write!(out, "\n  {}. {}: {start:.1} to {:.1} s in {}{join}", i + 1, s.name, start + s.secs, scene.map_or("a missing scene", |x| x.name.as_str()));
            for r in &s.roles {
                let Some(k) = scene.and_then(|x| x.kid(r.kid)) else { continue };
                let does: Vec<String> = r.acts.iter().map(|a| format!("{} at {:.1}", a.label, a.start)).collect();
                let moves = if r.path.len() > 1 { ", moves" } else { "" };
                let _ = write!(out, "\n     {}{}{moves}{}", k.name, if r.hidden { " is not there" } else { "" }, if does.is_empty() { String::new() } else { format!(": {}", does.join(", ")) });
            }
        }
        out.push_str("\n\nTitles");
        for t in &f.titles {
            let _ = write!(out, "\n  {}: {:.1} to {:.1} s, {}, \u{201c}{}\u{201d} {}", t.id, t.start, t.start + t.secs, t.place.label(), t.text, t.under);
        }
        out.push_str("\n\nSounds");
        for c in f.sounds.iter().flat_map(|t| &t.clips) {
            let _ = write!(out, "\n  {}: {:.1} to {:.1} s, {}, volume {:.2}", c.id, c.start, c.start + c.secs, c.label, c.volume);
        }
        if f.titles.iter().any(|t| t.start + t.secs > f.secs() + 0.05) || f.sounds.iter().flat_map(|t| &t.clips).any(|c| c.start > f.secs()) {
            out.push_str("\n\nSomething is placed after the film's end.");
        }
        Ok(out.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_is_seen_from_in_front() {
        // A kid at yaw 0 looks along -Z, so its face is seen from there, and +X is on its right.
        assert!(faces(0.0).distance(Vec3::NEG_Z) < 1e-6);
        assert!(faces(90.0).distance(Vec3::NEG_X) < 1e-6);
        let p = Pose { eye: [0.0, 5.0, -20.0], target: [0.0, 5.0, 0.0], ..Pose::default() };
        let (x, y, z) = seen_at(&p, 16.0 / 9.0, Vec3::new(-3.0, 6.0, 0.0)).unwrap();
        assert!(x > 0.0 && y > 0.0 && (z - 20.0).abs() < 1e-3, "{x} {y} {z}");
        assert_eq!(seen_at(&p, 1.0, Vec3::new(0.0, 5.0, -30.0)), None);
    }
}

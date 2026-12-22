//! A timeline turned into shots of the project's film, to edit like any other.
//!
//! The picture is cut where the camera on top changes: each of the game's cameras becomes a shot
//! with keys along its way, and time with no camera of the game's is a still shot from the view the
//! user had. The player's emotes become acts of the scene's active kid, and its places marks of a
//! path. Sounds and music go on a sound track of their own. Characters, what the level shows and
//! the fades stay behind: the film has no place for them.

use super::plan::Plan;
use crate::stage::film::pose_of;
use data::game::timeline::CameraAt;
use data::scene::{AvatarSceneTransform, LEVEL_SCALE};
use film::camera::{CameraKey, CameraTrack, Ease, Pose};
use film::model::{Act, Join, Mark, Role, Shot, ShotLook, SoundTrack};
use film::Film;
use glam::Vec3;
use render::camera::OrbitCamera;

/// Shorter pieces than this go with the shot before.
const SLIVER: f32 = 0.1;
/// Keys a moving shot gets at most.
const MOST_KEYS: usize = 8;

/// Who and where the timeline is filmed.
pub struct Set {
    pub scene: u64,
    pub kid: Option<(u64, AvatarSceneTransform)>,
    /// The user's view, for time the game has no camera of its own.
    pub view: OrbitCamera,
}

/// Adds the timeline at the end of `film`. Returns the index of its first shot, or `None` when it
/// has nothing to film.
pub fn append(plan: &Plan, set: &Set, film: &mut Film) -> Option<usize> {
    let secs = if plan.timeline.secs > SLIVER { plan.timeline.secs } else { plan.shots.iter().map(|s| s.end).fold(0.0, f32::max) };
    if secs < SLIVER {
        return None;
    }
    let start = set.kid.map_or_else(AvatarSceneTransform::default, |(_, at)| at);
    let pieces = pieces(plan, secs);
    let first = film.shots.len();
    let at = film.secs();
    for (n, (a, b, top)) in pieces.iter().enumerate() {
        let (a, b) = (*a, *b);
        let camera = match top {
            Some(i) => track(plan, *i, a, b, start),
            None => CameraTrack::still(pose_of(&set.view)),
        };
        let mut shot = Shot {
            id: film.new_id(),
            name: format!("{} {}", plan.timeline.name.trim(), n + 1).trim().to_owned(),
            scene: set.scene,
            secs: b - a,
            join: Join::Cut,
            camera,
            roles: Vec::new(),
            look: ShotLook::default(),
        };
        if n == 0
            && let Some(f) = plan.timeline.fade_in
        {
            let s = (f.up * 2.0).clamp(0.2, 2.0);
            shot.join = if f.white { Join::FadeWhite(s) } else { Join::FadeBlack(s) };
        }
        if let Some((kid, _)) = set.kid {
            let role = role(plan, kid, a, b, start, film);
            if !role.acts.is_empty() || !role.path.is_empty() {
                shot.roles.push(role);
            }
        }
        film.insert_shot(None, shot);
    }
    let tracks: Vec<SoundTrack> = plan
        .sounds
        .iter()
        .map(|t| {
            let mut t = t.clone();
            for c in &mut t.clips {
                c.id = film.new_id();
                c.start += at;
            }
            t
        })
        .collect();
    film.sounds.extend(tracks);
    Some(first)
}

/// Spans of time with the camera on top in each: an index into the plan's shots, or `None`.
fn pieces(plan: &Plan, secs: f32) -> Vec<(f32, f32, Option<usize>)> {
    let mut cuts: Vec<f32> = vec![0.0, secs];
    for s in &plan.shots {
        cuts.extend([s.start, s.end].into_iter().filter(|t| *t > 0.0 && *t < secs));
    }
    cuts.sort_by(f32::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let mut out: Vec<(f32, f32, Option<usize>)> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mid = (a + b) * 0.5;
        let top = plan.shots.iter().rposition(|s| s.start <= mid && mid < s.end);
        match out.last_mut() {
            Some(last) if last.2 == top || b - a < SLIVER => last.1 = b,
            _ => out.push((a, b, top)),
        }
    }
    out
}

/// The keys of one of the game's cameras from `a` to `b`, seconds of the timeline.
fn track(plan: &Plan, i: usize, a: f32, b: f32, start: AvatarSceneTransform) -> CameraTrack {
    let shot = &plan.shots[i];
    let c = &shot.camera;
    let moves = c.keys.len() > 1 || !c.rail.is_empty() || c.look_at_player || c.keys.first().is_some_and(|k| k.drift.length() > 1e-4);
    let n = if moves { (c.keys.len() + 1).clamp(2, MOST_KEYS) } else { 1 };
    let mut keys = Vec::with_capacity(n);
    for k in 0..n {
        let u = if n == 1 { 0.0 } else { k as f32 / (n - 1) as f32 };
        let t = a + (b - a) * u;
        let player = plan.player_in_level(start, t);
        let Some(at) = shot.at(t, player) else { continue };
        keys.push(CameraKey { t: t - a, pose: pose(plan, &at), ease: Ease::Linear });
    }
    if keys.is_empty() {
        return CameraTrack::default();
    }
    CameraTrack { keys, ..CameraTrack::default() }
}

fn pose(plan: &Plan, c: &CameraAt) -> Pose {
    let eye = plan.to_studio.transform_point3(c.pos);
    let mut cam = OrbitCamera::default();
    cam.look(eye, eye + c.look.normalize_or(Vec3::NEG_Z) * 3.0 * LEVEL_SCALE);
    cam.fov_deg = c.fov.clamp(8.0, 100.0);
    let (right, up, _) = cam.basis();
    cam.roll_deg = (-c.up.dot(right)).atan2(c.up.dot(up)).to_degrees();
    pose_of(&cam)
}

/// What the player's kid does from `a` to `b`: the emotes that run then, and where it is.
fn role(plan: &Plan, kid: u64, a: f32, b: f32, start: AvatarSceneTransform, film: &mut Film) -> Role {
    let mut role = Role::new(kid);
    for c in &plan.player.cues {
        let (from, to) = (c.at.max(a), c.until.min(b));
        if to - from < 0.05 {
            continue;
        }
        role.acts.push(Act {
            id: film.new_id(),
            start: from - a,
            secs: to - from,
            label: c.label.clone(),
            clips: c.clips.clone(),
            speed: c.speed,
            looping: c.looping,
            trim: from - c.at,
            effects: c.effects,
        });
    }
    if !plan.player.moves.is_empty() {
        // A mark at each end, and one where each move in between arrives.
        let mut times = vec![a];
        times.extend(plan.player.moves.iter().map(|g| g.at + g.secs).filter(|t| *t > a && *t < b));
        times.push(b);
        times.dedup_by(|x, y| (*x - *y).abs() < 0.05);
        let marks: Vec<Mark> = times
            .iter()
            .map(|&t| {
                let at = plan.player.place_at(t, start);
                Mark { t: t - a, pos: at.offset, yaw_deg: Some(at.yaw_deg) }
            })
            .collect();
        let still = marks.windows(2).all(|w| Vec3::from(w[0].pos).distance(Vec3::from(w[1].pos)) < 0.05);
        role.path = if still { marks.into_iter().take(1).collect() } else { marks };
        role.walk = false;
    }
    role
}

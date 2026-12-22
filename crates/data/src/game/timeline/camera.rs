//! Where a timeline's camera is at a moment.
//!
//! Each camera step starts a shot that lasts its own length, or until the next camera when it has
//! none. A shot started later goes over the ones before it while it lasts, so that a short close-up
//! inside a long view comes back to the view. A shot of several key frames travels through them at
//! an even pace; a shot of one stands there and drifts as the key frame says. Blending in mixes from
//! the camera before; blending out, at the end of the last shot, mixes back to the player's.

use super::{Camera, Timeline, What};
use crate::world::camera_spots::CameraSpot;
use glam::Vec3;

/// One camera step laid out in time.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub start: f32,
    pub end: f32,
    pub camera: Camera,
}

/// The camera at a moment, in the level's metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraAt {
    pub pos: Vec3,
    /// Unit vectors.
    pub look: Vec3,
    pub up: Vec3,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// How much of the picture is the timeline's camera: 1 all of it, 0 the player's camera.
    pub weight: f32,
}

impl CameraAt {
    fn mix(self, to: CameraAt, u: f32) -> CameraAt {
        let u = u.clamp(0.0, 1.0);
        CameraAt {
            pos: self.pos.lerp(to.pos, u),
            look: self.look.lerp(to.look, u).normalize_or(to.look),
            up: self.up.lerp(to.up, u).normalize_or(to.up),
            fov: self.fov + (to.fov - self.fov) * u,
            weight: self.weight + (to.weight - self.weight) * u,
        }
    }
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn of_spot(s: &CameraSpot, drifted: f32) -> CameraAt {
    let right = s.look.cross(s.up).normalize_or(Vec3::X);
    // The drift is in the camera's own axes: right, up and back.
    let by = right * s.drift.x + s.up * s.drift.y - s.look * s.drift.z;
    CameraAt { pos: s.pos + by * drifted, look: s.look, up: s.up, fov: s.fov, weight: 1.0 }
}

/// A point `u` (0 to 1) along a line of points, by length.
fn along(points: &[Vec3], u: f32) -> Option<Vec3> {
    let first = *points.first()?;
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    if total <= 1e-4 {
        return Some(first);
    }
    let mut left = u.clamp(0.0, 1.0) * total;
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if left <= d {
            return Some(w[0].lerp(w[1], left / d.max(1e-6)));
        }
        left -= d;
    }
    points.last().copied()
}

impl Shot {
    /// The shot's own camera `t` seconds into the timeline, `player` being where the player is.
    pub fn at(&self, t: f32, player: Vec3) -> Option<CameraAt> {
        let keys = &self.camera.keys;
        let first = keys.first()?;
        let since = (t - self.start).max(0.0);
        let u = since / (self.end - self.start).max(1e-3);
        let mut c = if !self.camera.rail.is_empty() {
            CameraAt { pos: along(&self.camera.rail, u)?, ..of_spot(first, 0.0) }
        } else if keys.len() == 1 {
            of_spot(first, since)
        } else {
            let span = u * (keys.len() - 1) as f32;
            let i = (span.floor() as usize).min(keys.len() - 2);
            of_spot(&keys[i], 0.0).mix(of_spot(&keys[i + 1], 0.0), span - i as f32)
        };
        let toward = if self.camera.look_at_player { Some(player) } else { self.camera.look_at };
        if let Some(look) = toward.and_then(|p| (p - c.pos).try_normalize()) {
            c.look = look;
            c.up = (Vec3::Y - look * Vec3::Y.dot(look)).normalize_or(Vec3::Z);
        }
        Some(c)
    }
}

impl Timeline {
    /// The camera steps as shots, in the order they start.
    pub fn shots(&self) -> Vec<Shot> {
        let cams: Vec<(f32, &Camera)> = self.steps.iter().filter_map(|s| if let What::Camera(c) = &s.what { Some((s.at, c)) } else { None }).collect();
        let end_of_all = self.secs.max(cams.last().map_or(0.0, |c| c.0));
        let mut shots: Vec<Shot> = cams
            .iter()
            .enumerate()
            .filter(|(_, (_, c))| !c.keys.is_empty())
            .map(|(i, (at, c))| {
                let next = cams.get(i + 1).map_or(end_of_all, |n| n.0);
                let end = if c.secs > 0.0 { at + c.secs } else { next.max(*at) };
                Shot { start: *at, end: end.min(end_of_all.max(*at)), camera: (*c).clone() }
            })
            .collect();
        // A camera that ends those before it cuts them short.
        for i in 0..shots.len() {
            if shots[i].camera.kill_prior {
                let start = shots[i].start;
                for before in &mut shots[..i] {
                    before.end = before.end.min(start.max(before.start));
                }
            }
        }
        shots.retain(|s| s.end > s.start);
        shots
    }

    /// The camera `t` seconds in; `None` while the player's camera is the one in use. `player` is
    /// where the player stands, for cameras that look at the player.
    pub fn camera_at(&self, shots: &[Shot], t: f32, player: Vec3) -> Option<CameraAt> {
        // The shot on top: the last started of those running.
        let Some(i) = shots.iter().rposition(|s| s.start <= t && t < s.end) else {
            // Just after the last shot, blending back to the player's camera.
            let (last, s) = shots.iter().enumerate().filter(|(_, s)| s.end <= t).max_by(|a, b| a.1.end.total_cmp(&b.1.end))?;
            let out = s.camera.blend_out;
            if out <= 0.0 || t >= s.end + out || shots.iter().skip(last + 1).any(|o| o.start <= t) {
                return None;
            }
            // From the picture as it was when the shot ended, its own blend in included, so that a
            // shot that ends while it is still blending in does not jump to its own camera first.
            let c = on_top(shots, last, s.end, player)?;
            return Some(CameraAt { weight: c.weight * (1.0 - smooth((t - s.end) / out)), ..c });
        };
        on_top(shots, i, t, player)
    }
}

/// The picture while shot `i` is on top at `t`: its own camera, mixed in from what was on screen
/// when it began for as long as it blends in.
fn on_top(shots: &[Shot], i: usize, t: f32, player: Vec3) -> Option<CameraAt> {
    let shot = &shots[i];
    let own = shot.at(t, player)?;
    let blend = shot.camera.blend_in;
    if blend <= 0.0 || t >= shot.start + blend {
        return Some(own);
    }
    // What was on screen when it began: the shot below, or the player's camera.
    let before = shots[..i].iter().rposition(|s| s.start <= shot.start && shot.start < s.end).and_then(|b| shots[b].at(t, player));
    let from = before.unwrap_or(CameraAt { weight: 0.0, ..own });
    Some(from.mix(own, smooth((t - shot.start) / blend)))
}

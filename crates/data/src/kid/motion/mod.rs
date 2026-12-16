//! Animations the user makes: poses set by hand at moments, over something that moves underneath.
//!
//! A [`Motion`] is plain data. What lies underneath is named (an emote of the game's) or was
//! brought in from a file ([`Track`]), so nothing of the game's is ever in a project or in a
//! saved animation. [`crate::kid::anim::AnimLibrary::set_own`] makes it a clip like any other.

mod track;

pub use track::{Rest, Track};

use crate::kid::pose::EDITABLE_BONES;
use anyhow::{Context, Result};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Frames a second. Keys sit on frames.
pub const RATE: f32 = 30.0;
/// Two minutes.
pub const MAX_FRAMES: u32 = 3600;
/// How far the hips can be moved, in scene units: about a kid's height.
pub const MAX_SHIFT: f32 = 15.0;
/// Ending of a saved animation.
pub const EXTENSION: &str = "toyanim";
const KIND: &str = "sky-toybox-animation";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub id: u64,
    pub name: String,
    /// Length in frames.
    pub frames: u32,
    /// Runs on from its end to its start.
    pub looping: bool,
    pub base: Base,
    /// In order, one per frame at most.
    pub keys: Vec<Key>,
}

impl Default for Motion {
    fn default() -> Self {
        Self { id: 0, name: "Animation".into(), frames: 60, looping: true, base: Base::default(), keys: Vec::new() }
    }
}

/// What the kid does where no key bends it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Base {
    pub kind: BaseKind,
    /// Times the usual pace.
    pub speed: f32,
    /// Seconds into it where the animation begins.
    pub from: f32,
    /// Stays at that moment.
    pub held: bool,
    /// Movement from a file does not carry the kid away: a film does that. Up and down stay.
    pub in_place: bool,
}

impl Default for Base {
    fn default() -> Self {
        Self { kind: BaseKind::Standing, speed: 1.0, from: 0.0, held: false, in_place: false }
    }
}

impl Base {
    /// Seconds into what lies underneath at a frame of the animation.
    pub fn secs(&self, frame: f32) -> f32 {
        if self.held { self.from } else { self.from + frame / RATE * self.speed }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseKind {
    /// The game's idle stance, still.
    #[default]
    Standing,
    /// Arms out, as the kid's meshes are stored.
    TPose,
    /// An emote: its clips one after the other, the last one repeating.
    Emote { label: String, clips: Vec<ClipName> },
    /// Movement read from a file.
    Track(Arc<Track>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipName {
    pub pack: String,
    pub name: String,
}

/// A pose at a frame: how far each joint is turned from what lies underneath.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Key {
    pub frame: u32,
    pub pose: Pose,
    /// How it goes on from here to the next key.
    pub ease: Ease,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pose {
    /// Nod, turn and tilt in degrees about the kid's own axes, by bone. Joints that are not
    /// turned are left out.
    pub turns: BTreeMap<String, [f32; 3]>,
    /// The hips' move from where they are underneath, in scene units.
    pub shift: [f32; 3],
}

impl Pose {
    pub fn is_empty(&self) -> bool {
        self.shift == [0.0; 3] && self.turns.values().all(|e| *e == [0.0; 3])
    }

    pub fn set(&mut self, bone: &str, e: [f32; 3]) {
        if e == [0.0; 3] {
            self.turns.remove(bone);
        } else {
            self.turns.insert(bone.to_owned(), e);
        }
    }

    /// Left and right changed over.
    pub fn mirrored(&self) -> Self {
        let turns = self.turns.iter().map(|(b, e)| (twin(b).unwrap_or(b).to_owned(), [e[0], -e[1], -e[2]])).collect();
        Self { turns, shift: [-self.shift[0], self.shift[1], self.shift[2]] }
    }
}

/// The joint on the other side.
pub fn twin(bone: &str) -> Option<&'static str> {
    EDITABLE_BONES.iter().find(|(b, _, _)| *b == bone).and_then(|(_, _, m)| *m)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ease {
    /// Passes through keys without stopping.
    #[default]
    Flow,
    /// Leaves gently and stops gently.
    Smooth,
    /// At one pace.
    Even,
    /// Leaves gently, arrives at speed: a drop or a strike.
    In,
    /// Leaves at speed, stops gently.
    Out,
    /// Stays here, then jumps.
    Hold,
}

impl Ease {
    pub const ALL: [Self; 6] = [Self::Flow, Self::Smooth, Self::Even, Self::In, Self::Out, Self::Hold];

    pub fn label(self) -> &'static str {
        match self {
            Self::Flow => "Flowing",
            Self::Smooth => "Smooth stop",
            Self::Even => "Even",
            Self::In => "Ease in",
            Self::Out => "Ease out",
            Self::Hold => "Hold",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Flow => "Passes through the next key without stopping",
            Self::Smooth => "Starts gently and comes to rest at the next key",
            Self::Even => "One pace all the way",
            Self::In => "Starts gently, arrives at speed",
            Self::Out => "Starts at speed, stops gently",
            Self::Hold => "Stays in this pose, then jumps to the next",
        }
    }

    fn along(self, u: f32) -> f32 {
        match self {
            Self::Smooth => u * u * (3.0 - 2.0 * u),
            Self::In => u * u,
            Self::Out => u * (2.0 - u),
            Self::Hold => 0.0,
            Self::Flow | Self::Even => u,
        }
    }
}

/// A pose between keys, ready to be laid over the bones.
#[derive(Clone, Debug, Default)]
pub struct Bend {
    pub turns: Vec<(String, Quat)>,
    pub shift: Vec3,
}

/// Turns about the kid's own axes, as the posing panel means them.
pub fn turn_of(e: [f32; 3]) -> Quat {
    Quat::from_euler(EulerRot::YXZ, e[1].to_radians(), e[0].to_radians(), e[2].to_radians())
}

/// The degrees that make a turn, to a hundredth.
pub fn degrees_of(q: Quat) -> [f32; 3] {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    [x, y, z].map(|a| {
        let d = (a.to_degrees() * 100.0).round() / 100.0;
        if d == 0.0 { 0.0 } else { d }
    })
}

impl Motion {
    pub fn secs(&self) -> f32 {
        self.frames as f32 / RATE
    }

    pub fn key_at(&self, frame: u32) -> Option<usize> {
        self.keys.binary_search_by_key(&frame, |k| k.frame).ok()
    }

    /// Puts a pose at a frame, in place of one already there.
    pub fn set_key(&mut self, frame: u32, pose: Pose) -> usize {
        let frame = frame.min(self.frames);
        match self.keys.binary_search_by_key(&frame, |k| k.frame) {
            Ok(i) => {
                self.keys[i].pose = pose;
                i
            }
            Err(i) => {
                // It moves on as the key before it did.
                let ease = i.checked_sub(1).map_or(Ease::default(), |b| self.keys[b].ease);
                self.keys.insert(i, Key { frame, pose, ease });
                i
            }
        }
    }

    /// Moves keys by `by` frames together, as far as the ends let them, over any key in the way.
    /// Returns their new frames.
    pub fn move_keys(&mut self, frames: &[u32], by: i32) -> Vec<u32> {
        let (Some(lo), Some(hi)) = (frames.iter().min(), frames.iter().max()) else { return Vec::new() };
        let by = by.clamp(-(*lo as i32), self.frames.saturating_sub(*hi) as i32);
        let (mut moved, mut rest): (Vec<Key>, Vec<Key>) = std::mem::take(&mut self.keys).into_iter().partition(|k| frames.contains(&k.frame));
        for k in &mut moved {
            k.frame = k.frame.saturating_add_signed(by);
        }
        rest.retain(|k| !moved.iter().any(|m| m.frame == k.frame));
        let out = moved.iter().map(|k| k.frame).collect();
        rest.extend(moved);
        rest.sort_by_key(|k| k.frame);
        self.keys = rest;
        out
    }

    /// Makes it longer or shorter. With `stretch` the keys keep their share of it, else none may
    /// be cut off.
    pub fn set_frames(&mut self, frames: u32, stretch: bool) {
        let last = if stretch { 0 } else { self.keys.last().map_or(0, |k| k.frame) };
        let to = frames.clamp(1, MAX_FRAMES).max(last);
        if stretch && self.frames > 0 {
            let by = to as f32 / self.frames as f32;
            for k in &mut self.keys {
                k.frame = ((k.frame as f32 * by).round() as u32).min(to);
            }
            self.keys.dedup_by_key(|k| k.frame);
            if by > 0.0 && !self.base.held {
                self.base.speed = (self.base.speed / by).clamp(0.05, 20.0);
            }
        }
        self.frames = to;
    }

    /// The keys around a frame: from, to, and how far along. Past the last key a looping
    /// animation heads for its first.
    fn around(&self, frame: f32) -> Option<(usize, usize, f32)> {
        let n = self.keys.len();
        let last = n.checked_sub(1)?;
        let wraps = self.looping && n > 1;
        let after = self.keys.partition_point(|k| k.frame as f32 <= frame);
        let (a, b) = match after {
            0 if wraps => (last, 0),
            0 => return Some((0, 0, 0.0)),
            i if i == n && wraps => (last, 0),
            i if i == n => return Some((last, last, 0.0)),
            i => (i - 1, i),
        };
        let gap = self.gap(a);
        if gap <= 0.0 {
            return Some((a, b, 0.0));
        }
        let gone = (frame - self.keys[a].frame as f32).rem_euclid(self.frames.max(1) as f32);
        Some((a, b, (gone / gap).clamp(0.0, 1.0)))
    }

    /// Frames from a key to the one after it.
    fn gap(&self, i: usize) -> f32 {
        let from = self.keys[i].frame as f32;
        match self.keys.get(i + 1) {
            Some(k) => k.frame as f32 - from,
            None => self.frames as f32 - from + self.keys[0].frame as f32,
        }
    }

    /// How far each joint is turned at a frame.
    pub fn bend(&self, frame: f32) -> Bend {
        let Some((a, b, u)) = self.around(frame) else { return Bend::default() };
        let (ka, kb) = (&self.keys[a], &self.keys[b]);
        let plain = |k: &Key| Bend { turns: k.pose.turns.iter().map(|(n, e)| (n.clone(), turn_of(*e))).collect(), shift: Vec3::from(k.pose.shift) };
        if a == b || u <= 0.0 || ka.ease == Ease::Hold {
            return plain(ka);
        }
        let n = self.keys.len();
        let wraps = self.looping && n > 1;
        // The keys beyond, where the movement comes from and goes on to without a stop.
        let flows = |k: &Key| k.ease == Ease::Flow;
        let before = match a {
            0 if wraps => Some(n - 1),
            0 => None,
            i => Some(i - 1),
        }
        .filter(|i| flows(&self.keys[*i]));
        let beyond = if b + 1 < n { Some(b + 1) } else { wraps.then_some(0) }.filter(|_| flows(kb));
        let len = self.gap(a).max(1e-3);
        let (len_before, len_beyond) = (before.map_or(1.0, |i| self.gap(i).max(1e-3)), self.gap(b).max(1e-3));
        let turn = |k: &Key, bone: &str| k.pose.turns.get(bone).map_or(Quat::IDENTITY, |e| turn_of(*e));

        let mut names: Vec<&String> = ka.pose.turns.keys().chain(kb.pose.turns.keys()).collect();
        names.sort_unstable();
        names.dedup();
        let turns = names.into_iter().map(|bone| {
            let (qa, qb) = (turn(ka, bone), turn(kb, bone));
            let q = if flows(ka) {
                let near = |q: Quat| glam::Vec4::from(if q.dot(qa) < 0.0 { -q } else { q });
                let (p, r) = (glam::Vec4::from(qa), near(qb));
                let m0 = before.map_or(glam::Vec4::ZERO, |i| (r - near(turn(&self.keys[i], bone))) * (len / (len + len_before)));
                let m1 = beyond.map_or(glam::Vec4::ZERO, |i| (near(turn(&self.keys[i], bone)) - p) * (len / (len + len_beyond)));
                let (h00, h10, h01, h11) = hermite(u);
                let v = p * h00 + m0 * h10 + r * h01 + m1 * h11;
                if v.length_squared() > 1e-6 { Quat::from_vec4(v).normalize() } else { qa.slerp(qb, u) }
            } else {
                qa.slerp(qb, ka.ease.along(u))
            };
            (bone.clone(), q)
        });
        let (pa, pb) = (Vec3::from(ka.pose.shift), Vec3::from(kb.pose.shift));
        let shift = if flows(ka) {
            let at = |i: usize| Vec3::from(self.keys[i].pose.shift);
            let m0 = before.map_or(Vec3::ZERO, |i| (pb - at(i)) * (len / (len + len_before)));
            let m1 = beyond.map_or(Vec3::ZERO, |i| (at(i) - pa) * (len / (len + len_beyond)));
            let (h00, h10, h01, h11) = hermite(u);
            pa * h00 + m0 * h10 + pb * h01 + m1 * h11
        } else {
            pa.lerp(pb, ka.ease.along(u))
        };
        Bend { turns: turns.collect(), shift }
    }

    /// The same in degrees, for editing. At a key it is exactly what the key holds.
    pub fn pose(&self, frame: u32) -> Pose {
        if let Some(i) = self.key_at(frame) {
            return self.keys[i].pose.clone();
        }
        let b = self.bend(frame as f32);
        let mut out = Pose { turns: BTreeMap::new(), shift: b.shift.to_array().map(|v| (v * 1000.0).round() / 1000.0) };
        for (bone, q) in b.turns {
            out.set(&bone, degrees_of(q));
        }
        out
    }

    /// Makes one from a file safe to use.
    pub fn settle(&mut self) {
        self.frames = self.frames.clamp(1, MAX_FRAMES);
        let b = &mut self.base;
        b.speed = if b.speed.is_finite() { b.speed.clamp(0.05, 20.0) } else { 1.0 };
        b.from = if b.from.is_finite() { b.from.clamp(0.0, 3600.0) } else { 0.0 };
        if let BaseKind::Track(t) = &b.kind
            && !t.is_sound()
        {
            b.kind = BaseKind::Standing;
        }
        self.keys.retain(|k| k.frame <= self.frames);
        self.keys.sort_by_key(|k| k.frame);
        self.keys.dedup_by_key(|k| k.frame);
        for k in &mut self.keys {
            k.pose.turns.retain(|b, e| EDITABLE_BONES.iter().any(|(n, _, _)| n == b) && e.iter().all(|v| v.is_finite()) && *e != [0.0; 3]);
            for e in k.pose.turns.values_mut() {
                *e = e.map(|v| v.clamp(-180.0, 180.0));
            }
            k.pose.shift = k.pose.shift.map(|v| if v.is_finite() { v.clamp(-MAX_SHIFT, MAX_SHIFT) } else { 0.0 });
        }
    }

    /// The file others can open in their app.
    pub fn to_file(&self) -> Result<String> {
        Ok(serde_json::to_string(&Saved { kind: KIND.into(), version: 1, animation: Motion { id: 0, ..self.clone() } })?)
    }

    pub fn from_file(text: &str) -> Result<Self> {
        let mut s: Saved = serde_json::from_str(text).context("this is not an animation of Sky Toybox")?;
        anyhow::ensure!(s.kind == KIND, "this is not an animation of Sky Toybox");
        anyhow::ensure!(s.version <= 1, "this animation was made with a newer version of Sky Toybox");
        s.animation.settle();
        Ok(s.animation)
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    kind: String,
    version: u32,
    animation: Motion,
}

fn hermite(u: f32) -> (f32, f32, f32, f32) {
    let (u2, u3) = (u * u, u * u * u);
    (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, 3.0 * u2 - 2.0 * u3, u3 - u2)
}

#[cfg(test)]
mod tests;

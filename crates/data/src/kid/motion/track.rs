//! Movement brought in from a file, kept apart from any skeleton: each joint's turn away from
//! the T-pose, about the kid's own axes.

use crate::game::mesh::Bone;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Turns are stored in 32767ths, which keeps a project small and the steps far below what can
/// be seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub frames: u32,
    /// By bone: x, y, z, w of every frame, or of one when the joint never moves.
    turns: BTreeMap<String, Vec<i16>>,
    /// The hips' way from where they stand, in thousandths of their height: x, y, z per frame.
    hips: Vec<i32>,
}

impl Track {
    pub fn new(frames: u32) -> Self {
        Self { frames, ..Self::default() }
    }

    pub fn set_turns(&mut self, bone: &str, turns: &[Quat]) {
        debug_assert_eq!(turns.len(), self.frames as usize);
        let mut out: Vec<i16> = Vec::with_capacity(turns.len() * 4);
        for q in turns {
            let q = if q.is_finite() && q.length_squared() > 1e-6 { q.normalize() } else { Quat::IDENTITY };
            out.extend(q.to_array().map(|v| (v * 32767.0).round() as i16));
        }
        if out.chunks_exact(4).all(|c| c == &out[..4]) {
            out.truncate(4);
        }
        self.turns.insert(bone.to_owned(), out);
    }

    /// `hips` in shares of the height of the hips.
    pub fn set_hips(&mut self, hips: &[Vec3]) {
        debug_assert_eq!(hips.len(), self.frames as usize);
        self.hips = hips.iter().flat_map(|p| p.to_array()).map(|v| if v.is_finite() { (v.clamp(-1e3, 1e3) * 1000.0).round() as i32 } else { 0 }).collect();
        if self.hips.iter().all(|v| *v == 0) {
            self.hips.clear();
        }
    }

    /// Goes more than a step away.
    pub fn travels(&self) -> bool {
        self.hips.chunks_exact(3).any(|p| p[0].abs() > 50 || p[2].abs() > 50)
    }

    pub fn bones(&self) -> impl Iterator<Item = &str> {
        self.turns.keys().map(String::as_str)
    }

    pub fn is_sound(&self) -> bool {
        let n = self.frames as usize;
        n > 0
            && self.frames <= super::MAX_FRAMES
            && self.turns.values().all(|t| t.len() == 4 || t.len() == n * 4)
            && (self.hips.is_empty() || self.hips.len() == n * 3)
    }

    /// A joint's turn at a moment, resting on the first and last frame beyond the ends.
    pub fn turn(&self, bone: &str, frame: f32) -> Option<Quat> {
        let t = self.turns.get(bone)?;
        let read = |i: usize| -> Option<Quat> {
            let c = t.get(i * 4..i * 4 + 4)?;
            let q = Quat::from_array([c[0], c[1], c[2], c[3]].map(|v| v as f32 / 32767.0));
            Some(if q.length_squared() > 1e-6 { q.normalize() } else { Quat::IDENTITY })
        };
        if t.len() == 4 {
            return read(0);
        }
        let (a, b, u) = self.between(frame);
        Some(read(a)?.slerp(read(b)?, u))
    }

    pub fn hips(&self, frame: f32) -> Vec3 {
        let read = |i: usize| self.hips.get(i * 3..i * 3 + 3).map_or(Vec3::ZERO, |c| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) / 1000.0);
        let (a, b, u) = self.between(frame);
        read(a).lerp(read(b), u)
    }

    fn between(&self, frame: f32) -> (usize, usize, f32) {
        let last = self.frames.saturating_sub(1) as usize;
        let f = frame.clamp(0.0, last as f32);
        let a = f.floor() as usize;
        (a, (a + 1).min(last), f - a as f32)
    }
}

/// The kid's bones in the T-pose its meshes are stored in, read from a body of the game's.
#[derive(Clone, Debug)]
pub struct Rest {
    pub bones: Vec<Bone>,
    world: Vec<Mat4>,
}

impl Rest {
    /// `None` when the mesh lacks the joints that make a body.
    pub fn new(bones: Vec<Bone>) -> Option<Self> {
        let world: Vec<Mat4> = bones.iter().map(|b| b.inv_bind.inverse()).collect();
        let r = Self { bones, world };
        let has = |b: &str| r.index(b).is_some_and(|i| r.world[i].is_finite());
        (["M_hip", "M_chest", "M_head", "L_armRoot", "R_armRoot", "L_legRoot", "R_legRoot"].iter().all(|b| has(b)) && r.place("M_hip")?.y > 0.1).then_some(r)
    }

    pub fn index(&self, bone: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == bone)
    }

    pub fn place(&self, bone: &str) -> Option<Vec3> {
        Some(self.world[self.index(bone)?].w_axis.truncate())
    }

    pub fn facing(&self, bone: &str) -> Option<Quat> {
        Some(Quat::from_mat4(&self.world[self.index(bone)?]).normalize())
    }

    pub fn world(&self) -> &[Mat4] {
        &self.world
    }

    /// Height of the hips, which a track measures movement in.
    pub fn hip_height(&self) -> f32 {
        self.place("M_hip").map_or(1.0, |p| p.y)
    }
}

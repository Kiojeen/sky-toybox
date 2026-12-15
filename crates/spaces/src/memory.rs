//! A shared memory: one kid acting something out in steps, with words over it. The game records
//! the kid's movement many times a second; this is the plan such a recording is made from.

use crate::design::cut;
use serde::{Deserialize, Serialize};

const MAX_STEPS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// What it is about, e.g. the question at a memory shrine.
    pub prompt: String,
    pub notes: String,
    pub steps: Vec<Step>,
}

/// One thing the kid does, at one spot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    /// What the interface calls the emote; empty for standing still.
    pub emote: String,
    /// Its clips, as animation pack and clip name.
    pub clips: Vec<(String, String)>,
    pub secs: f32,
    /// Words over the kid's head.
    pub say: String,
    /// Where it stands, in the scene's units, and where it faces in degrees.
    pub at: [f32; 3],
    pub yaw: f32,
}

impl Default for Step {
    fn default() -> Self {
        Self { emote: String::new(), clips: Vec::new(), secs: 4.0, say: String::new(), at: [0.0; 3], yaw: 0.0 }
    }
}

/// A moment of a memory: the step, how long it has run, and where the kid is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub step: usize,
    pub secs: f32,
    pub at: [f32; 3],
    pub yaw: f32,
    /// The kid is on its way to the step's spot.
    pub walking: bool,
}

/// A kid's easy run in scene units a second, as when it is walked through a level here.
pub const PACE: f32 = 12.5;

impl Memory {
    /// Seconds it takes to get from the step before to `i`.
    fn walk(&self, i: usize) -> f32 {
        let Some(a) = i.checked_sub(1).and_then(|p| self.steps.get(p)) else { return 0.0 };
        let b = &self.steps[i];
        let d = (0..3).map(|k| (a.at[k] - b.at[k]).powi(2)).sum::<f32>().sqrt();
        if d < 1.0 { 0.0 } else { d / PACE }
    }

    /// The whole length in seconds, walks included.
    pub fn secs(&self) -> f32 {
        (0..self.steps.len()).map(|i| self.walk(i) + self.steps[i].secs).sum()
    }

    /// When step `i` begins, before the walk to it.
    pub fn start_of(&self, i: usize) -> f32 {
        // An empty sum is minus zero, which would show.
        (0..i.min(self.steps.len())).map(|i| self.walk(i) + self.steps[i].secs).sum::<f32>() + 0.0
    }

    /// What happens `t` seconds in. The end holds the last moment.
    pub fn at(&self, t: f32) -> Option<Moment> {
        let mut left = t.max(0.0);
        let last = self.steps.len().checked_sub(1)?;
        for (i, s) in self.steps.iter().enumerate() {
            let walk = self.walk(i);
            if left < walk {
                let (a, k) = (&self.steps[i - 1], left / walk);
                let at = std::array::from_fn(|n| a.at[n] + (s.at[n] - a.at[n]) * k);
                let yaw = (s.at[0] - a.at[0]).atan2(s.at[2] - a.at[2]).to_degrees();
                return Some(Moment { step: i, secs: left, at, yaw, walking: true });
            }
            left -= walk;
            if left < s.secs || i == last {
                return Some(Moment { step: i, secs: left.min(s.secs), at: s.at, yaw: s.yaw, walking: false });
            }
            left -= s.secs;
        }
        None
    }

    /// Makes one from a file safe to use.
    pub fn repair(&mut self) {
        self.steps.truncate(MAX_STEPS);
        cut(&mut self.prompt, 500);
        cut(&mut self.notes, 20_000);
        for s in &mut self.steps {
            s.secs = if s.secs.is_finite() { s.secs.clamp(0.5, 120.0) } else { 4.0 };
            cut(&mut s.say, 1000);
            cut(&mut s.emote, 120);
            s.clips.truncate(20);
            for v in s.at.iter_mut().chain([&mut s.yaw]) {
                if !v.is_finite() {
                    *v = 0.0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_follow_each_other() {
        let step = |x: f32, secs: f32| Step { at: [x, 0.0, 0.0], secs, ..Step::default() };
        let m = Memory { steps: vec![step(0.0, 2.0), step(25.0, 3.0), step(25.0, 1.0)], ..Memory::default() };
        assert_eq!(m.secs(), 2.0 + 2.0 + 3.0 + 1.0);
        assert_eq!(m.at(1.0).unwrap().step, 0);
        let half = m.at(3.0).unwrap();
        assert!(half.walking && half.at[0] == 12.5 && half.yaw == 90.0);
        assert_eq!((m.at(4.5).unwrap().step, m.at(7.5).unwrap().step), (1, 2));
        assert_eq!(m.at(99.0).unwrap().secs, 1.0);
        assert_eq!(m.start_of(1), 2.0);
        assert_eq!(Memory::default().at(0.0), None);
    }

    #[test]
    fn odd_files_are_put_right() {
        let mut m = Memory { steps: vec![Step { secs: f32::NAN, at: [f32::INFINITY, 1.0, 2.0], ..Step::default() }; 300], ..Memory::default() };
        m.repair();
        assert!(m.steps.len() == 200 && m.secs().is_finite() && m.steps[0].at == [0.0, 1.0, 2.0]);
    }
}

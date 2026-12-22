//! The sounds of a kid that walks and flies: footsteps by ground, landings, flaps, and wind.
//!
//! The game builds these from FMOD events such as `stepNew` and `flapLocalNew`, each holding
//! several recordings. [`Kit::load`] finds the events in the user's own banks, decodes what they
//! play and sorts footsteps by the ground their names say. Nothing is stored anywhere but in
//! memory. [`Hands`] plays a kit through the player's second live source ([`Player::set_extra`]),
//! which sits beside the music instrument.

mod engine;
mod kit;

pub use kit::{Air, Kit, Report};

use crate::Player;
use crate::bank::Pcm;
use data::world::surface::{Step, Surface};
use engine::{Ask, Engine, Shot};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender};

/// Orders waiting for the callback: more than a busy second of steps.
const QUEUE: usize = 128;

/// What the kid does that makes a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// A foot goes down. `loud` is 0 to 1 by how hard: a stroll is soft, a run is full.
    Foot { on: Surface, run: bool, loud: f32 },
    /// The kid comes down. `loud` is by how fast it fell.
    Land { on: Surface, loud: f32 },
    /// A jump off the ground.
    Jump { on: Surface, loud: f32 },
    Flap { loud: f32 },
    /// The cape opens and the kid is lifted into the air.
    Lift { loud: f32 },
    /// A boost of speed in the air.
    Boost { loud: f32 },
    /// A dive begins, or ends in a climb.
    Dive { down: bool, loud: f32 },
    /// A slide begins, and a sharp turn in one.
    SlideStart { loud: f32 },
    SlideCurve { loud: f32 },
}

/// The app's side: plays a [`Kit`].
pub struct Hands {
    tx: SyncSender<Ask>,
    spent: Receiver<Arc<Pcm>>,
    player: Player,
    kit: Arc<Kit>,
    rng: u64,
    /// The last recording of each group that was used, so that none is heard twice in a row.
    last: std::collections::HashMap<u32, usize>,
}

impl Hands {
    /// Puts a mixer for `kit` into the player.
    pub fn new(player: &Player, kit: Arc<Kit>) -> Self {
        let (engine, tx, spent) = Engine::new(kit.winds.clone(), kit.airs.clone());
        player.set_extra(Box::new(engine));
        Self { tx, spent, player: player.clone(), kit, rng: 0x2545_f491_4f6c_dd1d, last: Default::default() }
    }

    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        ((x >> 40) as f32) / ((1u64 << 24) as f32)
    }

    /// One recording of a group, never the one that played last.
    fn pick(&mut self, group: u32, of: &[Arc<Pcm>]) -> Option<Arc<Pcm>> {
        if of.is_empty() {
            return None;
        }
        let i = choose(self.rand(), of.len(), self.last.get(&group).copied());
        self.last.insert(group, i);
        Some(Arc::clone(&of[i]))
    }

    /// Plays a sound. Sounds that cannot be found in the kit are skipped.
    pub fn play(&mut self, what: Sound) {
        let kit = Arc::clone(&self.kit);
        let (group, set, gain, pitch) = match what {
            Sound::Foot { on, run, loud } => {
                let step = if run { Step::Run } else { Step::Walk };
                let (group, set) = kit.steps(on, step);
                (group, set, 0.35 + 0.65 * loud.clamp(0.0, 1.0), 0.96 + 0.1 * self.rand())
            }
            Sound::Land { on, loud } => {
                let (group, set) = kit.steps(on, Step::Land);
                (group, set, 0.4 + 0.8 * loud.clamp(0.0, 1.0), 0.94 + 0.08 * self.rand())
            }
            Sound::Jump { on, loud } => {
                let (group, set) = kit.steps(on, Step::Off);
                (group, set, 0.3 + 0.5 * loud.clamp(0.0, 1.0), 0.97 + 0.06 * self.rand())
            }
            Sound::Flap { loud } => (100, &kit.flaps[..], 0.5 + 0.5 * loud.clamp(0.0, 1.0), 0.95 + 0.1 * self.rand()),
            Sound::Lift { loud } => (101, &kit.lifts[..], 0.5 + 0.5 * loud.clamp(0.0, 1.0), 1.0),
            Sound::Boost { loud } => (102, &kit.boosts[..], 0.4 + 0.5 * loud.clamp(0.0, 1.0), 1.0),
            Sound::Dive { down, loud } => {
                let set = if down { &kit.dives_down[..] } else { &kit.dives_up[..] };
                (103 + u32::from(down), set, 0.4 + 0.6 * loud.clamp(0.0, 1.0), 1.0)
            }
            Sound::SlideStart { loud } => (105, &kit.slide_starts[..], 0.3 + 0.5 * loud.clamp(0.0, 1.0), 0.98 + 0.04 * self.rand()),
            Sound::SlideCurve { loud } => (106, &kit.slide_curves[..], 0.3 + 0.6 * loud.clamp(0.0, 1.0), 0.97 + 0.06 * self.rand()),
        };
        if let Some(pcm) = self.pick(group, set) {
            // A little to one side, so that two feet are not on the same spot.
            let pan = (self.rand() - 0.5) * 0.2;
            let _ = self.tx.try_send(Ask::Play(Shot { pcm, gain, pitch, pan }));
            self.player.wake();
        }
    }

    /// The wind of flight: `level` 0 to 1 for whether it blows at all, `speed` 0 to 1 from still
    /// air to the fastest dive, and `climb` -1 (falling as fast as a dive) to 1 (climbing as fast
    /// as a flap). Call it every frame; it eases, and a level of 0 lets the wind die away.
    pub fn wind(&self, level: f32, speed: f32, climb: f32) {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
        let speed = if speed.is_finite() { speed.clamp(0.0, 1.0) } else { 0.0 };
        let airs = air_mix(speed, climb).map(|g| g * level);
        let rush = level * ((speed - 0.08) / 0.92).clamp(0.0, 1.0);
        let _ = self.tx.try_send(Ask::Wind { level: rush, bright: speed, airs, pitch: 0.94 + 0.12 * speed });
        if level > 0.0 {
            self.player.wake();
        }
    }

    /// The sound of a slide on ground `on`: `level` 0 to about 1 by pace, which also sets how
    /// high it is. Call it every frame; 0 lets it die away.
    pub fn slide(&self, on: Surface, level: f32) {
        let pcm = self.kit.slide_loop(on).cloned();
        let level = level.clamp(0.0, 1.3);
        let _ = self.tx.try_send(Ask::Slide { pcm, level, pitch: 0.85 + 0.3 * level.min(1.0) });
        if level > 0.0 {
            self.player.wake();
        }
    }

    /// How loud all of it is, 0 to 1. It eases, so a slider can be dragged while it plays.
    pub fn volume(&self, v: f32) {
        let _ = self.tx.try_send(Ask::Volume(v));
    }

    /// Stops every sound at once.
    pub fn hush(&self) {
        let _ = self.tx.try_send(Ask::Hush);
    }

    /// Lets go of sounds the callback has finished with. Call it now and then.
    pub fn tidy(&self) {
        while self.spent.try_recv().is_ok() {}
    }
}

/// How loud each loop of the wind of flight is, in the order of [`Air::ALL`], for a kid going at
/// `speed` and climbing at `climb` (as [`Hands::wind`] takes them). The game sets these from its
/// own parameters of speed in the air and of climbing; the curves here are ours. The gentle loop
/// carries a glide, the strong one comes in with a boost or a dive and the gentle one gives way
/// to it a little; the dive's loop follows a fall and the upward one a climb.
pub fn air_mix(speed: f32, climb: f32) -> [f32; 4] {
    let ramp = |x: f32, from: f32, to: f32| {
        let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
        if t.is_finite() { t * t * (3.0 - 2.0 * t) } else { 0.0 }
    };
    let climb = if climb.is_finite() { climb.clamp(-1.0, 1.0) } else { 0.0 };
    let speed = if speed.is_finite() { speed.clamp(0.0, 1.0) } else { 0.0 };
    let gentle = ramp(speed, 0.05, 0.4) * (1.0 - 0.45 * ramp(speed, 0.5, 1.0));
    let strong = ramp(speed, 0.35, 0.95);
    let dive = ramp(-climb, 0.25, 0.9);
    let up = 0.8 * ramp(climb, 0.2, 0.7);
    // Three loops at once in a fast dive would be louder than any one of them should be; and
    // the whole of it grows with the speed, whichever loops make it.
    let all = gentle + strong + dive + up;
    let keep = if all > 1.6 { 1.6 / all } else { 1.0 } * (0.55 + 0.45 * speed);
    [gentle, strong, dive, up].map(|g| g * keep)
}

/// One of `n` by `r` (0 to 1), never `last` when there is another to take: every other one is
/// as likely.
pub(crate) fn choose(r: f32, n: usize, last: Option<usize>) -> usize {
    match (n, last) {
        (0 | 1, _) => 0,
        (n, Some(last)) if last < n => (last + 1 + (r.clamp(0.0, 1.0) * (n - 1) as f32) as usize % (n - 1)) % n,
        (n, _) => (r.clamp(0.0, 1.0) * n as f32) as usize % n,
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        self.hush();
    }
}

#[cfg(test)]
mod tests;

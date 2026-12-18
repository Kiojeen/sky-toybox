//! What a kid that walks and flies leaves in the air: dust and splashes at its feet, a puff where
//! it lands, sparkles from a flap, and in flight streaks of wind, trails off the cape and smoke.
//!
//! The game ships no particles for this in its animation clips (they have none for walking or
//! flying), so these are our own, drawn with the same atlas and shader as the emote particles.
//! The app says what the kid is doing each frame ([`MoveFx::set`]); [`MoveFx::build`] makes the
//! quads for the frame. Units are the studio's: a kid is about 15 tall.

use crate::particles::ParticleVertexGpu;
use data::world::surface::Surface;
use glam::Vec3;
use std::collections::HashMap;

/// Regions of the game's particle atlas.
mod atlas {
    pub const GLOW: [f32; 4] = [0.625, 0.125, 0.75, 0.25];
    pub const GLITTER: [f32; 4] = [0.75, 0.0, 1.0, 0.25];
    pub const STAR: [f32; 4] = [0.25, 0.375, 0.375, 0.5];
    pub const DOT: [f32; 4] = [0.375, 0.375, 0.5, 0.5];
    pub const RING: [f32; 4] = [0.75, 0.25, 1.0, 0.5];
    pub const WISPY: [f32; 4] = [0.375, 0.25, 0.5, 0.375];
    pub const BUBBLE: [f32; 4] = [0.125, 0.875, 0.1875, 0.9375];
}

/// Most particles alive at once.
pub const MOST: usize = 720;
/// Longest step simulated in one go, in seconds.
const MOST_STEP: f32 = 0.1;
/// Speed of a kid at cruise in the air, which the streaks and trails are scaled by.
const CRUISE: f32 = 55.0;

/// Something that happens at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Burst {
    /// A foot comes down. `strength` is 0 to 1 by how hard.
    Foot { at: Vec3, run: bool, strength: f32, on: Surface },
    Land { at: Vec3, strength: f32, on: Surface },
    Jump { at: Vec3, on: Surface },
    /// A flap of the cape, `light` being how much light the cape has left, 0 to 1.
    Flap { at: Vec3, strength: f32, light: f32 },
    /// Lifted off by the cape.
    Lift { at: Vec3 },
    /// A burst of speed in the air.
    Boost { at: Vec3, back: Vec3 },
}

/// What the kid is doing now, for what goes on all the time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// The middle of the kid.
    pub at: Vec3,
    pub vel: Vec3,
    pub flying: bool,
    pub diving: bool,
    pub boosting: bool,
    /// How much light the cape has left, 0 to 1.
    pub light: f32,
    /// Sliding along the ground, which is of kind `on`, with the feet at `at - 7` below.
    pub sliding: bool,
    pub on: Surface,
}

#[derive(Clone, Copy)]
enum Shape {
    /// Faces the viewer.
    Card,
    /// Stretched along a direction, as long as `size` and as wide as `width`.
    Streak { dir: Vec3, width: f32 },
    /// Lies on the ground.
    Flat,
}

#[derive(Clone, Copy)]
struct P {
    pos: Vec3,
    vel: Vec3,
    /// Share of the speed kept each second.
    keep: f32,
    gravity: f32,
    age: f32,
    life: f32,
    size: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    uv: [f32; 4],
    add: bool,
    shape: Shape,
}

/// How the dust of one ground looks.
struct Look {
    colour: [f32; 3],
    alpha: f32,
    /// Particles a foot makes at a walk, and how big each is.
    count: f32,
    size: f32,
    /// Speed up and out.
    lift: f32,
    /// Bright flecks that catch the light, as snow and ice do.
    glints: f32,
    /// Droplets thrown up.
    drops: f32,
}

fn look(on: Surface) -> Look {
    let l = |colour, alpha, count, size, lift, glints, drops| Look { colour, alpha, count, size, lift, glints, drops };
    match on {
        Surface::Earth => l([0.92, 0.82, 0.66], 0.55, 3.0, 0.55, 2.2, 0.0, 0.0),
        Surface::Grass => l([0.80, 0.86, 0.62], 0.30, 2.0, 0.40, 2.6, 0.0, 0.0),
        Surface::Sand => l([0.88, 0.77, 0.56], 0.42, 5.0, 0.70, 2.8, 0.0, 0.0),
        Surface::Snow => l([0.96, 0.98, 1.0], 0.50, 5.0, 0.75, 3.0, 2.0, 0.0),
        Surface::Ice => l([0.80, 0.90, 1.0], 0.18, 1.0, 0.40, 1.5, 3.0, 0.0),
        Surface::Rock => l([0.62, 0.62, 0.64], 0.20, 2.0, 0.40, 2.0, 0.0, 0.0),
        Surface::Wood | Surface::Tile | Surface::Metal | Surface::Cloth => l([0.70, 0.68, 0.64], 0.10, 1.0, 0.35, 1.2, 0.0, 0.0),
        Surface::Cloud => l([1.0, 1.0, 1.0], 0.48, 4.0, 0.95, 1.8, 0.0, 0.0),
        Surface::Mud => l([0.36, 0.29, 0.21], 0.40, 3.0, 0.45, 3.0, 0.0, 2.0),
        Surface::Water => l([0.80, 0.92, 1.0], 0.40, 2.0, 0.50, 3.5, 0.0, 6.0),
        Surface::DeepWater => l([0.45, 0.58, 0.75], 0.40, 2.0, 0.50, 3.5, 0.0, 6.0),
    }
}

pub struct MoveFx {
    parts: Vec<P>,
    last: Option<f32>,
    motion: Option<Motion>,
    bursts: Vec<Burst>,
    rng: std::cell::Cell<u64>,
    /// Fractions of a particle owed by each continuous kind.
    owed: [f32; 8],
}

impl Default for MoveFx {
    fn default() -> Self {
        Self { parts: Vec::with_capacity(MOST), last: None, motion: None, bursts: Vec::new(), rng: std::cell::Cell::new(0x853c_49e6_748f_ea9b), owed: [0.0; 8] }
    }
}

impl MoveFx {
    /// Tells it what the kid does this frame. `None` stops what goes on all the time; what is in
    /// the air fades out by itself.
    pub fn set(&mut self, motion: Option<Motion>, bursts: &[Burst]) {
        self.motion = motion;
        self.bursts.extend_from_slice(bursts);
        // A frame that is never drawn must not pile them up.
        let over = self.bursts.len().saturating_sub(64);
        self.bursts.drain(..over);
    }

    pub fn clear(&mut self) {
        self.parts.clear();
        self.bursts.clear();
        self.motion = None;
        self.last = None;
    }

    pub fn count(&self) -> usize {
        self.parts.len()
    }

    fn rand(&self) -> f32 {
        let mut x = self.rng.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng.set(x);
        ((x >> 40) as f32) / ((1u64 << 24) as f32)
    }

    fn spread(&self) -> Vec3 {
        Vec3::new(self.rand() * 2.0 - 1.0, self.rand() * 2.0 - 1.0, self.rand() * 2.0 - 1.0)
    }

    fn add(&mut self, p: P) {
        if self.parts.len() < MOST {
            self.parts.push(p);
        }
    }

    /// Dust that goes up and out from a point on the ground.
    fn dust(&mut self, at: Vec3, on: Surface, n: f32, strength: f32, out: f32) {
        let k = look(on);
        let count = (k.count * n * 1.6).round().max(0.0) as usize;
        for _ in 0..count {
            let s = self.spread();
            let dir = Vec3::new(s.x, 0.0, s.z).normalize_or_zero();
            let speed = (0.4 + self.rand()) * out;
            let life = 0.45 + 0.5 * self.rand();
            self.add(P {
                pos: at + dir * 0.6 + Vec3::Y * 1.1,
                vel: dir * speed + Vec3::Y * k.lift * 1.4 * (0.5 + 0.8 * self.rand()) * (0.5 + strength),
                keep: 0.12,
                gravity: -1.5,
                age: 0.0,
                life,
                size: [k.size * (0.9 + 0.7 * strength), k.size * (2.4 + 1.4 * strength)],
                color: k.colour,
                alpha: (k.alpha * (0.9 + 0.8 * strength)).min(0.85),
                uv: atlas::WISPY,
                add: false,
                shape: Shape::Card,
            });
        }
        for _ in 0..(k.glints * n * (0.5 + strength)).round() as usize {
            let s = self.spread();
            self.add(P {
                pos: at + Vec3::new(s.x, 0.4, s.z) * 0.8,
                vel: Vec3::new(s.x * out * 0.5, 2.0 + 3.0 * self.rand(), s.z * out * 0.5),
                keep: 0.4,
                gravity: 9.0,
                age: 0.0,
                life: 0.5 + 0.4 * self.rand(),
                size: [0.16, 0.05],
                color: [1.0, 1.0, 1.0],
                alpha: 0.9,
                uv: atlas::STAR,
                add: true,
                shape: Shape::Card,
            });
        }
        for _ in 0..(k.drops * n * (0.5 + strength)).round() as usize {
            let s = self.spread();
            self.add(P {
                pos: at + Vec3::new(s.x, 0.3, s.z) * 0.8,
                vel: Vec3::new(s.x * out * 0.7, 5.0 + 6.0 * self.rand() * (0.5 + strength), s.z * out * 0.7),
                keep: 0.7,
                gravity: 24.0,
                age: 0.0,
                life: 0.5 + 0.3 * self.rand(),
                size: [0.28, 0.12],
                color: if on == Surface::Mud { k.colour } else { [0.9, 0.97, 1.0] },
                alpha: 0.75,
                uv: atlas::BUBBLE,
                add: on != Surface::Mud,
                shape: Shape::Card,
            });
        }
    }

    /// A ring that spreads over the ground.
    fn ring(&mut self, at: Vec3, on: Surface, strength: f32) {
        let k = look(on);
        if k.alpha < 0.15 {
            return;
        }
        self.add(P {
            pos: at + Vec3::Y * 0.15,
            vel: Vec3::ZERO,
            keep: 1.0,
            gravity: 0.0,
            age: 0.0,
            life: 0.45,
            size: [1.5, 5.5 + 5.0 * strength],
            color: k.colour,
            alpha: k.alpha * 0.9,
            uv: atlas::RING,
            add: matches!(on, Surface::Water | Surface::DeepWater | Surface::Snow | Surface::Ice),
            shape: Shape::Flat,
        });
    }

    fn burst(&mut self, b: Burst) {
        match b {
            Burst::Foot { at, run, strength, on } => {
                let s = strength.clamp(0.0, 1.0);
                self.dust(at, on, if run { 1.4 } else { 0.7 }, s, 2.0 + 4.0 * s);
            }
            Burst::Land { at, strength, on } => {
                let s = strength.clamp(0.0, 1.0);
                self.dust(at, on, 2.0 + 3.0 * s, s, 5.0 + 9.0 * s);
                self.ring(at, on, s);
            }
            Burst::Jump { at, on } => self.dust(at, on, 1.3, 0.5, 4.0),
            Burst::Flap { at, strength, light } => {
                let n = (6.0 + 8.0 * strength.clamp(0.0, 1.0)) * (0.4 + 0.6 * light.clamp(0.0, 1.0));
                for _ in 0..n.round() as usize {
                    let s = self.spread();
                    self.add(P {
                        pos: at + Vec3::new(s.x * 2.5, 0.0, s.z * 1.5),
                        vel: Vec3::new(s.x * 5.0, -3.0 - 5.0 * self.rand(), s.z * 5.0),
                        keep: 0.35,
                        gravity: 2.0,
                        age: 0.0,
                        life: 0.7 + 0.5 * self.rand(),
                        size: [0.34, 0.08],
                        color: [1.0, 0.93, 0.68],
                        alpha: 0.95,
                        uv: if self.rand() < 0.5 { atlas::STAR } else { atlas::GLITTER },
                        add: true,
                        shape: Shape::Card,
                    });
                }
            }
            Burst::Lift { at } => {
                for _ in 0..22 {
                    let s = self.spread();
                    self.add(P {
                        pos: at + Vec3::new(s.x * 3.0, s.y, s.z * 3.0),
                        vel: Vec3::new(s.x * 7.0, -2.0 - 7.0 * self.rand(), s.z * 7.0),
                        keep: 0.3,
                        gravity: 1.0,
                        age: 0.0,
                        life: 0.8 + 0.6 * self.rand(),
                        size: [0.4, 0.1],
                        color: [1.0, 0.95, 0.75],
                        alpha: 1.0,
                        uv: atlas::GLITTER,
                        add: true,
                        shape: Shape::Card,
                    });
                }
            }
            Burst::Boost { at, back } => {
                let back = back.normalize_or(Vec3::Z);
                for _ in 0..16 {
                    let s = self.spread();
                    self.add(P {
                        pos: at + s * 1.5,
                        vel: back * (14.0 + 14.0 * self.rand()) + s * 3.0,
                        keep: 0.25,
                        gravity: 0.0,
                        age: 0.0,
                        life: 0.5,
                        size: [4.0, 0.0],
                        color: [0.95, 0.98, 1.0],
                        alpha: 0.7,
                        uv: atlas::GLOW,
                        add: true,
                        shape: Shape::Streak { dir: back, width: 0.16 },
                    });
                }
            }
        }
    }

    /// What goes on all the time while the kid flies.
    fn flight(&mut self, m: &Motion, dt: f32, joints: &HashMap<String, Vec3>) {
        let speed = m.vel.length();
        let fast = (speed / CRUISE).clamp(0.0, 1.6);
        if !m.flying || speed < 8.0 {
            self.owed[..5].fill(0.0);
            return;
        }
        let dir = m.vel / speed;
        let light = 0.35 + 0.65 * m.light.clamp(0.0, 1.0);
        // Streaks of air that rush by: they stand still in the air, so the kid goes past them.
        self.owed[0] += dt * 70.0 * fast * fast;
        while self.owed[0] >= 1.0 {
            self.owed[0] -= 1.0;
            let (side, up) = (dir.cross(Vec3::Y).normalize_or(Vec3::X), dir.cross(dir.cross(Vec3::Y)).normalize_or(Vec3::Y));
            let (a, r) = (self.rand() * std::f32::consts::TAU, 5.0 + 17.0 * self.rand());
            let ahead = dir * (4.0 + 26.0 * self.rand());
            let pos = m.at + ahead + side * a.cos() * r + up * a.sin() * r * 0.8;
            let len = 5.0 + 9.0 * fast.min(1.2) * self.rand();
            self.add(P {
                pos,
                vel: Vec3::ZERO,
                keep: 1.0,
                gravity: 0.0,
                age: 0.0,
                life: 0.22 + 0.22 * self.rand(),
                size: [len, len],
                color: [0.92, 0.96, 1.0],
                alpha: 0.30 + 0.18 * fast.min(1.2),
                uv: atlas::GLOW,
                add: true,
                shape: Shape::Streak { dir, width: 0.10 + 0.07 * self.rand() },
            });
        }
        // Trails of light off the tips of the cape.
        let tips = ["L_WingBTip", "R_WingBTip", "M_capBTip", "M_WingBTip"];
        let found: Vec<Vec3> = tips.iter().filter_map(|n| joints.get(*n).copied()).collect();
        let at: Vec<Vec3> = if found.is_empty() { vec![m.at - dir * 3.0 + Vec3::Y * 2.0] } else { found };
        self.owed[1] += dt * 46.0 * fast * light;
        while self.owed[1] >= 1.0 {
            self.owed[1] -= 1.0;
            for &tip in &at {
                let s = self.spread();
                self.add(P {
                    pos: tip + s * 0.25,
                    vel: s * 0.6 - dir * 1.5,
                    keep: 0.5,
                    gravity: 0.3,
                    age: 0.0,
                    life: 0.55 + 0.3 * self.rand(),
                    size: [0.52, 0.06],
                    color: [1.0, 0.92, 0.66],
                    alpha: 0.55 * light,
                    uv: atlas::GLOW,
                    add: true,
                    shape: Shape::Card,
                });
            }
        }
        // Smoke behind the feet when it goes fast, in a dive or a boost.
        let push = if m.diving || m.boosting { 1.0 } else { ((speed - 0.7 * CRUISE) / (0.4 * CRUISE)).clamp(0.0, 1.0) };
        self.owed[2] += dt * 22.0 * push;
        while self.owed[2] >= 1.0 {
            self.owed[2] -= 1.0;
            let from = [joints.get("L_foot"), joints.get("R_foot")].into_iter().flatten().copied().next().unwrap_or(m.at - Vec3::Y * 6.0);
            let s = self.spread();
            self.add(P {
                pos: from + s * 0.5,
                vel: -dir * 2.0 + s * 1.2,
                keep: 0.45,
                gravity: -0.15,
                age: 0.0,
                life: 1.1 + 0.5 * self.rand(),
                size: [1.0, 3.4],
                color: [0.88, 0.93, 1.0],
                alpha: 0.34,
                uv: atlas::GLOW,
                add: false,
                shape: Shape::Card,
            });
        }
        // Specks of light that hang in the air round the kid.
        self.owed[3] += dt * 28.0 * fast;
        while self.owed[3] >= 1.0 {
            self.owed[3] -= 1.0;
            let s = self.spread() * 17.0;
            self.add(P {
                pos: m.at + s + dir * 6.0,
                vel: self.spread() * 0.6,
                keep: 0.8,
                gravity: 0.0,
                age: 0.0,
                life: 0.9 + 0.8 * self.rand(),
                size: [0.16, 0.05],
                color: [1.0, 0.97, 0.85],
                alpha: 0.8,
                uv: atlas::DOT,
                add: true,
                shape: Shape::Card,
            });
        }
    }

    /// What goes on while the kid slides: a pale glow on the ground under it that spreads as it
    /// passes, a ring now and then, flecks of ice thrown out behind the feet and a dotted line of
    /// them left on the ground. Off the ice the glow is warm, as the dust is.
    fn slide(&mut self, m: &Motion, dt: f32, joints: &HashMap<String, Vec3>) {
        let speed = Vec3::new(m.vel.x, 0.0, m.vel.z).length();
        if !m.sliding || m.flying || speed < 3.0 {
            self.owed[5..].fill(0.0);
            return;
        }
        let dir = Vec3::new(m.vel.x, 0.0, m.vel.z) / speed;
        let pace = (speed / 34.0).clamp(0.15, 1.6);
        let feet = [joints.get("L_foot"), joints.get("R_foot")].into_iter().flatten().copied().next();
        let at = Vec3::new(m.at.x, m.at.y - 7.0, m.at.z);
        let ground = feet.map_or(at.y, |f| f.y.min(at.y + 0.5)) + 0.12;
        let icy = m.on == Surface::Ice;
        let tint = if icy { [0.88, 0.95, 1.0] } else { [1.0, 0.82, 0.62] };
        // The glow: a disc a little wider than the kid, as bright as the cape's light.
        self.owed[5] += dt * 24.0;
        while self.owed[5] >= 1.0 {
            self.owed[5] -= 1.0;
            self.add(P {
                pos: Vec3::new(at.x, ground, at.z) - dir * 0.8,
                vel: Vec3::ZERO,
                keep: 1.0,
                gravity: 0.0,
                age: 0.0,
                life: 0.42,
                size: [4.4, 6.6],
                color: tint,
                alpha: 0.30 * (0.5 + 0.5 * pace.min(1.0)),
                uv: atlas::GLOW,
                add: true,
                shape: Shape::Flat,
            });
        }
        // Rings of frost spreading out from where the kid has been, a few a second.
        self.owed[6] += dt * 3.5;
        while self.owed[6] >= 1.0 {
            self.owed[6] -= 1.0;
            self.add(P {
                pos: Vec3::new(at.x, ground, at.z) - dir * 1.5,
                vel: Vec3::ZERO,
                keep: 1.0,
                gravity: 0.0,
                age: 0.0,
                life: 0.9,
                size: [3.0, 10.0],
                color: [0.85, 0.94, 1.0],
                alpha: if icy { 0.34 } else { 0.12 },
                uv: atlas::RING,
                add: true,
                shape: Shape::Flat,
            });
        }
        // Flecks flung back and a trail of dots left lying where they came down.
        self.owed[7] += dt * 38.0 * pace;
        while self.owed[7] >= 1.0 {
            self.owed[7] -= 1.0;
            let s = self.spread();
            let side = dir.cross(Vec3::Y);
            let from = Vec3::new(at.x, ground + 0.3, at.z) + side * s.x * 1.6;
            let lies = self.rand() < 0.5;
            if lies {
                self.add(P {
                    pos: from - dir * (0.5 + 2.0 * self.rand()),
                    vel: Vec3::ZERO,
                    keep: 1.0,
                    gravity: 0.0,
                    age: 0.0,
                    life: 0.8 + 0.5 * self.rand(),
                    size: [0.34, 0.22],
                    color: [1.0, 0.98, 0.94],
                    alpha: 0.85,
                    uv: atlas::DOT,
                    add: true,
                    shape: Shape::Card,
                });
            } else {
                self.add(P {
                    pos: from,
                    vel: -dir * (4.0 + 7.0 * self.rand()) * pace + Vec3::new(s.x * 1.5, 2.0 + 3.0 * self.rand(), s.z * 1.5),
                    keep: 0.35,
                    gravity: 10.0,
                    age: 0.0,
                    life: 0.35 + 0.25 * self.rand(),
                    size: [1.3, 0.2],
                    color: [0.96, 0.99, 1.0],
                    alpha: 0.8,
                    uv: atlas::GLOW,
                    add: true,
                    shape: Shape::Streak { dir: -dir, width: 0.07 },
                });
            }
        }
    }

    /// Moves what is in the air and makes this frame's quads: faded ones first, then bright
    /// ones. `joints` are the posed joints of the kid, by name.
    #[allow(clippy::type_complexity)]
    pub fn build(&mut self, time: f32, eye: Vec3, right: Vec3, up: Vec3, joints: &HashMap<String, Vec3>) -> (Vec<ParticleVertexGpu>, Vec<u32>, Vec<ParticleVertexGpu>, Vec<u32>) {
        let dt = match self.last {
            Some(t) => (time - t).clamp(0.0, MOST_STEP),
            None => 0.016,
        };
        self.last = Some(time);
        for p in &mut self.parts {
            p.age += dt;
            p.vel.y -= p.gravity * dt;
            p.vel *= p.keep.powf(dt);
            p.pos += p.vel * dt;
        }
        self.parts.retain(|p| p.age < p.life);
        for b in std::mem::take(&mut self.bursts) {
            self.burst(b);
        }
        if let Some(m) = self.motion {
            self.flight(&m, dt, joints);
            self.slide(&m, dt, joints);
        }
        let (mut av, mut ai, mut xv, mut xi) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for p in &self.parts {
            let t = (p.age / p.life.max(1e-3)).clamp(0.0, 1.0);
            // In quickly, out slowly.
            let fade = if t < 0.12 { t / 0.12 } else { (1.0 - (t - 0.12) / 0.88).powf(1.4) };
            let size = p.size[0] + (p.size[1] - p.size[0]) * t;
            let colour = [p.color[0], p.color[1], p.color[2], (p.alpha * fade).clamp(0.0, 1.0)];
            let (v, i) = if p.add { (&mut xv, &mut xi) } else { (&mut av, &mut ai) };
            match p.shape {
                Shape::Card => quad(v, i, p.pos, right * size, up * size, p.uv, colour),
                Shape::Flat => quad(v, i, p.pos, Vec3::X * size, Vec3::Z * size, p.uv, colour),
                Shape::Streak { dir, width } => {
                    // Long along its direction, a hair wide across the view.
                    let across = dir.cross(p.pos - eye).normalize_or(right) * width;
                    let along = dir * (size * 0.5);
                    quad(v, i, p.pos, across, along, p.uv, colour);
                }
            }
        }
        (av, ai, xv, xi)
    }
}

/// A quad about `c`, `r` to the right and `u` up from it, to the edges.
fn quad(verts: &mut Vec<ParticleVertexGpu>, indices: &mut Vec<u32>, c: Vec3, r: Vec3, u: Vec3, uv: [f32; 4], color: [f32; 4]) {
    let base = verts.len() as u32;
    verts.extend_from_slice(&[
        ParticleVertexGpu { pos: (c - r + u).to_array(), uv: [uv[0], uv[1]], color },
        ParticleVertexGpu { pos: (c + r + u).to_array(), uv: [uv[2], uv[1]], color },
        ParticleVertexGpu { pos: (c + r - u).to_array(), uv: [uv[2], uv[3]], color },
        ParticleVertexGpu { pos: (c - r - u).to_array(), uv: [uv[0], uv[3]], color },
    ]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(fx: &mut MoveFx, secs: f32, joints: &HashMap<String, Vec3>) -> (usize, usize) {
        let mut at = 1.0;
        let mut out = (0, 0);
        for _ in 0..(secs * 60.0) as usize {
            at += 1.0 / 60.0;
            let (a, _, x, _) = fx.build(at, Vec3::new(0.0, 8.0, 40.0), Vec3::X, Vec3::Y, joints);
            out = (a.len() / 4, x.len() / 4);
        }
        out
    }

    #[test]
    fn ground_decides_the_dust() {
        let count = |on| {
            let mut fx = MoveFx::default();
            fx.set(None, &[Burst::Foot { at: Vec3::ZERO, run: true, strength: 0.8, on }]);
            fx.build(1.0, Vec3::Z * 30.0, Vec3::X, Vec3::Y, &HashMap::new());
            fx.count()
        };
        assert!(count(Surface::Sand) > count(Surface::Tile) * 2, "sand {} tile {}", count(Surface::Sand), count(Surface::Tile));
        assert!(count(Surface::Snow) > count(Surface::Rock), "snow has glints on top of dust");
        assert!(count(Surface::Water) > count(Surface::Metal), "water throws drops");
    }

    #[test]
    fn a_slide_glows_and_throws_ice_and_a_stopped_kid_leaves_none() {
        let slide = |speed: f32, on: Surface| {
            let mut fx = MoveFx::default();
            let mut seen = 0;
            let mut warm = 0;
            for i in 0..90 {
                let at = Vec3::new(0.0, 7.0, -speed * i as f32 / 60.0);
                fx.set(Some(Motion { at, vel: Vec3::new(0.0, 0.0, -speed), sliding: speed > 0.0, on, ..Default::default() }), &[]);
                fx.build(1.0 + i as f32 / 60.0, Vec3::new(0.0, 8.0, 40.0), Vec3::X, Vec3::Y, &HashMap::new());
                seen = seen.max(fx.count());
                warm = fx.parts.iter().filter(|p| p.color[0] > p.color[2] + 0.1).count();
            }
            (seen, warm)
        };
        let (still, _) = slide(0.0, Surface::Ice);
        let (slow, _) = slide(10.0, Surface::Ice);
        let (fast, _) = slide(40.0, Surface::Ice);
        assert_eq!(still, 0);
        assert!(slow > 10 && fast > slow, "slow {slow} fast {fast}");
        // Off the ice the glow turns warm, as in the game.
        let (_, ice_warm) = slide(30.0, Surface::Ice);
        let (_, snow_warm) = slide(30.0, Surface::Snow);
        assert!(snow_warm > ice_warm, "snow {snow_warm} ice {ice_warm}");
        // The glow lies on the ground, under the kid's feet.
        let mut fx = MoveFx::default();
        fx.set(Some(Motion { at: Vec3::new(0.0, 7.0, 0.0), vel: Vec3::new(0.0, 0.0, -30.0), sliding: true, on: Surface::Ice, ..Default::default() }), &[]);
        for i in 0..30 {
            fx.build(1.0 + i as f32 / 60.0, Vec3::new(0.0, 8.0, 40.0), Vec3::X, Vec3::Y, &HashMap::new());
        }
        let flat = fx.parts.iter().filter(|p| matches!(p.shape, Shape::Flat)).count();
        assert!(flat > 3 && fx.parts.iter().filter(|p| matches!(p.shape, Shape::Flat)).all(|p| p.pos.y < 1.0), "{flat}");
    }

    #[test]
    fn a_hard_landing_makes_more_than_a_soft_one() {
        let count = |s| {
            let mut fx = MoveFx::default();
            fx.set(None, &[Burst::Land { at: Vec3::ZERO, strength: s, on: Surface::Earth }]);
            fx.build(1.0, Vec3::Z * 30.0, Vec3::X, Vec3::Y, &HashMap::new());
            fx.count()
        };
        assert!(count(1.0) > count(0.1), "{} {}", count(1.0), count(0.1));
    }

    #[test]
    fn flight_spawns_by_speed_and_nothing_on_the_ground() {
        let flying = |speed: f32, flying: bool| {
            let mut fx = MoveFx::default();
            fx.set(Some(Motion { at: Vec3::new(0.0, 40.0, 0.0), vel: Vec3::new(0.0, 0.0, -speed), flying, light: 1.0, ..Default::default() }), &[]);
            let mut seen = 0;
            for i in 0..90 {
                fx.set(Some(Motion { at: Vec3::new(0.0, 40.0, -speed * i as f32 / 60.0), vel: Vec3::new(0.0, 0.0, -speed), flying, light: 1.0, ..Default::default() }), &[]);
                fx.build(1.0 + i as f32 / 60.0, Vec3::Z * 30.0, Vec3::X, Vec3::Y, &HashMap::new());
                seen = seen.max(fx.count());
            }
            seen
        };
        assert_eq!(flying(60.0, false), 0);
        assert_eq!(flying(3.0, true), 0, "hovering has no streaks");
        let (slow, fast) = (flying(25.0, true), flying(88.0, true));
        assert!(slow > 5 && fast > slow, "slow {slow} fast {fast}");
    }

    #[test]
    fn the_pool_is_bounded_and_every_quad_is_sound() {
        let mut fx = MoveFx::default();
        let big = vec![Burst::Lift { at: Vec3::ZERO }; 60];
        for _ in 0..4 {
            fx.set(Some(Motion { at: Vec3::ZERO, vel: Vec3::new(0.0, -80.0, -80.0), flying: true, diving: true, boosting: true, light: 0.5, ..Default::default() }), &big);
            let (av, ai, xv, xi) = fx.build(1.0, Vec3::Z * 30.0, Vec3::X, Vec3::Y, &HashMap::new());
            assert!(fx.count() <= MOST);
            assert!(ai.iter().all(|&i| (i as usize) < av.len()) && xi.iter().all(|&i| (i as usize) < xv.len()));
            assert!(av.iter().chain(&xv).all(|v| v.pos.iter().chain(&v.color).chain(&v.uv).all(|c| c.is_finite())));
        }
    }

    #[test]
    fn particles_die_and_a_stopped_kid_leaves_none_behind() {
        let mut fx = MoveFx::default();
        fx.set(Some(Motion { at: Vec3::ZERO, vel: Vec3::new(0.0, 0.0, -60.0), flying: true, light: 1.0, ..Default::default() }), &[Burst::Boost { at: Vec3::ZERO, back: Vec3::Z }]);
        fx.build(1.0, Vec3::Z * 30.0, Vec3::X, Vec3::Y, &HashMap::new());
        assert!(fx.count() > 0);
        fx.set(None, &[]);
        let (a, x) = frames(&mut fx, 4.0, &HashMap::new());
        assert_eq!((a, x, fx.count()), (0, 0, 0));
    }

    #[test]
    fn trails_come_off_the_cape_when_it_is_found() {
        let mut joints = HashMap::new();
        joints.insert("L_WingBTip".to_owned(), Vec3::new(-5.0, 30.0, 4.0));
        joints.insert("R_WingBTip".to_owned(), Vec3::new(5.0, 30.0, 4.0));
        let mut fx = MoveFx::default();
        fx.set(Some(Motion { at: Vec3::new(0.0, 30.0, 0.0), vel: Vec3::new(0.0, 0.0, -55.0), flying: true, light: 1.0, ..Default::default() }), &[]);
        for i in 0..60 {
            fx.set(Some(Motion { at: Vec3::new(0.0, 30.0, 0.0), vel: Vec3::new(0.0, 0.0, -55.0), flying: true, light: 1.0, ..Default::default() }), &[]);
            fx.build(1.0 + i as f32 / 60.0, Vec3::Z * 30.0, Vec3::X, Vec3::Y, &joints);
        }
        let near_tip = fx.parts.iter().filter(|p| p.add && (p.pos.x.abs() - 5.0).abs() < 1.5 && p.size[0] > 0.3).count();
        assert!(near_tip > 10, "{near_tip}");
    }
}

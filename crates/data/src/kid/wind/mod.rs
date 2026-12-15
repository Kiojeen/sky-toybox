//! Wind on capes, hair and loose cloth, layered the way Sky does it.
//!
//! Sky ships the motion as additive clips in `CharKidAnimAdd.animpack` (rest pose = identity):
//! `capeWaveM`, a neutral flutter of every cape bone (`*Wing*` and `*cap*`), and
//! `capeWaveF/B/L/R`, the same flutter with the cape blown back, forward, to the kid's left and
//! right. `hairWaveM/F/B/L/R` do the same for hair and `capeStormAdd` is stacked on top in storms.
//! Each is a 6-key loop played at 0.2x of the pack's 30 fps (a 1 s cycle). The tips swing about
//! three times further than the roots and a key behind them, so the wave runs down the chain.
//! The offsets are applied in the parent's frame (`rot = add * rot`, position unchanged): that is
//! the only order where all five clips lean the cape the way their names say.
//!
//! Here the directional clips are blended by the wind the kid feels, the ambient wind (fixed in
//! the world, so it turns with the kid) plus the air the kid's own movement pushes through
//! (a spring per worn part, so the cape trails, overshoots and settles). Bones the game clips do
//! not cover (outfit-specific cloth) get a procedural chain wave with the same character.
//!
//! Everything periodic shares one loop period: the flutter runs a whole number of cycles per loop
//! and the gust envelope and direction wobble are sums of sines at whole multiples of
//! `1 / period`, so a pose at `t` and `t + period` is the same and GIFs loop seamlessly.

mod layers;
mod runtime;
mod spring;

use crate::game::mesh::Bone;
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, RwLock};
pub use layers::{WindLayers, install_layers, installed_layers};
use layers::{BoneLayer, Group};
pub use runtime::{CaptureFit, WindRuntime, fit_capture};
pub use spring::{LeanSpring, PartSprings};

/// Pack holding Sky's additive layers.
const ADD_PACK: &str = "CharKidAnimAdd";
/// Wind blows toward world +Z rotated by this much, unless the user picks another heading.
pub const DEFAULT_DIRECTION_DEG: f32 = 35.0;

/// How the air moves, after the places in Sky that feel that way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindPreset {
    /// Still air: a slow sway, as on Isle of Dawn's sheltered paths.
    Calm,
    /// A steady breeze, as in Daylight Prairie.
    #[default]
    Breeze,
    /// Strong, gusty wind, as on Valley of Triumph's slopes.
    Windy,
    /// Golden Wasteland / Eye of Eden: the cape streams and snaps.
    Storm,
}

impl WindPreset {
    pub const ALL: [WindPreset; 4] = [Self::Calm, Self::Breeze, Self::Windy, Self::Storm];

    pub fn label(self) -> &'static str {
        match self {
            Self::Calm => "Calm",
            Self::Breeze => "Breeze",
            Self::Windy => "Windy",
            Self::Storm => "Storm",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Calm => "Barely moving air, a slow sway (Isle of Dawn)",
            Self::Breeze => "A steady breeze (Daylight Prairie)",
            Self::Windy => "Strong gusts (Valley of Triumph)",
            Self::Storm => "The cape streams and snaps (Golden Wasteland, Eye of Eden)",
        }
    }

    /// Default overall strength (the Strength slider's value for this preset).
    pub fn strength(self) -> f32 {
        match self {
            Self::Calm => 0.45,
            Self::Breeze => 1.0,
            Self::Windy => 1.5,
            Self::Storm => 2.1,
        }
    }

    /// Default gustiness, 0 = steady, 1 = strong gusts.
    pub fn gustiness(self) -> f32 {
        match self {
            Self::Calm => 0.25,
            Self::Breeze => 0.45,
            Self::Windy => 0.7,
            Self::Storm => 0.9,
        }
    }

    /// Seconds per loop at speed 1.
    fn period(self) -> f32 {
        match self {
            Self::Calm => 10.0,
            Self::Breeze => 8.0,
            Self::Windy => 6.0,
            Self::Storm => 4.0,
        }
    }

    /// Flutter cycles per loop. Sky's clips run 1 cycle a second; calm air is slower, storms faster.
    fn cycles(self) -> u32 {
        match self {
            Self::Calm => 6,
            Self::Breeze => 7,
            Self::Windy => 7,
            Self::Storm => 6,
        }
    }

    /// How far the directional clips take over from the neutral flutter (0..1).
    fn lean(self) -> f32 {
        match self {
            Self::Calm => 0.15,
            Self::Breeze => 0.4,
            Self::Windy => 0.65,
            Self::Storm => 0.9,
        }
    }

    /// Weight of `capeStormAdd`.
    fn storm(self) -> f32 {
        match self {
            Self::Calm | Self::Breeze => 0.0,
            Self::Windy => 0.3,
            Self::Storm => 1.0,
        }
    }

    /// The preset nearest a bare strength, for scenes saved before presets existed.
    pub fn nearest(strength: f32) -> Self {
        if strength < 0.7 {
            Self::Calm
        } else if strength < 1.25 {
            Self::Breeze
        } else if strength < 1.8 {
            Self::Windy
        } else {
            Self::Storm
        }
    }
}

/// The wind the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindSettings {
    pub enabled: bool,
    pub preset: WindPreset,
    /// Overall strength; the preset sets it and the slider fine-tunes it.
    pub strength: f32,
    /// 0 = steady air, 1 = strong gusts.
    pub gustiness: f32,
    /// World heading the air moves toward, in degrees: 0 = +Z, 90 = +X.
    pub direction_deg: f32,
    /// Loop pace: 2 halves the loop period.
    pub speed: f32,
}

impl Default for WindSettings {
    fn default() -> Self {
        let p = WindPreset::default();
        Self {
            enabled: true,
            preset: p,
            strength: p.strength(),
            gustiness: p.gustiness(),
            direction_deg: DEFAULT_DIRECTION_DEG,
            speed: 1.0,
        }
    }
}

impl WindSettings {
    /// Switch to `preset` with its own strength and gustiness.
    pub fn set_preset(&mut self, preset: WindPreset) {
        self.preset = preset;
        self.strength = preset.strength();
        self.gustiness = preset.gustiness();
    }

    /// Seconds after which the wind repeats exactly.
    pub fn loop_period(&self) -> f32 {
        WindParams::from_settings(self).period
    }

    /// The evaluated parameters with the user's values and no fading.
    pub fn params(&self) -> WindParams {
        WindParams::from_settings(self)
    }
}

/// Everything the wind needs at one moment, already eased.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindParams {
    /// Overall amplitude, 0 = still. Includes the on/off fade.
    pub strength: f32,
    pub gustiness: f32,
    /// World heading the air moves toward, radians (0 = +Z, π/2 = +X).
    pub direction: f32,
    /// Seconds per loop.
    pub period: f32,
    /// Flutter cycles per loop.
    pub cycles: u32,
    /// Share of the directional clips (0..1).
    pub lean: f32,
    /// Weight of the storm layer.
    pub storm: f32,
}

impl WindParams {
    pub fn from_settings(s: &WindSettings) -> Self {
        let p = s.preset;
        Self {
            strength: s.strength.clamp(0.0, 3.0),
            gustiness: s.gustiness.clamp(0.0, 1.0),
            direction: s.direction_deg.to_radians(),
            period: p.period() / s.speed.clamp(0.25, 4.0),
            cycles: p.cycles(),
            lean: p.lean(),
            storm: p.storm(),
        }
    }

    /// A bare strength and pace (old callers): the nearest preset's character.
    pub fn from_strength(strength: f32, speed: f32) -> Self {
        let preset = WindPreset::nearest(strength);
        Self::from_settings(&WindSettings {
            enabled: true,
            preset,
            strength,
            gustiness: preset.gustiness(),
            direction_deg: DEFAULT_DIRECTION_DEG,
            speed,
        })
    }

    /// The same wind looping every `period` seconds, keeping the flutter rate about the same.
    pub fn with_period(mut self, period: f32) -> Self {
        let period = period.max(0.05);
        let rate = self.cycles as f32 / self.period.max(1e-3);
        self.cycles = ((rate * period).round() as u32).max(1);
        self.period = period;
        self
    }
}

/// The wind for one rendered frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindFrame {
    pub params: WindParams,
    /// Parameters being faded out after a preset change, and how much of them is left (1 → 0).
    pub fading: Option<(WindParams, f32)>,
    /// The kid's world yaw, radians, so the wind stays fixed in the world as the kid turns.
    pub avatar_yaw: f32,
    /// The kid's own velocity in model space (units / s), from walking, flying or dragging.
    pub avatar_velocity: Vec3,
    /// Turn rate about +Y, radians / s.
    pub avatar_yaw_rate: f32,
    /// Rendered for a capture: its springs are kept apart from the live viewport's.
    pub capture: bool,
    /// Which kid: each has its own springs, even when two wear the same cape.
    pub kid: u64,
}

impl WindFrame {
    pub fn still(params: WindParams) -> Self {
        Self {
            params,
            fading: None,
            avatar_yaw: 0.0,
            avatar_velocity: Vec3::ZERO,
            avatar_yaw_rate: 0.0,
            capture: false,
            kid: 0,
        }
    }
}

// Sky's additive layers

/// Where in its loop the wind is at `t`, in [0, 1).
fn loop_phase(t: f32, period: f32) -> f32 {
    ((t as f64) / (period.max(1e-3) as f64)).rem_euclid(1.0) as f32
}

/// Gust envelope over one loop: a multiplier around 1 that rises quickly and dies away slowly,
/// built from the first harmonics of the loop so it repeats exactly.
pub fn gust_envelope(theta: f32, gustiness: f32) -> f32 {
    let w = TAU * theta;
    // A soft reversed sawtooth (fast rise, slow fall) plus an off-beat lull.
    let g = -(w.sin() - 0.42 * (2.0 * w + 0.35).sin() + 0.2 * (3.0 * w + 0.7).sin()) / 1.25
        + 0.16 * (5.0 * w + 1.9).sin();
    (1.0 + 0.55 * gustiness.clamp(0.0, 1.0) * g).max(0.2)
}

/// Flutter phase in cycles: `cycles` per loop, hurrying a little through the gusts.
fn flutter_phase(theta: f32, cycles: u32, gustiness: f32) -> f32 {
    cycles as f32 * theta + 0.12 * gustiness * (TAU * theta + 0.4).sin()
}

/// The wind heading wanders a little with the gusts.
fn heading(theta: f32, p: &WindParams) -> f32 {
    let w = TAU * theta;
    p.direction + p.gustiness * (0.2 * (w + 2.0).sin() + 0.08 * (2.0 * w + 0.3).sin())
}

/// Periodic Catmull-Rom through quaternion keys at `phase` cycles (C1 across keys and the wrap).
fn sample_loop(keys: &[Quat], phase: f32) -> Quat {
    let n = keys.len();
    if n == 0 {
        return Quat::IDENTITY;
    }
    if n == 1 {
        return keys[0];
    }
    let u = phase.rem_euclid(1.0) * n as f32;
    let i = (u.floor() as usize).min(n - 1);
    let f = u - i as f32;
    let at = |k: isize| keys[(i as isize + k).rem_euclid(n as isize) as usize];
    let p1 = Vec4::from(at(0));
    let align = |q: Quat| {
        let v = Vec4::from(q);
        if v.dot(p1) < 0.0 { -v } else { v }
};
    let (p0, p2, p3) = (align(at(-1)), align(at(1)), align(at(2)));
    let f2 = f * f;
    let f3 = f2 * f;
    let v = 0.5
        * ((2.0 * p1)
            + (p2 - p0) * f
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * f2
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * f3);
    Quat::from_vec4(v).normalize()
}

/// `q`'s rotation scaled by `s` (angle × s, same axis).
fn scale_rot(q: Quat, s: f32) -> Quat {
    let q = if q.w < 0.0 { -q } else { q };
    let (axis, angle) = q.to_axis_angle();
    if angle.abs() < 1e-7 || !axis.is_finite() {
        return Quat::IDENTITY;
    }
    Quat::from_axis_angle(axis, angle * s)
}

/// `q` with its angle limited to `max` radians.
fn clamp_rot(q: Quat, max: f32) -> Quat {
    let q = if q.w < 0.0 { -q } else { q };
    let (axis, angle) = q.to_axis_angle();
    if angle <= max || !axis.is_finite() {
        q
    } else {
        Quat::from_axis_angle(axis, max)
    }
}

/// Weighted normalized blend of rotations (all close to each other).
fn blend(items: &[(Quat, f32)]) -> Quat {
    let Some(&(first, _)) = items.first() else {
        return Quat::IDENTITY;
};
    let r = Vec4::from(first);
    let mut acc = Vec4::ZERO;
    for &(q, w) in items {
        let v = Vec4::from(q);
        acc += if v.dot(r) < 0.0 { -v } else { v } * w;
    }
    if acc.length_squared() < 1e-12 {
        return Quat::IDENTITY;
    }
    Quat::from_vec4(acc).normalize()
}

/// Above 1 the amplitude grows more slowly, so storms stay readable.
fn soft_amp(a: f32) -> f32 {
    if a <= 1.0 { a.max(0.0) } else { 1.0 + (a - 1.0) * 0.7 }
}

// Per-moment wind state

/// The wind as one worn part feels it at one moment.
#[derive(Clone, Copy, Debug)]
struct Felt {
    /// Flutter phase in cycles.
    psi: f32,
    /// Overall amplitude per group (cape, hair).
    amp: [f32; 2],
    /// Lean vector per group in the kid's frame (XZ): direction the cloth is pushed and how much
    /// of the directional clips to use.
    lean: [Vec3; 2],
    storm: f32,
}

fn felt(p: &WindParams, t: f32, avatar_yaw: f32, trail: [Vec3; 2]) -> Felt {
    let theta = loop_phase(t, p.period);
    let gust = gust_envelope(theta, p.gustiness);
    let psi = flutter_phase(theta, p.cycles, p.gustiness);
    let a = heading(theta, p) - avatar_yaw;
    // World heading → kid frame: rotate by -yaw about +Y.
    let d = Vec3::new(a.sin(), 0.0, a.cos());
    let ambient = d * (p.lean * gust.min(1.6));
    let s = p.strength * gust;
    let mut amp = [0.0; 2];
    let mut lean = [Vec3::ZERO; 2];
    for g in 0..2 {
        let tr = trail[g];
        // The kid's own movement adds lean and flutter even in still air.
        amp[g] = s + 0.6 * tr.length();
        let mix = (p.strength / 0.35).min(1.0);
        lean[g] = ambient * mix + tr;
    }
    Felt {
        psi,
        amp,
        lean,
        storm: p.storm * (p.strength / 2.0).min(1.25) * gust,
    }
}

/// Directional clip weights for a lean vector: (neutral, [back, forward, left, right]).
fn lean_weights(lean: Vec3) -> (f32, [f32; 4]) {
    let m = Vec3::new(lean.x, 0.0, lean.z);
    let len = m.length();
    if len < 1e-5 {
        return (1.0, [0.0; 4]);
    }
    let d = m / len;
    let raw = [d.z.max(0.0), (-d.z).max(0.0), (-d.x).max(0.0), d.x.max(0.0)];
    let sum: f32 = raw.iter().sum::<f32>().max(1e-6);
    let share = len.min(1.0);
    (1.0 - share, raw.map(|w| w / sum * share))
}

/// The game layers' rotation offset for one bone.
fn layer_offset(layer: &BoneLayer, f: &Felt) -> Quat {
    let g = match layer.group {
        Group::Cape => 0,
        Group::Hair => 1,
};
    let (wm, wd) = lean_weights(f.lean[g]);
    let mut items = vec![(sample_loop(&layer.m, f.psi), wm)];
    for (k, keys) in layer.dirs.iter().enumerate() {
        if wd[k] > 1e-4 {
            items.push((sample_loop(keys, f.psi), wd[k]));
        }
    }
    let hair_soft = if layer.group == Group::Hair { 0.75 } else { 1.0 };
    let mut q = scale_rot(blend(&items), soft_amp(f.amp[g]) * hair_soft);
    if let Some(storm) = &layer.storm
        && f.storm > 1e-4
    {
        q = scale_rot(sample_loop(storm, f.psi + 0.13), f.storm) * q;
    }
    q
}

/// How far a bone may be turned by the wind, so capes and hair do not fold into the body.
fn max_angle(name: &str) -> f32 {
    let l = name.to_ascii_lowercase();
    let tip = l.contains("tip") || l.ends_with("end");
    let hair = l.contains("hair");
    let deg = match (hair, tip) {
        (true, true) => 42.0,
        (true, false) => 28.0,
        (false, true) => 62.0,
        (false, false) => 38.0,
};
    (deg as f32).to_radians()
}

/// How strongly a bone the game clips do not cover reacts, and where it sits along its chain
/// (0 = root, 1 = tip).
pub fn breeze_bone_weight(name: &str) -> Option<(f32, f32)> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("aux") || lower == "m_haircenter" || lower == "m_chestwing" {
        return None;
    }
    let tip = lower.contains("tip") || lower.ends_with("end");
    let mid = lower.contains("mid");
    let chain = if tip {
        1.0
    } else if mid {
        0.55
    } else {
        0.2
};
    if lower.contains("wing") || lower.contains("cap") {
        return Some((1.0, chain));
    }
    if lower.contains("hair") {
        return Some((0.65, chain));
    }
    if ["skirt", "cloth", "tail", "scarf", "ribbon", "sleeve", "robe", "cape", "flag", "tassel"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some((0.85, chain));
    }
    None
}

/// Procedural chain wave (model-space rotation about the bone's own pivot) for bones the game
/// clips do not cover: a downwind lean plus a flutter that lags and grows toward the tip.
fn procedural_offset(weight: f32, chain: f32, along: Vec3, f: &Felt, group: usize) -> Quat {
    let lean = f.lean[group];
    let len = lean.length();
    let d = if len > 1e-5 { lean / len } else { Vec3::Z };
    let mut bend = along.cross(d);
    if bend.length_squared() < 1e-6 {
        bend = along.cross(Vec3::X);
    }
    if bend.length_squared() < 1e-6 {
        return Quat::IDENTITY;
    }
    let bend = bend.normalize();
    let side = along.cross(bend).normalize_or_zero();
    let amp = soft_amp(f.amp[group]) * weight;
    let reach = 0.35 + 0.65 * chain;
    let lag = 0.18 * chain;
    let wave = (TAU * (f.psi - lag)).sin() + 0.3 * (TAU * (2.0 * f.psi - 2.0 * lag) + 0.9).sin();
    let sway = (TAU * (f.psi - lag) + 1.4).sin();
    let lean_angle = amp * len.min(1.2) * 0.3 * reach;
    let flutter = amp * 0.16 * reach * wave;
    let lateral = amp * 0.07 * reach * sway;
    let mut q = Quat::from_axis_angle(bend, lean_angle + flutter);
    if side.length_squared() > 0.5 {
        q = Quat::from_axis_angle(side, lateral) * q;
    }
    q
}

/// Parent-first visiting order.
fn parent_first(bones: &[Bone], n: usize) -> Vec<usize> {
    let depth = |mut i: usize| {
        let mut d = 0;
        while let Some(p) = bones[i].parent.filter(|&p| p < n && d < n) {
            i = p;
            d += 1;
        }
        d
};
    let mut order: Vec<usize> = (0..n).collect();
    if (0..n).all(|i| bones[i].parent.is_none_or(|p| p < i)) {
        return order;
    }
    order.sort_by_key(|&i| depth(i));
    order
}

/// Rebuild world matrices with parent-space rotation offsets (`rot = add * rot`).
fn apply_offsets(bones: &[Bone], posed_world: &mut [Mat4], offsets: &[Option<Quat>]) {
    let n = offsets.len();
    let orig = posed_world[..n].to_vec();
    let mut moved = vec![false; n];
    for i in parent_first(bones, n) {
        let parent = bones[i].parent.filter(|&p| p < n);
        let parent_moved = parent.is_some_and(|p| moved[p]);
        if offsets[i].is_none() && !parent_moved {
            continue;
        }
        let local = match parent {
            Some(p) => orig[p].inverse() * orig[i],
            None => orig[i],
};
        let local = match offsets[i] {
            Some(q) => {
                let (s, r, t) = local.to_scale_rotation_translation();
                Mat4::from_scale_rotation_translation(s, (q * r).normalize(), t)
            }
            None => local,
};
        posed_world[i] = match parent {
            Some(p) => posed_world[p] * local,
            None => local,
};
        moved[i] = true;
    }
}

/// Rotation offsets for every bone the wind moves, for one set of parameters.
fn offsets_for(
    bones: &[Bone],
    posed_world: &[Mat4],
    layers: Option<&WindLayers>,
    f: &Felt,
) -> Vec<Option<Quat>> {
    let n = bones.len().min(posed_world.len());
    let rot = |m: &Mat4| m.to_scale_rotation_translation().1;
    (0..n)
        .map(|i| {
            let name = bones[i].name.as_str();
            if let Some(layer) = layers.and_then(|l| l.bones.get(name)) {
                return Some(clamp_rot(layer_offset(layer, f), max_angle(name)));
            }
            let (weight, chain) = breeze_bone_weight(name)?;
            let group = usize::from(name.to_ascii_lowercase().contains("hair"));
            let along = posed_world[i].y_axis.truncate().normalize_or_zero();
            if along == Vec3::ZERO {
                return None;
            }
            let q_model = procedural_offset(weight, chain, along, f, group);
            // Model-space turn about the bone's pivot → the same turn in the parent's frame.
            let pr = bones[i].parent.filter(|&p| p < n).map(|p| rot(&posed_world[p])).unwrap_or(Quat::IDENTITY);
            Some(clamp_rot(pr.inverse() * q_model * pr, max_angle(name)))
        })
        .collect()
}

/// Layer the wind on a posed skeleton (model space) and return skinning matrices.
///
/// `trail` is the lean the kid's own motion adds to the cape and hair groups (kid frame, from
/// [`PartSprings`]); pass zeros for still wind.
pub fn apply_wind(
    bones: &[Bone],
    posed_world: &mut [Mat4],
    time_sec: f32,
    frame: &WindFrame,
    layers: Option<&WindLayers>,
    trail: [Vec3; 2],
) -> Vec<Mat4> {
    let n = bones.len().min(posed_world.len());
    let any = frame.params.strength > 1e-5
        || trail.iter().any(|t| t.length_squared() > 1e-10)
        || frame.fading.is_some_and(|(p, w)| w > 1e-4 && p.strength > 1e-5);
    if n > 0 && any {
        let f = felt(&frame.params, time_sec, frame.avatar_yaw, trail);
        let mut offs = offsets_for(bones, posed_world, layers, &f);
        if let Some((old, w)) = frame.fading
            && w > 1e-4
        {
            let fo = felt(&old, time_sec, frame.avatar_yaw, trail);
            let old_offs = offsets_for(bones, posed_world, layers, &fo);
            let w = smoothstep(w.clamp(0.0, 1.0));
            for (a, b) in offs.iter_mut().zip(old_offs) {
                *a = match (*a, b) {
                    (Some(a), Some(b)) => Some(a.slerp(b, w)),
                    (a, b) => a.or(b),
};
            }
        }
        apply_offsets(bones, posed_world, &offs);
    }
    (0..n).map(|i| posed_world[i] * bones[i].inv_bind).collect()
}

fn smoothstep(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

// Secondary motion: the cape trails the kid

thread_local! {
    static FRAME: RefCell<Option<WindFrame>> = const { RefCell::new(None) };
    static SPRINGS: RefCell<HashMap<(u64, usize, bool), PartSprings>> = RefCell::new(HashMap::new());
}

/// Set the wind for the renders that follow on this thread (`None`: the renderer's own scalars).
pub fn set_frame(frame: Option<WindFrame>) {
    FRAME.with(|f| *f.borrow_mut() = frame);
}

pub fn current_frame() -> Option<WindFrame> {
    FRAME.with(|f| *f.borrow())
}

/// Forget every part's springs (a new scene, or the wind switched off).
pub fn reset_springs() {
    SPRINGS.with(|s| s.borrow_mut().clear());
}

/// Forget one kid's springs, so that its cape starts at rest.
pub fn rest_springs(kid: u64) {
    SPRINGS.with(|s| s.borrow_mut().retain(|k, _| k.0 != kid));
}

/// The renderer's entry point: the frame's wind when one is set, else a still wind from the bare
/// `strength`/`speed` scalars.
pub fn apply_ambient(bones: &[Bone], posed_world: &mut [Mat4], time_sec: f32, strength: f32, speed: f32) -> Vec<Mat4> {
    let layers = installed_layers();
    match current_frame() {
        Some(frame) => {
            let key = (frame.kid, bones.as_ptr() as usize, frame.capture);
            let trail = SPRINGS.with(|s| {
                let mut s = s.borrow_mut();
                if s.len() > 256 {
                    s.clear();
                }
                s.entry(key).or_default().update(bones, posed_world, time_sec, &frame)
            });
            apply_wind(bones, posed_world, time_sec, &frame, layers.as_deref(), trail)
        }
        None => {
            let frame = WindFrame::still(WindParams::from_strength(strength, speed));
            apply_wind(bones, posed_world, time_sec, &frame, layers.as_deref(), [Vec3::ZERO; 2])
        }
    }
}

// The studio's live wind: eased settings, fades and the kid's motion

#[cfg(test)]
mod tests;

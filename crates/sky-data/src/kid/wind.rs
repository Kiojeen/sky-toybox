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

use crate::game::mesh::Bone;
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::{Arc, RwLock};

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

// ---------------------------------------------------------------------------------------------
// Sky's additive layers

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Cape,
    Hair,
}

/// One bone's keys from every wind layer.
#[derive(Clone, Debug)]
struct BoneLayer {
    group: Group,
    /// Neutral flutter.
    m: Vec<Quat>,
    /// Blown back (+Z), forward (-Z), to the kid's left (-X) and right (+X).
    dirs: [Vec<Quat>; 4],
    storm: Option<Vec<Quat>>,
}

/// Sky's wind clips, by bone name.
#[derive(Clone, Debug, Default)]
pub struct WindLayers {
    bones: HashMap<String, BoneLayer>,
}

fn wind_group(name: &str) -> Option<Group> {
    let l = name.to_ascii_lowercase();
    if l.ends_with("aux") || l == "m_chestwing" || l == "m_haircenter" {
        return None;
    }
    if l.contains("wing") || l.contains("cap") {
        Some(Group::Cape)
    } else if l.contains("hair") {
        Some(Group::Hair)
    } else {
        None
    }
}

impl WindLayers {
    /// Read the wind clips from `CharKidAnimAdd`. `None` when the pack or its clips are missing.
    pub fn from_library(lib: &mut crate::kid::anim::AnimLibrary) -> Option<Self> {
        let mut clip = |name: &str| -> Option<HashMap<String, Vec<Quat>>> {
            Some(lib.clip_key_rotations(ADD_PACK, name)?.into_iter().collect())
        };
        let mut bones = HashMap::new();
        for (prefix, group) in [("cape", Group::Cape), ("hair", Group::Hair)] {
            let m = clip(&format!("{prefix}WaveM"))?;
            let f = clip(&format!("{prefix}WaveF"))?;
            let b = clip(&format!("{prefix}WaveB"))?;
            let l = clip(&format!("{prefix}WaveL"))?;
            let r = clip(&format!("{prefix}WaveR"))?;
            let storm = if group == Group::Cape { clip("capeStormAdd") } else { None };
            for (name, keys) in &m {
                if wind_group(name) != Some(group) {
                    continue;
                }
                let moves = keys.iter().any(|q| q.angle_between(Quat::IDENTITY) > 1e-3);
                let get = |c: &HashMap<String, Vec<Quat>>| c.get(name).cloned().filter(|k| !k.is_empty());
                let (Some(fk), Some(bk), Some(lk), Some(rk)) = (get(&f), get(&b), get(&l), get(&r)) else {
                    continue;
                };
                if !moves || keys.is_empty() {
                    continue;
                }
                let storm = storm.as_ref().and_then(get).filter(|k| k.iter().any(|q| q.angle_between(Quat::IDENTITY) > 1e-3));
                bones.insert(
                    name.clone(),
                    BoneLayer { group, m: keys.clone(), dirs: [fk, bk, lk, rk], storm },
                );
            }
        }
        (!bones.is_empty()).then_some(Self { bones })
    }

}

static LAYERS: RwLock<Option<Arc<WindLayers>>> = RwLock::new(None);

/// Make Sky's wind clips available to every render (static game data, loaded once).
pub fn install_layers(layers: Option<Arc<WindLayers>>) {
    if let Ok(mut g) = LAYERS.write() {
        *g = layers;
    }
}

pub fn installed_layers() -> Option<Arc<WindLayers>> {
    LAYERS.read().ok().and_then(|g| g.clone())
}

// ---------------------------------------------------------------------------------------------
// Periodic signals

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

// ---------------------------------------------------------------------------------------------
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

// ---------------------------------------------------------------------------------------------
// Secondary motion: the cape trails the kid

/// Spring that carries the lean the kid's own motion gives one group (cape or hair).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LeanSpring {
    pub x: Vec3,
    pub v: Vec3,
}

/// Natural frequency (Hz) and damping ratio of the trailing cape: a soft overshoot, then rest.
const SPRING_HZ: f32 = 1.2;
const SPRING_ZETA: f32 = 0.5;
/// Units/s of apparent wind that give a full directional lean (a run is about 12).
const TRAIL_PER_SPEED: f32 = 1.0 / 13.0;

impl LeanSpring {
    pub fn step(&mut self, target: Vec3, dt: f32) {
        let w = TAU * SPRING_HZ;
        let mut left = dt.clamp(0.0, 0.25);
        while left > 1e-6 {
            let h = left.min(1.0 / 120.0);
            let a = (target - self.x) * (w * w) - self.v * (2.0 * SPRING_ZETA * w);
            self.v += a * h;
            self.x += self.v * h;
            left -= h;
        }
        let len = self.x.length();
        if len > 1.6 {
            self.x *= 1.6 / len;
        }
    }
}

/// Springs of one worn part, fed by how its chest and head move.
#[derive(Clone, Debug, Default)]
pub struct PartSprings {
    last_t: Option<f32>,
    anchors: [Option<Mat4>; 2],
    pub springs: [LeanSpring; 2],
}

/// Where each group hangs, in its anchor's frame at rest: behind the chest and below the head.
const ANCHORS: [(&str, &str, Vec3); 2] = [
    ("M_chest", "M_spine3", Vec3::new(0.0, -1.2, 1.8)),
    ("M_head", "M_neckTop", Vec3::new(0.0, -1.0, 1.4)),
];

impl PartSprings {
    /// Advance to `t` from this part's pose and the kid's own motion; returns the trail per group.
    pub fn update(&mut self, bones: &[Bone], posed_world: &[Mat4], t: f32, frame: &WindFrame) -> [Vec3; 2] {
        let dt = self.last_t.map(|l| t - l);
        let find = |a: &str, b: &str| bones.iter().position(|x| x.name == a).or_else(|| bones.iter().position(|x| x.name == b));
        for g in 0..2 {
            let (a, b, off) = ANCHORS[g];
            let Some(i) = find(a, b).filter(|&i| i < posed_world.len()) else {
                continue;
            };
            let now = posed_world[i];
            match (dt, self.anchors[g]) {
                // Same moment again (a tiled capture): keep the state.
                (Some(dt), _) if dt.abs() < 1e-6 => continue,
                (Some(dt), Some(prev)) if dt > 0.0 && dt <= 0.3 => {
                    // A point hanging behind the anchor, carried by it from the last frame.
                    let p_prev = prev.w_axis.truncate() + Vec3::new(off.x, off.y, off.z);
                    let local = prev.inverse().transform_point3(p_prev);
                    let p_now = now.transform_point3(local);
                    let v_anim = (p_now - p_prev) / dt;
                    let spin = Vec3::new(0.0, frame.avatar_yaw_rate, 0.0).cross(p_now);
                    let v = v_anim + frame.avatar_velocity + spin;
                    let air = -Vec3::new(v.x, 0.0, v.z) * TRAIL_PER_SPEED;
                    let air = air.clamp_length_max(1.5);
                    self.springs[g].step(air, dt);
                }
                // A capture starts from rest, so recordings do not depend on what came before.
                _ if frame.capture => self.springs[g] = LeanSpring::default(),
                // A stalled live frame: keep the lean (no pop), drop its speed.
                _ => self.springs[g].v = Vec3::ZERO,
            }
            self.anchors[g] = Some(now);
        }
        self.last_t = Some(t);
        [self.springs[0].x, self.springs[1].x]
    }
}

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

// ---------------------------------------------------------------------------------------------
// The studio's live wind: eased settings, fades and the kid's motion

/// Eases the wind toward the user's settings so nothing pops, and measures the kid's motion.
#[derive(Clone, Debug)]
pub struct WindRuntime {
    /// 0 = off, 1 = on.
    pub blend: f32,
    strength: f32,
    gustiness: f32,
    direction: f32,
    /// The (preset, speed) whose period and cycles are live.
    shape: Option<(WindPreset, f32)>,
    fading: Option<(WindParams, f32)>,
    /// Capture override: loop period in seconds.
    pub period_override: Option<f32>,
    last_pos: Option<Vec3>,
    last_yaw: f32,
    velocity: Vec3,
    yaw_rate: f32,
}

impl Default for WindRuntime {
    fn default() -> Self {
        Self {
            blend: 0.0,
            strength: 0.0,
            gustiness: 0.0,
            direction: DEFAULT_DIRECTION_DEG.to_radians(),
            shape: None,
            fading: None,
            period_override: None,
            last_pos: None,
            last_yaw: 0.0,
            velocity: Vec3::ZERO,
            yaw_rate: 0.0,
        }
    }
}

/// Seconds for the eased values to cover most of a change.
const EASE_SEC: f32 = 0.45;
/// Seconds a preset change crossfades over.
const FADE_SEC: f32 = 0.9;

fn wrap_pi(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(TAU) - std::f32::consts::PI
}

impl WindRuntime {
    /// The live shape with the eased values, before the on/off fade and capture override.
    fn shaped(&self, s: &WindSettings) -> WindParams {
        let mut shown = *s;
        if let Some((preset, speed)) = self.shape {
            shown.preset = preset;
            shown.speed = speed;
        }
        let mut p = shown.params();
        p.strength = self.strength;
        p.gustiness = self.gustiness;
        p.direction = self.direction;
        p
    }

    fn finish(&self, mut p: WindParams) -> WindParams {
        p.strength *= smoothstep(self.blend.clamp(0.0, 1.0));
        if let Some(period) = self.period_override {
            p = p.with_period(period);
        }
        p
    }

    /// Advance the easing by `dt` seconds toward `s`.
    pub fn step(&mut self, dt: f32, s: &WindSettings) {
        let dt = dt.clamp(0.0, 0.25);
        if self.shape.is_none() {
            self.snap(s);
            self.blend = 0.0;
        }
        let k = 1.0 - (-dt * 3.0 / EASE_SEC).exp();
        let on = if s.enabled { 1.0 } else { 0.0 };
        // A linear ramp, eased by a smoothstep where it is used, so both ends are gentle.
        let ramp = dt / EASE_SEC;
        self.blend = if on > self.blend { (self.blend + ramp).min(on) } else { (self.blend - ramp).max(on) };
        self.strength += (s.strength.clamp(0.0, 3.0) - self.strength) * k;
        self.gustiness += (s.gustiness.clamp(0.0, 1.0) - self.gustiness) * k;
        self.direction += wrap_pi(s.direction_deg.to_radians() - self.direction) * k;
        if let Some((_, w)) = &mut self.fading {
            *w -= dt / FADE_SEC;
        }
        if self.fading.is_some_and(|(_, w)| w <= 0.0) {
            self.fading = None;
        }
        let shape = (s.preset, s.speed);
        if self.shape != Some(shape) && self.fading.is_none() {
            // Crossfade from the old loop to the new one.
            let old = self.shaped(s);
            self.shape = Some(shape);
            self.fading = Some((old, 1.0));
        }
    }

    /// Jump straight to `s` (captures, scene loads): no easing or fades left.
    pub fn snap(&mut self, s: &WindSettings) {
        self.blend = if s.enabled { 1.0 } else { 0.0 };
        self.strength = s.strength.clamp(0.0, 3.0);
        self.gustiness = s.gustiness.clamp(0.0, 1.0);
        self.direction = s.direction_deg.to_radians();
        self.shape = Some((s.preset, s.speed));
        self.fading = None;
    }

    /// The live parameters (the shape that is current, not one still queued behind a fade).
    pub fn params(&self, s: &WindSettings) -> WindParams {
        self.finish(self.shaped(s))
    }

    /// Whether anything still moves (wind on, fading, or the kid trailing).
    pub fn active(&self) -> bool {
        self.blend > 1e-4 || self.fading.is_some()
    }

    /// Measure the kid's own motion from its world position and yaw (`dt` > 0 for live frames).
    pub fn track_avatar(&mut self, dt: f32, pos: Vec3, yaw: f32) {
        if let Some(last) = self.last_pos
            && dt > 1e-4
            && dt < 0.3
        {
            let k = 1.0 - (-dt / 0.06).exp();
            let world_v = (pos - last) / dt;
            // World → kid frame.
            let v = Quat::from_rotation_y(-yaw) * world_v;
            self.velocity += (v - self.velocity) * k;
            let w = wrap_pi(yaw - self.last_yaw) / dt;
            self.yaw_rate += (w - self.yaw_rate) * k;
        } else if dt >= 0.3 {
            self.velocity = Vec3::ZERO;
            self.yaw_rate = 0.0;
        }
        self.last_pos = Some(pos);
        self.last_yaw = yaw;
    }

    /// Stop feeding the kid's motion (a jump, a scene load, a capture).
    pub fn forget_motion(&mut self) {
        self.last_pos = None;
        self.velocity = Vec3::ZERO;
        self.yaw_rate = 0.0;
    }

    /// The frame to render.
    pub fn frame(&self, s: &WindSettings, avatar_yaw: f32, motion: bool, capture: bool) -> WindFrame {
        let fading = self.fading.map(|(p, w)| (self.finish(p), w));
        WindFrame {
            params: self.params(s),
            fading,
            avatar_yaw,
            avatar_velocity: if motion { self.velocity } else { Vec3::ZERO },
            avatar_yaw_rate: if motion { self.yaw_rate } else { 0.0 },
            capture,
            kid: 0,
        }
    }
}

/// How a recording lines up with the wind loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureFit {
    pub frames: u32,
    /// Loop period to use while recording (a whole number of loops spans the recording).
    pub period: f32,
}

/// Fit a recording of `frames` at `fps` to a wind loop of `period` seconds. With `may_resize`
/// (turntables) the recording is lengthened or shortened to whole loops when it is at least half
/// a loop long; otherwise (emotes, short turntables) the loop is stretched to fit the recording.
pub fn fit_capture(frames: u32, fps: u32, period: f32, may_resize: bool) -> CaptureFit {
    let fps = fps.max(1) as f32;
    let frames = frames.max(2);
    let dur = frames as f32 / fps;
    let period = period.max(0.05);
    let loops = (dur / period).round().max(1.0);
    if may_resize && dur >= 0.5 * period {
        let frames = ((loops * period * fps).round() as u32).max(2);
        CaptureFit { frames, period: frames as f32 / fps / loops }
    } else {
        CaptureFit { frames, period: dur / loops }
    }
}

#[cfg(test)]
mod tests;

//! The studio's live wind: eased settings, fades and the kid's motion.

use super::*;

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

pub(super) fn wrap_pi(a: f32) -> f32 {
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

//! Camera language: keyframes with real lens numbers, easing, ready-made moves, handheld shake.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// The camera at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    #[serde(default)]
    pub roll_deg: f32,
    /// Full-frame focal length.
    pub focal_mm: f32,
    /// f-number of the lens: small blurs the background more, 0 keeps everything sharp.
    #[serde(default)]
    pub f_stop: f32,
    /// Distance in focus, studio units; 0 focuses on the target.
    #[serde(default)]
    pub focus: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self { eye: [0.0, 10.0, -30.0], target: [0.0, 7.8, 0.0], roll_deg: 0.0, focal_mm: 35.0, f_stop: 0.0, focus: 0.0 }
    }
}

impl Pose {
    pub fn focus_distance(&self) -> f32 {
        if self.focus > 0.0 { self.focus } else { Vec3::from(self.eye).distance(Vec3::from(self.target)) }
    }

    fn forward(&self) -> Vec3 {
        (Vec3::from(self.target) - Vec3::from(self.eye)).normalize_or(Vec3::Z)
    }

    fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalize_or(Vec3::X)
    }

    fn moved(mut self, by: Vec3) -> Self {
        self.eye = (Vec3::from(self.eye) + by).to_array();
        self.target = (Vec3::from(self.target) + by).to_array();
        self
    }
}

/// How time runs between a key and the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Ease {
    /// Starts and stops gently, and passes through keys in between without stopping.
    #[default]
    Smooth,
    Linear,
    /// Starts gently, arrives at speed.
    In,
    /// Leaves at speed, stops gently.
    Out,
    /// Stays here, then jumps.
    Hold,
    /// Slow at both ends, even where the move passes through other keys.
    Soft,
    /// Runs a little past the next key and settles back on it.
    Overshoot,
}

impl Ease {
    pub const ALL: [Ease; 7] = [Self::Smooth, Self::Linear, Self::In, Self::Out, Self::Soft, Self::Overshoot, Self::Hold];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smooth => "Smooth",
            Self::Linear => "Even",
            Self::In => "Ease in",
            Self::Out => "Ease out",
            Self::Soft => "Ease both",
            Self::Overshoot => "Overshoot",
            Self::Hold => "Hold",
        }
    }

    /// One line on what the curve does to the camera.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Smooth => "Starts and stops gently, and glides through keys in between",
            Self::Linear => "The same speed all the way",
            Self::In => "Starts gently and arrives at speed",
            Self::Out => "Leaves at speed and stops gently",
            Self::Soft => "Slow at both ends, even through keys in between",
            Self::Overshoot => "Runs a little past the next key and settles back on it",
            Self::Hold => "Stays here, then jumps to the next key",
        }
    }

    /// `rest_before` / `rest_after`: the camera stands still on that side of the segment.
    pub fn apply(self, t: f32, rest_before: bool, rest_after: bool) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Smooth => match (rest_before, rest_after) {
                (true, true) => t * t * t * (t * (t * 6.0 - 15.0) + 10.0),
                // These run at the segment's average speed on the moving side.
                (true, false) => t * t * (2.0 - t),
                (false, true) => 1.0 - (1.0 - t) * (1.0 - t) * (1.0 + t),
                (false, false) => t,
            },
            Self::Linear => t,
            Self::In => t * t,
            Self::Out => 1.0 - (1.0 - t) * (1.0 - t),
            Self::Soft => t * t * t * (t * (t * 6.0 - 15.0) + 10.0),
            Self::Overshoot => {
                // Back-out: 10% past the target at the highest.
                const C: f32 = 1.70158;
                let u = t - 1.0;
                1.0 + (C + 1.0) * u * u * u + C * u * u
            }
            Self::Hold => 0.0,
        }
    }
}

/// Ready lenses: a focal length and how much of the background is blurred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lens {
    /// Wide and sharp from front to back, to show a place.
    Establishing,
    /// A little longer than the eye, mild blur: for two kids talking.
    Natural,
    /// Long and open, so the kid stands out from the background.
    Portrait,
    /// Close and very open: a face or a hand, with the rest dissolved.
    Close,
    /// Very wide and very sharp, with space to spare.
    Landscape,
}

impl Lens {
    pub const ALL: [Lens; 5] = [Self::Establishing, Self::Natural, Self::Portrait, Self::Close, Self::Landscape];

    pub fn label(self) -> &'static str {
        match self {
            Self::Establishing => "Establishing",
            Self::Natural => "Natural",
            Self::Portrait => "Portrait",
            Self::Close => "Close-up",
            Self::Landscape => "Landscape",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Establishing => "28 mm, sharp: shows where the kids are",
            Self::Natural => "40 mm, f/4: soft background, as the eye sees it",
            Self::Portrait => "85 mm, f/2: the kid stands out from the background",
            Self::Close => "70 mm, f/1.4: a face or a hand, the rest dissolved",
            Self::Landscape => "18 mm, sharp: wide views with room to spare",
        }
    }

    /// Focal length in millimetres and f-number (0 keeps everything sharp).
    pub fn numbers(self) -> (f32, f32) {
        match self {
            Self::Establishing => (28.0, 0.0),
            Self::Natural => (40.0, 4.0),
            Self::Portrait => (85.0, 2.0),
            Self::Close => (70.0, 1.4),
            Self::Landscape => (18.0, 0.0),
        }
    }

    /// Sets the lens of `pose`, focused on its target; the camera's place stays.
    pub fn apply(self, pose: &mut Pose) {
        (pose.focal_mm, pose.f_stop) = self.numbers();
        pose.focus = 0.0;
    }

    /// Which of them `pose` has, if any.
    pub fn of(pose: &Pose) -> Option<Lens> {
        Self::ALL.into_iter().find(|l| {
            let (mm, stop) = l.numbers();
            (pose.focal_mm - mm).abs() < 0.5 && (pose.f_stop - stop).abs() < 0.05
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraKey {
    pub t: f32,
    pub pose: Pose,
    #[serde(default)]
    pub ease: Ease,
}

/// Handheld movement. Repeats exactly: the same time always gives the same offset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shake {
    /// 0 is a tripod, 1 a walk with the camera in hand.
    pub amount: f32,
    /// How fast it moves; 1 is a steady pair of hands.
    pub speed: f32,
    pub seed: u32,
}

/// Ready ways of holding the camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Tripod,
    Steady,
    Handheld,
    Walking,
    Running,
}

impl Hold {
    pub const ALL: [Hold; 5] = [Self::Tripod, Self::Steady, Self::Handheld, Self::Walking, Self::Running];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tripod => "Tripod",
            Self::Steady => "Steady",
            Self::Handheld => "Handheld",
            Self::Walking => "Walking",
            Self::Running => "Running",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Tripod => "No movement at all",
            Self::Steady => "A breath of movement, as with a gimbal",
            Self::Handheld => "A pair of hands holding the camera",
            Self::Walking => "Following someone on foot",
            Self::Running => "Rough and quick, as when running after something",
        }
    }

    /// How much and how fast, as [`Shake`] has them.
    pub fn numbers(self) -> (f32, f32) {
        match self {
            Self::Tripod => (0.0, 1.0),
            Self::Steady => (0.25, 0.7),
            Self::Handheld => (0.8, 1.0),
            Self::Walking => (1.3, 1.5),
            Self::Running => (1.9, 2.6),
        }
    }

    /// Sets `shake` to this hold and keeps its seed.
    pub fn apply(self, shake: &mut Shake) {
        (shake.amount, shake.speed) = self.numbers();
    }

    /// Which of them `shake` is, if any.
    pub fn of(shake: &Shake) -> Option<Hold> {
        Self::ALL.into_iter().find(|h| {
            let (a, s) = h.numbers();
            (shake.amount - a).abs() < 0.02 && (a == 0.0 || (shake.speed - s).abs() < 0.02)
        })
    }
}

impl Default for Shake {
    fn default() -> Self {
        Self { amount: 0.0, speed: 1.0, seed: 1 }
    }
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraTrack {
    /// In time order. One key is a still camera.
    pub keys: Vec<CameraKey>,
    pub shake: Shake,
    /// Travels along with this kid.
    pub follow: Option<u64>,
    /// While following, the camera also turns as the kid turns, so it stays behind or beside
    /// it; otherwise it keeps looking from the same side of the world.
    pub turns_with: bool,
    /// Seconds the camera takes to catch up with the kid it follows; 0 is fixed to it.
    pub lag: f32,
    /// Keeps turning toward this kid.
    pub look_at: Option<u64>,
    /// Who is kept sharp while a key focuses on kids rather than at a distance.
    pub focus_on: FocusOn,
}

/// Who a lens that focuses on kids keeps sharp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FocusOn {
    /// The kid the camera looks at or travels with, or else the one in the middle of the picture.
    #[default]
    InView,
    Kid(u64),
    /// Every kid in the picture; only what is nearer or farther than all of them blurs.
    Everyone,
}

/// Lag a camera starts with when it is told to follow, in seconds: enough to take the jolt out
/// of each step and short enough that the kid stays where it was framed.
pub const FOLLOW_LAG: f32 = 0.4;
/// Most lag the shot panel offers.
pub const MOST_LAG: f32 = 2.0;

impl CameraTrack {
    pub fn still(pose: Pose) -> Self {
        Self { keys: vec![CameraKey { t: 0.0, pose, ease: Ease::Smooth }], ..Self::default() }
    }

    /// Adds a key, or replaces the one already within a frame of `t`.
    pub fn set_key(&mut self, t: f32, pose: Pose) -> usize {
        if let Some(i) = self.keys.iter().position(|k| (k.t - t).abs() < 0.02) {
            self.keys[i].pose = pose;
            return i;
        }
        let i = self.keys.partition_point(|k| k.t < t);
        self.keys.insert(i, CameraKey { t, pose, ease: Ease::Smooth });
        i
    }

    /// The keyed camera `t` seconds in, without following or shake.
    pub fn at(&self, t: f32) -> Pose {
        let k = &self.keys;
        let Some(first) = k.first() else { return Pose::default() };
        if t <= first.t || k.len() == 1 {
            return first.pose;
        }
        let i = k.partition_point(|x| x.t <= t) - 1;
        if i + 1 >= k.len() {
            return k[i].pose;
        }
        let span = (k[i + 1].t - k[i].t).max(1e-4);
        if k[i].ease == Ease::Hold {
            return k[i].pose;
        }
        let rest = |j: usize| k[j].pose == k[j + 1].pose || k[j].ease == Ease::Hold;
        let rest_before = i == 0 || rest(i - 1);
        let rest_after = i + 2 >= k.len() || rest(i + 1);
        let u = k[i].ease.apply((t - k[i].t) / span, rest_before, rest_after);
        let before = if i > 0 && k[i - 1].ease != Ease::Hold { k[i - 1] } else { k[i] };
        let after = if i + 2 < k.len() && k[i + 1].ease != Ease::Hold { k[i + 2] } else { k[i + 1] };
        mix(&before, &k[i], &k[i + 1], &after, u)
    }

    /// Adds handheld movement to `pose` at `t`.
    pub fn shaken(&self, pose: Pose, t: f32) -> Pose {
        let a = self.shake.amount.clamp(0.0, 3.0);
        if a <= 0.0 {
            return pose;
        }
        let t = t * self.shake.speed.clamp(0.1, 6.0);
        let n = |axis: u32| {
            // A slow sway with a little tremor on top.
            noise(self.shake.seed.wrapping_mul(31).wrapping_add(axis), t * 0.9)
                + 0.35 * noise(self.shake.seed.wrapping_mul(57).wrapping_add(axis + 9), t * 3.1)
        };
        // A long lens magnifies the same hand movement, so scale turns by the lens.
        let turn = 0.016 * a * (35.0 / pose.focal_mm.max(12.0)).sqrt();
        let (eye, target) = (Vec3::from(pose.eye), Vec3::from(pose.target));
        let dist = eye.distance(target).max(0.1);
        let (f, r) = (pose.forward(), pose.right());
        let up = r.cross(f);
        let aim = Quat::from_axis_angle(Vec3::Y, n(0) * turn) * Quat::from_axis_angle(r, n(1) * turn) * f;
        let shift = (r * n(2) + up * n(3)) * 0.12 * a;
        let eye = eye + shift;
        Pose {
            eye: eye.to_array(),
            target: (eye + aim * dist).to_array(),
            roll_deg: pose.roll_deg + n(4) * 0.7 * a,
            ..pose
        }
    }
}

/// Catmull-Rom tangents scaled for uneven key times, so the speed does not jump at a key.
fn mix(a: &CameraKey, b: &CameraKey, c: &CameraKey, d: &CameraKey, u: f32) -> Pose {
    let span = (c.t - b.t).max(1e-4);
    let curve = |p: [f32; 3], q: [f32; 3], r: [f32; 3], s: [f32; 3]| {
        let (p, q, r, s) = (Vec3::from(p), Vec3::from(q), Vec3::from(r), Vec3::from(s));
        let m0 = (r - p) * (span / (c.t - a.t).max(1e-4));
        let m1 = (s - q) * (span / (d.t - b.t).max(1e-4));
        let (u2, u3) = (u * u, u * u * u);
        (q * (2.0 * u3 - 3.0 * u2 + 1.0) + m0 * (u3 - 2.0 * u2 + u) + r * (3.0 * u2 - 2.0 * u3) + m1 * (u3 - u2)).to_array()
    };
    let l = |x: f32, y: f32| x + (y - x) * u;
    // Focal length and stop read as ratios: 25 to 50 mm feels like 50 to 100.
    let log = |x: f32, y: f32| if x > 0.0 && y > 0.0 { (l(x.ln(), y.ln())).exp() } else { l(x, y) };
    Pose {
        eye: curve(a.pose.eye, b.pose.eye, c.pose.eye, d.pose.eye),
        target: curve(a.pose.target, b.pose.target, c.pose.target, d.pose.target),
        roll_deg: l(b.pose.roll_deg, c.pose.roll_deg),
        focal_mm: log(b.pose.focal_mm, c.pose.focal_mm),
        f_stop: if b.pose.f_stop <= 0.0 || c.pose.f_stop <= 0.0 {
            // Sharp to blurred: come in from a stop where nothing shows.
            let open = |f: f32| if f <= 0.0 { 64.0 } else { f };
            let f = log(open(b.pose.f_stop), open(c.pose.f_stop));
            if f >= 63.0 { 0.0 } else { f }
        } else {
            log(b.pose.f_stop, c.pose.f_stop)
        },
        focus: if b.pose.focus <= 0.0 && c.pose.focus <= 0.0 { 0.0 } else { l(b.pose.focus_distance(), c.pose.focus_distance()) },
    }
}

/// Smooth noise in -1..1.
fn noise(seed: u32, t: f32) -> f32 {
    let h = |i: i32| {
        let mut x = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77);
        x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
        x = (x ^ (x >> 12)).wrapping_mul(0x297A_2D39);
        (x ^ (x >> 15)) as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let i = t.floor();
    let f = t - i;
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (a, b) = (h(i as i32), h(i as i32 + 1));
    a + (b - a) * s
}

/// Ready-made camera moves. Each starts from where the camera is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Move {
    Still,
    PushIn,
    PullOut,
    OrbitLeft,
    OrbitRight,
    CraneUp,
    CraneDown,
    TruckLeft,
    TruckRight,
    PanAcross,
    TiltUp,
    DollyZoom,
    RackFocus,
}

impl Move {
    pub const ALL: [Move; 13] = [
        Self::Still,
        Self::PushIn,
        Self::PullOut,
        Self::OrbitLeft,
        Self::OrbitRight,
        Self::CraneUp,
        Self::CraneDown,
        Self::TruckLeft,
        Self::TruckRight,
        Self::PanAcross,
        Self::TiltUp,
        Self::DollyZoom,
        Self::RackFocus,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Still => "Still",
            Self::PushIn => "Push in",
            Self::PullOut => "Pull out",
            Self::OrbitLeft => "Orbit left",
            Self::OrbitRight => "Orbit right",
            Self::CraneUp => "Crane up",
            Self::CraneDown => "Crane down",
            Self::TruckLeft => "Truck left",
            Self::TruckRight => "Truck right",
            Self::PanAcross => "Pan across",
            Self::TiltUp => "Tilt up",
            Self::DollyZoom => "Dolly zoom",
            Self::RackFocus => "Rack focus",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Still => "A camera on a tripod",
            Self::PushIn => "Moves closer: attention, emotion",
            Self::PullOut => "Moves away: shows the place, endings",
            Self::OrbitLeft | Self::OrbitRight => "Circles the subject",
            Self::CraneUp => "Rises while looking at the subject: arrivals, reveals",
            Self::CraneDown => "Comes down to the subject",
            Self::TruckLeft | Self::TruckRight => "Slides sideways past the subject",
            Self::PanAcross => "Turns on the spot, left to right",
            Self::TiltUp => "Starts low and looks up",
            Self::DollyZoom => "Moves in while the lens widens: the background stretches away",
            Self::RackFocus => "Shifts focus from the foreground to the subject",
        }
    }

    /// Keys for this move over `secs` seconds, starting at `from`.
    pub fn keys(self, from: Pose, secs: f32) -> Vec<CameraKey> {
        let secs = secs.max(0.1);
        let (eye, target) = (Vec3::from(from.eye), Vec3::from(from.target));
        let (arm, dist) = (eye - target, eye.distance(target).max(0.5));
        let two = |a: Pose, b: Pose| {
            vec![CameraKey { t: 0.0, pose: a, ease: Ease::Smooth }, CameraKey { t: secs, pose: b, ease: Ease::Smooth }]
        };
        let eye_at = |e: Vec3| Pose { eye: e.to_array(), ..from };
        // A longer shot moves farther, but a 20 s orbit should not spin like a top.
        let reach = (secs / 5.0).clamp(0.5, 1.6);
        let orbit = |sign: f32| {
            let total = (38.0 * reach).to_radians() * sign;
            let steps = 5;
            (0..=steps)
                .map(|i| {
                    let u = i as f32 / steps as f32;
                    CameraKey {
                        t: secs * u,
                        pose: eye_at(target + Quat::from_rotation_y(total * u) * arm),
                        ease: Ease::Smooth,
                    }
                })
                .collect()
        };
        match self {
            Self::Still => vec![CameraKey { t: 0.0, pose: from, ease: Ease::Smooth }],
            Self::PushIn => two(from, eye_at(target + arm * (1.0 - 0.35 * reach.min(1.4)))),
            Self::PullOut => two(from, eye_at(target + arm * (1.0 + 0.75 * reach))),
            Self::OrbitLeft => orbit(-1.0),
            Self::OrbitRight => orbit(1.0),
            Self::CraneUp => two(from, eye_at(eye + Vec3::Y * dist * 0.55 * reach)),
            Self::CraneDown => two(eye_at(eye + Vec3::Y * dist * 0.55 * reach), from),
            Self::TruckLeft => two(from.moved(from.right() * dist * 0.22 * reach), from.moved(-from.right() * dist * 0.22 * reach)),
            Self::TruckRight => two(from.moved(-from.right() * dist * 0.22 * reach), from.moved(from.right() * dist * 0.22 * reach)),
            Self::PanAcross => {
                let turn = (14.0 * reach).to_radians();
                let aim = |a: f32| Pose { target: (eye - Quat::from_rotation_y(a) * arm).to_array(), ..from };
                two(aim(turn), aim(-turn))
            }
            Self::TiltUp => {
                let low = Pose { target: (target - Vec3::Y * dist * 0.38).to_array(), ..from };
                two(low, from)
            }
            Self::DollyZoom => {
                // Keep the subject's size: distance over focal length stays the same.
                let end = (12.0 / from.focal_mm).clamp(0.5, 1.0);
                (0..=4)
                    .map(|i| {
                        let u = i as f32 / 4.0;
                        let k = 1.0 + (end - 1.0) * u;
                        let pose = Pose { focal_mm: from.focal_mm * k, ..eye_at(target + arm * k) };
                        CameraKey { t: secs * u, pose, ease: Ease::Smooth }
                    })
                    .collect()
            }
            Self::RackFocus => {
                let sharp = if from.f_stop > 0.0 { from.f_stop } else { 2.0 };
                let a = Pose { f_stop: sharp, focus: dist * 0.35, ..from };
                let b = Pose { f_stop: sharp, focus: dist, ..from };
                vec![
                    CameraKey { t: 0.0, pose: a, ease: Ease::Linear },
                    CameraKey { t: secs * 0.35, pose: a, ease: Ease::Smooth },
                    CameraKey { t: (secs * 0.35 + 0.9).min(secs), pose: b, ease: Ease::Smooth },
                ]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_through_keys_and_holds_the_ends() {
        let mut tr = CameraTrack::still(Pose::default());
        tr.set_key(2.0, Pose { eye: [10.0, 10.0, -30.0], focal_mm: 70.0, ..Pose::default() });
        tr.set_key(4.0, Pose { eye: [10.0, 20.0, -10.0], ..Pose::default() });
        for k in tr.keys.clone() {
            let p = tr.at(k.t);
            assert!(Vec3::from(p.eye).distance(Vec3::from(k.pose.eye)) < 1e-3, "{k:?} {p:?}");
            assert!((p.focal_mm - k.pose.focal_mm).abs() < 1e-2);
        }
        assert_eq!(tr.at(-1.0), tr.keys[0].pose);
        assert_eq!(tr.at(99.0), tr.keys[2].pose);
        // Replacing a key at the same moment does not add one.
        tr.set_key(2.005, Pose::default());
        assert_eq!(tr.keys.len(), 3);
    }

    #[test]
    fn moves_keep_their_promise() {
        let from = Pose { eye: [0.0, 9.0, -30.0], target: [0.0, 8.0, 0.0], ..Pose::default() };
        let dist = |p: &Pose| Vec3::from(p.eye).distance(Vec3::from(p.target));
        for m in Move::ALL {
            let k = m.keys(from, 5.0);
            assert!(!k.is_empty() && k.windows(2).all(|w| w[0].t < w[1].t), "{m:?}");
            assert!(k.last().unwrap().t <= 5.0);
            let tr = CameraTrack { keys: k.clone(), ..CameraTrack::default() };
            for i in 0..=50 {
                let p = tr.at(i as f32 * 0.1);
                assert!(p.eye.iter().chain(&p.target).all(|v| v.is_finite()), "{m:?}");
                if matches!(m, Move::OrbitLeft | Move::OrbitRight) {
                    assert!((dist(&p) - dist(&from)).abs() < 0.4, "orbit keeps its distance");
                }
                if m == Move::DollyZoom {
                    let size = p.focal_mm / dist(&p);
                    assert!((size / (from.focal_mm / dist(&from)) - 1.0).abs() < 0.02, "subject keeps its size");
                }
            }
        }
        assert!(dist(&Move::PushIn.keys(from, 5.0)[1].pose) < dist(&from));
    }

    #[test]
    fn shake_is_smooth_bounded_and_repeatable() {
        let tr = CameraTrack { shake: Shake { amount: 1.0, speed: 1.0, seed: 7 }, ..CameraTrack::still(Pose::default()) };
        let mut prev = tr.shaken(tr.at(0.0), 0.0);
        for i in 1..300 {
            let t = i as f32 / 30.0;
            let p = tr.shaken(tr.at(t), t);
            assert_eq!(p, tr.shaken(tr.at(t), t));
            let step = Vec3::from(p.target).distance(Vec3::from(prev.target));
            assert!(step < 0.5, "{step}");
            assert!(p.roll_deg.abs() < 2.0);
            prev = p;
        }
    }

    #[test]
    fn every_easing_goes_from_one_key_to_the_next() {
        for e in Ease::ALL {
            let at = |t: f32| e.apply(t, true, true);
            assert!((at(0.0)).abs() < 1e-5, "{e:?} starts at the first key");
            if e != Ease::Hold {
                assert!((at(1.0) - 1.0).abs() < 1e-5, "{e:?} ends on the next key");
            }
            assert!(!e.label().is_empty() && !e.hint().is_empty());
        }
        // Soft is slow at the ends whatever lies beside it; Smooth is not when it passes through.
        assert!(Ease::Soft.apply(0.1, false, false) < 0.02);
        assert!((Ease::Smooth.apply(0.1, false, false) - 0.1).abs() < 1e-5);
        // Overshoot runs past and comes back, by a tenth at most.
        let top = (0..=100).map(|i| Ease::Overshoot.apply(i as f32 / 100.0, true, true)).fold(0.0, f32::max);
        assert!(top > 1.05 && top < 1.12, "{top}");
        // And it is a real camera move: the camera passes its second key before settling on it.
        let mut tr = CameraTrack::still(Pose::default());
        tr.set_key(2.0, Pose { eye: [10.0, 10.0, -30.0], ..Pose::default() });
        tr.keys[0].ease = Ease::Overshoot;
        let far = (0..=40).map(|i| tr.at(i as f32 * 0.05).eye[0]).fold(0.0, f32::max);
        assert!(far > 10.2, "{far}");
        assert!((tr.at(2.0).eye[0] - 10.0).abs() < 1e-3);
    }

    #[test]
    fn lenses_and_holds_are_found_again() {
        let mut p = Pose { focus: 40.0, ..Pose::default() };
        for l in Lens::ALL {
            l.apply(&mut p);
            assert_eq!(Lens::of(&p), Some(l), "{l:?}");
            assert_eq!(p.focus, 0.0, "focused on the subject");
        }
        p.focal_mm = 33.0;
        assert_eq!(Lens::of(&p), None);
        let mut s = Shake { seed: 9, ..Shake::default() };
        for h in Hold::ALL {
            h.apply(&mut s);
            assert_eq!(Hold::of(&s), Some(h), "{h:?}");
            assert_eq!(s.seed, 9);
        }
        // Holds get rougher in order, and none is outside what the slider allows.
        let amounts: Vec<f32> = Hold::ALL.iter().map(|h| h.numbers().0).collect();
        assert!(amounts.windows(2).all(|w| w[0] < w[1]) && amounts.iter().all(|a| *a <= 2.0));
    }
}

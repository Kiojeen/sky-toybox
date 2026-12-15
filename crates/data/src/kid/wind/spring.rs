//! Secondary motion: the cape trails the kid.

use super::*;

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

//! Making a clip end where it begins.

use super::*;

/// How a clip of `n` keys gets from its last key back to its first.
///
/// Sky's clips come in three kinds. Some repeat the first key at the end (`broomIdle`), some stop
/// one step short of it (`swimIdle`, `idleWeak1`), and one-shot emotes end somewhere else
/// entirely. Holding the last key until the wrap, as a plain `frame % n` does, makes the first
/// two kinds hitch on every repeat (a sixth of a second on clips that play at 0.2x) and the third
/// jump.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopSeam {
    n: u32,
    pub(super) kind: SeamKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SeamKind {
    /// Plays once and rests on the last key.
    Once,
    /// The last key is the first key again.
    Closed,
    /// The first key is the step after the last one.
    Open,
    /// The ends differ: ease from the last key to the first over this many frames.
    Eased(f32),
}

impl LoopSeam {
    pub fn once(n: u32) -> Self {
        Self { n: n.max(1), kind: SeamKind::Once }
    }

    /// Compares the gap between the ends with the steps beside it. `rate` is keys per second.
    pub(super) fn measure(n: u32, rate: f32, key: impl Fn(u32) -> Option<Vec<LocalTransform>>) -> Self {
        if n < 3 {
            return Self { n: n.max(1), kind: if n < 2 { SeamKind::Once } else { SeamKind::Open } };
        }
        let step = |a: u32, b: u32| -> f32 {
            let (Some(a), Some(b)) = (key(a), key(b)) else { return 0.0 };
            a.iter()
                .zip(&b)
                .enumerate()
                .map(|(i, (x, y))| {
                    let turn = x.rot.angle_between(y.rot);
                    let mut d = x.pos - y.pos;
                    if i == 0 {
                        // The kid stays anchored, so the root's drift is never seen.
                        d = Vec3::new(0.0, d.y, 0.0);
                    }
                    turn * turn + d.length_squared()
                })
                .sum::<f32>()
                .sqrt()
        };
        let gap = step(n - 1, 0);
        let beside = [(0, 1), (1, 2), (n - 3, n - 2), (n - 2, n - 1)]
            .into_iter()
            .map(|(a, b)| step(a, b))
            .fold(0.0, f32::max);
        let kind = if gap < (0.35 * beside).max(0.03) {
            SeamKind::Closed
        } else if gap <= 1.6 * beside {
            SeamKind::Open
        } else {
            // About as long as the clip itself would take to cover that distance.
            let quarter = step(n / 4, n / 4 + 1).max(step(n / 2, n / 2 + 1));
            let pace = beside.max(quarter).max(1e-3);
            let rate = rate.max(1.0);
            let secs = (1.5 * gap / pace / rate).clamp(0.15, 0.45);
            SeamKind::Eased((secs * rate).max(1.0))
        };
        Self { n, kind }
    }

    /// Frames from one start to the next.
    pub fn period(&self) -> f32 {
        let last = (self.n - 1) as f32;
        match self.kind {
            SeamKind::Once | SeamKind::Closed => last.max(1.0),
            SeamKind::Open => self.n as f32,
            SeamKind::Eased(b) => last + b,
        }
    }

    /// Where in the clip `frame` frames of playing lands.
    pub fn wrap(&self, frame: f32) -> f32 {
        match self.kind {
            SeamKind::Once => frame.clamp(0.0, (self.n - 1) as f32),
            _ => frame.rem_euclid(self.period()),
        }
    }

    /// The key `i` steps along, following the loop past either end.
    fn key_index(&self, i: i64) -> u32 {
        let n = self.n as i64;
        match self.kind {
            SeamKind::Closed => i.rem_euclid((n - 1).max(1)) as u32,
            SeamKind::Open => i.rem_euclid(n) as u32,
            SeamKind::Once | SeamKind::Eased(_) => i.clamp(0, n - 1) as u32,
        }
    }

    /// The pose at `at` frames (from [`Self::wrap`]). `curved` runs a curve through the keys.
    pub(super) fn sample(
        &self,
        at: f32,
        curved: bool,
        key: impl Fn(u32) -> Option<Vec<LocalTransform>>,
    ) -> Option<Vec<LocalTransform>> {
        let last = (self.n - 1) as f32;
        if let SeamKind::Eased(len) = self.kind
            && at > last
        {
            let (a0, a, b, b1) = (key(self.n.saturating_sub(2))?, key(self.n - 1)?, key(0)?, key(1.min(self.n - 1))?);
            let u = ((at - last) / len).clamp(0.0, 1.0);
            return Some((0..a.len()).map(|i| ease_between(&a0[i], &a[i], &b[i], &b1[i], len, u)).collect());
        }
        let lo = at.floor();
        let f = at - lo;
        let i = lo as i64;
        let a = key(self.key_index(i))?;
        if f <= 1e-3 {
            return Some(a);
        }
        let b = key(self.key_index(i + 1))?;
        if !curved {
            return Some(
                a.iter()
                    .zip(&b)
                    .map(|(a, b)| LocalTransform {
                        scale: a.scale.lerp(b.scale, f),
                        rot: a.rot.slerp(b.rot, f),
                        pos: a.pos.lerp(b.pos, f),
                    })
                    .collect(),
            );
        }
        let (p, q) = (key(self.key_index(i - 1))?, key(self.key_index(i + 2))?);
        Some(
            (0..a.len())
                .map(|i| LocalTransform {
                    scale: a[i].scale.lerp(b[i].scale, f),
                    rot: hermite_rot(a[i].rot, b[i].rot, 0.5, (p[i].rot, b[i].rot), (a[i].rot, q[i].rot), f),
                    pos: hermite(a[i].pos, b[i].pos, 0.5 * (b[i].pos - p[i].pos), 0.5 * (q[i].pos - a[i].pos), f),
                })
                .collect(),
        )
    }
}

fn hermite(a: Vec3, b: Vec3, ma: Vec3, mb: Vec3, t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    a * (2.0 * t3 - 3.0 * t2 + 1.0) + ma * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + mb * (t3 - t2)
}

/// Rotation curve from `a` to `b` whose end speeds are `k` times the turns `va` and `vb`.
fn hermite_rot(a: Quat, b: Quat, k: f32, va: (Quat, Quat), vb: (Quat, Quat), t: f32) -> Quat {
    let turn = |(from, to): (Quat, Quat)| {
        let q = to * from.inverse();
        (if q.w < 0.0 { -q } else { q }).to_scaled_axis()
    };
    // Work in turns away from `a`: small, so they add like vectors.
    let whole = turn((a, b));
    let r = hermite(Vec3::ZERO, whole, turn(va) * k, turn(vb) * k, t);
    (Quat::from_scaled_axis(r) * a).normalize()
}

/// Eases one bone from the end of a clip (`a0` then `a`) to its start (`b` then `b1`) over `len`
/// frames, carrying on at the speed it had so the repeat neither stops nor jumps.
fn ease_between(a0: &LocalTransform, a: &LocalTransform, b: &LocalTransform, b1: &LocalTransform, len: f32, t: f32) -> LocalTransform {
    // A long ease at full speed would overshoot: keep the tangents within twice the distance.
    let fit = |v: f32, whole: f32| if v * len > 2.0 * whole { 2.0 * whole / v.max(1e-9) } else { len };
    let whole = a.pos.distance(b.pos);
    let (pa, pb) = (a.pos - a0.pos, b1.pos - b.pos);
    let turn = a.rot.angle_between(b.rot);
    let (ra, rb) = (a0.rot.angle_between(a.rot), b.rot.angle_between(b1.rot));
    let toward = |(from, to): (Quat, Quat), k: f32| {
        let q = to * from.inverse();
        let q = if q.w < 0.0 { -q } else { q };
        (Quat::IDENTITY, Quat::from_scaled_axis(q.to_scaled_axis() * k))
    };
    LocalTransform {
        scale: a.scale.lerp(b.scale, t),
        rot: hermite_rot(a.rot, b.rot, 1.0, toward((a0.rot, a.rot), fit(ra, turn)), toward((b.rot, b1.rot), fit(rb, turn)), t),
        pos: hermite(a.pos, b.pos, pa * fit(pa.length(), whole), pb * fit(pb.length(), whole), t),
    }
}

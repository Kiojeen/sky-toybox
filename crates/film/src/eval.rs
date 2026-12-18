//! A film at one moment: which shots show, how they mix, where the kids walk, what they play.
//! Pure functions of time, so scrubbing, playing and exporting give the same picture.

use crate::model::{Act, ClipRef, Film, Join, MIN_SHOT, Role, Shot};
use glam::Vec3;

/// A shot and the time inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotTime {
    /// Index into [`Film::shots`].
    pub shot: usize,
    pub t: f32,
}

/// What the screen shows at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub main: ShotTime,
    /// The shot dissolving in over `main`, and how far along it is (0..1).
    pub over: Option<(ShotTime, f32)>,
    /// A flat colour over the picture (grey value) and how much of it (0..1).
    pub dip: Option<(f32, f32)>,
}

impl Film {
    /// Film time at which each shot starts.
    pub fn starts(&self) -> Vec<f32> {
        let mut at = 0.0;
        let overlaps = self.overlaps();
        let mut out = Vec::with_capacity(self.shots.len());
        for (s, o) in self.shots.iter().zip(overlaps) {
            at -= o;
            out.push(at);
            at += s.secs.max(0.0);
        }
        out
    }

    /// Seconds each shot shares with the one before it.
    ///
    /// A shot always keeps `MIN_SHOT` to itself, after what it gives to the shot before and to the
    /// one after. Because each shot only depends on its own length and the one before it, cutting
    /// a shot somewhere clear of its dissolves moves nothing that comes later.
    pub fn overlaps(&self) -> Vec<f32> {
        let mut out = vec![0.0; self.shots.len()];
        for i in 1..self.shots.len() {
            if let Join::Crossfade(d) = self.shots[i].join {
                let room = (self.shots[i - 1].secs - out[i - 1]).min(self.shots[i].secs) - MIN_SHOT;
                out[i] = d.clamp(0.0, room.max(0.0));
            }
        }
        out
    }

    /// Seconds shot `i` shares with the one before it.
    pub fn overlap(&self, i: usize) -> f32 {
        self.overlaps().get(i).copied().unwrap_or(0.0)
    }

    /// Length in seconds, set by the shots.
    pub fn secs(&self) -> f32 {
        self.starts().last().zip(self.shots.last()).map_or(0.0, |(a, s)| a + s.secs)
    }

    pub fn frames(&self) -> u32 {
        (self.secs() * self.fps as f32).round() as u32
    }

    pub fn at(&self, t: f32) -> Option<Moment> {
        let starts = self.starts();
        let end = self.secs();
        if starts.is_empty() || end <= 0.0 {
            return None;
        }
        let t = t.clamp(0.0, (end - 1e-4).max(0.0));
        let last = starts.partition_point(|s| *s <= t).max(1) - 1;
        let here = |i: usize| ShotTime { shot: i, t: t - starts[i] };
        let d = self.overlaps()[last];
        let (main, over) = if last > 0 && t < starts[last] + d {
            (here(last - 1), Some((here(last), ((t - starts[last]) / d).clamp(0.0, 1.0))))
        } else {
            (here(last), None)
        };
        let mut dip: Option<(f32, f32)> = None;
        let mut add = |grey: f32, amount: f32| {
            if amount > 0.0 && dip.is_none_or(|d| d.1 < amount) {
                dip = Some((grey, amount.min(1.0)));
            }
        };
        let grey = |j: Join| match j {
            Join::FadeBlack(d) if d > 0.0 => Some((0.0, d * 0.5)),
            Join::FadeWhite(d) if d > 0.0 => Some((1.0, d * 0.5)),
            _ => None,
        };
        let i = main.shot;
        if i > 0
            && let Some((g, half)) = grey(self.shots[i].join)
        {
            add(g, 1.0 - main.t / half);
        }
        if let Some((g, half)) = self.shots.get(i + 1).and_then(|s| grey(s.join)) {
            add(g, 1.0 - (self.shots[i].secs - main.t) / half);
        }
        if self.open > 0.0 {
            add(0.0, 1.0 - t / self.open);
        }
        if self.close > 0.0 {
            add(0.0, 1.0 - (end - t) / self.close);
        }
        Some(Moment { main, over, dip })
    }
}

/// A kid's place at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub pos: [f32; 3],
    /// Radians about +Y; a kid faces -Z at 0. `None` keeps the scene's facing.
    pub yaw: Option<f32>,
    /// Units per second along the ground.
    pub speed: f32,
    /// Ground covered since the shot began, for stepping in time with the feet.
    pub walked: f32,
}

/// Heading that faces along `d`.
fn facing(d: Vec3) -> f32 {
    (-d.x).atan2(-d.z)
}

impl Role {
    /// Where the path puts the kid `t` seconds into the shot; `None` without a path.
    pub fn place(&self, t: f32) -> Option<Place> {
        let m = &self.path;
        let first = m.first()?;
        let still = |i: usize| {
            let yaw = m[i].yaw_deg.map(f32::to_radians).or_else(|| {
                // Standing at an end, keep facing the way the walk begins or ended.
                if m.len() < 2 {
                    return None;
                }
                let (a, b) = if i == 0 { (0, 1) } else { (i - 1, i) };
                let d = (Vec3::from(m[b].pos) - Vec3::from(m[a].pos)) * Vec3::new(1.0, 0.0, 1.0);
                (d.length_squared() > 1e-6).then(|| facing(d))
            });
            Place { pos: m[i].pos, yaw, speed: 0.0, walked: self.walked_to(i, 0.0) }
        };
        if t <= first.t || m.len() == 1 {
            return Some(still(0));
        }
        let i = m.partition_point(|k| k.t <= t) - 1;
        if i + 1 >= m.len() {
            return Some(still(m.len() - 1));
        }
        let u = (t - m[i].t) / (m[i + 1].t - m[i].t).max(1e-4);
        let pos = self.curve(i, u);
        let h = 0.01;
        let ahead = self.curve(i, (u + h).min(1.0)) - self.curve(i, (u - h).max(0.0));
        let flat = ahead * Vec3::new(1.0, 0.0, 1.0);
        let speed = flat.length() / (((u + h).min(1.0) - (u - h).max(0.0)) * (m[i + 1].t - m[i].t)).max(1e-4);
        let along = (flat.length_squared() > 1e-8).then(|| facing(flat));
        let yaw = match (m[i].yaw_deg, m[i + 1].yaw_deg) {
            (Some(a), Some(b)) => Some(turn(a.to_radians(), b.to_radians(), u)),
            (Some(a), None) => along.map(|w| turn(a.to_radians(), w, (u * 4.0).min(1.0))).or(Some(a.to_radians())),
            (None, Some(b)) => along.map(|w| turn(w, b.to_radians(), ((u - 0.75) * 4.0).max(0.0))).or(Some(b.to_radians())),
            (None, None) => along,
        };
        Some(Place { pos: pos.to_array(), yaw, speed, walked: self.walked_to(i, u) })
    }

    fn curve(&self, i: usize, u: f32) -> Vec3 {
        let m = &self.path;
        let p = |j: usize| Vec3::from(m[j].pos);
        let (b, c) = (p(i), p(i + 1));
        let (tb, tc) = (m[i].t, m[i + 1].t);
        let span = (tc - tb).max(1e-4);
        // A straight line between two marks; a curve through three or more.
        let m0 = if i > 0 { (c - p(i - 1)) * (span / (tc - m[i - 1].t).max(1e-4)) } else { c - b };
        let m1 = if i + 2 < m.len() { (p(i + 2) - b) * (span / (m[i + 2].t - tb).max(1e-4)) } else { c - b };
        let (u2, u3) = (u * u, u * u * u);
        b * (2.0 * u3 - 3.0 * u2 + 1.0) + m0 * (u3 - 2.0 * u2 + u) + c * (3.0 * u2 - 2.0 * u3) + m1 * (u3 - u2)
    }

    /// Ground covered up to `u` of the way from mark `i` to the next.
    fn walked_to(&self, i: usize, u: f32) -> f32 {
        const STEPS: usize = 16;
        let flat = |a: Vec3, b: Vec3| ((b - a) * Vec3::new(1.0, 0.0, 1.0)).length();
        let leg = |j: usize, to: f32| {
            let mut prev = self.curve(j, 0.0);
            (1..=STEPS)
                .map(|k| {
                    let p = self.curve(j, to * k as f32 / STEPS as f32);
                    let d = flat(prev, p);
                    prev = p;
                    d
                })
                .sum::<f32>()
        };
        (0..i).map(|j| leg(j, 1.0)).sum::<f32>() + if u > 0.0 && i + 1 < self.path.len() { leg(i, u) } else { 0.0 }
    }

    /// The emote playing at `t`, if any.
    pub fn act_at(&self, t: f32) -> Option<&Act> {
        self.acts.iter().filter(|a| a.start <= t && t < a.start + a.secs).max_by(|a, b| a.start.total_cmp(&b.start))
    }
}

/// Between two headings, the short way round.
fn turn(a: f32, b: f32, t: f32) -> f32 {
    let d = (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    a + d * t.clamp(0.0, 1.0)
}

/// Which clip of an act plays, and how long it has been playing at normal speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipTime<'a> {
    pub clip: &'a ClipRef,
    pub secs: f32,
    /// The last clip: it may loop.
    pub last: bool,
}

/// Finds the clip playing `secs` into `clips` played one after the other. `lengths` gives each
/// clip's duration at normal speed.
pub fn clip_at(clips: &[ClipRef], secs: f32, lengths: impl Fn(&ClipRef) -> f32) -> Option<ClipTime<'_>> {
    let mut left = secs.max(0.0);
    let n = clips.len();
    for (i, clip) in clips.iter().enumerate() {
        let len = lengths(clip).max(1e-3);
        if i + 1 == n || left < len {
            return Some(ClipTime { clip, secs: left, last: i + 1 == n });
        }
        left -= len;
    }
    None
}

impl Act {
    /// Seconds of clip time played when the shot is `shot_t` in.
    pub fn played(&self, shot_t: f32) -> f32 {
        ((shot_t - self.start).max(0.0) + self.trim) * self.speed.max(0.05)
    }

    /// `lengths` gives each clip's duration at normal speed.
    pub fn clip_at(&self, shot_t: f32, lengths: impl Fn(&ClipRef) -> f32) -> Option<ClipTime<'_>> {
        clip_at(&self.clips, self.played(shot_t), lengths)
    }
}

impl Shot {
    /// Kids this shot hides.
    pub fn hides(&self, kid: u64) -> bool {
        self.role(kid).is_some_and(|r| r.hidden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CameraTrack;
    use crate::model::{Mark, ShotLook};

    fn shot(id: u64, secs: f32, join: Join) -> Shot {
        Shot { id, name: format!("Shot {id}"), scene: 1, secs, join, camera: CameraTrack::default(), roles: vec![], look: ShotLook::default() }
    }

    fn film(shots: Vec<Shot>) -> Film {
        Film { shots, ..Film::default() }
    }

    #[test]
    fn cuts_change_on_the_frame() {
        let f = film(vec![shot(1, 2.0, Join::Cut), shot(2, 3.0, Join::Cut)]);
        assert_eq!(f.secs(), 5.0);
        assert_eq!(f.frames(), 150);
        assert_eq!(f.at(1.99).unwrap().main.shot, 0);
        let m = f.at(2.0).unwrap();
        assert_eq!((m.main.shot, m.main.t), (1, 0.0));
        assert_eq!(f.at(99.0).unwrap().main.shot, 1, "past the end rests on the last frame");
        assert!(film(vec![]).at(0.0).is_none());
    }

    #[test]
    fn crossfades_overlap_and_shorten_the_film() {
        let f = film(vec![shot(1, 4.0, Join::Cut), shot(2, 4.0, Join::Crossfade(1.0))]);
        assert_eq!(f.secs(), 7.0);
        let m = f.at(3.5).unwrap();
        assert_eq!(m.main, ShotTime { shot: 0, t: 3.5 });
        let (over, mix) = m.over.unwrap();
        assert_eq!((over.shot, over.t, mix), (1, 0.5, 0.5));
        // A crossfade longer than the shots is cut down.
        let f = film(vec![shot(1, 1.0, Join::Cut), shot(2, 1.0, Join::Crossfade(5.0)), shot(3, 1.0, Join::Crossfade(5.0))]);
        for i in 0..200 {
            let m = f.at(i as f32 * 0.01).unwrap();
            assert!(m.main.t >= 0.0 && m.main.t <= 1.0 + 1e-4);
        }
    }

    #[test]
    fn dips_reach_full_black_at_the_join() {
        let f = Film { open: 1.0, close: 1.0, ..film(vec![shot(1, 4.0, Join::Cut), shot(2, 4.0, Join::FadeBlack(1.0))]) };
        assert!(f.at(4.0).unwrap().dip.unwrap().1 > 0.99);
        assert!(f.at(3.75).unwrap().dip.unwrap().1 < 0.6);
        assert!(f.at(2.0).unwrap().dip.is_none());
        assert!(f.at(0.0).unwrap().dip.unwrap().1 > 0.99);
        assert!(f.at(8.0).unwrap().dip.unwrap().1 > 0.99);
    }

    #[test]
    fn kids_walk_their_path_facing_forward() {
        let mark = |t: f32, x: f32, z: f32| Mark { t, pos: [x, 0.0, z], yaw_deg: None };
        let role = Role { path: vec![mark(1.0, 0.0, 0.0), mark(3.0, 0.0, -20.0), mark(5.0, 20.0, -20.0)], ..Role::new(1) };
        let p = role.place(2.0).unwrap();
        assert!(p.yaw.unwrap().abs() < 0.6, "walking toward -Z faces 0: {p:?}");
        assert!(p.speed > 5.0 && p.speed < 16.0, "{p:?}");
        assert_eq!(role.place(0.0).unwrap().speed, 0.0);
        let end = role.place(9.0).unwrap();
        assert_eq!(end.pos, [20.0, 0.0, -20.0]);
        // Walking toward +X is a quarter turn clockwise seen from above.
        assert!((end.yaw.unwrap() + std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{end:?}");
        assert!(end.walked > 39.0 && end.walked < 50.0);
        let mut prev = role.place(0.0).unwrap();
        for i in 1..180 {
            let now = role.place(i as f32 / 30.0).unwrap();
            assert!(now.walked + 1e-3 >= prev.walked);
            assert!(Vec3::from(now.pos).distance(Vec3::from(prev.pos)) < 1.0);
            prev = now;
        }
    }

    #[test]
    fn an_intro_hands_over_to_its_loop() {
        let c = |n: &str| ClipRef { pack: "p".into(), name: n.into() };
        let act = Act { id: 1, start: 1.0, secs: 9.0, label: String::new(), clips: vec![c("in"), c("body")], speed: 2.0, looping: true, trim: 0.0, effects: true };
        let len = |c: &ClipRef| if c.name == "in" { 2.0 } else { 4.0 };
        assert_eq!(act.clip_at(1.5, len).unwrap().clip.name, "in");
        let b = act.clip_at(2.5, len).unwrap();
        assert_eq!((b.clip.name.as_str(), b.secs, b.last), ("body", 1.0, true));
        assert_eq!(act.clip_at(6.0, len).unwrap().secs, 8.0, "the caller wraps the loop");
    }
}

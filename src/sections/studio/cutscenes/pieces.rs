//! Pieces of the level a timeline moves: doors that open, platforms that rise, things carried
//! along a rail. Each group of objects goes together, as the game moves the group's node.

use data::game::timeline::{Step, What};
use glam::{Mat4, Quat, Vec3};

/// Objects of the level (indices into its objects) a timeline moves, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub objects: Vec<usize>,
    pub shifts: Vec<Shift>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shift {
    pub at: f32,
    pub secs: f32,
    pub how: How,
}

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// To a place of the level, in metres: its position, turn and size as `takes` says, slowing
    /// at the start and the end as `ease` says.
    To { to: Mat4, takes: [bool; 3], ease: [bool; 2] },
    /// Along a line of points, in metres, keeping its turn and size.
    Along(Vec<Vec3>),
}

/// The pieces a timeline moves, each group once with its moves in time order.
pub fn pieces(steps: &[Step]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for s in steps {
        let (objects, how, secs) = match &s.what {
            What::Carry { objects, to, secs, takes, ease } => (objects, How::To { to: *to, takes: *takes, ease: *ease }, *secs),
            What::Rail { objects, points, secs } => (objects, How::Along(points.clone()), *secs),
            _ => continue,
        };
        let shift = Shift { at: s.at, secs, how };
        match out.iter_mut().find(|p| p.objects == *objects) {
            Some(p) => p.shifts.push(shift),
            None => out.push(Piece { objects: objects.clone(), shifts: vec![shift] }),
        }
    }
    for p in &mut out {
        p.shifts.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    out
}

impl Piece {
    /// Whether it has moved at all by `t`.
    pub fn started(&self, t: f32) -> bool {
        self.shifts.first().is_some_and(|s| s.at <= t)
    }

    /// Where the group's first object is at `t` (level space), from `own`, where the level puts
    /// it. A move started before the last is over takes over from where the piece had got to.
    pub fn at(&self, t: f32, own: Mat4) -> Mat4 {
        let mut now = own;
        for s in self.shifts.iter().take_while(|s| s.at <= t) {
            let u = if s.secs > 0.0 { ((t - s.at) / s.secs).clamp(0.0, 1.0) } else { 1.0 };
            now = match &s.how {
                How::To { to, takes, ease } => toward(now, *to, *takes, eased(u, *ease)),
                How::Along(points) => {
                    let (size, turn, _) = now.to_scale_rotation_translation();
                    Mat4::from_scale_rotation_translation(size, turn, along(points, u))
                }
            };
        }
        now
    }
}

/// Part of the way from `from` to `to`, `u` from 0 to 1, in what `takes` says.
fn toward(from: Mat4, to: Mat4, takes: [bool; 3], u: f32) -> Mat4 {
    let (s0, r0, p0) = from.to_scale_rotation_translation();
    let (s1, r1, p1) = to.to_scale_rotation_translation();
    let pos = if takes[0] { p0.lerp(p1, u) } else { p0 };
    let turn: Quat = if takes[1] { r0.slerp(r1, u) } else { r0 };
    let size = if takes[2] { s0.lerp(s1, u) } else { s0 };
    Mat4::from_scale_rotation_translation(size, turn, pos)
}

fn eased(u: f32, [slow_in, slow_out]: [bool; 2]) -> f32 {
    match (slow_in, slow_out) {
        (true, true) => u * u * (3.0 - 2.0 * u),
        (true, false) => u * u,
        (false, true) => 1.0 - (1.0 - u) * (1.0 - u),
        (false, false) => u,
    }
}

/// A point `u` (0 to 1) along a line of points, by length.
fn along(points: &[Vec3], u: f32) -> Vec3 {
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = u.clamp(0.0, 1.0) * total;
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if left <= d {
            return w[0].lerp(w[1], left / d.max(1e-6));
        }
        left -= d;
    }
    points.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(at: f32, what: What) -> Step {
        Step { at, what }
    }

    #[test]
    fn a_door_slides_and_comes_back_along_a_rail() {
        let up = Mat4::from_translation(Vec3::new(0.0, 4.0, 0.0)) * Mat4::from_rotation_y(1.0);
        let steps = [
            step(1.0, What::Carry { objects: vec![3, 4], to: up, secs: 2.0, takes: [true, false, false], ease: [false, false] }),
            step(5.0, What::Rail { objects: vec![3, 4], points: vec![Vec3::new(0.0, 4.0, 0.0), Vec3::new(10.0, 4.0, 0.0)], secs: 1.0 }),
            step(2.0, What::Carry { objects: vec![9], to: up, secs: 0.0, takes: [true, true, false], ease: [true, true] }),
        ];
        let p = pieces(&steps);
        assert_eq!(p.len(), 2);
        let own = Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0));
        let door = &p[0];
        assert!(!door.started(0.5) && door.at(0.5, own) == own);
        // Halfway up, not turned: only the position is taken.
        let half = door.at(2.0, own);
        assert!((half.w_axis.y - 2.0).abs() < 1e-4 && (half.x_axis.x - 1.0).abs() < 1e-4);
        assert!((door.at(4.0, own).w_axis.y - 4.0).abs() < 1e-4);
        // Then along the rail.
        assert!((door.at(5.5, own).w_axis.x - 5.0).abs() < 1e-3);
        assert!((door.at(9.0, own).w_axis.x - 10.0).abs() < 1e-3);
        // At once, turned as well.
        let gate = p[1].at(2.0, own);
        assert!((gate.x_axis.x - 1.0f32.cos()).abs() < 1e-4 && (gate.w_axis.y - 4.0).abs() < 1e-4);
    }
}

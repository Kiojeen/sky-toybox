//! Rooms: where to stand in one, and what is between the camera and the thing it looks at.

use super::{Selection, Stage};
use crate::core::project::{Project, Scene};
use data::scene::LEVEL_SCALE;
use glam::Vec3;

/// The pieces of the level that hide what the camera looks at, as they were found for a view.
#[derive(Default)]
pub(super) struct InTheWay {
    /// Eye, target, scene and number of hidden pieces it was found for.
    of: Option<(Vec3, Vec3, u64, usize)>,
    pieces: Vec<usize>,
}

impl Stage {
    /// Level pieces between the camera and what it looks at, such as the walls and ceiling of a
    /// room seen from outside. The ground it looks at is never one of them.
    pub fn in_the_way(&mut self, scene: &Scene) -> &[usize] {
        const MOST: usize = 8;
        let (eye, target) = (self.camera.eye(), self.camera.target);
        let hidden = scene.level.as_ref().map_or(0, |l| l.hidden.len());
        let of = Some((eye, target, scene.id, hidden));
        if !self.is_set_up(scene) {
            self.in_the_way.pieces.clear();
            self.in_the_way.of = None;
        } else if self.in_the_way.of != of {
            let all = eye - target;
            let dir = all.normalize_or(Vec3::Y);
            let mut skip: Vec<usize> = (0..scene.props.len()).collect();
            let ground = self.render.pick_without(target, -Vec3::Y, &skip).map(|(i, _)| i);
            skip.extend(ground);
            let mut found = Vec::new();
            while found.len() < MOST
                && let Some((i, t)) = self.render.pick_without(target, dir, &skip)
                && t < all.length()
            {
                skip.push(i);
                if let Selection::Piece(p) = self.set.selection_at(i) {
                    found.push(p);
                }
            }
            self.in_the_way = InTheWay { of, pieces: found };
        }
        &self.in_the_way.pieces
    }

    /// Whether `p` and `room` around it are well inside the picture. Walls are not looked at.
    pub fn sees(&self, p: Vec3, room: f32) -> bool {
        let to = p - self.camera.eye();
        let (right, up, back) = self.camera.basis();
        let far = -to.dot(back);
        let half = (self.camera.fov_deg.to_radians() * 0.5).tan() * far;
        far > room && [right, up].iter().all(|by| to.dot(*by).abs() + room < half)
    }

    /// How far something as wide as a kid can go from `at` towards `dir`, at most `most`. A single
    /// ray would slip out through a window.
    fn clear(&self, at: Vec3, dir: Vec3, most: f32) -> f32 {
        const WIDE: f32 = 4.0;
        let side = dir.cross(Vec3::Y).normalize_or(Vec3::X) * WIDE;
        let up = side.cross(dir).normalize_or(Vec3::Y) * WIDE;
        let ray = |o: Vec3| self.render.pick(at, dir * most + o).map_or(most, |(_, t)| t * (dir * most + o).length());
        [Vec3::ZERO, side, -side, up, -up].into_iter().map(ray).fold(most, f32::min)
    }

    /// A spot on the floor that can be seen from `near`, with as much room behind it as there is,
    /// and the direction to look in from there.
    fn open_spot_by(&self, near: Vec3) -> Option<(Vec3, Vec3)> {
        const HEAD: Vec3 = Vec3::new(0.0, LEVEL_SCALE, 0.0);
        let sides = |n: usize| {
            (0..n).map(move |i| {
                let a = i as f32 * std::f32::consts::TAU / n as f32;
                Vec3::new(a.sin(), 0.0, a.cos())
            })
        };
        let see = |at: Vec3, d: Vec3, most: f32| self.render.pick(at, d).map_or(most, |(_, t)| t.min(most));
        let spots = [12.0, 24.0, 40.0, 60.0].into_iter().flat_map(|r| sides(12).map(move |d| (d, r)));
        let best = spots
            .filter_map(|(d, r)| {
                let p = near + d * r;
                let y = self.floor(p.x, p.z, near.y + 0.8 * LEVEL_SCALE).filter(|y| (y - near.y).abs() < 1.2 * LEVEL_SCALE)?;
                let at = Vec3::new(p.x, y, p.z);
                // Nothing in between but the shrine itself.
                if see(at + HEAD, -d, r) < r - 0.8 * LEVEL_SCALE {
                    return None;
                }
                Some((at, sides(8).map(|d| see(at + HEAD, d, 50.0)).sum::<f32>()))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        // Room for the camera counts more than the view ahead.
        let room = |d: &Vec3| self.clear(best + HEAD, -*d, 50.0) + 0.3 * self.clear(best + HEAD, *d, 90.0);
        let look = sides(24).max_by(|a, b| room(a).total_cmp(&room(b)))?;
        // A few steps ahead, so that the camera gets the length of the room.
        let on = self.clear(best + HEAD, look, 60.0) * 0.5;
        let there = best + look * on;
        let there = self.floor(there.x, there.z, best.y + 3.0).filter(|y| (y - best.y).abs() < 3.0).map(|y| Vec3::new(there.x, y, there.z));
        Some((there.unwrap_or(best), look))
    }

    /// Stands the kid on the ground by `near` and looks at it from behind, towards `look`, or
    /// into the room when that is the same spot.
    pub fn stand_by(&mut self, project: &mut Project, near: Vec3, look: Vec3) {
        let floor = |x: f32, z: f32, y: f32| self.render.map_floor_height_at(x, z, y);
        let to = ((look - near) * Vec3::new(1.0, 0.0, 1.0)).try_normalize();
        let inside = if to.is_none() { self.open_spot_by(near) } else { None };
        let ahead = to.or(inside.map(|i| i.1)).unwrap_or(Vec3::Z);
        // Beside the shrine rather than inside it.
        let spots = [1.6, 2.4, 1.0, -1.6].map(|k| near + ahead * k * LEVEL_SCALE);
        let beside = || spots.into_iter().find_map(|p| floor(p.x, p.z, near.y + 1.2 * LEVEL_SCALE).filter(|y| *y > near.y - 2.0 * LEVEL_SCALE).map(|y| Vec3::new(p.x, y, p.z)));
        let at = inside.map(|i| i.0).or_else(beside);
        let at = at.or_else(|| super::level::find_spawn_point(floor, self.set().start().and_then(|s| s.1)).map(Vec3::from)).unwrap_or(near);
        let yaw = ahead.x.atan2(ahead.z);
        if let Some(k) = project.kid_mut() {
            (k.at.offset, k.at.yaw_deg) = (at.to_array(), yaw.to_degrees());
        }
        self.selection = Selection::Kid;
        self.camera.target = at + Vec3::Y * 7.0 + if inside.is_some() { Vec3::ZERO } else { ahead * 6.0 };
        // The camera stays on this side of walls and ceilings. From right behind the kid and from
        // above is best, and worth a little distance.
        const MOST: f32 = 62.0;
        let mut best = (0.0, 0.0, 0.42, MOST);
        for side in [0.0, 0.35, -0.35, 0.7, -0.7, 1.1, -1.1, 1.6, -1.6, 2.2, -2.2] {
            for pitch in [0.42, 0.32, 0.22, 0.12_f32] {
                (self.camera.yaw, self.camera.pitch) = (yaw + std::f32::consts::PI + side, pitch);
                let (_, _, back) = self.camera.basis();
                let far = self.clear(self.camera.target, back, MOST);
                let worth = far * (1.0 + pitch) * (1.0 - 0.12 * side.abs());
                if worth > best.0 {
                    best = (worth, self.camera.yaw, pitch, far);
                }
            }
        }
        (self.camera.yaw, self.camera.pitch) = (best.1, best.2);
        self.camera.distance = (best.3 * 0.94).max(8.0);
    }
}

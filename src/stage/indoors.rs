//! Rooms: where to stand in one, and what is between the camera and the thing it looks at.

use super::{Selection, Stage};
use crate::core::project::Scene;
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
                // Nothing in between.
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

    /// Turns the camera to the side with the most room behind it, where a wall or a rock is between
    /// it and the kid that just arrived. Returns how far back it could go.
    fn turn_to_room(&mut self) -> f32 {
        let (yaw, pitch, want) = (self.camera.yaw, self.camera.pitch, self.camera.distance);
        let mut best = (0.0, yaw, pitch, want);
        for step in 0..24 {
            // Nearest to the side it was on first.
            let side = std::f32::consts::TAU / 24.0 * (step + 1) as f32 / 2.0 * if step % 2 == 0 { -1.0 } else { 1.0 };
            let side = if step == 0 { 0.0 } else { side };
            for pitch in [pitch, 0.42, 0.32, 0.22, 0.12] {
                (self.camera.yaw, self.camera.pitch) = (yaw + side, pitch);
                let (_, _, back) = self.camera.basis();
                let far = self.clear(self.camera.target, back, want);
                let worth = far * (1.0 + 0.5 * pitch) * (1.0 - 0.06 * side.abs());
                if worth > best.0 {
                    best = (worth, yaw + side, pitch, far);
                }
            }
        }
        (self.camera.yaw, self.camera.pitch) = (best.1, best.2);
        best.3
    }

    /// After a level is opened: makes sure that the kid at `at` can be seen, also in a room. In a
    /// corner it gets another spot nearby, which is returned.
    pub(super) fn come_in(&mut self, at: Vec3) -> Option<Vec3> {
        const TIGHT: f32 = 24.0;
        let (_, _, back) = self.camera.basis();
        let want = self.camera.distance;
        if self.clear(self.camera.target, back, want) >= want {
            return None;
        }
        let mut far = self.turn_to_room();
        let mut moved = None;
        if far < TIGHT
            && let Some((spot, look)) = self.open_spot_by(at)
        {
            self.camera.target = spot + Vec3::Y * 7.8;
            self.camera.yaw = look.x.atan2(look.z) + std::f32::consts::PI;
            far = self.turn_to_room();
            moved = Some(spot);
        }
        self.camera.distance = (far * 0.94).clamp(8.0, want);
        moved
    }
}

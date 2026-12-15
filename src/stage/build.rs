//! Working on several props at once, and the rules of a shared space: a grid, turns in steps,
//! items that keep their size and belong on floors or walls.

use super::gizmo::Lens;
use super::{Selection, Stage};
use crate::core::Library;
use crate::core::project::{Project, Scene};
use data::scene::{LEVEL_SCALE, MapMeshPlacement, SpaceItem};
use egui::{Color32, Painter, Pos2, Stroke, vec2};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use spaces::limits::start;
use spaces::{Item, Items};
use std::sync::Arc;

/// The game's building grid in studio units.
pub const STEP: f32 = LEVEL_SCALE / spaces::GRID;
/// Turns of items go in sixteenths of a circle.
pub const TURN: f32 = 22.5;

/// Half the width of a middling picture, in studio units: how far around a spot a wall is felt.
const REACH: f32 = 0.45 * LEVEL_SCALE;

/// Set while a shared space is on the stage. Only its items can be picked then.
pub struct Build {
    /// Moves and turns go in steps. Holding Ctrl does the opposite.
    pub snap: bool,
    /// A point of the grid, in studio units.
    pub grid: Vec3,
    /// Items and kids get an even light, so that they can be told apart in a dark room.
    pub bright: bool,
    pub items: Arc<Items>,
}

impl Build {
    /// Belongs on a wall.
    fn wall_item(&self, p: &MapMeshPlacement) -> Option<&Item> {
        self.item(p).filter(|i| i.wall)
    }

    pub fn item(&self, p: &MapMeshPlacement) -> Option<&Item> {
        p.item.as_ref().and_then(|i| self.items.get(&i.name))
    }
}

/// The turn of a thing on a wall that faces `yaw`, with its back to the wall and its top edge up,
/// then rolled by `roll` degrees.
pub fn hung(yaw: f32, roll: f32) -> Quat {
    let up = Quat::from_mat3(&Mat3::from_cols(-Vec3::X, Vec3::Z, Vec3::Y));
    Quat::from_rotation_y(yaw.to_radians()) * up * Quat::from_rotation_y(roll.to_radians())
}

/// The way a wall item faces and its roll, when it hangs: what [`hung`] was made from.
pub fn hangs_at(p: &MapMeshPlacement, item: &Item) -> Option<(f32, f32)> {
    let turn = turn_of(p) * start(item.turn).inverse();
    let out = turn * Vec3::Y;
    if !item.wall || out.y.abs() > 0.5 {
        return None;
    }
    let yaw = out.x.atan2(out.z).to_degrees();
    let roll = (hung(yaw, 0.0).inverse() * turn).to_euler(EulerRot::YXZ).0.to_degrees();
    Some((yaw, roll))
}

/// The yaw at which something that faces -Z faces `dir`.
pub fn facing(dir: Vec3) -> f32 {
    (-dir.x).atan2(-dir.z).to_degrees()
}

/// How something flat leans on a wall felt at these points, each the distance along the wall and
/// how far the wall comes out there: its slope, and how far it has to come out to clear the wall.
fn lean_on(felt: &[[f32; 2]]) -> (f32, f32) {
    let wide: f32 = felt.iter().map(|[x, _]| x * x).sum();
    let mid = felt.iter().map(|[_, d]| d).sum::<f32>() / felt.len().max(1) as f32;
    let slope = if wide > 0.0 { felt.iter().map(|[x, d]| x * (d - mid)).sum::<f32>() / wide } else { 0.0 };
    let slope = slope.clamp(-1.0, 1.0);
    (slope, felt.iter().map(|[x, d]| d - slope * x).fold(0.0, f32::max))
}

/// Steps that moves and turns go in.
pub(super) struct Steps {
    by: f32,
    pub(super) turn: f32,
    /// A point of the grid. Without one, steps are counted from where a drag began.
    at: Option<Vec3>,
}

impl Steps {
    /// How far to go along axis `i` from `start` when the hand went `by`.
    pub(super) fn along(&self, start: Vec3, i: usize, by: f32) -> f32 {
        let from = self.at.map_or(0.0, |g| start[i] - g[i]);
        ((from + by) / self.by).round() * self.by - from
    }

    /// Nearest grid point beside `p`, at the same height.
    pub(super) fn beside(&self, p: Vec3) -> Vec3 {
        let g = self.at.unwrap_or(Vec3::ZERO);
        let one = |v: f32, g: f32| g + ((v - g) / self.by).round() * self.by;
        Vec3::new(one(p.x, g.x), p.y, one(p.z, g.z))
    }
}

pub fn turn_of(p: &MapMeshPlacement) -> Quat {
    Quat::from_euler(EulerRot::YXZ, p.rot_y_deg.to_radians(), p.rot_x_deg.to_radians(), p.rot_z_deg.to_radians())
}

pub fn set_turn(p: &mut MapMeshPlacement, turn: Quat) {
    let (y, x, z) = turn.to_euler(EulerRot::YXZ);
    (p.rot_y_deg, p.rot_x_deg, p.rot_z_deg) = (super::gizmo::tidy(y), super::gizmo::tidy(x), super::gizmo::tidy(z));
}

/// An item of a shared space as the stage draws it: its mesh at the size the game gives it.
pub fn placeable(item: &Item, at: Vec3, turn: Quat, kept: SpaceItem) -> MapMeshPlacement {
    let mut p = MapMeshPlacement {
        mesh_name: item.mesh.clone(),
        diffuse_tex: item.texture.clone(),
        paint_tex: item.paint.clone(),
        tint: [1.0; 3],
        target_height: None,
        offset: at.to_array(),
        surface: Some(item.surface),
        label: Some(item.title.clone()),
        ..Default::default()
    };
    set_turn(&mut p, turn);
    stretch(&mut p, item, kept.stretch);
    p.item = Some(Box::new(kept));
    p
}

/// Gives a building block another width, height and depth.
pub fn stretch(p: &mut MapMeshPlacement, item: &Item, by: [f32; 3]) {
    p.world_matrix = Some(Mat4::from_scale(Vec3::from(item.scale) * Vec3::from(by) * LEVEL_SCALE).to_cols_array());
    if let Some(i) = &mut p.item {
        i.stretch = by;
    }
}

/// A new item, turned from how it starts out.
pub fn fresh(item: &Item, at: Vec3, turn: Quat) -> MapMeshPlacement {
    placeable(item, at, turn * start(item.turn), SpaceItem::new(&item.id))
}

impl Stage {
    pub(super) fn steps(&self, held: bool) -> Option<Steps> {
        match &self.build {
            Some(b) => (b.snap != held).then_some(Steps { by: STEP, turn: TURN, at: Some(b.grid) }),
            None => held.then_some(Steps { by: 1.0, turn: 15.0, at: None }),
        }
    }

    /// A spot on the ground moved to the grid, when there is one.
    pub(super) fn beside(&self, at: [f32; 3]) -> Vec3 {
        let p = Vec3::from(at);
        match self.steps(false) {
            Some(s) if self.build.is_some() => {
                let q = s.beside(p);
                Vec3::new(q.x, self.floor(q.x, q.z, p.y + 3.0).filter(|y| (y - p.y).abs() < 3.0).unwrap_or(p.y), q.z)
            }
            _ => p,
        }
    }

    // ---- several props ----

    /// The selected props, the one with the handles first.
    pub fn chosen(&self) -> Vec<usize> {
        let Selection::Prop(first) = self.selection else { return Vec::new() };
        match &self.also {
            (of, rest) if *of == first => std::iter::once(first).chain(rest.iter().copied().filter(|i| *i != first)).collect(),
            _ => vec![first],
        }
    }

    /// Selects these props; none selects the kid.
    pub fn choose(&mut self, props: &[usize]) {
        match props.split_first() {
            Some((first, rest)) => {
                self.selection = Selection::Prop(*first);
                self.also = (*first, rest.to_vec());
            }
            None => self.selection = Selection::Kid,
        }
    }

    /// Selects prop `i`, or with `add` takes it into the selection or out of it.
    pub fn choose_one(&mut self, i: usize, add: bool) {
        let mut now = if add { self.chosen() } else { Vec::new() };
        match now.iter().position(|c| *c == i) {
            Some(at) => {
                now.remove(at);
            }
            // The newest gets the handles.
            None => now.insert(0, i),
        }
        self.choose(&now);
    }

    /// Removes the selected props that are not locked.
    pub(super) fn delete_chosen(&mut self, scene: &mut Scene) {
        let gone = self.chosen();
        let before = scene.props.len();
        let mut i = 0;
        scene.props.retain(|p| {
            i += 1;
            p.locked || !gone.contains(&(i - 1))
        });
        if scene.props.len() == before {
            self.notes.push(Ok("What is selected is locked. Unlock it to delete it.".into()));
            return;
        }
        self.selection = Selection::Kid;
    }

    /// Copies the selected props beside themselves and selects the copies.
    pub(super) fn duplicate_chosen(&mut self, scene: &mut Scene) {
        let chosen = self.chosen();
        let by = if self.build.is_some() { self.next_to(scene, &chosen) } else { Vec3::X * 3.0 };
        let mut made = Vec::new();
        for i in chosen {
            let Some(mut p) = scene.props.get(i).cloned() else { continue };
            p.offset = (Vec3::from(p.offset) + by).to_array();
            p.locked = false;
            made.push(scene.props.len());
            scene.props.push(p);
        }
        self.choose(&made);
    }

    /// How far copies of these props go to stand free of them: to the right as the camera sees
    /// it, by as many steps of the grid as they are wide. Along the wall for what hangs on one.
    fn next_to(&self, scene: &Scene, props: &[usize]) -> Vec3 {
        let (right, _, _) = self.camera.basis();
        if let [one] = props
            && let Some(p) = scene.props.get(*one)
            && let Some((yaw, _)) = self.build.as_ref().and_then(|b| hangs_at(p, b.wall_item(p)?))
        {
            let along = Quat::from_rotation_y(yaw.to_radians()) * Vec3::X;
            let wide = self.render.map_layer_world_bounds().into_iter().find(|(n, ..)| n == one).map_or(Vec3::ONE, |(_, a, b)| b - a);
            return along * along.dot(right).signum() * (wide * along.abs()).element_sum();
        }
        let i = if right.x.abs() > right.z.abs() { 0 } else { 2 };
        let boxes = self.render.map_layer_world_bounds().into_iter().filter(|(n, ..)| props.contains(n));
        let (lo, hi) = boxes.fold((f32::MAX, f32::MIN), |(lo, hi), (_, a, b)| (lo.min(a[i]), hi.max(b[i])));
        let mut by = Vec3::ZERO;
        by[i] = right[i].signum() * ((hi - lo).max(STEP) / STEP).ceil() * STEP;
        by
    }

    // ---- floors and walls ----

    /// Highest ground under a point, as if the props in `skip` were not there.
    pub fn floor_without(&self, x: f32, z: f32, max_y: f32, skip: &[usize]) -> Option<f32> {
        self.render.map_floor_height_without(x, z, max_y, skip)
    }

    /// The wall under a point of the view: a spot on it and the turn of what hangs there.
    pub(super) fn wall_at(&self, lens: &Lens, p: Pos2, skip: &[usize]) -> Option<(Vec3, Quat)> {
        let rays = [p, p + vec2(5.0, 0.0), p + vec2(0.0, 5.0)].map(|p| lens.ray(p));
        self.wall_by(lens.eye, rays, skip).map(|(at, turn, _)| (at, turn))
    }

    /// The wall that three rays close to each other meet. Last comes how uneven the wall is there,
    /// holes such as windows included.
    fn wall_by(&self, eye: Vec3, rays: [(Vec3, Vec3); 3], skip: &[usize]) -> Option<(Vec3, Quat, f32)> {
        let [a, b, c] = rays.map(|(from, dir)| self.render.pick_without(from, dir, skip).map(|(_, t)| from + dir * t));
        let (a, b, c) = (a?, b?, c?);
        let mut n = (b - a).cross(c - a).normalize_or_zero();
        if n.dot(eye - a) < 0.0 {
            n = -n;
        }
        // Steeper than about 60 degrees. The three points must be on one wall, not round a corner.
        let one = b.distance(a).max(c.distance(a)) < 0.2 * a.distance(eye);
        if n.length_squared() < 0.5 || n.y.abs() > 0.5 || !one {
            return None;
        }
        // Walls of rooms are seldom flat. Feel about where the corners of a picture will be.
        let out = Vec3::new(n.x, 0.0, n.z).normalize();
        let along = Vec3::Y.cross(out);
        let (mut felt, mut holes) = (vec![[0.0, 0.0]], 0.0);
        for x in [-REACH, 0.0, REACH] {
            for y in [-REACH, 0.0, REACH] {
                let from = a + along * x + Vec3::Y * y + out * REACH;
                if let Some((_, t)) = self.render.pick_without(from, -out, skip)
                    && t < 2.0 * REACH
                {
                    felt.push([x, REACH - t]);
                } else {
                    holes += REACH;
                }
            }
        }
        let (slope, bulge) = lean_on(&felt);
        let uneven = felt.iter().map(|[x, d]| (d - slope * x).abs()).fold(holes, f32::max) + 0.5 * REACH * slope.abs();
        let out = (out - along * slope).normalize();
        Some((a + out * (bulge + 0.05), hung(out.x.atan2(out.z).to_degrees(), 0.0), uneven))
    }

    /// A free spot on a wall in view, the middle of the picture first and even walls before others.
    fn open_wall(&self, scene: &Scene) -> Option<(Vec3, Quat)> {
        let (eye, (right, up, back)) = (self.camera.eye(), self.camera.basis());
        let half = (self.camera.fov_deg.to_radians() * 0.5).tan();
        let props: Vec<usize> = (0..scene.props.len()).collect();
        let heights = [0.15, 0.4, 0.65, -0.1];
        let spots = heights.into_iter().flat_map(|y| [0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75].map(move |x| (x, y)));
        let mut second: Option<(Vec3, Quat, f32)> = None;
        for (x, y) in spots {
            let ray = |x: f32, y: f32| (eye, (right * x * half + up * y * half - back).normalize());
            let Some((at, turn, uneven)) = self.wall_by(eye, [ray(x, y), ray(x + 0.02, y), ray(x, y + 0.02)], &props) else { continue };
            let free = scene.props.iter().all(|p| Vec3::from(p.offset).distance(at) > 0.9 * LEVEL_SCALE);
            if !free || at.distance(eye) > 16.0 * LEVEL_SCALE {
                continue;
            }
            if uneven < 0.06 * LEVEL_SCALE {
                return Some((at, turn));
            }
            if second.is_none_or(|s| uneven < s.2) {
                second = Some((at, turn, uneven));
            }
        }
        second.map(|(at, turn, _)| (at, turn))
    }

    /// The turn at which a new item at `at` faces the camera, in quarters of a circle.
    pub(super) fn towards_camera(&self, item: &Item, at: Vec3) -> Quat {
        let yaw = (facing(self.camera.eye() - at) / 90.0).round() * 90.0;
        Quat::from_rotation_y((yaw + if item.away { 180.0 } else { 0.0 }).to_radians())
    }

    /// Where an item dropped at `p` goes: on the wall there, or on the ground at `ground`.
    pub(super) fn spot_for(&self, item: &Item, lens: &Lens, p: Pos2, ground: [f32; 3]) -> (Vec3, Quat) {
        let wall = if item.wall { self.wall_at(lens, p, &[]) } else { None };
        wall.unwrap_or_else(|| {
            let at = self.beside(ground);
            (at, self.towards_camera(item, at))
        })
    }

    /// Where a prop dragged by its middle goes: along a wall for things that hang there, else over
    /// the ground. Returns its new spot and, on a wall, its turn there.
    pub(super) fn slide(&self, lens: &Lens, p: Pos2, scene: &Scene, to: Vec3, from: Vec3) -> (Vec3, Option<Quat>) {
        let skip = self.chosen();
        let held = if let Selection::Prop(i) = self.selection { scene.props.get(i) } else { None };
        if let Some(item) = held.and_then(|h| self.build.as_ref()?.wall_item(h)) {
            return match self.wall_at(lens, p, &skip) {
                Some((at, turn)) => (at, Some(turn * start(item.turn))),
                None => (Vec3::new(to.x, from.y, to.z), None),
            };
        }
        let mut to = match self.steps(lens.snap) {
            Some(s) => s.beside(to),
            None => to,
        };
        // Things slid over a level stay on its ground.
        if scene.level.is_some()
            && let Some(y) = self.floor_without(to.x, to.z, from.y + 8.0, &skip)
        {
            to.y = y;
        }
        (to, None)
    }

    /// Puts an item at `at`, or where the camera looks, and selects it.
    pub fn place_item(&mut self, project: &mut Project, item: &Item, at: Option<(Vec3, Quat)>) {
        let wall = || if item.wall { self.open_wall(project.scene()) } else { None };
        let (at, turn) = at.or_else(wall).unwrap_or_else(|| {
            let at = self.open_spot(project.scene(), 0.8 * LEVEL_SCALE);
            (at, self.towards_camera(item, at))
        });
        let scene = project.scene_mut();
        scene.props.push(fresh(item, at, turn));
        self.choose(&[scene.props.len() - 1]);
    }

    /// Lays a small arrangement out as a group and selects it.
    pub fn place_set(&mut self, project: &mut Project, lib: &Library, set: &spaces::sets::Set, at: Option<Vec3>, prefer: impl Fn(&Item) -> bool) {
        let Some(items) = lib.items.clone() else { return };
        let at = at.unwrap_or_else(|| self.open_spot(project.scene(), 2.0 * LEVEL_SCALE));
        // Sets open towards +z; this turns that side to the camera.
        let yaw = (facing(at - self.camera.eye()) / 90.0).round() * 90.0;
        let turn = Quat::from_rotation_y(yaw.to_radians());
        let scene = project.scene_mut();
        let group = new_group(scene, set.title);
        let first = scene.props.len();
        for l in set.lay(&items, prefer) {
            let mut p = fresh(l.item, at + turn * Vec3::from(l.at) * LEVEL_SCALE, turn * Quat::from_rotation_y(l.yaw.to_radians()));
            p.group_id = Some(group.clone());
            scene.props.push(p);
        }
        self.choose(&(first..scene.props.len()).collect::<Vec<_>>());
    }

    /// Ground near where the camera looks with nothing within `room` of it, on the grid. Where
    /// the camera sees it, if there is room.
    fn open_spot(&self, scene: &Scene, room: f32) -> Vec3 {
        let look = self.camera.target;
        let ground = |p: Vec3| self.floor(p.x, p.z, look.y + 3.0).map(|y| Vec3::new(p.x, y, p.z));
        let steps = self.steps(false);
        let first = ground(look).unwrap_or(look);
        let eye = self.camera.eye();
        let props: Vec<usize> = (0..scene.props.len()).collect();
        let seen = |p: Vec3| {
            let p = p + Vec3::Y * 2.0;
            // Nothing of the level in between, such as a wall.
            self.sees(p, room * 0.8) && self.render.pick_without(eye, p - eye, &props).is_none_or(|(_, t)| t >= 0.97)
        };
        for i in 0..320 {
            // A spiral with about even spacing, first for what is in view, then for any place.
            let (i, any) = (i % 160, i >= 160);
            let (r, a) = (room * 0.55 * (i as f32).sqrt(), i as f32 * 2.4);
            let p = look + Vec3::new(a.cos() * r, 0.0, a.sin() * r);
            let p = steps.as_ref().map_or(p, |s| s.beside(p));
            let Some(p) = ground(p).filter(|p| (p.y - first.y).abs() < 4.0) else { continue };
            let free = scene.props.iter().all(|o| {
                let d = Vec3::from(o.offset) - p;
                d.y.abs() > 6.0 || d.x.hypot(d.z) >= room * 0.9
            });
            let on_kid = scene.active_kid().is_some_and(|k| Vec3::from(k.at.offset).distance(p) < room * 0.6);
            if free && !on_kid && (any || seen(p)) {
                return p;
            }
        }
        steps.as_ref().map_or(first, |s| s.beside(first))
    }

    /// Draws the edges of a box.
    pub fn draw_box(painter: &Painter, lens: &Lens, c: &[Vec3; 8], color: Color32) {
        const EDGES: [(usize, usize); 12] = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)];
        for (a, b) in EDGES {
            // In pieces, so that an edge that runs behind the camera is still drawn in front of it.
            const PIECES: usize = 24;
            let at = |i: usize| lens.screen(c[a].lerp(c[b], i as f32 / PIECES as f32));
            let width = if a < 4 && b < 4 { 1.5 } else { 1.0 };
            for i in 0..PIECES {
                if let (Some(p), Some(q)) = (at(i), at(i + 1)) {
                    painter.line_segment([p, q], Stroke::new(width, if width > 1.0 { color } else { color.gamma_multiply(0.45) }));
                }
            }
        }
    }
}

/// Adds an empty group and returns its id.
pub fn new_group(scene: &mut Scene, name: &str) -> String {
    let id = (1..).map(|n| format!("g{n}")).find(|n| !scene.groups.iter().any(|g| &g.id == n)).unwrap_or_default();
    scene.groups.push(data::scene::SceneGroup { id: id.clone(), name: name.to_owned(), parent_id: None, visible: true, locked: false });
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_follow_the_grid() {
        let s = Steps { by: 2.0, turn: 22.5, at: Some(Vec3::new(0.5, 0.0, -0.5)) };
        // From a spot off the grid, a move ends on it.
        let start = Vec3::new(1.0, 0.0, 0.0);
        assert!((start.x + s.along(start, 0, 1.9) - 2.5).abs() < 1e-5);
        assert_eq!(s.beside(Vec3::new(3.4, 7.0, 0.4)), Vec3::new(2.5, 7.0, -0.5));
        let free = Steps { by: 1.0, turn: 15.0, at: None };
        assert_eq!(free.along(start, 0, 1.4), 1.0);
    }

    #[test]
    fn things_hang_with_their_back_to_the_wall() {
        for yaw in [0.0, 70.0, -135.0] {
            let t = hung(yaw, 0.0);
            let out = Quat::from_rotation_y(f32::to_radians(yaw)) * Vec3::Z;
            assert!((t * Vec3::Y).distance(out) < 1e-5 && (t * Vec3::Z).distance(Vec3::Y) < 1e-5);
        }
        let mut items = Items::sample(&[("Poster", "WallMounted", 5, 4)]).all()[0].clone();
        for start in [[0.0; 3], [90.0, 0.0, 0.0]] {
            items.turn = start;
            let p = fresh(&items, Vec3::ZERO, hung(40.0, 22.5));
            let (yaw, roll) = hangs_at(&p, &items).expect("it hangs");
            assert!((yaw - 40.0).abs() < 0.1 && (roll - 22.5).abs() < 0.1, "{yaw} {roll}");
            assert_eq!(hangs_at(&fresh(&items, Vec3::ZERO, Quat::IDENTITY), &items), None, "it lies on the ground");
        }
        assert!((Quat::from_rotation_y(facing(Vec3::new(3.0, 0.0, 1.0)).to_radians()) * -Vec3::Z).dot(Vec3::new(3.0, 0.0, 1.0)) > 3.16);
    }

    #[test]
    fn things_lean_on_uneven_walls() {
        // A slanted wall is followed, a bump in the middle is cleared.
        let (slope, bulge) = lean_on(&[[-2.0, -1.0], [0.0, 0.0], [2.0, 1.0]]);
        assert!((slope - 0.5).abs() < 1e-5 && bulge < 1e-5);
        let (slope, bulge) = lean_on(&[[-2.0, 0.0], [0.0, 0.7], [2.0, 0.0]]);
        assert!(slope.abs() < 1e-5 && (bulge - 0.7).abs() < 1e-5);
        assert_eq!(lean_on(&[]), (0.0, 0.0));
    }

    #[test]
    fn turns_survive_the_scene() {
        let items = Items::sample(&[("Chair", "Chairs", 5, 4)]);
        for (x, y, z) in [(0.0, 135.0, 0.0), (20.0, -75.0, 10.0), (90.0, 30.0, 0.0)] {
            let t = Quat::from_euler(EulerRot::YXZ, f32::to_radians(y), f32::to_radians(x), f32::to_radians(z));
            let p = placeable(&items.all()[0], Vec3::ONE, t, SpaceItem::new("Item_Chair"));
            assert!(turn_of(&p).angle_between(t) < 1e-3, "{x} {y} {z}");
            assert_eq!(p.offset, [1.0; 3]);
        }
    }
}

//! Picking things on the stage and moving, turning and sizing them with handles.

use super::level::{is_backdrop, movable};
use super::{Selection, Stage, Tool};
use crate::core::project::{PieceMove, Project, Scene};
use data::scene::MapMeshPlacement;
use egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2, pos2};
use glam::{EulerRot, Mat4, Quat, Vec3};
use render::camera::OrbitCamera;
use render::stage::ray_box;
use ui::palette;

pub const AXES: [(Vec3, Color32); 3] = [
    (Vec3::X, Color32::from_rgb(222, 92, 92)),
    (Vec3::Y, Color32::from_rgb(120, 196, 96)),
    (Vec3::Z, Color32::from_rgb(92, 152, 228)),
];
/// How close to a handle, in points, the pointer must be.
pub(super) const GRAB: f32 = 9.0;
/// Handle length on screen, in points.
const REACH: f32 = 74.0;

/// The view's camera and pointer for one frame.
pub struct Lens {
    pub rect: Rect,
    pub vp: Mat4,
    pub eye: Vec3,
    /// Pointer over the 3D view, or anywhere while a handle is held.
    pub pointer: Option<Pos2>,
    pub pressed: bool,
    pub down: bool,
    pub delta: Vec2,
    /// Ctrl is held: steps where moves are free, free moves where they go in steps.
    pub snap: bool,
    /// Ctrl or Shift is held: a click adds to the selection.
    pub add: bool,
}

impl Lens {
    pub fn new(camera: &OrbitCamera, rect: Rect, ui: &egui::Ui, hovered: bool, holding: bool) -> Self {
        let on = hovered || holding;
        ui.input(|i| Self {
            rect,
            vp: camera.view_proj((rect.width() / rect.height().max(1.0)).max(0.1)),
            eye: camera.eye(),
            pointer: i.pointer.interact_pos().or(i.pointer.hover_pos()).filter(|_| on),
            pressed: hovered && i.pointer.primary_pressed(),
            down: on && i.pointer.primary_down(),
            delta: i.pointer.delta(),
            snap: i.modifiers.command,
            add: i.modifiers.command || i.modifiers.shift,
        })
    }

    pub fn screen(&self, p: Vec3) -> Option<Pos2> {
        let c = self.vp * p.extend(1.0);
        (c.w > 1e-3).then(|| {
            let n = c.truncate() / c.w;
            pos2(
                self.rect.left() + (n.x * 0.5 + 0.5) * self.rect.width(),
                self.rect.top() + (0.5 - n.y * 0.5) * self.rect.height(),
            )
        })
    }

    /// Start and direction of the line of sight through a screen point.
    pub fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let x = (p.x - self.rect.left()) / self.rect.width().max(1.0) * 2.0 - 1.0;
        let y = 1.0 - (p.y - self.rect.top()) / self.rect.height().max(1.0) * 2.0;
        let inv = self.vp.inverse();
        let a = inv.project_point3(Vec3::new(x, y, 0.0));
        let b = inv.project_point3(Vec3::new(x, y, 1.0));
        (a, (b - a).normalize_or(Vec3::Z))
    }

    /// Where the line of sight meets the level plane at height `y`.
    pub fn on_ground(&self, p: Pos2, y: f32) -> Option<Vec3> {
        let (o, d) = self.ray(p);
        let t = (y - o.y) / d.y;
        (d.y.abs() > 1e-3 && t > 0.0 && t < 3000.0).then(|| o + d * t)
    }

    /// How far along the line through `at` in direction `axis` the pointer is.
    fn along(&self, p: Pos2, at: Vec3, axis: Vec3) -> Option<f32> {
        let (o, d) = self.ray(p);
        let w = o - at;
        let b = d.dot(axis);
        let denom = 1.0 - b * b;
        (denom > 1e-4).then(|| (w.dot(axis) - b * w.dot(d)) / denom)
    }

    /// World length at `at` that covers `points` on screen.
    pub fn world_size(&self, at: Vec3, points: f32) -> f32 {
        let d = self.eye.distance(at);
        let up = self.vp.inverse().transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
        match (self.screen(at), self.screen(at + up * d * 0.01)) {
            (Some(a), Some(b)) if a.distance(b) > 1e-3 => d * 0.01 * points / a.distance(b),
            _ => d * 0.1,
        }
    }

    pub fn near(&self, p: Pos2, r: f32) -> bool {
        self.pointer.is_some_and(|q| q.distance(p) <= r)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    Axis(usize),
    Ground,
    Ring(usize),
    Size,
}

/// A handle being dragged: what it was when the drag began.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    grip: Grip,
    start: Spot,
    /// Axis distance, ground point, angle or pointer distance at the start, by kind of handle.
    from: f32,
    grab: Vec3,
}

/// Place, turn and size of a selected thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    at: Vec3,
    rot: Quat,
    size: f32,
}

/// `pieces` are the level's, where the level has them.
fn spot(scene: &Scene, pieces: &[MapMeshPlacement], s: Selection) -> Option<Spot> {
    let q = |y: f32, x: f32, z: f32| Quat::from_euler(EulerRot::YXZ, y.to_radians(), x.to_radians(), z.to_radians());
    match s {
        Selection::Kid => scene.active_kid().map(|k| Spot {
            at: k.at.offset.into(),
            rot: q(k.at.yaw_deg, k.at.pitch_deg, k.at.roll_deg),
            size: k.at.scale,
        }),
        Selection::Prop(i) => scene.props.get(i).filter(|p| !p.locked).map(|p| Spot { at: p.offset.into(), rot: q(p.rot_y_deg, p.rot_x_deg, p.rot_z_deg), size: p.scale }),
        // Placed objects of the level move from where the level has them; its ground does not.
        Selection::Piece(i) => {
            let p = pieces.get(i).filter(|p| movable(p))?;
            let m = scene.level.as_ref()?.moved.get(&i).copied().unwrap_or_default();
            Some(Spot { at: Vec3::from(m.apply(p).offset), rot: q(m.yaw_deg, m.pitch_deg, m.roll_deg), size: m.scale })
        }
    }
}

fn put(scene: &mut Scene, pieces: &[MapMeshPlacement], s: Selection, v: Spot) {
    let (y, x, z) = v.rot.to_euler(EulerRot::YXZ);
    let (y, x, z) = (tidy(y), tidy(x), tidy(z));
    match s {
        Selection::Kid => {
            if let Some(k) = scene.active_kid_mut() {
                (k.at.offset, k.at.yaw_deg, k.at.pitch_deg, k.at.roll_deg, k.at.scale) = (v.at.to_array(), y, x, z, v.size);
            }
        }
        Selection::Prop(i) => {
            if let Some(p) = scene.props.get_mut(i) {
                (p.offset, p.rot_y_deg, p.rot_x_deg, p.rot_z_deg, p.scale) = (v.at.to_array(), y, x, z, v.size);
            }
        }
        Selection::Piece(i) => {
            let (Some(p), Some(level)) = (pieces.get(i), &mut scene.level) else { return };
            let by = (v.at - Vec3::from(p.offset)).to_array().map(|d| (d * 1000.0).round() / 1000.0);
            let m = PieceMove { by, yaw_deg: y, pitch_deg: x, roll_deg: z, scale: v.size };
            if m.is_none() {
                level.moved.remove(&i);
            } else {
                level.moved.insert(i, m);
            }
        }
    }
}

/// Degrees without the rounding noise of going through a quaternion.
pub(super) fn tidy(rad: f32) -> f32 {
    let d = (rad.to_degrees() * 100.0).round() / 100.0;
    match d {
        0.0 => 0.0,
        -180.0 => 180.0,
        d => d,
    }
}

impl Stage {
    /// Draws the handles of the selection and works them. True while one is held, so the camera
    /// leaves the drag alone.
    pub(super) fn handles(&mut self, painter: &Painter, lens: &Lens, project: &mut Project) -> bool {
        self.mark_selection(painter, lens, project.scene());
        if !lens.down && self.view.drag.take().is_some() {
            return true;
        }
        let Some(now) = spot(project.scene(), self.set.pieces(), self.selection) else { return false };
        // A kid's handles sit at its middle, a prop's at its base.
        let lift = if self.selection == Selection::Kid { Vec3::Y * 5.0 * now.size } else { Vec3::ZERO };
        let at = now.at + lift;
        let Some(c) = lens.screen(at) else { return false };
        let reach = lens.world_size(at, REACH);
        let hot = |g: Grip, over: bool| self.view.drag.map_or(over, |d| d.grip == g);
        let bright = Color32::from_rgb(255, 232, 160);
        let mut grip = None;

        match self.tool {
            Tool::Select => return false,
            Tool::Move => {
                for (i, (axis, color)) in AXES.into_iter().enumerate() {
                    let Some(tip) = lens.screen(at + axis * reach) else { continue };
                    // Seen end-on an axis cannot be dragged along.
                    if tip.distance(c) < 14.0 {
                        continue;
                    }
                    let over = grip.is_none() && lens.pointer.is_some_and(|p| segment_distance(p, c + (tip - c) * 0.25, tip) < GRAB);
                    if over {
                        grip = Some(Grip::Axis(i));
                    }
                    let col = if hot(Grip::Axis(i), over) { bright } else { color };
                    painter.line_segment([c + (tip - c) * 0.16, tip], Stroke::new(2.0, col));
                    arrow_head(painter, c, tip, col);
                }
                let over = lens.near(c, 11.0);
                if over {
                    grip = Some(Grip::Ground);
                }
                let lit = hot(Grip::Ground, over);
                painter.circle_filled(c, 5.0, if lit { bright } else { Color32::from_rgb(232, 236, 242) });
                painter.circle_stroke(c, 5.0, Stroke::new(1.0, Color32::from_black_alpha(160)));
            }
            Tool::Turn => {
                for (i, (axis, color)) in AXES.into_iter().enumerate() {
                    let pts = ring(lens, at, axis, reach);
                    let near = |p: Pos2| pts.windows(2).map(|w| segment_distance(p, w[0].0, w[1].0)).fold(f32::MAX, f32::min);
                    let over = grip.is_none() && lens.pointer.is_some_and(|p| near(p) < GRAB);
                    if over {
                        grip = Some(Grip::Ring(i));
                    }
                    draw_ring(painter, &pts, if hot(Grip::Ring(i), over) { bright } else { color });
                }
            }
            Tool::Size => {
                let over = lens.pointer.is_some_and(|p| (p.distance(c) - REACH * 0.55).abs() < GRAB);
                if over {
                    grip = Some(Grip::Size);
                }
                let col = if hot(Grip::Size, over) { bright } else { Color32::from_rgb(126, 206, 224) };
                painter.circle_stroke(c, REACH * 0.55, Stroke::new(2.0, col));
                painter.circle_filled(c + egui::vec2(REACH * 0.55, 0.0), 4.5, col);
            }
        }

        // A selected item of a shared space can be taken anywhere, not only by its handle.
        if lens.pressed && grip.is_none() && self.build.is_some() && self.tool == Tool::Move
            && let Some(p) = lens.pointer
        {
            let (from, dir) = lens.ray(p);
            let chosen = self.chosen();
            grip = self.render.pick_without(from, dir, &locked(project.scene())).filter(|(i, _)| chosen.contains(i)).map(|_| Grip::Ground);
        }
        if lens.pressed
            && let (Some(g), Some(p)) = (grip, lens.pointer)
        {
            let from = match g {
                Grip::Axis(i) => lens.along(p, at, AXES[i].0),
                Grip::Ground => Some(0.0),
                Grip::Ring(_) => Some((p - c).angle()),
                Grip::Size => Some(p.distance(c).max(4.0)),
            };
            if let Some(from) = from {
                let grab = lens.on_ground(p, at.y).map_or(Vec3::ZERO, |h| h - at);
                self.view.drag = Some(Drag { grip: g, start: now, from, grab });
                let rest = self.chosen().into_iter().skip(1);
                self.view.others = rest.filter_map(|i| Some((i, spot(project.scene(), &[], Selection::Prop(i))?))).collect();
            }
        }
        let Some(d) = self.view.drag else { return grip.is_some() && lens.down };
        let Some(p) = lens.pointer else { return true };
        let mut v = d.start;
        let steps = self.steps(lens.snap);
        let label = match d.grip {
            Grip::Axis(i) => {
                let axis = AXES[i].0;
                let mut by = lens.along(p, d.start.at + lift, axis).map_or(0.0, |t| t - d.from);
                if let Some(s) = &steps {
                    by = s.along(d.start.at, i, by);
                }
                v.at += axis * by;
                format!("{} {by:+.1}", ["X", "Y", "Z"][i])
            }
            Grip::Ground => {
                if let Some(h) = lens.on_ground(p, d.start.at.y + lift.y) {
                    let (to, turn) = self.slide(lens, p, project.scene(), h - d.grab - lift, d.start.at);
                    // A level object's origin is seldom at its foot, so it keeps its height.
                    v.at = if matches!(self.selection, Selection::Piece(_)) { Vec3::new(to.x, d.start.at.y, to.z) } else { to };
                    v.rot = turn.unwrap_or(v.rot);
                }
                format!("{:.1}, {:.1}", v.at.x, v.at.z)
            }
            Grip::Ring(i) => {
                let axis = AXES[i].0;
                let facing = if axis.dot(lens.eye - at) >= 0.0 { 1.0 } else { -1.0 };
                let mut turn = -wrap((p - c).angle() - d.from) * facing;
                if let Some(s) = &steps {
                    let step = s.turn.to_radians();
                    turn = (turn / step).round() * step;
                }
                v.rot = Quat::from_axis_angle(axis, turn) * d.start.rot;
                format!("{:+.0}°", turn.to_degrees())
            }
            Grip::Size => {
                let mut k = d.start.size * p.distance(c) / d.from;
                if lens.snap {
                    k = (k * 10.0).round() / 10.0;
                }
                v.size = k.clamp(0.1, 10.0);
                format!("{:.0}%", v.size * 100.0)
            }
        };
        if lens.down && v != now {
            let scene = project.scene_mut();
            let pieces = self.set.pieces();
            put(scene, pieces, self.selection, v);
            // The rest of the selection keeps its arrangement around it.
            let (turn, k) = (v.rot * d.start.rot.inverse(), v.size / d.start.size.max(1e-4));
            for (i, s) in &self.view.others {
                put(scene, &[], Selection::Prop(*i), Spot { at: v.at + turn * (s.at - d.start.at) * k, rot: turn * s.rot, size: s.size * k });
            }
        }
        value_tag(painter, p + egui::vec2(16.0, 14.0), &label);
        true
    }

    /// Picks what is under the pointer.
    pub(super) fn pick_at(&mut self, lens: &Lens, p: Pos2, project: &mut Project) {
        let (from, dir) = lens.ray(p);
        let scene = project.scene_mut();
        let kid = scene
            .kids
            .iter()
            .filter(|k| k.visible)
            .filter_map(|k| {
                let (at, s) = (Vec3::from(k.at.offset), k.at.scale.max(0.2));
                let lo = at + Vec3::new(-2.4, 0.0, -2.4) * s;
                Some((ray_box(from, dir, lo, at + Vec3::new(2.4, 15.0, 2.4) * s)?, k.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let thing = self.render.pick_without(from, dir, &locked(scene));
        // While a shared space is built, the level is what it stands in, not something to pick.
        let thing = thing.filter(|(i, _)| self.build.is_none() || matches!(self.set.selection_at(*i), Selection::Prop(_)));
        match (kid, thing) {
            (Some((t, id)), hit) if hit.is_none_or(|(_, h)| t <= h) => {
                scene.active = id;
                self.selection = Selection::Kid;
            }
            (_, Some((i, _))) if matches!(self.set.selection_at(i), Selection::Prop(_)) => self.choose_one(i, lens.add),
            (_, Some((i, _))) if self.set.composed().get(i).is_some_and(|m| !is_backdrop(&m.mesh_name)) => {
                self.selection = self.set.selection_at(i);
            }
            _ if lens.add => {}
            _ => self.selection = Selection::Kid,
        }
    }

    /// The renderer's layer under the pointer, as last looked at.
    pub fn hovered(&self) -> Option<usize> {
        self.view.hover.layer
    }

    /// What the pointer is over: a placed thing or a piece of the level, outlined and named so
    /// that it is plain it can be clicked. The pick looks at the level's triangles, so it is done
    /// again only when the pointer has moved and a moment has passed.
    pub(super) fn hover(&mut self, painter: &Painter, lens: &Lens, scene: &Scene, now: f64) -> bool {
        let Some(p) = lens.pointer.filter(|_| !lens.down && self.build.is_none()) else {
            self.view.hover = Default::default();
            return false;
        };
        let h = &self.view.hover;
        let fresh = h.at != Some(p) && now - h.when >= HOVER_EVERY;
        if fresh {
            let (from, dir) = lens.ray(p);
            let kid = scene.kids.iter().filter(|k| k.visible).filter_map(|k| {
                let (at, s) = (Vec3::from(k.at.offset), k.at.scale.max(0.2));
                ray_box(from, dir, at + Vec3::new(-2.4, 0.0, -2.4) * s, at + Vec3::new(2.4, 15.0, 2.4) * s)
            });
            let kid = kid.min_by(f32::total_cmp);
            let thing = self.render.pick_without(from, dir, &locked(scene)).filter(|(i, t)| {
                kid.is_none_or(|k| *t < k) && self.set.composed().get(*i).is_some_and(|m| !is_backdrop(&m.mesh_name))
            });
            self.view.hover = Hover { at: Some(p), when: now, layer: thing.map(|(i, _)| i) };
        }
        let waiting = !fresh && self.view.hover.at != Some(p);
        let Some(i) = self.view.hover.layer.filter(|i| Some(*i) != self.set.index_of(self.selection)) else { return waiting };
        let accent = palette().accent;
        if let Some((_, lo, hi)) = self.render.map_layer_world_bounds().into_iter().find(|(l, ..)| *l == i) {
            corners(painter, lens, lo, hi, accent.gamma_multiply(0.45));
        }
        if let Some(m) = self.set.composed().get(i) {
            let name = m.label.clone().unwrap_or_else(|| {
                let raw = m.mesh_name.rsplit(['/', '\\']).next().unwrap_or(&m.mesh_name);
                let bare = raw.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['_', '-', ' ', '.']);
                super::place::pretty_name(if bare.is_empty() { raw } else { bare })
            });
            let pal = palette();
            let text = painter.layout_no_wrap(name, ui::theme::Type::Caption.font(), pal.text);
            let at = p + egui::vec2(14.0, 16.0);
            let r = Rect::from_min_size(at, text.size()).expand2(egui::vec2(6.0, 3.0));
            painter.rect_filled(r, ui::theme::RADIUS, pal.window.gamma_multiply(0.92));
            painter.galley(at, text, pal.text);
        }
        waiting
    }

    /// Shows what is selected: corners around a thing, a ring under a kid among others.
    fn mark_selection(&self, painter: &Painter, lens: &Lens, scene: &Scene) {
        let accent = palette().accent;
        if self.selection == Selection::Kid {
            if scene.kids.len() > 1
                && let Some(k) = scene.active_kid()
            {
                let pts = ring(lens, Vec3::from(k.at.offset) + Vec3::Y * 0.1, Vec3::Y, 4.2 * k.at.scale);
                draw_ring(painter, &pts, accent.gamma_multiply(0.8));
            }
            return;
        }
        let mut marked = self.chosen();
        marked.extend(self.set.index_of(self.selection).filter(|i| !marked.contains(i)));
        for (i, lo, hi) in self.render.map_layer_world_bounds() {
            if let Some(nth) = marked.iter().position(|m| *m == i) {
                corners(painter, lens, lo, hi, if nth == 0 { accent } else { accent.gamma_multiply(0.6) });
            }
        }
    }
}

/// Seconds between two looks at what is under a pointer that moves.
const HOVER_EVERY: f64 = 0.08;

/// The thing under the pointer, as last looked at.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hover {
    at: Option<Pos2>,
    when: f64,
    /// The renderer's layer of the thing, if there is one.
    pub(super) layer: Option<usize>,
}

/// Props that clicks go through. Props come first in the renderer's list, in the scene's order.
fn locked(scene: &Scene) -> Vec<usize> {
    scene.props.iter().enumerate().filter(|(_, p)| p.locked).map(|(i, _)| i).collect()
}

/// The corners of a box, so that what is inside stays visible.
fn corners(painter: &Painter, lens: &Lens, lo: Vec3, hi: Vec3, color: Color32) {
    let corner = |m: usize| {
        Vec3::new(
            if m & 1 == 0 { lo.x } else { hi.x },
            if m & 2 == 0 { lo.y } else { hi.y },
            if m & 4 == 0 { lo.z } else { hi.z },
        )
    };
    for a in 0..8 {
        for bit in [1, 2, 4] {
            let b = a ^ bit;
            // Only the ends of each edge, so the thing itself stays visible.
            let (p, q) = (corner(a), corner(b));
            if let (Some(s), Some(e)) = (lens.screen(p), lens.screen(p + (q - p) * 0.18)) {
                painter.line_segment([s, e], Stroke::new(1.5, color));
            }
        }
    }
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// A circle around `axis`; each point says whether it is on the near side.
pub(crate) fn ring(lens: &Lens, at: Vec3, axis: Vec3, r: f32) -> Vec<(Pos2, bool)> {
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let to_eye = (lens.eye - at).normalize_or_zero();
    (0..=48)
        .filter_map(|i| {
            let (s, c) = (i as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
            let rel = u * c + v * s;
            Some((lens.screen(at + rel * r)?, rel.dot(to_eye) > -0.04))
        })
        .collect()
}

pub(crate) fn draw_ring(painter: &Painter, pts: &[(Pos2, bool)], color: Color32) {
    for w in pts.windows(2) {
        let near = w[0].1 || w[1].1;
        painter.line_segment([w[0].0, w[1].0], Stroke::new(if near { 2.0 } else { 1.0 }, if near { color } else { color.gamma_multiply(0.3) }));
    }
}

fn arrow_head(painter: &Painter, from: Pos2, tip: Pos2, color: Color32) {
    let d = (tip - from).normalized();
    let side = Vec2::new(-d.y, d.x);
    painter.add(egui::Shape::convex_polygon(vec![tip + d * 7.0, tip - d * 5.0 + side * 5.0, tip - d * 5.0 - side * 5.0], color, Stroke::NONE));
}

pub(super) fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// A small readout beside the pointer.
pub(super) fn value_tag(painter: &Painter, at: Pos2, text: &str) {
    let p = palette();
    let g = painter.layout_no_wrap(text.to_owned(), FontId::proportional(12.0), p.text);
    let r = Rect::from_min_size(at, g.size()).expand2(egui::vec2(6.0, 3.0));
    painter.rect_filled(r, 3.0, p.header.gamma_multiply(0.94));
    painter.galley(at, g, p.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::project::LevelRef;
    use data::scene::LevelPiece;

    #[test]
    fn handles_move_a_level_object_but_not_its_ground() {
        let object = MapMeshPlacement { offset: [10.0, 2.0, -4.0], level_piece: Some(LevelPiece::Object(7)), ..Default::default() };
        let ground = MapMeshPlacement { level_piece: Some(LevelPiece::Terrain(0)), ..Default::default() };
        let pieces = [object, ground];
        let mut scene = Scene { level: Some(LevelRef::new("Test")), ..Scene::default() };
        assert!(spot(&scene, &pieces, Selection::Piece(1)).is_none());
        let at = spot(&scene, &pieces, Selection::Piece(0)).unwrap();
        assert_eq!((at.at, at.size), (Vec3::new(10.0, 2.0, -4.0), 1.0));
        let to = Spot { at: Vec3::new(13.0, 2.0, -4.0), rot: Quat::from_rotation_y(90f32.to_radians()), size: 2.0 };
        put(&mut scene, &pieces, Selection::Piece(0), to);
        let m = scene.level.as_ref().unwrap().moved[&0];
        assert_eq!((m.by, m.yaw_deg, m.scale), ([3.0, 0.0, 0.0], 90.0, 2.0));
        let back = spot(&scene, &pieces, Selection::Piece(0)).unwrap();
        assert!((back.at - to.at).length() < 1e-4 && back.rot.dot(to.rot).abs() > 0.99999 && back.size == 2.0);
        // Dragged back where it was, nothing is kept.
        put(&mut scene, &pieces, Selection::Piece(0), Spot { at: Vec3::new(10.0, 2.0, -4.0), rot: Quat::IDENTITY, size: 1.0 });
        assert!(scene.level.as_ref().unwrap().moved.is_empty());
    }
}

//! Posing a kid by its joints: dots to pick, rings to turn, arrows to move the hips.

use super::gizmo::{AXES, GRAB, Lens, draw_ring, ring, segment_distance, value_tag};
use super::{Stage, Tool};
use crate::core::project::Project;
use egui::{Align2, Color32, FontId, Painter, Stroke};
use glam::{EulerRot, Quat, Vec3};
use sky_data::kid::pose::{EDITABLE_BONES, bone_hierarchy_edges};
use sky_ui::palette;

/// The part of a joint being dragged: an axis, or 3 for both sideways axes at once.
pub(super) type PoseDrag = usize;

impl Stage {
    /// Draws the joints and works them. True while one is held.
    pub(super) fn pose_handles(&mut self, painter: &Painter, lens: &Lens, project: &mut Project) -> bool {
        let Some(kid) = project.kid_mut() else { return false };
        let joints = &self.render.posed_joints;
        for (a, b) in bone_hierarchy_edges() {
            if let (Some(a), Some(b)) = (joints.get(*a).and_then(|p| lens.screen(*p)), joints.get(*b).and_then(|p| lens.screen(*p))) {
                painter.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(70)));
            }
        }
        if !lens.down {
            self.view.pose_drag = None;
        }
        let accent = palette().accent;
        let mut over_joint = None;
        for (id, label, _) in EDITABLE_BONES {
            let Some(p) = joints.get(*id).and_then(|p| lens.screen(*p)) else { continue };
            let picked = kid.pose.selected_bone == *id;
            let over = self.view.pose_drag.is_none() && over_joint.is_none() && lens.near(p, GRAB);
            if over {
                over_joint = Some(*id);
                painter.text(p + egui::vec2(10.0, -8.0), Align2::LEFT_BOTTOM, label, FontId::proportional(12.0), Color32::WHITE);
            }
            let (r, c) = match (picked, over) {
                (true, _) => (5.5, accent),
                (_, true) => (4.5, Color32::WHITE),
                _ => (3.0, Color32::from_white_alpha(190)),
            };
            painter.circle(p, r, c, Stroke::new(1.0, Color32::from_black_alpha(170)));
        }

        let tilt = Quat::from_euler(
            EulerRot::YXZ,
            kid.at.yaw_deg.to_radians(),
            kid.at.pitch_deg.to_radians(),
            kid.at.roll_deg.to_radians(),
        );
        let moving = self.tool == Tool::Move;
        let bone = if moving { "M_hip" } else { kid.pose.selected_bone.as_str() };
        let Some(at) = joints.get(bone).copied() else { return false };
        let Some(c) = lens.screen(at) else { return false };
        let mut grip = None;
        // Screen direction in which dragging increases each value.
        let mut tangent = [egui::Vec2::X; 3];
        let r = lens.world_size(at, if moving { 60.0 } else { 52.0 });
        for (i, (axis, color)) in AXES.into_iter().enumerate() {
            let dir = tilt * axis;
            let mut near = f32::MAX;
            let mut lit = self.view.pose_drag == Some(i);
            if moving {
                let Some(tip) = lens.screen(at + dir * r) else { continue };
                tangent[i] = (tip - c).normalized();
                if let Some(p) = lens.pointer {
                    near = segment_distance(p, c + (tip - c) * 0.3, tip);
                }
                if near < GRAB && grip.is_none() && self.view.pose_drag.is_none() {
                    grip = Some(i);
                    lit = true;
                }
                painter.line_segment([c, tip], Stroke::new(2.0, if lit { Color32::WHITE } else { color }));
                painter.circle_filled(tip, 5.0, if lit { Color32::WHITE } else { color });
            } else {
                let pts = ring(lens, at, dir, r);
                if let Some(p) = lens.pointer {
                    for w in pts.windows(2) {
                        let d = segment_distance(p, w[0].0, w[1].0);
                        if d < near && w[0].0.distance_sq(w[1].0) > 0.01 {
                            near = d;
                            tangent[i] = (w[1].0 - w[0].0).normalized();
                        }
                    }
                }
                if near < GRAB && grip.is_none() && self.view.pose_drag.is_none() {
                    grip = Some(i);
                    lit = true;
                }
                draw_ring(painter, &pts, if lit { Color32::WHITE } else { color });
            }
        }

        if let Some(i) = self.view.pose_drag {
            let moved = lens.delta;
            let text = if moving {
                let by = moved.dot(tangent[i.min(2)]) * lens.world_size(at, 1.0);
                kid.pose.hip_offset[i.min(2)] += by;
                format!("{} {:+.1}", ["X", "Y", "Z"][i.min(2)], kid.pose.hip_offset[i.min(2)])
            } else {
                let e = kid.pose.selected_euler_mut();
                if i < 3 {
                    e[i] = (e[i] + moved.dot(tangent[i]) * 0.85).clamp(-180.0, 180.0);
                } else {
                    e[1] = (e[1] + moved.x * 0.65).clamp(-180.0, 180.0);
                    e[0] = (e[0] + moved.y * 0.65).clamp(-180.0, 180.0);
                }
                format!("{:+.0}°", if i < 3 { e[i] } else { e[0] })
            };
            kid.pose.enabled |= moved != egui::Vec2::ZERO;
            if let Some(p) = lens.pointer {
                value_tag(painter, p + egui::vec2(16.0, 14.0), &text);
            }
            return true;
        }
        if lens.pressed {
            if let Some(id) = over_joint {
                // A second press on the picked joint bends it freely.
                if kid.pose.selected_bone == id && !moving {
                    self.view.pose_drag = Some(3);
                }
                kid.pose.selected_bone = id.to_owned();
                kid.pose.enabled = true;
                return true;
            }
            if let Some(i) = grip {
                self.view.pose_drag = Some(i);
                return true;
            }
        }
        false
    }

    /// Where a joint is now, for cameras that look at a face.
    pub fn joint(&self, name: &str) -> Option<Vec3> {
        self.render.posed_joints.get(name).copied()
    }
}

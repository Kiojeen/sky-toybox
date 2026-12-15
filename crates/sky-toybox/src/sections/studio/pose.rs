//! Posing a kid by hand: a map of the joints, three angles each, and the hips.

use crate::core::{Cx, Project};
use crate::stage::Stage;
use egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2};
use sky_data::kid::pose::{CustomPoseBase, CustomPoseState, EDITABLE_BONES};
use sky_ui::icon::{Icon, icon_text_button};
use sky_ui::theme::{self, Type, space};
use sky_ui::widgets::{ValueFormat, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};
use sky_ui::palette;

/// Joint, its place on the map (0 to 1), and which joint it hangs from. Seen from the front, so
/// the kid's right hand is on the left.
const JOINTS: &[(&str, f32, f32, &str)] = &[
    ("M_hip", 0.50, 0.52, ""),
    ("M_spine", 0.50, 0.42, "M_hip"),
    ("M_chest", 0.50, 0.33, "M_spine"),
    ("M_neckRoot", 0.50, 0.25, "M_chest"),
    ("M_head", 0.50, 0.14, "M_neckRoot"),
    ("R_shoulder", 0.40, 0.30, "M_chest"),
    ("R_armRoot", 0.31, 0.32, "R_shoulder"),
    ("R_elbow", 0.23, 0.43, "R_armRoot"),
    ("R_hand", 0.17, 0.54, "R_elbow"),
    ("L_shoulder", 0.60, 0.30, "M_chest"),
    ("L_armRoot", 0.69, 0.32, "L_shoulder"),
    ("L_elbow", 0.77, 0.43, "L_armRoot"),
    ("L_hand", 0.83, 0.54, "L_elbow"),
    ("R_legRoot", 0.42, 0.57, "M_hip"),
    ("R_knee", 0.41, 0.73, "R_legRoot"),
    ("R_foot", 0.40, 0.88, "R_knee"),
    ("R_toe", 0.35, 0.94, "R_foot"),
    ("L_legRoot", 0.58, 0.57, "M_hip"),
    ("L_knee", 0.59, 0.73, "L_legRoot"),
    ("L_foot", 0.60, 0.88, "L_knee"),
    ("L_toe", 0.65, 0.94, "L_foot"),
    ("M_capBRoot", 0.50, 0.64, ""),
    ("R_capBRoot", 0.28, 0.66, ""),
    ("L_capBRoot", 0.72, 0.66, ""),
    ("R_WingBRoot", 0.13, 0.30, ""),
    ("L_WingBRoot", 0.87, 0.30, ""),
];

fn label(bone: &str) -> &str {
    EDITABLE_BONES.iter().find(|(b, _, _)| *b == bone).map_or(bone, |(_, l, _)| l)
}

fn twin(bone: &str) -> Option<&'static str> {
    EDITABLE_BONES.iter().find(|(b, _, _)| *b == bone).and_then(|(_, _, m)| *m)
}

#[derive(Default)]
pub struct Pose {
    /// Angles also go to the joint on the other side.
    both: bool,
}

impl Pose {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(kid) = cx.session.project.kid() else {
            super::no_kid(ui, cx);
            return;
        };
        let (at, _) = stage.progress(&kid.clone(), cx.lib);
        let Some(kid) = cx.session.project.kid_mut() else { return };
        scroll_body(ui, "pose", |ui| {
            let moving = !kid.play.clips.is_empty() && kid.play.paused.is_none();
            let pose = &mut kid.pose;
            toggle_row(ui, "Pose by hand", &mut pose.enabled);
            ui.add_space(space::XS);
            property_with(ui, "Start from", |ui| {
                segmented(ui, &mut pose.base_mode, &[(CustomPoseBase::CurrentAnim, "Emote"), (CustomPoseBase::RelaxedStand, "Standing"), (CustomPoseBase::TPose, "T-pose")]);
            });
            if moving && pose.base_mode == CustomPoseBase::CurrentAnim {
                ui.horizontal(|ui| {
                    if icon_text_button(ui, Icon::Pause, "Hold this moment").on_hover_text("Stops the emote here, so you can change the pose").clicked() {
                        kid.play.paused = Some(at);
                        pose.enabled = true;
                    }
                });
            }
            ui.add_space(space::XS);
            map(ui, pose);
            let bone = pose.selected_bone.clone();
            section_label(ui, label(&bone));
            let mut e = pose.bone_euler_deg.get(&bone).copied().unwrap_or_default();
            let was = e;
            for (i, name) in ["Nod", "Turn", "Tilt"].into_iter().enumerate() {
                slider_row(ui, name, &mut e[i], -180.0..=180.0, 0.0, ValueFormat::DEGREES);
            }
            let other = twin(&bone);
            if other.is_some() {
                toggle_row(ui, "Both sides", &mut self.both);
            }
            if e != was {
                pose.enabled = true;
                set(pose, &bone, e);
                if self.both && let Some(o) = other {
                    set(pose, o, mirrored(e));
                }
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(e != [0.0; 3], egui::Button::new("Reset joint")).clicked() {
                    pose.bone_euler_deg.remove(&bone);
                }
                if let Some(o) = other
                    && ui.add_enabled(e != [0.0; 3], egui::Button::new("Copy to the other side")).clicked()
                {
                    set(pose, o, mirrored(e));
                }
            });
            section_label(ui, "Whole body");
            let mut moved = false;
            for (i, name) in ["Sideways", "Up", "Forward"].into_iter().enumerate() {
                moved |= slider_row(ui, name, &mut pose.hip_offset[i], -15.0..=15.0, 0.0, ValueFormat::plain(1));
            }
            pose.enabled |= moved;
            ui.add_space(space::S);
            let edited = pose.has_any_edit();
            ui.horizontal(|ui| {
                if ui.add_enabled(edited, egui::Button::new("Clear the pose")).clicked() {
                    pose.clear_all();
                }
            });
        });
    }
}

fn set(pose: &mut CustomPoseState, bone: &str, e: [f32; 3]) {
    if e == [0.0; 3] {
        pose.bone_euler_deg.remove(bone);
    } else {
        pose.bone_euler_deg.insert(bone.to_owned(), e);
    }
}

fn mirrored(e: [f32; 3]) -> [f32; 3] {
    [e[0], -e[1], -e[2]]
}

/// The joints on a drawn kid. A click selects.
fn map(ui: &mut egui::Ui, pose: &mut CustomPoseState) {
    let p = palette();
    let w = ui.available_width();
    let (area, r) = ui.allocate_exact_size(vec2(w, 232.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Joints"));
    let paint = ui.painter_at(area);
    paint.rect_filled(area, theme::RADIUS, p.inset);
    let body = Rect::from_center_size(area.center(), vec2(212.0, 224.0));
    let at = |x: f32, y: f32| pos2(body.left() + x * body.width(), body.top() + y * body.height());
    let soft = p.text_weak.gamma_multiply(0.16);
    // Cape, tunic and head, as a faint figure behind the joints.
    let cape = [(0.40, 0.27), (0.60, 0.27), (0.76, 0.70), (0.64, 0.75), (0.5, 0.72), (0.36, 0.75), (0.24, 0.70)];
    paint.add(Shape::convex_polygon(cape.map(|(x, y)| at(x, y)).to_vec(), soft, Stroke::NONE));
    paint.circle_filled(at(0.5, 0.13), 22.0, soft);
    for (text, x, side) in [("Right", 0.02, Align2::LEFT_TOP), ("Left", 0.98, Align2::RIGHT_TOP)] {
        paint.text(at(x, 0.02), side, text, Type::Caption.font(), p.text_weak);
    }
    let place = |bone: &str| JOINTS.iter().find(|j| j.0 == bone).map(|j| at(j.1, j.2));
    for (_, x, y, up) in JOINTS {
        if let Some(b) = place(up) {
            paint.line_segment([at(*x, *y), b], Stroke::new(2.0, p.text_weak.gamma_multiply(0.45)));
        }
    }
    let near = |q: Pos2| JOINTS.iter().map(|j| (q.distance(at(j.1, j.2)), j.0)).min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(d, _)| *d < 16.0).map(|(_, b)| b);
    let hot = r.hover_pos().and_then(near);
    for (bone, x, y, _) in JOINTS {
        let (on, over, edited) = (pose.selected_bone == *bone, hot == Some(*bone), pose.bone_euler_deg.contains_key(*bone));
        let fill = if on { p.accent } else if over { p.text } else if edited { p.accent.gamma_multiply(0.55) } else { p.widget_active };
        let size = if on || over { 6.5 } else { 5.0 };
        paint.circle(at(*x, *y), size, fill, Stroke::new(1.0, if on { p.text } else { p.window }));
    }
    let said = hot.unwrap_or(&pose.selected_bone);
    paint.text(area.center_bottom() - vec2(0.0, 4.0), Align2::CENTER_BOTTOM, label(said), Type::Caption.font(), if hot.is_some() { p.text } else { Color32::TRANSPARENT });
    if r.clicked() && let Some(b) = r.interact_pointer_pos().and_then(near) {
        pose.selected_bone = b.to_owned();
    }
}

/// Whether the view shows joints instead of the move handles.
pub fn posing(project: &Project) -> bool {
    project.kid().is_some_and(|k| k.pose.enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_has_every_joint_the_game_lets_us_turn() {
        for (b, _, _) in EDITABLE_BONES {
            assert!(JOINTS.iter().any(|j| j.0 == *b), "{b}");
        }
        for (b, _, _, up) in JOINTS {
            assert!(EDITABLE_BONES.iter().any(|e| e.0 == *b), "{b}");
            assert!(up.is_empty() || JOINTS.iter().any(|j| j.0 == *up), "{up}");
        }
    }
}

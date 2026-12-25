//! Working on what is placed: several things at once, groups, and the keys for it.

use crate::core::{Cx, Scene};
use crate::stage::build::{STEP, TURN, facing, hangs_at, hung, new_group, set_turn, turn_of};
use crate::stage::{Selection, Stage};
use data::scene::MapMeshPlacement;
use egui::{Key, Modifiers};
use glam::{EulerRot, Quat, Vec3};
use items::{Items, start};
use ui::theme::{Type, space};
use ui::widgets::{hint, section_label};

/// Moves the selected items that are not locked.
fn shift(scene: &mut Scene, stage: &Stage, by: Vec3) {
    for i in stage.chosen() {
        if let Some(p) = scene.props.get_mut(i).filter(|p| !p.locked) {
            p.offset = (Vec3::from(p.offset) + by).to_array();
        }
    }
}

/// Turns the selection about the vertical, around the first of it. One thing on a wall rolls.
fn turn(scene: &mut Scene, stage: &Stage, degrees: f32) {
    let chosen = stage.chosen();
    if let [i] = &chosen[..]
        && let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked)
        && let Some(item) = stage.item(p)
        && let Some((yaw, roll)) = hangs_at(p, item)
    {
        set_turn(p, hung(yaw, roll + degrees) * start(item.turn));
        return;
    }
    let Some(mid) = chosen.first().and_then(|i| scene.props.get(*i)).map(|p| Vec3::from(p.offset)) else { return };
    let q = Quat::from_rotation_y(degrees.to_radians());
    for i in chosen {
        if let Some(p) = scene.props.get_mut(i).filter(|p| !p.locked) {
            p.offset = (mid + q * (Vec3::from(p.offset) - mid)).to_array();
            let t = q * turn_of(p);
            set_turn(p, t);
        }
    }
}

/// The panel while several props are selected.
pub fn many(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, chosen: &[usize]) {
    let items = cx.lib.items.clone();
    let scene = cx.session.project.scene_mut();
    ui.label(Type::Title.text(format!("{} things", chosen.len())));
    hint(ui, "The one picked last leads: others line up with it.");

    section_label(ui, "Line up with it");
    row_of(ui, &[("Sideways", "Along the red axis"), ("Depth", "Along the blue axis"), ("Height", "All at the same height")], |n| line_up(scene, chosen, [0, 2, 1][n]));
    section_label(ui, "Spread evenly");
    row_of(ui, &[("Sideways", "Equal gaps along the red axis"), ("Depth", "Equal gaps along the blue axis")], |n| spread(scene, chosen, [0, 2][n]));
    section_label(ui, "Turn");
    row_of(ui, &[("Alike", "All face the way the last picked one does"), ("Inwards", "Each faces the middle of them all"), ("Outwards", "Each faces away from the middle")], |n| match n {
        0 => same_way(scene, chosen, items.as_deref()),
        n => to_middle(scene, chosen, n == 2, items.as_deref()),
    });
    ui.add_space(space::XS);
    row_of(ui, &[("Left", "One step, all together"), ("Right", "One step, all together"), ("Half round", "All together, about their middle")], |n| turn(scene, stage, [TURN, -TURN, 180.0][n]));

    section_label(ui, "All of them");
    let project = &mut cx.session.project;
    ui.horizontal_wrapped(|ui| {
        let scene = project.scene_mut();
        if ui.button("Group").on_hover_text("Makes a group, or takes one apart  Ctrl+G").clicked() {
            group(scene, stage);
        }
        let locked = chosen.iter().filter_map(|i| scene.props.get(*i)).all(|p| p.locked);
        if ui.button(if locked { "Unlock" } else { "Lock" }).clicked() {
            for i in chosen {
                scene.props[*i].locked = !locked;
            }
        }
        let shown = chosen.iter().filter_map(|i| scene.props.get(*i)).any(|p| p.visible);
        if ui.button(if shown { "Hide" } else { "Show" }).clicked() {
            for i in chosen {
                scene.props[*i].visible = !shown;
            }
        }
        if ui.button("On the ground").clicked() {
            for i in chosen {
                let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked) else { continue };
                let [x, y, z] = p.offset;
                if let Some(f) = stage.floor_without(x, z, y + 1.0, chosen) {
                    p.offset[1] = f;
                }
            }
        }
        if ui.button("Make a copy").clicked() {
            stage.duplicate_selection(project);
        } else if ui.button("Delete").clicked() {
            stage.delete_selection(project);
        }
    });
}

/// Buttons of one width; calls `hit` with the number of the one that was clicked.
fn row_of(ui: &mut egui::Ui, names: &[(&str, &str)], mut hit: impl FnMut(usize)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let w = (ui.available_width() - space::XS * (names.len() - 1) as f32) / names.len() as f32;
        for (n, (name, tip)) in names.iter().enumerate() {
            if ui.add_sized([w.floor(), 24.0], egui::Button::new(*name)).on_hover_text(*tip).clicked() {
                hit(n);
            }
        }
    });
}

/// Gives every item the first one's value along one axis.
fn line_up(scene: &mut Scene, chosen: &[usize], axis: usize) {
    let Some(to) = chosen.first().and_then(|i| scene.props.get(*i)).map(|p| p.offset[axis]) else { return };
    for i in chosen {
        if let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked) {
            p.offset[axis] = to;
        }
    }
}

/// Puts the items between the two outermost at equal distances along one axis.
fn spread(scene: &mut Scene, chosen: &[usize], axis: usize) {
    let mut by: Vec<(f32, usize)> = chosen.iter().filter_map(|i| Some((scene.props.get(*i)?.offset[axis], *i))).collect();
    by.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(a), Some(b)) = (by.first().map(|v| v.0), by.last().map(|v| v.0)) else { return };
    let n = by.len().saturating_sub(1).max(1) as f32;
    for (k, (_, i)) in by.iter().enumerate() {
        if let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked) {
            p.offset[axis] = a + (b - a) * k as f32 / n;
        }
    }
}

/// What hangs stays on its wall, so turns about the vertical are not for it.
fn is_hung(p: &MapMeshPlacement, items: Option<&Items>) -> bool {
    p.item.as_ref().and_then(|i| items?.get(&i.name)).is_some_and(|i| hangs_at(p, i).is_some())
}

fn same_way(scene: &mut Scene, chosen: &[usize], items: Option<&Items>) {
    let Some(to) = chosen.first().and_then(|i| scene.props.get(*i)).map(|p| p.rot_y_deg) else { return };
    for i in chosen {
        if let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked && !is_hung(p, items)) {
            p.rot_y_deg = to;
        }
    }
}

/// Faces every item to the middle of the selection or away from it, in the game's steps.
fn to_middle(scene: &mut Scene, chosen: &[usize], out: bool, items: Option<&Items>) {
    let all: Vec<Vec3> = chosen.iter().filter_map(|i| Some(Vec3::from(scene.props.get(*i)?.offset))).collect();
    let mid = all.iter().sum::<Vec3>() / all.len().max(1) as f32;
    for i in chosen {
        let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked && !is_hung(p, items)) else { continue };
        let mut d = mid - Vec3::from(p.offset);
        if d.x.hypot(d.z) < 0.5 {
            continue;
        }
        if out {
            d = -d;
        }
        if p.item.as_ref().and_then(|i| items?.get(&i.name)).is_some_and(|i| i.away) {
            d = -d;
        }
        let yaw = (facing(d) / TURN).round() * TURN;
        let (_, x, z) = turn_of(p).to_euler(EulerRot::YXZ);
        set_turn(p, Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), x, z));
    }
}

/// Puts the selected items into a new group, or takes them out when they are one.
fn group(scene: &mut Scene, stage: &mut Stage) {
    let chosen = stage.chosen();
    let of = |i: &usize| scene.props.get(*i).and_then(|p| p.group_id.clone());
    let Some(first) = chosen.first().map(of) else { return };
    if let Some(g) = first.clone()
        && chosen.iter().all(|i| of(i) == first)
        && scene.props.iter().filter(|p| p.group_id.as_ref() == Some(&g)).count() == chosen.len()
    {
        ungroup(scene, &g);
        return;
    }
    let id = new_group(scene, "Group");
    for i in chosen {
        if let Some(p) = scene.props.get_mut(i) {
            p.group_id = Some(id.clone());
        }
    }
    drop_empty(scene);
}

pub fn ungroup(scene: &mut Scene, id: &str) {
    let up = scene.groups.iter().find(|g| g.id == id).and_then(|g| g.parent_id.clone());
    for p in scene.props.iter_mut().filter(|p| p.group_id.as_deref() == Some(id)) {
        p.group_id = up.clone();
    }
    for g in scene.groups.iter_mut().filter(|g| g.parent_id.as_deref() == Some(id)) {
        g.parent_id = up.clone();
    }
    scene.groups.retain(|g| g.id != id);
}

/// Groups that lost their last item to another group.
fn drop_empty(scene: &mut Scene) {
    let used = |id: &str, scene: &Scene| scene.props.iter().any(|p| p.group_id.as_deref() == Some(id)) || scene.groups.iter().any(|g| g.parent_id.as_deref() == Some(id));
    let gone: Vec<String> = scene.groups.iter().filter(|g| !used(&g.id, scene)).map(|g| g.id.clone()).collect();
    scene.groups.retain(|g| !gone.contains(&g.id));
}

/// Keys for building, beside those of the stage.
pub fn keys(cx: &mut Cx, stage: &mut Stage) {
    let dialog = cx.ctx.memory(|m| m.top_modal_layer().is_some());
    if dialog || stage.walk.is_some() || stage.fly || cx.ctx.egui_wants_keyboard_input() {
        return;
    }
    let hit = |m: Modifiers, k: Key| cx.ctx.input_mut(|i| i.consume_key(m, k));
    if hit(Modifiers::COMMAND, Key::A) {
        let all: Vec<usize> = (0..cx.session.project.scene().props.len()).collect();
        stage.choose(&all);
    }
    let scene = cx.session.project.scene_mut();
    if hit(Modifiers::COMMAND, Key::G) {
        group(scene, stage);
    }
    // Without a prop to move, the keys are left to whoever else wants them.
    if !matches!(stage.selection, Selection::Prop(_)) {
        return;
    }
    if hit(Modifiers::NONE, Key::Escape) {
        stage.choose(&[]);
    }
    let (right, _, back) = stage.camera.basis();
    let axis = |v: Vec3| if v.x.abs() > v.z.abs() { Vec3::X * v.x.signum() } else { Vec3::Z * v.z.signum() };
    let moves = [
        (Key::ArrowRight, axis(right)),
        (Key::ArrowLeft, -axis(right)),
        (Key::ArrowUp, -axis(back)),
        (Key::ArrowDown, axis(back)),
        (Key::PageUp, Vec3::Y),
        (Key::PageDown, -Vec3::Y),
    ];
    for (k, by) in moves {
        if hit(Modifiers::NONE, k) {
            shift(scene, stage, by * STEP);
        }
    }
    for (k, by) in [(Key::Comma, 1.0), (Key::Period, -1.0)] {
        if hit(Modifiers::NONE, k) {
            turn(scene, stage, by * TURN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(at: &[[f32; 3]]) -> Scene {
        Scene { props: at.iter().map(|a| MapMeshPlacement { offset: *a, ..Default::default() }).collect(), ..Scene::default() }
    }

    #[test]
    fn items_line_up_and_spread() {
        let mut s = scene(&[[0.0, 0.0, 5.0], [10.0, 1.0, 0.0], [2.0, 0.0, 9.0]]);
        spread(&mut s, &[0, 1, 2], 0);
        assert_eq!(s.props.iter().map(|p| p.offset[0]).collect::<Vec<_>>(), [0.0, 10.0, 5.0]);
        s.props[1].locked = true;
        line_up(&mut s, &[2, 0, 1], 2);
        assert_eq!(s.props.iter().map(|p| p.offset[2]).collect::<Vec<_>>(), [9.0, 0.0, 9.0]);
    }

    #[test]
    fn seats_turn_to_the_table() {
        let mut s = scene(&[[10.0, 0.0, 0.0], [-10.0, 0.0, 0.0], [0.0, 0.0, 10.0], [0.0, 0.0, -10.0]]);
        to_middle(&mut s, &[0, 1, 2, 3], false, None);
        assert_eq!(s.props.iter().map(|p| p.rot_y_deg.abs()).collect::<Vec<_>>(), [90.0, 90.0, 0.0, 180.0]);
        for p in &s.props {
            assert!((turn_of(p) * -Vec3::Z).dot(Vec3::from(p.offset)) < -9.9, "its front is to the middle");
        }
    }
}

//! What is selected: where it stands, how it turns, and lining several things up.

use super::items::{mine_toggle, traits};
use crate::core::{Cx, Scene};
use crate::stage::build::{STEP, TURN, facing, hangs_at, hung, set_turn, stretch, turn_of};
use crate::stage::{Selection, Stage};
use data::scene::{LEVEL_SCALE, MapMeshPlacement};
use glam::{EulerRot, Quat, Vec3};
use spaces::Items;
use spaces::limits::start;
use ui::icon::{Icon, icon_text_button};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, ValueFormat, hint, property, property_with, scroll_body, section_label, slider_row, status_box, toggle_row};

#[derive(Default)]
pub struct Selected;

/// Moves the selected items that are not locked.
pub fn shift(scene: &mut Scene, stage: &Stage, by: Vec3) {
    for i in stage.chosen() {
        if let Some(p) = scene.props.get_mut(i).filter(|p| !p.locked) {
            p.offset = (Vec3::from(p.offset) + by).to_array();
        }
    }
}

/// Turns the selection about the vertical, around the first of it. One thing on a wall rolls.
pub fn turn(scene: &mut Scene, stage: &Stage, degrees: f32) {
    let chosen = stage.chosen();
    if let ([i], Some(b)) = (&chosen[..], &stage.build)
        && let Some(p) = scene.props.get_mut(*i).filter(|p| !p.locked)
        && let Some(item) = b.item(p)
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

impl Selected {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let chosen = stage.chosen();
        scroll_body(ui, "selected", |ui| match chosen[..] {
            [] => nothing(ui, cx, stage),
            [i] => one(ui, cx, stage, i),
            _ => many(ui, cx, stage, &chosen),
        });
    }
}

fn nothing(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
    ui.label(Type::Strong.text("Nothing is selected"));
    hint(ui, "Click an item in the view. Ctrl+click takes more than one.");
    section_label(ui, "The kid");
    ui.horizontal_wrapped(|ui| {
        if icon_text_button(ui, Icon::Walk, "Walk through it").on_hover_text("See the space the way others will").clicked() {
            stage.toggle_walk(&mut cx.session.project);
        }
        if ui.button("Bring it here").on_hover_text("Stands the kid where the view looks").clicked()
            && let Some(k) = cx.session.project.kid_mut()
        {
            let at = stage.camera.target;
            k.at.offset = [at.x, stage.floor(at.x, at.z, at.y + 6.0).unwrap_or(at.y), at.z];
            stage.selection = Selection::Kid;
        }
        if let Some(k) = cx.session.project.kid_mut()
            && ui.button(if k.visible { "Hide it" } else { "Show it" }).clicked()
        {
            k.visible = !k.visible;
        }
    });
}

/// Three numbers in level units from the middle of the place.
fn position(ui: &mut egui::Ui, at: &mut [f32; 3], grid: Option<Vec3>, locked: bool) {
    property_with(ui, "Position", |ui| {
        let w = ((ui.available_width() - 2.0 * 4.0) / 3.0).max(36.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_enabled_ui(!locked, |ui| {
            for (n, axis) in ["Sideways", "Height", "Depth"].into_iter().enumerate() {
                let mut v = at[n] / LEVEL_SCALE;
                let speed = if grid.is_some() { 1.0 / spaces::GRID / 6.0 } else { 0.01 };
                let r = ui.add_sized([w, 22.0], egui::DragValue::new(&mut v).speed(speed).max_decimals(2));
                let r = r.on_hover_text(format!("{axis}, measured from the middle of the place. A kid is one and a half units tall."));
                if r.changed() {
                    at[n] = v * LEVEL_SCALE;
                    if let Some(g) = grid.filter(|_| r.dragged()) {
                        at[n] = g[n] + ((at[n] - g[n]) / STEP).round() * STEP;
                    }
                }
            }
        });
    });
}

fn one(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, i: usize) {
    let grid = cx.prefs.spaces.snap.then(|| super::model::grid(cx.session.project.scene()));
    let items = cx.lib.items.clone();
    let place = cx.session.project.scene().space.as_ref().map(|s| s.place.clone());
    let Some(p) = cx.session.project.scene_mut().props.get_mut(i) else { return };
    let name = p.item.as_ref().map(|i| i.name.clone());
    let item = name.as_ref().and_then(|n| items.as_ref()?.get(n));
    let title = item.map_or_else(|| crate::stage::place::prop_name(p), |i| i.title.clone());

    ui.horizontal(|ui| {
        ui.label(Type::Title.text(&title));
        if let Some(n) = &name {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has = cx.prefs.spaces.mine.contains(n);
                if mine_toggle(ui, has, &title) {
                    if has {
                        cx.prefs.spaces.mine.remove(n);
                    } else {
                        cx.prefs.spaces.mine.insert(n.clone());
                    }
                }
            });
        }
    });
    match item {
        Some(i) => {
            hint(ui, format!("{} points, {}", i.points, i.shelf.label().to_lowercase()));
        }
        None if name.is_some() => status_box(ui, StatusKind::Warning, "This copy of the game does not have this item, so it cannot be shown."),
        None => status_box(ui, StatusKind::Warning, "Scenery or a model of your own. It stays in your design; the game cannot hold it."),
    }
    ui.add_space(space::XS);

    let mut label = crate::stage::place::prop_name(p);
    let was = label.clone();
    property_with(ui, "Name", |ui| ui.add(egui::TextEdit::singleline(&mut label).desired_width(ui.available_width())));
    if label != was {
        p.label = (!label.trim().is_empty()).then_some(label);
    }
    let locked = p.locked;
    position(ui, &mut p.offset, grid, locked);
    ui.add_enabled_ui(!locked, |ui| {
        if let Some(it) = item
            && let Some((yaw, roll)) = hangs_at(p, it)
        {
            let (mut to, mut by) = (yaw, roll);
            slider_row(ui, "Faces", &mut to, -180.0..=180.0, yaw, ValueFormat::unit(1, "°"));
            slider_row(ui, "Roll", &mut by, -180.0..=180.0, 0.0, ValueFormat::unit(1, "°"));
            if (to, by) != (yaw, roll) {
                if grid.is_some() && by != roll && ui.input(|i| i.pointer.primary_down()) {
                    by = (by / TURN).round() * TURN;
                }
                set_turn(p, hung(to, by) * start(it.turn));
            }
            return;
        }
        let was = (p.rot_y_deg, p.rot_x_deg, p.rot_z_deg);
        slider_row(ui, "Turn", &mut p.rot_y_deg, -180.0..=180.0, 0.0, ValueFormat::unit(1, "°"));
        let leaning = p.rot_x_deg.abs() > 0.05 || p.rot_z_deg.abs() > 0.05;
        if item.is_none_or(|i| i.leans) || leaning {
            slider_row(ui, "Lean forward", &mut p.rot_x_deg, -180.0..=180.0, 0.0, ValueFormat::unit(1, "°"));
            slider_row(ui, "Lean sideways", &mut p.rot_z_deg, -180.0..=180.0, 0.0, ValueFormat::unit(1, "°"));
        }
        // Typed angles stay as typed; those from a slider go in steps.
        if grid.is_some() && was != (p.rot_y_deg, p.rot_x_deg, p.rot_z_deg) && ui.input(|i| i.pointer.primary_down()) {
            for v in [&mut p.rot_y_deg, &mut p.rot_x_deg, &mut p.rot_z_deg] {
                *v = (*v / TURN).round() * TURN;
            }
        }
        if let Some(it) = item.filter(|i| i.stretches) {
            let mut by = p.item.as_ref().map_or([1.0; 3], |i| i.stretch);
            let was = by;
            for (v, side) in by.iter_mut().zip(["Width", "Height", "Depth"]) {
                slider_row(ui, side, v, 0.1..=5.0, 1.0, ValueFormat::PERCENT);
            }
            if by != was {
                stretch(p, it, by.map(|v| v.clamp(0.01, 100.0)));
            }
        }
    });
    toggle_row(ui, "Locked in place", &mut p.locked);
    toggle_row(ui, "Visible", &mut p.visible);
    let (at, sized) = (p.offset, (p.scale - 1.0).abs() > 1e-3);

    ui.add_space(space::S);
    ui.horizontal_wrapped(|ui| {
        let scene = cx.session.project.scene_mut();
        if !item.is_some_and(|i| i.wall) && ui.add_enabled(!locked, egui::Button::new("On the ground")).on_hover_text("Down onto what is under it").clicked() {
            let y = stage.floor_without(at[0], at[2], at[1] + 1.0, &[i]).or_else(|| stage.floor_without(at[0], at[2], f32::MAX, &[i]));
            scene.props[i].offset[1] = y.unwrap_or(at[1]);
        }
        if sized && ui.button("Normal size").clicked() {
            scene.props[i].scale = 1.0;
        }
        if ui.button("Look at").clicked() {
            stage.frame_selection(scene);
        }
        if ui.button("Duplicate").clicked() {
            stage.duplicate_selection(&mut cx.session.project);
            return;
        }
        if ui.add_enabled(!locked, egui::Button::new("Delete")).clicked() {
            stage.delete_selection(&mut cx.session.project);
        }
    });

    let Some(i) = item else { return };
    section_label(ui, "In the game");
    let copies = if i.most > i.copies { format!("{} in one place, {} once the item is upgraded", i.copies, i.most) } else { format!("{} in one place", i.copies) };
    property(ui, "Copies", copies);
    if place.is_some_and(|p| p.lends.contains(&i.def) || i.is_free_in(&p.level)) {
        property(ui, "Lent here", "Everyone can use it in this place");
    }
    for t in traits(i) {
        hint(ui, t);
    }
}

fn many(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, chosen: &[usize]) {
    let items = cx.lib.items.clone();
    let scene = cx.session.project.scene_mut();
    let points: u32 = chosen.iter().filter_map(|i| items.as_ref()?.get(&scene.props.get(*i)?.item.as_ref()?.name)).map(|i| i.points).sum();
    ui.label(Type::Title.text(format!("{} things", chosen.len())));
    hint(ui, format!("{points} points together. The one picked last leads: others line up with it."));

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
        if ui.button("Group").on_hover_text("Ctrl+G").clicked() {
            super::layout::group(scene, stage);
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
        if ui.button("Duplicate").clicked() {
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

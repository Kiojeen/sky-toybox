//! The selected thing: where it is, how big, what it is made of.

use crate::core::{Action, Cx};
use crate::stage::build::{hangs_at, hung, set_turn, stretch};
use crate::stage::place::{pretty_name, prop_name};
use crate::stage::{Selection, Stage};
use data::scene::{AvatarSceneTransform, MapMeshPlacement};
use ui::icon::{Icon, icon_text_button};
use ui::theme::{Type, space};
use ui::widgets::{StatusKind, ValueFormat, hint, property, property_with, scroll_body, section_label, slider_row, status_box, toggle_row};

const TURN: std::ops::RangeInclusive<f32> = -180.0..=180.0;

pub fn show(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
    scroll_body(ui, "place", |ui| match stage.selection {
        Selection::Kid => kid(ui, cx, stage),
        Selection::Prop(i) => match stage.chosen() {
            all if all.len() > 1 => super::arrange::many(ui, cx, stage, &all),
            _ => prop(ui, cx, stage, i),
        },
        Selection::Piece(i) => piece(ui, cx, stage, i),
    });
}

fn position(ui: &mut egui::Ui, at: &mut [f32; 3]) {
    property_with(ui, "Position", |ui| {
        let w = ((ui.available_width() - 2.0 * 4.0) / 3.0).max(36.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        for (v, axis) in at.iter_mut().zip(["Sideways", "Height", "Depth"]) {
            ui.add_sized([w, 22.0], egui::DragValue::new(v).speed(0.1).max_decimals(1)).on_hover_text(format!("{axis}. A kid is about 15 tall."));
        }
    });
}

fn kid(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
    let Some(k) = cx.session.project.kid_mut() else {
        super::no_kid(ui, cx);
        return;
    };
    let id = k.id;
    name(ui, &mut k.name);
    position(ui, &mut k.at.offset);
    slider_row(ui, "Turn", &mut k.at.yaw_deg, TURN, 0.0, ValueFormat::DEGREES);
    slider_row(ui, "Size", &mut k.at.scale, 0.2..=4.0, 1.0, ValueFormat::PERCENT);
    slider_row(ui, "Lean forward", &mut k.at.pitch_deg, TURN, 0.0, ValueFormat::DEGREES);
    slider_row(ui, "Lean sideways", &mut k.at.roll_deg, TURN, 0.0, ValueFormat::DEGREES);
    toggle_row(ui, "Visible", &mut k.visible);
    ui.add_space(space::S);
    ui.horizontal_wrapped(|ui| {
        if ui.button("On the ground").on_hover_text("Stands the kid on what is under it").clicked() {
            let [x, y, z] = k.at.offset;
            k.at.offset[1] = stage.floor(x, z, y + 12.0).or_else(|| stage.floor(x, z, f32::MAX)).unwrap_or(0.0);
        }
        if ui.button("Face the camera").clicked() {
            let d = stage.camera.eye() - glam::Vec3::from(k.at.offset);
            k.at.yaw_deg = d.x.atan2(d.z).to_degrees() - 180.0;
            k.at.yaw_deg = (k.at.yaw_deg + 180.0).rem_euclid(360.0) - 180.0;
        }
        if ui.button("Straighten").on_hover_text("Back to its normal size, upright").clicked() {
            k.at = AvatarSceneTransform { offset: k.at.offset, ..Default::default() };
        }
    });
    section_label(ui, "Take it further");
    if icon_text_button(ui, Icon::Print, "Print as a figure").clicked() {
        cx.act(Action::PrintKid(id));
    }
}

fn name(ui: &mut egui::Ui, name: &mut String) {
    property_with(ui, "Name", |ui| {
        ui.add(egui::TextEdit::singleline(name).desired_width(ui.available_width()));
    });
}

fn prop(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, i: usize) {
    let items = cx.lib.items.clone();
    let Some(p) = cx.session.project.scene_mut().props.get_mut(i) else { return };
    let item = p.item.as_ref().and_then(|it| items.as_ref()?.get(&it.name));
    if let Some(it) = item {
        hint(ui, it.shelf.label());
    } else if p.item.is_some() && items.is_some() {
        status_box(ui, StatusKind::Warning, "This copy of the game does not have this item, so it cannot be shown.");
    }
    let mut title = prop_name(p);
    let was = title.clone();
    name(ui, &mut title);
    if title != was {
        p.label = (!title.trim().is_empty()).then_some(title);
    }
    position(ui, &mut p.offset);
    if let Some(it) = item
        && let Some((yaw, roll)) = hangs_at(p, it)
    {
        let (mut to, mut by) = (yaw, roll);
        slider_row(ui, "Faces", &mut to, TURN, yaw, ValueFormat::DEGREES);
        slider_row(ui, "Roll", &mut by, TURN, 0.0, ValueFormat::DEGREES);
        if (to, by) != (yaw, roll) {
            set_turn(p, hung(to, by) * items::start(it.turn));
        }
    } else {
        slider_row(ui, "Turn", &mut p.rot_y_deg, TURN, 0.0, ValueFormat::DEGREES);
        slider_row(ui, "Tilt", &mut p.rot_x_deg, TURN, 0.0, ValueFormat::DEGREES);
        slider_row(ui, "Roll", &mut p.rot_z_deg, TURN, 0.0, ValueFormat::DEGREES);
    }
    slider_row(ui, "Size", &mut p.scale, 0.05..=10.0, 1.0, ValueFormat::PERCENT);
    if let Some(it) = item.filter(|i| i.stretches) {
        let was = p.item.as_ref().map_or([1.0; 3], |i| i.stretch);
        let mut by = was;
        for (v, side) in by.iter_mut().zip(["Width", "Height", "Depth"]) {
            slider_row(ui, side, v, 0.1..=5.0, 1.0, ValueFormat::PERCENT);
        }
        if by != was {
            stretch(p, it, by.map(|v| v.clamp(0.01, 100.0)));
        }
    }
    property_with(ui, "Colour", |ui| {
        ui.color_edit_button_rgb(&mut p.tint);
        if p.tint != [1.0; 3] && ui.button("Plain").clicked() {
            p.tint = [1.0; 3];
        }
    });
    toggle_row(ui, "Locked in place", &mut p.locked);
    toggle_row(ui, "Visible", &mut p.visible);
    let p = p.clone();
    ui.add_space(space::S);
    ui.horizontal_wrapped(|ui| {
        if ui.button("On the ground").clicked() {
            let [x, y, z] = p.offset;
            let floor = stage.floor(x, z, y - 0.5).unwrap_or(0.0);
            if let Some(q) = cx.session.project.scene_mut().props.get_mut(i) {
                q.offset[1] = floor;
            }
        }
        if ui.button("Make a copy").clicked() {
            stage.duplicate_selection(&mut cx.session.project);
        }
        if ui.button("Delete").clicked() {
            stage.delete_selection(&mut cx.session.project);
        }
    });
    made_of(ui, cx, &p);
}

fn piece(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, i: usize) {
    let Some(p) = stage.set().pieces().get(i).cloned() else { return };
    ui.label(Type::Strong.text(prop_name(&p)));
    let movable = crate::stage::level::movable(&p);
    hint(ui, if movable {
        "Part of the level. Move, turn or size it here or with the handles; the level itself is not changed."
    } else {
        "Part of the level's ground, which stays where it is. It can be hidden."
    });
    ui.add_space(space::XS);
    let Some(level) = &mut cx.session.project.scene_mut().level else { return };
    let hidden = level.hidden.contains(&i);
    if movable {
        let was = level.moved.get(&i).copied().unwrap_or_default();
        let mut m = was;
        let mut at = [p.offset[0] + m.by[0], p.offset[1] + m.by[1], p.offset[2] + m.by[2]];
        position(ui, &mut at);
        m.by = [at[0] - p.offset[0], at[1] - p.offset[1], at[2] - p.offset[2]];
        slider_row(ui, "Turn", &mut m.yaw_deg, TURN, 0.0, ValueFormat::DEGREES);
        slider_row(ui, "Tilt", &mut m.pitch_deg, TURN, 0.0, ValueFormat::DEGREES);
        slider_row(ui, "Roll", &mut m.roll_deg, TURN, 0.0, ValueFormat::DEGREES);
        slider_row(ui, "Size", &mut m.scale, 0.05..=10.0, 1.0, ValueFormat::PERCENT);
        if m != was {
            if m.is_none() {
                level.moved.remove(&i);
            } else {
                level.moved.insert(i, m);
            }
        }
    }
    let moved = level.moved.contains_key(&i);
    ui.add_space(space::S);
    let mut go = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("Look at").on_hover_text("Brings it into view").clicked() {
            go = Some(Go::Look);
        }
        if ui.button("Take the kid there").on_hover_text("Stands the kid beside it, facing it").clicked() {
            go = Some(Go::Kid);
        }
        if ui.button(if hidden { "Show" } else { "Hide" }).clicked() && !level.hidden.remove(&i) {
            level.hidden.insert(i);
        }
        if moved && ui.button("Put back").on_hover_text("Where the level has it").clicked() {
            level.moved.remove(&i);
        }
        if ui.add_enabled(!p.mesh_name.contains(':'), egui::Button::new("Copy into the scene")).on_hover_text("A prop of the scene's own, to colour freely").clicked() {
            go = Some(Go::Copy);
        }
    });
    match go {
        Some(Go::Copy) => stage.duplicate_selection(&mut cx.session.project),
        Some(Go::Kid) => {
            stage.take_kid_to(&mut cx.session.project, i);
        }
        Some(Go::Look) => {
            stage.frame_pieces(&[i]);
        }
        None => {}
    }
    made_of(ui, cx, &p);
}

enum Go {
    Look,
    Kid,
    Copy,
}

fn made_of(ui: &mut egui::Ui, cx: &mut Cx, p: &MapMeshPlacement) {
    section_label(ui, "Made of");
    property(ui, "Mesh", p.mesh_name.trim_start_matches("import:"));
    if p.diffuse_tex.is_empty() || p.diffuse_tex.contains(':') {
        return;
    }
    property_with(ui, "Texture", |ui| {
        if ui.link(pretty_name(&p.diffuse_tex)).on_hover_text("Open it in Textures").clicked() {
            cx.act(Action::ShowTexture(p.diffuse_tex.clone()));
        }
    });
}

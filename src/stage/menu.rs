//! The menu of a right-click in the picture: what can be done with the thing under the pointer,
//! and with the spot of ground it is on.

use super::gizmo::Lens;
use super::place::{group_of, prop_name};
use super::{Selection, Stage};
use crate::core::{Action, Cx, Section};
use egui::Response;
use glam::Vec3;
use ui::theme::Type;

/// Where the menu was opened.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Opened {
    on: Selection,
    /// Nothing but ground or sky was there.
    empty: bool,
    /// The ground under the pointer.
    ground: Option<[f32; 3]>,
}

impl Stage {
    /// Opens and draws the menu. The thing under the pointer is selected as it opens, so that
    /// its marks show what the menu is about.
    pub(super) fn picture_menu(&mut self, r: &Response, lens: &Lens, cx: &mut Cx) {
        if r.secondary_clicked()
            && let Some(p) = r.interact_pointer_pos()
        {
            let hit = self.pick_at(lens, p, &mut cx.session.project);
            let y = cx.session.project.kid().map_or(0.0, |k| k.at.offset[1]);
            let at = self.ground_at(lens, p, y);
            // Without ground there, the view's own target is what comes back.
            let ground = self.floor(at[0], at[2], at[1] + 1.0).map(|y| [at[0], y, at[2]]);
            self.view.opened = Opened { on: self.selection, empty: !hit, ground };
        }
        let opened = self.view.opened;
        r.context_menu(|ui| {
            ui.set_min_width(190.0);
            if !opened.empty && opened.on == self.selection {
                match opened.on {
                    Selection::Kid => self.kid_menu(ui, cx),
                    Selection::Prop(i) => self.prop_menu(ui, cx, i),
                    Selection::Piece(i) => self.piece_menu(ui, cx, i),
                }
                ui.separator();
            }
            self.ground_menu(ui, cx, opened.ground);
        });
    }

    fn kid_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some((id, name)) = cx.session.project.kid().map(|k| (k.id, k.name.clone())) else { return };
        ui.label(Type::Strong.text(name));
        if ui.button("Look at").clicked() {
            self.frame_selection(cx.session.project.scene());
        }
        if ui.button("Walk as the kid").clicked() {
            self.toggle_walk(&mut cx.session.project);
        }
        if ui.button("Dress and pose").clicked() {
            cx.act(Action::SelectKid(id));
            cx.act(Action::Go(Section::Avatar));
        }
        if ui.button("Make a copy").clicked() {
            self.duplicate_selection(&mut cx.session.project);
        }
        if cx.session.project.scene().kids.len() > 1 && ui.button("Remove").clicked() {
            self.delete_selection(&mut cx.session.project);
        }
    }

    fn prop_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: usize) {
        let Some(name) = cx.session.project.scene().props.get(i).map(prop_name) else { return };
        ui.label(Type::Strong.text(name));
        if ui.button("Look at").clicked() {
            self.frame_selection(cx.session.project.scene());
        }
        if ui.button("Make a copy").clicked() {
            self.duplicate_selection(&mut cx.session.project);
        }
        if ui.button("Hide").on_hover_text("The Scene panel shows it again").clicked()
            && let Some(p) = cx.session.project.scene_mut().props.get_mut(i)
        {
            p.visible = false;
            self.selection = Selection::Kid;
        }
        if ui.button("Remove").clicked() {
            self.delete_selection(&mut cx.session.project);
        }
    }

    fn piece_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: usize) {
        let Some(piece) = self.set.pieces().get(i) else { return };
        let group = group_of(piece);
        ui.label(Type::Strong.text(prop_name(piece)));
        if ui.button("Look at").clicked() {
            self.frame_pieces(&[i]);
        }
        if ui.button("Take the kid there").clicked() {
            self.take_kid_to(&mut cx.session.project, i);
        }
        if ui.button("Copy as a prop").on_hover_text("A copy of your own, to place anywhere in the scene").clicked() {
            self.duplicate_selection(&mut cx.session.project);
        }
        let Some(level) = &mut cx.session.project.scene_mut().level else { return };
        if level.moved.contains_key(&i) && ui.button("Put back").on_hover_text("Where the level has it").clicked() {
            level.moved.remove(&i);
        }
        if ui.button("Hide").clicked() {
            level.hidden.insert(i);
            self.selection = Selection::Kid;
        }
        // Counting looks at every piece of the level, which is quick enough while a menu is open.
        let like: Vec<usize> = self.set.pieces().iter().enumerate().filter(|(_, p)| group_of(p) == group).map(|(k, _)| k).collect();
        if like.len() > 1 && ui.button(format!("Hide all {} like it", like.len())).clicked() {
            level.hidden.extend(like);
            self.selection = Selection::Kid;
        }
    }

    fn ground_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, ground: Option<[f32; 3]>) {
        let project = &mut cx.session.project;
        let may = ground.is_some() && project.kid().is_some();
        let kid = ui.add_enabled(may, egui::Button::new("Bring the kid here")).clicked();
        let walk = ui.add_enabled(may, egui::Button::new("Walk from here")).clicked();
        if let Some(at) = ground.filter(|_| kid || walk) {
            if let Some(k) = project.kid_mut() {
                k.at.offset = at;
            }
            self.selection = Selection::Kid;
            self.camera.target = Vec3::from(at) + Vec3::Y * 7.8;
            if walk {
                self.toggle_walk(project);
            }
        }
        if let Some(at) = ground
            && ui.button("Look here").clicked()
        {
            self.camera.target = Vec3::from(at) + Vec3::Y * 4.0;
        }
        if let Some(level) = &mut project.scene_mut().level
            && !level.hidden.is_empty()
            && ui.button(format!("Show the {} hidden", level.hidden.len())).clicked()
        {
            level.hidden.clear();
        }
    }
}

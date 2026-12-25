//! The view's controls on a phone held upright: round buttons under the thumb at the right, and
//! what can be done with a thing that was tapped.

use super::view::Tool;
use super::{Selection, Stage};
use crate::core::{Action, Cx};
use egui::{Align2, Rect, Sense, pos2, vec2};
use ui::icon::{Icon, icon_button, paint_icon, round_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{floating_frame, toggle_row};

/// The height of what can be done with a thing: a picture and a word.
const DEED: f32 = 50.0;

impl Stage {
    /// The buttons down the right edge of `room`. `may_go` where one can walk and fly, `posing`
    /// while joints are worked on.
    pub(super) fn hand_tools(&mut self, ui: &mut egui::Ui, room: Rect, cx: &mut Cx, may_go: bool, posing: bool) {
        let going = self.walk.is_some() || self.fly;
        if self.few_tools && !posing {
            self.tool = Tool::Select;
        }
        let mut walk = false;
        egui::Area::new(egui::Id::unique("stage-tools"))
            .order(egui::Order::Middle)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(room.right_top() + vec2(-space::S, space::S))
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.spacing_mut().item_spacing.y = space::S;
                if going {
                    if round_button(ui, Icon::Close, false, if self.fly { "Stop flying" } else { "Stop walking" }).clicked() {
                        (walk, self.fly) = (self.walk.is_some(), false);
                    }
                    return;
                }
                if posing {
                    for (t, icon, tip) in [(Tool::Turn, Icon::Rotate, "Turn joints"), (Tool::Move, Icon::Move, "Move joints")] {
                        if round_button(ui, icon, self.tool == t, tip).clicked() {
                            self.tool = if self.tool == t { Tool::Select } else { t };
                        }
                    }
                }
                if may_go {
                    walk = round_button(ui, Icon::Walk, false, "Walk and fly as the kid").clicked();
                    if !self.few_tools && round_button(ui, Icon::Video, false, "Fly the camera").clicked() {
                        self.fly = true;
                    }
                }
                let camera = round_button(ui, Icon::Aperture, false, "Camera angles and lens");
                egui::Popup::menu(&camera).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    self.camera_menu(ui, cx);
                    toggle_row(ui, "Handles and marks", &mut self.overlays);
                    if may_go && !self.few_tools {
                        toggle_row(ui, "Keep things to a grid", &mut cx.prefs.grid);
                    }
                    ui.add_space(space::XS);
                    ui.columns(2, |cols| {
                        if cols[0].button("Find the kid").clicked() {
                            self.frame_selection(cx.session.project.scene());
                            cols[0].close();
                        }
                        if cols[1].button("Only the view").clicked() {
                            cx.act(Action::HideUi);
                            cols[1].close();
                        }
                    });
                });
            });
        if walk {
            self.touched = false;
            self.toggle_walk(&mut cx.session.project);
        }
    }

    /// The name of what is selected.
    fn selected_name(&self, cx: &Cx) -> Option<String> {
        let scene = cx.session.project.scene();
        match self.selection {
            Selection::Kid => scene.active_kid().map(|k| k.name.clone()),
            Selection::Prop(i) => match self.chosen().len() {
                n if n > 1 => Some(format!("{n} things")),
                _ => scene.props.get(i).map(super::place::prop_name),
            },
            Selection::Piece(_) => {
                let m = self.set.composed().get(self.set.index_of(self.selection)?)?;
                Some(m.label.clone().unwrap_or_else(|| super::place::group_of(m)))
            }
        }
    }

    /// What can be done with the thing that was tapped or just placed, at the bottom of the view.
    pub(super) fn offer(&mut self, ui: &mut egui::Ui, room: Rect, cx: &mut Cx) {
        if self.offered != self.selection {
            self.offered = self.selection;
            self.touched |= self.selection != Selection::Kid;
        }
        // Above an open panel there is no room for more than the picture.
        if room.height() < 340.0 || !self.touched || self.few_tools || self.walk.is_some() || self.fly {
            return;
        }
        let Some(name) = self.selected_name(cx) else {
            self.touched = false;
            return;
        };
        let last = self.selection == Selection::Kid && cx.session.project.scene().kids.len() < 2;
        let width = (room.width() - 2.0 * space::S).min(420.0);
        egui::Area::new(egui::Id::unique("stage-offer"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(room.center_bottom() - vec2(0.0, space::S))
            .constrain(false)
            .show(ui.ctx(), |ui| {
                floating_frame().corner_radius(16.0).inner_margin(egui::Margin { left: 6, right: 6, top: 4, bottom: 4 }).show(ui, |ui| {
                    ui.set_width(width - 14.0);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(space::S);
                        let w = ui.available_width() - 40.0;
                        ui.allocate_ui_with_layout(vec2(w, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_min_width(w);
                            ui.add(egui::Label::new(Type::Strong.text(name)).truncate());
                        });
                        if icon_button(ui, Icon::Close, "Let go of it").clicked() {
                            (self.selection, self.tool, self.touched) = (Selection::Kid, Tool::Select, false);
                        }
                    });
                    ui.horizontal(|ui| {
                        let w = ui.available_width() / 6.0;
                        for (t, icon, name) in [(Tool::Move, Icon::Move, "Move"), (Tool::Turn, Icon::Rotate, "Turn"), (Tool::Size, Icon::Scale, "Size")] {
                            if deed(ui, w, icon, name, self.tool == t, true) {
                                self.tool = if self.tool == t { Tool::Select } else { t };
                                self.overlays = true;
                            }
                        }
                        if deed(ui, w, Icon::Copy, "Copy", false, true) {
                            self.duplicate_selection(&mut cx.session.project);
                        }
                        if deed(ui, w, Icon::Sliders, "Details", false, true) {
                            self.details = true;
                        }
                        if deed(ui, w, Icon::Trash, "Delete", false, !last) {
                            self.delete_selection(&mut cx.session.project);
                            (self.tool, self.touched) = (Tool::Select, false);
                        }
                    });
                });
            });
    }
}

/// One thing to do, as a picture over a word.
fn deed(ui: &mut egui::Ui, width: f32, icon: Icon, name: &str, on: bool, may: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, DEED), if may { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, may, on, name));
    let p = palette();
    if on || resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(r.shrink(2.0), ui::theme::radius(), if on { p.select_bg } else { p.widget_active });
    }
    let ink = if on { p.accent } else { p.text }.gamma_multiply(if may { 1.0 } else { 0.35 });
    paint_icon(ui.painter(), Rect::from_center_size(pos2(r.center().x, r.top() + 18.0), vec2(19.0, 19.0)), icon, ink);
    ui.painter().text(pos2(r.center().x, r.bottom() - 11.0), Align2::CENTER_CENTER, name, Type::Caption.font(), ink);
    resp.clicked()
}

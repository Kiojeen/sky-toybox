//! The animations of the project, and what to do with the open one.

use super::Animate;
use crate::core::project::own_play;
use crate::core::{Action, Cx, Section};
use data::kid::motion::{MAX_FRAMES, Motion, RATE};
use ui::icon::{Icon, icon_text_button, primary_button};
use ui::theme::space;
use ui::widgets::{ValueFormat, empty_state, hint, property_with, scroll_body, section_label, text_row, toggle_row};

/// The animation whose name is being changed, and whether its field has the keyboard yet.
#[derive(Default)]
pub struct Naming(Option<(u64, bool)>);

/// "2.0 s, 3 poses".
fn about(m: &Motion) -> String {
    let n = m.keys.len();
    format!("{:.1} s, {n} {}", m.secs(), if n == 1 { "pose" } else { "poses" })
}

impl Animate {
    pub(super) fn animations(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        scroll_body(ui, "animations", |ui| {
            ui.horizontal(|ui| {
                if primary_button(ui, Icon::Plus, "New animation").clicked() {
                    self.make(cx);
                }
                if icon_text_button(ui, Icon::Import, "Import").on_hover_text("From a Sky Toybox animation (.toyanim), glTF (.glb) or motion capture (.bvh). You can also drop files on the window").clicked() {
                    self.files.import(cx);
                }
            });
            ui.add_space(space::XS);
            if cx.session.project.animations.is_empty() {
                empty_state(ui, Icon::Animate, "No animations yet", "Make one from poses of your own, or change one of the game's emotes.", None);
                return;
            }
            self.rows(ui, cx);
            self.settings(ui, cx);
        });
    }

    fn rows(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let (mut open, mut copy, mut delete) = (None, None, None);
        for m in &mut cx.session.project.animations {
            if let Naming(Some((id, ready))) = &mut self.naming
                && *id == m.id
            {
                let r = ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(f32::INFINITY).hint_text("Name").char_limit(80));
                if !std::mem::replace(ready, true) {
                    r.request_focus();
                } else if r.lost_focus() || !r.has_focus() {
                    self.naming = Naming(None);
                    if m.name.trim().is_empty() {
                        m.name = "Animation".into();
                    }
                }
                continue;
            }
            let r = text_row(ui, m.id == self.open, Some(Icon::Animate), &m.name, &about(m));
            if r.double_clicked() {
                self.naming = Naming(Some((m.id, false)));
            } else if r.clicked() {
                open = Some(m.id);
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    self.naming = Naming(Some((m.id, false)));
                    ui.close();
                }
                if ui.button("Duplicate").clicked() {
                    copy = Some(m.clone());
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    delete = Some(m.id);
                    ui.close();
                }
            });
        }
        if let Some(id) = open.filter(|id| *id != self.open) {
            self.show_animation(id);
        }
        if let Some(m) = copy {
            let id = cx.session.project.add_animation(m);
            self.show_animation(id);
        }
        if let Some(id) = delete {
            let used = cx.session.project.uses_of(id);
            cx.session.project.animations.retain(|m| m.id != id);
            if used > 0 {
                let what = if used == 1 { "One kid or part of the film".to_owned() } else { format!("{used} kids and parts of the film") };
                cx.notes.info(format!("{what} played it and will stand instead. Ctrl+Z brings it back"));
            }
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(m) = cx.session.project.animation_mut(self.open) else { return };
        section_label(ui, "This animation");
        property_with(ui, "Length", |ui| {
            let mut secs = m.secs();
            let drag = ValueFormat::unit(2, " s").drag(&mut secs, 1.0 / RATE..=MAX_FRAMES as f32 / RATE).speed(0.02);
            if ui.add(drag).on_hover_text("No pose is cut off. To stretch them along, hold Shift and drag the end on the timeline").changed() {
                m.set_frames((secs * RATE).round() as u32, false);
            }
        });
        toggle_row(ui, "Repeats", &mut m.looping);
        section_label(ui, "Use it");
        let (label, looping) = (m.name.clone(), m.looping);
        let clips = own_play(self.open);
        ui.horizontal_wrapped(|ui| {
            if icon_text_button(ui, Icon::Kid, "Give it to the kid").on_hover_text("The selected kid does this in Avatar and World").clicked() {
                cx.act(Action::Emote { label: label.clone(), clips: clips.clone(), effects: true });
                if let Some(k) = cx.session.project.kid_mut() {
                    k.play.looping = looping;
                    cx.notes.info(format!("{} now does \u{201c}{label}\u{201d}", k.name));
                }
            }
            if icon_text_button(ui, Icon::Film, "Put it in the film").on_hover_text("The selected kid does this at the playhead in Film").clicked() {
                cx.act(Action::ActInFilm { label, clips, looping });
            }
        });
        hint(ui, format!("It is also with the emotes in {} and {}, and stays in this project.", Section::Avatar.title(), Section::Film.title()));
    }
}

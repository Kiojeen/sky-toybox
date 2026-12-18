//! Everything in the scene as a list: kids, props in groups, and the level's pieces.

use crate::core::Cx;
use crate::stage::place::{prop_name, pretty_name};
use crate::stage::{Selection, Stage};
use egui::{Rect, vec2};
use data::scene::SceneGroup;
use ui::icon::{Icon, icon_button, paint_icon};
use ui::palette;
use ui::theme::{Type, height, space};
use ui::widgets::{fold, hint, paint_text, row, scroll_body, search_field_id};

#[derive(Clone, PartialEq)]
enum Named {
    Kid(u64),
    Prop(usize),
    Group(String),
}

#[derive(Default)]
pub struct Cast {
    renaming: Option<(Named, String, bool)>,
    pieces: String,
    only_hidden: bool,
}

/// What was asked of a row.
#[derive(Default)]
struct Asked {
    select: bool,
    rename: bool,
    eye: bool,
    menu: Option<egui::Response>,
}

impl Cast {
    /// A row with an eye; a text field instead while it is being renamed. `name` is written
    /// when a new name is given.
    fn line(&mut self, ui: &mut egui::Ui, id: Named, on: bool, icon: Icon, name: &mut String, shown: Option<bool>, indent: f32) -> Asked {
        if let Some((at, text, fresh)) = &mut self.renaming
            && *at == id
        {
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
            if std::mem::take(fresh) {
                r.request_focus();
            }
            if r.lost_focus() {
                let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !text.trim().is_empty();
                if keep {
                    *name = text.trim().to_owned();
                }
                self.renaming = None;
            }
            return Asked::default();
        }
        let mut out = Asked::default();
        let (r, eye) = eye_row(ui, on, Some((icon, indent)), name, shown);
        out.eye = eye;
        out.select = r.clicked();
        out.rename = r.double_clicked();
        if out.rename {
            self.renaming = Some((id, name.clone(), true));
        }
        out.menu = Some(r);
        out
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        scroll_body(ui, "cast", |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            self.kids(ui, cx, stage);
            self.props(ui, cx, stage);
            self.level(ui, cx, stage);
        });
    }

    fn kids(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        head(ui, "Kids", |ui| {
            if icon_button(ui, Icon::Plus, "Add a kid").clicked() {
                stage.add_kid(&mut cx.session.project, false, None);
            }
            let many = cx.session.project.scene().kids.len() > 1;
            if ui.add_enabled_ui(many, |ui| icon_button(ui, Icon::List, "Line everyone up facing the camera")).inner.clicked() {
                stage.line_up(&mut cx.session.project);
            }
        });
        let ids: Vec<u64> = cx.session.project.scene().kids.iter().map(|k| k.id).collect();
        for id in ids {
            let scene = cx.session.project.scene_mut();
            let on = scene.active == id && stage.selection == Selection::Kid;
            let Some(k) = scene.kid_mut(id) else { continue };
            let a = self.line(ui, Named::Kid(id), on, Icon::Kid, &mut k.name, Some(k.visible), 0.0);
            if a.eye {
                k.visible = !k.visible;
            }
            if a.select {
                scene.active = id;
                stage.selection = Selection::Kid;
            }
            let Some(r) = a.menu else { continue };
            r.context_menu(|ui| {
                let project = &mut cx.session.project;
                project.scene_mut().active = id;
                stage.selection = Selection::Kid;
                if ui.button("Rename").clicked() {
                    self.renaming = Some((Named::Kid(id), project.kid().map(|k| k.name.clone()).unwrap_or_default(), true));
                }
                if ui.button("Make a copy").clicked() {
                    stage.add_kid(project, true, None);
                }
                if ui.button("Look at").clicked() {
                    stage.frame_selection(project.scene());
                }
                ui.separator();
                if ui.button("Delete").clicked() {
                    stage.delete_kid(project, id);
                }
            });
        }
        if cx.session.project.scene().kids.is_empty() {
            hint(ui, "Nobody is here yet.");
        }
    }

    fn props(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        head(ui, "Props", |ui| {
            if icon_button(ui, Icon::FolderFilled, "New group").clicked() {
                let scene = cx.session.project.scene_mut();
                let id = (1..).map(|n| format!("g{n}")).find(|n| !scene.groups.iter().any(|g| &g.id == n)).unwrap_or_default();
                scene.groups.push(SceneGroup { id: id.clone(), name: "Group".into(), parent_id: None, visible: true, locked: false });
                // The selected prop goes in, so a group is rarely empty.
                if let Selection::Prop(i) = stage.selection && let Some(p) = scene.props.get_mut(i) {
                    p.group_id = Some(id.clone());
                }
                self.renaming = Some((Named::Group(id), "Group".into(), true));
            }
        });
        let scene = cx.session.project.scene_mut();
        if scene.props.is_empty() && scene.groups.is_empty() {
            hint(ui, "Pick scenery under Props, or drop a model file on the window.");
            return;
        }
        let groups = scene.groups.clone();
        // Props of a group that is gone count as loose.
        let home = |g: &Option<String>| g.as_ref().filter(|g| groups.iter().any(|x| &x.id == *g)).cloned();
        self.prop_rows(ui, cx, stage, None, &home, 0.0);
        for g in groups.iter().filter(|g| g.parent_id.is_none()) {
            self.group(ui, cx, stage, &groups, g, &home, 0.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn group(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, all: &[SceneGroup], g: &SceneGroup, home: &dyn Fn(&Option<String>) -> Option<String>, indent: f32) {
        let mut name = g.name.clone();
        let a = self.line(ui, Named::Group(g.id.clone()), false, Icon::FolderFilled, &mut name, Some(g.visible), indent);
        let scene = cx.session.project.scene_mut();
        if let Some(live) = scene.groups.iter_mut().find(|x| x.id == g.id) {
            live.name = name;
            live.visible ^= a.eye;
        }
        if let Some(r) = a.menu {
            r.context_menu(|ui| {
                let scene = cx.session.project.scene_mut();
                if ui.button("Rename").clicked() {
                    self.renaming = Some((Named::Group(g.id.clone()), g.name.clone(), true));
                }
                if ui.button("Ungroup").on_hover_text("Keeps what is inside").clicked() {
                    for p in scene.props.iter_mut().filter(|p| p.group_id.as_ref() == Some(&g.id)) {
                        p.group_id = g.parent_id.clone();
                    }
                    for c in scene.groups.iter_mut().filter(|c| c.parent_id.as_ref() == Some(&g.id)) {
                        c.parent_id = g.parent_id.clone();
                    }
                    scene.groups.retain(|x| x.id != g.id);
                }
                if ui.button("Delete with everything inside").clicked() {
                    scene.props.retain(|p| p.group_id.as_ref() != Some(&g.id));
                    scene.groups.retain(|x| x.id != g.id);
                    stage.selection = Selection::Kid;
                }
            });
        }
        self.prop_rows(ui, cx, stage, Some(&g.id), home, indent + 16.0);
        // Damaged files could nest groups in a ring; a depth limit ends it.
        if indent < 16.0 * 16.0 {
            for c in all.iter().filter(|c| c.parent_id.as_ref() == Some(&g.id)) {
                self.group(ui, cx, stage, all, c, home, indent + 16.0);
            }
        }
    }

    fn prop_rows(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, of: Option<&String>, home: &dyn Fn(&Option<String>) -> Option<String>, indent: f32) {
        let mut gone = None;
        for i in 0..cx.session.project.scene().props.len() {
            let scene = cx.session.project.scene_mut();
            let groups = &scene.groups;
            let p = &mut scene.props[i];
            if home(&p.group_id).as_ref() != of {
                continue;
            }
            let was = prop_name(p);
            let mut name = was.clone();
            let a = self.line(ui, Named::Prop(i), stage.selection == Selection::Prop(i), Icon::Grid, &mut name, Some(p.visible), indent);
            if name != was {
                p.label = Some(name);
            }
            p.visible ^= a.eye;
            if a.select {
                stage.selection = Selection::Prop(i);
            }
            let Some(r) = a.menu else { continue };
            r.context_menu(|ui| {
                stage.selection = Selection::Prop(i);
                if ui.button("Rename").clicked() {
                    self.renaming = Some((Named::Prop(i), was.clone(), true));
                }
                ui.menu_button("Move to group", |ui| {
                    if ui.button("None").clicked() {
                        p.group_id = None;
                    }
                    for g in groups {
                        if ui.button(&g.name).clicked() {
                            p.group_id = Some(g.id.clone());
                        }
                    }
                });
                if ui.button("Look at").clicked() {
                    gone = Some((i, 'l'));
                }
                if ui.button("Make a copy").clicked() {
                    gone = Some((i, 'c'));
                }
                if ui.button(if p.locked { "Unlock" } else { "Lock in place" }).clicked() {
                    p.locked = !p.locked;
                }
                ui.separator();
                if ui.button("Delete").clicked() {
                    gone = Some((i, 'd'));
                }
            });
        }
        match gone {
            Some((_, 'l')) => stage.frame_selection(cx.session.project.scene()),
            Some((_, 'c')) => stage.duplicate_selection(&mut cx.session.project),
            Some(_) => stage.delete_selection(&mut cx.session.project),
            None => {}
        }
    }

    fn level(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(level) = &cx.session.project.scene().level else { return };
        let title = cx.lib.level(&level.id).map_or_else(|| level.id.clone(), |l| l.title.clone());
        let n = stage.set().pieces().len();
        ui.add_space(space::S);
        if let Some(level) = &mut cx.session.project.scene_mut().level {
            ui.checkbox(&mut level.icy, "Icy ground").on_hover_text("When walking as the kid, all the ground is ice, to try the slide anywhere. The game's own ice slides without this.");
        }
        fold(ui, &format!("{title} ({n} pieces)"), false, |ui| {
            if n == 0 {
                hint(ui, if stage.set().failed().is_some() { "The level did not load." } else { "Loading." });
                return;
            }
            search_field_id(ui, &mut self.pieces, "Search pieces", Some(egui::Id::unique("piece-search")), ui.available_width());
            ui.add_space(space::XS);
            let scene = cx.session.project.scene_mut();
            let Some(level) = &mut scene.level else { return };
            if !level.hidden.is_empty() {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.only_hidden, format!("Only the {} hidden", level.hidden.len()));
                    if ui.button("Show all").clicked() {
                        level.hidden.clear();
                        self.only_hidden = false;
                    }
                });
            } else {
                self.only_hidden = false;
            }
            let q = self.pieces.trim().to_lowercase();
            let pieces = stage.set().pieces();
            let list: Vec<usize> = (0..n)
                .filter(|i| !self.only_hidden || level.hidden.contains(i))
                .filter(|&i| q.is_empty() || pieces[i].mesh_name.to_lowercase().contains(&q) || prop_name(&pieces[i]).to_lowercase().contains(&q))
                .collect();
            if list.is_empty() {
                hint(ui, "No piece by that name.");
                return;
            }
            let mut pick = None;
            let mut eye = None;
            let pieces: &[_] = stage.set().pieces();
            let h = (list.len() as f32 * (height::ROW + 1.0)).min(420.0);
            egui::ScrollArea::vertical().id_salt("pieces").max_height(h).auto_shrink(false).show_rows(ui, height::ROW, list.len(), |ui, rows| {
                for k in rows {
                    let i = list[k];
                    let name = pieces[i].label.clone().unwrap_or_else(|| pretty_name(&pieces[i].mesh_name));
                    let on = stage.selection == Selection::Piece(i);
                    let shown = !level.hidden.contains(&i);
                    let (r, e) = eye_row(ui, on, None, &name, Some(shown));
                    if r.clicked() {
                        pick = Some(i);
                    }
                    if e {
                        eye = Some(i);
                    }
                }
            });
            if let Some(i) = eye && !level.hidden.remove(&i) {
                level.hidden.insert(i);
            }
            if let Some(i) = pick {
                stage.selection = Selection::Piece(i);
            }
        });
    }
}

/// A row with a name and, when the thing can be hidden, an eye. Returns whether the eye was hit.
fn eye_row(ui: &mut egui::Ui, on: bool, icon: Option<(Icon, f32)>, name: &str, shown: Option<bool>) -> (egui::Response, bool) {
    let p = palette();
    let (rect, r) = row(ui, on, height::ROW);
    let eye = Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(22.0, 22.0));
    if ui.is_rect_visible(rect) {
        let mut x = rect.left() + space::S;
        if let Some((icon, indent)) = icon {
            x += indent;
            paint_icon(ui.painter(), Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0)), icon, if on { p.text } else { p.text_weak });
            x += 24.0;
        }
        let ink = if shown == Some(false) { p.text_weak } else { p.text };
        paint_text(ui.painter(), egui::pos2(x, rect.center().y), name, Type::Body.font(), ink, eye.left() - x - 4.0);
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, name));
    let Some(shown) = shown else { return (r, false) };
    let e = ui.interact(eye, r.id.with("eye"), egui::Sense::click());
    e.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, shown, format!("Show {name}")));
    if r.contains_pointer() || !shown || on {
        paint_icon(ui.painter(), eye.shrink(4.0), if shown { Icon::Eye } else { Icon::EyeClosed }, if e.hovered() { p.text } else { p.text_weak });
    }
    let hit = e.on_hover_text(if shown { "Hide" } else { "Show" }).clicked();
    (r, hit)
}

/// A heading with buttons at its right.
fn head(ui: &mut egui::Ui, title: &str, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.set_min_height(height::CONTROL);
        ui.label(Type::Strong.text(title));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
    });
}

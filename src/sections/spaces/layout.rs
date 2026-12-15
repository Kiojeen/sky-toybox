//! Everything in the space as a list, in groups, with eyes and locks.

use super::super::studio::waiting;
use crate::core::{Cx, Scene};
use crate::stage::Stage;
use crate::stage::build::new_group;
use crate::stage::place::prop_name;
use data::scene::SceneGroup;
use egui::{Rect, Sense, pos2, vec2};
use ui::icon::{Icon, icon_button, paint_icon};
use ui::palette;
use ui::theme::{Type, height, space};
use ui::widgets::{StatusKind, empty_state, paint_text, row, scroll_body};

#[derive(Clone, PartialEq)]
enum Named {
    Item(usize),
    Group(String),
}

#[derive(Default)]
pub struct Outline {
    renaming: Option<(Named, String, bool)>,
    /// Where a range picked with Shift begins.
    from: Option<usize>,
    folded: std::collections::BTreeSet<String>,
}

/// What was asked of a row.
#[derive(Default)]
struct Asked {
    row: Option<egui::Response>,
    eye: bool,
    lock: bool,
    fold: bool,
}

struct Line<'a> {
    on: bool,
    icon: Icon,
    name: &'a str,
    note: &'a str,
    shown: bool,
    locked: bool,
    indent: f32,
    /// For groups: whether they are open.
    open: Option<bool>,
    warn: bool,
}

/// Puts the selected items into a new group, or takes them out when they are one.
pub fn group(scene: &mut Scene, stage: &mut Stage) {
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

fn ungroup(scene: &mut Scene, id: &str) {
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

/// The group a group is in. In a damaged file that group may be gone, which counts as none.
fn parent<'a>(scene: &'a Scene, g: &'a SceneGroup) -> Option<&'a str> {
    g.parent_id.as_deref().filter(|p| scene.groups.iter().any(|x| x.id == *p))
}

impl Outline {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if cx.lib.items.is_none() {
            waiting(ui, cx);
            return;
        }
        let scene = cx.session.project.scene();
        if scene.props.is_empty() {
            empty_state(ui, Icon::List, "Nothing placed yet", "Click something under Items or Sets.", None);
            return;
        }
        let chosen = stage.chosen();
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 6, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let n = cx.session.project.scene().props.len();
                let text = if chosen.len() > 1 { format!("{} of {n} selected", chosen.len()) } else { format!("{n} {}", if n == 1 { "item" } else { "items" }) };
                ui.label(Type::Body.weak(text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let any = !chosen.is_empty();
                    if ui.add_enabled_ui(any, |ui| icon_button(ui, Icon::Trash, "Delete what is selected  Delete")).inner.clicked() {
                        stage.delete_selection(&mut cx.session.project);
                        return;
                    }
                    if ui.add_enabled_ui(any, |ui| icon_button(ui, Icon::Copy, "Duplicate  Ctrl+D")).inner.clicked() {
                        stage.duplicate_selection(&mut cx.session.project);
                        return;
                    }
                    if ui.add_enabled_ui(any, |ui| icon_button(ui, Icon::FolderFilled, "Group, or take a group apart  Ctrl+G")).inner.clicked() {
                        group(cx.session.project.scene_mut(), stage);
                    }
                });
            });
        });
        scroll_body(ui, "layout", |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let scene = cx.session.project.scene();
            let top: Vec<SceneGroup> = scene.groups.iter().filter(|g| parent(scene, g).is_none()).cloned().collect();
            for g in &top {
                self.group(ui, cx, stage, g, 0.0);
            }
            self.items(ui, cx, stage, None, 0.0);
        });
    }

    fn group(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, g: &SceneGroup, indent: f32) {
        let scene = cx.session.project.scene();
        let inside: Vec<usize> = scene.props.iter().enumerate().filter(|(_, p)| p.group_id.as_ref() == Some(&g.id)).map(|(i, _)| i).collect();
        let chosen = stage.chosen();
        let all_on = !inside.is_empty() && inside.iter().all(|i| chosen.contains(i));
        let locked = !inside.is_empty() && inside.iter().all(|i| scene.props[*i].locked);
        let open = !self.folded.contains(&g.id);
        let mut name = g.name.clone();
        let points = |i: &usize| Some(cx.lib.items.as_ref()?.get(&scene.props[*i].item.as_ref()?.name)?.points);
        let note = inside.iter().filter_map(points).sum::<u32>().to_string();
        let a = self.line(ui, Named::Group(g.id.clone()), &mut name, &Line { on: all_on, icon: Icon::FolderFilled, name: &g.name, note: &note, shown: g.visible, locked, indent, open: Some(open), warn: false });
        if a.fold && !self.folded.remove(&g.id) {
            self.folded.insert(g.id.clone());
        }
        let scene = cx.session.project.scene_mut();
        if let Some(live) = scene.groups.iter_mut().find(|x| x.id == g.id) {
            live.visible ^= a.eye;
            if live.name != name {
                live.name = name;
            }
        }
        if a.lock {
            for i in &inside {
                scene.props[*i].locked = !locked;
            }
        }
        if let Some(r) = a.row {
            if r.clicked() {
                stage.choose(&inside);
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    self.renaming = Some((Named::Group(g.id.clone()), g.name.clone(), true));
                }
                if ui.button("Duplicate").clicked() {
                    stage.choose(&inside);
                    stage.duplicate_selection(&mut cx.session.project);
                    let scene = cx.session.project.scene_mut();
                    let id = new_group(scene, &g.name);
                    for i in stage.chosen() {
                        scene.props[i].group_id = Some(id.clone());
                    }
                }
                if ui.button("Take apart").on_hover_text("Keeps what is inside").clicked() {
                    ungroup(cx.session.project.scene_mut(), &g.id);
                }
                ui.separator();
                if ui.button("Delete with everything inside").clicked() {
                    stage.choose(&inside);
                    stage.delete_selection(&mut cx.session.project);
                    drop_empty(cx.session.project.scene_mut());
                }
            });
        }
        if !open {
            return;
        }
        self.items(ui, cx, stage, Some(&g.id), indent + 16.0);
        // Damaged files could nest groups in a ring; a depth limit ends it.
        if indent < 160.0 {
            let scene = cx.session.project.scene();
            let below: Vec<SceneGroup> = scene.groups.iter().filter(|c| c.parent_id.as_ref() == Some(&g.id)).cloned().collect();
            for c in &below {
                self.group(ui, cx, stage, c, indent + 16.0);
            }
        }
    }

    fn items(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, of: Option<&str>, indent: f32) {
        let chosen = stage.chosen();
        let n = cx.session.project.scene().props.len();
        // Done after the rows, as these change the numbers of the items.
        let mut after: Option<(usize, char)> = None;
        for i in 0..n {
            let scene = cx.session.project.scene();
            let p = &scene.props[i];
            let home = p.group_id.as_deref().filter(|g| scene.groups.iter().any(|x| x.id == *g));
            if home != of {
                continue;
            }
            let was = prop_name(p);
            let item = p.item.as_ref().and_then(|it| cx.lib.items.as_ref()?.get(&it.name));
            let note = item.map(|i| i.points.to_string()).unwrap_or_default();
            let icon = if p.item.is_some() { Icon::Cube } else { Icon::Layers };
            let mut name = was.clone();
            let line = Line { on: chosen.contains(&i), icon, name: &was, note: &note, shown: p.visible, locked: p.locked, indent, open: None, warn: item.is_none() };
            let a = self.line(ui, Named::Item(i), &mut name, &line);
            let p = &mut cx.session.project.scene_mut().props[i];
            if name != was {
                p.label = Some(name);
            }
            p.visible ^= a.eye;
            p.locked ^= a.lock;
            let locked = p.locked;
            let Some(r) = a.row else { continue };
            if r.clicked() {
                let m = ui.input(|i| i.modifiers);
                match self.from.filter(|_| m.shift) {
                    Some(from) => {
                        let mut range: Vec<usize> = (from.min(i)..=from.max(i)).filter(|k| *k < n).collect();
                        // The one that was clicked gets the handles.
                        range.sort_by_key(|k| *k != i);
                        stage.choose(&range);
                    }
                    None => {
                        stage.choose_one(i, m.command);
                        self.from = Some(i);
                    }
                }
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    self.renaming = Some((Named::Item(i), was.clone(), true));
                }
                if ui.button("Look at").clicked() {
                    after = Some((i, 'l'));
                }
                if ui.button("Duplicate").clicked() {
                    after = Some((i, 'c'));
                }
                if ui.button(if locked { "Unlock" } else { "Lock in place" }).clicked() {
                    after = Some((i, 'k'));
                }
                ui.separator();
                if ui.button("Delete").clicked() {
                    after = Some((i, 'd'));
                }
            });
        }
        let Some((i, what)) = after else { return };
        if what == 'k' {
            cx.session.project.scene_mut().props[i].locked ^= true;
            return;
        }
        stage.choose(&[i]);
        match what {
            'l' => stage.frame_selection(cx.session.project.scene()),
            'c' => stage.duplicate_selection(&mut cx.session.project),
            _ => stage.delete_selection(&mut cx.session.project),
        }
    }

    fn line(&mut self, ui: &mut egui::Ui, id: Named, name: &mut String, l: &Line) -> Asked {
        if let Some((at, text, fresh)) = &mut self.renaming
            && *at == id
        {
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
            if std::mem::take(fresh) {
                r.request_focus();
            }
            if r.lost_focus() {
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !text.trim().is_empty() {
                    *name = text.trim().to_owned();
                }
                self.renaming = None;
            }
            return Asked::default();
        }
        let p = palette();
        let (rect, r) = row(ui, l.on, height::ROW);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, l.on, l.name));
        let mut out = Asked::default();
        let button = |n: f32| Rect::from_center_size(rect.right_center() - vec2(14.0 + 22.0 * n, 0.0), vec2(22.0, 22.0));
        let over = r.contains_pointer() || l.on;
        let small = |rect: Rect, always: bool, icon: Icon, what: &str, salt: &str| {
            let e = ui.interact(rect, r.id.with(salt), Sense::click());
            e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{what} {}", l.name)));
            if over || always {
                paint_icon(ui.painter(), rect.shrink(4.0), icon, if e.hovered() { p.text } else { p.text_weak });
            }
            e.on_hover_text(what).clicked()
        };
        out.eye = small(button(0.0), !l.shown, if l.shown { Icon::Eye } else { Icon::EyeClosed }, if l.shown { "Hide" } else { "Show" }, "eye");
        out.lock = small(button(1.0), l.locked, if l.locked { Icon::Lock } else { Icon::Unlock }, if l.locked { "Unlock" } else { "Lock in place" }, "lock");
        let mut x = rect.left() + space::XS + l.indent;
        if let Some(open) = l.open {
            out.fold = small(Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(18.0, 22.0)), true, if open { Icon::ChevronDown } else { Icon::ChevronRight }, if open { "Fold" } else { "Unfold" }, "fold");
            x += 18.0;
        }
        let ink = if !l.shown { p.text_weak } else { p.text };
        paint_icon(ui.painter(), Rect::from_center_size(pos2(x + 10.0, rect.center().y), vec2(14.0, 14.0)), if l.warn && l.open.is_none() { Icon::Warning } else { l.icon }, if l.warn { StatusKind::Warning.color(p) } else { p.text_weak });
        x += 24.0;
        let right = button(1.0).left() - space::XS;
        let w = ui.painter().layout_no_wrap(l.note.to_owned(), Type::Caption.font(), p.text_weak).size().x;
        paint_text(ui.painter(), pos2(right - w, rect.center().y), l.note, Type::Caption.font(), p.text_weak, w + 1.0);
        paint_text(ui.painter(), pos2(x, rect.center().y), l.name, Type::Body.font(), ink, right - w - space::S - x);
        if r.double_clicked() {
            self.renaming = Some((id, l.name.to_owned(), true));
        }
        out.row = Some(r);
        out
    }
}

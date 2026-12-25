//! Menus, the project's name and scene, undo, search, and the section's own buttons.

use crate::app::App;
use crate::sections::film::example as film_examples;
use crate::core::{Action, Section};
use egui::{Align, Button, Layout, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use ui::icon::{Icon, icon_button, paint_chevron, paint_icon};
use ui::theme::{Type, height, space};
use ui::{Form, palette, theme};

/// Room for the four menus and undo. With less they go into one.
const MENUS: f32 = 250.0;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.hairline));
    let ctx = ui.ctx().clone();
    let section = app.section;
    let small = Form::now(&ctx).is_small();
    // The right side is drawn first: its width decides how much is left for the name.
    let mut right = ui.new_child(
        UiBuilder::new().id_salt("right").max_rect(rect.shrink2(vec2(space::M, 0.0))).layout(Layout::right_to_left(Align::Center)),
    );
    // On a phone the tutorial is in the menu.
    if !small && icon_button(&mut right, Icon::Help, if section == Section::Home { "Tutorials" } else { "Show me how this section works" }).clicked() {
        app.actions.push(if section == Section::Home { Action::Tutorials } else { Action::Guide(super::guide::here(app).id) });
    }
    search_button(&mut right, app);
    right.add_space(space::XS);
    ui::icon::tightly(small, || app.with_cx(&ctx, 0.0, |cx, stage, sections, _| sections.get(section).bar(&mut right, cx, stage)));
    let left_edge = right.min_rect().left() - space::M;

    let left = Rect::from_min_max(pos2(rect.left() + space::S, rect.top()), pos2(left_edge, rect.bottom()));
    let mut ui = ui.new_child(UiBuilder::new().id_salt("left").max_rect(left).layout(Layout::left_to_right(Align::Center)));
    ui.set_clip_rect(left);
    if left.width() < MENUS || small {
        ui.spacing_mut().item_spacing.x = 0.0;
        if small {
            ui::icon::menu_icon(&mut ui, Icon::Menu, "Menu", |ui| short_menu(ui, app, &ctx));
        } else {
            ui.menu_button("Menu", |ui| menus(ui, app, &ctx));
            return;
        }
        if left.width() > 90.0 {
            undo_redo(&mut ui, app);
        }
        return;
    }
    menus(&mut ui, app, &ctx);
    ui.add_space(space::XS);
    undo_redo(&mut ui, app);
    // A name cut down to a letter says nothing.
    if ui.available_width() < 70.0 {
        return;
    }
    divider(&mut ui);
    name(&mut ui, app);
    if section.uses_stage() {
        scenes(&mut ui, app);
    }
}

fn undo_redo(ui: &mut egui::Ui, app: &mut App) {
    let [undo, redo] = history(app);
    let (undo, redo) = (undo.as_deref(), redo.as_deref());
    let tip = |verb: &str, what: Option<&str>, keys: &str| match what {
        Some(w) => format!("{verb} {w}  {keys}"),
        None => format!("Nothing to {}", verb.to_lowercase()),
    };
    if ui.add_enabled_ui(undo.is_some(), |ui| icon_button(ui, Icon::Undo, &tip("Undo", undo, "Ctrl+Z"))).inner.clicked() {
        app.actions.push(Action::Undo);
    }
    if ui.add_enabled_ui(redo.is_some(), |ui| icon_button(ui, Icon::Redo, &tip("Redo", redo, "Ctrl+Shift+Z"))).inner.clicked() {
        app.actions.push(Action::Redo);
    }
}

/// What undo and redo would do: in the section's own document if it has one, else the project.
pub(super) fn history(app: &mut App) -> [Option<String>; 2] {
    let own = app.sections.get(app.section).history();
    own.unwrap_or_else(|| [app.session.can_undo(), app.session.can_redo()].map(|w| w.map(str::to_owned)))
}

pub fn divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(space::S, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, palette().hairline));
}

/// The project's name, with a dot while it has unsaved changes.
fn name(ui: &mut egui::Ui, app: &App) {
    ui.add(egui::Label::new(Type::Strong.text(app.session.title())).truncate())
        .on_hover_text(app.session.path.as_ref().map_or("Not saved yet".into(), |p| p.display().to_string()));
    if app.session.is_dirty() {
        let (r, resp) = ui.allocate_exact_size(vec2(8.0, 20.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.0, palette().accent);
        resp.on_hover_text("Unsaved changes");
    }
}

/// The open scene; a menu to switch, rename, add and delete.
fn scenes(ui: &mut egui::Ui, app: &mut App) {
    if ui.available_width() < 120.0 {
        return;
    }
    ui.label(Type::Body.weak("/"));
    let project = &mut app.session.project;
    let title = project.scene().name.clone();
    let menu = ui.menu_button(format!("{title}      "), |ui| {
        ui.set_min_width(220.0);
        for s in &project.scenes {
            if ui.add(Button::selectable(s.id == project.open, &s.name).min_size(vec2(220.0, height::CONTROL))).clicked() {
                app.actions.push(Action::OpenScene(s.id));
                ui.close();
            }
        }
        ui.separator();
        ui.label(Type::Caption.weak("Name"));
        ui.add(egui::TextEdit::singleline(&mut project.scene_mut().name).desired_width(f32::INFINITY));
        if ui.button("New scene").on_hover_text("An empty studio with a kid dressed like this one").clicked() {
            app.actions.push(Action::NewScene);
            ui.close();
        }
        if ui.button("Duplicate scene").clicked() {
            let mut copy = project.scene().clone();
            copy.id = project.new_id();
            copy.name = format!("{title} copy");
            let was = copy.active;
            for k in &mut copy.kids {
                let id = project.new_id();
                if k.id == was {
                    copy.active = id;
                }
                k.id = id;
            }
            let id = copy.id;
            project.scenes.push(copy);
            app.actions.push(Action::OpenScene(id));
            ui.close();
        }
        let used = project.film.shots.iter().filter(|s| s.scene == project.open).count();
        let only = project.scenes.len() == 1;
        let r = ui.add_enabled(!only, Button::new("Delete scene"));
        let r = match (only, used) {
            (true, _) => r.on_disabled_hover_text("A project keeps at least one scene"),
            (_, 0) => r,
            (_, n) => r.on_hover_text(format!("Also deletes the {n} shots filmed in it")),
        };
        if r.clicked() {
            let id = project.open;
            let at = project.open_index();
            project.scenes.remove(at);
            project.film.remove_scene(id);
            project.open = project.scenes[at.min(project.scenes.len() - 1)].id;
            ui.close();
        }
    });
    let r = menu.response.rect;
    let at = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(8.0, 8.0));
    paint_chevron(ui.painter(), at, vec2(0.0, 1.0), palette().text_weak);
    menu.response.on_hover_text("Scenes in this project. A film can cut between them.");
}

fn search_button(ui: &mut egui::Ui, app: &mut App) {
    let p = palette();
    let wide = ui.available_width() > 900.0;
    let side = ui::icon::icon_side(ui.ctx());
    let size = if wide { vec2(220.0, 26.0) } else { vec2(side.max(28.0), side.max(26.0)) };
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Search"));
    let edge = if resp.hovered() || resp.has_focus() { p.focus } else { p.hairline };
    ui.painter().rect(r, theme::radius(), p.inset, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let x = if wide { r.left() + 15.0 } else { r.center().x };
    paint_icon(ui.painter(), Rect::from_center_size(pos2(x, r.center().y), vec2(14.0, 14.0)), Icon::Search, p.text_weak);
    if wide {
        ui.painter().text(pos2(r.left() + 28.0, r.center().y), egui::Align2::LEFT_CENTER, "Search everything", Type::Body.font(), p.text_weak);
        ui.painter().text(pos2(r.right() - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, "Ctrl+K", Type::Caption.font(), p.text_weak);
    }
    if resp.on_hover_text("Find an outfit, emote, level, prop, texture, sound or command  Ctrl+K").clicked() {
        app.actions.push(Action::Palette);
    }
}

fn entry(ui: &mut egui::Ui, text: impl Into<String>, keys: &str) -> bool {
    let b = Button::new(text.into()).shortcut_text(if phone::HERE { "" } else { keys }).min_size(vec2(230.0, height::CONTROL));
    let hit = ui.add(b).clicked();
    if hit {
        ui.close();
    }
    hit
}

/// The menu of a phone: one list to tap in, of what a finger has no other way to.
fn short_menu(ui: &mut egui::Ui, app: &mut App, ctx: &egui::Context) {
    let section = app.section;
    let guide = super::guide::here(app).id;
    ui.spacing_mut().button_padding.y = 8.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.style_mut().visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    ui.style_mut().visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    ui.set_max_width(250.0);
    ui.horizontal(|ui| name(ui, app));
    ui.add_space(space::XS);
    let mut act = |ui: &mut egui::Ui, icon: Icon, text: &str, a: Action| {
        let b = Button::new(format!("          {text}")).min_size(vec2(230.0, 36.0));
        let r = ui.add(b);
        paint_icon(ui.painter(), Rect::from_center_size(pos2(r.rect.left() + 18.0, r.rect.center().y), vec2(16.0, 16.0)), icon, palette().text_weak);
        if r.clicked() {
            app.actions.push(a);
            ui.close();
        }
    };
    act(ui, Icon::New, "New project", Action::NewProject);
    act(ui, Icon::Open, "Open\u{2026}", Action::OpenDialog);
    act(ui, Icon::Save, "Save", Action::Save { as_new: false });
    act(ui, Icon::Copy, "Save as\u{2026}", Action::Save { as_new: true });
    if section != Section::Home {
        act(ui, Icon::Export, "Export\u{2026}", Action::Export);
    }
    if section.uses_stage() {
        act(ui, Icon::Eye, "Only the view", Action::HideUi);
    }
    act(ui, Icon::Help, "How this section works", Action::Guide(guide));
    if !app.prefs.recent.is_empty() {
        ui.menu_button("Recent projects", |ui| {
            for path in &app.prefs.recent {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                if ui.add(Button::new(name).min_size(vec2(200.0, 36.0))).clicked() {
                    app.actions.push(Action::Open(path.clone()));
                    ui.close();
                }
            }
        });
    }
    ui.menu_button("View", |ui| app.with_cx(ctx, 0.0, |cx, stage, sections, _| sections.get(section).view_menu(ui, cx, stage)));
    ui.menu_button("Example films", |ui| film_examples::entries(ui, &mut |a| app.actions.push(a)));
}

fn menus(ui: &mut egui::Ui, app: &mut App, ctx: &egui::Context) {
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.style_mut().visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    ui.style_mut().visuals.widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    let section = app.section;
    ui.menu_button("File", |ui| {
        let mut go = |ui: &mut egui::Ui, text: &str, keys: &str, a: Action| {
            if entry(ui, text, keys) {
                app.actions.push(a);
            }
        };
        go(ui, "New project", "Ctrl+N", Action::NewProject);
        go(ui, "Open\u{2026}", "Ctrl+O", Action::OpenDialog);
        ui.add_enabled_ui(!app.prefs.recent.is_empty(), |ui| {
            ui.menu_button("Open recent", |ui| {
                for path in &app.prefs.recent {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    if ui.add(Button::new(name).min_size(vec2(200.0, height::CONTROL))).on_hover_text(path.display().to_string()).clicked() {
                        app.actions.push(Action::Open(path.clone()));
                        ui.close();
                    }
                }
            });
        });
        let mut go = |ui: &mut egui::Ui, text: &str, keys: &str, a: Action| {
            if entry(ui, text, keys) {
                app.actions.push(a);
            }
        };
        ui.separator();
        go(ui, "Save", "Ctrl+S", Action::Save { as_new: false });
        go(ui, "Save as\u{2026}", "Ctrl+Shift+S", Action::Save { as_new: true });
        if section != Section::Home {
            go(ui, "Export\u{2026}", "Ctrl+E", Action::Export);
        }
        ui.separator();
        go(ui, &format!("{}\u{2026}", super::FIND_GAME), "", Action::ChooseGameFolder);
        go(ui, "Preferences\u{2026}", "Ctrl+,", Action::Preferences);
        if !phone::HERE {
            ui.separator();
            go(ui, "Quit", "Ctrl+Q", Action::Quit);
        }
    });
    ui.menu_button("Edit", |ui| {
        let [undo, redo] = history(app);
        let (undo, redo) = (undo.as_deref(), redo.as_deref());
        ui.add_enabled_ui(undo.is_some(), |ui| {
            if entry(ui, format!("Undo {}", undo.unwrap_or_default()), "Ctrl+Z") {
                app.actions.push(Action::Undo);
            }
        });
        ui.add_enabled_ui(redo.is_some(), |ui| {
            if entry(ui, format!("Redo {}", redo.unwrap_or_default()), "Ctrl+Shift+Z") {
                app.actions.push(Action::Redo);
            }
        });
        if section.uses_stage() {
            ui.separator();
            if entry(ui, "Duplicate", "Ctrl+D") {
                app.stage.duplicate_selection(&mut app.session.project);
            }
            if entry(ui, "Delete", "Delete") {
                app.stage.delete_selection(&mut app.session.project);
            }
        }
    });
    ui.menu_button("View", |ui| {
        app.with_cx(ctx, 0.0, |cx, stage, sections, _| sections.get(section).view_menu(ui, cx, stage));
        if section.uses_stage() {
            ui.separator();
            let key = app.prefs.keys.hide_ui.clone();
            if entry(ui, "Hide the interface", &key) {
                app.actions.push(Action::HideUi);
            }
        }
        let mut scale = app.prefs.ui_scale;
        for (text, to) in [("Larger", scale + 0.1), ("Smaller", scale - 0.1), ("Normal size", 1.0)] {
            if entry(ui, text, "") {
                scale = to.clamp(0.8, 2.0);
                app.prefs.ui_scale = scale;
                ui::apply_scaled(ctx, app.prefs.font_size, scale, app.prefs.theme);
            }
        }
    });
    ui.menu_button("Help", |ui| {
        let g = super::guide::here(app);
        if section != Section::Home && entry(ui, g.title, "") {
            app.actions.push(Action::Guide(g.id));
        }
        if entry(ui, "Tutorials\u{2026}", "") {
            app.actions.push(Action::Tutorials);
        }
        ui.menu_button("Example films", |ui| film_examples::entries(ui, &mut |a| app.actions.push(a)));
        ui.separator();
        if entry(ui, "Shortcuts", "F1") {
            app.actions.push(Action::Shortcuts);
        }
        if entry(ui, "About Sky Toybox", "") {
            app.actions.push(Action::About);
        }
    });
    ui.reset_style();
}

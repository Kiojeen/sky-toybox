//! The frame around every section: menus on top, sections on the left, status at the bottom.
//!
//! Every bar has a fixed size, so nothing moves when a section or a panel opens.

mod author;
pub mod guide;
mod rail;
mod search;
mod status;
mod top;
mod windows;

use crate::app::{App, Then};
use crate::core::{Action, Section};
use egui::{Key, Modifiers, Rect, UiBuilder, pos2};
use ui::palette;
use ui::widgets::status_toast_with;

const TOP: f32 = 40.0;
const RAIL: f32 = 68.0;
const STATUS: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Preferences,
    Shortcuts,
    Tutorials,
    About,
}

pub struct Shell {
    pub search: search::Search,
    pub show: Option<Window>,
    /// The "save your changes?" question, and what happens after it.
    pub unsaved: Option<Then>,
    /// Only the section's view, without bars.
    pub hidden: bool,
    /// The tutorial that is running.
    pub guide: Option<guide::Run>,
    prefs_ui: windows::PrefsUi,
}

impl Shell {
    pub fn new() -> Self {
        Self { search: Default::default(), show: None, unsaved: None, hidden: false, guide: None, prefs_ui: Default::default() }
    }
}

/// Shortcuts that work everywhere.
pub fn keys(ctx: &egui::Context, actions: &mut Vec<Action>, walking: bool, section: Section) {
    let shift = Modifiers::COMMAND | Modifiers::SHIFT;
    // Longer chords first: egui matches a chord even when more modifiers are held.
    let table = [
        (shift, Key::S, Action::Save { as_new: true }),
        (Modifiers::COMMAND, Key::S, Action::Save { as_new: false }),
        (shift, Key::Z, Action::Redo),
        (Modifiers::COMMAND, Key::K, Action::Palette),
        (Modifiers::COMMAND, Key::N, Action::NewProject),
        (Modifiers::COMMAND, Key::O, Action::OpenDialog),
        (Modifiers::COMMAND, Key::Comma, Action::Preferences),
        (Modifiers::COMMAND, Key::E, Action::Export),
        (Modifiers::COMMAND, Key::Q, Action::Quit),
        (Modifiers::NONE, Key::F1, Action::Shortcuts),
    ];
    ctx.input_mut(|i| {
        for (m, k, a) in table {
            if i.consume_key(m, k) {
                actions.push(a);
            }
        }
        // Nine keys for eleven sections: egui has Ctrl+0 for the size of the interface.
        let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (key, s) in keys.into_iter().zip(Section::ALL) {
            if i.consume_key(Modifiers::COMMAND, key) {
                actions.push(Action::Go(s));
            }
        }
        // The next and the one before, for the sections that have no number.
        let at = Section::ALL.iter().position(|s| *s == section).unwrap_or(0);
        let n = Section::ALL.len();
        if i.consume_key(Modifiers::COMMAND, Key::PageDown) {
            actions.push(Action::Go(Section::ALL[(at + 1) % n]));
        } else if i.consume_key(Modifiers::COMMAND, Key::PageUp) {
            actions.push(Action::Go(Section::ALL[(at + n - 1) % n]));
        }
    });
    // A text field keeps its own undo.
    if !walking && !ctx.egui_wants_keyboard_input() {
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::Z) {
                actions.push(Action::Undo);
            } else if i.consume_key(Modifiers::COMMAND, Key::Y) {
                actions.push(Action::Redo);
            }
        });
    }
}

pub fn draw(app: &mut App, ui: &mut egui::Ui, dt: f32) {
    let ctx = ui.ctx().clone();
    let p = palette();
    let all = ctx.content_rect();
    ui.painter().rect_filled(all, 0.0, p.window);
    if crate::core::prefs::Keys::hit(&ctx, &app.prefs.keys.hide_ui) && (app.section.has_view() || app.shell.hidden) {
        app.shell.hidden = !app.shell.hidden;
    }
    if app.shell.hidden && ctx.input(|i| i.key_pressed(Key::Escape)) {
        app.shell.hidden = false;
    }
    app.dropped_projects(&ctx);

    let (top, rail, status, body) = if app.shell.hidden {
        (Rect::NOTHING, Rect::NOTHING, Rect::NOTHING, all)
    } else {
        let top = Rect::from_min_max(all.min, pos2(all.right(), all.top() + TOP));
        let status = Rect::from_min_max(pos2(all.left(), all.bottom() - STATUS), all.max);
        let rail = Rect::from_min_max(top.left_bottom(), pos2(all.left() + RAIL, status.top()));
        (top, rail, status, Rect::from_min_max(rail.right_top(), status.right_top()))
    };

    let section = app.section;
    let body_ui = |ui: &mut egui::Ui, name: &str, rect: Rect| {
        let mut c = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        c.set_clip_rect(rect);
        c
    };
    if !app.shell.hidden {
        rail::show(app, &mut body_ui(ui, "rail", rail));
        top::show(app, &mut body_ui(ui, "top", top));
    }
    let mut c = body_ui(ui, section.title(), body);
    app.with_cx(&ctx, dt, |cx, stage, sections, _| sections.get(section).show(&mut c, cx, stage));
    if !app.shell.hidden {
        status::show(app, &mut body_ui(ui, "status", status));
    }

    let file = app.notes.file.clone();
    let actions = &mut app.actions;
    status_toast_with(&ctx, body, &mut app.notes.message, |ui| {
        if let Some(file) = file {
            ui.horizontal(|ui| {
                if ui.button("Show in folder").clicked() {
                    actions.push(Action::Reveal(file.clone()));
                }
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(file.display().to_string());
                }
            });
        }
    });
    search::show(app, &ctx, body);
    drop_target(&ctx, body, section);
    windows::show(app, &ctx);
    guide::show(app, &ctx);
}

/// Files held over the window: the body says what they would do, before they are let go.
fn drop_target(ctx: &egui::Context, body: Rect, section: Section) {
    if ctx.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let p = palette();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-target")));
    let frame = body.shrink(ui::theme::space::M);
    painter.rect_filled(body, 0.0, p.window.gamma_multiply(0.82));
    painter.rect_stroke(frame, egui::CornerRadius::same(ui::theme::RADIUS), egui::Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
    let text = ui::theme::Type::Strong.font();
    painter.text(frame.center(), egui::Align2::CENTER_CENTER, section.drop_text(), text, p.text);
    ctx.request_repaint();
}

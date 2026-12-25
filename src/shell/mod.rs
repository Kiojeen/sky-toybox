//! The frame around every section: menus on top, sections on the left, status at the bottom.
//!
//! Every bar has a fixed size, so nothing moves when a section or a panel opens. A phone has the
//! sections at the bottom instead ([`small`]) and no status bar.

mod author;
pub mod fetch;
pub mod guide;
mod more;
mod rail;
mod search;
mod small;
mod status;
mod top;
mod windows;

use crate::app::{App, Then};
use crate::core::{Action, Section, pick};
use egui::{Key, Modifiers, Rect, UiBuilder, pos2};
use ui::{Form, palette};
use ui::widgets::status_toast_with;

const TOP: f32 = 40.0;
const RAIL: f32 = 68.0;
const STATUS: f32 = 24.0;
/// The sections below the view on a phone, and the bars of one held sideways.
const BAR: f32 = 56.0;
const HEAD: f32 = 48.0;
const LOW_RAIL: f32 = 58.0;
const LOW_TOP: f32 = 34.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Preferences,
    Shortcuts,
    Tutorials,
    About,
    /// Copying the game to a phone.
    Fetch,
}

pub struct Shell {
    pub search: search::Search,
    pub show: Option<Window>,
    /// The "save your changes?" question, and what happens after it.
    pub unsaved: Option<Then>,
    /// Only the section's view, without bars.
    pub hidden: bool,
    /// The page behind "More" on a phone, and the section it was opened from: going to another
    /// one closes it.
    more: Option<Section>,
    /// A panel is open over the view of a phone, which "back" closes.
    pub sheet: bool,
    /// The tutorial that is running.
    pub guide: Option<guide::Run>,
    prefs_ui: windows::PrefsUi,
    pub fetch: fetch::Fetch,
}

impl Shell {
    pub fn new() -> Self {
        Self { search: Default::default(), show: None, unsaved: None, hidden: false, more: None, sheet: false, guide: None, prefs_ui: Default::default(), fetch: Default::default() }
    }
}

impl Shell {
    pub fn more_is_open(&self, section: Section) -> bool {
        self.more == Some(section)
    }

    /// Closes the page behind "More". False when it was not open.
    pub fn close_more(&mut self, section: Section) -> bool {
        self.more.take() == Some(section)
    }
}

/// What brings the game's files to the app.
pub const FIND_GAME: &str = if phone::READS_INSTALLED_SKY { "Sky on this device" } else if phone::HERE { "Bring your copy of Sky" } else { "Choose the Sky folder" };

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
        let here: Vec<_> = Section::ALL.into_iter().filter(|s| s.is_here()).collect();
        for (key, &s) in keys.into_iter().zip(&here) {
            if i.consume_key(Modifiers::COMMAND, key) {
                actions.push(Action::Go(s));
            }
        }
        // The next and the one before, for the sections that have no number.
        let at = here.iter().position(|s| *s == section).unwrap_or(0);
        let n = here.len();
        if i.consume_key(Modifiers::COMMAND, Key::PageDown) {
            actions.push(Action::Go(here[(at + 1) % n]));
        } else if i.consume_key(Modifiers::COMMAND, Key::PageUp) {
            actions.push(Action::Go(here[(at + n - 1) % n]));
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
    let form = Form::now(&ctx);
    ui::theme::soften(&ctx, form.is_small());
    // Behind the clock and the line at the bottom of a phone, too.
    let whole = ctx.input(|i| i.viewport_rect()).union(all);
    ui.painter().with_clip_rect(whole).rect_filled(whole, 0.0, p.window);
    app.shell.sheet = ui::dock::take_open(&ctx);
    let more = form == Form::Tall && !app.shell.hidden && app.shell.more_is_open(app.section);
    // A picture that fills a phone, and nothing but it while one walks or flies.
    let fills = form == Form::Tall && !more && app.section.fills_the_screen();
    let bare = fills && (app.stage.walk.is_some() || app.stage.fly);
    if crate::core::prefs::Keys::hit(&ctx, &app.prefs.keys.hide_ui) && (app.section.has_view() || app.shell.hidden) {
        app.shell.hidden = !app.shell.hidden;
    }
    if app.shell.hidden && ctx.input(|i| i.key_pressed(Key::Escape)) {
        app.shell.hidden = false;
    }
    app.dropped_projects(&ctx);

    let (top, rail, status, body) = if app.shell.hidden {
        (Rect::NOTHING, Rect::NOTHING, Rect::NOTHING, if fills { whole } else { all })
    } else if form == Form::Tall {
        let top = Rect::from_min_max(all.min, pos2(all.right(), all.top() + HEAD));
        // The keyboard takes the bar's place, and an open panel needs the room.
        let bar = if phone::edges().keyboard > 0.0 || (fills && app.shell.sheet) || bare { 0.0 } else { BAR };
        let bar = Rect::from_min_max(pos2(all.left(), all.bottom() - bar), all.max);
        if !bare {
            let below = Rect::from_min_max(pos2(whole.left(), all.bottom()), whole.max);
            ui.painter().with_clip_rect(whole).rect_filled(below, 0.0, p.header);
        }
        if fills {
            (Rect::NOTHING, bar, Rect::NOTHING, whole.with_max_y(if bare { whole.bottom() } else { bar.top() }))
        } else {
            let above = Rect::from_min_max(whole.min, pos2(whole.right(), all.top()));
            ui.painter().with_clip_rect(whole).rect_filled(above, 0.0, if more { p.window } else { p.header });
            (top, bar, Rect::NOTHING, Rect::from_min_max(if more { top.left_top() } else { top.left_bottom() }, bar.right_top()))
        }
    } else if form == Form::Low {
        let rail = Rect::from_min_max(all.min, pos2(all.left() + LOW_RAIL, all.bottom()));
        let top = Rect::from_min_max(rail.right_top(), pos2(all.right(), all.top() + LOW_TOP));
        (top, rail, Rect::NOTHING, Rect::from_min_max(top.left_bottom(), all.max))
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
        match form {
            Form::Wide => rail::show(app, &mut body_ui(ui, "rail", rail)),
            Form::Tall if rail.height() < 1.0 => {}
            Form::Tall => small::bar(app, &mut body_ui(ui, "rail", rail)),
            Form::Low => small::rail(app, &mut body_ui(ui, "rail", rail)),
        }
        match form {
            Form::Tall if fills || more => {}
            Form::Tall => small::head(app, &mut body_ui(ui, "top", top)),
            _ => top::show(app, &mut body_ui(ui, "top", top)),
        }
    }
    let mut c = body_ui(ui, section.title(), body);
    if more {
        more::show(app, &mut c);
    } else {
        app.with_cx(&ctx, dt, |cx, stage, sections, _| sections.get(section).show(&mut c, cx, stage));
    }
    // What lies on the view keeps out of the way of its buttons.
    let body = if fills && !app.shell.hidden { all.with_max_y(body.bottom()).with_min_y(all.top() + HEAD) } else { body.intersect(all) };
    if fills && !bare && !app.shell.hidden && !app.sections.studio.at_places() {
        small::on_the_view(app, &ctx, all);
    }
    if app.shell.hidden {
        if ui::form::touch(&ctx) {
            small::show_again(app, &ctx, body);
        }
    } else if form == Form::Wide {
        status::show(app, &mut body_ui(ui, "status", status));
    } else {
        small::working(app, &ctx, body);
    }

    let file = app.notes.file.clone();
    let actions = &mut app.actions;
    status_toast_with(&ctx, body, &mut app.notes.message, |ui| {
        if let Some(file) = file {
            ui.horizontal(|ui| {
                if ui.button(if phone::HERE { "Share" } else { "Show in folder" }).clicked() {
                    actions.push(Action::Reveal(file.clone()));
                }
                if !phone::HERE && ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(file.display().to_string());
                }
            });
        }
    });
    search::show(app, &ctx, body);
    drop_target(&ctx, body, section);
    fetch::follow(app, &ctx);
    windows::show(app, &ctx);
    pick::name_window(&ctx);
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
    painter.rect_stroke(frame, egui::CornerRadius::same(ui::theme::radius()), egui::Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
    let text = ui::theme::Type::Strong.font();
    painter.text(frame.center(), egui::Align2::CENTER_CENTER, section.drop_text(), text, p.text);
    ctx.request_repaint();
}

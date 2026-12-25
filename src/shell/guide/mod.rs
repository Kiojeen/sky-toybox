//! Tutorials: a card beside the real control says what to do, and goes on when it is done.
//!
//! * [`lessons`]: what the tutorials say, as data.
//! * [`find`]: where the controls they point at are.

mod find;
mod lessons;
#[cfg(test)]
mod tests;

pub use lessons::{GUIDES, Guide, here, named};

use crate::app::App;
use crate::core::Action;
use crate::core::prefs::Keys;
use egui::{Align, Align2, Area, Color32, Context, Id, Layout, Order, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};
use find::At;
use lessons::{Done, Step};
use ui::icon::{Icon, icon_button, paint_icon, primary_button};
use ui::theme::{Type, space};
use ui::widgets::floating_frame;
use ui::palette;

const WIDTH: f32 = 316.0;
/// Between the card and what it points at, and between the card and the edge of the window.
const GAP: f32 = 16.0;
/// Seconds a finished step stays, so that its tick is seen.
const LINGER: f64 = 1.1;

/// The tutorial that is running.
pub struct Run {
    guide: &'static Guide,
    at: usize,
    /// How things stood when the step began.
    base: u64,
    /// When the step began and when it was done, in egui's time.
    since: Option<f64>,
    done: Option<f64>,
    /// The step was already done before it began.
    was_so: bool,
}

impl Run {
    pub fn start(guide: &'static Guide) -> Self {
        Self { guide, at: 0, base: 0, since: None, done: None, was_so: false }
    }

    fn step(&self) -> &'static Step {
        &self.guide.steps[self.at]
    }

    fn turn(&mut self, to: usize) {
        (self.at, self.since, self.done, self.was_so) = (to, None, None, false);
    }
}

fn measure(app: &App, done: &Done) -> u64 {
    match done {
        Done::Read => 0,
        Done::When(f) => u64::from(f(app)),
        Done::More(f) => f(app) as u64,
        Done::Changed(f) => f(app),
    }
}

/// Puts the user's own keys into a step's text.
fn filled(text: &str, keys: &Keys) -> String {
    keys.rows().iter().fold(text.to_owned(), |t, (id, _, key)| if t.contains('{') { t.replace(&format!("{{{id}}}"), key) } else { t })
}

/// Where a card of `size` goes: level with `target` and beside the panel it belongs to, so the
/// panel stays in view, else beside the target itself, else in the lower right.
fn place(target: Option<Rect>, panel: Option<Rect>, size: Vec2, area: Rect) -> egui::Pos2 {
    // On a phone the card is as wide as the screen.
    let room = area.shrink2(vec2(GAP.min((area.width() - size.x) * 0.5).max(0.0), GAP));
    let rest = room.right_bottom() - size;
    let Some(t) = target else { return rest };
    let x = (t.center().x - size.x * 0.5).clamp(room.left(), (room.right() - size.x).max(room.left()));
    // Level with the top of what it points at: for a tall panel that is where reading begins.
    let y = t.top().clamp(room.top(), (room.bottom() - size.y).max(room.top()));
    let around = |r: Rect| {
        let (right, left) = (pos2(r.right() + GAP, y), pos2(r.left() - GAP - size.x, y));
        let (above, below) = (pos2(x, r.top() - GAP - size.y), pos2(x, r.bottom() + GAP));
        if r.width() > r.height() * 1.5 { [above, below, right, left] } else { [right, left, above, below] }
    };
    let whole = panel.map(|p| around(p.union(t)));
    whole.into_iter().flatten().chain(around(t)).find(|p| room.expand(0.5).contains_rect(Rect::from_min_size(*p, size))).unwrap_or(rest)
}

/// Draws the running tutorial over everything, and follows what the user does.
pub fn show(app: &mut App, ctx: &Context) {
    let Some(run) = app.shell.guide.take() else {
        find::watch(ctx, false);
        return;
    };
    find::watch(ctx, true);
    let mut run = run;
    let now = ctx.input(|i| i.time);
    let step = run.step();
    if run.since.is_none() {
        run.since = Some(now);
        run.base = measure(app, &step.done);
        run.was_so = matches!(step.done, Done::When(_)) && run.base == 1;
    }
    let held = ctx.input(|i| i.pointer.any_down());
    let reached = match step.done {
        Done::Read => false,
        Done::When(_) => measure(app, &step.done) == 1,
        Done::More(_) => measure(app, &step.done) > run.base,
        Done::Changed(_) => measure(app, &step.done) != run.base,
    };
    if reached && run.done.is_none() && !held {
        run.done = Some(now);
    }
    // What was so before the step began is not a reason to hurry past its words.
    if let Some(at) = run.done.filter(|_| !run.was_so) {
        if now - at >= LINGER && run.at + 1 < run.guide.steps.len() {
            let next = run.at + 1;
            run.turn(next);
            app.shell.guide = Some(run);
            ctx.request_repaint();
            return;
        }
        ctx.request_repaint_after_secs(0.1);
    }
    // A dialog or the search is asking something; the card waits behind it.
    if app.shell.show.is_some() || app.shell.unsaved.is_some() || app.shell.search.is_open() || app.shell.hidden {
        app.shell.guide = Some(run);
        return;
    }

    let area = ctx.content_rect();
    let away = app.section != run.guide.section;
    let rail = [At::Rail(run.guide.section)];
    let target = find::find(ctx, if away { &rail } else { step.at }, area);
    let panel = target.and_then(|t| find::panel_of(ctx, t));
    let since = now - run.since.unwrap_or(now);
    if let Some(t) = target {
        ring(ctx, t, since);
    }
    let id = Id::unique("guide-card");
    let size = ctx.memory(|m| m.area_rect(id)).map_or(vec2(WIDTH + 2.0 * space::M, 190.0), |r| r.size());
    let mut to = None;
    let mut close = false;
    Area::new(id).order(Order::Tooltip).fixed_pos(place(target, panel, size, area)).constrain_to(area).show(ctx, |ui| {
        floating_frame().inner_margin(space::M).stroke(Stroke::new(1.0, palette().outline)).shadow(ui.visuals().window_shadow).show(ui, |ui| {
            ui.set_width(WIDTH.min(area.width() - 2.0 * space::M - 4.0));
            ui.spacing_mut().item_spacing.y = space::S;
            (to, close) = card(ui, app, &run, away);
        });
    });
    if close {
        return;
    }
    match to {
        Some(n) if n >= run.guide.steps.len() => {
            app.prefs.seen.insert(seen_as(run.guide));
            app.notes.info(format!("\u{201c}{}\u{201d} is done. More under Help, Tutorials", run.guide.title));
            return;
        }
        Some(n) => run.turn(n),
        None => {}
    }
    app.shell.guide = Some(run);
}

/// The step to go to, and whether to stop.
fn card(ui: &mut egui::Ui, app: &mut App, run: &Run, away: bool) -> (Option<usize>, bool) {
    let p = palette();
    let (step, steps) = (run.step(), run.guide.steps.len());
    let (mut to, mut close) = (None, false);
    ui.horizontal(|ui| {
        ui.label(Type::Caption.weak(run.guide.title));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close = icon_button(ui, Icon::Close, "Stop the tutorial").clicked();
            ui.label(Type::Caption.weak(format!("{} of {steps}", run.at + 1)));
        });
    });
    // How far along, as a thin line under the heading.
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), egui::Sense::hover());
    ui.painter().rect_filled(line, 1.0, p.widget);
    ui.painter().rect_filled(line.with_max_x(line.left() + line.width() * (run.at + 1) as f32 / steps as f32), 1.0, p.accent);
    ui.label(Type::Strong.text(if ui::form::touch(ui.ctx()) { by_touch(step.title) } else { step.title.to_owned() }));
    let text = if ui::form::touch(ui.ctx()) { by_touch(step.text) } else { step.text.to_owned() };
    ui.label(filled(&text, &app.prefs.keys));
    if away {
        let name = run.guide.section.title();
        ui.horizontal(|ui| {
            ui.label(Type::Body.weak(format!("This step is in {name}.")));
            if ui.button(format!("Go to {name}")).clicked() {
                app.actions.push(Action::Go(run.guide.section));
            }
        });
    }
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        if run.at > 0 && ui.button("Back").clicked() {
            to = Some(run.at - 1);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let last = run.at + 1 == steps;
            let ready = matches!(step.done, Done::Read) || run.done.is_some();
            let hit = if last {
                primary_button(ui, Icon::Check, "Finish").clicked()
            } else if ready {
                primary_button(ui, Icon::ChevronRight, "Next").clicked()
            } else {
                ui.button("Skip").clicked()
            };
            if hit {
                to = Some(run.at + 1);
            }
            if run.done.is_some() {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                paint_icon(ui.painter(), r, Icon::Check, p.accent);
                ui.label(Type::Body.text("Done").color(p.accent));
            }
        });
    });
    (to, close)
}

/// What a step says about the mouse and the keyboard, and what it says to someone with neither.
const TOUCH: [(&str, &str); 20] = [
    ("Panels sit at the sides", "Tools open panels"),
    ("Press {move_tool} or the arrows in the bar over the picture", "Tap it in the picture, then Move"),
    ("watch your game in Live, ", ""),
    ("Drag it, or press an arrow key for one step. Comma and full stop turn it. The magnet makes things keep to a grid; Ctrl does the opposite for a moment.", "Drag it, or give its place under Details. In the camera menu you can have things keep to a grid."),
    ("Ctrl+click takes more than one. Selected then lines them up, spreads them evenly, turns them to each other and makes them a group.", "A set is a group: tap its name under Scene to take all of it. Selected then lines things up, spreads them evenly and turns them to each other."),
    ("drag with the right button to slide it, and use the wheel to go closer. The line at the bottom of the window always says what the mouse does.", "drag with two fingers to slide it, and pinch to go closer."),
    ("Click a tab to open its panel. Drag a tab to put the panel anywhere, even floating. View > Put panels back undoes all of it.", "Tap a tool below the picture to open its panel, and slide the row for more. Pull the panel up for more room, or down to put it away."),
    (" Ctrl+K opens it.", ""),
    ("Ctrl+Z undoes any change, in every section. Ctrl+S saves the whole project in one file.", "The arrow undoes any change, in every section. Save, under More, puts the whole project in one file."),
    ("and use the wheel to go closer", "and pinch to go closer"),
    ("Details on the right", "Details"),
    ("lets you be the kid: W A S D to run, Shift to walk, Space to jump and again to fly, hold it to climb, C to dive, and drag to look around", "lets you be the kid: slide a thumb on the left to run, tap the arrow on the right to jump and again to fly, hold it to climb, and drag to look around"),
    ("Ctrl+K finds one by its name", "The search finds one by its name"),
    ("A right-click on it in the picture", "Holding a finger on it in the picture"),
    ("Double-click a picture to open it", "Tap a picture twice to open it"),
    ("The wheel zooms, and Info reads the colour under the pointer", "A pinch zooms, and Info reads the colour where you touch"),
    ("The search on the left", "The search"),
    ("Ctrl+S saves it", "Save, under More, keeps it"),
    ("W A S D to fly, Q and E for down and up", "with the buttons to fly"),
    ("Click the keys, or use your computer's keyboard: each key says which letter plays it.", "Tap the keys, with as many fingers as you like."),
];

fn by_touch(text: &str) -> String {
    let text = TOUCH.iter().fold(text.to_owned(), |t, (mouse, touch)| t.replace(mouse, touch));
    text.replace("Click", "Tap").replace("click", "tap")
}

/// A line round what the step is about. It closes in on it when the step begins.
fn ring(ctx: &Context, target: Rect, since: f64) {
    const SETTLE: f64 = 0.35;
    let t = (since / SETTLE).clamp(0.0, 1.0) as f32;
    let off = 1.0 - (1.0 - t).powi(3);
    let grown = egui::lerp(26.0..=3.0, off);
    let c = palette().accent;
    let p = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("guide-ring")));
    let r = target.expand(grown).intersect(ctx.content_rect().shrink(1.0));
    let soft = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (70.0 * off) as u8);
    p.rect_stroke(r, 6.0, Stroke::new(6.0, soft), StrokeKind::Middle);
    p.rect_stroke(r, 6.0, Stroke::new(2.0, c.gamma_multiply(off.max(0.2))), StrokeKind::Middle);
    if t < 1.0 {
        ctx.request_repaint();
    }
}

fn seen_as(g: &Guide) -> String {
    format!("guide:{}", g.id)
}

/// The list of tutorials, for the Tutorials window.
pub fn list(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    ui.label(Type::Body.weak("Each one walks you through with the real controls, on the project you have open. You can stop at any time."));
    ui.add_space(space::S);
    egui::ScrollArea::vertical().id_salt("tutorials").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, g) in GUIDES.iter().filter(|g| g.section.is_here()).enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), egui::Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, g.title));
            if i > 0 {
                ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.hairline));
            }
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(r.shrink2(vec2(0.0, 2.0)), ui::theme::radius(), p.widget_hover.gamma_multiply(0.6));
            }
            let icon = if g.id == "around" && !phone::HERE { Icon::Home } else { g.section.icon() };
            paint_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(20.0, 20.0)), icon, p.accent);
            let seen = app.prefs.seen.contains(&seen_as(g));
            let note = if seen { "Done".to_owned() } else { format!("{} steps", g.steps.len()) };
            let note = ui.painter().text(pos2(r.right() - space::M, r.center().y), Align2::RIGHT_CENTER, note, Type::Caption.font(), if seen { p.accent } else { p.text_weak });
            let x = r.left() + 48.0;
            let room = note.left() - x - space::M;
            ui::widgets::paint_text(ui.painter(), pos2(x, r.top() + 17.0), g.title, Type::Strong.font(), p.text, room);
            ui::widgets::paint_text(ui.painter(), pos2(x, r.top() + 36.0), g.about, Type::Body.font(), p.text_weak, room);
            if resp.clicked() {
                app.actions.push(Action::Guide(g.id));
            }
        }
    });
}

//! The sections, always in the same place.

use crate::app::App;
use crate::core::{Action, Section};
use egui::{Align2, Rect, Sense, Stroke, pos2, vec2};
use ui::icon::{Icon, paint_icon};
use ui::theme::{Type, space};
use ui::{palette, theme};

const ITEM: f32 = 56.0;
/// Below this height an item has no room for its name.
const NAMED: f32 = 46.0;
const SETTINGS: f32 = 44.0;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let p = palette();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, p.hairline));
    let mut y = rect.top() + space::XS;
    let (n, gaps) = (Section::ALL.iter().filter(|s| s.is_here()).count() as f32, 3.0 * space::XS);
    let tall = ((rect.height() - SETTINGS - gaps) / n).min(ITEM);
    // In a very low window the sections need the room of the settings button, which is in the menu too.
    let tall = if tall < 28.0 { ((rect.height() - gaps) / n).clamp(20.0, 28.0) } else { tall };
    for (i, s) in Section::ALL.into_iter().filter(|s| s.is_here()).enumerate() {
        let r = Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width() - 1.0, tall));
        y += tall;
        if s == Section::Home {
            // Home stands apart: the others are places to work.
            y += space::XS;
            ui.painter().hline(r.x_range().shrink(space::M), y, Stroke::new(1.0, p.hairline));
            y += space::XS;
        }
        let tip = format!("{}\n{}", s.title(), s.purpose());
        let keys = if i < 9 { format!("Ctrl+{}", i + 1) } else { String::new() };
        if item(ui, r, s.icon(), s.title(), app.section == s, &tip, &keys).clicked() {
            app.actions.push(Action::Go(s));
        }
    }
    let r = Rect::from_min_size(pos2(rect.left(), rect.bottom() - SETTINGS), vec2(rect.width() - 1.0, 40.0));
    if r.top() >= y - 1.0 && item(ui, r, Icon::Settings, "", false, "Preferences", "Ctrl+,").clicked() {
        app.actions.push(Action::Preferences);
    }
}

pub(super) fn item(ui: &mut egui::Ui, r: Rect, icon: Icon, name: &str, on: bool, tip: &str, keys: &str) -> egui::Response {
    let p = palette();
    let resp = ui.interact(r, ui.scope_id().with(("rail", tip)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, if name.is_empty() { tip } else { name }));
    let inner = r.shrink2(vec2(space::XS, 2.0));
    if on {
        ui.painter().rect_filled(inner, theme::radius(), p.select_bg);
    } else if resp.hovered() {
        ui.painter().rect_filled(inner, theme::radius(), p.widget_hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(inner, theme::radius(), Stroke::new(1.0, p.focus), egui::StrokeKind::Inside);
    }
    let ink = if on || resp.hovered() { p.text } else { p.text_weak };
    let named = !name.is_empty() && r.height() >= NAMED;
    let c = if named { pos2(r.center().x, r.top() + r.height() * 0.375) } else { r.center() };
    paint_icon(ui.painter(), Rect::from_center_size(c, vec2(20.0, 20.0)), icon, if on { p.accent } else { ink });
    if named {
        ui.painter().text(pos2(r.center().x, r.bottom() - 13.0), Align2::CENTER_CENTER, name, Type::Caption.font(), ink);
    }
    resp.on_hover_ui_at_pointer(|ui| {
        let (head, body) = tip.split_once('\n').unwrap_or((tip, ""));
        ui.horizontal(|ui| {
            ui.label(Type::Strong.text(head));
            if !keys.is_empty() {
                ui::widgets::key_hint(ui, keys);
            }
        });
        if !body.is_empty() {
            ui.label(Type::Body.weak(body));
        }
    })
}

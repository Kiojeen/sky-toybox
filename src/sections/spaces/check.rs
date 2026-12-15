//! What the space adds up to, and what the game would say to it.

use super::super::studio::waiting;
use super::model;
use super::prefs::key;
use crate::core::Cx;
use crate::stage::Stage;
use egui::{Rect, pos2, vec2};
use ui::icon::{Icon, paint_icon};
use ui::palette;
use ui::theme::{Type, height, space};
use ui::widgets::{StatusKind, hint, paint_text, property_with, row, scroll_body, section_label, status_box};

pub fn show(ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
    let Some(items) = cx.lib.items.clone() else {
        waiting(ui, cx);
        return;
    };
    let scene = cx.session.project.scene();
    let Some(sp) = scene.space.clone() else { return };
    let t = model::tally(scene, &sp, &items);
    let elsewhere = scene.level.as_ref().is_none_or(|l| l.id != sp.place.level);
    scroll_body(ui, "check", |ui| {
        ui.horizontal(|ui| {
            ui.label(Type::Title.text(format!("{} of {} points", t.used, t.limit)));
        });
        hint(ui, if t.limit >= t.used { format!("Room for {} more.", t.limit - t.used) } else { format!("{} too many.", t.used - t.limit) });
        if sp.place.nest {
            ui.add_space(space::XS);
            let mut limit = t.limit;
            property_with(ui, "My nest has", |ui| {
                let r = ui.add(egui::DragValue::new(&mut limit).range(sp.place.points..=100_000).suffix(" points"));
                r.on_hover_text("Nests start with fewer points and can be raised in the game. Type what yours shows.");
            });
            if limit != t.limit {
                let own = (limit != sp.place.points).then_some(limit);
                if let Some(s) = &mut cx.session.project.scene_mut().space {
                    s.limit = own;
                }
                match own {
                    Some(n) => cx.prefs.spaces.limits.insert(key(&sp.place), n),
                    None => cx.prefs.spaces.limits.remove(&key(&sp.place)),
                };
            }
        }
        if elsewhere {
            ui.add_space(space::S);
            status_box(ui, StatusKind::Warning, "Another level was loaded into this scene. Items are measured in the level the space belongs to.");
            if ui.button("Put its own level back").clicked() {
                let mut level = crate::core::project::LevelRef::new(&sp.place.level);
                level.origin = Some(sp.place.middle().to_array());
                cx.session.project.scene_mut().level = Some(level);
            }
        }

        section_label(ui, "What the game would say");
        let mut chosen = None;
        if t.problems.is_empty() {
            line(ui, Icon::Check, StatusKind::Success, if t.copies.is_empty() { "Nothing is placed yet." } else { "Everything fits, as far as the game's own tables say." });
        }
        for p in &t.problems {
            let kind = if p.stops() { StatusKind::Warning } else { StatusKind::Info };
            let icon = if p.stops() { Icon::Warning } else { Icon::Info };
            let r = line(ui, icon, kind, &p.text(&items));
            if let Some(i) = p.index()
                && r.on_hover_text("Click to select it").on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            {
                chosen = Some(i);
            }
        }
        if let Some(i) = chosen {
            stage.choose(&[i]);
            stage.frame_selection(cx.session.project.scene());
        }

        if !t.copies.is_empty() {
            section_label(ui, "Copies");
            let scene = cx.session.project.scene();
            let mut all: Vec<(&String, &u32)> = t.copies.iter().collect();
            all.sort_by_key(|(id, n)| std::cmp::Reverse(items.get(id).map_or(0, |i| i.points * **n)));
            for (id, n) in all {
                let Some(i) = items.get(id) else { continue };
                let (rect, r) = row(ui, false, height::ROW);
                let p = palette();
                let ink = if *n > i.most { StatusKind::Error.color(p) } else if *n > i.copies { StatusKind::Warning.color(p) } else { p.text_weak };
                paint_text(ui.painter(), pos2(rect.left() + space::S, rect.center().y), &i.title, Type::Body.font(), p.text, rect.width() - 140.0);
                let right = |x: f32, text: String, ink| ui.painter().text(pos2(rect.right() - x, rect.center().y), egui::Align2::RIGHT_CENTER, text, Type::Caption.font(), ink);
                right(space::S, format!("{} points", i.points * n), p.text_weak);
                right(74.0, format!("{n} of {}", i.copies), ink);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListBoxOption, true, &i.title));
                if r.on_hover_text("Click to select all of them").clicked() {
                    let same: Vec<usize> = scene.props.iter().enumerate().filter(|(_, p)| p.item.as_ref().is_some_and(|x| &x.name == id)).map(|(i, _)| i).collect();
                    stage.choose(&same);
                }
            }
        }
    });
}

/// A mark and a sentence that wraps beside it. The whole of it can be clicked.
pub fn line(ui: &mut egui::Ui, icon: Icon, kind: StatusKind, text: &str) -> egui::Response {
    let p = palette();
    let g = ui.painter().layout(text.to_owned(), Type::Body.font(), p.text, ui.available_width() - 24.0);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 8.0), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    if r.hovered() {
        ui.painter().rect_filled(rect, 3.0, p.widget);
    }
    paint_icon(ui.painter(), Rect::from_center_size(rect.left_top() + vec2(9.0, 12.0), vec2(14.0, 14.0)), icon, kind.color(p));
    ui.painter().galley(rect.min + vec2(24.0, 4.0), g, p.text);
    r
}

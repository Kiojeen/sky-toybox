//! The game's star maps: a figure of stars for each realm and season, one star for each spirit.

use super::dress_as;
use crate::core::cx::Cx;
use data::kid::catalog::AssetCatalog;
use data::world::World;
use data::world::constellations::{Constellation, Star, StarKind};
use egui::{Color32, Sense, Stroke, pos2, vec2};
use ui::Icon;
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{empty_state, text_row};

#[derive(Default)]
pub struct Stars {
    /// Index into `World::constellations`.
    map: usize,
}

/// The maps worth offering: those with a spirit to meet. The friend maps are plain figures.
fn maps(w: &World) -> Vec<usize> {
    (0..w.constellations.len()).filter(|&i| w.constellations[i].spirit_stars().next().is_some()).collect()
}

/// What to call a star: the spirit's name, or a label from its id.
fn star_name(w: &World, s: &Star) -> String {
    w.strings.spirit_name(&s.item).unwrap_or_else(|| data::world::source::sentence(&s.item))
}

/// Where to find the spirit, in the game's words: "Find this spirit in the Valley of Triumph".
fn whereabouts(w: &World, s: &Star) -> Option<String> {
    w.strings.plain(&s.hint_key)
}

impl Stars {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, c: &AssetCatalog) {
        let Some(w) = cx.lib.world.clone() else {
            super::waiting(ui, cx);
            return;
        };
        let all = maps(&w);
        if all.is_empty() {
            empty_state(ui, Icon::Star, "No star maps", "This version of the game has none.", None);
            return;
        }
        if !all.contains(&self.map) {
            self.map = all[0];
        }
        egui::ComboBox::from_id_salt("star-map").width(ui.available_width()).height(420.0).selected_text(w.constellations[self.map].title(&w.strings)).show_ui(ui, |ui| {
            for &i in &all {
                ui.selectable_value(&mut self.map, i, w.constellations[i].title(&w.strings));
            }
        });
        ui.add_space(space::S);
        let map = &w.constellations[self.map];
        let pick = figure(ui, &w, map);
        ui.add_space(space::S);
        ui.label(Type::Caption.weak("Choose a star to dress the kid as its spirit"));
        let mut dress = pick;
        for (n, s) in map.spirit_stars().enumerate() {
            let Some(spirit) = w.spirit(&s.item) else { continue };
            let note = spirit.teaches.as_ref().map_or(String::new(), |l| w.strings.emote_name(&spirit.id).unwrap_or_else(|| l.label()));
            let r = text_row(ui, false, Some(Icon::Star), &format!("{}. {}", n + 1, star_name(&w, s)), &note);
            if let Some(t) = whereabouts(&w, s) {
                r.clone().on_hover_text(t);
            }
            if r.clicked() {
                dress = Some(s.item.clone());
            }
        }
        if let (Some(id), Some(kid)) = (dress, cx.session.project.kid_mut())
            && let Some(spirit) = w.spirit(&id)
        {
            dress_as(kid, spirit, c);
        }
    }
}

/// Draws the map and returns the spirit whose star was clicked.
fn figure(ui: &mut egui::Ui, w: &World, map: &Constellation) -> Option<String> {
    let side = ui.available_width().clamp(120.0, 420.0);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::click());
    let p = palette();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, p.inset);
    let box_ = egui::Rect::from_center_size(rect.center(), vec2(rect.width().min(side), side)).shrink(24.0);
    let at = |q: [f32; 2]| pos2(box_.center().x + q[0] * box_.width() * 0.5, box_.center().y - q[1] * box_.height() * 0.5);
    let places: Vec<egui::Pos2> = map.normalised().into_iter().map(at).collect();
    for [a, b] in &map.links {
        if let (Some(&a), Some(&b)) = (places.get(*a), places.get(*b)) {
            painter.line_segment([a, b], Stroke::new(1.0, p.text_weak.gamma_multiply(0.5)));
        }
    }
    let near = response.hover_pos().and_then(|m| places.iter().enumerate().map(|(i, q)| (i, q.distance(m))).filter(|(_, d)| *d < 16.0).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i));
    for (i, (star, q)) in map.stars.iter().zip(&places).enumerate() {
        let (radius, ink) = match star.kind {
            StarKind::Guide => (7.0, Color32::from_rgb(0xe8, 0xc5, 0x6a)),
            StarKind::Spirit | StarKind::SeasonSpirit => (5.0, p.text),
            _ => (2.5, p.text_weak),
        };
        painter.circle_filled(*q, radius, ink);
        if near == Some(i) {
            painter.circle_stroke(*q, radius + 4.0, Stroke::new(1.5, p.focus));
        }
    }
    let star = near.and_then(|i| map.stars.get(i)).filter(|s| w.spirit(&s.item).is_some());
    if let Some(s) = star {
        response.clone().on_hover_ui_at_pointer(|ui| {
            ui.label(Type::Strong.text(star_name(w, s)));
            if let Some(t) = whereabouts(w, s) {
                ui.label(Type::Body.weak(t));
            }
        });
    }
    star.filter(|_| response.clicked()).map(|s| s.item.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_maps_with_spirits_are_offered() {
        let star = |kind| Star { item: "x".into(), kind, pos: [0.0, 0.0], hint_key: String::new() };
        let map = |key: &str, kind| Constellation { key: key.into(), season: None, image: None, stars: vec![star(kind)], links: vec![] };
        let w = World { constellations: vec![map("name_dawn", StarKind::Spirit), map("name_friend_00", StarKind::Plain), map("name_season_02", StarKind::Guide)], ..World::default() };
        assert_eq!(maps(&w), [0, 2]);
    }
}

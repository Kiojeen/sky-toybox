//! Every piece of clothing in the game, by slot.

use super::tiles::{self, Tile, item_face, slot_icon};
use crate::core::Cx;
use crate::core::project::{Kid, Outfit};
use crate::stage::place::Dragged;
use egui::{Align2, Rect, Sense, pos2, vec2};
use data::kid::catalog::{AssetCatalog, OutfitItem, OutfitSlot, season_sort_key};
use ui::icon::{Icon, icon_button};
use ui::theme::{self, Type, space};
use ui::widgets::{empty_state, search_field_id, segmented, toggle_row};
use ui::palette;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Order {
    #[default]
    Season,
    Colour,
    Name,
}

#[derive(Clone, Debug, PartialEq, Default)]
struct Filter {
    slot: Option<OutfitSlot>,
    text: String,
    season: Option<String>,
    dyeable: bool,
    /// Pieces the game does not offer in its closet.
    hidden: bool,
    order: Order,
    /// How many pieces have their colour worked out, so sorting by colour follows the data.
    coloured: bool,
}

pub struct Closet {
    pub slot: OutfitSlot,
    text: String,
    season: Option<String>,
    dyeable: bool,
    pub hidden: bool,
    order: Order,
    /// The search is open, on a phone.
    searching: bool,
    /// It was opened just now, and wants the keyboard.
    begins: bool,
    shown: Option<(Filter, usize, Vec<usize>)>,
    seasons: Option<(usize, Vec<String>)>,
}

impl Default for Closet {
    fn default() -> Self {
        Self {
            slot: OutfitSlot::Wing,
            text: String::new(),
            season: None,
            dyeable: false,
            hidden: false,
            order: Order::default(),
            searching: false,
            begins: false,
            shown: None,
            seasons: None,
        }
    }
}

/// Wears `item`. The slot's dyes belonged to the piece before.
pub fn wear(kid: &mut Kid, item: &OutfitItem) {
    if kid.outfit.items.get(&item.slot) == Some(&item.name) {
        return;
    }
    kid.outfit.items.insert(item.slot, item.name.clone());
    kid.outfit.primary.remove(&item.slot);
    kid.outfit.secondary.remove(&item.slot);
}

/// Puts a suggested look on a kid, but for the locked slots.
pub fn put_on(kid: &mut Kid, c: &AssetCatalog, look: &suggest::OutfitSuggestion, locked: &std::collections::HashSet<OutfitSlot>) {
    for (slot, &i) in &look.slots {
        if !locked.contains(slot) {
            wear(kid, &c.items[i]);
        }
    }
    for d in look.dyes.iter().filter(|d| !locked.contains(&d.slot)) {
        kid.outfit.primary.insert(d.slot, d.rgb);
    }
}

/// The slot's "nothing" piece, where the game has one.
pub fn nothing(c: &AssetCatalog, slot: OutfitSlot) -> Option<&OutfitItem> {
    c.by_slot.get(&slot)?.iter().map(|&i| &c.items[i]).find(|i| slot.is_none_item(i))
}

impl Closet {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(c) = cx.lib.outfits.clone() else {
            super::waiting(ui, cx);
            return;
        };
        // In a sheet the head has the buttons, and the list all of the height.
        let sheet = ui::form::has_head();
        if sheet {
            // What was typed while the phone was held sideways still counts.
            self.searching |= !self.text.is_empty();
            if self.searching {
                let id = egui::Id::unique("closet-search");
                let width = ui.available_width();
                search_field_id(ui, &mut self.text, "Search this kind", Some(id), width);
                if std::mem::take(&mut self.begins) {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                ui.add_space(space::XS);
            }
            self.chips(ui, cx);
        } else {
            self.slots(ui, cx);
            ui.add_space(space::XS);
            self.filters(ui, &c);
        }
        let ids = self.find(&c).to_vec();
        let n = ids.len();
        let (worn, dye) = match cx.session.project.kid() {
            Some(k) => (k.outfit.index(self.slot, &c), k.outfit.primary.get(&self.slot).copied()),
            None => (None, None),
        };
        tiles::caption_row(ui, &format!("{n} {}", if n == 1 { "piece" } else { "pieces" }), worn.map_or("", |i| &c.items[i].display_name));
        if n == 0 {
            if empty_state(ui, Icon::Search, "Nothing matches", "No piece in this slot fits the search and filters.", Some("Clear them")) {
                self.text.clear();
                (self.season, self.dyeable) = (None, false);
            }
            return;
        }
        let mut pick = None;
        tiles::grid(ui, "closet", n, if sheet { 88.0 } else { 66.0 }, if sheet { 0.86 } else { 1.0 }, |ui, i, size| {
            let item = &c.items[ids[i]];
            let on = worn == Some(item.id);
            let t = Tile {
                name: &item.display_name,
                face: item_face(ui.ctx(), cx.lib, item, dye.filter(|_| on), size.x),
                on,
                dot: (item.swatch_resolved && !item.slot.is_none_item(item)).then(|| tiles::colour(item.swatch_rgb)),
                mark: (item.raw.dyeable_primary || item.raw.dyeable_secondary).then_some(Icon::Droplet),
            };
            let r = tiles::tile(ui, size, &t);
            r.dnd_set_drag_payload(Dragged::Item(item.name.clone()));
            if r.clicked() {
                pick = Some(item.id);
            }
            r.on_hover_ui(|ui| about(ui, cx, item));
        });
        if let (Some(i), Some(kid)) = (pick, cx.session.project.kid_mut()) {
            wear(kid, &c.items[i]);
        }
    }

    /// Slots as the game's own icons, two rows of five.
    fn slots(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let gap = 4.0;
        let w = ((ui.available_width() - 4.0 * gap) / 5.0).floor();
        for row in OutfitSlot::ALL.chunks(5) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &slot in row {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
                    let on = self.slot == slot;
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, slot.label()));
                    let fill = if on { p.select_bg } else if resp.hovered() { p.widget_hover } else { p.widget };
                    ui.painter().rect_filled(r, theme::radius(), fill);
                    if resp.has_focus() {
                        ui.painter().rect_stroke(r, theme::radius(), egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
                    }
                    let ink = if on || resp.hovered() { p.text } else { p.text_weak };
                    if let Some(i) = cx.lib.icons.get(ui.ctx(), slot_icon(slot), 22.0) {
                        i.paint(ui.painter(), Rect::from_center_size(pos2(r.center().x, r.top() + 16.0), vec2(22.0, 22.0)), ink);
                    }
                    ui.painter().text(pos2(r.center().x, r.bottom() - 9.0), Align2::CENTER_CENTER, slot.label(), Type::Caption.font(), ink);
                    if resp.clicked() {
                        self.slot = slot;
                    }
                }
            });
        }
    }

    /// The slots in one row that slides sideways.
    fn chips(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui::form::bar(ui, "slots", |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for slot in OutfitSlot::ALL {
                let on = self.slot == slot;
                let r = tiles::chip(ui, slot.label(), on, |ui, at, ink| {
                    if let Some(i) = cx.lib.icons.get(ui.ctx(), slot_icon(slot), 20.0) {
                        i.paint(ui.painter(), at, ink);
                    }
                });
                if r.clicked() {
                    self.slot = slot;
                    r.scroll_to_me(None);
                }
            }
        });
        ui.add_space(space::XS);
    }

    /// The closet's buttons in the head of its sheet, and the kids where there are several.
    pub fn head(&mut self, ui: &mut egui::Ui, cx: &mut Cx) -> Option<Quick> {
        let mut out = None;
        let c = cx.lib.outfits.clone();
        ui::form::in_head(ui, |ui| {
            if icon_button(ui, Icon::ToStart, "Back to the starter outfit").clicked() {
                out = Some(Quick::Starter);
            }
            if icon_button(ui, Icon::Dice, "Surprise me: a random outfit, sometimes tidy, often wild").clicked() {
                out = Some(Quick::Dice);
            }
            if let Some(c) = &c {
                self.list_seasons(c);
                self.filter_button(ui);
            }
            if ui::icon::icon_toggle(ui, self.searching, Icon::Search, "Search").clicked() {
                self.searching = !self.searching;
                self.begins = self.searching;
                self.text.clear();
            }
        });
        let scene = cx.session.project.scene_mut();
        if scene.kids.len() > 1 {
            ui::form::bar(ui, "kids", |ui| {
                for k in &scene.kids {
                    if tiles::chip(ui, &k.name, k.id == scene.active, |ui, at, ink| ui::icon::paint_icon(ui.painter(), at, Icon::Kid, ink)).clicked() {
                        scene.active = k.id;
                    }
                }
            });
            ui.add_space(space::XS);
        }
        out
    }

    fn list_seasons(&mut self, c: &Arc<AssetCatalog>) {
        if self.seasons.as_ref().is_none_or(|(at, _)| *at != Arc::as_ptr(c) as usize) {
            let mut s: Vec<_> = c.items.iter().map(|i| (season_sort_key(&i.raw.season, &i.season_label), i.season_label.clone())).collect();
            s.sort();
            s.dedup_by(|a, b| a.1 == b.1);
            let mut names: Vec<String> = Vec::new();
            for (_, n) in s {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            self.seasons = Some((Arc::as_ptr(c) as usize, names));
        }
    }

    fn filters(&mut self, ui: &mut egui::Ui, c: &Arc<AssetCatalog>) {
        self.list_seasons(c);
        ui.horizontal(|ui| {
            let width = ui.available_width() - ui::icon::icon_side(ui.ctx()) - space::S;
            search_field_id(ui, &mut self.text, "Search", Some(egui::Id::unique("closet-search")), width);
            self.filter_button(ui);
        });
    }

    /// Opens the seasons, the order and what is left out.
    fn filter_button(&mut self, ui: &mut egui::Ui) {
        let active = self.season.is_some() || self.dyeable || self.hidden || self.order != Order::Season;
        let b = ui::icon::icon_toggle(ui, active, Icon::Filter, "Season, dyes and order");
        egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(240.0);
            ui.label(Type::Caption.weak("Order"));
            segmented(ui, &mut self.order, &[(Order::Season, "Season"), (Order::Colour, "Colour"), (Order::Name, "Name")]);
            ui.add_space(space::XS);
            ui.label(Type::Caption.weak("Season"));
            egui::ComboBox::from_id_salt("season").width(240.0).height(420.0).selected_text(self.season.as_deref().unwrap_or("Every season")).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.season, None, "Every season");
                for s in self.seasons.iter().flat_map(|(_, s)| s) {
                    ui.selectable_value(&mut self.season, Some(s.clone()), s);
                }
            });
            ui.add_space(space::XS);
            toggle_row(ui, "Only pieces that take dye", &mut self.dyeable);
            toggle_row(ui, "Pieces the game hides", &mut self.hidden);
        });
    }

    fn find(&mut self, c: &Arc<AssetCatalog>) -> &[usize] {
        let f = Filter {
            slot: Some(self.slot),
            text: self.text.trim().to_lowercase(),
            season: self.season.clone(),
            dyeable: self.dyeable,
            hidden: self.hidden,
            order: self.order,
            coloured: c.items.iter().any(|i| i.swatch_resolved),
        };
        let at = Arc::as_ptr(c) as usize;
        if self.shown.as_ref().is_none_or(|(g, a, _)| *g != f || *a != at) {
            let mut ids: Vec<usize> = c.by_slot.get(&self.slot).into_iter().flatten().copied().filter(|&i| keeps(&f, &c.items[i])).collect();
            match f.order {
                Order::Season => {}
                Order::Name => ids.sort_by_key(|&i| (!self.slot.is_none_item(&c.items[i]), c.items[i].display_name.to_lowercase())),
                Order::Colour => ids.sort_by_key(|&i| hue_key(c.items[i].swatch_rgb, self.slot.is_none_item(&c.items[i]))),
            }
            self.shown = Some((f, at, ids));
        }
        &self.shown.as_ref().unwrap().2
    }
}

fn keeps(f: &Filter, i: &OutfitItem) -> bool {
    (f.hidden || i.raw.in_closet || i.raw.is_default)
        && (!f.dyeable || i.raw.dyeable_primary || i.raw.dyeable_secondary)
        && f.season.as_ref().is_none_or(|s| *s == i.season_label)
        && f.text.split_whitespace().all(|w| i.display_name.to_lowercase().contains(w) || i.season_label.to_lowercase().contains(w) || i.name.to_lowercase().contains(w))
}

/// Greys by lightness first, then round the colour wheel, dark to light in each hue.
fn hue_key(c: [f32; 3], none: bool) -> (u8, u32, u32) {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let v = (hi * 100.0) as u32;
    if none {
        return (0, 0, 0);
    }
    if hi - lo < 0.09 {
        return (1, v, 0);
    }
    let d = hi - lo;
    let h = if hi == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if hi == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    (2, (h * 3.0) as u32, v)
}

/// What the tooltip of a piece says.
fn about(ui: &mut egui::Ui, cx: &Cx, item: &OutfitItem) {
    ui.label(Type::Strong.text(&item.display_name));
    ui.label(Type::Body.weak(&item.season_label));
    if let Some(w) = &cx.lib.world {
        let names: Vec<&str> = w.worn_by(&item.name).iter().filter(|s| s.named).map(|s| s.name.as_str()).take(3).collect();
        if !names.is_empty() {
            ui.label(format!("Worn by {}", names.join(", ")));
        }
    }
    if item.slot == OutfitSlot::Prop
        && let Some(u) = item.raw.prop_use()
    {
        ui.label(u.label());
    }
    match (item.raw.dyeable_primary, item.raw.dyeable_secondary) {
        (true, true) => ui.label("Takes two dyes"),
        (true, false) | (false, true) => ui.label("Takes one dye"),
        _ => return,
    };
}

/// The small row above the panel: which kid, and quick changes of the whole outfit.
pub fn kid_bar(ui: &mut egui::Ui, cx: &mut Cx) -> Option<Quick> {
    let mut out = None;
    let scene = cx.session.project.scene_mut();
    ui.horizontal(|ui| {
        let name = scene.active_kid().map_or("No kid".to_owned(), |k| k.name.clone());
        let width = ui.available_width() - 2.0 * (ui::icon::icon_side(ui.ctx()) + space::S);
        egui::ComboBox::from_id_salt("kid").width(width).selected_text(Type::Strong.text(name)).show_ui(ui, |ui| {
            for k in &scene.kids {
                ui.selectable_value(&mut scene.active, k.id, &k.name);
            }
        });
        if icon_button(ui, Icon::Dice, "Surprise me: a random outfit, sometimes tidy, often wild").clicked() {
            out = Some(Quick::Dice);
        }
        if icon_button(ui, Icon::ToStart, "Back to the starter outfit").clicked() {
            out = Some(Quick::Starter);
        }
    });
    out
}

pub enum Quick {
    Dice,
    Starter,
}

pub fn starter(kid: &mut Kid) {
    kid.outfit = Outfit::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_sort_greys_then_round_the_wheel() {
        let k = |c| hue_key(c, false);
        assert!(k([0.1, 0.1, 0.1]) < k([0.9, 0.9, 0.9]));
        assert!(k([0.9, 0.9, 0.9]) < k([0.9, 0.1, 0.1]));
        assert!(k([0.9, 0.1, 0.1]) < k([0.1, 0.9, 0.1]));
        assert!(k([0.1, 0.9, 0.1]) < k([0.1, 0.1, 0.9]));
        assert!(hue_key([0.5; 3], true) < k([0.0; 3]));
    }
}

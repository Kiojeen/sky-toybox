//! Whole outfits to put on: the ones the user saved, and what Sky's spirits wear.

use super::tiles::{self, Face, Tile, item_face};
use crate::core::cx::Cx;
use crate::core::project::{Kid, Outfit};
use crate::core::{DIRS, Library};
use serde::{Deserialize, Serialize};
use data::kid::catalog::{AssetCatalog, OutfitSlot};
use data::world::World;
use data::world::spirits::{Role, Spirit};
use ui::Icon;
use ui::icon::icon_text_button;
use ui::theme::space;
use ui::widgets::{empty_state, search_field_id, tab_strip};

/// A saved outfit. The fields read the files Sky Kid Studio wrote.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub name: String,
    pub items: std::collections::BTreeMap<OutfitSlot, String>,
    pub primary_dyes: std::collections::BTreeMap<OutfitSlot, [f32; 3]>,
    pub secondary_dyes: std::collections::BTreeMap<OutfitSlot, [f32; 3]>,
}

impl Look {
    fn outfit(&self) -> Outfit {
        Outfit { items: self.items.clone(), primary: self.primary_dyes.clone(), secondary: self.secondary_dyes.clone() }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Mine,
    Spirits,
    Stars,
}

#[derive(Default)]
pub struct Looks {
    tab: Tab,
    mine: Option<Vec<Look>>,
    text: String,
    /// The look being renamed.
    naming: Option<usize>,
    spirits: Option<Vec<usize>>,
    stars: super::stars::Stars,
}

fn load() -> Vec<Look> {
    let file = DIRS.data_dir().join("looks.json");
    let old = data::paths::config_base().map(|b| b.join("sky-kid-studio").join("looks.json"));
    let read = |p: &std::path::Path| serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok();
    read(&file).or_else(|| read(&old?)).unwrap_or_default()
}

impl Looks {
    fn save(&self) {
        let Some(m) = &self.mine else { return };
        if let Err(e) = data::paths::save_json(&DIRS.data_dir().join("looks.json"), m) {
            eprintln!("could not save the looks: {e:#}");
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(c) = cx.lib.outfits.clone() else {
            super::waiting(ui, cx);
            return;
        };
        self.tab = tab_strip(ui, self.tab, &[(Tab::Mine, "Yours"), (Tab::Spirits, "Spirits"), (Tab::Stars, "Star maps")]);
        tiles::margin(ui, |ui| match self.tab {
            Tab::Mine => self.mine(ui, cx, &c),
            Tab::Spirits => self.spirits(ui, cx, &c),
            Tab::Stars => self.stars.show(ui, cx, &c),
        });
    }

    fn mine(&mut self, ui: &mut egui::Ui, cx: &mut Cx, c: &AssetCatalog) {
        let mine = self.mine.get_or_insert_with(load);
        let Some(kid) = cx.session.project.kid_mut() else { return };
        let mut changed = false;
        if icon_text_button(ui, Icon::Plus, "Save this outfit").clicked() {
            let name = (1..).map(|n| format!("Look {n}")).find(|n| !mine.iter().any(|l| &l.name == n)).unwrap_or_default();
            mine.push(Look { name, items: kid.outfit.items.clone(), primary_dyes: kid.outfit.primary.clone(), secondary_dyes: kid.outfit.secondary.clone() });
            self.naming = Some(mine.len() - 1);
            changed = true;
        }
        ui.add_space(space::S);
        if mine.is_empty() {
            empty_state(ui, Icon::Star, "No saved looks", "Saved outfits are here in every project.", None);
            return;
        }
        if let Some(i) = self.naming.filter(|&i| i < mine.len()) {
            let id = egui::Id::unique(("look-name", i));
            let r = ui.add(egui::TextEdit::singleline(&mut mine[i].name).id(id).desired_width(f32::INFINITY).hint_text("Name"));
            if changed {
                r.request_focus();
            }
            if r.lost_focus() {
                self.naming = None;
                changed = true;
            }
            ui.add_space(space::S);
        }
        let mut delete = None;
        let lib = &mut *cx.lib;
        tiles::grid(ui, "looks", mine.len(), 92.0, 1.0, |ui, i, size| {
            let look = &mine[i];
            let face = outfit_face(ui.ctx(), lib, c, look.items.iter().map(|(s, n)| (*s, n.as_str())), &look.primary_dyes);
            let r = tiles::tile(ui, size, &Tile { name: &look.name, face, on: kid.outfit == look.outfit(), dot: None, mark: None });
            small_pieces(ui, lib, c, r.rect, look.items.iter().map(|(s, n)| (*s, n.as_str())));
            if r.clicked() {
                kid.outfit = look.outfit();
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    self.naming = Some(i);
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    delete = Some(i);
                    ui.close();
                }
            });
            r.on_hover_text("Click to wear. Right-click to rename or delete.");
        });
        if let Some(i) = delete {
            mine.remove(i);
            self.naming = None;
            changed = true;
        }
        if changed {
            self.save();
        }
    }

    fn spirits(&mut self, ui: &mut egui::Ui, cx: &mut Cx, c: &AssetCatalog) {
        let Some(w) = cx.lib.world.clone() else {
            super::waiting(ui, cx);
            return;
        };
        let width = ui.available_width();
        search_field_id(ui, &mut self.text, "Name, season or place", Some(egui::Id::unique("spirit-search")), width);
        ui.add_space(space::XS);
        let all = self.spirits.get_or_insert_with(|| dressed(&w, c));
        let words = self.text.to_lowercase();
        let shown: Vec<&Spirit> = all.iter().map(|&i| &w.spirits[i]).filter(|s| matches(s, &w, cx.lib, &words)).collect();
        if shown.is_empty() {
            empty_state(ui, Icon::Search, "Nobody by that name", "Try a season or a level instead.", None);
            return;
        }
        let mut pick = None;
        let mut emote = None;
        let lib = &mut *cx.lib;
        let now = cx.session.project.kid().map(|k| k.outfit.items.clone());
        tiles::grid(ui, "spirits", shown.len(), 92.0, 1.0, |ui, i, size| {
            let s = shown[i];
            let pieces = || s.outfit.iter().map(|(a, b)| (*a, b.as_str()));
            let face = outfit_face(ui.ctx(), lib, c, pieces(), &Default::default());
            let on = now.as_ref().is_some_and(|n| pieces().all(|(a, b)| n.get(&a).is_some_and(|x| x == b)));
            let r = tiles::tile(ui, size, &Tile { name: &s.name, face, on, dot: None, mark: None });
            small_pieces(ui, lib, c, r.rect, pieces());
            if r.clicked() {
                pick = Some(i);
            }
            r.context_menu(|ui| {
                let own = spirit_emote(lib, &w, s);
                if ui.add_enabled(own.is_some(), egui::Button::new("Wear it and do its emote")).on_disabled_hover_text("This spirit teaches no emote").clicked() {
                    (pick, emote) = (Some(i), own);
                    ui.close();
                }
            });
            r.on_hover_ui(|ui| {
                ui.label(ui::Type::Strong.text(&s.name));
                if let Some(season) = w.season(&s.season) {
                    ui.label(ui::Type::Body.weak(&season.name));
                }
                if let Some(l) = s.levels.first().and_then(|l| lib.level(l)) {
                    ui.label(format!("Lives in {}", l.title));
                }
                if let Some(t) = &s.teaches {
                    ui.label(format!("Teaches {}", t.label()));
                }
            });
        });
        if let (Some(i), Some(kid)) = (pick, cx.session.project.kid_mut()) {
            dress_as(kid, shown[i], c);
        }
        if let Some((label, clips, effects)) = emote {
            cx.act(crate::core::Action::Emote { label, clips, effects });
        }
    }
}

/// The emote or shared action a spirit teaches, as the first level of it.
fn spirit_emote(lib: &Library, w: &World, s: &Spirit) -> Option<(String, Vec<film::ClipRef>, bool)> {
    let lesson = s.teaches.as_ref()?;
    let anims = lib.anims.as_ref()?;
    let item = anims.browser_items.iter().filter(|i| lesson.uses_clip(&i.icon_entry().name)).min_by_key(|i| i.level().unwrap_or(1))?;
    // Level 1 is the clip as it is: the effects belong to level 2.
    Some((w.strings.emote_name(&s.id).unwrap_or_else(|| lesson.label()), super::emotes::clips_of(item), item.level().is_none()))
}

/// Puts a spirit's clothes and body on a kid.
pub fn dress_as(kid: &mut Kid, s: &Spirit, c: &AssetCatalog) {
    kid.outfit = Outfit::default();
    for slot in OutfitSlot::ALL {
        // Slots the spirit leaves empty are empty, not the starter's.
        if let Some(n) = super::closet::nothing(c, slot) {
            kid.outfit.items.insert(slot, n.name.clone());
        }
    }
    for (slot, name) in &s.outfit {
        kid.outfit.items.insert(*slot, name.clone());
    }
    kid.height = s.height.clamp(-data::kid::pose::SIZE_RANGE, data::kid::pose::SIZE_RANGE);
}

/// Spirits with clothes this version of the game has, by name. Each name once.
pub fn dressed(w: &World, c: &AssetCatalog) -> Vec<usize> {
    let mut v: Vec<usize> = (0..w.spirits.len())
        .filter(|&i| {
            let s = &w.spirits[i];
            s.named && matches!(s.role, Role::Spirit | Role::Guide | Role::Shop) && s.outfit.iter().filter(|(_, n)| c.by_name.contains_key(n)).count() > 2
        })
        .collect();
    v.sort_by(|&a, &b| w.spirits[a].name.cmp(&w.spirits[b].name));
    v.dedup_by(|a, b| w.spirits[*a].name == w.spirits[*b].name && w.spirits[*a].outfit == w.spirits[*b].outfit);
    v
}

fn matches(s: &Spirit, w: &World, lib: &Library, words: &str) -> bool {
    let season = w.season(&s.season).map(|x| x.name.to_lowercase()).unwrap_or_default();
    words.split_whitespace().all(|word| {
        s.name.to_lowercase().contains(word)
            || season.contains(word)
            || s.levels.iter().any(|l| lib.level(l).is_some_and(|l| l.title.to_lowercase().contains(word) || l.realm.to_lowercase().contains(word)))
    })
}

/// The cape, as the piece that says most about an outfit.
fn outfit_face<'a>(ctx: &egui::Context, lib: &mut Library, c: &AssetCatalog, pieces: impl Iterator<Item = (OutfitSlot, &'a str)>, dyes: &std::collections::BTreeMap<OutfitSlot, [f32; 3]>) -> Face<'static> {
    let mut best = None;
    for (slot, name) in pieces {
        let Some(item) = c.by_name.get(name).map(|&i| &c.items[i]).filter(|i| !slot.is_none_item(i)) else { continue };
        let worth = match slot {
            OutfitSlot::Wing => 3,
            OutfitSlot::Body => 2,
            OutfitSlot::Hair => 1,
            _ => 0,
        };
        if best.as_ref().is_none_or(|(w, _, _)| *w < worth) {
            best = Some((worth, item, dyes.get(&slot).copied()));
        }
    }
    match best {
        Some((_, item, dye)) => item_face(ctx, lib, item, dye, 60.0),
        None => Face::Icon(None, egui::Color32::WHITE),
    }
}

/// Hair and mask in the corners of an outfit's tile.
fn small_pieces<'a>(ui: &egui::Ui, lib: &mut Library, c: &AssetCatalog, tile: egui::Rect, pieces: impl Iterator<Item = (OutfitSlot, &'a str)>) {
    for (slot, name) in pieces {
        let at = match slot {
            OutfitSlot::Hair => tile.left_top() + egui::vec2(16.0, 16.0),
            OutfitSlot::Mask => tile.right_top() + egui::vec2(-16.0, 16.0),
            _ => continue,
        };
        let Some(item) = c.by_name.get(name).map(|&i| &c.items[i]).filter(|i| !slot.is_none_item(i)) else { continue };
        if let Face::Icon(Some(i), tint) = item_face(ui.ctx(), lib, item, None, 22.0) {
            i.paint(&ui.painter().with_clip_rect(tile), egui::Rect::from_center_size(at, egui::vec2(22.0, 22.0)), tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_of_the_old_studio_load() {
        let l: Vec<Look> = serde_json::from_str(r#"[{"name":"A","items":{"Hat":"H"},"primary_dyes":{"Hat":[1,0,0]},"secondary_dyes":{}},{"name":"B","items":{}}]"#).unwrap();
        assert_eq!(l[0].outfit().items[&OutfitSlot::Hat], "H");
        assert_eq!(l[1].outfit(), Outfit::default());
    }
}

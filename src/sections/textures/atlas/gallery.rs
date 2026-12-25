//! All atlases at once: the open ones, then every packed atlas of the game as a picture,
//! already cut into its sprites, with one search over all of their names.

use super::jobs::Wants;
use super::list::{matches, words};
use super::{Editor, Jump, sprites};
use crate::core::Cx;
use crate::sections::textures::parts::checker;
use data::game::texture::atlas::project::GameAtlases;
use data::game::texture::items::{natural_cmp, sprite_key, texture_key};
use egui::{Align, Color32, Layout, Rect, Sense, Stroke, StrokeKind, UiBuilder, Vec2, pos2, vec2};
use std::sync::Arc;
use ui::icon::{Icon, icon_text_button, paint_icon, primary_button};
use ui::palette;
use ui::theme::{Type, radius, space};
use ui::widgets::{count, empty_state, hint, paint_text, row, search_field_id, section_label};

/// Finds the small picture of a texture or sprite by its key, or asks for it.
pub type Tiles<'a> = dyn FnMut(&str) -> Option<egui::TextureHandle> + 'a;

/// Least width of a card, in points.
const CARD: f32 = 168.0;
const ROW: f32 = 40.0;
const THUMB: f32 = 32.0;

/// A sprite of the game and the atlas it is on.
struct Sprite {
    name: String,
    atlas: usize,
}

#[derive(Default)]
pub struct Gallery {
    /// Shown although a sheet is open.
    pub on: bool,
    filter: String,
    /// Every sprite of the game, by name.
    all: Vec<Sprite>,
    /// What `shown` and `hits` were made for.
    key: Option<String>,
    shown: Vec<usize>,
    /// Sprites the search finds on each atlas.
    hits: Vec<usize>,
    /// The game's atlases, those with the icons of its interface first.
    order: Vec<usize>,
}

impl Gallery {
    pub fn set_game(&mut self, game: &GameAtlases) {
        self.all = game
            .list
            .iter()
            .enumerate()
            .flat_map(|(atlas, a)| game.regions(&a.stem).map(move |r| Sprite { name: r.name.clone(), atlas }))
            .collect();
        self.all.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        self.hits = vec![0; game.list.len()];
        self.order = (0..game.list.len()).collect();
        self.order.sort_by_key(|&i| !game.list[i].stem.to_ascii_lowercase().starts_with("uipacked"));
        self.key = None;
    }

    fn refilter(&mut self) {
        if self.key.as_ref() == Some(&self.filter) {
            return;
        }
        let words = words(&self.filter);
        self.shown = (0..self.all.len()).filter(|&i| matches(&self.all[i].name, &words)).collect();
        self.hits.fill(0);
        for &i in &self.shown {
            self.hits[self.all[i].atlas] += 1;
        }
        self.key = Some(self.filter.clone());
    }
}

/// What was clicked. Done after everything is drawn.
enum Go {
    Game(String),
    Sprite { stem: String, name: String },
    Sheet(u64),
}

impl Editor {
    /// All atlases are shown instead of one sheet.
    pub fn browsing(&self) -> bool {
        self.gallery.on || self.project.sheet().is_none()
    }

    fn go(&mut self, go: Go, cx: &mut Cx) {
        self.gallery.on = false;
        match go {
            Go::Sheet(uid) => {
                if let Some(i) = self.project.sheets.iter().position(|s| s.uid == uid).filter(|&i| i != self.project.active) {
                    self.project.active = i;
                    self.sheet_changed();
                }
            }
            Go::Game(stem) => {
                // Found by its sprites: they stay in view on the atlas.
                let found = words(&self.gallery.filter);
                self.filter = if matches(&stem, &found) { String::new() } else { self.gallery.filter.clone() };
                self.jump_to(Jump::Atlas(stem), cx);
            }
            Go::Sprite { stem, name } => {
                self.filter.clear();
                self.jump_to(Jump::Sprite { stem: Some(stem), name }, cx);
            }
        }
    }

    /// The Sprites panel while all atlases are shown: every sprite of the game.
    pub(super) fn all_sprites(&mut self, ui: &mut egui::Ui, cx: &mut Cx, tiles: &mut Tiles) {
        let p = palette();
        let id = egui::Id::unique("atlas-filter-all");
        search_field_id(ui, &mut self.gallery.filter, "Find an atlas or a sprite", Some(id), ui.available_width());
        if std::mem::take(&mut self.focus_search) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let Some(game) = self.game.clone() else {
            if !self.game_loading {
                ui.add_space(space::S);
                hint(ui, "The game is not set up, so only your own atlases can be opened.");
            }
            return;
        };
        self.gallery.refilter();
        let (n, all) = (self.gallery.shown.len(), self.gallery.all.len());
        let text = if n == all { format!("{} sprites", count(all)) } else { format!("{} of {} sprites", count(n), count(all)) };
        ui.label(Type::Caption.weak(text));
        ui.add_space(2.0);
        if n == 0 {
            if empty_state(ui, Icon::Search, "No sprite has this name", "", Some("Clear the search")) {
                self.gallery.filter.clear();
            }
            return;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut go = None;
        egui::ScrollArea::vertical().id_salt("atlas-all").auto_shrink(false).show_rows(ui, ROW, n, |ui, rows| {
            for i in rows {
                let s = &self.gallery.all[self.gallery.shown[i]];
                let stem = &game.list[s.atlas].stem;
                let (rect, r) = row(ui, false, ROW);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &s.name));
                let cell = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - THUMB * 0.5), Vec2::splat(THUMB));
                checker(ui.ctx(), ui.painter(), cell);
                if let Some(t) = tiles(&sprite_key(&s.name)) {
                    picture(ui.painter(), cell.shrink(1.0), &t, 1.0);
                }
                let x = cell.right() + space::S;
                let wide = rect.right() - 6.0 - x;
                paint_text(ui.painter(), pos2(x, rect.center().y - 8.0), &s.name, Type::Body.font(), p.text, wide);
                paint_text(ui.painter(), pos2(x, rect.center().y + 9.0), stem, Type::Caption.font(), p.text_weak, wide);
                if r.clicked() {
                    go = Some(Go::Sprite { stem: stem.clone(), name: s.name.clone() });
                }
            }
        });
        if let Some(go) = go {
            self.go(go, cx);
        }
    }

    /// The atlases as cards.
    pub(super) fn gallery(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect, tiles: &mut Tiles) {
        (self.canvas_hover, self.pointer) = (None, None);
        let inside = area.shrink2(vec2(space::L, space::M));
        ui.scope_builder(UiBuilder::new().max_rect(inside), |ui| {
            self.gallery_head(ui, cx);
            ui.add_space(space::M);
            let Some(game) = self.game.clone() else {
                if self.game_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(Type::Body.weak("Reading the game's atlases"));
                    });
                } else {
                    hint(ui, "The game's atlases appear here once its folder is set in the preferences.");
                }
                return;
            };
            self.gallery.refilter();
            let mut go = None;
            egui::ScrollArea::vertical().id_salt("atlas-gallery").auto_shrink(false).show(ui, |ui| {
                self.open_cards(ui, tiles, &mut go);
                self.game_cards(ui, &game, tiles, &mut go);
                ui.add_space(space::L);
            });
            if let Some(go) = go {
                self.go(go, cx);
            }
        });
    }

    fn gallery_head(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let about = match &self.game {
            Some(g) => format!("{} from the game, already cut into {} sprites", g.list.len(), count(self.gallery.all.len())),
            None => "Pictures that hold many sprites, and the Lua that cuts them up".into(),
        };
        ui.horizontal(|ui| {
            if let Some(s) = self.project.sheet()
                && ui::icon::icon_button(ui, Icon::ChevronLeft, &format!("Back to {}  Esc", s.name)).clicked()
            {
                self.gallery.on = false;
            }
            ui.vertical(|ui| {
                ui.label(Type::Title.text("Packed atlases"));
                ui.label(Type::Body.weak(about));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                if primary_button(ui, Icon::Atlas, "Pack pictures\u{2026}").on_hover_text("Make an atlas and its Lua file from loose pictures").clicked() {
                    self.pack.open = true;
                }
                if icon_text_button(ui, Icon::Folder, "Open files\u{2026}").on_hover_text("A picture, its Lua, or a project  Ctrl+O").clicked() {
                    self.ask(Wants::Open, cx);
                }
            });
        });
    }

    /// The sheets that are open, so none is out of reach behind the others.
    fn open_cards(&mut self, ui: &mut egui::Ui, tiles: &mut Tiles, go: &mut Option<Go>) {
        use data::game::texture::atlas::doc::ImageSource;
        let words = words(&self.gallery.filter);
        let open: Vec<_> = self.project.sheets.iter().filter(|s| matches(&s.name, &words)).collect();
        if open.is_empty() {
            return;
        }
        section_label(ui, "Open");
        cards(ui, open.len(), |ui, i, w| {
            let s = open[i];
            let key = if let ImageSource::Game(stem) = &s.source { texture_key(stem) } else { String::new() };
            let note = if s.edited() { format!("edited, {}", sprites(s.regions().len())) } else { sprites(s.regions().len()) };
            let t = if key.is_empty() { None } else { tiles(&key) };
            let (size, regions) = (s.size, s.regions());
            if card(ui, w, &s.name, &note, false, t, |p, r| outlines(p, r, size, regions.iter().map(|r| s.rect(r)))) {
                *go = Some(Go::Sheet(s.uid));
            }
        });
        ui.add_space(space::M);
    }

    fn game_cards(&mut self, ui: &mut egui::Ui, game: &Arc<GameAtlases>, tiles: &mut Tiles, go: &mut Option<Go>) {
        let words = words(&self.gallery.filter);
        let hits = &self.gallery.hits;
        let list: Vec<usize> = self.gallery.order.iter().copied().filter(|&i| hits[i] > 0 || matches(&game.list[i].stem, &words)).collect();
        section_label(ui, &format!("In the game ({})", list.len()));
        if list.is_empty() {
            if empty_state(ui, Icon::Search, "Nothing has this name", "", Some("Clear the search")) {
                self.gallery.filter.clear();
            }
            return;
        }
        cards(ui, list.len(), |ui, i, w| {
            let a = &game.list[list[i]];
            let found = hits[list[i]];
            let some = !words.is_empty() && found > 0 && found < a.sprites;
            let note = if some { format!("{found} of {}", sprites(a.sprites)) } else { sprites(a.sprites) };
            let seen = ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(w, w)));
            let t = if seen { tiles(&texture_key(&a.stem)) } else { None };
            let cut = || game.regions(&a.stem).map(|r| r.pixel_rect(a.size.0, a.size.1));
            if card(ui, w, &a.stem, &note, some, t, |p, r| outlines(p, r, a.size, cut())) {
                *go = Some(Go::Game(a.stem.clone()));
            }
        });
    }
}

/// `n` cards in rows that fill the width. `add` gets the index and the width of a card.
fn cards(ui: &mut egui::Ui, n: usize, mut add: impl FnMut(&mut egui::Ui, usize, f32)) {
    let wide = ui.available_width() - space::S;
    let cols = (((wide + space::S) / (CARD + space::S)).floor() as usize).max(1);
    let w = ((wide + space::S) / cols as f32 - space::S).floor();
    ui.spacing_mut().item_spacing = Vec2::splat(space::S);
    for first in (0..n).step_by(cols) {
        ui.horizontal(|ui| {
            for i in first..(first + cols).min(n) {
                add(ui, i, w);
            }
        });
    }
}

/// A picture with a name and a note under it. `cuts` draws over the picture under the pointer.
fn card(ui: &mut egui::Ui, w: f32, name: &str, note: &str, strong: bool, t: Option<egui::TextureHandle>, cuts: impl FnOnce(&egui::Painter, Rect)) -> bool {
    const FOOT: f32 = 44.0;
    let p = palette();
    let (rect, r) = ui.allocate_exact_size(vec2(w, w + FOOT), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let hot = r.hovered() || r.has_focus();
    let edge = if hot { p.accent } else { p.hairline };
    ui.painter().rect(rect, radius(), if hot { p.widget_hover } else { p.region }, Stroke::new(1.0, edge), StrokeKind::Inside);
    let cell = Rect::from_min_size(rect.min + Vec2::splat(6.0), Vec2::splat(w - 12.0));
    // The same in every theme, and between the white icons and the black masks.
    ui.painter().rect_filled(cell, 2.0, Color32::from_gray(54));
    match &t {
        Some(t) => {
            let shown = picture(ui.painter(), cell, t, f32::INFINITY);
            if hot {
                cuts(&ui.painter().with_clip_rect(cell), shown);
            }
        }
        None => paint_icon(ui.painter(), Rect::from_center_size(cell.center(), Vec2::splat(20.0)), Icon::Atlas, Color32::from_white_alpha(60)),
    }
    let x = cell.left() + 2.0;
    paint_text(ui.painter(), pos2(x, rect.bottom() - 27.0), name, Type::Strong.font(), p.text, cell.width() - 4.0);
    paint_text(ui.painter(), pos2(x, rect.bottom() - 11.0), note, Type::Caption.font(), if strong { p.accent } else { p.text_weak }, cell.width() - 4.0);
    r.clicked()
}

/// Draws `t` whole inside `cell`, at most `most` times its size, and returns where.
fn picture(paint: &egui::Painter, cell: Rect, t: &egui::TextureHandle, most: f32) -> Rect {
    let size = t.size_vec2();
    let k = (cell.width() / size.x).min(cell.height() / size.y).min(most);
    let r = Rect::from_center_size(cell.center(), size * k);
    paint.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    r
}

/// The crops of an atlas of `size` pixels drawn over its picture at `on`.
fn outlines(paint: &egui::Painter, on: Rect, size: (u32, u32), cuts: impl Iterator<Item = data::game::texture::atlas::PixelRect>) {
    let k = vec2(on.width() / size.0.max(1) as f32, on.height() / size.1.max(1) as f32);
    let line = Stroke::new(1.0, palette().accent.gamma_multiply(0.8));
    for c in cuts {
        let r = Rect::from_min_size(on.min + vec2(c.x as f32, c.y as f32) * k, vec2(c.w as f32, c.h as f32) * k);
        paint.rect_stroke(r, 0.0, line, StrokeKind::Inside);
    }
}

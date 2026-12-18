//! Finding a texture: scopes, search, filters, and the grid or list of tiles. The library
//! shows it across the window, the viewer in a panel.

use super::load::{CompareMode, CompareSource};
use super::parts::{checker, human_bytes, menu_item, two_lines};
use super::prefs::TILE;
use super::{Mode, Textures};
use crate::core::Cx;
use egui::{Align, Align2, Color32, ComboBox, Layout, Popup, PopupCloseBehavior, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use data::game::texture::catalog::Category;
use data::game::texture::channels::Content;
use data::game::texture::items::{AlphaFilter, GroupBy, Item, KindFilter, Marks, Scope, SizeFilter, SortKey};
use ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, paint_icon, primary_button};
use ui::theme::{self, Type, space};
use ui::widgets::{empty_state, paint_text, progress_bar, scroll_body, search_field_id, section_label, segmented, text_row};
use ui::palette;

mod list;

use list::facts;

const GAP: f32 = 4.0;
/// Two lines of caption under a tile.
const LABEL: f32 = 32.0;
const SIDE: f32 = 224.0;
const GROUP: f32 = 30.0;
const HEAD: f32 = 44.0;
const FOOT: f32 = 40.0;
/// Columns of the wide list after the name: heading, width, what it sorts by.
const COLUMNS: [(&str, f32, Option<SortKey>); 6] = [
    ("Size", 104.0, Some(SortKey::Size)),
    ("Format", 124.0, Some(SortKey::Format)),
    ("Mips", 52.0, None),
    ("Category", 156.0, Some(SortKey::Category)),
    ("Pack", 96.0, None),
    ("On disk", 76.0, Some(SortKey::FileSize)),
];

enum Row {
    Group(usize),
    /// A group and the range of its items.
    Items(usize, std::ops::Range<usize>),
}

/// What a click on a tile asks for. Done after the list is drawn.
pub(super) enum Ask {
    Select(usize),
    Open(usize),
    Mark(usize),
    MarkTo(usize),
    Favourite(usize),
    Compare(usize),
    Export(usize),
    Reveal(usize),
    ShowAtlas(usize),
    EditAtlas(usize),
}

fn scope_icon(s: Scope) -> (Icon, &'static str) {
    match s {
        Scope::All => (Icon::Image, "Everything"),
        Scope::Favourites => (Icon::Star, "Favourites"),
        Scope::Recent => (Icon::Clock, "Recent"),
        Scope::Repainted => (Icon::Brush, "Repainted"),
    }
}

const SCOPES: [Scope; 4] = [Scope::All, Scope::Favourites, Scope::Recent, Scope::Repainted];
const KINDS: [(KindFilter, &str); 3] = [(KindFilter::Textures, "Textures"), (KindFilter::Sprites, "Sprites"), (KindFilter::All, "Both")];

impl Textures {
    /// Works out what the list shows, when something it depends on changed.
    fn refilter(&mut self, cx: &Cx) {
        let (Some(items), true) = (&self.items, self.dirty) else { return };
        self.dirty = false;
        let meta = self.thumbs.as_ref().map(|t| &t.meta);
        let none = std::collections::HashMap::new();
        let prefs = &cx.prefs.textures;
        let marks = Marks { favourites: &prefs.favourites, recent: &prefs.recent, repainted: &self.repainted };
        self.groups = self.filter.apply(items, meta.unwrap_or(&none), marks);
        // The counts beside the categories say what choosing one would show.
        let wide = data::game::texture::items::Filter { category: None, group: GroupBy::None, ..self.filter.clone() };
        self.counts = [0; Category::ALL.len()];
        for i in wide.apply(items, meta.unwrap_or(&none), marks).iter().flat_map(|g| &g.items) {
            if let Some(n) = Category::ALL.iter().position(|c| *c == items.items[*i].category) {
                self.counts[n] += 1;
            }
        }
    }

    /// The listed items, in order.
    pub(super) fn listed(&mut self, cx: &Cx) -> Vec<usize> {
        self.refilter(cx);
        self.groups.iter().flat_map(|g| g.items.iter().copied()).collect()
    }

    /// The whole window: filters on the left, tiles, and what is selected at the bottom.
    pub(super) fn library(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let area = ui.max_rect();
        // Too narrow for the list of categories: the viewer's panel has them in a menu.
        if area.width() < SIDE + 320.0 {
            ui.painter().rect_filled(area, 0.0, p.region);
            return self.browse_panel(ui, cx);
        }
        let side = Rect::from_min_size(area.min, vec2(SIDE, area.height()));
        ui.painter().rect_filled(side, 0.0, p.region);
        ui.painter().vline(side.right() - 0.5, side.y_range(), Stroke::new(1.0, p.hairline));
        ui.scope_builder(UiBuilder::new().id_salt("library-side").max_rect(side), |ui| {
            ui.set_clip_rect(side);
            scroll_body(ui, "library-side", |ui| self.side(ui, cx));
        });
        let body = Rect::from_min_max(side.right_top(), area.max);
        let head = Rect::from_min_size(body.min, vec2(body.width(), HEAD));
        ui.painter().rect_filled(body, 0.0, p.window);
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        let inner = head.shrink2(vec2(space::M, 0.0));
        ui.scope_builder(UiBuilder::new().id_salt("library-head").max_rect(inner).layout(Layout::left_to_right(Align::Center)), |ui| {
            self.head(ui, cx);
        });
        let foot = Rect::from_min_max(pos2(body.left(), body.bottom() - FOOT), body.max);
        let list = Rect::from_min_max(pos2(body.left() + space::M, head.bottom()), pos2(body.right() - 2.0, foot.top()));
        ui.scope_builder(UiBuilder::new().id_salt("library-list").max_rect(list), |ui| {
            ui.set_clip_rect(list);
            self.list(ui, cx, true);
        });
        ui.painter().rect_filled(foot, 0.0, p.region);
        ui.painter().hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, p.hairline));
        let inner = foot.shrink2(vec2(space::M, 0.0));
        ui.scope_builder(UiBuilder::new().id_salt("library-foot").max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| {
            self.foot(ui, cx);
        });
    }

    fn scope_count(&self, s: Scope, cx: &Cx) -> usize {
        match s {
            Scope::All => self.items.as_ref().map_or(0, |l| match self.filter.kinds {
                KindFilter::Textures => l.texture_count(),
                KindFilter::Sprites => l.items.len() - l.texture_count(),
                KindFilter::All => l.items.len(),
            }),
            Scope::Favourites => cx.prefs.textures.favourites.len(),
            Scope::Recent => cx.prefs.textures.recent.len(),
            Scope::Repainted => self.repainted.len(),
        }
    }

    fn side(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.spacing_mut().item_spacing.y = 1.0;
        let before = (self.filter.scope, self.filter.category);
        for s in SCOPES {
            let (icon, name) = scope_icon(s);
            let n = self.scope_count(s, cx);
            if text_row(ui, self.filter.scope == s && self.filter.category.is_none(), Some(icon), name, &n.to_string()).clicked() {
                (self.filter.scope, self.filter.category) = (s, None);
            }
        }
        section_label(ui, "Categories");
        for (c, n) in Category::ALL.into_iter().zip(self.counts) {
            let on = self.filter.category == Some(c);
            ui.add_enabled_ui(n > 0 || on, |ui| {
                let r = text_row(ui, on, None, c.label(), &n.to_string());
                if r.clicked() {
                    self.filter.category = (!on).then_some(c);
                }
            });
        }
        self.dirty |= before != (self.filter.scope, self.filter.category);
        section_label(ui, "Narrow down");
        ui.spacing_mut().item_spacing.y = space::XS;
        self.narrow(ui);
    }

    /// Format, size, alpha, content, pack and realm.
    fn narrow(&mut self, ui: &mut egui::Ui) {
        let Some(items) = self.items.clone() else { return };
        let mut changed = false;
        fn pick<T: PartialEq + Clone>(ui: &mut egui::Ui, id: &str, any: &str, value: &mut Option<T>, all: &[(T, String)]) -> bool {
            let shown = value.as_ref().and_then(|v| all.iter().find(|(a, _)| a == v)).map_or(any, |(_, l)| l.as_str());
            let mut changed = false;
            let r = ComboBox::from_id_salt(id).selected_text(shown).width(ui.available_width()).show_ui(ui, |ui| {
                changed |= ui.selectable_value(value, None, any).changed();
                for (v, l) in all {
                    changed |= ui.selectable_value(value, Some(v.clone()), l).changed();
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, id));
            changed
        }
        let same = |v: &[String]| v.iter().map(|f| (f.clone(), f.clone())).collect::<Vec<_>>();
        changed |= pick(ui, "Format", "Any format", &mut self.filter.format, &same(&items.formats));
        let mut size = Some(self.filter.size).filter(|s| *s != SizeFilter::Any);
        let sizes: Vec<_> = SizeFilter::ALL.iter().skip(1).map(|s| (*s, s.label().to_owned())).collect();
        changed |= pick(ui, "Size", "Any size", &mut size, &sizes);
        self.filter.size = size.unwrap_or(SizeFilter::Any);
        let mut alpha = Some(self.filter.alpha).filter(|a| *a != AlphaFilter::Any);
        changed |= pick(ui, "Alpha", "With or without alpha", &mut alpha, &[(AlphaFilter::With, "With alpha".into()), (AlphaFilter::Without, "Opaque".into())]);
        self.filter.alpha = alpha.unwrap_or(AlphaFilter::Any);
        let contents: Vec<_> = [Content::Color, Content::NormalMap, Content::Mask].map(|c| (c, c.label().to_owned())).into();
        changed |= pick(ui, "Content", "Any content", &mut self.filter.content, &contents);
        changed |= pick(ui, "Pack", "Any pack", &mut self.filter.pack, &same(&items.packs));
        if items.realms.is_empty() {
            let what = if self.uses.is_some() { "Realm: reading levels" } else { "Realm: not known" };
            ui.add_enabled_ui(false, |ui| ComboBox::from_id_salt("Realm").selected_text(what).width(ui.available_width()).show_ui(ui, |_| {}));
        } else {
            let realms: Vec<_> = items.realms.iter().map(|r| (*r, (*r).to_owned())).collect();
            changed |= pick(ui, "Realm", "Any realm", &mut self.filter.realm, &realms);
        }
        let needs_pixels = self.filter.alpha != AlphaFilter::Any || self.filter.content.is_some();
        if let Some(t) = &mut self.thumbs {
            t.survey(needs_pixels);
            if let Some((done, all)) = t.surveying() {
                ui.add_space(space::XS);
                progress_bar(ui, ui.available_width(), Some(done as f32 / all.max(1) as f32));
                ui.label(Type::Caption.weak(format!("Looking at the pixels: {done} of {all}")));
            }
        }
        if self.filter.active_count() > 0 {
            ui.add_space(space::XS);
            if icon_text_button(ui, Icon::Close, "Clear filters").clicked() {
                self.filter.clear_advanced();
                changed = true;
            }
        }
        self.dirty |= changed;
    }

    fn search(&mut self, ui: &mut egui::Ui, width: f32) {
        let id = egui::Id::unique("textures-search");
        self.dirty |= search_field_id(ui, &mut self.filter.text, "Search names, formats, outfits", Some(id), width);
        if std::mem::take(&mut self.focus_search) {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    fn sorting(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(format!("Sort: {}", self.filter.sort.label()), |ui| {
            ui.set_min_width(180.0);
            for s in SortKey::ALL {
                if menu_item(ui, self.filter.sort == s, s.label()) {
                    self.filter.sort = s;
                    self.dirty = true;
                }
            }
            ui.separator();
            if menu_item(ui, self.filter.descending, "Largest or last first") {
                self.filter.descending = !self.filter.descending;
                self.dirty = true;
            }
        });
        let label = if self.filter.group == GroupBy::None { "Group".to_owned() } else { format!("Group: {}", self.filter.group.label()) };
        ui.menu_button(label, |ui| {
            ui.set_min_width(160.0);
            for g in GroupBy::ALL {
                if menu_item(ui, self.filter.group == g, g.label()) {
                    self.filter.group = g;
                    self.dirty = true;
                }
            }
        });
    }

    fn layout_buttons(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = &mut cx.prefs.textures;
        if icon_toggle(ui, p.list, Icon::List, "List").clicked() {
            (p.list, self.reveal) = (true, true);
        }
        if icon_toggle(ui, !p.list, Icon::Grid, "Tiles. Ctrl and the wheel change their size").clicked() {
            (p.list, self.reveal) = (false, true);
        }
    }

    /// Search, kind, sorting and layout over the tiles.
    fn head(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        ui.spacing_mut().item_spacing.x = space::S;
        let width = (ui.available_width() * 0.3).clamp(180.0, 360.0);
        self.search(ui, width);
        ui.add_enabled_ui(self.filter.scope == Scope::All, |ui| {
            self.dirty |= segmented(ui, &mut self.filter.kinds, &KINDS);
        });
        self.sorting(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            self.layout_buttons(ui, cx);
            if !cx.prefs.textures.list && ui.available_width() > 110.0 {
                ui.add_space(space::XS);
                ui.spacing_mut().slider_width = 96.0;
                ui.add(egui::Slider::new(&mut cx.prefs.textures.tile, TILE).show_value(false)).on_hover_text("Tile size");
            }
        });
    }

    /// What is selected or marked, and what to do with it. Right to left.
    fn foot(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        ui.spacing_mut().item_spacing.x = space::S;
        if !self.marked.is_empty() {
            if primary_button(ui, Icon::Export, "Export marked\u{2026}").clicked() {
                self.ask_batch(super::output::BatchScope::Marked);
            }
            if ui.button("Clear marks").on_hover_text("Esc").clicked() {
                self.marked.clear();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(Type::Strong.text(format!("{} marked", self.marked.len())));
                ui.add(egui::Label::new(Type::Caption.weak("Ctrl-click marks one, Shift-click up to here")).truncate());
            });
            return;
        }
        let Some((i, items)) = self.selected.zip(self.items.clone()) else {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let n: usize = self.groups.iter().map(|g| g.items.len()).sum();
                ui.label(Type::Body.weak(format!("{n} shown. Select one to see what it is, double-click to open it.")));
            });
            return;
        };
        let it = &items.items[i];
        if primary_button(ui, Icon::Open, "Open").on_hover_text("Enter").clicked() {
            self.open(i, cx);
        }
        if icon_text_button(ui, Icon::Export, "Export").on_hover_text("Save a PNG in the export folder  Ctrl+E").clicked() {
            self.export_item(i, cx);
        }
        let fav = cx.prefs.textures.is_favourite(&it.key);
        let (icon, tip) = if fav { (Icon::StarFilled, "Remove from favourites  Ctrl+D") } else { (Icon::Star, "Add to favourites  Ctrl+D") };
        if icon_button(ui, icon, tip).clicked() {
            self.toggle_favourite(i, cx);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let rect = ui.available_rect_before_wrap();
            let name = paint_text(ui.painter(), rect.left_center(), &it.name, Type::Strong.font(), p.text, rect.width() * 0.6);
            let x = name.right() + space::M;
            paint_text(ui.painter(), pos2(x, rect.center().y), &facts(it), Type::Caption.font(), p.text_weak, rect.right() - x);
        });
    }

    /// The same list in the viewer's left panel.
    pub(super) fn browse_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let full = ui.max_rect();
        let inner = full.shrink2(vec2(space::S, space::S));
        let mut list_top = inner.top();
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = vec2(space::XS, space::XS);
            self.search(ui, ui.available_width());
            ui.horizontal(|ui| {
                let (icon_w, gap) = (24.0, ui.spacing().item_spacing.x);
                let w = (ui.available_width() - icon_w - 2.0 * gap) * 0.5;
                let before = (self.filter.scope, self.filter.category);
                let names = SCOPES.map(|s| format!("{}  ({})", scope_icon(s).1, self.scope_count(s, cx)));
                ComboBox::from_id_salt("scope").selected_text(scope_icon(self.filter.scope).1).width(w).show_ui(ui, |ui| {
                    for (s, name) in SCOPES.into_iter().zip(names) {
                        ui.selectable_value(&mut self.filter.scope, s, name);
                    }
                });
                let label = self.filter.category.map_or("All categories", Category::label);
                ComboBox::from_id_salt("category").selected_text(label).width(w).truncate().show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter.category, None, "All categories");
                    for (c, n) in Category::ALL.into_iter().zip(self.counts).filter(|(_, n)| *n > 0) {
                        ui.selectable_value(&mut self.filter.category, Some(c), format!("{}  ({n})", c.label()));
                    }
                });
                self.dirty |= before != (self.filter.scope, self.filter.category);
                let n = self.filter.active_count();
                let tip = if n > 0 { format!("{n} more filters on") } else { "More filters: format, size, alpha, content, pack, realm".into() };
                let r = icon_toggle(ui, n > 0, Icon::Filter, &tip);
                Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.set_width(200.0);
                    ui.spacing_mut().item_spacing.y = space::XS;
                    self.narrow(ui);
                });
            });
            ui.horizontal(|ui| {
                ui.add_enabled_ui(self.filter.scope == Scope::All, |ui| {
                    self.dirty |= segmented(ui, &mut self.filter.kinds, &KINDS);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.layout_buttons(ui, cx));
            });
            list_top = ui.min_rect().bottom() + space::S;
        });
        let list = Rect::from_min_max(pos2(inner.left(), list_top), pos2(full.right() - 2.0, full.bottom()));
        ui.scope_builder(UiBuilder::new().id_salt("browse-list").max_rect(list), |ui| {
            ui.set_clip_rect(list.intersect(ui.clip_rect()));
            self.list(ui, cx, false);
        });
    }

    fn nothing(&mut self, ui: &mut egui::Ui) {
        let filtered = !self.filter.text.is_empty() || self.filter.category.is_some() || self.filter.active_count() > 0;
        if filtered {
            if empty_state(ui, Icon::Search, "Nothing matches", "No texture has these words and filters.", Some("Show everything")) {
                self.filter.text.clear();
                self.filter.category = None;
                self.filter.clear_advanced();
                self.dirty = true;
            }
            return;
        }
        let (icon, title, body) = match self.filter.scope {
            Scope::Favourites => (Icon::Star, "No favourites yet", "Star a texture and it stays here."),
            Scope::Recent => (Icon::Clock, "Nothing opened yet", "Textures you look at appear here."),
            Scope::Repainted => (Icon::Brush, "Nothing repainted", "Open a texture a kid wears and choose Repaint to give it your own picture. It shows up here."),
            Scope::All => (Icon::Image, "No textures", "This install holds no textures the app can read."),
        };
        empty_state(ui, icon, title, body, None);
    }
}

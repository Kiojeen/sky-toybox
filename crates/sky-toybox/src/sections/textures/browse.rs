//! Finding a texture: scopes, search, filters, and the grid or list of tiles. The library
//! shows it across the window, the viewer in a panel.

use super::load::{CompareMode, CompareSource};
use super::parts::{checker, human_bytes, menu_item, two_lines};
use super::prefs::TILE;
use super::{Mode, Textures};
use crate::core::Cx;
use egui::{Align, Align2, Color32, ComboBox, Layout, Popup, PopupCloseBehavior, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use sky_data::game::texture::catalog::Category;
use sky_data::game::texture::channels::Content;
use sky_data::game::texture::items::{AlphaFilter, GroupBy, Item, KindFilter, Marks, Scope, SizeFilter, SortKey};
use sky_ui::icon::{Icon, icon_button, icon_text_button, icon_toggle, paint_icon, primary_button};
use sky_ui::theme::{self, Type, space};
use sky_ui::widgets::{empty_state, paint_text, progress_bar, scroll_body, search_field_id, section_label, segmented, text_row};
use sky_ui::palette;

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
        let wide = sky_data::game::texture::items::Filter { category: None, group: GroupBy::None, ..self.filter.clone() };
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

    /// The tiles or rows. Only those on screen are laid out and asked for.
    fn list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, wide: bool) {
        self.refilter(cx);
        let Some(items) = self.items.clone() else { return };
        if self.groups.iter().all(|g| g.items.is_empty()) {
            self.nothing(ui);
            return;
        }
        let as_list = cx.prefs.textures.list;
        let avail = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(60.0);
        let (cols, cell) = if as_list {
            (1, vec2(avail, if wide { 36.0 } else { 40.0 }))
        } else {
            let least = if wide { cx.prefs.textures.tile } else { cx.prefs.textures.tile.min(132.0) };
            let cols = ((avail + GAP) / (least + GAP)).floor().max(1.0);
            let w = ((avail - GAP * (cols - 1.0)) / cols).floor();
            (cols as usize, vec2(w, w + LABEL - 6.0))
        };
        self.columns = cols;
        if as_list && wide {
            self.column_heads(ui, avail);
        }
        let gap = if as_list { 0.0 } else { GAP };
        let mut rows = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            if !group.title.is_empty() {
                rows.push(Row::Group(g));
            }
            let n = group.items.len();
            rows.extend((0..n.div_ceil(cols)).map(|r| Row::Items(g, r * cols..((r + 1) * cols).min(n))));
        }
        let tall = |r: &Row| if matches!(r, Row::Group(_)) { GROUP } else { cell.y + gap };
        let total: f32 = rows.iter().map(tall).sum::<f32>() + space::S;

        let mut scroll = egui::ScrollArea::vertical().id_salt(("texture-list", wide)).auto_shrink(false);
        if std::mem::take(&mut self.reveal)
            && let Some(sel) = self.selected
        {
            let mut y = 0.0;
            for r in &rows {
                if let Row::Items(g, range) = r
                    && self.groups[*g].items[range.clone()].contains(&sel)
                {
                    let (top, high) = (self.scrolled[usize::from(wide)], ui.available_height());
                    if y < top + GROUP {
                        scroll = scroll.vertical_scroll_offset((y - GROUP).max(0.0));
                    } else if y + cell.y > top + high {
                        scroll = scroll.vertical_scroll_offset(y + cell.y + space::S - high);
                    }
                    break;
                }
                y += tall(r);
            }
        }
        if !as_list && ui.rect_contains_pointer(ui.max_rect()) {
            let (cmd, zoom) = ui.input(|i| (i.modifiers.command, i.zoom_delta()));
            if cmd && (zoom - 1.0).abs() > 1e-4 {
                let t = &mut cx.prefs.textures.tile;
                *t = (*t * zoom).clamp(*TILE.start(), *TILE.end());
            }
        }
        let mut ask = None;
        let out = scroll.show_viewport(ui, |ui, view| {
            ui.set_height(total);
            ui.set_width(avail);
            let origin = ui.min_rect().min;
            let mut y = 0.0;
            for r in &rows {
                let h = tall(r);
                if y + h < view.min.y || y > view.max.y {
                    y += h;
                    continue;
                }
                match r {
                    Row::Group(g) => {
                        let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(avail, GROUP));
                        let (title, n) = (&self.groups[*g].title, self.groups[*g].items.len());
                        group_head(ui, rect, title, n);
                    }
                    Row::Items(g, range) => {
                        for (c, at) in range.clone().enumerate() {
                            let i = self.groups[*g].items[at];
                            let rect = Rect::from_min_size(origin + vec2(c as f32 * (cell.x + gap), y), cell);
                            let a = if as_list { self.row(ui, cx, rect, i, &items.items[i], wide) } else { self.tile(ui, cx, rect, i, &items.items[i]) };
                            ask = a.or(ask.take());
                        }
                    }
                }
                y += h;
            }
        });
        self.scrolled[usize::from(wide)] = out.state.clamped_offset().y;
        if let Some(a) = ask {
            self.answer(a, cx);
        }
    }

    fn column_heads(&mut self, ui: &mut egui::Ui, width: f32) {
        let p = palette();
        let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        let mut x = rect.right() - columns_width(width);
        let mut head = |ui: &mut egui::Ui, cell: Rect, text: &str, key: Option<SortKey>| {
            let on = key == Some(self.filter.sort);
            let r = ui.interact(cell, ui.scope_id().with(("sort", text)), if key.is_some() { Sense::click() } else { Sense::hover() });
            let ink = if on || r.hovered() && key.is_some() { p.text } else { p.text_weak };
            let t = paint_text(ui.painter(), cell.left_center(), text, Type::Caption.font(), ink, cell.width() - 14.0);
            if on {
                let icon = if self.filter.descending { Icon::ChevronDown } else { Icon::ChevronUp };
                paint_icon(ui.painter(), Rect::from_center_size(pos2(t.right() + 9.0, cell.center().y), vec2(10.0, 10.0)), icon, p.text_weak);
            }
            if let Some(key) = key
                && r.on_hover_text("Sort by this").clicked()
            {
                self.filter.descending = on && !self.filter.descending;
                self.filter.sort = key;
                self.dirty = true;
            }
        };
        head(ui, Rect::from_min_max(rect.min + vec2(44.0, 0.0), pos2(x, rect.bottom())), "Name", Some(SortKey::Name));
        for (text, w, key) in shown_columns(width) {
            head(ui, Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height())), text, key);
            x += w;
        }
    }

    fn respond(&self, ui: &egui::Ui, cx: &Cx, rect: Rect, i: usize, it: &Item) -> (egui::Response, Option<Ask>) {
        let r = ui.interact(rect, ui.scope_id().with(("texture", i)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, self.selected == Some(i), &it.name));
        let keys = ui.input(|i| i.modifiers);
        let mut ask = None;
        if r.double_clicked() {
            ask = Some(Ask::Open(i));
        } else if r.clicked() {
            ask = Some(if keys.command {
                Ask::Mark(i)
            } else if keys.shift {
                Ask::MarkTo(i)
            } else {
                Ask::Select(i)
            });
        }
        let has_sprites = self.items.as_ref().is_some_and(|l| it.is_sprite() || l.catalog.entries[it.entry].sprite_count > 0);
        r.context_menu(|ui| {
            ui.set_min_width(210.0);
            let fav = cx.prefs.textures.is_favourite(&it.key);
            let marked = self.marked.contains(&i);
            let mut entry = |ui: &mut egui::Ui, text: &str, a: Ask| {
                if menu_item(ui, false, text) {
                    ask = Some(a);
                }
            };
            entry(ui, "Open", Ask::Open(i));
            if self.selected.is_some_and(|s| s != i) {
                entry(ui, "Compare with the open one", Ask::Compare(i));
            }
            entry(ui, if fav { "Remove from favourites" } else { "Add to favourites" }, Ask::Favourite(i));
            entry(ui, if marked { "Remove the mark" } else { "Mark for export" }, Ask::Mark(i));
            ui.separator();
            entry(ui, "Export as PNG", Ask::Export(i));
            if it.is_sprite() {
                entry(ui, "Show on its atlas", Ask::ShowAtlas(i));
            }
            if has_sprites {
                entry(ui, "Open in the atlas editor", Ask::EditAtlas(i));
            }
            entry(ui, "Show the game's file", Ask::Reveal(i));
            if menu_item(ui, false, "Copy the name") {
                ui.ctx().copy_text(it.name.clone());
            }
        });
        (r, ask)
    }

    /// The picture, fitted into `area`, over a checker where it has alpha.
    fn picture(&mut self, ui: &egui::Ui, paint: &egui::Painter, area: Rect, i: usize, key: &str) {
        let p = palette();
        let Some(thumbs) = &mut self.thumbs else { return };
        let Some(t) = thumbs.get(i).cloned() else {
            if thumbs.failed(i) {
                paint_icon(paint, Rect::from_center_size(area.center(), vec2(18.0, 18.0)), Icon::Warning, p.text_weak);
            }
            return;
        };
        let size = t.size_vec2();
        let k = (area.width() / size.x).min(area.height() / size.y);
        // Small icons are not blown up past twice their size.
        let r = Rect::from_center_size(area.center(), size * k.min(2.0));
        if thumbs.meta.get(key).is_some_and(|m| m.has_alpha) {
            checker(ui.ctx(), paint, r);
        }
        paint.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    fn star(&self, ui: &egui::Ui, cx: &Cx, at: egui::Pos2, hot: bool, i: usize, key: &str) -> Option<Ask> {
        let fav = cx.prefs.textures.is_favourite(key);
        if !fav && !hot {
            return None;
        }
        let p = palette();
        let rect = Rect::from_center_size(at, vec2(20.0, 20.0));
        let r = ui.interact(rect, ui.scope_id().with(("star", i)), Sense::click());
        let ink = if fav { p.accent } else if r.hovered() { p.text } else { p.text_weak };
        ui.painter().circle_filled(at, 9.0, p.window.gamma_multiply(0.6));
        paint_icon(ui.painter(), rect.shrink(4.0), if fav { Icon::StarFilled } else { Icon::Star }, ink);
        r.on_hover_text(if fav { "Remove from favourites" } else { "Add to favourites" }).clicked().then_some(Ask::Favourite(i))
    }

    fn tile(&mut self, ui: &mut egui::Ui, cx: &Cx, rect: Rect, i: usize, it: &Item) -> Option<Ask> {
        let p = palette();
        let (r, ask) = self.respond(ui, cx, rect, i, it);
        let (on, marked) = (self.selected == Some(i), self.marked.contains(&i));
        let hot = ui.rect_contains_pointer(rect);
        let paint = ui.painter_at(rect);
        let fill = if on || marked { p.select_bg } else if hot { p.widget_hover } else { p.widget };
        paint.rect_filled(rect, theme::RADIUS, fill);
        let art = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height() - LABEL)).shrink2(vec2(6.0, 0.0));
        let art = Rect::from_min_max(art.min + vec2(0.0, 6.0), art.max);
        self.picture(ui, &paint, art, i, &it.key);
        let label = Rect::from_min_max(pos2(rect.left() + 5.0, art.bottom() + 1.0), rect.max - vec2(5.0, 1.0));
        two_lines(&paint, label, &it.name, if on { p.text } else { p.text.gamma_multiply(0.86) });
        let mark = |at: egui::Pos2, icon: Icon, fill: Color32, ink: Color32| {
            paint.circle_filled(at, 9.0, fill);
            paint_icon(&paint, Rect::from_center_size(at, vec2(11.0, 11.0)), icon, ink);
        };
        if marked {
            mark(rect.left_top() + vec2(13.0, 13.0), Icon::Check, p.accent, p.on_accent());
        } else if self.repainted.contains(&it.key) {
            mark(rect.left_top() + vec2(13.0, 13.0), Icon::Brush, p.accent, p.on_accent());
        }
        if on || r.has_focus() {
            let edge = if r.has_focus() { p.focus } else { p.accent };
            paint.rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, edge), egui::StrokeKind::Inside);
        }
        let star = self.star(ui, cx, rect.right_top() + vec2(-13.0, 13.0), hot, i, &it.key);
        r.on_hover_ui(|ui| {
            ui.label(Type::Strong.text(&it.name));
            ui.label(Type::Caption.weak(facts(it)));
        });
        star.or(ask)
    }

    fn row(&mut self, ui: &mut egui::Ui, cx: &Cx, rect: Rect, i: usize, it: &Item, wide: bool) -> Option<Ask> {
        let p = palette();
        let (r, ask) = self.respond(ui, cx, rect, i, it);
        let (on, marked) = (self.selected == Some(i), self.marked.contains(&i));
        let hot = ui.rect_contains_pointer(rect);
        let fill = if on {
            p.select_bg
        } else if marked {
            p.select_bg.gamma_multiply(0.6)
        } else if hot {
            p.widget
        } else {
            Color32::TRANSPARENT
        };
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 3.0, fill);
        let side = rect.height() - 4.0;
        let art = Rect::from_min_size(rect.min + vec2(4.0, 2.0), vec2(side, side));
        self.picture(ui, &paint, art, i, &it.key);
        let x = art.right() + space::S;
        let mut end = rect.right() - 28.0;
        if self.repainted.contains(&it.key) {
            paint_icon(&paint, Rect::from_center_size(pos2(end - 6.0, rect.center().y), vec2(13.0, 13.0)), Icon::Brush, p.accent);
            end -= 20.0;
        }
        if wide {
            let first = rect.right() - columns_width(rect.width());
            let name_end = if first < rect.right() { first - space::M } else { end };
            paint_text(&paint, pos2(x, rect.center().y), &it.name, Type::Body.font(), p.text, name_end - x);
            let mut at = first;
            for (text, w, _) in shown_columns(rect.width()) {
                let value = match text {
                    "Size" => format!("{} \u{d7} {}", it.width, it.height),
                    "Format" => it.format.clone(),
                    "Mips" => it.mips.to_string(),
                    "Category" => it.category.label().into(),
                    "Pack" => it.pack.clone(),
                    _ if it.is_sprite() => "in atlas".into(),
                    _ => human_bytes(it.file_size),
                };
                paint_text(&paint, pos2(at, rect.center().y), &value, Type::Caption.font(), p.text_weak, w - space::S);
                at += w;
            }
        } else {
            paint_text(&paint, pos2(x, rect.top() + 13.0), &it.name, Type::Body.font(), p.text, end - x);
            let sub = format!("{} \u{d7} {}  {}", it.width, it.height, it.format);
            paint_text(&paint, pos2(x, rect.bottom() - 11.0), &sub, Type::Caption.font(), p.text_weak, end - x);
        }
        if r.has_focus() {
            paint.rect_stroke(rect, 3.0, Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        self.star(ui, cx, pos2(rect.right() - 14.0, rect.center().y), hot, i, &it.key).or(ask)
    }

    pub(super) fn toggle_favourite(&mut self, i: usize, cx: &mut Cx) {
        if let Some(items) = &self.items {
            cx.prefs.textures.toggle_favourite(&items.items[i].key);
            self.dirty |= self.filter.scope == Scope::Favourites;
        }
    }

    pub(super) fn answer(&mut self, a: Ask, cx: &mut Cx) {
        match a {
            Ask::Select(i) => {
                self.marked.clear();
                self.select(i, cx);
            }
            Ask::Open(i) => self.open(i, cx),
            Ask::Mark(i) => {
                if let Some(at) = self.marked.iter().position(|&m| m == i) {
                    self.marked.remove(at);
                    return;
                }
                // The one already selected belongs to what is being marked.
                if let Some(s) = self.selected.filter(|&s| s != i && self.marked.is_empty()) {
                    self.marked.push(s);
                }
                self.marked.push(i);
            }
            Ask::MarkTo(i) => {
                let order = self.listed(cx);
                let at = |x: usize| order.iter().position(|&o| o == x);
                let from = self.selected.and_then(at).unwrap_or(0);
                if let Some(to) = at(i) {
                    self.marked = order[from.min(to)..=from.max(to)].to_vec();
                }
            }
            Ask::Favourite(i) => self.toggle_favourite(i, cx),
            Ask::Compare(i) => {
                let mode = if self.view.compare == CompareMode::Off { CompareMode::SideBySide } else { self.view.compare };
                self.set_mode(Mode::Viewer, cx);
                self.set_compare(mode, CompareSource::Item(i));
            }
            Ask::Export(i) => self.export_item(i, cx),
            Ask::Reveal(i) => {
                if let Some(l) = &self.items {
                    cx.act(crate::core::Action::Reveal(l.catalog.entries[l.items[i].entry].path.clone()));
                }
            }
            Ask::EditAtlas(i) => self.edit_atlas(i, cx),
            Ask::ShowAtlas(i) => {
                if let Some(t) = self.items.as_ref().and_then(|l| l.texture_item(l.items[i].entry)) {
                    self.open(t, cx);
                    self.view.outlines = true;
                }
            }
        }
    }

    /// Moves the selection: by one, or by a row of tiles.
    pub(super) fn step(&mut self, right: i32, down: i32, cx: &mut Cx) {
        self.refilter(cx);
        let order = self.listed(cx);
        let Some(last) = order.len().checked_sub(1) else { return };
        let now = self.selected.and_then(|s| order.iter().position(|&i| i == s));
        let next = match now {
            None => 0,
            Some(at) if right != 0 => at.saturating_add_signed(right as isize).min(last),
            Some(at) => self.row_step(at, down).min(last),
        };
        self.select(order[next], cx);
        self.reveal = true;
    }

    /// The position one row of tiles up or down from `at`, in the same column if there is one.
    fn row_step(&self, at: usize, down: i32) -> usize {
        let cols = self.columns.max(1);
        let mut rows = Vec::new();
        let mut start = 0;
        for g in &self.groups {
            for r in 0..g.items.len().div_ceil(cols) {
                rows.push(start + r * cols..start + ((r + 1) * cols).min(g.items.len()));
            }
            start += g.items.len();
        }
        let Some(row) = rows.iter().position(|r| r.contains(&at)) else { return at };
        let to = row.saturating_add_signed(down as isize).min(rows.len() - 1);
        if to == row {
            return at;
        }
        (rows[to].start + (at - rows[row].start)).min(rows[to].end - 1)
    }
}

/// The columns there is room for beside a name of at least 220 points.
fn shown_columns(width: f32) -> impl Iterator<Item = (&'static str, f32, Option<SortKey>)> {
    let mut room = width - 264.0 - 28.0;
    COLUMNS.into_iter().take_while(move |(_, w, _)| {
        room -= w;
        room >= 0.0
    })
}

/// From the first column to the right edge, with space for the star.
fn columns_width(width: f32) -> f32 {
    shown_columns(width).map(|c| c.1).sum::<f32>() + 28.0
}

fn facts(it: &Item) -> String {
    let what = if it.is_sprite() { "Sprite, " } else { "" };
    format!("{what}{} \u{d7} {}, {}, {}", it.width, it.height, it.format, it.category.label())
}

fn group_head(ui: &egui::Ui, rect: Rect, title: &str, n: usize) {
    let p = palette();
    let at = pos2(rect.left(), rect.center().y + 2.0);
    let t = paint_text(ui.painter(), at, title, Type::Strong.font(), p.text, rect.width() - 60.0);
    let c = ui.painter().text(pos2(t.right() + space::S, at.y), Align2::LEFT_CENTER, n.to_string(), Type::Caption.font(), p.text_weak);
    ui.painter().hline(c.right() + space::S..=rect.right(), at.y + 1.0, Stroke::new(1.0, p.hairline));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_leave_room_for_the_name() {
        assert_eq!(shown_columns(300.0).count(), 0);
        assert_eq!(shown_columns(1200.0).count(), COLUMNS.len());
        for w in [400.0, 700.0, 900.0, 1600.0] {
            assert!(w - columns_width(w) >= 260.0, "{w}");
        }
    }
}

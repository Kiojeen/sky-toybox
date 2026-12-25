//! The tiles or rows of the library: which are laid out, what each one answers to, and moving between them.

use super::*;

impl Textures {
    /// The tiles or rows. Only those on screen are laid out and asked for.
    pub(super) fn list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, wide: bool) {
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
    pub(super) fn picture(&mut self, ui: &egui::Ui, paint: &egui::Painter, area: Rect, i: usize, key: &str) {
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

    pub(super) fn tile(&mut self, ui: &mut egui::Ui, cx: &Cx, rect: Rect, i: usize, it: &Item) -> Option<Ask> {
        let p = palette();
        let (r, ask) = self.respond(ui, cx, rect, i, it);
        let (on, marked) = (self.selected == Some(i), self.marked.contains(&i));
        let hot = ui.rect_contains_pointer(rect);
        let paint = ui.painter_at(rect);
        let fill = if on || marked { p.select_bg } else if hot { p.widget_hover } else { p.widget };
        paint.rect_filled(rect, theme::radius(), fill);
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
            paint.rect_stroke(rect, theme::radius(), Stroke::new(1.5, edge), egui::StrokeKind::Inside);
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

    pub(in super::super) fn toggle_favourite(&mut self, i: usize, cx: &mut Cx) {
        if let Some(items) = &self.items {
            cx.prefs.textures.toggle_favourite(&items.items[i].key);
            self.dirty |= self.filter.scope == Scope::Favourites;
        }
    }

    pub(in super::super) fn answer(&mut self, a: Ask, cx: &mut Cx) {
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
    pub(in super::super) fn step(&mut self, right: i32, down: i32, cx: &mut Cx) {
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

pub(super) fn facts(it: &Item) -> String {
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

//! The game's sounds: searched, filtered and sorted, by realm and bank or in one run. Any section
//! can show it; picking and dragging are left to whoever does.

use super::names::{Names, category_name};
use super::{length, time};
use crate::core::Cx;
use crate::stage::place::Dragged;
use egui::{Align2, Key, Modifiers, Rect, pos2, vec2};
use audio::bank::{AudioIndex, Category};
use ui::icon::{Icon, icon_toggle, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{count, empty_state, paint_text, row, search_field_id, segmented};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// By realm and bank, as the game keeps them.
    #[default]
    Bank,
    Name,
    Longest,
    Shortest,
}

impl Sort {
    const ALL: [Sort; 4] = [Self::Bank, Self::Name, Self::Longest, Self::Shortest];

    fn label(self) -> &'static str {
        match self {
            Self::Bank => "By realm and bank",
            Self::Name => "By name",
            Self::Longest => "Longest first",
            Self::Shortest => "Shortest first",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    #[default]
    Any,
    Short,
    Medium,
    Long,
}

impl Span {
    const ALL: [Span; 4] = [Self::Any, Self::Short, Self::Medium, Self::Long];

    fn label(self) -> &'static str {
        match self {
            Self::Any => "Any length",
            Self::Short => "Under 2 seconds",
            Self::Medium => "2 to 20 seconds",
            Self::Long => "Over 20 seconds",
        }
    }

    fn holds(self, secs: f64) -> bool {
        match self {
            Self::Any => true,
            Self::Short => secs < 2.0,
            Self::Medium => (2.0..=20.0).contains(&secs),
            Self::Long => secs > 20.0,
        }
    }
}

/// What the user wants done with a sound of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// Clicked, or reached with the arrow keys.
    Pick(usize),
    Play(usize),
    ExportMarked,
    ExportBank(usize),
    ToFilm(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Realm(&'static str),
    Bank(usize, usize),
    Sound(usize),
}

/// What the lines were made from.
#[derive(Clone, PartialEq, Default)]
struct Made {
    /// Where the names are, which changes when they do.
    names: usize,
    text: String,
    kind: Option<Category>,
    span: Span,
    sort: Sort,
    stars: Option<BTreeSet<String>>,
    playable: bool,
    opened: usize,
}

#[derive(Default)]
pub struct List {
    pub text: String,
    kind: Option<Category>,
    stars: bool,
    pub span: Span,
    pub sort: Sort,
    /// Leave out what cannot be decoded.
    playable: bool,
    /// Realms and banks that are folded open.
    open_realms: BTreeSet<&'static str>,
    open_banks: BTreeSet<usize>,
    /// Counts foldings.
    opened: usize,
    lines: Vec<Line>,
    made: Made,
    /// Sounds that pass, in the order shown. Folded ones are in it too.
    found: Vec<usize>,
    /// Several sounds picked with Ctrl or Shift.
    pub marked: BTreeSet<usize>,
    /// Where a Shift-click counts from.
    from: Option<usize>,
    /// Scroll to this sound on the next frame.
    reveal: Option<usize>,
}

impl List {
    /// Every sound that passes the search and filters.
    pub fn found(&self) -> &[usize] {
        &self.found
    }

    /// Opens the first realm of a fresh list, so there is something to pick from.
    pub fn first(&mut self, names: &Names) {
        if self.open_realms.is_empty() && let Some(b) = names.banks.iter().find(|b| !b.sounds.is_empty()) {
            self.open_realms.insert(b.realm);
            self.opened += 1;
        }
    }

    /// Unfolds and scrolls to sound `i`, dropping a search or filter that hides it.
    pub fn reveal(&mut self, index: &AudioIndex, names: &Names, i: usize) {
        if !self.made.text.is_empty() || !self.text.is_empty() || !self.found.contains(&i) {
            self.text.clear();
            (self.kind, self.stars, self.span, self.playable) = (None, false, Span::Any, false);
        }
        let g = index.sounds[i].group;
        self.open_realms.insert(names.banks[g].realm);
        self.open_banks.insert(g);
        self.opened += 1;
        self.reveal = Some(i);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, index: &AudioIndex, names: &Names, now: Option<usize>) -> Option<Ask> {
        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 4 }).show(ui, |ui| self.filters(ui));
        let changed = self.refresh(cx, index, names);
        let foot = ui::icon::icon_side(ui.ctx()) + 2.0;
        let mut ask = None;
        let body = Rect::from_min_max(ui.cursor().min, pos2(ui.max_rect().right(), ui.max_rect().bottom() - foot));
        let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("sounds").max_rect(body));
        inner.set_clip_rect(body.intersect(ui.clip_rect()));
        if self.found.is_empty() {
            self.nothing(&mut inner, names);
        } else {
            ask = self.rows(&mut inner, cx, index, names, now, changed);
        }
        let line = Rect::from_min_max(pos2(body.left(), body.bottom()), ui.max_rect().max);
        self.foot(ui, line, cx, names);
        ask.or_else(|| self.keys(ui, now))
    }

    fn filters(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let w = ui.available_width() - 2.0 * (ui::icon::icon_side(ui.ctx()) + space::XS) - space::XS;
            ui.spacing_mut().item_spacing.x = space::XS;
            search_field_id(ui, &mut self.text, "Search sounds, emotes, spirits", Some(search_id()), w);
            ui.add_space(space::XS);
            if icon_toggle(ui, self.stars, Icon::Star, "Only favourites").clicked() {
                self.stars = !self.stars;
            }
            let on = self.span != Span::Any || self.playable || self.sort != Sort::Bank;
            let b = icon_toggle(ui, on, Icon::Filter, "Length and order");
            egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.set_min_width(180.0);
                for s in Span::ALL {
                    ui.radio_value(&mut self.span, s, s.label());
                }
                ui.separator();
                for s in Sort::ALL {
                    ui.radio_value(&mut self.sort, s, s.label());
                }
                ui.separator();
                ui.checkbox(&mut self.playable, "Leave out unplayable sounds");
            });
        });
        ui.add_space(2.0);
        segmented(
            ui,
            &mut self.kind,
            &[(None, "All"), (Some(Category::Music), "Music"), (Some(Category::Ambience), "Ambience"), (Some(Category::Sfx), "Effects")],
        );
    }

    /// Works out the lines again when something they depend on has changed, and says whether.
    fn refresh(&mut self, cx: &Cx, index: &AudioIndex, names: &Names) -> bool {
        let made = Made {
            names: std::ptr::from_ref(names) as usize,
            text: self.text.trim().to_lowercase(),
            kind: self.kind,
            span: self.span,
            sort: self.sort,
            stars: self.stars.then(|| cx.prefs.favourite_sounds.clone()),
            playable: self.playable,
            opened: self.opened,
        };
        if made == self.made {
            return false;
        }
        let passes = |i: usize| {
            let s = &index.sounds[i];
            made.kind.is_none_or(|k| s.category == k)
                && made.span.holds(s.info.duration_secs())
                && (!made.playable || s.playable())
                && (made.text.is_empty() || names.sounds[i].matches(&made.text))
                && made.stars.as_ref().is_none_or(|f| f.contains(&names.favourite(index, i)))
        };
        self.found = (0..index.sounds.len()).filter(|&i| passes(i)).collect();
        let secs = |i: &usize| index.sounds[*i].info.duration_secs();
        match made.sort {
            Sort::Bank => {}
            Sort::Name => self.found.sort_by_cached_key(|&i| names.sounds[i].title.to_lowercase()),
            Sort::Longest => self.found.sort_by(|a, b| secs(b).total_cmp(&secs(a))),
            Sort::Shortest => self.found.sort_by(|a, b| secs(a).total_cmp(&secs(b))),
        }
        self.lines.clear();
        if made.sort == Sort::Bank {
            // What a search finds is shown unfolded.
            let all = !made.text.is_empty() || made.stars.is_some();
            let mut realm = "";
            for run in self.found.chunk_by(|&a, &b| index.sounds[a].group == index.sounds[b].group) {
                let g = index.sounds[run[0]].group;
                if names.banks[g].realm != realm {
                    realm = names.banks[g].realm;
                    self.lines.push(Line::Realm(realm));
                }
                if !all && !self.open_realms.contains(realm) {
                    continue;
                }
                self.lines.push(Line::Bank(g, run.len()));
                if all || self.open_banks.contains(&g) {
                    self.lines.extend(run.iter().map(|&i| Line::Sound(i)));
                }
            }
        } else {
            self.lines.extend(self.found.iter().map(|&i| Line::Sound(i)));
        }
        self.made = made;
        true
    }

    fn nothing(&mut self, ui: &mut egui::Ui, names: &Names) {
        if self.stars && self.made.text.is_empty() {
            empty_state(ui, Icon::Star, "No favourites yet", "Press F, or the star beside a sound, to keep it here.", None);
        } else if names.sounds.is_empty() {
            empty_state(ui, Icon::Sound, "No sounds", "This copy of the game has no sound banks.", None);
        } else if empty_state(ui, Icon::Search, "No sound found", "Search by name, bank, realm, emote or spirit.", Some("Show every sound")) {
            self.text.clear();
            (self.kind, self.stars, self.span, self.playable) = (None, false, Span::Any, false);
        }
    }

    fn rows(&mut self, ui: &mut egui::Ui, cx: &mut Cx, index: &AudioIndex, names: &Names, now: Option<usize>, changed: bool) -> Option<Ask> {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical().id_salt("sound-list").auto_shrink([false, false]);
        if changed && self.reveal.is_some() {
            // A scroll area holds its position to the height the list had a frame ago, so a jump
            // waits until the new lines have been laid out once.
            ui.ctx().request_repaint();
        } else if let Some(at) = self.reveal.take().and_then(|i| self.lines.iter().position(|l| *l == Line::Sound(i))) {
            // Only as far as it takes, with two rows to spare.
            let (h, top) = (ui.available_height(), ui.data(|d| d.get_temp::<f32>(ui.scope_id().with("at"))).unwrap_or(0.0));
            let y = at as f32 * ui::theme::row();
            if y < top + ui::theme::row() || y > top + h - 3.0 * ui::theme::row() {
                area = area.vertical_scroll_offset((y - h * 0.4).min(self.lines.len() as f32 * ui::theme::row() - h).max(0.0));
            }
        }
        let mut ask = None;
        let mut fold: Option<Line> = None;
        let mut star = None;
        let lines = std::mem::take(&mut self.lines);
        let tree = self.sort == Sort::Bank;
        let out = area.show_rows(ui, ui::theme::row(), lines.len(), |ui, range| {
            for line in &lines[range] {
                match *line {
                    Line::Realm(name) => {
                        if header(ui, name, "", 0.0, self.unfolded(line)).clicked() {
                            fold = Some(*line);
                        }
                    }
                    Line::Bank(g, n) => {
                        let r = header(ui, &names.banks[g].title, &n.to_string(), 14.0, self.unfolded(line));
                        if r.clicked() {
                            fold = Some(*line);
                        }
                        r.context_menu(|ui| {
                            if ui.button("Export this bank").clicked() {
                                ask = Some(Ask::ExportBank(g));
                            }
                        });
                        r.on_hover_text(format!("{} in the game's files", index.groups[g].name));
                    }
                    Line::Sound(i) => {
                        let fav = cx.prefs.favourite_sounds.contains(&names.favourite(index, i));
                        self.sound(ui, cx, (index, names, i), now == Some(i), fav, if tree { 28.0 } else { 0.0 }, &mut ask, &mut star);
                    }
                }
            }
        });
        self.lines = lines;
        ui.data_mut(|d| d.insert_temp(ui.scope_id().with("at"), out.state.clamped_offset().y));
        match fold {
            Some(Line::Realm(r)) => {
                if !self.open_realms.remove(r) {
                    self.open_realms.insert(r);
                }
                self.opened += 1;
            }
            Some(Line::Bank(g, _)) => {
                if !self.open_banks.remove(&g) {
                    self.open_banks.insert(g);
                }
                self.opened += 1;
            }
            _ => {}
        }
        if let Some(i) = star {
            toggle_favourite(cx, index, names, i);
        }
        ask
    }

    fn unfolded(&self, l: &Line) -> bool {
        !self.made.text.is_empty()
            || self.made.stars.is_some()
            || match l {
                Line::Realm(r) => self.open_realms.contains(r),
                Line::Bank(g, _) => self.open_banks.contains(g),
                Line::Sound(_) => false,
            }
    }

    #[allow(clippy::too_many_arguments)]
    fn sound(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut Cx,
        (index, names, i): (&AudioIndex, &Names, usize),
        on: bool,
        fav: bool,
        indent: f32,
        ask: &mut Option<Ask>,
        star: &mut Option<usize>,
    ) {
        let (s, n) = (&index.sounds[i], &names.sounds[i]);
        let p = palette();
        let marked = self.marked.contains(&i);
        let (rect, r) = row(ui, on || marked, ui::theme::row());
        let name = if cx.prefs.audio.file_names { &s.info.name } else { &n.title };
        let spot = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(20.0, 20.0));
        let over = r.contains_pointer();
        if fav || over {
            let sr = ui.interact(spot, r.id.with("star"), egui::Sense::click());
            let ink = if fav || sr.hovered() { p.text } else { p.text_weak.gamma_multiply(0.7) };
            paint_icon(ui.painter(), spot.shrink(3.0), if fav { Icon::StarFilled } else { Icon::Star }, if fav { p.accent } else { ink });
            if sr.on_hover_text(if fav { "Remove from favourites (F)" } else { "Add to favourites (F)" }).clicked() {
                *star = Some(i);
            }
        }
        let right = rect.right() - 32.0;
        let ink = if s.playable() { p.text } else if on { p.text_weak } else { p.text_weak.gamma_multiply(0.75) };
        let note = if s.playable() { length(s.info.duration_secs()) } else { "unplayable".into() };
        let w = ui.painter().text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, note, Type::Caption.font(), p.text_weak).width();
        let x = rect.left() + space::S + indent;
        paint_text(ui.painter(), pos2(x, rect.center().y), name, Type::Body.font(), ink, right - w - space::S - x);
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on || marked, name));
        if r.drag_started() && s.playable() {
            r.dnd_set_drag_payload(Dragged::Sound(names.pick(index, i)));
        }
        if r.double_clicked() {
            *ask = Some(Ask::Play(i));
        } else if r.clicked() {
            let mods = ui.input(|i| i.modifiers);
            if mods.command {
                if self.marked.is_empty() {
                    self.marked.extend(self.from);
                }
                if !self.marked.remove(&i) {
                    self.marked.insert(i);
                }
            } else if mods.shift && let Some((a, b)) = self.from.and_then(|f| Some((self.place(f)?, self.place(i)?))) {
                self.marked = self.found[a.min(b)..=a.max(b)].iter().copied().collect();
                return;
            } else {
                self.marked.clear();
                *ask = Some(Ask::Pick(i));
            }
            self.from = Some(i);
        }
        r.context_menu(|ui| {
            if marked && self.marked.len() > 1 {
                if ui.button(format!("Export {} sounds", self.marked.len())).clicked() {
                    *ask = Some(Ask::ExportMarked);
                }
                ui.separator();
            }
            if ui.add_enabled(s.playable(), egui::Button::new("Play")).clicked() {
                *ask = Some(Ask::Play(i));
            }
            if ui.add_enabled(s.playable(), egui::Button::new("Add to film")).clicked() {
                *ask = Some(Ask::ToFilm(i));
            }
            if super::about::on_pad(n) && ui.button("Play on the pad").on_hover_text("Takes its instrument up in Music").clicked() {
                cx.act(crate::core::Action::PlayOnPad { bank: index.groups[s.group].name.clone(), name: n.key.clone() });
            }
            if ui.button(if fav { "Remove from favourites" } else { "Add to favourites" }).clicked() {
                *star = Some(i);
            }
            if ui.button("Copy the name").clicked() {
                ui.ctx().copy_text(s.info.name.clone());
            }
            ui.separator();
            if ui.button("Export this bank").clicked() {
                *ask = Some(Ask::ExportBank(s.group));
            }
        });
        r.on_hover_ui(|ui| {
            ui.label(Type::Strong.text(&n.title));
            ui.label(Type::Caption.weak(&s.info.name));
            ui.label(format!("{}, {}, {}", names.banks[s.group].title, category_name(s.category).to_lowercase(), time(s.info.duration_secs(), 2)));
            if let Some(why) = &s.unsupported {
                ui.label(Type::Body.text(format!("Cannot be played: {why}")).color(p.warn()));
            }
            if !n.spirits.is_empty() {
                ui.label(format!("Taught by {}", n.spirits.join(", ")));
            }
        });
    }

    fn place(&self, i: usize) -> Option<usize> {
        self.found.iter().position(|&f| f == i)
    }

    fn foot(&self, ui: &mut egui::Ui, rect: Rect, cx: &mut Cx, names: &Names) {
        let p = palette();
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, egui::Stroke::new(1.0, p.hairline));
        let text = match (self.marked.len(), self.found.len(), names.sounds.len()) {
            (m, ..) if m > 1 => format!("{} of {} sounds marked", count(m), count(self.found.len())),
            (_, f, all) if f == all => format!("{} sounds", count(all)),
            (_, f, all) => format!("{} of {} sounds", count(f), count(all)),
        };
        ui.painter().text(rect.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, text, Type::Caption.font(), p.text_weak);
        let spot = Rect::from_center_size(pos2(rect.right() - 4.0 - ui::icon::icon_side(ui.ctx()) * 0.5, rect.center().y), egui::Vec2::splat(ui::icon::icon_side(ui.ctx())));
        let auto = &mut cx.prefs.audio.autoplay;
        ui.scope_builder(egui::UiBuilder::new().max_rect(spot), |ui| {
            if icon_toggle(ui, *auto, Icon::Play, "Play sounds as they are picked").clicked() {
                *auto = !*auto;
            }
        });
    }

    /// Arrows go through the sounds on show. From the search field too, so a search can be
    /// listened through without the mouse.
    fn keys(&mut self, ui: &egui::Ui, now: Option<usize>) -> Option<Ask> {
        let ctx = ui.ctx();
        let searching = ctx.memory(|m| m.has_focus(search_id()));
        if ctx.egui_wants_keyboard_input() && !searching {
            return None;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let step = i32::from(key(Key::ArrowDown)) - i32::from(key(Key::ArrowUp));
        if step == 0 {
            return None;
        }
        let shown: Vec<usize> = self.lines.iter().filter_map(|l| if let Line::Sound(i) = l { Some(*i) } else { None }).collect();
        let at = now.and_then(|n| shown.iter().position(|&i| i == n));
        let next = match at {
            Some(at) => at.saturating_add_signed(step as isize).min(shown.len().saturating_sub(1)),
            None => 0,
        };
        let i = *shown.get(next)?;
        if Some(i) == now {
            return None;
        }
        self.marked.clear();
        self.from = Some(i);
        self.reveal = Some(i);
        Some(Ask::Pick(i))
    }
}

pub fn search_id() -> egui::Id {
    egui::Id::unique("sound-search")
}

pub fn toggle_favourite(cx: &mut Cx, index: &AudioIndex, names: &Names, i: usize) {
    let key = names.favourite(index, i);
    if !cx.prefs.favourite_sounds.remove(&key) {
        cx.prefs.favourite_sounds.insert(key);
    }
}


/// A realm or bank line that folds.
fn header(ui: &mut egui::Ui, name: &str, note: &str, indent: f32, open: bool) -> egui::Response {
    let p = palette();
    let (rect, r) = row(ui, false, ui::theme::row());
    let x = rect.left() + 8.0 + indent;
    let chevron = Rect::from_center_size(pos2(x + 4.0, rect.center().y), vec2(12.0, 12.0));
    paint_icon(ui.painter(), chevron, if open { Icon::ChevronDown } else { Icon::ChevronRight }, p.text_weak);
    let font = if indent == 0.0 { Type::Strong.font() } else { Type::Body.font() };
    let w = if note.is_empty() { 0.0 } else { ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, note, Type::Caption.font(), p.text_weak).width() };
    paint_text(ui.painter(), pos2(x + 16.0, rect.center().y), name, font, p.text, rect.right() - 18.0 - w - x - 16.0);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, name));
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_read_in_thousands() {
        assert_eq!([0, 999, 14_014, 1_000_000].map(super::count), ["0", "999", "14,014", "1,000,000"]);
    }
}

//! The Sprites panel: which sheet is open, the filter, and the sprites with small pictures.

use super::jobs::Wants;
use super::{Ask, Editor, Jump, sprites};
use crate::core::Cx;
use crate::sections::textures::parts::checker;
use crate::sections::textures::prefs::SpriteSort;
use egui::{Align, Color32, Layout, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use sky_data::game::texture::atlas::PixelRect;
use sky_data::game::texture::atlas::doc::Region;
use sky_data::game::texture::atlas::sheet::{Sheet, SpriteExport, render_sprite};
use sky_data::game::texture::items::natural_cmp;
use sky_ui::icon::{Icon, icon_button, paint_chevron, paint_icon};
use sky_ui::palette;
use sky_ui::theme::{RADIUS, Type, height, space};
use sky_ui::widgets::{empty_state, hint, paint_text, row, search_field, search_field_id, section_label};

const ROW: f32 = 40.0;
const THUMB: f32 = 32.0;
/// Thumbnails cost time to make: this much of a frame at most.
const THUMB_TIME: std::time::Duration = std::time::Duration::from_millis(5);
/// More than any list shows at once; the rest is made again when needed.
const THUMBS: usize = 600;

/// The filtered and sorted sprite ids, kept until something they depend on changes.
#[derive(Default)]
pub struct Order {
    key: Option<(u64, u64, String, SpriteSort)>,
    ids: Vec<u64>,
}

/// A sprite's small picture, made again when its pixels change.
pub struct Thumb {
    key: (PixelRect, Option<[u32; 3]>, usize),
    tex: egui::TextureHandle,
}

/// Every word is somewhere in the name.
fn matches(name: &str, words: &[String]) -> bool {
    let name = name.to_lowercase();
    words.iter().all(|w| name.contains(w))
}

fn words(filter: &str) -> Vec<String> {
    filter.split_whitespace().map(str::to_lowercase).collect()
}

fn sorted(regions: &[Region], rect: impl Fn(&Region) -> PixelRect, filter: &str, sort: SpriteSort) -> Vec<u64> {
    let words = words(filter);
    let mut list: Vec<&Region> = regions.iter().filter(|r| matches(&r.def.name, &words)).collect();
    match sort {
        SpriteSort::File => {}
        SpriteSort::Name => list.sort_by(|a, b| natural_cmp(&a.def.name, &b.def.name)),
        SpriteSort::Size => list.sort_by_key(|r| {
            let p = rect(r);
            std::cmp::Reverse(u64::from(p.w) * u64::from(p.h))
        }),
        SpriteSort::Position => list.sort_by_key(|r| {
            let p = rect(r);
            (p.y, p.x)
        }),
    }
    list.iter().map(|r| r.id).collect()
}

impl Editor {
    /// Sprite ids as the list shows them.
    pub(super) fn order(&mut self, cx: &Cx) -> Vec<u64> {
        let Some(s) = self.project.sheet() else { return Vec::new() };
        let key = (s.uid, s.revision, self.filter.clone(), cx.prefs.textures.atlas.sort);
        if self.order.key.as_ref() != Some(&key) {
            self.order.ids = sorted(s.regions(), |r| s.rect(r), &key.2, key.3);
            self.order.key = Some(key);
        }
        self.order.ids.clone()
    }

    pub(super) fn sprites_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx, asked: &mut Option<Ask>) {
        let body = ui.max_rect().shrink(space::S);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            self.sheet_picker(ui, cx);
            ui.add_space(space::XS);
            if self.project.sheet().is_some() {
                self.filter_row(ui, cx);
                self.list(ui, cx, asked);
            } else {
                self.sheet_list(ui, cx, None);
            }
        });
    }

    /// The open sheet, as a button that lists the others.
    fn sheet_picker(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 2.0 * 28.0, height::ROW), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Choose an atlas"));
            let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r));
            let edge = if open || r.has_focus() { p.accent } else { p.hairline };
            ui.painter().rect(rect, RADIUS, if r.hovered() { p.widget_hover } else { p.widget }, Stroke::new(1.0, edge), StrokeKind::Inside);
            paint_chevron(ui.painter(), Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), Vec2::splat(13.0)), Vec2::DOWN, p.text_weak);
            let (title, note) = match self.project.sheet() {
                Some(s) if s.size_known => (s.name.clone(), format!("{} \u{d7} {}", s.size.0, s.size.1)),
                Some(s) => (s.name.clone(), "no picture".into()),
                None => ("Choose an atlas".into(), String::new()),
            };
            two_ends(ui.painter(), Rect::from_min_max(rect.min + vec2(10.0, 0.0), pos2(rect.right() - 26.0, rect.bottom())), &title, &note);
            let r = r.on_hover_text("Open sheets and the game's atlases");
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(rect.width().max(300.0)).show(|ui| {
                self.sheet_list(ui, cx, Some(360.0));
            });
            if icon_button(ui, Icon::Folder, "Open a picture, its Lua, or a project  Ctrl+O").clicked() {
                self.ask(Wants::Open, cx);
            }
            let unsaved = self.project.unsaved();
            let tip = if unsaved { "Save the atlas project  Ctrl+S" } else { "Nothing to save" };
            if ui.add_enabled_ui(unsaved && !self.saving, |ui| icon_button(ui, Icon::Save, tip)).inner.clicked() {
                self.save(false, cx);
            }
        });
    }

    /// Open sheets, then the game's atlases. `most` is the height in the popup.
    fn sheet_list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, most: Option<f32>) {
        search_field(ui, &mut self.sheet_filter, "Find an atlas");
        ui.add_space(space::XS);
        let words = words(&self.sheet_filter);
        let active = self.project.active;
        let open: Vec<(u64, String, usize, bool, bool)> = self
            .project
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, s)| matches(&s.name, &words))
            .map(|(i, s)| (s.uid, s.name.clone(), s.regions().len(), s.edited(), i == active))
            .collect();
        let game = self.game.clone();
        let list: Vec<_> = game.iter().flat_map(|g| &g.list).filter(|a| matches(&a.stem, &words)).collect();
        let (mut switch, mut close, mut jump) = (None, None, None);
        let tall = most.unwrap_or_else(|| ui.available_height());
        egui::ScrollArea::vertical().id_salt("atlas-sheets").auto_shrink([false, false]).max_height(tall).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !open.is_empty() {
                section_label(ui, "Open");
                for (uid, name, n, edited, on) in &open {
                    let (rect, r) = row(ui, *on, height::CONTROL);
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, name));
                    let x = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), Vec2::splat(18.0));
                    let c = ui.interact(x, r.id.with("close"), Sense::click()).on_hover_text("Close this sheet");
                    paint_icon(ui.painter(), x.shrink(3.0), Icon::Close, if c.hovered() { palette().text } else { palette().text_weak });
                    let note = if *edited { format!("edited, {}", sprites(*n)) } else { sprites(*n) };
                    two_ends(ui.painter(), Rect::from_min_max(rect.min + vec2(8.0, 0.0), pos2(x.left() - 4.0, rect.bottom())), name, &note);
                    if c.clicked() {
                        close = Some(*uid);
                    } else if r.clicked() {
                        switch = Some(*uid);
                    }
                }
            }
            if game.is_some() {
                section_label(ui, &format!("In the game ({})", list.len()));
            }
            for a in &list {
                let (rect, r) = row(ui, false, height::CONTROL);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &a.stem));
                two_ends(ui.painter(), rect.shrink2(vec2(8.0, 0.0)), &a.stem, &sprites(a.sprites));
                if r.clicked() {
                    jump = Some(a.stem.clone());
                }
            }
            if self.game_loading {
                ui.add_space(space::S);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(Type::Body.weak("Reading the game's atlases"));
                });
            } else if list.is_empty() && open.is_empty() {
                ui.add_space(space::S);
                hint(ui, if words.is_empty() { "The game is not set up, so only your own atlases can be opened." } else { "No atlas has this name." });
            }
        });
        if switch.is_none() && close.is_none() && jump.is_none() {
            return;
        }
        if let Some(i) = switch.and_then(|uid| self.project.sheets.iter().position(|s| s.uid == uid)).filter(|&i| i != active) {
            self.project.active = i;
            self.sheet_changed();
        }
        if let Some(stem) = jump {
            self.jump_to(Jump::Atlas(stem), cx);
        }
        if let Some(uid) = close {
            self.close_sheet(uid, cx);
        }
        self.sheet_filter.clear();
        if most.is_some() {
            ui.close();
        }
    }

    fn filter_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let id = egui::Id::unique("atlas-filter");
        search_field_id(ui, &mut self.filter, "Find a sprite", Some(id), ui.available_width());
        if std::mem::take(&mut self.focus_search) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let shown = self.order(cx).len();
        let total = self.project.sheet().map_or(0, |s| s.regions().len());
        ui.horizontal(|ui| {
            let text = if self.filter.trim().is_empty() { sprites(total) } else { format!("{shown} of {}", sprites(total)) };
            ui.label(Type::Caption.weak(text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let sort = &mut cx.prefs.textures.atlas.sort;
                let options = [(SpriteSort::File, "File order"), (SpriteSort::Name, "Name"), (SpriteSort::Position, "Position"), (SpriteSort::Size, "Size")];
                let label = options.iter().find(|(s, _)| s == sort).map_or("", |(_, l)| *l);
                let r = egui::ComboBox::from_id_salt("atlas-sort").selected_text(label).width(104.0).show_ui(ui, |ui| {
                    for (s, l) in options {
                        ui.selectable_value(sort, s, l);
                    }
                });
                r.response.on_hover_text("Order of the list");
            });
        });
        ui.add_space(2.0);
    }

    fn list(&mut self, ui: &mut egui::Ui, cx: &mut Cx, asked: &mut Option<Ask>) {
        let p = palette();
        let order = self.order(cx);
        if order.is_empty() {
            if !self.filter.trim().is_empty() {
                if empty_state(ui, Icon::Search, "No sprite has this name", "", Some("Clear the search")) {
                    self.filter.clear();
                }
            } else {
                let find = self.has_image().then_some("Find sprites\u{2026}");
                if empty_state(ui, Icon::AddRegion, "No sprites yet", "Press N and drag frames on the sheet, find them by the space around them, or paste Lua with Ctrl+V.", find) {
                    self.detect.open = true;
                }
            }
            return;
        }
        let reveal = std::mem::take(&mut self.reveal).then(|| self.selected.last().and_then(|id| order.iter().position(|o| o == id))).flatten();
        let tints = cx.prefs.textures.atlas.tints;
        let (mut clicked, mut zoom, mut missing) = (None, false, false);
        let started = std::time::Instant::now();
        ui.spacing_mut().item_spacing.y = 0.0;
        let tall = ui.available_height();
        let mut area = egui::ScrollArea::vertical().id_salt("atlas-list").auto_shrink(false);
        if let Some(i) = reveal {
            // Only scroll when the row is out of view.
            let (top, bottom) = (i as f32 * ROW, (i + 1) as f32 * ROW);
            if top < self.list_scroll || bottom > self.list_scroll + tall {
                area = area.vertical_scroll_offset((top - tall * 0.4).max(0.0));
            }
        }
        let out = area.show_rows(ui, ROW, order.len(), |ui, rows| {
            for i in rows {
                let id = order[i];
                let Some((name, px, tint, known)) = self.project.sheet().and_then(|s| {
                    let r = s.region(id)?;
                    Some((r.def.name.clone(), s.rect(r), r.def.color, s.size_known))
                }) else {
                    continue;
                };
                let selected = self.selected.contains(&id);
                let (rect, r) = row(ui, selected, ROW);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name));
                if r.hovered() {
                    self.list_hover = Some(id);
                } else if self.canvas_hover == Some(id) && !selected {
                    ui.painter().rect_filled(rect, 3.0, p.widget);
                }
                let cell = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - THUMB * 0.5), Vec2::splat(THUMB));
                checker(ui.ctx(), ui.painter(), cell);
                if self.thumbs.contains_key(&id) || started.elapsed() < THUMB_TIME {
                    if let Some((tex, size)) = self.thumb(ui.ctx(), id, tints) {
                        let k = ((THUMB - 2.0) / size.x.max(size.y)).min(1.0);
                        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        ui.painter().image(tex, Rect::from_center_size(cell.center(), size * k), whole, Color32::WHITE);
                    }
                } else {
                    missing = true;
                }
                let x = cell.right() + space::S;
                let mut right = rect.right() - 6.0;
                if let Some(c) = tint {
                    let s = Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(12.0));
                    ui.painter().rect(s, 2.0, colour(c), Stroke::new(1.0, p.outline), StrokeKind::Inside);
                    right -= 20.0;
                }
                paint_text(ui.painter(), pos2(x, rect.center().y - 8.0), &name, Type::Body.font(), p.text, right - x);
                let note = if known { format!("{} \u{d7} {} at {}, {}", px.w, px.h, px.x, px.y) } else { "position needs the picture".into() };
                paint_text(ui.painter(), pos2(x, rect.center().y + 9.0), &note, Type::Caption.font(), p.text_weak, right - x);
                if r.clicked() {
                    clicked = Some((i, ui.input(|i| i.modifiers)));
                }
                zoom |= r.double_clicked();
                if r.secondary_clicked() && !selected {
                    self.select(id, false);
                }
                let r = if name.len() > 26 { r.on_hover_text(&name) } else { r };
                r.context_menu(|ui| self.region_menu(ui, asked));
            }
        });
        self.list_scroll = out.state.clamped_offset().y;
        if missing {
            ui.ctx().request_repaint();
        }
        let Some((i, m)) = clicked else { return };
        let id = order[i];
        if m.shift
            && let Some(from) = self.selected.last().and_then(|s| order.iter().position(|o| o == s))
        {
            let range = &order[from.min(i)..=from.max(i)];
            self.selected.retain(|s| !range.contains(s));
            self.selected.extend(range.iter().copied().filter(|&o| o != id));
            self.selected.push(id);
        } else {
            self.select(id, m.command);
            self.focus_selection = !m.command || zoom;
        }
    }

    /// A sprite's list picture and its size in points.
    fn thumb(&mut self, ctx: &egui::Context, id: u64, tints: bool) -> Option<(egui::TextureId, Vec2)> {
        let s = self.project.sheet()?;
        let px = s.pixels()?;
        let r = s.region(id)?;
        let tint = r.def.color.filter(|_| tints);
        let key = (s.rect(r), tint.map(|c| c.map(f32::to_bits)), std::sync::Arc::as_ptr(px) as usize);
        if self.thumbs.get(&id).is_none_or(|t| t.key != key) {
            let img = small(px, r, tint.is_some(), THUMB * 2.0);
            if self.thumbs.len() > THUMBS {
                self.thumbs.clear();
            }
            let tex = ctx.load_texture("atlas-thumb", img, egui::TextureOptions::LINEAR);
            self.thumbs.insert(id, Thumb { key, tex });
        }
        let t = self.thumbs.get(&id)?;
        let size = t.tex.size_vec2();
        // Small sprites are shown at their own size.
        let k = key.0.w.max(key.0.h) as f32 / size.x.max(size.y);
        Some((t.tex.id(), size * k.min(1.0)))
    }
}

/// A sprite at most `max` pixels large, ready for a texture.
pub(super) fn small(sheet: &Sheet, r: &Region, tint: bool, max: f32) -> egui::ColorImage {
    let q = r.def.pixel_rect(sheet.width, sheet.height);
    let scale = (max / q.w.max(q.h).max(1) as f32).min(1.0);
    let (w, h, px) = render_sprite(sheet, &r.def, &SpriteExport { tint, scale, ..Default::default() });
    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px)
}

pub(super) fn colour(c: [f32; 3]) -> Color32 {
    let [r, g, b] = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

/// A name at the left and a weak note at the right end of a rectangle.
fn two_ends(painter: &egui::Painter, rect: Rect, name: &str, note: &str) {
    let p = palette();
    let g = painter.layout_no_wrap(note.to_owned(), Type::Caption.font(), p.text_weak);
    let x = rect.right() - g.size().x;
    painter.galley(pos2(x, rect.center().y - g.size().y * 0.5), g, p.text_weak);
    paint_text(painter, rect.left_center(), name, Type::Body.font(), p.text, x - space::S - rect.left());
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_data::game::texture::atlas::lua::RegionDef;

    #[test]
    fn filters_and_sorts() {
        let make = |n: &str, x, y, w| Region::new(RegionDef::from_pixels(n, "A", PixelRect { x, y, w, h: 4 }, 64, 64));
        let list = [make("UiMenu10", 20, 0, 4), make("UiMenu9", 0, 0, 8), make("Heart", 0, 8, 6)];
        let names = |filter: &str, sort| -> Vec<&str> {
            let ids = sorted(&list, |r| r.def.pixel_rect(64, 64), filter, sort);
            ids.iter().map(|id| list.iter().find(|r| r.id == *id).unwrap().def.name.as_str()).collect()
        };
        assert_eq!(names("", SpriteSort::File), ["UiMenu10", "UiMenu9", "Heart"]);
        assert_eq!(names("menu UI", SpriteSort::Name), ["UiMenu9", "UiMenu10"]);
        assert_eq!(names("", SpriteSort::Position), ["UiMenu9", "UiMenu10", "Heart"]);
        assert_eq!(names("", SpriteSort::Size), ["UiMenu9", "Heart", "UiMenu10"]);
        assert!(names("moon", SpriteSort::Size).is_empty());
    }
}

//! What a texture is and who uses it: the outfit pieces, the levels, its sprites, its format
//! and its pixels.

use super::Textures;
use super::parts::{CHANNELS, hex, histogram, human_bytes, mono, pixel_rows};
use crate::core::{Action, Cx, Section};
use egui::{Align, Align2, Color32, Layout, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use sky_data::game::texture::catalog::{TextureEntry, Usage, UsageKind};
use sky_data::game::texture::items::{Item, Items, sprite_key};
use sky_ui::icon::{Icon, icon_button, icon_text_button, paint_icon};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{StatusKind, empty_state, fold, hint, paint_text, property, property_with, row, section_label, status_box};

/// Rows of a list before "Show all".
const FEW: usize = 6;
const ROW: f32 = 34.0;

/// What a texture field of an outfit piece holds.
fn role(field: &str) -> &str {
    match field {
        "diffuseTex" => "colours",
        "attribTex" => "material",
        "maskTex" => "dye mask",
        "normTex" | "normalTex" => "surface",
        other => other.strip_suffix("Tex").unwrap_or(other),
    }
}

/// Uses with the same owner, their roles joined.
fn merged<'a>(uses: &[&'a Usage], kind: UsageKind) -> Vec<(&'a str, String, Option<&'static str>)> {
    let mut out: Vec<(&str, String, Option<&'static str>)> = Vec::new();
    for u in uses.iter().filter(|u| u.kind == kind) {
        let r = if kind == UsageKind::Outfit { role(&u.role) } else { &u.role };
        match out.iter_mut().find(|o| o.0 == u.owner) {
            Some(o) if o.1.split(", ").any(|x| x == r) => {}
            Some(o) => {
                o.1.push_str(", ");
                o.1.push_str(r);
            }
            None => out.push((&u.owner, r.to_owned(), u.realm)),
        }
    }
    out
}

impl Textures {
    pub(super) fn info_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let (Some(items), Some(i)) = (self.items.clone(), self.selected) else {
            empty_state(ui, Icon::Info, "Nothing selected", "Pick a texture to see who uses it and what is in it.", None);
            return;
        };
        let it = &items.items[i];
        let entry = &items.catalog.entries[it.entry];
        self.heading(ui, cx, i, it);
        if !it.is_sprite() {
            self.repaint_box(ui, cx, entry);
        }
        self.used_by(ui, cx, &items, it, entry);
        if it.is_sprite() {
            self.sprite_facts(ui, cx, &items, i, entry);
        } else if entry.sprite_count > 0 {
            self.sprites_of(ui, cx, &items, i);
        }
        fold(ui, "Pixels", true, |ui| self.pixels(ui));
        fold(ui, "Format", false, |ui| format_facts(ui, entry));
        fold(ui, "File", false, |ui| file_facts(ui, cx, &items, entry));
    }

    fn heading(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: usize, it: &Item) {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let fav = cx.prefs.textures.is_favourite(&it.key);
                let (icon, tip) = if fav { (Icon::StarFilled, "Remove from favourites  Ctrl+D") } else { (Icon::Star, "Add to favourites  Ctrl+D") };
                if icon_button(ui, icon, tip).clicked() {
                    self.toggle_favourite(i, cx);
                }
                if icon_button(ui, Icon::Copy, "Copy the name").clicked() {
                    ui.ctx().copy_text(it.name.clone());
                    cx.notes.info("Copied the name");
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(Type::Strong.text(&it.name)).truncate()).on_hover_text(&it.name);
                });
            });
        });
        let what = if it.is_sprite() { "Sprite" } else { "Texture" };
        ui.label(Type::Caption.weak(format!("{what}, {} \u{d7} {}, {}", it.width, it.height, it.category.label().to_lowercase())));
        ui.add_space(space::XS);
    }

    /// The way to the user's own picture.
    fn repaint_box(&mut self, ui: &mut egui::Ui, cx: &mut Cx, entry: &TextureEntry) {
        section_label(ui, "Repaint");
        let mine = self.picture_of_selected(cx);
        let busy = self.painting.job.is_some();
        ui.add_enabled_ui(!busy && entry.error.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                let tip = if mine.is_some() {
                    "Opens your picture in your image editor. Every time you save, the app takes it in."
                } else {
                    "Makes a copy of this texture and opens it in your image editor. Every time you save, the app takes it in."
                };
                if icon_text_button(ui, Icon::Pencil, "Edit outside").on_hover_text(tip).clicked() {
                    self.edit_outside(cx);
                }
                if icon_text_button(ui, Icon::Image, "Use a picture\u{2026}").on_hover_text("Replace it with a PNG or KTX of your own, or drop one on the view").clicked() {
                    self.ask_replace(cx);
                }
                if mine.is_some() && ui.button("Put back").on_hover_text("Use the game's picture again. Your file stays where it is.").clicked() {
                    self.put_back(cx);
                }
            });
        });
        let says = match (mine.is_some(), self.worn()) {
            (true, true) => "Kids in this project wear your picture. The game's files stay as they are.",
            (true, false) => "Your picture is in the project, but no outfit uses this texture, so it only shows here.",
            (false, true) => "Kids in this project will wear your picture. The game's files stay as they are.",
            (false, false) => "No outfit uses this texture, so a repaint only shows here.",
        };
        hint(ui, says);
    }

    fn used_by(&mut self, ui: &mut egui::Ui, cx: &mut Cx, items: &Items, it: &Item, entry: &TextureEntry) {
        section_label(ui, "Used by");
        let all = items.usage.get(&entry.stem);
        // A sprite has one use of its own atlas' many: the piece whose icon it is.
        let mine: Vec<&Usage> = if it.is_sprite() {
            let role = format!("icon {}", it.name);
            all.into_iter().filter(|u| u.role == role).collect()
        } else {
            all
        };
        let worn = merged(&mine, UsageKind::Outfit);
        let icons = merged(&mine, UsageKind::OutfitIcon);
        let levels = merged(&mine, UsageKind::Level);
        if worn.is_empty() && icons.is_empty() && levels.is_empty() {
            let text = if self.uses.is_some() && !it.is_sprite() { "No outfit. Still reading which levels use it." } else { "No outfit or level names it. The game may use it for effects or menus." };
            hint(ui, text);
            return;
        }
        let pieces: Vec<_> = worn.into_iter().chain(icons).collect();
        capped(ui, (&it.key, "worn"), pieces.len(), |ui, n| {
            let (name, what, _) = &pieces[n];
            piece_row(ui, cx, name, what);
        });
        if !pieces.is_empty() && !levels.is_empty() {
            ui.add_space(space::XS);
        }
        capped(ui, (&it.key, "levels"), levels.len(), |ui, n| {
            let (id, what, realm) = &levels[n];
            let title = cx.lib.level(id).map_or_else(|| (*id).to_owned(), |l| l.title.clone());
            let note = realm.map_or_else(|| what.clone(), |r| format!("{r}, {what}"));
            if use_row(ui, &title, &note, "Open the level", "Put this level into the open scene and go there", |ui, at| paint_icon(ui.painter(), at.shrink(4.0), Icon::World, palette().text_weak)) {
                cx.act(Action::UseLevel((*id).to_owned()));
                cx.go(Section::World);
            }
        });
        if self.uses.is_some() && !it.is_sprite() {
            hint(ui, "Still reading which levels use it.");
        }
    }

    fn sprite_facts(&mut self, ui: &mut egui::Ui, cx: &mut Cx, items: &Items, i: usize, entry: &TextureEntry) {
        let it = &items.items[i];
        let Some(region) = it.region.and_then(|r| items.catalog.regions.get(r)) else { return };
        section_label(ui, "On its atlas");
        property(ui, "Atlas", entry.stem.as_str());
        let r = region.pixel_rect(entry.width().max(1), entry.height().max(1));
        property(ui, "Place", format!("{}, {}", r.x, r.y));
        property(ui, "Defined in", format!("{}.lua", region.group));
        if let Some(c) = region.color {
            property_with(ui, "Tint", |ui| {
                let c = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter().rect(rect, 3.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(1.0, palette().hairline), egui::StrokeKind::Inside);
                ui.label(mono(hex([c[0], c[1], c[2], 255])));
            });
        }
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if icon_text_button(ui, Icon::Atlas, "Show on the atlas").clicked() {
                self.answer(super::browse::Ask::ShowAtlas(i), cx);
            }
            if icon_text_button(ui, Icon::Pencil, "Edit the atlas").on_hover_text("Crops, names and colours").clicked() {
                self.edit_atlas(i, cx);
            }
        });
    }

    fn sprites_of(&mut self, ui: &mut egui::Ui, cx: &mut Cx, items: &Items, i: usize) {
        let it = &items.items[i];
        let names: Vec<&str> = items.catalog.sprites_of(it.entry).into_iter().map(|r| r.name.as_str()).collect();
        section_label(ui, &format!("{} sprites", names.len()));
        let all = || names.iter().filter_map(|n| items.index(&sprite_key(n))).collect::<Vec<_>>();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if icon_text_button(ui, Icon::Pencil, "Edit the atlas").on_hover_text("Crops, names and colours").clicked() {
                self.edit_atlas(i, cx);
            }
            if ui.button("Export each").on_hover_text("One picture per sprite, in a folder named after the atlas").clicked() {
                let dir = cx.prefs.exports().join(sky_data::game::texture::save::sanitize(&it.name));
                let opts = sky_data::game::texture::save::Options { template: "{name}".into(), ..Default::default() };
                self.export_items(all(), opts, dir, cx);
            }
            if ui.button("Contact sheet").on_hover_text("All its sprites side by side in one picture").clicked() {
                let list = all();
                let columns = (list.len() as f32).sqrt().ceil() as u32;
                self.export_sheet(list, &format!("{} sheet", it.name), columns, cx);
            }
        });
        ui.add_space(space::XS);
        let mut go = None;
        capped(ui, (&it.key, "sprites"), names.len(), |ui, n| {
            let (rect, r) = row(ui, false, 24.0);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, names[n]));
            paint_text(ui.painter(), rect.left_center() + vec2(space::S, 0.0), names[n], Type::Body.font(), palette().text, rect.width() - space::L);
            if r.clicked() {
                go = items.index(&sprite_key(names[n]));
            }
        });
        if let Some(i) = go {
            self.open(i, cx);
        }
    }

    /// The pixel under the pointer, and how the values are spread.
    fn pixels(&mut self, ui: &mut egui::Ui) {
        let p = palette();
        let Some(c) = &self.current else {
            hint(ui, "The picture is not loaded.");
            return;
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
        ui.painter().rect_filled(rect, 4.0, p.inset);
        match self.hover {
            Some(h) => {
                let chip = Rect::from_min_size(rect.min + vec2(space::S, space::S), vec2(40.0, 56.0));
                let [r, g, b, a] = h.shown;
                let (top, bottom) = (Rect::from_min_max(chip.min, chip.right_center()), Rect::from_min_max(chip.left_center(), chip.max));
                ui.painter().rect_filled(top, egui::CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, Color32::from_rgb(r, g, b));
                super::parts::checker(ui.ctx(), ui.painter(), bottom);
                ui.painter().rect_filled(bottom, 0.0, Color32::from_rgba_unmultiplied(r, g, b, a));
                ui.painter().rect_stroke(chip, 3.0, Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
                let font = egui::FontId::monospace(Type::Caption.font().size);
                let x = chip.right() + space::M;
                ui.painter().text(pos2(x, rect.top() + 18.0), Align2::LEFT_CENTER, format!("{}, {}", h.x, h.y), font.clone(), p.text);
                ui.painter().text(pos2(x, rect.top() + 36.0), Align2::LEFT_CENTER, hex(h.shown), font.clone(), p.text_weak);
                pixel_rows(ui.painter(), Rect::from_min_max(pos2(x + 84.0, rect.top() + 6.0), rect.max - vec2(space::S, 6.0)), h.shown, h.raw);
            }
            None => {
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Point at the picture to read a pixel", Type::Caption.font(), p.text_weak);
            }
        }
        ui.add_space(space::S);
        let single = c.single();
        let shown: Vec<usize> = if single { vec![0] } else { (0..4).filter(|&i| self.view.channels[i] && !(i == 3 && c.stats.alpha_levels <= 1)).collect() };
        let id = egui::Id::unique("texture-histogram-log");
        let mut log = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(true);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::click());
        ui.painter().rect_filled(rect, 4.0, p.inset);
        histogram(ui.painter(), rect.shrink(4.0), &c.stats, &shown, log, single);
        let tip = if log { "Rare values are drawn taller. Click for true heights." } else { "True heights. Click to see rare values." };
        if r.on_hover_text(tip).clicked() {
            log = !log;
            ui.data_mut(|d| d.insert_temp(id, log));
        }
        ui.add_space(space::XS);
        let rows: &[usize] = if single { &[0] } else { &[0, 1, 2, 3] };
        egui::Grid::new("texture-stats").num_columns(4).spacing([space::L, 2.0]).min_col_width(44.0).show(ui, |ui| {
            for h in ["", "Least", "Most", "Average"] {
                ui.label(Type::Caption.weak(h));
            }
            ui.end_row();
            for &i in rows {
                let (name, ink) = if single { ("Value", p.text) } else { CHANNELS[i] };
                ui.label(Type::Caption.text(name).color(ink));
                ui.label(mono(c.stats.min[i].to_string()));
                ui.label(mono(c.stats.max[i].to_string()));
                ui.label(mono(format!("{:.0}", c.stats.mean[i] * 255.0)));
                ui.end_row();
            }
        });
        if !single {
            let mut notes = vec![match c.stats.alpha_levels {
                0 | 1 => "Opaque",
                2 => "Cut-out alpha",
                _ => "Smooth alpha",
            }];
            if c.stats.grey {
                notes.push("no colour");
            }
            if c.stats.looks_like_normal_map() {
                notes.push("looks like a normal map");
            }
            hint(ui, notes.join(", "));
        }
    }
}

/// The first rows of a list, and all of them after a click.
fn capped(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, n: usize, mut add: impl FnMut(&mut egui::Ui, usize)) {
    let id = egui::Id::unique(("texture-list-open", egui::Id::unique(salt)));
    let mut all = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    // One over is shown rather than hidden behind a button of the same height.
    let few = if n <= FEW + 1 { n } else { FEW };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        (0..if all { n } else { few }).for_each(|i| {
            ui.push_id(i, |ui| add(ui, i));
        });
    });
    if n > few {
        let text = if all { "Show fewer".to_owned() } else { format!("Show all {n}") };
        if ui.add(egui::Button::new(Type::Caption.text(text)).frame(false)).clicked() {
            all = !all;
            ui.data_mut(|d| d.insert_temp(id, all));
        }
    }
}

/// `[picture] name / note          [button]`. True when the button was clicked.
fn use_row(ui: &mut egui::Ui, name: &str, note: &str, action: &str, tip: &str, face: impl FnOnce(&mut egui::Ui, Rect)) -> bool {
    let p = palette();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let mut right = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    let hit = right.button(Type::Caption.text(action)).on_hover_text(tip).clicked();
    let end = right.min_rect().left() - space::S;
    let art = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(26.0, 26.0));
    face(ui, art);
    let x = art.right() + space::S;
    paint_text(ui.painter(), pos2(x, rect.center().y - 7.0), name, Type::Body.font(), p.text, end - x);
    paint_text(ui.painter(), pos2(x, rect.center().y + 8.0), note, Type::Caption.font(), p.text_weak, end - x);
    hit
}

fn piece_row(ui: &mut egui::Ui, cx: &mut Cx, name: &str, what: &str) {
    let item = cx.lib.outfits.as_ref().and_then(|c| c.items.get(*c.by_name.get(name)?)).map(|i| (i.display_name.clone(), i.slot.label(), i.raw.icon.clone(), i.swatch_rgb));
    let Some((title, slot, icon, tint)) = item else {
        // Pieces the closet leaves out: creatures and things only the game puts on.
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(Type::Body.text(name)).truncate());
            ui.label(Type::Caption.weak(what));
        });
        return;
    };
    let game_icon = cx.lib.icons.get(cx.ctx, &icon, 24.0);
    let what = if what.starts_with("icon") { "its icon" } else { what };
    if use_row(ui, &title, &format!("{slot}, {what}"), "Wear", "Put it on the kid and go to the closet", |ui, at| match &game_icon {
        Some(g) => g.paint(ui.painter(), at, crate::sections::studio::tiles::readable(tint)),
        None => paint_icon(ui.painter(), at.shrink(4.0), Icon::Kid, palette().text_weak),
    }) {
        cx.act(Action::Wear(name.to_owned()));
        cx.go(Section::Avatar);
    }
}

fn format_facts(ui: &mut egui::Ui, entry: &TextureEntry) {
    let Some(h) = &entry.header else {
        if let Some(e) = &entry.error {
            status_box(ui, StatusKind::Error, e);
        }
        return;
    };
    property(ui, "Format", h.format_label());
    if let Some(f) = h.format {
        let i = f.info();
        let size = if f.is_compressed() { format!("{} bytes per 4 \u{d7} 4 block", i.block_bytes.unwrap_or(0)) } else { format!("{} bytes per pixel", i.pixel_bytes.unwrap_or(0)) };
        property(ui, "Stored as", format!("{}, {size}", i.long));
        let kind = if i.float { ", decimal" } else if i.snorm { ", signed" } else { "" };
        property(ui, "Channels", format!("{}{kind}", i.channels));
    }
    property(ui, "GL name", mono(h.gl_internal_name()));
    property(ui, "Colours", if h.srgb { "sRGB" } else { "Linear" });
    property(ui, "Size", format!("{} \u{d7} {}", h.width, h.height));
    property(ui, "Mips", format!("{} of {}", h.mip_count.max(1), h.full_mip_count()));
    if h.surfaces() > 1 {
        let what = match (h.is_array(), h.is_cube()) {
            (true, true) => format!("{} layers of 6 faces", h.layers),
            (true, false) => format!("{} layers", h.layers),
            _ => "6 faces of a cube".to_owned(),
        };
        property(ui, "Layers", what);
    }
    property(ui, "In memory", human_bytes(h.memory_bytes()));
    if let Some(c) = h.kram_channels() {
        property(ui, "Encoder", format!("{c}{}", if h.premultiplied() { ", premultiplied" } else { "" }));
    }
    for key in ["KramAddress", "KramFilter"] {
        if let Some(v) = h.value(key) {
            property(ui, key.trim_start_matches("Kram"), v);
        }
    }
}

fn file_facts(ui: &mut egui::Ui, cx: &mut Cx, items: &Items, entry: &TextureEntry) {
    property(ui, "Pack", entry.pack.as_str());
    property(ui, "Folder", entry.folder.as_str());
    property(ui, "On disk", human_bytes(entry.file_size));
    if !entry.names.is_empty() {
        property(ui, "Game names", entry.names.join(", "));
    }
    if !entry.section.is_empty() {
        property(ui, "Section", entry.section.as_str());
    }
    if let Some(d) = items.catalog.defs.for_file(&entry.stem).first() {
        let flags: Vec<&str> = [
            (d.is_normal(), "normal map"),
            (!d.gamma_correction(), "no gamma"),
            (d.is_premultiplied(), "premultiplied"),
            (d.is_icon(), "icon"),
            (d.mips_disabled(), "no mips"),
        ]
        .into_iter()
        .filter_map(|(on, what)| on.then_some(what))
        .collect();
        if !flags.is_empty() {
            property(ui, "Marked as", flags.join(", "));
        }
    }
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        if icon_text_button(ui, Icon::Folder, "Show the file").on_hover_text(entry.path.display().to_string()).clicked() {
            cx.act(Action::Reveal(entry.path.clone()));
        }
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(entry.path.display().to_string());
            cx.notes.info("Copied the path");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_row_for_a_piece_with_two_textures() {
        let u = |role: &str| Usage { kind: UsageKind::Outfit, owner: "Cape".into(), role: role.into(), realm: None };
        let (a, b, c) = (u("diffuseTex"), u("maskTex"), u("diffuseTex"));
        assert_eq!(merged(&[&a, &b, &c], UsageKind::Outfit), [("Cape", "colours, dye mask".to_owned(), None)]);
        assert!(merged(&[&a], UsageKind::Level).is_empty());
    }
}

//! The window that packs loose pictures: into new sheets, or into free space of the open one.

use super::jobs::{PackPreview, Wants};
use super::windows::{dialog, footer};
use super::{Editor, sprites};
use crate::core::Cx;
use crate::sections::textures::parts::checker;
use egui::{Align, Color32, Layout, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use data::game::texture::atlas::pack::{PackImage, PackOptions, PackSort};
use ui::icon::{Icon, icon_button, paint_icon};
use ui::palette;
use ui::theme::{Type, radius, space};
use ui::widgets::{StatusKind, hint, paint_text, property_with, row, segmented, status_box, toggle_row};
use std::sync::Arc;

#[derive(Default)]
pub struct PackWindow {
    pub open: bool,
    /// Add to the open sheet's free space instead of making a new one.
    pub into_sheet: bool,
    pub images: Arc<Vec<PackImage>>,
    pub name: String,
    /// The preview is older than the images or options.
    pub stale: bool,
    pub running: bool,
    pub generation: u64,
    pub result: Option<Result<PackPreview, String>>,
    pub pictures: Vec<egui::TextureHandle>,
    /// Sheet the preview shows, when there are several.
    page: usize,
}

impl PackWindow {
    pub fn close(&mut self) {
        // Anything still packing is out of date.
        *self = Self { generation: self.generation + 1, ..Self::default() };
    }
}

const TALL: f32 = 348.0;

impl Editor {
    pub(super) fn pack_window(&mut self, cx: &mut Cx) {
        if !self.pack.open {
            return;
        }
        let sheet = self.project.sheet().filter(|s| s.pixels().is_some()).map(|s| s.name.clone());
        if sheet.is_none() {
            self.pack.into_sheet = false;
        }
        let into = self.pack.into_sheet;
        // A preview drawn into the sheet as it was before an edit is out of date.
        let now = self.project.sheet().map(|s| (s.uid, s.revision));
        if let Some(Ok(preview)) = &self.pack.result
            && (preview.insert.is_some() != into || preview.insert.as_ref().is_some_and(|i| now != Some((i.uid, i.revision))))
        {
            self.pack.stale = true;
        }
        let (options, name) = (cx.prefs.textures.atlas.pack, self.pack.name.clone());
        let (mut go, mut cancel) = (false, false);
        let width = 780.0f32.min(cx.ctx.content_rect().width() - 48.0);
        let closed = dialog(cx.ctx, "atlas-pack", "Pack pictures into an atlas", width, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::L;
                for (w, column) in [(216.0, 0), (236.0, 1)] {
                    ui.allocate_ui_with_layout(vec2(w, TALL), Layout::top_down(Align::Min), |ui| {
                        ui.set_min_size(vec2(w, TALL));
                        ui.spacing_mut().item_spacing.x = space::S;
                        if column == 0 { self.pack_images(ui, cx) } else { self.pack_options(ui, cx, sheet.as_deref()) }
                    });
                }
                let rest = ui.available_width();
                ui.allocate_ui_with_layout(vec2(rest, TALL), Layout::top_down(Align::Min), |ui| self.pack_picture(ui, sheet.as_deref()));
            });
            ui.add_space(space::S);
            let w = &self.pack;
            // The line is always there, so the window does not jump.
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(vec2(ui.available_width(), 30.0));
                if let Some(Err(e)) = &w.result {
                    status_box(ui, StatusKind::Error, e);
                }
            });
            ui.add_space(space::XS);
            let ready = !w.images.is_empty() && !w.running && !w.stale && matches!(w.result, Some(Ok(_)));
            let primary = match &w.result {
                _ if into => "Add to the sheet",
                Some(Ok(p)) if p.sheets.len() > 1 => "Make the sheets",
                _ => "Make the sheet",
            };
            (go, cancel) = footer(ui, Icon::Atlas, primary, ready, |ui| {
                if w.running {
                    ui.spinner();
                    ui.label(Type::Body.weak("Packing"));
                } else if into {
                    ui.label(Type::Caption.weak("The game's own file stays as it is."));
                }
            });
        });
        let w = &mut self.pack;
        w.stale |= cx.prefs.textures.atlas.pack != options || w.name != name;
        if w.into_sheet != into {
            (w.stale, w.result) = (true, None);
            w.pictures.clear();
        }
        if go {
            self.take_packed(cx);
        } else if cancel || closed {
            self.pack.close();
        } else if self.pack.stale && !self.pack.running {
            self.pack.stale = false;
            if self.pack.images.is_empty() {
                self.pack.result = None;
                self.pack.pictures.clear();
            } else {
                self.pack_preview(cx);
            }
        }
    }

    /// Adds the previewed sheets to the project.
    pub fn take_packed(&mut self, cx: &mut Cx) {
        let Some(Ok(preview)) = self.pack.result.take() else { return };
        if let Some(insert) = preview.insert {
            return self.insert(insert, cx);
        }
        let (n, count) = (preview.sheets.len(), preview.sheets.iter().map(|s| s.regions().len()).sum::<usize>());
        let mut renamed = 0;
        // Sprites of an atlas that was only looked at keep their names when packed again.
        self.project.drop_viewed();
        for mut s in preview.sheets {
            // Names other sheets use already get a number.
            let mut names: Vec<(u64, String)> = Vec::new();
            for r in s.regions().iter().filter(|r| self.project.name_taken(&r.def.name, None)) {
                names.push((r.id, self.project.free_name(&r.def.name)));
            }
            renamed += names.len();
            if !names.is_empty() {
                s.rename_all(&names);
            }
            self.project.add(s);
        }
        self.project.active = self.project.sheets.len() - n;
        self.sheet_changed();
        self.pack.close();
        let more = match renamed {
            0 => String::new(),
            1 => " One name was taken and got a number.".into(),
            _ => format!(" {renamed} names were taken and got a number."),
        };
        let what = if n == 1 { "a sheet".to_owned() } else { format!("{n} sheets") };
        cx.notes.info(format!("Packed {} into {what}. Save to keep it.{more}", sprites(count)));
    }

    fn pack_images(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let reading = self.job.is_some();
        // A phone's picker gives files, any number of them, but no folder to look through.
        if phone::HERE {
            if ui.add_enabled(!reading, egui::Button::new("Add pictures\u{2026}")).clicked() {
                self.ask(Wants::PackImages, cx);
            }
        } else {
            match super::inspector::button_pair(ui, [("Add pictures\u{2026}", "PNG or KTX files", !reading), ("Add a folder\u{2026}", "Every PNG and KTX in it", !reading)]) {
                Some(0) => self.ask(Wants::PackImages, cx),
                Some(_) => self.ask(Wants::PackFolder, cx),
                None => {}
            }
        }
        let images = Arc::clone(&self.pack.images);
        let mut remove = None;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TALL - 2.0 * ui::theme::control() - 16.0), Sense::hover());
        ui.painter().rect_filled(rect, radius(), p.inset);
        let mut inside = ui.new_child(egui::UiBuilder::new().id_salt("pictures").max_rect(rect.shrink(space::XS)));
        let mut list = |ui: &mut egui::Ui| {
            if images.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(rect.height() * 0.5 - 40.0);
                    if reading {
                        ui.spinner();
                        return;
                    }
                    ui.label(Type::Strong.text("No pictures yet"));
                    ui.set_max_width(rect.width() - 32.0);
                    ui.label(Type::Caption.weak(if phone::HERE { "Add some. Each becomes a sprite named after its file." } else { "Add some, or drop them on the window. Each becomes a sprite named after its file." }));
                });
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("pack-images").auto_shrink(false).show_rows(ui, ui::theme::control(), images.len(), |ui, rows| {
                for i in rows {
                    let img = &images[i];
                    let (rect, r) = row(ui, false, ui::theme::control());
                    let x = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(16.0));
                    let xr = ui.interact(x, r.id.with("remove"), Sense::click()).on_hover_text("Remove");
                    paint_icon(ui.painter(), x.shrink(2.0), Icon::Close, if xr.hovered() { p.text } else { p.text_weak });
                    if xr.clicked() {
                        remove = Some(i);
                    }
                    let size = ui.painter().layout_no_wrap(format!("{} \u{d7} {}", img.width, img.height), Type::Caption.font(), p.text_weak);
                    let sx = x.left() - 6.0 - size.size().x;
                    ui.painter().galley(pos2(sx, rect.center().y - size.size().y * 0.5), size, p.text_weak);
                    paint_text(ui.painter(), pos2(rect.left() + 6.0, rect.center().y), &img.name, Type::Body.font(), p.text, sx - rect.left() - 12.0);
                }
            });
        };
        list(&mut inside);
        ui.horizontal(|ui| {
            let n = images.len();
            ui.label(Type::Caption.weak(if n == 1 { "1 picture".into() } else { format!("{n} pictures") }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(n > 0, egui::Button::new("Remove all").small()).clicked() {
                    self.pack.images = Arc::default();
                    self.pack.stale = true;
                }
            });
        });
        if let Some(i) = remove {
            Arc::make_mut(&mut self.pack.images).remove(i);
            self.pack.stale = true;
        }
    }

    fn pack_options(&mut self, ui: &mut egui::Ui, cx: &mut Cx, sheet: Option<&str>) {
        if let Some(name) = sheet {
            segmented(ui, &mut self.pack.into_sheet, &[(false, "New sheet"), (true, "Free space of the open one")]);
            ui.add(egui::Label::new(Type::Caption.weak(if self.pack.into_sheet { format!("Into {name}") } else { "The Export panel saves it with its Lua".into() })).truncate());
        }
        let new = !self.pack.into_sheet;
        let o = &mut cx.prefs.textures.atlas.pack;
        if new {
            property_with(ui, "Name", |ui| {
                let field = egui::TextEdit::singleline(&mut self.pack.name).hint_text("Atlas").desired_width(ui.available_width());
                ui.add(field).on_hover_text("The picture's name in the Lua");
            });
            property_with(ui, "Largest size", |ui| {
                egui::ComboBox::from_id_salt("pack-max").selected_text(format!("{} px", o.max_size)).width(ui.available_width()).show_ui(ui, |ui| {
                    for s in [128u32, 256, 512, 1024, 2048, 4096, 8192] {
                        ui.selectable_value(&mut o.max_size, s, format!("{s} px"));
                    }
                });
            });
            property_with(ui, "Place first", |ui| {
                egui::ComboBox::from_id_salt("pack-sort").selected_text(o.sort.label()).width(ui.available_width()).show_ui(ui, |ui| {
                    for s in PackSort::ALL {
                        ui.selectable_value(&mut o.sort, s, s.label());
                    }
                });
            });
        }
        property_with(ui, "Padding", |ui| {
            ui.add(egui::DragValue::new(&mut o.padding).range(0..=256).speed(0.1).suffix(" px")).on_hover_text("Empty pixels between sprites");
        });
        property_with(ui, "Extrude edges", |ui| {
            let tip = "Repeats edge pixels outwards, so neighbours never bleed in when the game scales a sprite";
            ui.add(egui::DragValue::new(&mut o.extrude).range(0..=64).speed(0.1).suffix(" px")).on_hover_text(tip);
        });
        toggle_row(ui, "Cut empty borders off", &mut o.trim);
        if new {
            toggle_row(ui, "Power of two, as in the game", &mut o.power_of_two);
            toggle_row(ui, "More sheets when one is full", &mut o.split);
        }
        ui.add_space(space::XS);
        if ui.add_enabled(*o != PackOptions::default(), egui::Button::new("Reset")).on_hover_text("Options as they were at first").clicked() {
            *o = PackOptions::default();
        }
    }

    fn pack_picture(&mut self, ui: &mut egui::Ui, sheet: Option<&str>) {
        let p = palette();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TALL - 30.0), Sense::hover());
        ui.painter().rect_filled(rect, radius(), p.inset);
        let say = |ui: &mut egui::Ui, text: &str| {
            let middle = Rect::from_center_size(rect.center(), vec2(rect.width() - 32.0, 60.0));
            ui.new_child(egui::UiBuilder::new().id_salt("say").max_rect(middle)).vertical_centered(|ui| hint(ui, text));
        };
        let w = &mut self.pack;
        let into = w.into_sheet;
        let mut caption = String::new();
        match &w.result {
            Some(Ok(preview)) => {
                let n = preview.info.len();
                w.page = w.page.min(n.saturating_sub(1));
                if let Some((info, tex)) = preview.info.get(w.page).zip(w.pictures.get(w.page)) {
                    let size = vec2(info.size.0 as f32, info.size.1 as f32);
                    let room = rect.shrink(space::S);
                    let k = (room.width() / size.x).min(room.height() / size.y);
                    let r = Rect::from_center_size(rect.center(), size * k);
                    checker(ui.ctx(), ui.painter(), r);
                    ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, p.outline), StrokeKind::Outside);
                    // Where the new sprites went.
                    for i in preview.insert.iter().flat_map(|i| &i.placed) {
                        let at = r.min + vec2(i.rect.x as f32, i.rect.y as f32) * k;
                        let q = Rect::from_min_size(at, vec2(i.rect.w as f32, i.rect.h as f32) * k);
                        ui.painter().rect_stroke(q, 0.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
                    }
                    caption = format!("{} \u{d7} {}, {:.0}% used", info.size.0, info.size.1, info.used * 100.0);
                    if n > 1 {
                        caption = format!("Sheet {} of {n}, {caption}", w.page + 1);
                    }
                }
            }
            Some(Err(_)) if into => say(ui, "Cut empty borders, use less padding, or make a new sheet."),
            Some(Err(_)) => say(ui, "Allow a larger size or more sheets, or remove some pictures."),
            None if w.images.is_empty() && into => say(ui, &format!("The pictures go where {} is empty.", sheet.unwrap_or("the sheet"))),
            None if w.images.is_empty() => say(ui, "The atlas appears here."),
            None => {
                let at = Rect::from_center_size(rect.center(), Vec2::splat(22.0));
                ui.new_child(egui::UiBuilder::new().id_salt("busy").max_rect(at)).add(egui::Spinner::new().size(20.0));
            }
        }
        ui.horizontal(|ui| {
            ui.set_min_height(ui::theme::control());
            ui.label(Type::Caption.weak(caption));
            let n = w.pictures.len();
            if n > 1 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::ChevronRight, "Next sheet").clicked() {
                        w.page = (w.page + 1).min(n - 1);
                    }
                    if icon_button(ui, Icon::ChevronLeft, "Previous sheet").clicked() {
                        w.page = w.page.saturating_sub(1);
                    }
                });
            }
        });
    }
}

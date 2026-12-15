//! The Sprite panel: the selected sprite's picture, name, crop, colour and Lua line, or what
//! several selected sprites share.

use super::canvas::{backdrop_colour, backdrops};
use super::list::{colour, small};
use super::{Ask, Editor, Rename, Tool, field, origin, sprites};
use crate::core::{Action, Cx};
use crate::sections::textures::parts::{checker, hex, mono, parse_hex};
use crate::sections::textures::prefs::Backdrop;
use egui::emath::GuiRounding;
use egui::{Align, Color32, Layout, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use sky_data::game::texture::atlas::PixelRect;
use sky_data::game::texture::atlas::doc::{ImageSource, Merge, Region};
use sky_data::game::texture::atlas::lua::{format_number, name_problem, region_line};
use sky_ui::icon::Icon;
use sky_ui::palette;
use sky_ui::theme::{RADIUS, Type, height, space};
use sky_ui::widgets::{empty_state, hint, property_row, property_with, section_label, segmented, toggle_row, toggle_switch};

const PREVIEW: f32 = 184.0;

/// The big picture of the selected sprite.
pub struct Preview {
    key: (PixelRect, Option<[u32; 3]>, usize),
    tex: egui::TextureHandle,
}

/// Two labelled numbers sharing a row.
fn number_pair(ui: &mut egui::Ui, fields: [(&str, &str, &mut f64, std::ops::RangeInclusive<f64>); 2], uv: bool) {
    property_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let w = ((ui.available_width() - space::M) * 0.5 - 26.0).floor();
        for (n, (label, tip, v, range)) in fields.into_iter().enumerate() {
            if n > 0 {
                ui.add_space(space::S);
            }
            let (r, _) = ui.allocate_exact_size(vec2(20.0, height::CONTROL), Sense::hover());
            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, Type::Body.font(), palette().text_weak);
            let d = egui::DragValue::new(v).range(range);
            let d = if uv {
                d.speed(0.0005).min_decimals(1).max_decimals(6)
            } else {
                d.speed(0.25).custom_formatter(|v, _| format_number((v * 100.0).round() / 100.0))
            };
            ui.add_sized([w, height::CONTROL], d).on_hover_text(tip);
        }
    });
}

/// Two buttons of equal width. Returns which was clicked.
pub(super) fn button_pair(ui: &mut egui::Ui, items: [(&str, &str, bool); 2]) -> Option<usize> {
    let mut hit = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        let w = ((ui.available_width() - space::S) * 0.5).floor();
        for (i, (text, tip, on)) in items.into_iter().enumerate() {
            let r = ui.add_enabled_ui(on, |ui| ui.add_sized([w, height::CONTROL], egui::Button::new(text).truncate())).inner;
            if r.on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                hit = Some(i);
            }
        }
    });
    hit
}

impl Editor {
    pub(super) fn nothing_selected(&mut self, ui: &mut egui::Ui) {
        if empty_state(ui, Icon::Select, "No sprite selected", "Click one on the sheet or in the list. Shift-drag on the sheet selects several.", Some("Add a sprite")) {
            self.tool = Tool::Add;
        }
    }

    /// The sprite on the chosen backdrop.
    fn preview(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let prefs = &mut cx.prefs.textures.atlas;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PREVIEW), Sense::hover());
        let painter = ui.painter_at(rect);
        if prefs.backdrop == Backdrop::Checker {
            checker(ui.ctx(), &painter, rect);
        } else {
            painter.rect_filled(rect, 0.0, backdrop_colour(prefs.backdrop, prefs.custom));
        }
        let shown = self.project.sheet().and_then(|s| {
            let (px, r) = (s.pixels()?, s.region(*self.selected.last()?)?);
            let tint = r.def.color.filter(|_| prefs.tints);
            let key = (s.rect(r), tint.map(|c| c.map(f32::to_bits)), std::sync::Arc::as_ptr(px) as usize);
            let fresh = self.preview.as_ref().is_some_and(|v| v.key == key);
            Some((key, (!fresh).then(|| small(px, r, tint.is_some(), PREVIEW * 2.0))))
        });
        match shown {
            Some((key, image)) => {
                let size = vec2(key.0.w as f32, key.0.h as f32);
                if let Some(image) = image {
                    let o = if size.max_elem() <= 64.0 { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR };
                    self.preview = Some(Preview { key, tex: ui.ctx().load_texture("atlas-preview", image, o) });
                }
                if let Some(v) = &self.preview {
                    let room = rect.size() - vec2(24.0, 24.0);
                    let k = (room.x / size.x).min(room.y / size.y);
                    // Small sprites grow in whole steps, so their pixels stay even.
                    let k = if k > 1.0 { k.floor().min(8.0) } else { k };
                    let at = Rect::from_center_size(rect.center(), size * k).round_to_pixels(ui.pixels_per_point());
                    // Where the crop ends.
                    painter.rect_stroke(at, 0.0, Stroke::new(1.0, p.accent.gamma_multiply(0.45)), StrokeKind::Outside);
                    painter.image(v.tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
            None => {
                let failed = self.project.sheet().is_some_and(|s| s.error.is_some());
                let text = if failed { "The sheet has no picture" } else { "Loading" };
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, Type::Body.font(), p.text_weak);
            }
        }
        property_row(ui, |ui| {
            backdrops(ui, prefs);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                toggle_switch(ui, "Tints", &mut prefs.tints).on_hover_text("Sprites in their Lua colour  T");
                ui.add_space(space::XS);
                ui.label(Type::Body.weak("Lua colour"));
            });
        });
    }

    pub(super) fn sprite_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx, asked: &mut Option<Ask>) {
        let Some(r) = self.primary().cloned() else { return };
        let Some((known, image)) = self.project.sheet().map(|s| (s.size_known, s.name.clone())) else { return };
        let has_image = self.has_image();
        self.preview(ui, cx);
        self.name_row(ui, cx, &r);

        section_label(ui, "Crop");
        self.position(ui, cx, &r, known);

        section_label(ui, "Colour");
        self.colour_row(ui, r.def.color);

        section_label(ui, "Lua");
        if let Some((short, full)) = origin(&r) {
            property_with(ui, "Read from", |ui| {
                if ui.add(egui::Link::new(short)).on_hover_text(format!("Show in its folder\n{full}")).clicked() {
                    cx.act(Action::Reveal(full.into()));
                }
            });
        }
        let mut def = r.def.clone();
        def.image = image;
        let p = palette();
        egui::Frame::new().fill(p.inset).corner_radius(RADIUS).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(mono(region_line(&def))).wrap().selectable(true));
        });
        ui.add_space(space::XS);
        match button_pair(ui, [("Copy the line", "Ctrl+C", true), ("Export as PNG", "Into the export folder, with the options of the Export panel", has_image)]) {
            Some(0) => *asked = Some(Ask::CopyLua),
            Some(_) => *asked = Some(Ask::Export),
            None => {}
        }
        section_label(ui, "Edit");
        self.edit_buttons(ui, asked);
    }

    /// The name, checked while it is typed and taken over when the field is left.
    fn name_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx, r: &Region) {
        let p = palette();
        if self.rename.id != r.id {
            self.rename = Rename { id: r.id, text: r.def.name.clone(), focus: false };
        }
        let mut problem: Option<String> = None;
        if self.rename.text != r.def.name {
            problem = name_problem(&self.rename.text).map(str::to_owned);
            if problem.is_none() && self.project.name_taken(&self.rename.text, Some(r.id)) {
                problem = Some(format!("Another sprite is already called {}.", self.rename.text));
            }
        }
        let out = property_with(ui, "Name", |ui| {
            let mut edit = egui::TextEdit::singleline(&mut self.rename.text).desired_width(ui.available_width());
            if problem.is_some() {
                edit = edit.text_color(p.error());
            }
            let mut out = edit.show(ui);
            if std::mem::take(&mut self.rename.focus) {
                out.response.request_focus();
                let end = egui::text::CCursor::new(self.rename.text.chars().count());
                out.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                out.state.store(ui.ctx(), out.response.id);
            }
            out.response
        });
        if out.lost_focus() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) || problem.is_some() {
                self.rename.text.clone_from(&r.def.name);
            } else if self.rename.text != r.def.name {
                let text = self.rename.text.clone();
                if let Err(e) = self.project.rename(r.id, &text) {
                    cx.notes.error(e);
                }
            }
        }
        if let Some(e) = problem {
            ui.add(egui::Label::new(Type::Caption.text(e).color(p.error())).wrap());
        } else if r.from.is_none()
            && let Some(home) = self.game.as_ref().and_then(|g| g.sprite_home(&r.def.name))
            && !matches!(self.project.sheet().map(|s| &s.source), Some(ImageSource::Game(s)) if *s == home)
        {
            // The game would see two sprites of one name.
            ui.add(egui::Label::new(Type::Caption.text(format!("The game already has a sprite of this name on {home}.")).color(p.warn())).wrap());
        }
    }

    fn position(&mut self, ui: &mut egui::Ui, cx: &mut Cx, r: &Region, known: bool) {
        let Some(size) = self.project.sheet().map(|s| s.size) else { return };
        let prefs = &mut cx.prefs.textures.atlas;
        property_with(ui, "Units", |ui| segmented(ui, &mut prefs.uv, &[(false, "Pixels"), (true, "UV")]));
        toggle_row(ui, "Snap to whole pixels", &mut prefs.snap);
        let (uv, snap) = (prefs.uv, prefs.snap);
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let px = r.def.px(size.0, size.1);
        let new = if uv {
            let before = [px[0] / w, px[1] / h, px[2] / w, px[3] / h];
            let [mut u0, mut v0, mut u1, mut v1] = before;
            number_pair(ui, [("u0", "Left edge", &mut u0, 0.0..=1.0), ("v0", "Top edge", &mut v0, 0.0..=1.0)], true);
            number_pair(ui, [("u1", "Right edge", &mut u1, 0.0..=1.0), ("v1", "Bottom edge", &mut v1, 0.0..=1.0)], true);
            // The edge being typed stops a pixel before the opposite one.
            (before != [u0, v0, u1, v1]).then(|| {
                let low = |new: f64, old: f64, other: f64| if new == old { old } else { new.min(other).max(0.0) };
                let high = |new: f64, old: f64, other: f64| if new == old { old } else { new.max(other).min(1.0) };
                [
                    low(u0, before[0], before[2] - 1.0 / w) * w,
                    low(v0, before[1], before[3] - 1.0 / h) * h,
                    high(u1, before[2], before[0] + 1.0 / w) * w,
                    high(v1, before[3], before[1] + 1.0 / h) * h,
                ]
            })
        } else {
            let before = [px[0], px[1], px[2] - px[0], px[3] - px[1]];
            let [mut x, mut y, mut rw, mut rh] = before;
            number_pair(ui, [("X", "Left edge in pixels", &mut x, 0.0..=(w - rw).max(0.0)), ("Y", "Top edge in pixels", &mut y, 0.0..=(h - rh).max(0.0))], false);
            number_pair(ui, [("W", "Width in pixels", &mut rw, 1.0..=(w - px[0]).max(1.0)), ("H", "Height in pixels", &mut rh, 1.0..=(h - px[1]).max(1.0))], false);
            (before != [x, y, rw, rh]).then_some([x, y, x + rw, y + rh])
        };
        if let Some(q) = new {
            self.edit_selected("Change crop", Merge::Field(field::POSITION), |r, _| {
                let q = if snap { q.map(f64::round) } else { q };
                r.def.set_px([q[0], q[1], q[2].max(q[0] + 1.0), q[3].max(q[1] + 1.0)], size.0, size.1);
            });
        }
        // The other way of saying it.
        let text = if uv {
            let q = r.def.pixel_rect(size.0, size.1);
            format!("{} \u{d7} {} pixels at {}, {}", q.w, q.h, q.x, q.y)
        } else {
            let [a, b, c, d] = r.def.uv.map(format_number);
            format!("UV {a}, {b} to {c}, {d}")
        };
        hint(ui, text);
        if !known {
            let text = format!("Pixels assume a picture of {} \u{d7} {}.", size.0, size.1);
            ui.add(egui::Label::new(Type::Caption.text(text).color(palette().warn())).wrap());
        }
    }

    /// Switch, picker and hex of the selected sprites' colour.
    fn colour_row(&mut self, ui: &mut egui::Ui, now: Option<[f32; 3]>) {
        let mut on = now.is_some();
        if toggle_row(ui, "Multiply by a colour", &mut on) {
            self.typed_hex = None;
            self.edit_selected("Change colour", Merge::No, |r, _| r.def.color = on.then(|| r.def.color.unwrap_or([1.0; 3])));
        }
        let Some(c) = now.filter(|_| on) else { return };
        property_with(ui, "Colour", |ui| {
            let mut rgb = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            let before = rgb;
            ui.color_edit_button_srgb(&mut rgb);
            let [r, g, b] = rgb;
            let mut text = self.typed_hex.clone().unwrap_or_else(|| hex([r, g, b, 255]));
            let field = egui::TextEdit::singleline(&mut text).font(egui::TextStyle::Monospace).desired_width(76.0).char_limit(7);
            let e = ui.add(field).on_hover_text("Red, green and blue as six hex digits");
            if e.changed()
                && let Some(c) = parse_hex(&text)
            {
                rgb = c;
            }
            // While typing the text is the user's; otherwise the colour's.
            self.typed_hex = e.has_focus().then_some(text);
            if rgb != before {
                let c = rgb.map(|v| f32::from(v) / 255.0);
                self.edit_selected("Change colour", Merge::Field(field::TINT), |r, _| r.def.color = Some(c));
            }
        });
    }

    fn edit_buttons(&mut self, ui: &mut egui::Ui, asked: &mut Option<Ask>) {
        let image = self.has_image();
        match button_pair(ui, [("Duplicate", "Ctrl+D", true), ("Trim", "Shrink the crop to the visible pixels", image)]) {
            Some(0) => *asked = Some(Ask::Duplicate),
            Some(_) => *asked = Some(Ask::Trim),
            None => {}
        }
        match button_pair(ui, [("Show on the sheet", "Shift+F", true), ("Delete", "Delete", true)]) {
            Some(0) => *asked = Some(Ask::Show),
            Some(_) => *asked = Some(Ask::Delete),
            None => {}
        }
    }

    pub(super) fn several_panel(&mut self, ui: &mut egui::Ui, _cx: &mut Cx, asked: &mut Option<Ask>) {
        let p = palette();
        let Some(s) = self.project.sheet() else { return };
        let list: Vec<&Region> = self.selected.iter().filter_map(|&id| s.region(id)).collect();
        let area: u64 = list.iter().map(|r| s.rect(r)).map(|r| u64::from(r.w) * u64::from(r.h)).sum();
        let share = area as f64 * 100.0 / (f64::from(s.size.0) * f64::from(s.size.1));
        let first = list.first().and_then(|r| r.def.color);
        let mixed = list.iter().any(|r| r.def.color != first);
        let colours: Vec<[f32; 3]> = list.iter().filter_map(|r| r.def.color).take(6).collect();
        let n = list.len();
        ui.label(Type::Title.text(format!("{} selected", sprites(n))));
        hint(ui, format!("{share:.1}% of the sheet"));
        section_label(ui, "Colour");
        if mixed {
            property_row(ui, |ui| {
                for c in colours {
                    let (q, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    ui.painter().rect(q, 2.0, colour(c), Stroke::new(1.0, p.outline), StrokeKind::Inside);
                }
                ui.label(Type::Body.weak("Different"));
            });
            match button_pair(ui, [("Give all one colour", "White at first, to be changed here", true), ("Remove colours", "Sprites are drawn as they are stored", true)]) {
                Some(0) => self.edit_selected("Change colour", Merge::No, |r, _| r.def.color = Some([1.0; 3])),
                Some(_) => self.edit_selected("Change colour", Merge::No, |r, _| r.def.color = None),
                None => {}
            }
        } else {
            self.colour_row(ui, first);
        }
        section_label(ui, "Edit");
        self.edit_buttons(ui, asked);
        section_label(ui, "Export");
        match button_pair(ui, [("Copy Lua lines", "Ctrl+C", true), ("Export as PNG", "Into the export folder, with the options of the Export panel", self.has_image())]) {
            Some(0) => *asked = Some(Ask::CopyLua),
            Some(_) => *asked = Some(Ask::Export),
            None => {}
        }
    }
}

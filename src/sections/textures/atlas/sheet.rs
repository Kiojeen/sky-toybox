//! The Sheet panel (picture, Lua files, space) and the Export panel (sprites as pictures,
//! crops and colours as text).

use super::inspector::button_pair;
use super::jobs::Wants;
use super::{Editor, ExportSet, source_text, sprites};
use crate::core::{Action, Cx};
use crate::sections::textures::output::folder_row;
use data::game::texture::atlas::doc::{ImageSource, new_id};
use data::game::texture::atlas::lua::name_problem;
use data::game::texture::atlas::sheet::{MAX_SPRITE, NAME_FIELDS, SpriteExport, sprite_file_name};
use ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{hint, property, property_with, section_label, segmented, toggle_row};
use std::path::Path;
use std::sync::Arc;

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}

/// A file as a link that shows it in its folder.
fn file_link(ui: &mut egui::Ui, cx: &mut Cx, key: &str, text: &str, path: &Path) {
    property_with(ui, key, |ui| {
        if ui.add(egui::Link::new(text)).on_hover_text(format!("Show in its folder\n{}", path.display())).clicked() {
            cx.act(Action::Reveal(path.to_path_buf()));
        }
    });
}

impl Editor {
    pub(super) fn sheet_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let p = palette();
        let Some(s) = self.project.sheet() else { return };
        let (uid, name, size, known, edited) = (s.uid, s.name.clone(), s.size, s.size_known, s.edited());
        let (source, label, kind, count) = (s.source.clone(), source_text(s), s.pixels().map(|x| x.kind), s.regions().len());
        let path = match (&source, &s.loaded) {
            (_, Some(l)) => l.path.clone(),
            (ImageSource::File(f), _) => Some(f.clone()),
            _ => None,
        };
        let mut files: Vec<(Arc<str>, usize)> = Vec::new();
        for f in s.regions().iter().filter_map(|r| r.from.as_ref()) {
            match files.iter_mut().find(|(g, _)| g == f) {
                Some((_, n)) => *n += 1,
                None => files.push((Arc::clone(f), 1)),
            }
        }
        let has_image = self.has_image();

        ui.add(egui::Label::new(Type::Title.text(&name)).truncate());
        hint(ui, if edited { "Edited here. The game's own files stay as they are." } else { "As in its files" });
        section_label(ui, "Picture");
        if !matches!(source, ImageSource::Game(_)) {
            property_with(ui, "Lua name", |ui| {
                let mut text = name.clone();
                let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(ui.available_width()));
                if r.on_hover_text("What image = \"\u{2026}\" says in the Lua. The file can be called something else.").changed()
                    && name_problem(&text).is_none()
                    && let Some(s) = self.project.by_uid(uid)
                {
                    (s.name, s.revision) = (text, new_id());
                }
            });
        }
        match &path {
            Some(f) => file_link(ui, cx, "File", &label, f),
            None => property(ui, "File", label),
        }
        property(ui, "Size", if known { format!("{} \u{d7} {}", size.0, size.1) } else { "Unknown without the picture".into() });
        if let Some(k) = kind {
            property(ui, "Stored as", k.label());
        }
        if (!known || matches!(source, ImageSource::File(_) | ImageSource::Missing)) && icon_text_button(ui, Icon::Folder, "Choose another picture\u{2026}").clicked() {
            self.ask(Wants::Image(uid), cx);
        }

        section_label(ui, "Sprites");
        property(ui, "Count", count.to_string());
        for (f, n) in &files {
            let path = Path::new(&**f);
            let text = if files.len() > 1 { format!("{} ({n})", file_name(path)) } else { file_name(path) };
            file_link(ui, cx, "Lua file", &text, path);
        }
        let problems: usize = self.problems.iter().map(|f| f.issues.len()).sum();
        if problems > 0 {
            property_with(ui, "Problems", |ui| {
                ui.label(Type::Body.text(problems.to_string()).color(p.warn()));
                if ui.button("Show them").clicked() {
                    self.show_problems = true;
                }
            });
        }
        match button_pair(ui, [("Find sprites\u{2026}", "By the transparent space around them", has_image), ("Add pictures\u{2026}", "Pack loose pictures into this sheet's free space", has_image)]) {
            Some(0) => self.detect.open = true,
            Some(_) => (self.pack.open, self.pack.into_sheet) = (true, true),
            None => {}
        }
        match button_pair(ui, [("Import Lua\u{2026}", "Read sprites from a Lua file into this sheet", true), ("Paste Lua\u{2026}", "Ctrl+V on the sheet", true)]) {
            Some(0) => self.ask(Wants::Lua, cx),
            Some(_) => self.paste.show(),
            None => {}
        }

        section_label(ui, "Space");
        if let Some((share, largest)) = self.unused().map(|u| (u.share, u.largest)) {
            property_with(ui, "Used", |ui| {
                let used = (1.0 - share).clamp(0.0, 1.0);
                let w = (ui.available_width() - 56.0).max(40.0);
                ui::widgets::progress_bar(ui, w, Some(used)).on_hover_text("Share of the sheet inside some sprite");
                ui.label(Type::Body.text(format!("{:.1}%", used * 100.0)));
            });
            property(ui, "Largest gap", largest.map_or("None".into(), |l| format!("{} \u{d7} {} at {}, {}", l.w, l.h, l.x, l.y)));
        }
        toggle_row(ui, "Mark unused space", &mut self.show_unused);

        section_label(ui, "This sheet");
        match button_pair(ui, [("Revert all edits", "Back to how the sheet was opened. Undo brings the edits back.", edited), ("Close the sheet", "Remove it from the atlas project", true)]) {
            Some(0) => {
                if let Some(s) = self.project.sheet_mut() {
                    s.revert();
                    self.view.fit = true;
                }
            }
            Some(_) => self.close_sheet(uid, cx),
            None => {}
        }
        if self.project.sheets.len() > 1 && ui.button("Close every sheet").on_hover_text("Start again with nothing open").clicked() {
            self.start_over(cx);
        }
        let recent = cx.prefs.textures.atlas.recent.clone();
        if !recent.is_empty() {
            section_label(ui, "Recent atlas projects");
            for f in &recent {
                if ui.add(egui::Link::new(file_name(f))).on_hover_text(f.display().to_string()).clicked() {
                    if f.exists() {
                        self.open_project(f.clone(), cx);
                    } else {
                        cx.prefs.textures.atlas.recent.retain(|r| r != f);
                        cx.notes.error(format!("{} is gone", file_name(f)));
                    }
                }
            }
        }
    }

    /// Region ids the Export panel writes.
    fn export_ids(&mut self, cx: &Cx) -> Vec<u64> {
        match self.export_set {
            ExportSet::Selected => self.selected.clone(),
            ExportSet::Shown => self.order(cx),
            ExportSet::All => self.project.sheet().map(|s| s.regions().iter().map(|r| r.id).collect()).unwrap_or_default(),
        }
    }

    /// The selection when there is one, else what the Export panel says.
    pub fn export_now(&mut self, cx: &mut Cx) {
        let ids = if self.selected.is_empty() { self.export_ids(cx) } else { self.selected.clone() };
        self.export(&ids, cx);
    }

    pub(super) fn export_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let shown = self.order(cx).len();
        let picked = self.selected.len();
        let total = self.project.sheet().map_or(0, |s| s.regions().len());
        if shown == total && self.export_set == ExportSet::Shown {
            self.export_set = ExportSet::All;
        }
        section_label(ui, "Sprites as PNG");
        property_with(ui, "Which", |ui| {
            let (all, listed, selected) = (format!("All {total}"), format!("Listed {shown}"), format!("Selected {picked}"));
            let mut options = vec![(ExportSet::All, all.as_str())];
            if shown != total {
                options.push((ExportSet::Shown, &listed));
            }
            options.push((ExportSet::Selected, &selected));
            segmented(ui, &mut self.export_set, &options);
        });
        let ids = self.export_ids(cx);
        let has_image = self.has_image();
        let Some(s) = self.project.sheet() else { return };
        let first = ids.first().and_then(|&id| s.region(id)).map(|r| {
            let mut d = r.def.clone();
            d.image.clone_from(&s.name);
            (d, s.rect(r))
        });
        let o = &mut cx.prefs.textures.atlas.export;
        property_with(ui, "Colour", |ui| {
            segmented(ui, &mut o.tint, &[(true, "As in the Lua"), (false, "As stored")]);
        });
        property_with(ui, "Scale", |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add(egui::DragValue::new(&mut o.scale).range(0.05..=16.0).speed(0.01).max_decimals(2).suffix(" \u{d7}"));
            for (k, label) in [(0.5f32, "\u{bd}"), (1.0, "1"), (2.0, "2"), (4.0, "4")] {
                if ui.add(egui::Button::selectable(o.scale == k, label).min_size(egui::vec2(24.0, 20.0))).clicked() {
                    o.scale = k;
                }
            }
        });
        ui.add_enabled_ui(o.scale != 1.0, |ui| {
            property_with(ui, "Edges", |ui| segmented(ui, &mut o.nearest, &[(false, "Smooth"), (true, "Hard pixels")]));
        });
        property_with(ui, "Padding", |ui| {
            ui.add(egui::DragValue::new(&mut o.padding).range(0..=1024).speed(0.2).suffix(" px")).on_hover_text("Transparent border added on each side");
        });
        toggle_row(ui, "Cut empty borders off", &mut o.trim);
        toggle_row(ui, "Centre on a power of two canvas", &mut o.power_of_two);
        property_with(ui, "File names", |ui| {
            let w = ui.available_width() - ui::icon::icon_side(ui.ctx()) - space::S;
            ui.add(egui::TextEdit::singleline(&mut o.pattern).font(egui::TextStyle::Monospace).desired_width(w));
            let r = icon_button(ui, Icon::Plus, "Add a field");
            egui::Popup::menu(&r).show(|ui| {
                for (key, what) in NAME_FIELDS {
                    if ui.add(egui::Button::new(what).shortcut_text(key)).clicked() {
                        o.pattern.push_str(key);
                        ui.close();
                    }
                }
            });
        });
        // One line always, so the panel keeps still.
        let example = first.map_or("No sprite chosen".to_owned(), |(d, rect)| {
            let side = |v: u32| ((v as f32 * o.scale).round() as u32).clamp(1, MAX_SPRITE);
            let size = if o.trim || o.padding > 0 || o.power_of_two { String::new() } else { format!(", {} \u{d7} {}", side(rect.w), side(rect.h)) };
            format!("{}.png{size}", sprite_file_name(&o.pattern, &d, 0, rect))
        });
        ui.add(egui::Label::new(Type::Caption.weak(&example)).truncate()).on_hover_text(&example);
        let changed = *o != SpriteExport::default();
        if folder_row(ui, cx) {
            self.ask(Wants::ExportFolder, cx);
        }
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            let busy = self.job.is_some();
            let label = format!("Export {}", sprites(ids.len()));
            let tip = if ids.is_empty() { "No sprite is chosen" } else if !has_image { "The sheet has no picture yet" } else { "Wait for the running export" };
            let on = !ids.is_empty() && has_image && !busy;
            let r = ui.add_enabled_ui(on, |ui| primary_button(ui, Icon::Export, &label)).inner;
            if r.on_hover_text("Ctrl+E").on_disabled_hover_text(tip).clicked() {
                self.export(&ids, cx);
            }
            if ui.add_enabled(changed, egui::Button::new("Reset")).on_hover_text("Options as they were at first").clicked() {
                cx.prefs.textures.atlas.export = SpriteExport::default();
            }
        });

        section_label(ui, "Save the atlas");
        let sheets = self.project.sheets.len();
        self.all_sheets &= sheets > 1;
        if sheets > 1 {
            property_with(ui, "Text of", |ui| {
                let all = format!("All {sheets} sheets");
                segmented(ui, &mut self.all_sheets, &[(false, "This sheet"), (true, &all)]);
            });
        }
        let all = self.all_sheets;
        let lua = "resource \"ImageRegion\" lines with each crop and colour, as the game writes them";
        match button_pair(ui, [("Picture and Lua\u{2026}", "This sheet as a PNG, and its Lua beside it", has_image), ("Lua\u{2026}", lua, true)]) {
            Some(0) => self.ask(Wants::SaveBoth, cx),
            Some(_) => self.ask(Wants::SaveLua { all }, cx),
            None => {}
        }
        match button_pair(ui, [("Picture\u{2026}", "This sheet as a PNG with ordinary transparency", has_image), ("JSON\u{2026}", "Names, UVs, pixels and colours", true)]) {
            Some(0) => self.ask(Wants::SaveSheet, cx),
            Some(_) => self.ask(Wants::SaveJson { all }, cx),
            None => {}
        }
        if icon_text_button(ui, Icon::Copy, "Copy the Lua").on_hover_text("The text of the whole file").clicked() {
            cx.ctx.copy_text(self.definitions(all, false).replace("\r\n", "\n"));
            cx.notes.info("Copied the Lua");
        }
    }
}

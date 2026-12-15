//! The editor's dialogs: finding sprites, reading Lua, problems in a Lua file, and the
//! question about unsaved changes.

use super::{Confirm, Editor, sprites};
use crate::core::Cx;
use egui::{Align, Layout, Rect, pos2, vec2};
use sky_data::game::texture::atlas::PixelRect;
use sky_data::game::texture::atlas::doc::{Merge, Region};
use sky_data::game::texture::atlas::lua::{LuaAtlas, LuaIssue, RegionDef, Severity, parse_lua};
use sky_data::game::texture::atlas::pixels::DetectOptions;
use sky_data::game::texture::atlas::project::clean_name;
use sky_ui::icon::{Icon, icon_button, primary_button};
use sky_ui::palette;
use sky_ui::theme::{Type, space};
use sky_ui::widgets::{ValueFormat, hint, property_with, section_label, segmented, slider_row, toggle_row};
use std::path::PathBuf;
use std::sync::Arc;

pub struct DetectWindow {
    pub open: bool,
    /// Leave sprites that already have a region alone.
    pub skip: bool,
    prefix: String,
    pub rects: Vec<PixelRect>,
    pub running: bool,
    /// What `rects` was found for.
    pub done: Option<((u64, u64), DetectOptions, bool)>,
}

impl Default for DetectWindow {
    fn default() -> Self {
        Self { open: false, skip: true, prefix: "Sprite_".into(), rects: Vec::new(), running: false, done: None }
    }
}

impl DetectWindow {
    /// What was found belongs to a sheet that is not shown any more.
    pub fn forget(&mut self) {
        self.rects.clear();
        self.done = None;
    }
}

#[derive(Default)]
pub struct PasteWindow {
    pub open: bool,
    text: String,
    file: Option<PathBuf>,
    parsed: Option<LuaAtlas>,
    replace: bool,
    /// Image of the Lua to read, when it has several.
    from: Option<String>,
    focus: bool,
}

impl PasteWindow {
    /// An empty window to paste into.
    pub fn show(&mut self) {
        if !self.open {
            *self = Self { open: true, focus: true, replace: self.replace, ..Self::default() };
        }
    }

    pub fn load(&mut self, file: Option<PathBuf>, text: String) {
        *self = Self { open: true, parsed: Some(parse_lua(&text)), text, file, replace: self.replace, ..Self::default() };
    }

    /// Image of the Lua the sheet called `sheet` takes its sprites from.
    fn image(&self, sheet: &str) -> Option<String> {
        let images = &self.parsed.as_ref()?.images;
        self.from.clone().filter(|f| images.contains(f)).or_else(|| images.iter().find(|i| i.eq_ignore_ascii_case(sheet)).or(images.first()).cloned())
    }
}

fn frame() -> egui::Frame {
    let p = palette();
    egui::Frame::new().fill(p.region).stroke(egui::Stroke::new(1.0, p.outline)).corner_radius(6.0).inner_margin(space::L)
}

/// A title with a close button at its right. Returns true when that was clicked.
fn heading(ui: &mut egui::Ui, title: &str) -> bool {
    let hit = ui
        .horizontal(|ui| {
            ui.label(Type::Title.text(title));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| icon_button(ui, Icon::Close, "Close  Esc").clicked()).inner
        })
        .inner;
    ui.add_space(space::S);
    hit
}

/// A dialog over the window. Returns true when it should close.
pub(super) fn dialog(ctx: &egui::Context, id: &str, title: &str, width: f32, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let m = egui::Modal::new(egui::Id::unique(id)).frame(frame()).show(ctx, |ui| {
        ui.set_width(width);
        let hit = heading(ui, title);
        add(ui);
        hit
    });
    m.inner || m.should_close()
}

/// Cancel and the main button at the right, with room for a message at the left.
/// Returns (main, cancel).
pub(super) fn footer(ui: &mut egui::Ui, icon: Icon, primary: &str, enabled: bool, left: impl FnOnce(&mut egui::Ui)) -> (bool, bool) {
    let mut out = (false, false);
    // A fixed height: a bare right-to-left layout would take all the room below.
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 26.0), Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = space::S;
        out.0 = ui.add_enabled_ui(enabled, |ui| primary_button(ui, icon, primary)).inner.clicked();
        out.1 = ui.add(egui::Button::new("Cancel").min_size(vec2(72.0, 24.0))).clicked();
        ui.with_layout(Layout::left_to_right(Align::Center), left);
    });
    out
}

/// `line 12  message` in the colour of how bad it is.
fn issue(ui: &mut egui::Ui, i: &LuaIssue) {
    let p = palette();
    let c = if i.severity == Severity::Error { p.error() } else { p.warn() };
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(56.0, 18.0), egui::Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, format!("Line {}", i.line), Type::Caption.font(), c);
        ui.add(egui::Label::new(Type::Body.text(&i.message)).wrap());
    });
}

fn whole(ui: &mut egui::Ui, key: &str, tip: &str, v: &mut u32, range: std::ops::RangeInclusive<f32>, default: u32, unit: &'static str) {
    let mut f = *v as f32;
    let (low, high) = (*range.start(), *range.end());
    let r = ui.scope(|ui| slider_row(ui, key, &mut f, range, default as f32, ValueFormat::unit(0, unit)));
    r.response.on_hover_text(tip);
    if r.inner {
        *v = f.round().clamp(low, high) as u32;
    }
}

impl Editor {
    pub(super) fn windows(&mut self, cx: &mut Cx) {
        self.pack_window(cx);
        self.paste_window(cx);
        self.problems_window(cx);
        self.confirm_window(cx);
    }

    /// Finding sprites: a card in the canvas' corner, so the result on the sheet stays visible.
    pub(super) fn detect_card(&mut self, cx: &mut Cx, canvas: Rect) {
        if !self.detect.open {
            return;
        }
        let Some((key, ready)) = self.project.sheet().map(|s| ((s.uid, s.revision), s.pixels().is_some())) else {
            self.detect.open = false;
            return;
        };
        let (mut go, mut cancel) = (false, false);
        let width = 320.0f32.min(canvas.width() - 24.0);
        let at = pos2(canvas.right() - space::M, canvas.top() + 36.0 + space::M);
        egui::Area::new(egui::Id::unique("atlas-detect")).fixed_pos(at).pivot(egui::Align2::RIGHT_TOP).order(egui::Order::Middle).show(cx.ctx, |ui| {
            frame().inner_margin(space::M).show(ui, |ui| {
                ui.set_width(width - 2.0 * space::M);
                cancel = heading(ui, "Find sprites");
                let o = &mut cx.prefs.textures.atlas.detect;
                let d = DetectOptions::default();
                let mut threshold = u32::from(o.threshold);
                whole(ui, "Visible from", "Pixels fainter than this do not count, from 0 to 254", &mut threshold, 0.0..=254.0, u32::from(d.threshold), "");
                o.threshold = threshold.min(254) as u8;
                whole(ui, "Join parts", "Parts this close together are one sprite", &mut o.gap, 0.0..=64.0, d.gap, " px");
                whole(ui, "Smallest", "Smaller specks are ignored", &mut o.min_size, 1.0..=128.0, d.min_size, " px");
                whole(ui, "Margin", "Room kept around each sprite", &mut o.margin, 0.0..=32.0, d.margin, " px");
                property_with(ui, "Names", |ui| {
                    let w = ui.available_width();
                    ui.add(egui::TextEdit::singleline(&mut self.detect.prefix).desired_width(w)).on_hover_text("Each gets a number after this")
                });
                toggle_row(ui, "Skip sprites that have a frame", &mut self.detect.skip);
                ui.add_space(space::S);
                let d = &self.detect;
                let current = d.done == Some((key, cx.prefs.textures.atlas.detect, d.skip));
                let n = d.rects.len();
                let label = if n == 0 || !current { "Add sprites".to_owned() } else { format!("Add {}", sprites(n)) };
                let (add, leave) = footer(ui, Icon::Plus, &label, current && n > 0, |ui| {
                    if !ready {
                        ui.label(Type::Body.weak("Loading"));
                    } else if !current {
                        ui.spinner();
                    } else if n == 0 {
                        ui.label(Type::Body.text("None found").color(palette().warn()));
                    }
                });
                (go, cancel) = (add, cancel || leave);
            });
        });
        self.detect.open = !cancel;
        let d = &self.detect;
        if d.open && ready && !d.running && d.done != Some((key, cx.prefs.textures.atlas.detect, d.skip)) {
            self.find_sprites(cx);
        }
        if go {
            self.add_found(cx);
        }
    }

    pub(super) fn add_found(&mut self, cx: &mut Cx) {
        let rects = std::mem::take(&mut self.detect.rects);
        let prefix = clean_name(&self.detect.prefix);
        let Some((image, size)) = self.project.sheet().map(|s| (s.name.clone(), s.size)) else { return };
        // Sprite_001, Sprite_002 and so on, after the highest one there is.
        let mut next = 1;
        let mut new: Vec<Region> = Vec::with_capacity(rects.len());
        for r in &rects {
            let name = loop {
                let n = format!("{prefix}{next:03}");
                next += 1;
                if !self.project.name_taken(&n, None) {
                    break n;
                }
            };
            new.push(Region::new(RegionDef::from_pixels(&name, &image, *r, size.0, size.1)));
        }
        self.selected = new.iter().map(|r| r.id).collect();
        self.reveal = true;
        self.detect.open = false;
        let n = new.len();
        if let Some(s) = self.project.sheet_mut() {
            s.edit("Find sprites", Merge::No, |list| list.extend(new));
        }
        cx.notes.info(format!("Added {}", sprites(n)));
    }

    fn paste_window(&mut self, cx: &mut Cx) {
        if !self.paste.open {
            return;
        }
        let Some(sheet) = self.project.sheet().map(|s| s.name.clone()) else {
            // Nothing to read into: a file opens as sheets of its own.
            let file = self.paste.file.take();
            self.paste = PasteWindow::default();
            match file {
                Some(f) => self.open_files(vec![f], cx),
                None => cx.notes.info("Open an atlas first, then paste its Lua"),
            }
            return;
        };
        let p = palette();
        let (mut go, mut cancel) = (false, false);
        let closed = dialog(cx.ctx, "atlas-paste", "Read sprites from Lua", 560.0, |ui| {
            let w = &mut self.paste;
            if let Some(f) = &w.file {
                ui.add(egui::Label::new(Type::Strong.text(f.file_name().unwrap_or_default().to_string_lossy())).truncate()).on_hover_text(f.display().to_string());
            } else {
                egui::ScrollArea::vertical().id_salt("paste-lua").max_height(200.0).min_scrolled_height(200.0).show(ui, |ui| {
                    let r = ui.add(
                        egui::TextEdit::multiline(&mut w.text)
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(12)
                            .desired_width(f32::INFINITY)
                            .hint_text("resource \"ImageRegion\" \"Name\" { image = \"Atlas\", uv = { 0, 0, 0.5, 0.5 } }"),
                    );
                    if std::mem::take(&mut w.focus) {
                        r.request_focus();
                    }
                    if r.changed() {
                        w.parsed = (!w.text.trim().is_empty()).then(|| parse_lua(&w.text));
                    }
                });
            }
            ui.add_space(space::S);
            let image = w.image(&sheet);
            let mut count = 0;
            if let Some(a) = &w.parsed {
                count = image.as_ref().map_or(0, |i| a.regions_of(i).count());
                if a.images.len() > 1 {
                    property_with(ui, "Sprites of", |ui| {
                        let mut pick = image.clone().unwrap_or_default();
                        egui::ComboBox::from_id_salt("paste-image").selected_text(&pick).width(240.0).show_ui(ui, |ui| {
                            for i in &a.images {
                                ui.selectable_value(&mut pick, i.clone(), format!("{i} ({})", a.regions_of(i).count()));
                            }
                        });
                        if Some(&pick) != image.as_ref() {
                            w.from = Some(pick);
                        }
                    });
                    hint(ui, format!("This Lua cuts up {} pictures. Open the file to get a sheet for each.", a.images.len()));
                }
                if !a.issues.is_empty() {
                    egui::ScrollArea::vertical().id_salt("paste-issues").max_height(90.0).show(ui, |ui| a.issues.iter().for_each(|i| issue(ui, i)));
                }
            }
            property_with(ui, "Same names", |ui| segmented(ui, &mut w.replace, &[(false, "Update, and add new ones"), (true, "Replace every sprite")]));
            ui.add_space(space::S);
            let label = if count > 0 { format!("Read {}", sprites(count)) } else { "Read sprites".into() };
            (go, cancel) = footer(ui, Icon::Import, &label, count > 0, |ui| {
                let text = match &w.parsed {
                    Some(a) if a.regions.is_empty() => Type::Body.text("No sprites in this text").color(p.warn()),
                    Some(_) => Type::Body.weak(format!("Into {sheet}")),
                    None => Type::Body.weak(""),
                };
                ui.add(egui::Label::new(text).truncate());
            });
        });
        if go {
            self.read_pasted(&sheet, cx);
        } else if cancel || closed {
            self.paste = PasteWindow { replace: self.paste.replace, ..PasteWindow::default() };
        }
    }

    fn read_pasted(&mut self, sheet: &str, cx: &mut Cx) {
        let w = std::mem::take(&mut self.paste);
        self.paste.replace = w.replace;
        let (Some(image), Some(a), Some(s)) = (w.image(sheet), &w.parsed, self.project.sheet_mut()) else { return };
        let mut defs: Vec<RegionDef> = a.regions_of(&image).cloned().collect();
        if w.file.is_none() {
            // Line numbers of pasted text point nowhere.
            defs.iter_mut().for_each(|d| d.line = None);
        }
        let from: Option<Arc<str>> = w.file.as_ref().map(|f| f.display().to_string().into());
        let (updated, added) = s.import(defs, from.as_ref(), w.replace);
        cx.notes.info(if w.replace { format!("Read {}", sprites(added)) } else { format!("Added {}, updated {updated}", sprites(added)) });
    }

    fn problems_window(&mut self, cx: &Cx) {
        if !self.show_problems {
            return;
        }
        let closed = dialog(cx.ctx, "atlas-problems", "Problems in the Lua", 520.0, |ui| {
            hint(ui, "Entries with an error were left out. Everything else was read.");
            egui::ScrollArea::vertical().id_salt("atlas-problem-list").max_height(320.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for f in &self.problems {
                    section_label(ui, &std::path::Path::new(&f.file).file_name().unwrap_or_default().to_string_lossy());
                    f.issues.iter().for_each(|i| issue(ui, i));
                }
            });
            ui.add_space(space::S);
            if ui.button("Copy the list").clicked() {
                let lines = self.problems.iter().flat_map(|f| f.issues.iter().map(move |i| format!("{}:{}: {}", f.file, i.line, i.message)));
                cx.ctx.copy_text(lines.collect::<Vec<_>>().join("\n"));
            }
        });
        self.show_problems = !closed;
    }

    fn confirm_window(&mut self, cx: &mut Cx) {
        let Some(what) = self.confirm.clone() else { return };
        let one = matches!(what, Confirm::CloseSheet(_));
        let name = match &what {
            Confirm::CloseSheet(uid) => self.project.by_uid(*uid).map(|s| s.name.clone()).unwrap_or_default(),
            _ => self.project.path.as_deref().and_then(|p| p.file_stem()).map_or_else(|| "your atlas".into(), |s| s.to_string_lossy().into_owned()),
        };
        let title = if one { format!("Close {name}?") } else { format!("Save changes to {name}?") };
        let text = if one { "Its edits are not saved. The game's own files stay as they are." } else { "Your atlas edits are lost if you do not save them." };
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let closed = dialog(cx.ctx, "atlas-confirm", &title, 400.0, |ui| {
            ui.label(Type::Body.weak(text));
            ui.add_space(space::M);
            (save, cancel) = footer(ui, Icon::Save, "Save", true, |ui| {
                discard = ui.add(egui::Button::new(if one { "Close without saving" } else { "Do not save" }).min_size(vec2(96.0, 24.0))).clicked();
            });
        });
        if save {
            self.confirm = None;
            self.after_save = Some(what);
            self.save(false, cx);
        } else if discard {
            self.confirm = None;
            self.confirmed(what, cx);
        } else if cancel || closed {
            self.confirm = None;
        }
    }
}

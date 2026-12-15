//! Exports: the open texture, marked ones, everything listed, sprite sheets and the clipboard.
//! Files are written by jobs; nothing on disk is replaced unless the user named it.

use super::Textures;
use super::load::NormalView;
use super::parts::channel_choice;
use crate::core::{Action, Cx, Job, Pick, jobs, pick, pixels};
use anyhow::Result;
use egui::{Align, Layout, vec2};
use sky_data::game::texture::atlas::ensure_outside_install;
use sky_data::game::texture::channels::{Channel, Content};
use sky_data::game::texture::decode::{self, TexCache};
use sky_data::game::texture::edits::Rgba;
use sky_data::game::texture::save::{self, ChannelChoice, MipChoice, NameParts, Options};
use sky_ui::icon::{Icon, icon_button, icon_text_button, primary_button};
use sky_ui::theme::{Type, height, space};
use sky_ui::widgets::{StatusKind, empty_state, hint, property_row, property_with, section_label, segmented, status_box, toggle_row};
use sky_ui::palette;
use std::path::{Path, PathBuf};

/// Sprites on a sheet are at most this large, in pixels, with a gap between them.
const CELL: u32 = 256;
const CELL_GAP: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BatchScope {
    Marked,
    #[default]
    Listed,
    Favourites,
    Everything,
}

/// Files written, and what went wrong.
type Written = (Vec<PathBuf>, Vec<String>);

pub struct Output {
    pub opts: Options,
    /// Keep the adjustments when another texture is opened, and use them in batches.
    pub keep_edits: bool,
    pub batch: bool,
    scope: BatchScope,
    as_sheet: bool,
    columns: u32,
    pub(super) job: Option<Job<Written>>,
    folder: Option<Pick>,
    save_as: Option<Pick>,
    copying: Option<Job<(Option<arboard::Clipboard>, (u32, u32))>>,
    clipboard: Option<arboard::Clipboard>,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            opts: Options::default(),
            keep_edits: false,
            batch: false,
            scope: BatchScope::default(),
            as_sheet: false,
            columns: 8,
            job: None,
            folder: None,
            save_as: None,
            copying: None,
            clipboard: None,
        }
    }
}

impl Textures {
    /// Takes in finished exports and answered dialogs. Runs in every section.
    pub(super) fn poll_output(&mut self, cx: &mut Cx) {
        if let Some(done) = jobs::take(&mut self.out.job) {
            match done {
                Ok((files, errors)) => report(cx, &files, &errors),
                Err(e) => cx.notes.error(format!("Nothing was exported: {e:#}")),
            }
        }
        if let Some(done) = jobs::take(&mut self.out.copying) {
            match done {
                Ok((clip, (w, h))) => {
                    self.out.clipboard = clip;
                    cx.notes.info(format!("Copied the picture, {w} \u{d7} {h}"));
                }
                Err(e) => cx.notes.error(format!("{e:#}")),
            }
        }
        if let Some(dir) = pick::chosen(&mut self.out.folder) {
            match ensure_outside_install(&dir.join("x")) {
                Ok(()) => cx.prefs.export_dir = Some(dir),
                Err(_) => cx.notes.error("That folder belongs to the game. Choose one of your own."),
            }
        }
        if let Some(path) = pick::chosen(&mut self.out.save_as) {
            let mut opts = self.shown_options(cx);
            // Suffixes stay for options that write several files.
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().replace(['{', '}'], "");
            opts.template = format!("{stem}{{_mip}}{{_layer}}{{_channel}}");
            opts.overwrite = true;
            self.export_shown(opts, path.parent().unwrap_or(Path::new("")).to_path_buf(), cx);
        }
    }

    /// Options for what the viewer shows: this mip and layer, adjustments, the lone channel.
    fn shown_options(&self, cx: &Cx) -> Options {
        let mut o = self.out.opts.clone();
        (o.mip, o.surface) = (self.view.mip, self.view.surface);
        o.edits = (!self.edits.is_identity()).then(|| self.edits.clone());
        if let (Some(c), ChannelChoice::Rgba) = (self.view.single_channel(), o.channels) {
            o.channels = ChannelChoice::Only(Channel::ALL[c]);
        }
        o.normal_z |= self.view.normal == NormalView::Rebuilt;
        o.template.clone_from(&cx.prefs.textures.name_template);
        o
    }

    fn export_shown(&mut self, opts: Options, dir: PathBuf, cx: &mut Cx) {
        let Some(i) = self.selected else { return };
        // The user's own picture is not among the game's files: write what is on screen.
        if let Some(c) = self.current.as_ref().filter(|c| c.painted && c.item == i) {
            let parts = NameParts { mip: 0, layer: None, channel: None, ..self.name_parts(i, &opts) };
            let path = dir.join(format!("{}.png", save::render_template(&opts.template, &parts)));
            let img = c.picture();
            self.start(cx, "Exporting", move |_| {
                ensure_outside_install(&path)?;
                let bytes = pixels::encode_png_bytes(img.width, img.height, &img.px)?;
                let path = if opts.overwrite { path } else { save::free_path(&path, &bytes) };
                sky_data::game::texture::export::write_file(&path, &bytes)?;
                Ok((vec![path], vec![]))
            });
            return;
        }
        self.export_items(vec![i], opts, dir, cx);
    }

    /// Ctrl+E: what the viewer shows, into the export folder.
    pub(super) fn export_current(&mut self, cx: &mut Cx) {
        let opts = self.shown_options(cx);
        self.export_shown(opts, cx.prefs.exports(), cx);
    }

    /// One texture as the game has it.
    pub(super) fn export_item(&mut self, i: usize, cx: &mut Cx) {
        let opts = Options { template: cx.prefs.textures.name_template.clone(), ..Options::default() };
        self.export_items(vec![i], opts, cx.prefs.exports(), cx);
    }

    pub(super) fn export_items(&mut self, list: Vec<usize>, opts: Options, dir: PathBuf, cx: &mut Cx) {
        let Some(items) = self.items.clone() else { return };
        let label = if list.len() == 1 { "Exporting".to_owned() } else { format!("Exporting {} textures", list.len()) };
        self.start(cx, &label, move |p| {
            ensure_outside_install(&dir.join("x"))?;
            Ok(save::export_batch(&TexCache::new(4), &items, &list, &dir, &opts, p))
        });
    }

    /// Sprites side by side in one picture.
    pub(super) fn export_sheet(&mut self, list: Vec<usize>, name: &str, columns: u32, cx: &mut Cx) {
        let Some(items) = self.items.clone() else { return };
        let path = cx.prefs.exports().join(format!("{}.png", save::sanitize(name)));
        self.start(cx, "Making a sprite sheet", move |p| {
            p.set_stage("Reading sprites", 0);
            ensure_outside_install(&path)?;
            let img = save::sprite_sheet(&TexCache::new(4), &items, &list, columns.max(1), CELL_GAP, CELL)?;
            p.check_cancelled()?;
            let bytes = pixels::encode_png_bytes(img.width, img.height, &img.px)?;
            let path = save::free_path(&path, &bytes);
            sky_data::game::texture::export::write_file(&path, &bytes)?;
            Ok((vec![path], vec![]))
        });
    }

    pub(super) fn start(&mut self, cx: &mut Cx, label: &str, work: impl FnOnce(&sky_data::game::Progress) -> Result<Written> + Send + 'static) {
        if self.out.job.is_some() {
            cx.notes.info("An export is already running");
            return;
        }
        self.out.job = Some(Job::start(cx.jobs, cx.ctx, label, work));
    }

    pub(super) fn copy_picture(&mut self, cx: &mut Cx) {
        let Some(c) = self.current.as_ref().filter(|_| self.out.copying.is_none()) else { return };
        let (img, mut clip): (Rgba, _) = (c.picture(), self.out.clipboard.take());
        self.out.copying = Some(Job::start(cx.jobs, cx.ctx, "Copying the picture", move |_| {
            pixels::copy_image_to_clipboard(&mut clip, img.width, img.height, &img.px)?;
            Ok((clip, (img.width, img.height)))
        }));
    }

    pub(super) fn ask_save_as(&mut self, cx: &mut Cx) {
        let (Some(i), Some(items)) = (self.selected, &self.items) else { return };
        let at = cx.prefs.exports().join(format!("{}.png", save::sanitize(&items.items[i].name)));
        self.out.save_as = Some(Pick::save(cx.ctx, &at, "Save the picture", Some(("PNG picture", &["png"]))));
    }

    fn name_parts<'a>(&'a self, i: usize, o: &Options) -> NameParts<'a> {
        let l = self.items.as_ref().expect("an item is selected");
        let it = &l.items[i];
        NameParts {
            name: &it.name,
            category: it.category.label(),
            format: &it.format,
            atlas: if it.is_sprite() { &l.catalog.entries[it.entry].stem } else { "" },
            w: it.width,
            h: it.height,
            mip: if o.mips == MipChoice::All { 1 } else { o.mip },
            layer: (o.all_surfaces || o.surface > 0).then_some(o.surface),
            channel: match o.channels {
                ChannelChoice::Only(c) => Some(c),
                ChannelChoice::Split => Some(Channel::R),
                ChannelChoice::Rgba => None,
            },
            index: 1,
        }
    }

    pub(super) fn export_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let (Some(items), Some(i)) = (self.items.clone(), self.selected) else {
            empty_state(ui, Icon::Export, "Nothing to export", "Open a texture first.", None);
            return;
        };
        let it = &items.items[i];
        let painted = self.current.as_ref().is_some_and(|c| c.painted);
        let (mips, layers, float) = match &self.current {
            Some(c) => (c.decoded.mip_count, c.decoded.surface_count, decode::is_float(&c.decoded.image)),
            None => (it.mips as usize, it.surfaces as usize, false),
        };
        section_label(ui, "What");
        if painted {
            property_row(ui, |ui| {
                hint(ui, "Your picture, as it is shown. Switch to the game's for mips and channels.");
            });
        } else {
            let o = &mut self.out.opts;
            if mips > 1 {
                property_with(ui, "Mips", |ui| ui.push_id("Mips", |ui| segmented(ui, &mut o.mips, &[(MipChoice::Current, "This one"), (MipChoice::All, &format!("All {mips}"))])));
            }
            if layers > 1 {
                property_with(ui, "Layers", |ui| ui.push_id("Layers", |ui| segmented(ui, &mut o.all_surfaces, &[(false, "This one"), (true, &format!("All {layers}"))])));
            }
            property_with(ui, "Channels", |ui| channel_choice(ui, "export-channels", &mut o.channels));
            if it.content == Content::NormalMap || self.view.normal != NormalView::Off {
                toggle_row(ui, "Work out blue from red and green", &mut o.normal_z);
            }
            if float {
                toggle_row(ui, "16 bits per channel", &mut o.sixteen_bit);
            }
            if let (Some(c), ChannelChoice::Rgba) = (self.view.single_channel(), o.channels) {
                hint(ui, format!("The view shows only {}, so that is what is saved.", Channel::ALL[c].label()));
            }
        }
        if !self.edits.is_identity() {
            hint(ui, "Your adjustments are in it.");
        }
        self.where_to(ui, cx, i);

        ui.add_space(space::M);
        let busy = self.out.job.is_some();
        ui.add_enabled_ui(!busy && self.current.is_some(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::XS + 2.0, space::XS + 2.0);
                if primary_button(ui, Icon::Export, "Export").on_hover_text("Ctrl+E").clicked() {
                    self.export_current(cx);
                }
                if ui.button("Save as\u{2026}").clicked() {
                    self.ask_save_as(cx);
                }
                if icon_text_button(ui, Icon::Copy, "Copy").on_hover_text("Put the picture on the clipboard  Ctrl+C").clicked() {
                    self.copy_picture(cx);
                }
            });
        });
        if !self.edits.is_identity() && !painted {
            ui.add_space(space::XS);
            if ui.button("Export without adjustments").clicked() {
                let opts = Options { edits: None, ..self.shown_options(cx) };
                self.export_items(vec![i], opts, cx.prefs.exports(), cx);
            }
        }
        section_label(ui, "More than one");
        if ui.button("Export several\u{2026}").on_hover_text("Marked, listed, favourite or all textures  Ctrl+B").clicked() {
            self.ask_batch(if self.marked.is_empty() { BatchScope::Listed } else { BatchScope::Marked });
        }
    }

    /// Folder and file name.
    fn where_to(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: usize) {
        section_label(ui, "Where");
        if folder_row(ui, cx) {
            self.out.folder = Some(Pick::folder(cx.ctx, &cx.prefs.exports(), "Export folder"));
        }
        property_with(ui, "File name", |ui| {
            let t = &mut cx.prefs.textures.name_template;
            let w = ui.available_width() - 32.0;
            ui.add(egui::TextEdit::singleline(t).desired_width(w).font(egui::FontId::monospace(Type::Caption.font().size)));
            let r = icon_button(ui, Icon::Plus, "Add a part that is filled in for each file");
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(260.0);
                for (token, what) in save::TEMPLATE_TOKENS {
                    if ui.add(egui::Button::new(*what).shortcut_text(*token).min_size(vec2(260.0, height::CONTROL))).clicked() {
                        t.push_str(token);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.add(egui::Button::new("Back to the usual name").min_size(vec2(260.0, height::CONTROL))).clicked() {
                    *t = save::DEFAULT_TEMPLATE.into();
                    ui.close();
                }
            });
        });
        let o = self.shown_options(cx);
        let name = save::render_template(&o.template, &self.name_parts(i, &o));
        property_with(ui, "", |ui| ui.add(egui::Label::new(Type::Caption.weak(format!("{name}.png"))).truncate()).on_hover_text(format!("{name}.png")));
    }

    pub(super) fn ask_batch(&mut self, scope: BatchScope) {
        (self.out.batch, self.out.scope) = (true, scope);
    }

    /// The window for exporting many at once.
    pub(super) fn batch_window(&mut self, cx: &mut Cx) {
        if !self.out.batch {
            return;
        }
        let Some(items) = self.items.clone() else { return };
        let listed = self.listed(cx);
        let favourites: Vec<usize> = cx.prefs.textures.favourites.iter().filter_map(|k| items.index(k)).collect();
        let scopes = [
            (BatchScope::Marked, "Marked", self.marked.clone()),
            (BatchScope::Listed, "What the list shows", listed),
            (BatchScope::Favourites, "Favourites", favourites),
            (BatchScope::Everything, "Everything", (0..items.items.len()).collect()),
        ];
        let ctx = cx.ctx.clone();
        let mut close = false;
        let mut go = false;
        let p = palette();
        let frame = egui::Frame::new().fill(p.region).stroke(egui::Stroke::new(1.0, p.outline)).corner_radius(6.0).inner_margin(space::L);
        let m = egui::Modal::new(egui::Id::unique("texture-batch")).frame(frame).show(&ctx, |ui| {
            ui.set_width(440.0);
            ui.horizontal(|ui| {
                ui.label(Type::Title.text("Export several"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = icon_button(ui, Icon::Close, "Close  Esc").clicked());
            });
            section_label(ui, "Which");
            for (s, name, list) in &scopes {
                ui.add_enabled_ui(!list.is_empty(), |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.out.scope, *s, *name);
                        ui.label(Type::Caption.weak(list.len().to_string()));
                    });
                });
            }
            section_label(ui, "How");
            let sheet = &mut self.out.as_sheet;
            property_with(ui, "Write", |ui| segmented(ui, sheet, &[(false, "One file each"), (true, "Sprites on one sheet")]));
            if self.out.as_sheet {
                property_with(ui, "Columns", |ui| ui.add(egui::DragValue::new(&mut self.out.columns).range(1..=64)));
                property_row(ui, |ui| {
                    hint(ui, "Textures among them are left out.");
                });
            } else {
                let o = &mut self.out.opts;
                property_with(ui, "Mips", |ui| ui.push_id("Mips", |ui| segmented(ui, &mut o.mips, &[(MipChoice::Current, "Largest"), (MipChoice::All, "All")])));
                property_with(ui, "Layers", |ui| ui.push_id("Layers", |ui| segmented(ui, &mut o.all_surfaces, &[(false, "First"), (true, "All")])));
                property_with(ui, "Channels", |ui| channel_choice(ui, "batch-channels", &mut o.channels));
                toggle_row(ui, "Work out blue of normal maps", &mut o.normal_z);
                toggle_row(ui, "16 bits per channel where the game has them", &mut o.sixteen_bit);
                ui.add_enabled_ui(!self.edits.is_identity(), |ui| {
                    toggle_row(ui, "Apply the current adjustments to all", &mut self.out.keep_edits);
                });
            }
            if let Some(i) = self.selected.or_else(|| scopes.iter().find_map(|s| s.2.first().copied())) {
                self.where_to(ui, cx, i);
            }
            let free = scopes.iter().find(|s| s.0 == self.out.scope).map_or(0, |s| s.2.len());
            if free > 500 && !self.out.as_sheet {
                ui.add_space(space::S);
                status_box(ui, StatusKind::Info, &format!("{free} files can take a while and several gigabytes. You can stop it in the status bar."));
            }
            ui.add_space(space::L);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(free > 0 && self.out.job.is_none(), |ui| {
                    go = primary_button(ui, Icon::Export, &format!("Export {free}")).clicked();
                });
                close |= ui.button("Cancel").clicked();
            });
        });
        if go {
            let list = scopes.into_iter().find(|s| s.0 == self.out.scope).map(|s| s.2).unwrap_or_default();
            if self.out.as_sheet {
                let sprites: Vec<usize> = list.into_iter().filter(|&i| items.items[i].is_sprite()).collect();
                if sprites.is_empty() {
                    cx.notes.error("There are no sprites among them");
                    return;
                }
                self.export_sheet(sprites, "Sprites", self.out.columns, cx);
            } else {
                let opts = Options {
                    mip: 0,
                    surface: 0,
                    edits: (self.out.keep_edits && !self.edits.is_identity()).then(|| self.edits.clone()),
                    template: cx.prefs.textures.name_template.clone(),
                    ..self.out.opts.clone()
                };
                self.export_items(list, opts, cx.prefs.exports(), cx);
            }
        }
        if close || go || m.should_close() {
            self.out.batch = false;
        }
    }
}

/// Says what was written and offers to show it.
/// The export folder, with a way to it. Returns true to choose another one.
pub(super) fn folder_row(ui: &mut egui::Ui, cx: &mut Cx) -> bool {
    let dir = cx.prefs.exports();
    let mut change = false;
    property_with(ui, "Folder", |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, Icon::Open, "Open this folder").clicked() {
                match std::fs::create_dir_all(&dir) {
                    Ok(()) => cx.act(Action::Reveal(dir.clone())),
                    Err(e) => cx.notes.error(format!("{} could not be made: {e}", dir.display())),
                }
            }
            change = icon_button(ui, Icon::Pencil, "Choose another folder for everything the app exports").clicked();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let short = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
                ui.add(egui::Label::new(Type::Body.text(short)).truncate()).on_hover_text(dir.display().to_string());
            });
        });
    });
    change
}

pub(super) fn report(cx: &mut Cx, files: &[PathBuf], errors: &[String]) {
    let name = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match (files, errors) {
        ([], []) => cx.notes.error("Nothing was written"),
        ([], [e, ..]) => cx.notes.error(format!("Nothing was exported: {e}")),
        ([f], []) => cx.notes.saved(format!("Saved {}", name(f)), f.clone()),
        ([f, ..], []) => cx.notes.saved(format!("Saved {} pictures", files.len()), f.clone()),
        ([f, ..], [e, ..]) => {
            eprintln!("not exported: {}", errors.join("\n"));
            cx.notes.saved(format!("Saved {}, left out {}: {e}", files.len(), errors.len()), f.clone());
        }
    }
}

//! The editor's work off the UI thread: file dialogs, decoding, exports, finding sprites and
//! packing. Each piece answers with one [`Done`].

use super::{Confirm, Editor, Jump, sprites};
use crate::core::{Cx, Job, Pick, jobs, pick};
use crate::sections::textures::gpu::{self, Uploaded};
use data::game::Progress;
use data::game::texture::atlas::doc::{ImageSource, Project, Region, SheetDoc};
use data::game::texture::atlas::lua::{RegionDef, unique_name};
use data::game::texture::atlas::pack::{self, PackImage, Placement};
use data::game::texture::atlas::pixels::{DetectOptions, detect_sprites, tint};
use data::game::texture::atlas::project::{self as io, GameAtlases, Opened, SaveJob, SavedProject};
use data::game::texture::atlas::sheet::{Sheet, resize};
use data::game::texture::atlas::{PixelRect, ensure_outside_install};
use data::game::texture::channels;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a file dialog was opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wants {
    /// Pictures, Lua files or a project.
    Open,
    SaveProject,
    /// A picture for this sheet.
    Image(u64),
    /// A Lua file to read into the open sheet.
    Lua,
    PackImages,
    PackFolder,
    ExportFolder,
    /// Write the definitions: all sheets or the open one.
    SaveLua { all: bool },
    SaveJson { all: bool },
    SaveSheet,
    /// The picture and, beside it, the Lua that cuts it up.
    SaveBoth,
}

/// The result of a pack, with a small picture of each sheet for the window.
pub struct PackPreview {
    pub sheets: Vec<SheetDoc>,
    pub info: Vec<SheetInfo>,
    /// The images went into the open sheet instead of sheets of their own.
    pub insert: Option<Insert>,
}

pub struct SheetInfo {
    pub size: (u32, u32),
    /// Share covered by sprites, 0..1.
    pub used: f32,
    pub picture: egui::ColorImage,
}

/// A sheet with images drawn into its free space, not taken over yet.
pub struct Insert {
    pub uid: u64,
    pub revision: u64,
    sheet: Sheet,
    pub placed: Vec<Placement>,
}

pub enum Done {
    Game(Arc<GameAtlases>),
    Image { uid: u64, source: ImageSource, result: anyhow::Result<Sheet> },
    Uploaded { key: (u64, u64, u64), result: anyhow::Result<Uploaded> },
    Opened(Opened),
    Project(anyhow::Result<Project>),
    Lua(PathBuf, anyhow::Result<String>),
    Saved(anyhow::Result<SavedProject>),
    Written { files: Vec<PathBuf>, errors: Vec<String> },
    Detected { key: (u64, u64), opts: DetectOptions, skip: bool, rects: Vec<PixelRect> },
    PackImages(Vec<PackImage>, Vec<String>),
    Packed { generation: u64, result: Result<PackPreview, String> },
    /// A thread stopped on a bug.
    Broke,
}

const PICTURES: pick::Filter = ("Pictures", &["png", "ktx"]);

impl Editor {
    /// Runs `f` on a thread; its answer arrives in [`Editor::poll`].
    pub(super) fn spawn(&mut self, ctx: &egui::Context, f: impl FnOnce() -> Done + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        self.running += 1;
        std::thread::spawn(move || {
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Done::Broke);
            let _ = tx.send(done);
            ctx.request_repaint();
        });
    }

    /// Like [`Editor::spawn`], with a progress bar and Cancel in the status bar.
    fn start(&mut self, cx: &mut Cx, label: &str, f: impl FnOnce(&Progress) -> Done + Send + 'static) {
        if self.job.is_some() {
            cx.notes.info("Wait for the running export to finish");
            return;
        }
        self.job = Some(Job::start(cx.jobs, cx.ctx, label, move |p| Ok(f(p))));
    }

    /// Answers of finished work and of file dialogs.
    pub fn poll(&mut self, cx: &mut Cx) {
        while let Ok(done) = self.rx.try_recv() {
            self.running = self.running.saturating_sub(1);
            self.take(done, cx);
        }
        if let Some(done) = jobs::take(&mut self.job) {
            self.take(done.unwrap_or(Done::Broke), cx);
        }
        if let Some((what, slot)) = &mut self.asking {
            let what = *what;
            let files = pick::chosen_many(slot);
            if slot.is_none() {
                self.asking = None;
            }
            match files {
                Some(files) => self.picked(what, files, cx),
                // Save, then quit: cancelling the dialog cancels quitting too.
                None if self.asking.is_none() => self.after_save = None,
                None => {}
            }
        }
    }

    /// Opens a file dialog without stopping the window.
    pub(super) fn ask(&mut self, what: Wants, cx: &mut Cx) {
        if self.asking.is_some() {
            return;
        }
        let exports = cx.prefs.exports();
        let file = self.project.path.clone();
        let near = file.as_deref().and_then(Path::parent).map_or_else(|| exports.clone(), Path::to_path_buf);
        let _ = std::fs::create_dir_all(&near);
        let sheet = self.project.sheet().map_or_else(|| "Atlas".to_owned(), |s| s.name.clone());
        let ctx = cx.ctx;
        let save = |title: &'static str, name: String, filter: pick::Filter| Pick::save(ctx, &near.join(name), title, Some(filter));
        let pick = match what {
            Wants::Open => Pick::many(ctx, &near, "Open an atlas: a picture, its Lua, or both", Some(("Atlases", &["png", "ktx", "lua", io::PROJECT_EXT]))),
            Wants::SaveProject => {
                let stem = file.as_deref().and_then(Path::file_stem).map_or(sheet, |s| s.to_string_lossy().into_owned());
                save("Save the atlas project", format!("{stem}.{}", io::PROJECT_EXT), ("Atlas project", &[io::PROJECT_EXT]))
            }
            Wants::Image(_) => Pick::open(ctx, &near, "Choose the sheet's picture", Some(PICTURES)),
            Wants::Lua => Pick::open(ctx, &near, "Read sprites from a Lua file", Some(("Lua", &["lua"]))),
            Wants::PackImages => Pick::many(ctx, &near, "Choose pictures to pack", Some(PICTURES)),
            Wants::PackFolder => Pick::folder(ctx, &near, "Choose a folder of pictures to pack"),
            Wants::ExportFolder => Pick::folder(ctx, &exports, "Export folder"),
            Wants::SaveLua { .. } => save("Save the sprites as Lua", format!("{sheet}.lua"), ("Lua", &["lua"])),
            Wants::SaveJson { .. } => save("Save the sprites as JSON", format!("{sheet}.json"), ("JSON", &["json"])),
            Wants::SaveSheet => save("Save the sheet", format!("{sheet}.png"), ("PNG picture", &["png"])),
            Wants::SaveBoth => save("Save the sheet, with its Lua beside it", format!("{sheet}.png"), ("PNG picture", &["png"])),
        };
        self.asking = Some((what, Some(pick)));
    }

    pub fn picked(&mut self, what: Wants, files: Vec<PathBuf>, cx: &mut Cx) {
        let Some(first) = files.first().cloned() else { return };
        let with_ext = |ext: &str| if io::has_ext(&first, ext) { first.clone() } else { io::append_ext(&first, ext) };
        match what {
            Wants::Open => self.open_files(files, cx),
            Wants::SaveProject => self.save_to(&first, cx),
            Wants::Image(uid) => {
                if let Some(s) = self.project.by_uid(uid) {
                    (s.source, s.loaded, s.error) = (ImageSource::File(first), None, None);
                    self.loading = None;
                }
            }
            Wants::Lua => self.spawn(cx.ctx, move || {
                let text = std::fs::read(&first).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(Into::into);
                Done::Lua(first, text)
            }),
            Wants::PackImages | Wants::PackFolder => self.read_pack_images(files, cx),
            Wants::ExportFolder => match ensure_outside_install(&first.join("x")) {
                Ok(()) => cx.prefs.export_dir = Some(first),
                Err(_) => cx.notes.error("That folder belongs to the game. Choose one of your own."),
            },
            Wants::SaveLua { all } => {
                let text = self.definitions(all, false);
                self.write(cx, with_ext("lua"), move |p| io::write_text(p, &text));
            }
            Wants::SaveJson { all } => {
                let text = self.definitions(all, true);
                self.write(cx, with_ext("json"), move |p| io::write_text(p, &text));
            }
            Wants::SaveBoth => {
                let text = self.definitions(false, false);
                let (path, Some(px)) = (with_ext("png"), self.project.sheet().and_then(|s| s.pixels()).cloned()) else { return };
                self.spawn(cx.ctx, move || match ensure_outside_install(&path).and_then(|()| write_both(&path, &px, &text)) {
                    Ok(files) => Done::Written { files, errors: Vec::new() },
                    Err(e) => Done::Written { files: Vec::new(), errors: vec![format!("{e:#}")] },
                });
            }
            Wants::SaveSheet => {
                if let Some(px) = self.project.sheet().and_then(|s| s.pixels()).cloned() {
                    self.write(cx, with_ext("png"), move |p| io::write_sheet_png(p, &px));
                }
            }
        }
    }

    /// Files dropped on the window.
    pub fn take_files(&mut self, files: Vec<PathBuf>, cx: &mut Cx) {
        if self.pack.open {
            self.read_pack_images(files, cx);
        } else {
            self.open_files(files, cx);
        }
    }

    pub fn open_files(&mut self, files: Vec<PathBuf>, cx: &mut Cx) {
        if let Some(p) = files.iter().find(|p| io::has_ext(p, io::PROJECT_EXT)).cloned() {
            self.open_project(p, cx);
            return;
        }
        let game = self.game.clone();
        self.spawn(cx.ctx, move || Done::Opened(io::open_files(&files, game.as_deref())));
    }

    /// Opens a project file, asking first when there are unsaved changes.
    pub(super) fn open_project(&mut self, path: PathBuf, cx: &Cx) {
        if self.project.unsaved() {
            self.confirm = Some(Confirm::Replace(Some(path)));
        } else {
            self.load_project(path, cx);
        }
    }

    fn load_project(&mut self, path: PathBuf, cx: &Cx) {
        let game = self.game.clone();
        self.spawn(cx.ctx, move || Done::Project(io::load_project(&path, game.as_deref())));
    }

    pub fn save(&mut self, as_new: bool, cx: &mut Cx) {
        if self.project.sheets.is_empty() {
            return;
        }
        match self.project.path.clone() {
            Some(p) if !as_new => self.save_to(&p, cx),
            _ => self.ask(Wants::SaveProject, cx),
        }
    }

    pub fn save_to(&mut self, path: &Path, cx: &mut Cx) {
        match SaveJob::new(&self.project, path) {
            Ok(job) => {
                self.saving = true;
                self.spawn(cx.ctx, move || Done::Saved(job.run()));
            }
            Err(e) => cx.notes.error(format!("The atlas was not saved: {e:#}")),
        }
    }

    /// The choice made after "Save" or "Don't save".
    pub(super) fn confirmed(&mut self, what: Confirm, cx: &mut Cx) {
        match what {
            Confirm::Replace(None) => {
                self.project = Project::default();
                self.sheet_changed();
            }
            Confirm::Replace(Some(p)) => self.load_project(p, cx),
            Confirm::CloseSheet(uid) => {
                self.project.close(uid);
                self.sheet_changed();
            }
            Confirm::Quit => {
                self.let_go = true;
                cx.act(crate::core::Action::Quit);
            }
        }
    }

    pub(super) fn start_over(&mut self, cx: &mut Cx) {
        if self.project.unsaved() {
            self.confirm = Some(Confirm::Replace(None));
        } else {
            self.confirmed(Confirm::Replace(None), cx);
        }
    }

    pub(super) fn close_sheet(&mut self, uid: u64, cx: &mut Cx) {
        if self.project.by_uid(uid).is_some_and(|s| s.unsaved()) {
            self.confirm = Some(Confirm::CloseSheet(uid));
        } else {
            self.confirmed(Confirm::CloseSheet(uid), cx);
        }
    }

    /// Loads the open sheet's pixels and keeps the picture on the graphics card up to date.
    pub(super) fn refresh(&mut self, cx: &mut Cx) {
        let tints = cx.prefs.textures.atlas.tints;
        let game = self.game.clone();
        let active = self.project.active;
        // Only the open sheet keeps its decoded pixels.
        for (i, s) in self.project.sheets.iter_mut().enumerate() {
            if i != active {
                s.loaded = None;
            }
        }
        let Some(s) = self.project.sheet() else { return };
        let Some(px) = s.pixels() else {
            let waits = matches!(s.source, ImageSource::Game(_)) && game.is_none();
            if s.error.is_none() && self.loading != Some(s.uid) && !waits {
                let (uid, source, name, alpha) = (s.uid, s.source.clone(), s.name.clone(), s.alpha);
                self.loading = Some(uid);
                self.spawn(cx.ctx, move || {
                    let result = io::load_source(&source, &name, alpha, game.as_deref());
                    Done::Image { uid, source, result }
                });
            }
            return;
        };
        // What the tinted picture depends on.
        let coloured: Vec<(PixelRect, [f32; 3])> = if tints { s.regions().iter().filter_map(|r| Some((s.rect(r), r.def.color?))).collect() } else { Vec::new() };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (r, c) in &coloured {
            (r.x, r.y, r.w, r.h, c.map(f32::to_bits)).hash(&mut h);
        }
        let key = (s.uid, Arc::as_ptr(px) as u64, h.finish());
        if self.wanted == key || self.uploading {
            return;
        }
        (self.wanted, self.uploading) = (key, true);
        let (sheet, gpu) = (Arc::clone(px), cx.gpu.clone());
        gpu::init(&gpu);
        self.spawn(cx.ctx, move || {
            let mut px = sheet.px.clone();
            for (r, c) in coloured {
                for y in r.y..r.y + r.h {
                    let at = (y as usize * sheet.width as usize + r.x as usize) * 4;
                    tint(&mut px[at..at + r.w as usize * 4], c);
                }
            }
            // Premultiplied, so zooming out never blends hidden colours in.
            channels::premultiply(&mut px);
            let levels = gpu::rgba8_levels(sheet.width, sheet.height, px);
            Done::Uploaded { key, result: gpu::upload(&gpu, sheet.width, sheet.height, &levels) }
        });
    }

    pub(super) fn find_sprites(&mut self, cx: &Cx) {
        let opts = cx.prefs.textures.atlas.detect;
        let skip = self.detect.skip;
        let Some(s) = self.project.sheet() else { return };
        let Some(px) = s.pixels().cloned() else { return };
        let key = (s.uid, s.revision);
        let used: Vec<PixelRect> = if skip { s.regions().iter().map(|r| s.rect(r)).collect() } else { Vec::new() };
        self.detect.running = true;
        self.spawn(cx.ctx, move || {
            let rects = detect_sprites(&px.px, px.width, px.height, &opts, &used);
            Done::Detected { key, opts, skip, rects }
        });
    }

    pub fn read_pack_images(&mut self, paths: Vec<PathBuf>, cx: &mut Cx) {
        self.start(cx, "Reading pictures", move |p| {
            let (images, errors) = io::read_pack_images(&paths, p);
            Done::PackImages(images, errors)
        });
    }

    /// Packs the window's images again, for its preview.
    pub(super) fn pack_preview(&mut self, cx: &Cx) {
        if self.pack.into_sheet {
            return self.insert_preview(cx);
        }
        let w = &mut self.pack;
        w.generation += 1;
        w.running = true;
        let (generation, images, opts, name) = (w.generation, Arc::clone(&w.images), cx.prefs.textures.atlas.pack, w.name.trim().to_owned());
        self.spawn(cx.ctx, move || {
            let name = if name.is_empty() { "Atlas" } else { &name };
            let result = io::packed_docs(&images, &opts, name).map_err(|e| e.to_string()).map(|sheets| {
                let info = sheets
                    .iter()
                    .map(|s| sheet_info(s.size, &s.regions().iter().map(|r| s.rect(r)).collect::<Vec<_>>(), s.painted().map(|p| p.px.as_slice())))
                    .collect();
                PackPreview { sheets, info, insert: None }
            });
            Done::Packed { generation, result }
        });
    }

    /// Draws the pack window's images into free space of a copy of the open sheet, for the
    /// window's preview and to take over when it is accepted.
    fn insert_preview(&mut self, cx: &Cx) {
        let Some(s) = self.project.sheet() else { return };
        let Some(px) = s.pixels().cloned() else { return };
        let (uid, revision) = (s.uid, s.revision);
        let used: Vec<PixelRect> = s.regions().iter().map(|r| s.rect(r)).collect();
        let w = &mut self.pack;
        w.generation += 1;
        w.running = true;
        let (generation, images, opts) = (w.generation, Arc::clone(&w.images), cx.prefs.textures.atlas.pack);
        self.spawn(cx.ctx, move || {
            let mut sheet = (*px).clone();
            let size = (sheet.width, sheet.height);
            let result = pack::pack_into(&mut sheet.px, size, &used, &images, &opts).map_err(|e| e.to_string()).map(|placed| {
                let all: Vec<PixelRect> = used.iter().copied().chain(placed.iter().map(|p| p.rect)).collect();
                let info = vec![sheet_info(size, &all, Some(&sheet.px))];
                PackPreview { sheets: Vec::new(), info, insert: Some(Insert { uid, revision, sheet, placed }) }
            });
            Done::Packed { generation, result }
        });
    }

    /// Takes the previewed images into the open sheet, as one step to undo.
    pub(super) fn insert(&mut self, insert: Insert, cx: &mut Cx) {
        let Insert { uid, revision, sheet, placed } = insert;
        let mut names: Vec<String> = Vec::new();
        for i in self.pack.images.iter() {
            let name = unique_name(&io::clean_name(&i.name), |n| self.project.name_taken(n, None) || names.iter().any(|x| x == n));
            names.push(name);
        }
        let (w, h, image) = (sheet.width, sheet.height, sheet.name.clone());
        let Some(s) = self.project.by_uid(uid).filter(|s| s.revision == revision) else {
            cx.notes.error("The sheet changed meanwhile, so nothing was added. Try again.");
            return;
        };
        let new: Vec<Region> = placed.iter().map(|p| Region::new(RegionDef::from_pixels(&names[p.index], &image, p.rect, w, h))).collect();
        let ids: Vec<u64> = new.iter().map(|r| r.id).collect();
        s.edit_pixels("Add pictures", sheet, |r| r.extend(new));
        self.pack.close();
        cx.notes.info(format!("Added {} to the sheet's free space", sprites(ids.len())));
        (self.selected, self.reveal) = (ids, true);
    }

    /// Exports sprites of the open sheet as PNG files.
    pub(super) fn export(&mut self, ids: &[u64], cx: &mut Cx) {
        let Some(s) = self.project.sheet() else { return };
        let Some(px) = s.pixels().cloned() else {
            cx.notes.error("This sheet has no picture to cut sprites from");
            return;
        };
        let defs: Vec<_> = io::defs_for_export(s).into_iter().zip(s.regions()).filter(|(_, r)| ids.contains(&r.id)).map(|(d, _)| d).collect();
        if defs.is_empty() {
            cx.notes.info("There are no sprites to export");
            return;
        }
        let (dir, opts) = (cx.prefs.exports(), cx.prefs.textures.atlas.export.clone());
        self.start(cx, &format!("Exporting {}", sprites(defs.len())), move |p| {
            if let Err(e) = ensure_outside_install(&dir.join("x")) {
                return Done::Written { files: Vec::new(), errors: vec![format!("{e:#}")] };
            }
            let (files, errors) = io::export_sprites(&px, &defs, &dir, &opts, p);
            Done::Written { files, errors }
        });
    }

    fn write(&mut self, cx: &Cx, path: PathBuf, f: impl FnOnce(&Path) -> anyhow::Result<()> + Send + 'static) {
        self.spawn(cx.ctx, move || match ensure_outside_install(&path).and_then(|()| f(&path)) {
            Ok(()) => Done::Written { files: vec![path], errors: Vec::new() },
            Err(e) => Done::Written { files: Vec::new(), errors: vec![format!("{e:#}")] },
        });
    }

    /// Lua or JSON text of the open sheet, or of every sheet.
    pub fn definitions(&self, all: bool, json: bool) -> String {
        let p = &self.project;
        let sheets: Vec<&SheetDoc> = if all { p.sheets.iter().collect() } else { p.sheet().into_iter().collect() };
        io::definitions(&sheets, json)
    }

    fn take(&mut self, done: Done, cx: &mut Cx) {
        match done {
            Done::Game(g) => {
                self.gallery.set_game(&g);
                (self.game, self.game_loading) = (Some(g), false);
                // Sheets waiting for the game's folder can load now.
                for s in self.project.sheets.iter_mut().filter(|s| matches!(s.source, ImageSource::Game(_))) {
                    s.error = None;
                }
                if let Some(j) = self.jump.take() {
                    self.jump_to(j, cx);
                }
            }
            Done::Image { uid, source, result } => {
                if self.loading == Some(uid) {
                    self.loading = None;
                }
                let Some(s) = self.project.by_uid(uid).filter(|s| s.source == source) else { return };
                match result {
                    Ok(sheet) => {
                        if s.painted().is_none() && (s.size != (sheet.width, sheet.height) || !s.size_known) {
                            (s.size, s.size_known) = ((sheet.width, sheet.height), true);
                            self.view.fit = true;
                        }
                        s.loaded = Some(Arc::new(sheet));
                    }
                    Err(e) => s.error = Some(format!("{e:#}")),
                }
            }
            Done::Uploaded { key, result } => {
                self.uploading = false;
                self.uploaded = key;
                match result {
                    Ok(up) => gpu::place(cx.gpu, gpu::ATLAS_SLOT, up),
                    Err(e) => {
                        gpu::clear(cx.gpu, gpu::ATLAS_SLOT);
                        cx.notes.error(format!("{e:#}"));
                    }
                }
            }
            Done::Opened(o) => self.opened(o, cx),
            Done::Project(Ok(p)) => {
                if let Some(path) = &p.path {
                    cx.prefs.textures.atlas.push_recent(path);
                }
                self.project = p;
                self.sheet_changed();
            }
            Done::Project(Err(e)) => cx.notes.error(format!("{e:#}")),
            Done::Lua(path, Ok(text)) => self.paste.load(Some(path), text),
            Done::Lua(path, Err(e)) => cx.notes.error(format!("{} could not be read: {e:#}", path.display())),
            Done::Saved(result) => self.saved(result, cx),
            Done::Written { files, errors } => crate::sections::textures::output::report(cx, &files, &errors),
            Done::Detected { key, opts, skip, rects } => {
                let d = &mut self.detect;
                d.running = false;
                (d.rects, d.done) = (rects, Some((key, opts, skip)));
            }
            Done::PackImages(images, errors) => {
                if let Some(e) = errors.first() {
                    cx.notes.error(format!("{e}{}", and_more(errors.len())));
                }
                if !images.is_empty() {
                    Arc::make_mut(&mut self.pack.images).extend(images);
                    self.pack.stale = true;
                }
            }
            Done::Packed { generation, result } => {
                let w = &mut self.pack;
                if generation == w.generation {
                    w.running = false;
                    w.pictures = match &result {
                        Ok(p) => p.info.iter().map(|i| cx.ctx.load_texture("atlas-pack", i.picture.clone(), egui::TextureOptions { magnification: egui::TextureFilter::Nearest, ..egui::TextureOptions::LINEAR })).collect(),
                        Err(_) => Vec::new(),
                    };
                    w.result = Some(result);
                }
            }
            Done::Broke => {
                (self.saving, self.loading, self.uploading, self.game_loading) = (false, None, false, false);
                (self.detect.running, self.pack.running) = (false, false);
                cx.notes.error("Something went wrong in the background. Your sheets are unchanged.");
            }
        }
    }

    fn saved(&mut self, result: anyhow::Result<SavedProject>, cx: &mut Cx) {
        self.saving = false;
        match result {
            Ok(saved) => {
                for (uid, revision, image) in saved.sheets {
                    if let Some(s) = self.project.by_uid(uid) {
                        // Edits made while saving stay unsaved.
                        if s.revision == revision {
                            s.mark_saved();
                        }
                        if let Some(p) = image {
                            s.source = ImageSource::File(p);
                        }
                    }
                }
                cx.prefs.textures.atlas.push_recent(&saved.path);
                cx.notes.saved(format!("Saved {}", saved.path.file_name().unwrap_or_default().to_string_lossy()), saved.path.clone());
                self.project.path = Some(saved.path);
                if let Some(next) = self.after_save.take() {
                    self.confirmed(next, cx);
                }
            }
            Err(e) => {
                self.after_save = None;
                cx.notes.error(format!("The atlas was not saved: {e:#}"));
            }
        }
    }

    fn opened(&mut self, o: Opened, cx: &mut Cx) {
        let problems: usize = o.issues.iter().map(|f| f.issues.len()).sum();
        let (n, count) = (o.sheets.len(), o.sheets.iter().map(|s| s.regions().len()).sum::<usize>());
        for s in o.sheets {
            self.project.add(s);
        }
        if n > 0 {
            // Show the first one opened.
            let len = self.project.sheets.len();
            self.project.active = len - n.min(len);
            self.sheet_changed();
        }
        self.problems = o.issues;
        if let Some(e) = o.errors.first() {
            cx.notes.error(format!("{e}{}", and_more(o.errors.len())));
        } else if problems > 0 {
            self.show_problems = true;
        } else if n > 1 {
            cx.notes.info(format!("Opened {n} sheets with {}", sprites(count)));
        }
    }

    /// Opens a game atlas, or selects a sprite on it.
    pub(super) fn jump_to(&mut self, j: Jump, cx: &mut Cx) {
        let Some(g) = self.game.clone() else {
            self.jump = Some(j);
            return;
        };
        let stem = match &j {
            Jump::Atlas(s) => Some(s.clone()),
            Jump::Sprite { stem, name } => stem.clone().or_else(|| g.sprite_home(name)),
        };
        let Some(stem) = stem else { return };
        // The project's own version first: painted on, its picture is a file beside the project.
        let sheets = &self.project.sheets;
        let open = sheets
            .iter()
            .position(|s| matches!(&s.source, ImageSource::Game(g) if g.eq_ignore_ascii_case(&stem)))
            .or_else(|| sheets.iter().position(|s| g.resolve(&s.name).is_some_and(|n| n.eq_ignore_ascii_case(&stem))));
        match open {
            Some(i) if i == self.project.active => {}
            Some(i) => {
                self.project.active = i;
                self.sheet_changed();
            }
            None => match g.open(&stem) {
                Some(d) => {
                    self.project.add(d);
                    self.sheet_changed();
                }
                None => cx.notes.error(format!("The game has no atlas called {stem}")),
            },
        }
        self.gallery.on = false;
        if let Jump::Sprite { name, .. } = j
            && let Some(id) = self.project.sheet().and_then(|s| s.regions().iter().find(|r| r.def.name == name)).map(|r| r.id)
        {
            self.selected = vec![id];
            (self.reveal, self.focus_selection) = (true, true);
        }
    }
}

/// The picture at `path` and its Lua beside it. The file dialog asked about the picture only,
/// so a Lua file that says something else is kept under another name.
fn write_both(path: &Path, px: &Sheet, text: &str) -> anyhow::Result<Vec<PathBuf>> {
    let lua = path.with_extension("lua");
    if std::fs::read(&lua).is_ok_and(|old| old != text.as_bytes()) {
        let kept = (1..).map(|n| path.with_extension(format!("old{n}.lua"))).find(|p| !p.exists());
        if let Some(kept) = kept {
            std::fs::rename(&lua, kept)?;
        }
    }
    io::write_sheet_png(path, px)?;
    io::write_text(&lua, text)?;
    Ok(vec![path.to_path_buf(), lua])
}

fn and_more(n: usize) -> String {
    if n > 1 { format!(" (and {} more)", n - 1) } else { String::new() }
}

fn sheet_info((w, h): (u32, u32), rects: &[PixelRect], px: Option<&[u8]>) -> SheetInfo {
    let used: u64 = rects.iter().map(|r| u64::from(r.w) * u64::from(r.h)).sum();
    let k = (640.0 / w.max(h) as f32).min(1.0);
    let (tw, th) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    let px = px.map_or_else(|| vec![0; tw as usize * th as usize * 4], |p| resize(p, w, h, tw, th, false));
    SheetInfo {
        size: (w, h),
        used: (used as f32 / (u64::from(w) * u64::from(h)) as f32).min(1.0),
        picture: egui::ColorImage::from_rgba_unmultiplied([tw as usize, th as usize], &px),
    }
}

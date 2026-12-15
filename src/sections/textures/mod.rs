//! Textures: the game's pictures and icons. A library to look through, a viewer with
//! adjustments and repaints around it, and an editor for packed atlases.

mod adjust;
mod atlas;
mod browse;
mod combine;
mod display;
mod gpu;
mod info;
mod load;
mod output;
mod parts;
pub mod prefs;
mod repaint;
#[cfg(test)]
mod tests;
mod thumbs;
mod view;

use super::{Pane, load_dock, store_dock};
use crate::core::prefs::Keys;
use crate::core::{Action, Cx, DIRS, Job, Prefs, jobs};
use crate::stage::Stage;
use egui::{Key, UiBuilder, Vec2};
use load::{CompareMode, CompareSource, Current, Hover, Loads, NormalView, ViewState};
use output::{BatchScope, Output};
use repaint::{Painting, Watch, picture_for};
use serde::{Deserialize, Serialize};
use data::cache::Cache;
use data::game::texture::catalog::{Category, TextureCatalog};
use data::game::texture::edits::{Edits, Rgba};
use data::game::texture::items::{Filter, Group, Items};
use data::game::texture::uses::LevelUses;
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack, panels_menu};
use ui::icon::{Icon, icon_text_button};
use ui::widgets::{scroll_body, segmented};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use thumbs::Thumbs;

/// The panels around the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Browse,
    Info,
    View,
    Adjust,
    Export,
    Combine,
}

impl Panel for P {
    const ALL: &'static [P] = &[P::Browse, P::Info, P::View, P::Adjust, P::Export, P::Combine];

    fn title(self) -> &'static str {
        match self {
            P::Browse => "Textures",
            P::Info => "Info",
            P::View => "View",
            P::Adjust => "Adjust",
            P::Export => "Export",
            P::Combine => "Combine",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Browse => "Every texture and sprite in the game",
            P::Info => "Who uses it, its format and its pixels",
            P::View => "How the picture is shown: alpha, tone, normal maps",
            P::Adjust => "Colour, levels, size and transparency",
            P::Export => "Save pictures, one or many",
            P::Combine => "Make a picture from channels of several textures",
        }
    }
}

fn home(p: P) -> Edge {
    if p == P::Browse { Edge::Left } else { Edge::Right }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(300.0, [Stack::new([P::Browse])]),
        right: Side::new(336.0, [Stack::new([P::Info, P::View, P::Adjust, P::Export, P::Combine])]),
        bottom: Side { collapsed: true, ..Side::new(160.0, []) },
        floats: Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The whole window is the list.
    Library,
    Viewer,
    Atlas,
}

/// A catalogue's items, and whether the levels that use them are in it.
type Indexed = (Arc<Items>, bool);

pub struct Textures {
    mode: Mode,
    dock: Dock<P>,
    atlas: atlas::Editor,

    /// The catalogue `items` was made from.
    catalog: Option<Arc<TextureCatalog>>,
    items: Option<Arc<Items>>,
    indexing: Option<Job<Indexed>>,
    /// Reading every level for the textures it uses.
    uses: Option<Job<Indexed>>,
    levels_known: bool,
    thumbs: Option<Thumbs>,
    loads: Option<Loads>,
    /// A texture asked for before the catalogue was read.
    wanted: Option<String>,

    filter: Filter,
    groups: Vec<Group>,
    /// Items per category under the other filters.
    counts: [usize; Category::ALL.len()],
    /// `groups` is out of date.
    dirty: bool,
    /// Scroll to the selection.
    reveal: bool,
    focus_search: bool,
    columns: usize,
    /// Scroll offsets of the list in the panel and across the window.
    scrolled: [f32; 2],
    selected: Option<usize>,
    marked: Vec<usize>,
    /// Keys of the items the project has its own pictures for.
    repainted: Vec<String>,

    view: ViewState,
    current: Option<Current>,
    /// Image B.
    compare: Option<Arc<Rgba>>,
    /// Image B is one channel, as stored.
    single_b: bool,
    hover: Option<Hover>,
    /// Why the selected texture cannot be shown.
    trouble: Option<String>,
    edits: Edits,
    crop_from: Option<Vec2>,

    out: Output,
    combine: combine::Combine,
    painting: Painting,
    watch: Watch,
    /// The project's repaints as they were last taken in.
    followed: Option<BTreeMap<String, PathBuf>>,
    /// The user's picture for the selection, as last loaded.
    shown_picture: Option<PathBuf>,
}

impl Textures {
    pub fn new(prefs: &Prefs) -> Self {
        let view = ViewState { grid: prefs.textures.pixel_grid, checker: prefs.textures.checker, ..ViewState::default() };
        Self {
            mode: Mode::Library,
            dock: load_dock(prefs, "textures", layout()),
            atlas: atlas::Editor::new(prefs),
            catalog: None,
            items: None,
            indexing: None,
            uses: None,
            levels_known: false,
            thumbs: None,
            loads: None,
            wanted: None,
            filter: Filter::default(),
            groups: Vec::new(),
            counts: [0; Category::ALL.len()],
            dirty: true,
            reveal: false,
            focus_search: false,
            columns: 1,
            scrolled: [0.0; 2],
            selected: None,
            marked: Vec::new(),
            repainted: Vec::new(),
            view,
            current: None,
            compare: None,
            single_b: false,
            hover: None,
            trouble: None,
            edits: Edits::default(),
            crop_from: None,
            out: Output::default(),
            combine: combine::Combine::default(),
            painting: Painting::default(),
            watch: Watch::default(),
            followed: None,
            shown_picture: None,
        }
    }

    pub fn is_on_atlases(&self) -> bool {
        self.mode == Mode::Atlas
    }

    /// The open atlas and how many of its sprites are selected.
    pub fn atlas_open(&self) -> Option<usize> {
        (self.mode == Mode::Atlas && !self.atlas.browsing()).then_some(self.atlas.selected.len())
    }

    /// A picture is open in the viewer.
    pub fn is_viewing(&self) -> bool {
        self.mode == Mode::Viewer && self.selected.is_some()
    }

    // ---- the game's textures ----

    /// Work that goes on whichever section is open: exports, repaints and the files they are
    /// in. Called every frame; `shown` is whether the section is on screen.
    pub fn background(&mut self, cx: &mut Cx, stage: &mut Stage, shown: bool) {
        self.poll_output(cx);
        self.poll_painting(cx);
        self.atlas.poll(cx);
        if shown && self.mode == Mode::Atlas && cx.ctx.memory(|m| m.top_modal_layer().is_none()) {
            self.atlas.file_keys(cx);
        }
        if self.follow_repaints(cx, true) {
            stage.refresh_repaints();
        }
        if !shown && let Some(t) = &self.thumbs {
            t.save_index();
        }
    }

    /// True while the atlas editor holds changes nobody has decided about; it then asks.
    pub fn keeps_open(&mut self) -> bool {
        let held = self.atlas.keeps_open();
        if held {
            self.mode = Mode::Atlas;
        }
        held
    }

    /// Keeps `items` in step with the library. False while there is nothing to show yet.
    fn ready(&mut self, cx: &mut Cx) -> bool {
        let Some(catalog) = cx.lib.textures.clone() else {
            if self.catalog.take().is_some() {
                self.forget_game(cx);
            }
            return false;
        };
        if self.catalog.as_ref().is_none_or(|c| !Arc::ptr_eq(c, &catalog)) {
            self.forget_game(cx);
            let c = catalog.clone();
            self.catalog = Some(catalog.clone());
            self.indexing = Some(Job::start(cx.jobs, cx.ctx, "Sorting textures", move |_| Ok((Arc::new(Items::new(c, None)), false))));
        }
        for slot in [&mut self.indexing, &mut self.uses] {
            match jobs::take(slot) {
                Some(Ok((items, levels))) => {
                    self.levels_known |= levels;
                    self.items = Some(items);
                    (self.dirty, self.followed) = (true, None);
                }
                // Stopped by the user: levels stay unknown until the next start.
                Some(Err(_)) => self.levels_known = true,
                None => {}
            }
        }
        let Some(items) = self.items.clone() else { return false };
        if self.thumbs.is_none() {
            gpu::init(cx.gpu);
            let dir = cx.lib.root.as_ref().and_then(|r| Some(Cache::open(DIRS.dir_name, r).dir()?.join("tiles")));
            let mut t = Thumbs::new(cx.ctx, dir);
            t.set_items(items.clone());
            self.thumbs = Some(t);
            self.loads = Some(Loads::new(cx.ctx, cx.gpu));
            self.atlas.set_game(catalog.clone(), cx.ctx);
        }
        if !self.levels_known && self.uses.is_none() && !cx.lib.levels.is_empty() {
            let (levels, cache) = (cx.lib.levels.clone(), cx.lib.root.as_ref().map(|r| Cache::open(DIRS.dir_name, r)).unwrap_or_else(Cache::none));
            self.uses = Some(Job::start(cx.jobs, cx.ctx, "Reading which levels use a texture", move |p| {
                let uses: LevelUses = match cache.get("texture-levels") {
                    Some(u) => u,
                    None => {
                        let u = LevelUses::scan(&levels, &catalog.defs, p)?;
                        cache.put("texture-levels", &u);
                        u
                    }
                };
                Ok((Arc::new(Items::new(catalog, Some((&uses, &levels)))), true))
            }));
        }
        if let Some(name) = self.wanted.take() {
            self.show_named(&name, cx);
        }
        true
    }

    /// Another install, or none.
    fn forget_game(&mut self, cx: &Cx) {
        (self.items, self.indexing, self.uses) = (None, None, None);
        (self.thumbs, self.loads) = (None, None);
        (self.selected, self.current, self.compare, self.hover, self.trouble) = (None, None, None, None, None);
        self.marked.clear();
        self.groups.clear();
        self.combine = combine::Combine::default();
        (self.levels_known, self.dirty, self.followed, self.shown_picture) = (false, true, None, None);
        for slot in 0..2 {
            gpu::clear(cx.gpu, slot);
        }
    }

    fn show_named(&mut self, name: &str, cx: &mut Cx) {
        let Some(items) = self.items.clone() else {
            self.wanted = Some(name.to_owned());
            return;
        };
        match items.find(name) {
            Some(i) => self.open(i, cx),
            None => cx.notes.error(format!("{name} is not among this game's textures")),
        }
    }

    // ---- the picture in the viewer ----

    fn select(&mut self, i: usize, cx: &mut Cx) {
        if self.selected == Some(i) && (self.mode != Mode::Viewer || self.current.as_ref().is_some_and(|c| c.item == i)) {
            return;
        }
        self.selected = Some(i);
        if self.mode == Mode::Viewer {
            self.load_selected(cx);
        }
    }

    fn open(&mut self, i: usize, cx: &mut Cx) {
        (self.selected, self.reveal) = (Some(i), true);
        self.set_mode(Mode::Viewer, cx);
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Cx) {
        self.reveal |= mode != self.mode;
        self.mode = mode;
        if mode == Mode::Viewer && self.selected.is_some() && self.current.as_ref().map(|c| c.item) != self.selected {
            self.load_selected(cx);
        }
    }

    /// Opens the selection as a new picture: view settings and adjustments that belonged to
    /// the one before are gone.
    fn load_selected(&mut self, cx: &mut Cx) {
        let (Some(i), Some(items)) = (self.selected, self.items.clone()) else { return };
        self.view.reset_for_new_image();
        if !self.out.keep_edits {
            self.edits = Edits::default();
        }
        if self.view.compare == CompareMode::Off {
            self.compare = None;
        }
        (self.trouble, self.crop_from) = (None, None);
        cx.prefs.textures.push_recent(&items.items[i].key);
        self.reload(cx);
    }

    /// Reads the selection again: another mip, layer or picture of the same texture.
    fn reload(&mut self, cx: &mut Cx) {
        let (Some(i), Some(items)) = (self.selected, self.items.clone()) else { return };
        let it = &items.items[i];
        let mine = picture_for(&items.catalog.entries[it.entry], &cx.session.project.repaints).filter(|_| !it.is_sprite()).cloned();
        self.shown_picture.clone_from(&mine);
        if self.mode != Mode::Viewer && self.current.is_none() {
            return;
        }
        let Some(loads) = &mut self.loads else { return };
        loads.forget_adjustment();
        loads.request(0, &items, i, mine.filter(|_| !self.view.before), self.view.mip, self.view.surface);
        if self.view.compare != CompareMode::Off {
            self.request_b();
        }
    }

    fn request_b(&mut self) {
        let (Some(i), Some(items), Some(loads)) = (self.selected, &self.items, &mut self.loads) else { return };
        match self.view.compare_source {
            CompareSource::Original => loads.request(1, items, i, None, self.view.mip, self.view.surface),
            CompareSource::Item(b) => loads.request(1, items, b, None, 0, 0),
        }
    }

    fn set_compare(&mut self, mode: CompareMode, source: CompareSource) {
        // Side by side halves the room for each picture.
        self.view.fit_pending |= (mode == CompareMode::SideBySide) != (self.view.compare == CompareMode::SideBySide);
        let again = self.compare.is_none() || source != self.view.compare_source;
        (self.view.compare, self.view.compare_source) = (mode, source);
        if mode == CompareMode::Off {
            self.compare = None;
        } else if again {
            self.request_b();
        }
    }

    /// The adjustments changed: shows them.
    fn adjust(&mut self, cx: &Cx) {
        if let (Some(l), Some(c)) = (&mut self.loads, &self.current) {
            l.adjust(c, &self.edits, cx.ctx, cx.gpu);
        }
    }

    fn change_mip(&mut self, by: i64, cx: &mut Cx) {
        let Some(c) = &self.current else { return };
        let to = (self.view.mip as i64 + by).clamp(0, c.decoded.mip_count.max(1) as i64 - 1) as usize;
        if to != self.view.mip {
            self.view.mip = to;
            self.reload(cx);
        }
    }

    fn change_surface(&mut self, by: i64, cx: &mut Cx) {
        let Some(c) = &self.current else { return };
        let to = (self.view.surface as i64 + by).clamp(0, c.decoded.surface_count.max(1) as i64 - 1) as usize;
        if to != self.view.surface {
            self.view.surface = to;
            self.reload(cx);
        }
    }

    /// Takes in what the workers finished.
    fn poll_pictures(&mut self, cx: &mut Cx) {
        let Some(loads) = &mut self.loads else { return };
        for l in loads.finished() {
            match (l.slot, l.result) {
                (0, Ok(r)) => {
                    gpu::place(cx.gpu, 0, r.uploaded);
                    let old = self.current.as_ref().filter(|c| c.item == l.item).map(|c| c.shown().width.max(1) as f32);
                    let wide = r.raw.width.max(1) as f32;
                    self.current = Some(Current { item: l.item, painted: l.painted, decoded: r.decoded, raw: r.raw, edited: None, stats: r.stats });
                    self.trouble = None;
                    if let Some(old) = old.filter(|o| *o != wide && self.edits.is_identity()) {
                        // Another mip covers the same part of the view.
                        self.view.zoom *= old / wide;
                        self.view.center *= wide / old;
                    }
                    if !self.edits.is_identity() {
                        self.adjust(cx);
                    }
                }
                (0, Err(e)) => {
                    (self.current, self.hover) = (None, None);
                    self.trouble = Some(format!("{e:#}"));
                }
                (_, Ok(r)) => {
                    gpu::place(cx.gpu, 1, r.uploaded);
                    (self.compare, self.single_b) = (Some(r.raw), r.decoded.single_channel);
                }
                (_, Err(e)) => {
                    (self.compare, self.view.compare) = (None, CompareMode::Off);
                    cx.notes.error(format!("Nothing to compare with: {e:#}"));
                }
            }
        }
        let Some(loads) = &mut self.loads else { return };
        let (resized, again) = loads.adjusted(&mut self.current, cx.gpu);
        self.view.fit_pending |= resized;
        if again {
            self.adjust(cx);
        }
    }

    fn edit_atlas(&mut self, i: usize, cx: &mut Cx) {
        let Some(items) = self.items.clone() else { return };
        let it = &items.items[i];
        let sprite = it.is_sprite().then(|| it.name.clone());
        self.atlas.open_game(&items.catalog.entries[it.entry].stem, sprite, cx);
        self.set_mode(Mode::Atlas, cx);
    }

    // ---- keys and files ----

    fn keys(&mut self, cx: &mut Cx) {
        let ctx = cx.ctx;
        if egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        if self.mode == Mode::Atlas {
            if self.atlas.keys(cx) {
                self.set_mode(Mode::Library, cx);
            }
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        // Enter and Space press the focused button, and the arrows move between buttons.
        let free = ctx.memory(|m| m.focused().is_none());
        for e in ctx.input(|i| i.events.clone()) {
            let (key, m) = match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => (key, modifiers),
                egui::Event::Copy => (Key::C, egui::Modifiers::COMMAND),
                _ => continue,
            };
            if m.command {
                match key {
                    Key::F => self.focus_search = true,
                    Key::B => self.ask_batch(if self.marked.is_empty() { BatchScope::Listed } else { BatchScope::Marked }),
                    Key::C if !typing && self.mode == Mode::Viewer => self.copy_picture(cx),
                    Key::D if !typing => {
                        if let Some(i) = self.selected {
                            self.toggle_favourite(i, cx);
                        }
                    }
                    Key::A if !typing && self.mode == Mode::Library => self.marked = self.listed(cx),
                    _ => {}
                }
                continue;
            }
            if typing || m.alt {
                continue;
            }
            match key {
                Key::ArrowLeft if free => self.step(-1, 0, cx),
                Key::ArrowRight if free => self.step(1, 0, cx),
                Key::ArrowUp if free => self.step(0, -1, cx),
                Key::ArrowDown if free => self.step(0, 1, cx),
                Key::Enter if free && self.mode == Mode::Library => {
                    if let Some(i) = self.selected {
                        self.open(i, cx);
                    }
                }
                Key::Escape => self.leave_one(cx),
                _ if self.mode == Mode::Viewer => self.viewer_key(key, cx),
                _ => {}
            }
        }
    }

    /// Escape: out of the innermost thing.
    fn leave_one(&mut self, cx: &mut Cx) {
        if self.view.crop_tool || self.view.pick_key {
            (self.view.crop_tool, self.view.pick_key, self.crop_from) = (false, false, None);
        } else if self.view.compare != CompareMode::Off && self.mode == Mode::Viewer {
            self.set_compare(CompareMode::Off, self.view.compare_source);
        } else if self.mode == Mode::Viewer {
            self.set_mode(Mode::Library, cx);
        } else {
            self.marked.clear();
        }
    }

    fn viewer_key(&mut self, key: Key, cx: &mut Cx) {
        let zoom = |v: &mut ViewState, by: f32| v.zoom = (v.zoom * by).clamp(*view::ZOOM.start(), *view::ZOOM.end());
        let v = &mut self.view;
        match key {
            Key::F => v.fit_pending = true,
            Key::Num0 => v.zoom = 1.0,
            Key::Plus | Key::Equals => zoom(v, 1.25),
            Key::Minus => zoom(v, 0.8),
            Key::R => v.isolate(0),
            Key::G => v.isolate(1),
            Key::B => v.isolate(2),
            Key::A => v.isolate(3),
            Key::C => v.channels = [true; 4],
            Key::T => self.toggle_tile(),
            Key::P => self.toggle_grid(cx),
            Key::I => v.invert = !v.invert,
            Key::H => v.false_color = !v.false_color,
            Key::N => {
                v.normal = match v.normal {
                    NormalView::Off => NormalView::Rebuilt,
                    NormalView::Rebuilt => NormalView::Lit,
                    NormalView::Lit => NormalView::Off,
                }
            }
            Key::OpenBracket => self.change_mip(-1, cx),
            Key::CloseBracket => self.change_mip(1, cx),
            Key::PageUp => self.change_surface(-1, cx),
            Key::PageDown => self.change_surface(1, cx),
            _ => {}
        }
    }

    fn can_export(&self) -> bool {
        match self.mode {
            Mode::Atlas => self.atlas.can_export(),
            Mode::Library => self.items.is_some(),
            Mode::Viewer => self.current.is_some(),
        }
    }

    /// Ctrl+E and the button in the top bar.
    fn export_now(&mut self, cx: &mut Cx) {
        match (self.mode, self.selected) {
            (Mode::Atlas, _) => self.atlas.export_now(cx),
            (Mode::Library, _) if !self.marked.is_empty() => self.ask_batch(BatchScope::Marked),
            (Mode::Library, Some(i)) => self.export_item(i, cx),
            (Mode::Viewer, Some(_)) => self.export_current(cx),
            _ => self.ask_batch(BatchScope::Listed),
        }
    }

    /// A picture dropped on the viewer repaints the open texture; atlases, Lua files and
    /// pictures dropped on the editor open there.
    fn take_files(&mut self, cx: &mut Cx) {
        let files: Vec<PathBuf> = cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if files.is_empty() {
            return;
        }
        let lua = files.iter().any(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("lua") || e == data::game::texture::atlas::project::PROJECT_EXT));
        if lua || self.mode == Mode::Atlas {
            self.set_mode(Mode::Atlas, cx);
            self.atlas.take_files(files, cx);
        } else if let (Mode::Viewer, Some((_, entry))) = (self.mode, self.selected_texture()) {
            self.replace_with(entry, files[0].clone(), cx);
        } else {
            cx.notes.info("Open a texture first, then drop your picture on it");
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx) {
        match p {
            P::Browse => self.browse_panel(ui, cx),
            P::Info => scroll_body(ui, "texture-info", |ui| self.info_panel(ui, cx)),
            P::View => scroll_body(ui, "texture-view", |ui| self.view_panel(ui, cx)),
            P::Adjust => scroll_body(ui, "texture-adjust", |ui| self.adjust_panel(ui, cx)),
            P::Export => scroll_body(ui, "texture-export", |ui| self.export_panel(ui, cx)),
            P::Combine => scroll_body(ui, "texture-combine", |ui| self.combine_panel(ui, cx)),
        }
    }
}

impl Pane for Textures {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        let area = ui.max_rect();
        let ready = self.ready(cx);
        self.take_files(cx);
        self.keys(cx);
        if self.mode == Mode::Atlas {
            if let Some(t) = &mut self.thumbs {
                self.dirty |= t.poll();
            }
            let (thumbs, items) = (&mut self.thumbs, &self.items);
            self.atlas.show(ui, cx, &mut |key| thumbs.as_mut()?.get(items.as_ref()?.index(key)?).cloned());
            if let Some(t) = &mut self.thumbs {
                t.flush();
            }
            return;
        }
        if !ready {
            super::studio::waiting(ui, cx);
            return;
        }
        if let Some(t) = &mut self.thumbs
            && t.poll()
        {
            self.dirty = true;
        }
        self.poll_pictures(cx);
        if self.mode == Mode::Library {
            self.library(ui, cx);
        } else {
            // The dock draws panels that change the rest of the section.
            let mut dock = std::mem::replace(&mut self.dock, Dock::new(layout()));
            let centre = dock.show(ui, area, &mut |ui, p| self.panel(ui, p, cx));
            let mut view = ui.new_child(UiBuilder::new().id_salt("texture-viewer").max_rect(centre));
            view.set_clip_rect(centre);
            self.viewport(&mut view, cx, centre);
            dock.show_floats(ui, area, &mut |ui, p| self.panel(ui, p, cx));
            self.dock = dock;
        }
        self.batch_window(cx);
        if let Some(t) = &mut self.thumbs {
            t.flush();
        }
    }

    fn bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        ui.add_enabled_ui(self.can_export(), |ui| {
            let what = match self.mode {
                Mode::Atlas => "Save the sprites as pictures  Ctrl+E",
                _ if !self.marked.is_empty() => "Save the marked textures as pictures  Ctrl+E",
                _ => "Save it as a PNG in the export folder  Ctrl+E",
            };
            if icon_text_button(ui, Icon::Export, "Export").on_hover_text(what).clicked() {
                self.export_now(cx);
            }
        });
        let mut mode = self.mode;
        if segmented(ui, &mut mode, &[(Mode::Library, "Library"), (Mode::Viewer, "Viewer"), (Mode::Atlas, "Atlases")]) {
            self.set_mode(mode, cx);
        }
    }

    fn export(&mut self, cx: &mut Cx) {
        if self.can_export() {
            self.export_now(cx);
        }
    }

    fn shortcuts(&self, _k: &Keys) -> Vec<(String, &'static str)> {
        match self.mode {
            Mode::Atlas => super::keys_and_moves(&[
                ("V", "Select"),
                ("N", "Add a sprite"),
                ("Arrows", "Move the sprite by a pixel, with Shift by ten"),
                ("[ and ]", "Sprite before or after"),
                ("Ctrl+A", "Select every sprite"),
                ("F2", "Rename"),
                ("Ctrl+D", "Duplicate"),
                ("Delete", "Delete"),
                ("Ctrl+C", "Copy its Lua"),
                ("Ctrl+V", "Paste Lua"),
                ("F", "Show the whole atlas"),
                ("Shift+F", "Show the sprite"),
                ("+ and -", "Zoom"),
                ("T", "Lua colours"),
                ("O", "Outlines"),
                ("L", "Names"),
                ("U", "Unused areas"),
                ("P", "Pixel grid"),
                ("Ctrl+S", "Save the atlas"),
                ("Ctrl+O", "Open an atlas"),
            ]),
            _ => super::keys_and_moves(&[
                ("Arrows", "Texture before or after"),
                ("Enter", "Open it"),
                ("Esc", "Back to the library"),
                ("Ctrl+F", "Search"),
                ("Ctrl+D", "Mark as a favourite"),
                ("Ctrl+A", "Mark everything listed"),
                ("Ctrl+B", "Export many"),
                ("Ctrl+C", "Copy the picture"),
                ("F", "Fit"),
                ("0", "Real size"),
                ("+ and -", "Zoom"),
                ("R, G, B, A", "One channel by itself"),
            ]),
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx, _stage: &mut Stage) {
        match self.mode {
            Mode::Atlas => self.atlas.view_menu(ui, cx),
            Mode::Viewer => {
                ui.menu_button("Panels", |ui| panels_menu(ui, &mut self.dock, home));
                if ui.button("Put panels back").on_hover_text("The arrangement this section came with").clicked() {
                    self.dock = Dock::new(layout());
                    self.dock.mark_changed();
                }
                if ui.checkbox(&mut self.view.grid, "Pixel grid").changed() {
                    cx.prefs.textures.pixel_grid = self.view.grid;
                }
                ui.checkbox(&mut self.view.outlines, "Sprite outlines");
            }
            Mode::Library => {
                ui.checkbox(&mut cx.prefs.textures.list, "As a list");
            }
        }
        ui.separator();
    }

    fn hint(&self, _cx: &Cx, _stage: &Stage) -> String {
        match self.mode {
            Mode::Library => "Arrows move, Enter opens, Ctrl-click marks, Ctrl+F searches".into(),
            Mode::Viewer if self.current.is_some() => "Drag to move, wheel to zoom, double-click for actual size, arrows for the next texture, Esc for the library".into(),
            Mode::Viewer => String::new(),
            Mode::Atlas => self.atlas.hint(),
        }
    }

    fn act(&mut self, action: Action, cx: &mut Cx, _stage: &mut Stage) {
        if let Action::ShowTexture(name) = action {
            self.ready(cx);
            self.show_named(&name, cx);
        }
    }

    fn leave(&mut self, _cx: &mut Cx, _stage: &mut Stage) {
        (self.view.crop_tool, self.view.pick_key, self.crop_from) = (false, false, None);
        self.atlas.leave();
    }

    fn history(&self) -> Option<[Option<String>; 2]> {
        (self.mode == Mode::Atlas).then(|| self.atlas.history())
    }

    fn step_history(&mut self, redo: bool, cx: &mut Cx) {
        self.atlas.step_history(redo, cx);
    }

    fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "textures", &mut self.dock);
        self.atlas.store(prefs);
    }
}

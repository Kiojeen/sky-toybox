//! The editor for packed atlases: a sheet with its sprite regions on a canvas, the sprites in
//! a list, and panels for names, crops, colours and export. It works on copies; the game's
//! files are only read. Its documents are files of their own with their own undo.

mod canvas;
mod edit;
mod gallery;
mod inspector;
pub mod jobs;
mod list;
mod pack;
mod sheet;
mod windows;

use crate::core::{Cx, Pick, Prefs};
use crate::sections::{load_dock, store_dock};
use egui::{Key, UiBuilder, Vec2};
use gallery::Tiles;
use jobs::{Done, Wants};
use serde::{Deserialize, Serialize};
use data::game::texture::atlas::PixelRect;
use data::game::texture::atlas::doc::{ImageSource, Merge, Project, Region, SheetDoc, new_id};
use data::game::texture::atlas::lua::{RegionDef, region_line, unique_name};
use data::game::texture::atlas::pack::FreeSpace;
use data::game::texture::atlas::project::{FileIssues, GameAtlases, defs_for_export};
use data::game::texture::catalog::TextureCatalog;
use ui::dock::{Dock, DockLayout, Edge, Panel, Side, Stack};
use ui::widgets::scroll_body;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum P {
    Sprites,
    Sprite,
    Sheet,
    Export,
}

impl Panel for P {
    const ALL: &'static [P] = &[P::Sprites, P::Sprite, P::Sheet, P::Export];

    fn title(self) -> &'static str {
        match self {
            P::Sprites => "Sprites",
            P::Sprite => "Sprite",
            P::Sheet => "Sheet",
            P::Export => "Export",
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            P::Sprites => "Every sprite of the open atlas",
            P::Sprite => "Name, crop and colour of the selected sprite",
            P::Sheet => "The atlas picture, its Lua files and free space",
            P::Export => "Sprites as pictures, crops and colours as Lua or JSON",
        }
    }
}

fn home(p: P) -> Edge {
    if p == P::Sprites { Edge::Left } else { Edge::Right }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(300.0, [Stack::new([P::Sprites])]),
        right: Side::new(324.0, [Stack::new([P::Sprite, P::Sheet, P::Export])]),
        bottom: Side { collapsed: true, ..Side::new(160.0, []) },
        floats: Vec::new(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tool {
    #[default]
    Select,
    /// Drag on the sheet to add a region.
    Add,
}

/// Around the sheet, as in the viewer.
const SURROUND: egui::Color32 = egui::Color32::from_rgb(19, 20, 22);

/// Where to go once the game's atlases are read.
#[derive(Clone, Debug)]
pub enum Jump {
    Atlas(String),
    /// `stem` is the atlas to look on when several have a sprite of this name.
    Sprite { stem: Option<String>, name: String },
}

/// Which sprites the Export panel writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ExportSet {
    Selected,
    /// What the list shows with its filter.
    Shown,
    #[default]
    All,
}

/// What to do once unsaved changes are dealt with.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    /// Open this project file, or start with nothing.
    Replace(Option<PathBuf>),
    CloseSheet(u64),
    Quit,
}

/// The name being typed in the inspector.
#[derive(Default)]
struct Rename {
    id: u64,
    text: String,
    focus: bool,
}

/// Unused space of the sheet at one revision.
struct Unused {
    key: (u64, u64),
    rects: Vec<PixelRect>,
    share: f32,
    largest: Option<PixelRect>,
}

pub struct Editor {
    dock: Dock<P>,
    pub project: Project,
    pub game: Option<Arc<GameAtlases>>,
    game_loading: bool,
    jump: Option<Jump>,
    gallery: gallery::Gallery,

    /// Selected regions; the last one is shown in the inspector.
    pub selected: Vec<u64>,
    /// Under the pointer in the list and on the canvas.
    list_hover: Option<u64>,
    canvas_hover: Option<u64>,
    /// Scroll the list to the selection.
    reveal: bool,
    /// Bring the selection into view on the canvas.
    focus_selection: bool,
    view: canvas::View,
    /// The canvas, as last drawn.
    drawn: egui::Rect,
    pub tool: Tool,
    drag: Option<canvas::Drag>,
    show_unused: bool,
    unused: Option<Unused>,
    /// Pointer position in sheet pixels.
    pointer: Option<(u32, u32)>,

    filter: String,
    focus_search: bool,
    order: list::Order,
    /// How far the list is scrolled.
    list_scroll: f32,
    thumbs: HashMap<u64, list::Thumb>,
    sheet_filter: String,
    rename: Rename,
    /// The hex colour while it is typed.
    typed_hex: Option<String>,
    preview: Option<inspector::Preview>,
    export_set: ExportSet,
    all_sheets: bool,

    pack: pack::PackWindow,
    detect: windows::DetectWindow,
    paste: windows::PasteWindow,
    problems: Vec<FileIssues>,
    show_problems: bool,
    confirm: Option<Confirm>,
    after_save: Option<Confirm>,
    /// The user chose to lose unsaved changes on the way out.
    let_go: bool,

    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    running: usize,
    job: Option<crate::core::Job<Done>>,
    asking: Option<(Wants, Option<Pick>)>,
    saving: bool,
    loading: Option<u64>,
    uploading: bool,
    /// (sheet, pixels, tints) asked for, and on the graphics card.
    wanted: (u64, u64, u64),
    uploaded: (u64, u64, u64),
}

/// `1 sprite`, `12 sprites`.
pub fn sprites(n: usize) -> String {
    if n == 1 { "1 sprite".into() } else { format!("{n} sprites") }
}

/// Ids for [`Merge::Field`].
mod field {
    pub const NUDGE: u64 = 1;
    pub const POSITION: u64 = 2;
    pub const TINT: u64 = 3;
}

impl Editor {
    pub fn new(prefs: &Prefs) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            dock: load_dock(prefs, "atlas", layout()),
            project: Project::default(),
            game: None,
            game_loading: false,
            jump: None,
            gallery: gallery::Gallery::default(),
            selected: Vec::new(),
            list_hover: None,
            canvas_hover: None,
            reveal: false,
            focus_selection: false,
            view: canvas::View::default(),
            drawn: egui::Rect::NOTHING,
            tool: Tool::Select,
            drag: None,
            show_unused: false,
            unused: None,
            pointer: None,
            filter: String::new(),
            focus_search: false,
            order: list::Order::default(),
            list_scroll: 0.0,
            thumbs: HashMap::new(),
            sheet_filter: String::new(),
            rename: Rename::default(),
            typed_hex: None,
            preview: None,
            export_set: ExportSet::All,
            all_sheets: false,
            pack: pack::PackWindow::default(),
            detect: windows::DetectWindow::default(),
            paste: windows::PasteWindow::default(),
            problems: Vec::new(),
            show_problems: false,
            confirm: None,
            after_save: None,
            let_go: false,
            tx,
            rx,
            running: 0,
            job: None,
            asking: None,
            saving: false,
            loading: None,
            uploading: false,
            wanted: (0, 0, 0),
            uploaded: (0, 0, 0),
        }
    }

    /// The install's atlases are listed in the background.
    pub fn set_game(&mut self, catalog: Arc<TextureCatalog>, ctx: &egui::Context) {
        self.game = None;
        self.game_loading = true;
        self.spawn(ctx, move || Done::Game(Arc::new(GameAtlases::new(catalog))));
    }

    /// Shows a game atlas, and a sprite on it.
    pub fn open_game(&mut self, stem: &str, sprite: Option<String>, cx: &mut Cx) {
        self.jump_to(sprite.map_or_else(|| Jump::Atlas(stem.to_owned()), |name| Jump::Sprite { stem: Some(stem.to_owned()), name }), cx);
    }

    /// Another sheet is open: its own view, no selection.
    fn sheet_changed(&mut self) {
        self.selected.clear();
        (self.list_hover, self.canvas_hover) = (None, None);
        self.drag = None;
        self.view = canvas::View::default();
        self.thumbs.clear();
        self.preview = None;
        self.detect.forget();
        self.tool = Tool::Select;
        self.list_scroll = 0.0;
    }

    fn hovered(&self) -> Option<u64> {
        self.list_hover.or(self.canvas_hover)
    }

    /// The region the inspector shows.
    pub fn primary(&self) -> Option<&Region> {
        self.project.sheet()?.region(*self.selected.last()?)
    }

    fn has_image(&self) -> bool {
        self.project.sheet().is_some_and(|s| s.pixels().is_some())
    }

    fn select(&mut self, id: u64, add: bool) {
        if !add {
            self.selected = vec![id];
        } else if let Some(i) = self.selected.iter().position(|&s| s == id) {
            self.selected.remove(i);
        } else {
            self.selected.push(id);
        }
    }

    /// Unused space of the open sheet, worked out again when it changed.
    fn unused(&mut self) -> Option<&Unused> {
        let s = self.project.sheet()?;
        let key = (s.uid, s.revision);
        if self.unused.as_ref().is_none_or(|u| u.key != key) {
            let (rects, share) = s.unused();
            let used: Vec<PixelRect> = s.regions().iter().map(|r| s.rect(r)).collect();
            let space = FreeSpace::around(s.size.0, s.size.1, &used, 0);
            let largest = space.rects().iter().copied().filter(|r| r.w > 0).max_by_key(|r| (u64::from(r.w) * u64::from(r.h), r.w.min(r.h)));
            self.unused = Some(Unused { key, rects, share, largest });
        }
        self.unused.as_ref()
    }

    pub fn can_export(&self) -> bool {
        self.has_image() && self.project.sheet().is_some_and(|s| !s.regions().is_empty())
    }

    /// What undo and redo would do.
    pub fn history(&self) -> [Option<String>; 2] {
        let s = self.project.sheet();
        [s.and_then(SheetDoc::undo_label), s.and_then(SheetDoc::redo_label)].map(|l| l.map(|l| l.to_lowercase().replace("lua", "Lua")))
    }

    /// Save and open mean the atlas while it is on screen. Takes the keys before the app does;
    /// the File menu keeps meaning the project.
    pub fn file_keys(&mut self, cx: &mut Cx) {
        let shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        let sheets = !self.project.sheets.is_empty();
        // The longer chord first: egui matches a chord even when more modifiers are held.
        let [save_as, save, open] = cx.ctx.input_mut(|i| {
            [sheets && i.consume_key(shift, Key::S), sheets && i.consume_key(egui::Modifiers::COMMAND, Key::S), i.consume_key(egui::Modifiers::COMMAND, Key::O)]
        });
        if save && !self.project.unsaved() {
            cx.notes.info("The atlas has no changes to save");
        } else if save || save_as {
            self.save(save_as, cx);
        }
        if open {
            self.ask(Wants::Open, cx);
        }
    }

    /// Unsaved changes, unless the user let go of them. Asks about them.
    pub fn keeps_open(&mut self) -> bool {
        if std::mem::take(&mut self.let_go) || !self.project.unsaved() {
            return false;
        }
        self.confirm = Some(Confirm::Quit);
        true
    }

    pub fn leave(&mut self) {
        self.drag = None;
        self.tool = Tool::Select;
    }

    pub fn store(&mut self, prefs: &mut Prefs) {
        store_dock(prefs, "atlas", &mut self.dock);
    }

    pub fn hint(&self) -> String {
        if self.browsing() {
            return "Click an atlas to open it, or drop a picture and its Lua file here".into();
        }
        if self.tool == Tool::Add {
            return "Drag a frame around a sprite. Right-drag moves the sheet, Esc stops".into();
        }
        if self.selected.is_empty() {
            return "Click a sprite to select it, Shift-drag for several, N adds one, drag to move the sheet, wheel to zoom".into();
        }
        "Drag the frame or its handles, arrows nudge by a pixel, F2 renames, Delete removes, [ and ] for the next sprite".into()
    }

    pub fn view_menu(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        crate::sections::dock_menu(ui, &mut self.dock, home, || Dock::new(layout()));
        self.display_toggles(ui, cx);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, tiles: &mut Tiles) {
        let area = ui.max_rect();
        // Regions can go away with an undo or an import.
        let sheet = self.project.sheet();
        self.selected.retain(|&id| sheet.is_some_and(|s| s.region(id).is_some()));
        self.refresh(cx);
        self.list_hover = None;
        // The dock draws panels that change the rest of the editor.
        let mut dock = std::mem::replace(&mut self.dock, Dock::new(layout()));
        let mut asked = None;
        let centre = dock.show(ui, area, &mut |ui, p| self.panel(ui, p, cx, &mut asked, tiles));
        let mut view = ui.new_child(UiBuilder::new().id_salt("atlas-canvas").max_rect(centre));
        view.set_clip_rect(centre);
        self.viewport(&mut view, cx, centre, &mut asked, tiles);
        dock.show_floats(ui, area, &mut |ui, p| self.panel(ui, p, cx, &mut asked, tiles));
        self.dock = dock;
        if let Some(a) = asked {
            self.answer(a, cx);
        }
        self.detect_card(cx, centre);
        self.windows(cx);
    }

    fn panel(&mut self, ui: &mut egui::Ui, p: P, cx: &mut Cx, asked: &mut Option<Ask>, tiles: &mut Tiles) {
        if p != P::Sprites && self.project.sheet().is_none() {
            ui::widgets::empty_state(ui, ui::icon::Icon::Atlas, "No atlas open", "Pick one in the middle, or open your own.", None);
            return;
        }
        match p {
            P::Sprites => self.sprites_panel(ui, cx, asked, tiles),
            P::Sprite => scroll_body(ui, "atlas-sprite", |ui| match self.selected.len() {
                0 => self.nothing_selected(ui),
                1 => self.sprite_panel(ui, cx, asked),
                _ => self.several_panel(ui, cx, asked),
            }),
            P::Sheet => scroll_body(ui, "atlas-sheet", |ui| self.sheet_panel(ui, cx)),
            P::Export => scroll_body(ui, "atlas-export", |ui| self.export_panel(ui, cx)),
        }
    }

    fn answer(&mut self, a: Ask, cx: &mut Cx) {
        match a {
            Ask::Rename => self.start_rename(),
            Ask::Duplicate => self.duplicate(),
            Ask::Trim => self.trim(cx),
            Ask::CopyLua => self.copy_lua(cx),
            Ask::Export => {
                let ids = self.selected.clone();
                self.export(&ids, cx);
            }
            Ask::Show => self.focus_selection = true,
            Ask::Delete => self.delete(),
        }
    }
}

/// What a menu or button wants done with the selection. Done after everything is drawn.
#[derive(Clone, Copy, Debug)]
pub enum Ask {
    Rename,
    Duplicate,
    Trim,
    CopyLua,
    Export,
    Show,
    Delete,
}

/// Where a region came from: `UIPackedAtlas.lua, line 12` and the whole path.
fn origin(r: &Region) -> Option<(String, String)> {
    let full = r.from.as_deref()?;
    let name = std::path::Path::new(full).file_name()?.to_string_lossy().into_owned();
    Some((r.def.line.map(|l| format!("{name}, line {l}")).unwrap_or(name), full.to_string()))
}

/// What a sheet's picture is.
fn source_text(s: &SheetDoc) -> String {
    match &s.source {
        ImageSource::Game(stem) => format!("{stem}.ktx in the game"),
        ImageSource::File(p) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        ImageSource::Memory => "Not saved yet".into(),
        ImageSource::Missing => "Not found".into(),
    }
}

#[cfg(test)]
impl Editor {
    /// Work is going on that changes what is shown.
    pub fn busy(&self) -> bool {
        self.running > 0 || self.game_loading || self.pack.stale || self.job.is_some()
    }

    pub fn find_framed_too(&mut self) {
        self.detect.skip = false;
    }

    pub fn show_pack(&mut self) {
        self.pack.open = true;
    }

    pub fn show_paste(&mut self, lua: &str) {
        self.paste.load(None, lua.to_owned());
    }

    pub fn zoom(&self) -> f32 {
        self.view.zoom
    }

    /// The middle of the selected sprite in the window, as last drawn.
    pub fn on_screen(&self) -> Option<egui::Pos2> {
        let (s, r) = (self.project.sheet()?, self.primary()?);
        let [x0, y0, x1, y1] = r.def.px(s.size.0, s.size.1).map(|v| v as f32);
        Some(self.view.screen(self.drawn, egui::vec2((x0 + x1) * 0.5, (y0 + y1) * 0.5)))
    }
}

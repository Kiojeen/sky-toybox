//! The atlas document: sheets with their sprite regions, undo history and names.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::game::texture::atlas::PixelRect;
use crate::game::texture::atlas::lua::{self, RegionDef};
use crate::game::texture::atlas::pixels::{AlphaKind, unused_rects};
use crate::game::texture::atlas::sheet::Sheet;

/// Most undo steps a sheet keeps.
const HISTORY: usize = 200;
/// Edits of one field this close together are one undo step.
const MERGE: Duration = Duration::from_millis(900);

/// Which edits become one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merge {
    No,
    /// Every edit of one drag, however long it takes.
    Drag(u64),
    /// Edits of one field in quick succession (a slider, typed digits).
    Field(u64),
}

/// A number no other region or sheet of this run has.
pub fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A sprite region being edited.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub id: u64,
    pub def: RegionDef,
    /// Lua file it was read from; `None` for regions made here.
    pub from: Option<Arc<str>>,
}

impl Region {
    pub fn new(def: RegionDef) -> Self {
        Self { id: new_id(), def, from: None }
    }

    pub fn from_file(def: RegionDef, file: &Arc<str>) -> Self {
        Self { id: new_id(), def, from: Some(Arc::clone(file)) }
    }
}

/// Where a sheet's pixels come from.
#[derive(Clone, Debug, PartialEq)]
pub enum ImageSource {
    /// A texture of the game, by file name without extension.
    Game(String),
    File(PathBuf),
    /// Packed here and not saved yet.
    Memory,
    /// The Lua names an image that could not be found.
    Missing,
}

/// What undo restores.
#[derive(Clone)]
struct State {
    regions: Arc<Vec<Region>>,
    /// Pixels changed here (packed or added sprites); `None` = as in the source.
    painted: Option<Arc<Sheet>>,
}

impl State {
    fn same(&self, o: &State) -> bool {
        let painted = match (&self.painted, &o.painted) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        painted && (Arc::ptr_eq(&self.regions, &o.regions) || self.regions == o.regions)
    }
}

struct Step {
    label: &'static str,
    before: State,
    merge: Merge,
    at: Instant,
}

/// One atlas image and its sprites.
pub struct SheetDoc {
    pub uid: u64,
    /// Logical image name written to the Lua.
    pub name: String,
    pub source: ImageSource,
    pub size: (u32, u32),
    /// False while `size` is only assumed (the image is missing).
    pub size_known: bool,
    pub alpha: Option<AlphaKind>,
    /// Pixels from `source` once loaded.
    pub loaded: Option<Arc<Sheet>>,
    pub error: Option<String>,
    now: State,
    /// As opened.
    original: State,
    saved: State,
    undo: Vec<Step>,
    redo: Vec<(&'static str, State)>,
    /// Changes whenever the regions or pixels do.
    pub revision: u64,
    /// The project file holds this sheet, so it stays even when it has no edits.
    pub in_project: bool,
}

impl SheetDoc {
    pub fn new(name: &str, source: ImageSource, size: (u32, u32), regions: Vec<Region>) -> Self {
        let state = State { regions: Arc::new(regions), painted: None };
        Self {
            uid: new_id(),
            name: name.to_string(),
            size_known: source != ImageSource::Missing,
            source,
            size: (size.0.max(1), size.1.max(1)),
            alpha: None,
            loaded: None,
            error: None,
            now: state.clone(),
            original: state.clone(),
            saved: state,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: new_id(),
            in_project: false,
        }
    }

    /// A sheet packed here.
    pub fn from_pixels(sheet: Sheet, regions: Vec<Region>) -> Self {
        let mut d = Self::new(&sheet.name.clone(), ImageSource::Memory, (sheet.width, sheet.height), regions);
        d.now.painted = Some(Arc::new(sheet));
        d.original = d.now.clone();
        d
    }

    pub fn regions(&self) -> &[Region] {
        &self.now.regions
    }

    pub fn region(&self, id: u64) -> Option<&Region> {
        self.now.regions.iter().find(|r| r.id == id)
    }

    pub fn rect(&self, r: &Region) -> PixelRect {
        r.def.pixel_rect(self.size.0, self.size.1)
    }

    pub fn defs(&self) -> Vec<RegionDef> {
        self.now.regions.iter().map(|r| r.def.clone()).collect()
    }

    /// The pixels as edited.
    pub fn pixels(&self) -> Option<&Arc<Sheet>> {
        self.now.painted.as_ref().or(self.loaded.as_ref())
    }

    /// Pixels that only exist here (they need a file of their own when saving).
    pub fn painted(&self) -> Option<&Arc<Sheet>> {
        self.now.painted.as_ref()
    }

    /// Different from how it was opened.
    pub fn edited(&self) -> bool {
        !self.now.same(&self.original)
    }

    /// Different from the project file.
    pub fn unsaved(&self) -> bool {
        self.source == ImageSource::Memory || !self.now.same(&self.saved)
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.now.clone();
        self.in_project = true;
    }

    /// Changes the regions as one undo step, or as part of the last one.
    pub fn edit(&mut self, label: &'static str, merge: Merge, f: impl FnOnce(&mut Vec<Region>)) {
        let before = self.now.clone();
        f(Arc::make_mut(&mut self.now.regions));
        self.push(label, merge, before);
    }

    /// Replaces pixels and regions together.
    pub fn edit_pixels(&mut self, label: &'static str, sheet: Sheet, f: impl FnOnce(&mut Vec<Region>)) {
        let before = self.now.clone();
        self.size = (sheet.width, sheet.height);
        self.now.painted = Some(Arc::new(sheet));
        f(Arc::make_mut(&mut self.now.regions));
        self.push(label, Merge::No, before);
    }

    fn push(&mut self, label: &'static str, merge: Merge, before: State) {
        if self.now.same(&before) {
            return;
        }
        self.redo.clear();
        self.revision = new_id();
        let now = Instant::now();
        if merge != Merge::No
            && let Some(last) = self.undo.last_mut()
            && last.merge == merge
            && (matches!(merge, Merge::Drag(_)) || now.duration_since(last.at) < MERGE)
        {
            last.at = now;
            // Dragged back to where it started: nothing to undo.
            if last.before.same(&self.now) {
                self.undo.pop();
            }
            return;
        }
        self.undo.push(Step { label, before, merge, at: now });
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
    }

    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.last().map(|s| s.label)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|s| s.0)
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else { return false };
        let after = std::mem::replace(&mut self.now, step.before);
        self.redo.push((step.label, after));
        self.restored();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((label, after)) = self.redo.pop() else { return false };
        let before = std::mem::replace(&mut self.now, after);
        self.undo.push(Step { label, before, merge: Merge::No, at: Instant::now() });
        self.restored();
        true
    }

    /// Back to how the sheet was opened, as one undo step.
    pub fn revert(&mut self) {
        let before = std::mem::replace(&mut self.now, self.original.clone());
        if let Some(s) = self.pixels() {
            self.size = (s.width, s.height);
        }
        self.push("Revert", Merge::No, before);
    }

    /// Takes back a drag that was cancelled; it cannot be redone.
    pub fn cancel_drag(&mut self, key: u64) {
        if self.undo.last().is_some_and(|s| s.merge == Merge::Drag(key)) {
            self.undo();
            self.redo.pop();
        }
    }

    fn restored(&mut self) {
        self.revision = new_id();
        if let Some(s) = self.pixels() {
            self.size = (s.width, s.height);
        }
    }

    /// Gives regions of a sheet that was just made other names (no undo step).
    pub fn rename_all(&mut self, names: &[(u64, String)]) {
        let regions = Arc::make_mut(&mut self.now.regions);
        for (id, name) in names {
            if let Some(r) = regions.iter_mut().find(|r| r.id == *id) {
                r.def.name = name.clone();
            }
        }
        self.original = self.now.clone();
        self.revision = new_id();
    }

    /// Rectangles no sprite covers, and their share of the sheet (0..1).
    pub fn unused(&self) -> (Vec<PixelRect>, f32) {
        let used: Vec<PixelRect> = self.regions().iter().map(|r| self.rect(r)).collect();
        let free = unused_rects(self.size.0, self.size.1, &used);
        let area: u64 = free.iter().map(|r| r.w as u64 * r.h as u64).sum();
        let share = area as f32 / (self.size.0 as u64 * self.size.1 as u64) as f32;
        (free, share)
    }

    /// Reads regions into this sheet. `replace` drops the ones it has; otherwise
    /// same names are updated in place and new ones added. Returns (updated, added).
    pub fn import(&mut self, defs: Vec<RegionDef>, from: Option<&Arc<str>>, replace: bool) -> (usize, usize) {
        let name = self.name.clone();
        let (mut updated, mut added) = (0, 0);
        self.edit("Import Lua", Merge::No, |regions| {
            let mut old = if replace { Vec::new() } else { std::mem::take(regions) };
            for mut def in defs {
                def.image = name.clone();
                match old.iter_mut().find(|r| r.def.name == def.name) {
                    Some(r) => {
                        (r.def, r.from) = (def, from.cloned());
                        updated += 1;
                    }
                    None => {
                        old.push(Region { id: new_id(), def, from: from.cloned() });
                        added += 1;
                    }
                }
            }
            *regions = old;
        });
        (updated, added)
    }
}

/// The sheets open together, saved as one project file.
#[derive(Default)]
pub struct Project {
    pub path: Option<PathBuf>,
    pub sheets: Vec<SheetDoc>,
    pub active: usize,
}

impl Project {
    pub fn sheet(&self) -> Option<&SheetDoc> {
        self.sheets.get(self.active)
    }

    pub fn sheet_mut(&mut self) -> Option<&mut SheetDoc> {
        self.sheets.get_mut(self.active)
    }

    pub fn by_uid(&mut self, uid: u64) -> Option<&mut SheetDoc> {
        self.sheets.iter_mut().find(|s| s.uid == uid)
    }

    /// There are changes a save would keep. Game atlases that were only looked at
    /// do not count.
    pub fn unsaved(&self) -> bool {
        self.sheets.iter().any(|s| s.unsaved())
    }

    /// Sheets worth saving: edited ones and everything that is not a plain game atlas.
    pub fn kept(&self) -> impl Iterator<Item = &SheetDoc> {
        self.sheets.iter().filter(|s| is_kept(s))
    }

    /// Game atlases that were only looked at make way for other sheets.
    pub fn drop_viewed(&mut self) {
        self.sheets.retain(is_kept);
        self.active = self.active.min(self.sheets.len().saturating_sub(1));
    }

    /// Adds a sheet and shows it in place of a game atlas that was only looked at.
    pub fn add(&mut self, sheet: SheetDoc) {
        self.drop_viewed();
        self.sheets.push(sheet);
        self.active = self.sheets.len() - 1;
    }

    pub fn close(&mut self, uid: u64) {
        let Some(i) = self.sheets.iter().position(|s| s.uid == uid) else { return };
        self.sheets.remove(i);
        if self.active > i || self.active >= self.sheets.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    /// Whether another region of the project already has this name.
    pub fn name_taken(&self, name: &str, except: Option<u64>) -> bool {
        self.sheets.iter().flat_map(|s| s.regions()).any(|r| r.def.name == name && Some(r.id) != except)
    }

    /// `base`, numbered when some region already has it.
    pub fn free_name(&self, base: &str) -> String {
        lua::unique_name(base, |n| self.name_taken(n, None))
    }

    /// Renames a region of the open sheet, or says why it cannot be called that.
    pub fn rename(&mut self, id: u64, name: &str) -> Result<(), String> {
        if let Some(why) = lua::name_problem(name) {
            return Err(why.into());
        }
        if self.name_taken(name, Some(id)) {
            return Err(format!("Another sprite is already called {name}."));
        }
        if let Some(s) = self.sheet_mut() {
            s.edit("Rename", Merge::No, |r| {
                if let Some(r) = r.iter_mut().find(|r| r.id == id) {
                    r.def.name = name.to_string();
                }
            });
        }
        Ok(())
    }
}

fn is_kept(s: &SheetDoc) -> bool {
    !matches!(s.source, ImageSource::Game(_)) || s.edited() || s.in_project
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u32, y: u32, w: u32, h: u32) -> PixelRect {
        PixelRect { x, y, w, h }
    }

    fn doc(names: &[&str]) -> SheetDoc {
        let regions = names
            .iter()
            .enumerate()
            .map(|(i, n)| Region::new(RegionDef::from_pixels(n, "A", rect(i as u32 * 10, 0, 10, 10), 100, 100)))
            .collect();
        SheetDoc::new("A", ImageSource::Game("A".into()), (100, 100), regions)
    }

    #[test]
    fn undo_merges_drags_and_tracks_saving() {
        let mut d = doc(&["a", "b"]);
        assert!(!d.edited() && !d.unsaved());
        for x in 1..=5 {
            d.edit("Move", Merge::Field(7), |r| r[0].def.uv[0] = x as f64 / 100.0);
        }
        assert!(d.edited() && d.unsaved());
        assert_eq!(d.undo_label(), Some("Move"));
        d.edit("Delete", Merge::No, |r| {
            r.remove(1);
        });
        d.mark_saved();
        assert!(!d.unsaved() && d.edited());
        assert!(d.undo());
        assert_eq!(d.regions().len(), 2);
        assert!(d.unsaved());
        assert!(d.undo());
        assert!(!d.edited(), "the whole drag is one step");
        assert!(!d.undo());
        assert!(d.redo() && d.redo() && !d.redo());
        assert_eq!(d.regions().len(), 1);
        assert!(!d.unsaved());
        // An edit that changes nothing leaves no step; a new edit clears redo.
        d.undo();
        d.edit("Nothing", Merge::No, |_| {});
        assert_eq!(d.redo_label(), Some("Delete"));
        d.edit("Tint", Merge::No, |r| r[0].def.color = Some([1.0, 0.0, 0.0]));
        assert_eq!(d.redo_label(), None);
        // A drag that ends where it began is no change.
        let mut d = doc(&["a"]);
        d.edit("Move", Merge::Drag(1), |r| r[0].def.uv[0] = 0.5);
        d.edit("Move", Merge::Drag(1), |r| r[0].def.uv[0] = 0.0);
        assert_eq!(d.undo_label(), None);
        // Cancelling a drag takes back that drag only.
        d.edit("Move", Merge::Drag(2), |r| r[0].def.uv[0] = 0.5);
        d.cancel_drag(3);
        assert_eq!(d.undo_label(), Some("Move"));
        d.cancel_drag(2);
        assert_eq!((d.undo_label(), d.redo_label(), d.regions()[0].def.uv[0]), (None, None, 0.0));
    }

    #[test]
    fn names_stay_unique() {
        let mut p = Project::default();
        p.sheets.push(doc(&["Heart", "Star"]));
        let mut other = doc(&["Moon"]);
        other.source = ImageSource::File("x.png".into());
        p.sheets.push(other);
        let id = p.sheets[0].regions()[0].id;
        assert!(p.rename(id, "Star").unwrap_err().contains("already called Star"));
        assert!(p.rename(id, "Moon").is_err(), "names are shared by all sheets");
        assert!(p.rename(id, " ").is_err());
        assert!(p.rename(id, "Heart").is_ok());
        assert!(p.rename(id, "Love").is_ok());
        assert_eq!(p.sheets[0].regions()[0].def.name, "Love");
        assert_eq!(p.free_name("Star"), "Star_2");
    }

    #[test]
    fn import_merges_or_replaces() {
        let new = |n: &str, x| RegionDef::from_pixels(n, "Other", rect(x, 50, 5, 5), 100, 100);
        let file: Arc<str> = "mine.lua".into();
        let mut d = doc(&["a", "b"]);
        let keep = d.regions()[1].id;
        assert_eq!(d.import(vec![new("b", 3), new("c", 4)], Some(&file), false), (1, 1));
        assert_eq!(d.regions().iter().map(|r| r.def.name.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(d.regions()[1].id, keep);
        assert_eq!(d.rect(&d.regions()[1]), rect(3, 50, 5, 5));
        assert!(d.regions().iter().all(|r| r.def.image == "A"));
        assert_eq!(d.import(vec![new("z", 1)], None, true), (0, 1));
        assert_eq!(d.regions().len(), 1);
        d.undo();
        assert_eq!(d.regions().len(), 3);
    }

    #[test]
    fn looked_at_game_atlases_make_way() {
        let mut p = Project::default();
        p.add(doc(&["a"]));
        p.add(doc(&["b"]));
        assert_eq!(p.sheets.len(), 1);
        p.sheet_mut().unwrap().edit("Delete", Merge::No, |r| r.clear());
        p.add(doc(&["c"]));
        assert_eq!((p.sheets.len(), p.active), (2, 1));
        assert!(p.unsaved());
        assert_eq!(p.kept().count(), 1);
        let uid = p.sheets[0].uid;
        p.close(uid);
        assert_eq!((p.sheets.len(), p.active), (1, 0));
        let (free, share) = p.sheets[0].unused();
        assert_eq!(free.iter().map(|r| r.w * r.h).sum::<u32>(), 9900);
        assert!((share - 0.99).abs() < 1e-6);
    }
}

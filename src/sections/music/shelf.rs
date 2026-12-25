//! The user's sheets: files in a folder of the app's own, those kept in the project, and a few
//! tunes to begin with. And the panel that lists them.

use super::desk::{Desk, Home};
use super::Room;
use crate::core::jobs::{self, Job, Jobs};
use crate::core::project::ProjectSheet;
use crate::core::{Cx, DIRS};
use crate::sections::audio::time;
use data::paths::safe_file_name;
use egui::{Rect, Sense, pos2, vec2};
use music::formats::{self, Found};
use music::sheet::Sheet;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use ui::icon::{Icon, icon_text_button, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{hint, paint_text, row, scroll_body, search_field, section_label};

/// Seconds without a change before the open sheet is written.
const PAUSE: f32 = 1.0;

/// A sheet in the folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// Length, layers and who wrote it.
    pub note: String,
    changed: Option<SystemTime>,
}

#[derive(Default)]
pub struct Shelf {
    pub list: Vec<Entry>,
    reading: Option<Job<Vec<Entry>>>,
    quiet: Jobs,
    read: bool,
    search: String,
    /// When the open sheet last changed, and what it was then.
    touched: Option<(Instant, (u64, u64))>,
    /// The project's copy as this section last wrote or read it.
    in_project: Option<(u64, Sheet)>,
    naming: Option<(PathBuf, String)>,
}

pub fn folder() -> PathBuf {
    DIRS.data_dir().join("sheets")
}

/// "1:12 · 3 layers · Beethoven", as far as there is something to say.
pub fn describe(s: &Sheet) -> String {
    let mut parts = vec![if s.count() == 0 { "Empty".to_owned() } else { time(s.secs(f64::from(s.end())), 0) }];
    if s.layers.len() > 1 {
        parts.push(format!("{} layers", s.layers.len()));
    }
    if !s.author.trim().is_empty() {
        parts.push(s.author.trim().to_owned());
    }
    parts.join("  \u{b7}  ")
}

fn entry(path: PathBuf, s: &Sheet) -> Entry {
    let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    Entry { name: s.name.clone(), note: describe(s), changed, path }
}

/// The sheets of a folder, the last changed first. Files that are not sheets are passed over.
pub fn read_folder(dir: &Path) -> Vec<Entry> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
    let mut out: Vec<Entry> = files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| read_own(&p).map(|s| entry(p, &s))).collect();
    out.sort_by_key(|e| std::cmp::Reverse(e.changed));
    out
}

pub fn read_own(path: &Path) -> Option<Sheet> {
    let bytes = std::fs::read(path).ok()?;
    match formats::open(&bytes, &path.file_stem()?.to_string_lossy()) {
        Ok(Found::Sheets(mut s)) if !s.is_empty() => Some(s.swap_remove(0).sheet),
        _ => None,
    }
}

/// Writes a sheet into `dir` under its name. `old` is the file it had, which goes when the name
/// is another. Never takes the place of another sheet.
fn write_own(dir: &Path, sheet: &Sheet, old: Option<&Path>) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stem = safe_file_name(&sheet.name);
    let free = |p: &PathBuf| Some(p.as_path()) == old || !p.exists();
    let path = std::iter::once(dir.join(format!("{stem}.json"))).chain((2..10_000).map(|n| dir.join(format!("{stem} ({n}).json")))).find(free).unwrap_or_else(|| dir.join("sheet.json"));
    let half = path.with_extension("half");
    std::fs::write(&half, formats::to_own(sheet))?;
    std::fs::rename(&half, &path)?;
    if let Some(old) = old.filter(|o| *o != path) {
        std::fs::remove_file(old)?;
    }
    Ok(path)
}

impl Shelf {
    /// Reads the folder once.
    pub fn read(&mut self, cx: &mut Cx) {
        if !self.read {
            self.read = true;
            self.reading = Some(Job::start(&mut self.quiet, cx.ctx, "Reading your sheets", |_| Ok(read_folder(&folder()))));
        }
        if let Some(Ok(list)) = jobs::take(&mut self.reading) {
            self.list = list;
        }
    }

    /// Follows the open sheet: what changed is written after a moment's rest.
    pub fn work(&mut self, cx: &mut Cx, desk: &mut Desk) {
        self.read(cx);
        self.follow_project(cx, desk);
        if !desk.is_changed() {
            self.touched = None;
            return;
        }
        if matches!(desk.home, Home::Project(_)) {
            // Nothing is written yet, and the project is to know at once that it changed.
            if !cx.ctx.input(|i| i.pointer.any_down()) {
                self.keep(cx, desk);
            }
            return;
        }
        let now = desk.version();
        match self.touched {
            Some((at, v)) if v == now => {
                if at.elapsed().as_secs_f32() >= PAUSE && !cx.ctx.input(|i| i.pointer.any_down()) {
                    self.keep(cx, desk);
                }
            }
            _ => self.touched = Some((Instant::now(), now)),
        }
        cx.ctx.request_repaint_after_secs(PAUSE + 0.05);
    }

    /// Puts the open sheet where it is kept, now.
    pub fn keep(&mut self, cx: &mut Cx, desk: &mut Desk) {
        if !desk.is_changed() {
            return;
        }
        if let Home::Project(id) = desk.home {
            if let Some(p) = cx.session.project.sheets.iter_mut().find(|s| s.id == id) {
                p.sheet = (**desk.sheet()).clone();
                self.in_project = Some((id, p.sheet.clone()));
                desk.set_kept();
                return;
            }
            // The project is another one now; the sheet stays with the user.
            desk.home = Home::New;
        }
        if let Err(e) = self.keep_own(desk) {
            cx.notes.error(format!("The sheet was not saved: {e}"));
            // Not again every second.
            desk.set_kept();
        }
        if let Home::Own(p) = &desk.home {
            cx.prefs.music.last = Some(p.clone());
        }
    }

    /// The same for a sheet in the folder, without the rest of the app.
    pub fn keep_own(&mut self, desk: &mut Desk) -> std::io::Result<()> {
        if !desk.is_changed() || matches!(desk.home, Home::Project(_)) || desk.home == Home::New && desk.sheet().count() == 0 {
            return Ok(());
        }
        let old = if let Home::Own(p) = &desk.home { Some(p.clone()) } else { None };
        let path = write_own(&folder(), desk.sheet(), old.as_deref())?;
        self.list.retain(|e| Some(&e.path) != old.as_ref() && e.path != path);
        self.list.insert(0, entry(path.clone(), desk.sheet()));
        desk.home = Home::Own(path);
        desk.set_kept();
        Ok(())
    }

    /// Keeps a sheet that is not opened.
    pub fn add(&mut self, sheet: &Sheet) -> std::io::Result<()> {
        let path = write_own(&folder(), sheet, None)?;
        self.list.insert(0, entry(path, sheet));
        Ok(())
    }

    /// An undo of the project, or another project, changes the sheet that is open from it.
    fn follow_project(&mut self, cx: &mut Cx, desk: &mut Desk) {
        let Home::Project(id) = desk.home else {
            self.in_project = None;
            return;
        };
        match cx.session.project.sheets.iter().find(|s| s.id == id) {
            Some(p) => {
                let known = self.in_project.as_ref().is_some_and(|(n, s)| *n == id && *s == p.sheet);
                if !known {
                    if self.in_project.as_ref().is_some_and(|(n, _)| *n == id) {
                        desk.replace(p.sheet.clone());
                    }
                    self.in_project = Some((id, p.sheet.clone()));
                }
            }
            None => {
                desk.home = Home::New;
                self.in_project = None;
            }
        }
    }

    fn rename(&mut self, cx: &mut Cx, desk: &mut Desk, path: &Path, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if desk.home == Home::Own(path.to_path_buf()) {
            desk.edit("rename", |s| s.name = name.to_owned());
            self.keep(cx, desk);
            return;
        }
        let Some(mut s) = read_own(path) else { return };
        s.name = name.to_owned();
        match write_own(&folder(), &s, Some(path)) {
            Ok(to) => {
                if let Some(e) = self.list.iter_mut().find(|e| e.path == path) {
                    *e = entry(to, &s);
                }
            }
            Err(e) => cx.notes.error(format!("The sheet was not renamed: {e}")),
        }
    }

    /// Takes a sheet out of the list. Its file goes into a folder beside, so nothing is lost.
    fn remove(&mut self, cx: &mut Cx, desk: &mut Desk, path: &Path) {
        let Some(at) = self.list.iter().position(|e| e.path == path) else { return };
        let dir = folder().join("removed");
        let mut to = dir.join(path.file_name().unwrap_or_default());
        for n in 2.. {
            if !to.exists() {
                break;
            }
            to = dir.join(format!("{} ({n}).json", path.file_stem().unwrap_or_default().to_string_lossy()));
        }
        match std::fs::create_dir_all(&dir).and_then(|()| std::fs::rename(path, &to)) {
            Ok(()) => {
                let e = self.list.remove(at);
                if desk.home == Home::Own(path.to_path_buf()) {
                    desk.open(Sheet::default(), Home::New);
                }
                cx.notes.saved(format!("Removed \u{201c}{}\u{201d}. Its file is kept", e.name), to);
            }
            Err(e) => cx.notes.error(format!("The sheet was not removed: {e}")),
        }
    }
}

/// What was chosen in the list.
enum Ask {
    Open(PathBuf),
    OpenProject(u64),
    Starter(usize),
    Copy(PathBuf),
    ToProject(PathBuf),
    FromProject(u64),
    DropFromProject(u64),
    Rename(PathBuf, String),
    Remove(PathBuf),
    Reveal(PathBuf),
}

impl Room {
    /// Opens a sheet after putting the one that is open where it belongs.
    pub fn open(&mut self, cx: &mut Cx, sheet: Sheet, home: Home) {
        self.stop(cx);
        self.shelf.keep(cx, &mut self.desk);
        if let Home::Own(p) = &home {
            cx.prefs.music.last = Some(p.clone());
        }
        self.desk.open(sheet, home);
        self.stand.round = None;
        self.stand.looping = false;
        self.stand.last = None;
        self.stand.seek(0.0);
        self.roll.fit();
    }

    pub fn open_path(&mut self, cx: &mut Cx, path: &Path) {
        if self.desk.home == Home::Own(path.to_path_buf()) {
            return;
        }
        match read_own(path) {
            Some(s) => self.open(cx, s, Home::Own(path.to_path_buf())),
            None => {
                self.shelf.list.retain(|e| e.path != path || e.path.exists());
                cx.notes.error("This sheet cannot be opened: its file is missing or damaged");
            }
        }
    }

    pub fn new_sheet(&mut self, cx: &mut Cx) {
        // The same instrument, since that is what somebody has in their hands.
        let layer = music::Layer::of(self.desk.now().instrument.clone());
        self.open(cx, Sheet { layers: vec![layer], ..Sheet::default() }, Home::New);
    }

    /// Puts a copy of a sheet into the project and works on that one.
    fn put_in_project(&mut self, cx: &mut Cx, sheet: Sheet) {
        let name = sheet.name.clone();
        let id = cx.session.project.new_id();
        cx.session.project.sheets.push(ProjectSheet { id, sheet: sheet.clone() });
        self.open(cx, sheet, Home::Project(id));
        cx.notes.info(format!("\u{201c}{name}\u{201d} is in the project now and is saved with it"));
    }

    pub fn library(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let mut ask = None;
        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 4 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                if icon_text_button(ui, Icon::New, "New").on_hover_text("An empty sheet. The one that is open stays in this list").clicked() {
                    self.new_sheet(cx);
                }
                if icon_text_button(ui, Icon::Import, "Import").on_hover_text("Sheets of Sky Studio and Sky Music, note text (A1 to C5) and MIDI files. Dropping them on the window works too").clicked() {
                    self.ask_import(cx);
                }
            });
            if self.shelf.list.len() > 6 {
                ui.add_space(space::XS);
                search_field(ui, &mut self.shelf.search, "Search your sheets");
            }
        });
        let words: Vec<String> = self.shelf.search.split_whitespace().map(str::to_lowercase).collect();
        let found = |name: &str, note: &str| words.iter().all(|w| name.to_lowercase().contains(w) || note.to_lowercase().contains(w));
        scroll_body(ui, "library", |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            section_label(ui, "Yours");
            // Before it has a file, it is in the list all the same: this is what is open.
            if self.desk.home == Home::New {
                let s = self.desk.sheet();
                let note = if s.count() == 0 { "New, nothing in it yet".to_owned() } else { describe(s) };
                line(ui, true, &s.name, &note);
            }
            let list = std::mem::take(&mut self.shelf.list);
            for e in list.iter().filter(|e| found(&e.name, &e.note)) {
                let on = self.desk.home == Home::Own(e.path.clone());
                if let Some((path, text)) = self.shelf.naming.as_mut().filter(|n| n.0 == e.path) {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                    if !r.has_focus() && !r.lost_focus() {
                        r.request_focus();
                    }
                    if r.lost_focus() {
                        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            ask = Some(Ask::Rename(path.clone(), text.clone()));
                        }
                        self.shelf.naming = None;
                    }
                    continue;
                }
                let (name, note) = if on { (self.desk.sheet().name.clone(), describe(self.desk.sheet())) } else { (e.name.clone(), e.note.clone()) };
                let r = line(ui, on, &name, &note);
                if r.clicked() {
                    ask = Some(Ask::Open(e.path.clone()));
                }
                more(ui, &r, |ui| {
                    let mut choice = |ui: &mut egui::Ui, text: &str, tip: &str, a: Ask| {
                        if ui.button(text).on_hover_text(tip).clicked() {
                            ask = Some(a);
                        }
                    };
                    if ui.button("Rename").clicked() {
                        self.shelf.naming = Some((e.path.clone(), name.clone()));
                    }
                    choice(ui, "Make a copy", "", Ask::Copy(e.path.clone()));
                    choice(ui, "Put a copy in the project", "It is saved in the project's file, for a film's music or to pass on together", Ask::ToProject(e.path.clone()));
                    choice(ui, "Show the file", "", Ask::Reveal(e.path.clone()));
                    ui.separator();
                    choice(ui, "Remove", "The file is kept in a folder beside your sheets", Ask::Remove(e.path.clone()));
                });
            }
            if list.is_empty() && self.desk.home != Home::New {
                hint(ui, "Sheets are saved here by themselves as you work.");
            } else if !words.is_empty() && !list.iter().any(|e| found(&e.name, &e.note)) {
                hint(ui, "None of your sheets has these words.");
            }
            self.shelf.list = list;

            if !cx.session.project.sheets.is_empty() {
                section_label(ui, "In this project");
                for s in &cx.session.project.sheets {
                    let on = self.desk.home == Home::Project(s.id);
                    let r = line(ui, on, &s.sheet.name, &describe(&s.sheet));
                    if r.clicked() && !on {
                        ask = Some(Ask::OpenProject(s.id));
                    }
                    more(ui, &r, |ui| {
                        if ui.button("Copy to your sheets").on_hover_text("To have it in other projects as well").clicked() {
                            ask = Some(Ask::FromProject(s.id));
                        }
                        if ui.button("Take it out of the project").clicked() {
                            ask = Some(Ask::DropFromProject(s.id));
                        }
                    });
                }
            }

            section_label(ui, "To begin with");
            for (n, s) in self.starters.iter().enumerate() {
                if line(ui, false, &s.name, &describe(s)).on_hover_text("Opens a copy to play, practise or change").clicked() {
                    ask = Some(Ask::Starter(n));
                }
            }
        });
        if let Some(a) = ask {
            self.shelve(cx, a);
        }
    }

    fn shelve(&mut self, cx: &mut Cx, a: Ask) {
        match a {
            Ask::Open(p) => {
                self.away = true;
                self.open_path(cx, &p);
            }
            Ask::OpenProject(id) => {
                self.away = true;
                self.open_in_project(cx, id);
            }
            Ask::Starter(n) => {
                self.away = true;
                if let Some(s) = self.starters.get(n).cloned() {
                    self.open(cx, s, Home::New);
                }
            }
            Ask::Copy(p) => {
                if let Some(mut s) = self.current(&p) {
                    s.name = format!("{} (copy)", s.name);
                    self.open(cx, s, Home::New);
                    self.desk.kept = u64::MAX;
                    self.shelf.keep(cx, &mut self.desk);
                }
            }
            Ask::ToProject(p) => {
                if let Some(s) = self.current(&p) {
                    self.put_in_project(cx, s);
                }
            }
            Ask::FromProject(id) => {
                if let Some(s) = cx.session.project.sheets.iter().find(|s| s.id == id).map(|s| s.sheet.clone()) {
                    self.open(cx, s, Home::New);
                    self.desk.kept = u64::MAX;
                    self.shelf.keep(cx, &mut self.desk);
                }
            }
            Ask::DropFromProject(id) => cx.session.project.sheets.retain(|s| s.id != id),
            Ask::Rename(p, name) => self.shelf.rename(cx, &mut self.desk, &p, &name),
            Ask::Remove(p) => self.shelf.remove(cx, &mut self.desk, &p),
            Ask::Reveal(p) => cx.act(crate::core::Action::Reveal(p)),
        }
    }

    pub fn open_in_project(&mut self, cx: &mut Cx, id: u64) {
        if let Some(s) = cx.session.project.sheets.iter().find(|s| s.id == id).map(|s| s.sheet.clone()) {
            self.open(cx, s, Home::Project(id));
        }
    }

    /// A sheet of the list as it is now, which for the open one may not be written yet.
    fn current(&self, path: &Path) -> Option<Sheet> {
        if self.desk.home == Home::Own(path.to_path_buf()) { Some((**self.desk.sheet()).clone()) } else { read_own(path) }
    }

    /// The open sheet into the project, from its own panel.
    pub fn open_to_project(&mut self, cx: &mut Cx) {
        let s = (**self.desk.sheet()).clone();
        self.put_in_project(cx, s);
    }
}

/// What can be done with a sheet: a right click opens it, and for fingers there is a button.
fn more(ui: &mut egui::Ui, row: &egui::Response, menu: impl FnOnce(&mut egui::Ui)) {
    if !ui::form::touch(ui.ctx()) {
        row.context_menu(menu);
        return;
    }
    let at = Rect::from_center_size(pos2(row.rect.right() - 20.0, row.rect.center().y), vec2(34.0, 34.0));
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(("more", row.id)).max_rect(at).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)));
    ui::icon::menu_icon(&mut ui, Icon::More, "More", menu);
}

/// A sheet in a list: its name, and what is in it underneath.
fn line(ui: &mut egui::Ui, on: bool, name: &str, note: &str) -> egui::Response {
    let p = palette();
    let (r, resp) = row(ui, on, 42.0);
    let icon = Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(16.0, 16.0));
    paint_icon(ui.painter(), icon, Icon::Music, if on { p.accent } else { p.text_weak });
    let x = r.left() + 32.0;
    let room = r.right() - x - if ui::form::touch(ui.ctx()) { 40.0 } else { space::S };
    paint_text(ui.painter(), pos2(x, r.top() + 14.0), name, Type::Body.font(), p.text, room);
    paint_text(ui.painter(), pos2(x, r.top() + 30.0), note, Type::Caption.font(), p.text_weak, room);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, name));
    ui.interact(r, resp.id, Sense::click())
}

#[cfg(test)]
mod tests {
    use super::*;
    use music::sheet::Note;

    #[test]
    fn sheets_are_written_renamed_and_found_again() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/shelf");
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Sheet { name: "A / B".into(), ..Sheet::default() };
        s.layers[0].notes.push(Note::new(0, 0, 960));
        let a = write_own(&dir, &s, None).unwrap();
        let b = write_own(&dir, &s, None).unwrap();
        assert_eq!((a.file_name().unwrap(), b.file_name().unwrap()), ("A - B.json".as_ref(), "A - B (2).json".as_ref()));
        assert_eq!(write_own(&dir, &s, Some(&a)).unwrap(), a, "its own file is not in its way");
        s.name = "C".into();
        let c = write_own(&dir, &s, Some(&b)).unwrap();
        assert!(c.ends_with("C.json") && !b.exists());
        std::fs::write(dir.join("notes.json"), "{}").unwrap();
        let mut names: Vec<String> = read_folder(&dir).into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, ["A / B", "C"]);
        assert_eq!(read_own(&c).unwrap(), s);
        assert!(describe(&s).starts_with("0:0"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

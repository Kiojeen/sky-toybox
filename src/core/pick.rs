//! Native file dialogs on their own thread, so the window keeps drawing while one is open.
//!
//! A phone has a picker for opening files, but only lends an app a file to write into. Its shared
//! folders take new files by their path, so there the app asks for the name itself and puts the
//! file where the gallery and the file manager look for its kind. On iPhone and iPad that is the app's
//! own folder, which the Files app shows.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

/// A file filter: what the files are, and their extensions.
pub type Filter = (&'static str, &'static [&'static str]);

pub struct Pick {
    rx: Receiver<Vec<PathBuf>>,
}

impl Pick {
    fn start(ctx: &egui::Context, ask: impl FnOnce() -> Vec<PathBuf> + Send + 'static) -> Self {
        let (tx, rx) = channel();
        // Tests have nobody to answer, and must not put windows on somebody's screen.
        if cfg!(test) {
            return Self { rx };
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ask());
            ctx.request_repaint();
        });
        Self { rx }
    }

    pub fn open(ctx: &egui::Context, dir: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let dir = dir.to_path_buf();
        Self::start(ctx, move || system::pick_open_file(&dir, title, filter).into_iter().collect())
    }

    /// Any number of files; take them with [`chosen_many`].
    pub fn many(ctx: &egui::Context, dir: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let dir = dir.to_path_buf();
        Self::start(ctx, move || system::pick_open_files(&dir, title, filter))
    }

    /// `suggestion` is the folder and file name the dialog starts with.
    pub fn save(ctx: &egui::Context, suggestion: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let at = suggestion.to_path_buf();
        if phone::HERE {
            let (tx, rx) = channel();
            ask_name(Naming::new(&at, title, filter, tx));
            return Self { rx };
        }
        Self::start(ctx, move || {
            let file = system::pick_save_file(&at, title, filter);
            file.map(|f| filter.map_or(f.clone(), |(_, ext)| settle(f, ext))).into_iter().collect()
        })
    }

    pub fn folder(ctx: &egui::Context, start: &Path, title: &'static str) -> Self {
        let at = start.to_path_buf();
        Self::start(ctx, move || system::pick_folder(&at, title).into_iter().collect())
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use ui::dialog as system;

/// The system's picker on a phone. It has no filters worth the name and starts where it likes.
#[cfg(any(target_os = "android", target_os = "ios"))]
mod system {
    use super::Filter;
    use std::path::{Path, PathBuf};

    pub fn pick_open_file(_: &Path, _: &str, _: Option<Filter>) -> Option<PathBuf> {
        phone::pick_files(false).pop()
    }

    pub fn pick_open_files(_: &Path, _: &str, _: Option<Filter>) -> Vec<PathBuf> {
        phone::pick_files(true)
    }

    /// Exports of many files go where all of the app's do.
    pub fn pick_folder(_: &Path, _: &str) -> Option<PathBuf> {
        Some(super::shared_folder(""))
    }

    /// Never asked: the app takes the name itself.
    pub fn pick_save_file(_: &Path, _: &str, _: Option<Filter>) -> Option<PathBuf> {
        None
    }
}

/// The app's folder among those everything on a phone shares, for a kind of file. Each takes only
/// its own kind, and Documents takes all.
fn shared_folder(extension: &str) -> PathBuf {
    let kind = match extension {
        "png" | "jpg" | "gif" => "Pictures",
        "mp4" => "Movies",
        "wav" | "m4a" | "mp3" | "ogg" => "Music",
        // There the top is the app's own folder, and named Documents itself.
        _ if cfg!(target_os = "ios") => "Files",
        _ => "Documents",
    };
    let top = data::paths::pictures_base().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default();
    if cfg!(target_os = "ios") { top.join(kind) } else { top.join(kind).join(super::APP_NAME) }
}

/// A file waiting for its name.
struct Naming {
    title: &'static str,
    name: String,
    extension: String,
    tx: Sender<Vec<PathBuf>>,
}

static NAMING: Mutex<Option<Naming>> = Mutex::new(None);

fn ask_name(n: Naming) {
    *NAMING.lock().unwrap_or_else(|e| e.into_inner()) = Some(n);
}

impl Naming {
    fn new(at: &Path, title: &'static str, filter: Option<Filter>, tx: Sender<Vec<PathBuf>>) -> Self {
        let of = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let first = filter.and_then(|(_, e)| e.first()).map(|e| (*e).to_owned());
        let extension = first.or_else(|| at.extension().map(|e| of(Some(e)))).unwrap_or_default();
        Self { title, name: of(at.file_stem()), extension, tx }
    }

    /// A file of this name that is not there yet, in `dir`.
    fn path(&self, dir: &Path) -> PathBuf {
        let name = data::paths::safe_file_name(&self.name);
        let file = |n: usize| {
            let dot = if self.extension.is_empty() { "" } else { "." };
            dir.join(if n < 2 { format!("{name}{dot}{}", self.extension) } else { format!("{name} ({n}){dot}{}", self.extension) })
        };
        (1..10_000).map(file).find(|p| !p.exists()).unwrap_or_else(|| file(1))
    }
}

/// Asks for the name of a file that is about to be saved, on a phone. Drawn over everything.
pub fn name_window(ctx: &egui::Context) {
    use ui::theme::{Type, space};
    let mut slot = NAMING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(n) = slot.as_mut() else { return };
    let dir = shared_folder(&n.extension);
    let (mut save, mut stop) = (false, false);
    let m = ui::form::dialog(ctx, "name-of-file", 380.0, |ui| {
        ui.label(Type::Title.text(n.title));
        ui.add_space(space::S);
        let field = ui.add(egui::TextEdit::singleline(&mut n.name).desired_width(f32::INFINITY));
        save = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let to = n.path(&dir);
        let named = |p: Option<&Path>| p.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
        // As the system's own app for files shows it.
        let folder = if cfg!(target_os = "ios") { format!("{}/{}", super::APP_NAME, named(Some(&dir))) } else { format!("{}/{}", named(dir.parent()), super::APP_NAME) };
        ui.label(Type::Caption.weak(format!("{}, in {folder}", named(Some(&to)))));
        ui.add_space(space::M);
        ui::form::buttons(ui, |ui| {
            let b = egui::Button::new(egui::RichText::new("Save").color(ui::palette().on_accent())).fill(ui::palette().accent);
            save |= ui.add(b).clicked();
            stop = ui.button("Cancel").clicked();
        });
    });
    if save {
        let _ = std::fs::create_dir_all(&dir);
        let _ = n.tx.send(vec![n.path(&dir)]);
    }
    if save || stop || m.should_close() {
        *slot = None;
        ctx.request_repaint();
    }
}

/// The file to write for the name the dialog returned: with an extension of the filter, added
/// after what was typed ("kid.v2" becomes "kid.v2.fbx"). The dialog only asked about replacing
/// the name it returned, so when the longer name is taken a free one is used instead.
fn settle(path: PathBuf, extensions: &[&str]) -> PathBuf {
    let fits = path.extension().is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)));
    let (Some(ext), Some(name), false) = (extensions.first(), path.file_name(), fits) else { return path };
    let name = name.to_string_lossy();
    let full = path.with_file_name(format!("{name}.{ext}"));
    if !full.exists() {
        return full;
    }
    (2..10_000).map(|n| path.with_file_name(format!("{name} ({n}).{ext}"))).find(|p| !p.exists()).unwrap_or(full)
}

/// The chosen path, once. Clears the slot when the dialog closes, chosen or not.
pub fn chosen(slot: &mut Option<Pick>) -> Option<PathBuf> {
    chosen_many(slot)?.into_iter().next()
}

/// [`chosen`] for [`Pick::many`]. Never an empty list.
pub fn chosen_many(slot: &mut Option<Pick>) -> Option<Vec<PathBuf>> {
    let paths = match slot.as_ref()?.rx.try_recv() {
        Ok(paths) => paths,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Vec::new(),
    };
    *slot = None;
    (!paths.is_empty()).then_some(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_never_replaces_a_file_nobody_asked_about() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/pick");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("My kid.fbx"), b"old").unwrap();
        assert_eq!(settle(dir.join("My kid.FBX"), &["fbx"]), dir.join("My kid.FBX"), "the dialog asked about this one");
        assert_eq!(settle(dir.join("My kid"), &["fbx"]), dir.join("My kid (2).fbx"));
        assert_eq!(settle(dir.join("kid.v2"), &["fbx"]), dir.join("kid.v2.fbx"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_named_on_a_phone_goes_beside_one_of_that_name() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/naming");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = channel();
        let mut n = Naming::new(Path::new("/x/My film.skytoy"), "Save", Some(("Project", &["skytoy"])), tx);
        assert_eq!(n.path(&dir), dir.join("My film.skytoy"));
        std::fs::write(dir.join("My film.skytoy"), b"old").unwrap();
        assert_eq!(n.path(&dir), dir.join("My film (2).skytoy"));
        n.name = "../up/there".into();
        assert_eq!(n.path(&dir).parent(), Some(dir.as_path()), "a name never leads out of the folder");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

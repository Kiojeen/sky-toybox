//! Native file dialogs on their own thread, so the window keeps drawing while one is open.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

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
        Self::start(ctx, move || ui::dialog::pick_open_file(&dir, title, filter).into_iter().collect())
    }

    /// Any number of files; take them with [`chosen_many`].
    pub fn many(ctx: &egui::Context, dir: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let dir = dir.to_path_buf();
        Self::start(ctx, move || ui::dialog::pick_open_files(&dir, title, filter))
    }

    /// `suggestion` is the folder and file name the dialog starts with.
    pub fn save(ctx: &egui::Context, suggestion: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let at = suggestion.to_path_buf();
        Self::start(ctx, move || {
            let file = ui::dialog::pick_save_file(&at, title, filter);
            file.map(|f| filter.map_or(f.clone(), |(_, ext)| settle(f, ext))).into_iter().collect()
        })
    }

    pub fn folder(ctx: &egui::Context, start: &Path, title: &'static str) -> Self {
        let at = start.to_path_buf();
        Self::start(ctx, move || ui::dialog::pick_folder(&at, title).into_iter().collect())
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
}

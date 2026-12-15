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
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ask());
            ctx.request_repaint();
        });
        Self { rx }
    }

    pub fn open(ctx: &egui::Context, dir: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let dir = dir.to_path_buf();
        Self::start(ctx, move || sky_ui::dialog::pick_open_file(&dir, title, filter).into_iter().collect())
    }

    /// Any number of files; take them with [`chosen_many`].
    pub fn many(ctx: &egui::Context, dir: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let dir = dir.to_path_buf();
        Self::start(ctx, move || sky_ui::dialog::pick_open_files(&dir, title, filter))
    }

    /// `suggestion` is the folder and file name the dialog starts with.
    pub fn save(ctx: &egui::Context, suggestion: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let at = suggestion.to_path_buf();
        Self::start(ctx, move || sky_ui::dialog::pick_save_file(&at, title, filter).into_iter().collect())
    }

    pub fn folder(ctx: &egui::Context, start: &Path, title: &'static str) -> Self {
        let at = start.to_path_buf();
        Self::start(ctx, move || sky_ui::dialog::pick_folder(&at, title).into_iter().collect())
    }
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

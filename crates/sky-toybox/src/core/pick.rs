//! Native file dialogs on their own thread, so the window keeps drawing while one is open.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// A file filter: what the files are, and their extensions.
pub type Filter = (&'static str, &'static [&'static str]);

pub struct Pick {
    rx: Receiver<Option<PathBuf>>,
}

impl Pick {
    fn start(ctx: &egui::Context, ask: impl FnOnce() -> Option<PathBuf> + Send + 'static) -> Self {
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
        Self::start(ctx, move || sky_ui::dialog::pick_open_file(&dir, title, filter))
    }

    /// `suggestion` is the folder and file name the dialog starts with.
    pub fn save(ctx: &egui::Context, suggestion: &Path, title: &'static str, filter: Option<Filter>) -> Self {
        let at = suggestion.to_path_buf();
        Self::start(ctx, move || sky_ui::dialog::pick_save_file(&at, title, filter))
    }

    pub fn folder(ctx: &egui::Context, start: &Path, title: &'static str) -> Self {
        let at = start.to_path_buf();
        Self::start(ctx, move || sky_ui::dialog::pick_folder(&at, title))
    }
}

/// The chosen path, once. Clears the slot when the dialog closes, chosen or not.
pub fn chosen(slot: &mut Option<Pick>) -> Option<PathBuf> {
    match slot.as_ref()?.rx.try_recv() {
        Ok(path) => {
            *slot = None;
            path
        }
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            *slot = None;
            None
        }
    }
}

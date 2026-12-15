//! Native file dialogs (rfd) that always open somewhere sensible.

use std::path::{Path, PathBuf};

/// `start` if it is a folder, else its parent, else the home folder, else the working directory.
pub fn dialog_start_dir(start: &Path) -> PathBuf {
    if start.is_dir() {
        return start.to_path_buf();
    }
    if let Some(parent) = start.parent()
        && parent.is_dir()
    {
        return parent.to_path_buf();
    }
    if let Some(home) = sky_data::paths::home_dir().filter(|h| h.is_dir()) {
        return home;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn pick_folder(start: &Path, title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).set_directory(dialog_start_dir(start)).pick_folder()
}

/// Asks for the Sky install (or its `data` / `data/assets` folder).
pub fn pick_sky_folder(start: &Path) -> Option<PathBuf> {
    pick_folder(start, "Choose your Sky install folder")
}

pub fn pick_open_file(start_dir: &Path, title: &str, filter: Option<(&str, &[&str])>) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title).set_directory(dialog_start_dir(start_dir));
    if let Some((name, exts)) = filter {
        d = d.add_filter(name, exts);
    }
    d.pick_file()
}

/// [`pick_open_file`] for any number of files.
pub fn pick_open_files(start_dir: &Path, title: &str, filter: Option<(&str, &[&str])>) -> Vec<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title).set_directory(dialog_start_dir(start_dir));
    if let Some((name, exts)) = filter {
        d = d.add_filter(name, exts);
    }
    d.pick_files().unwrap_or_default()
}

/// Save dialog starting at `start` (a full path: folder + suggested file name).
pub fn pick_save_file(start: &Path, title: &str, filter: Option<(&str, &[&str])>) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(title);
    if let Some(name) = start.file_name().and_then(|s| s.to_str()) {
        d = d.set_file_name(name);
    }
    if let Some(parent) = start.parent() {
        let _ = std::fs::create_dir_all(parent);
        d = d.set_directory(dialog_start_dir(parent));
    }
    if let Some((name, exts)) = filter {
        d = d.add_filter(name, exts);
    }
    d.save_file()
}

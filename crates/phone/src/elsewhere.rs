//! Systems with windows and files of their own: nothing to do.

use super::{From, Touch};
use std::path::{Path, PathBuf};

pub fn keyboard(_show: bool) {}

pub fn stay_awake(_on: bool) {}

pub fn pick_files(_many: bool) -> Vec<PathBuf> {
    Vec::new()
}

pub fn fetch_folder(_from: From, _to: &Path, _step: &mut dyn FnMut(u64, u64) -> bool) -> Result<bool, String> {
    Ok(false)
}

pub fn installed_sky() -> Vec<PathBuf> {
    Vec::new()
}

pub fn is_lent(_file: &Path) -> bool {
    false
}

pub fn leave_out_of_backups(_at: &Path) {}

pub fn own_folder() -> Option<PathBuf> {
    None
}

pub fn share(_file: &Path) {}

pub fn announce(_file: &Path) {}

pub fn feel(_what: Touch) {}

pub fn copy_text(_text: &str) {}

pub fn browse(_address: &str) {}

pub fn step_back() {}

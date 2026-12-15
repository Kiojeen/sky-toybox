//! Help for tests that read a real install.

use std::path::PathBuf;

/// Install root for asset-backed tests. Prints a visible skip note and returns `None` when the
/// game is not installed, so CI runs do not pass silently.
pub fn game_root(test: &str) -> Option<PathBuf> {
    let root = crate::kid::catalog::default_game_path();
    if root.is_none() {
        eprintln!("SKIPPED {test}: Sky install not found (set SKY_PATH to the install root)");
    }
    root
}

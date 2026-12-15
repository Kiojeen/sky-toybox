//! What the game leaves in the player's own files.
//!
//! Its settings file, `preferences.sav`, is a list of names and values as text with a zero byte
//! after each. One of the names starts with `user_id`, and its value is the user id. The session
//! is not in it, nor readable in the files beside it, so it can only be pasted.

use crate::session::is_user_id;
use data::game::install::steam_library_folders;
use data::paths::home_dir;
use std::path::{Path, PathBuf};

/// The game's folder below a Windows profile.
const FOLDER: &str = "AppData/Roaming/ThatGameCompany/com.tgc.sky.win";
const FILE: &str = "preferences.sav";
/// The game's number on Steam, which names its Windows folder under Proton.
const STEAM_APP: &str = "2325290";
const MAX_BYTES: u64 = 4 << 20;

/// Settings files of the game in the player's profile, newest first.
pub fn settings_files() -> Vec<PathBuf> {
    let mut at: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Some(p) = std::env::var_os("APPDATA") {
            at.push(Path::new(&p).join("ThatGameCompany/com.tgc.sky.win"));
        }
    } else if let Some(home) = home_dir() {
        let steam = [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam", "Library/Application Support/Steam"];
        for s in steam {
            for lib in std::iter::once(home.join(s)).chain(steam_library_folders(&home.join(s))) {
                at.push(lib.join("steamapps/compatdata").join(STEAM_APP).join("pfx/drive_c/users/steamuser").join(FOLDER));
            }
        }
    }
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = at
        .into_iter()
        .filter_map(|d| d.join(FILE).canonicalize().ok())
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.dedup();
    files.into_iter().map(|(_, f)| f).collect()
}

/// The user id from the newest settings file that holds one. Reads only when asked to: call it
/// from a button, never on its own.
pub fn user_id() -> Option<String> {
    settings_files().iter().find_map(|f| {
        (f.metadata().ok()?.len() <= MAX_BYTES).then(|| std::fs::read(f).ok())?.and_then(|b| user_id_in(&b))
    })
}

/// The value after a name that starts with `user_id`.
pub fn user_id_in(bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(b"PREF") {
        return None;
    }
    let mut named = false;
    for text in bytes.split(|b| *b == 0) {
        let text = std::str::from_utf8(text).unwrap_or_default();
        if named && is_user_id(text) {
            return Some(text.to_owned());
        }
        named = text.starts_with("user_id");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::USER;

    fn file(body: &str) -> Vec<u8> {
        [b"PREF\x02\0\0\0\x12\0\0\0".as_slice(), body.as_bytes()].concat()
    }

    #[test]
    fn the_user_id_follows_its_name() {
        assert_eq!(user_id_in(&file(&format!("volume_name\0user_id_somewhere\0{USER}\0last_thing\0"))).as_deref(), Some(USER));
        // An id that belongs to something else is left alone.
        assert_eq!(user_id_in(&file(&format!("device\0{USER}\0user_id\0not an id\0"))), None);
        assert_eq!(user_id_in(format!("user_id\0{USER}\0").as_bytes()), None);
        assert_eq!(user_id_in(b""), None);
        assert_eq!(user_id_in(&file("user_id")), None);
    }
}

//! Per-user folders and JSON preferences, parameterised by app.
//!
//! | | Linux | Windows | macOS |
//! | :-- | :-- | :-- | :-- |
//! | config | `$XDG_CONFIG_HOME` or `~/.config` | `%APPDATA%` | `~/Library/Application Support` |
//! | data | `$XDG_DATA_HOME` or `~/.local/share` | `%APPDATA%` | `~/Library/Application Support` |
//! | pictures | `$XDG_PICTURES_DIR`, `user-dirs.dirs`, `~/Pictures` | `%USERPROFILE%\Pictures` | `~/Pictures` |
//!
//! Each app gets `<base>/<dir_name>`; pictures go to `<Pictures>/<title>`. Phones set the variables
//! of Linux before the app starts (`crates/phone`).

use anyhow::{Context, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::path::{Path, PathBuf};

/// Where one app keeps its files.
#[derive(Clone, Copy, Debug)]
pub struct AppDirs {
    /// Folder name under the config/data bases, e.g. `sky-map-loader`.
    pub dir_name: &'static str,
    /// Human name, used for the pictures sub-folder, e.g. `Sky Map Loader`.
    pub title: &'static str,
}

impl AppDirs {
    pub const fn new(dir_name: &'static str, title: &'static str) -> Self {
        Self { dir_name, title }
    }

    /// Per-user folder for preferences and layouts.
    pub fn config_dir(&self) -> PathBuf {
        config_base().map(|b| b.join(self.dir_name)).unwrap_or_else(|| PathBuf::from(self.dir_name))
    }

    /// Per-user folder for things the app makes (scenes, exports, caches).
    pub fn data_dir(&self) -> PathBuf {
        data_base().map(|b| b.join(self.dir_name)).unwrap_or_else(|| PathBuf::from(self.dir_name))
    }

    /// `<config_dir>/config.json`.
    pub fn config_file(&self) -> PathBuf {
        self.config_dir().join("config.json")
    }

    /// Screenshots: `<Pictures>/<title>` when the user has a Pictures folder,
    /// otherwise `<data_dir>/screenshots`.
    pub fn pictures_dir(&self) -> PathBuf {
        match pictures_base() {
            // The Files app shows it inside a folder with the app's name already.
            Some(pics) if cfg!(target_os = "ios") => pics,
            Some(pics) => pics.join(self.title),
            None => self.data_dir().join("screenshots"),
        }
    }

    /// Loads `config.json`, falling back to the first readable `legacy` file.
    /// See [`load_json`].
    pub fn load_prefs<T: DeserializeOwned + Default>(&self, legacy: &[PathBuf]) -> T {
        load_json(&self.config_file(), legacy)
    }

    pub fn save_prefs<T: Serialize>(&self, prefs: &T) -> Result<()> {
        save_json(&self.config_file(), prefs)
    }
}

/// The user's home folder (`HOME`, or `USERPROFILE` on Windows).
pub fn home_dir() -> Option<PathBuf> {
    env_path("HOME").or_else(|| env_path("USERPROFILE"))
}

/// The app's id if Flatpak runs it. Its sandbox shows no other programs, and only the folders its
/// manifest names.
pub fn flatpak_id() -> Option<String> {
    Path::new("/.flatpak-info").exists().then(|| std::env::var("FLATPAK_ID").ok()).flatten()
}

/// An environment variable holding an absolute path.
fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from).filter(|p| p.is_absolute())
}

pub fn config_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_path("APPDATA")
    } else if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Application Support"))
    } else {
        env_path("XDG_CONFIG_HOME").or_else(|| home_dir().map(|h| h.join(".config")))
    }
}

/// Where files live that can be made again.
pub fn cache_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_path("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Caches"))
    } else {
        env_path("XDG_CACHE_HOME").or_else(|| home_dir().map(|h| h.join(".cache")))
    }
}

pub fn data_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_path("APPDATA")
    } else if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Application Support"))
    } else {
        env_path("XDG_DATA_HOME").or_else(|| home_dir().map(|h| h.join(".local/share")))
    }
}

/// The user's Pictures folder, if there is one.
pub fn pictures_base() -> Option<PathBuf> {
    if let Some(p) = env_path("XDG_PICTURES_DIR") {
        return Some(p);
    }
    let home = home_dir()?;
    if !cfg!(windows) && !cfg!(target_os = "macos") {
        let dirs = config_base().unwrap_or_else(|| home.join(".config")).join("user-dirs.dirs");
        if let Ok(text) = fs::read_to_string(dirs)
            && let Some(p) = parse_user_dirs(&text, "XDG_PICTURES_DIR", &home)
            && p.is_dir()
        {
            return Some(p);
        }
    }
    Some(home.join("Pictures")).filter(|p| p.is_dir())
}

/// Reads `KEY="$HOME/Folder"` from an XDG `user-dirs.dirs` file.
fn parse_user_dirs(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let line = text.lines().map(str::trim).find(|l| l.starts_with(key) && l[key.len()..].trim_start().starts_with('='))?;
    let value = line.split_once('=')?.1.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // `$HOME/` alone means "no such folder".
    (path.is_absolute() && path != home).then_some(path)
}

/// Saved text with the paths in it as they are now. An iPhone or iPad gives an app's folder a new
/// name with each new version of the app, and every full path that was written down leads nowhere.
pub fn at_home_now(text: String) -> String {
    match home_dir() {
        Some(home) if cfg!(target_os = "ios") => moved_home(text, &home.to_string_lossy()),
        _ => text,
    }
}

/// Such a folder is `.../Containers/Data/Application/<36 letters>`.
fn moved_home(text: String, home: &str) -> String {
    const ABOVE: &str = "/Containers/Data/Application/";
    let name = |s: &str| s.get(..36).filter(|n| n.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).map(str::to_owned);
    let Some(now) = home.split_once(ABOVE).and_then(|(_, n)| name(n)) else { return text };
    let mut parts = text.split(ABOVE);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(ABOVE);
        match name(part) {
            Some(_) => out.extend([&now, &part[36..]]),
            None => out.push_str(part),
        }
    }
    out
}

/// Reads JSON preferences from `path`, or from the first of `legacy` that can be
/// read when `path` cannot. A file that exists but does not parse is renamed to
/// `<name>.json.bak` (so a hand edit is not lost when defaults are saved over it)
/// and defaults are returned. Missing fields take their serde defaults.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path, legacy: &[PathBuf]) -> T {
    let found = std::iter::once(path)
        .chain(legacy.iter().map(PathBuf::as_path))
        .find_map(|p| fs::read_to_string(p).ok().map(|t| (p, at_home_now(t))));
    let Some((from, text)) = found else {
        return T::default();
    };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            let bak = backup_path(from);
            eprintln!("could not read {} ({e}); keeping it as {} and using defaults", from.display(), bak.display());
            let _ = fs::rename(from, &bak);
            T::default()
        }
    }
}

/// `prefs.json` -> `prefs.json.bak`.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".bak");
    path.with_file_name(name)
}

/// Writes pretty JSON through a temporary file, so a crash mid-write never leaves
/// a truncated prefs file behind.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let json = serde_json::to_string_pretty(value)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).with_context(|| format!("writing {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// `<dir>/<stem>_<yyyymmdd-hhmmss>.<ext>`, with `_2`, `_3`... appended if taken.
pub fn timestamped_file(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, mo, d) = civil_from_days((secs / 86_400) as i64);
    let t = secs % 86_400;
    let stamp = format!("{y:04}{mo:02}{d:02}-{:02}{:02}{:02}", t / 3600, t / 60 % 60, t % 60);
    let mut path = dir.join(format!("{stem}_{stamp}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}_{stamp}_{n}.{ext}"));
        n += 1;
    }
    path
}

/// Days since 1970-01-01 -> (year, month, day), UTC.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `name` with the characters a file name cannot hold replaced; never empty.
pub fn safe_file_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let s = s.trim().trim_matches('.').trim();
    if s.is_empty() { "Untitled".into() } else { s.chars().take(120).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Prefs {
        a: u32,
        b: String,
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("toybox-paths-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip_and_partial_files() {
        let d = temp("rt");
        let p = d.join("config.json");
        assert_eq!(load_json::<Prefs>(&p, &[]), Prefs::default());
        let v = Prefs { a: 3, b: "x".into() };
        save_json(&p, &v).unwrap();
        assert_eq!(load_json::<Prefs>(&p, &[]), v);
        fs::write(&p, r#"{"a": 7}"#).unwrap();
        assert_eq!(load_json::<Prefs>(&p, &[]), Prefs { a: 7, b: String::new() });
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn unreadable_prefs_are_backed_up() {
        let d = temp("bak");
        let p = d.join("config.json");
        fs::write(&p, "{ not json").unwrap();
        assert_eq!(load_json::<Prefs>(&p, &[]), Prefs::default());
        assert!(!p.exists());
        assert_eq!(fs::read_to_string(d.join("config.json.bak")).unwrap(), "{ not json");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn legacy_file_is_read_when_new_one_is_missing() {
        let d = temp("legacy");
        let old = d.join("old.json");
        fs::write(&old, r#"{"a": 9, "b": "old"}"#).unwrap();
        let v: Prefs = load_json(&d.join("config.json"), std::slice::from_ref(&old));
        assert_eq!(v.a, 9);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn paths_follow_an_app_that_was_moved() {
        let [old, new] = ["0A1B2C3D-0000-4000-8000-00000000000A", "FFFFFFFF-1111-4111-8111-11111111111B"].map(|n| format!("/var/mobile/Containers/Data/Application/{n}"));
        let text = |home: &str| format!(r#"{{"a": "/private{home}/Documents/Sky", "b": ["{home}/Library/x"], "c": "/Containers/Data/Application/short"}}"#);
        assert_eq!(moved_home(text(&old), &new), text(&new));
        assert_eq!(moved_home(text(&old), "/home/kid"), text(&old));
        assert_eq!(moved_home("/Containers/Data/Application/\u{e4}\u{e4}\u{e4}".into(), &new), "/Containers/Data/Application/\u{e4}\u{e4}\u{e4}");
    }

    #[test]
    fn user_dirs_parsing() {
        let home = Path::new("/home/kid");
        let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_PICTURES_DIR=\"$HOME/Bilder\"\n";
        assert_eq!(parse_user_dirs(text, "XDG_PICTURES_DIR", home), Some(PathBuf::from("/home/kid/Bilder")));
        assert_eq!(parse_user_dirs("XDG_PICTURES_DIR=\"$HOME/\"", "XDG_PICTURES_DIR", home), None);
        assert_eq!(parse_user_dirs("XDG_PICTURES_DIR=\"/data/pics\"", "XDG_PICTURES_DIR", home), Some(PathBuf::from("/data/pics")));
    }

    #[test]
    fn dates_and_backup_names() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
        assert_eq!(backup_path(Path::new("/x/config.json")), PathBuf::from("/x/config.json.bak"));
        let dirs = AppDirs::new("sky-test-app", "Sky Test");
        assert!(dirs.config_file().ends_with("sky-test-app/config.json"));
    }
}

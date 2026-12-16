//! Copies of unsaved work, and how a run knows which of them were left behind.
//!
//! Every run keeps its copy under a name of its own and holds a lock beside it. The system lets go
//! of the lock when the program ends, however it ends. Process ids would not do: inside Flatpak
//! every run has the same one.

use super::DIRS;
use super::session::EXTENSION;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

const LOCK: &str = "lock";

struct Own {
    copy: PathBuf,
    /// Held until the program ends.
    _lock: Option<File>,
}

fn dir() -> PathBuf {
    DIRS.data_dir().join("recovery")
}

/// Where this run keeps its copy.
pub fn own() -> &'static Path {
    static OWN: OnceLock<Own> = OnceLock::new();
    &OWN.get_or_init(|| claim(&dir())).copy
}

fn claim(dir: &Path) -> Own {
    let at = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let copy = dir.join(format!("{at}-{}.{EXTENSION}", std::process::id()));
    let _ = std::fs::create_dir_all(dir);
    let lock = File::create(copy.with_extension(LOCK)).ok().filter(|f| f.try_lock().is_ok());
    Own { copy, _lock: lock }
}

/// Removes this run's copy and its lock: the app closes normally.
pub fn finish() {
    let _ = std::fs::remove_file(own());
    let _ = std::fs::remove_file(own().with_extension(LOCK));
}

/// Unsaved work left behind by runs that did not close normally, newest first.
pub fn lost_work() -> Vec<(PathBuf, SystemTime)> {
    left_in(&dir())
}

fn left_in(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let files = |ext: &'static str| {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(move |p| p.extension().is_some_and(|x| x == ext))
    };
    // Locks of runs that ended before there was anything to keep.
    for lock in files(LOCK).filter(|l| !l.with_extension(EXTENSION).exists() && !is_held(l)) {
        let _ = std::fs::remove_file(lock);
    }
    let mut v: Vec<_> = files(EXTENSION)
        .filter(|p| !is_held(&p.with_extension(LOCK)) && !older_run(p))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .map(|(at, p)| (p, at))
        .collect();
    v.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    v
}

/// Whether a running copy of the app holds this lock.
fn is_held(lock: &Path) -> bool {
    File::open(lock).is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Earlier versions named the copy after their process id and held no lock. Whether one of
/// them still runs can be seen on Linux.
fn older_run(copy: &Path) -> bool {
    let pid = copy.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok());
    pid.is_some_and(|p| std::fs::read_to_string(format!("/proc/{p}/comm")).is_ok_and(|n| n.trim().starts_with("sky-toybox")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_work_of_ended_runs_is_lost() {
        let dir = std::env::temp_dir().join(format!("toybox-recovery-{}", std::process::id()));
        let (running, ended, idle) = (claim(&dir), claim(&dir), claim(&dir));
        for r in [&running, &ended] {
            std::fs::write(&r.copy, "{}").unwrap();
        }
        assert!(left_in(&dir).is_empty());
        let (left, unused) = (ended.copy.clone(), idle.copy.with_extension(LOCK));
        drop((ended, idle));
        let lost: Vec<_> = left_in(&dir).into_iter().map(|(p, _)| p).collect();
        assert_eq!(lost, [left]);
        assert!(!unused.exists() && running.copy.with_extension(LOCK).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

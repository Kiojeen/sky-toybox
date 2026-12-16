//! Following the game without touching it: its own log names each level as it opens.
//!
//! The log is rewritten every time the game starts. Only lines that begin with the words below
//! are looked at; everything else in it is thrown away as it is read.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

/// File name of the log, in the folder the game is installed in.
const LOG: &str = "Sky.log";
/// What the game writes when it opens a level; the level's folder name follows.
const OPENED: &[u8] = b"Level load: ";
/// A longer line is none of ours.
const LONGEST: usize = 256;
/// Read in pieces, so a log of any size takes no more memory than this.
const PIECE: usize = 64 << 10;

/// The place of the log for an install; `root` as [`data::game::install::resolve_install_root`]
/// gives it.
pub fn log_path(root: &Path) -> PathBuf {
    root.join(LOG)
}

/// Finds lines in a file that keeps growing.
#[derive(Default)]
struct Lines {
    /// The line so far, up to [`LONGEST`].
    line: Vec<u8>,
    too_long: bool,
    level: Option<String>,
    opened: u32,
}

impl Lines {
    fn take(&mut self, bytes: &[u8]) {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            let (text, ends) = match part.split_last() {
                Some((b'\n', t)) => (t, true),
                _ => (part, false),
            };
            let room = LONGEST - self.line.len().min(LONGEST);
            self.too_long |= text.len() > room;
            self.line.extend_from_slice(&text[..text.len().min(room)]);
            if ends {
                if !self.too_long {
                    self.look();
                }
                self.line.clear();
                self.too_long = false;
            }
        }
    }

    fn look(&mut self) {
        // The line may carry a time stamp in front.
        let Some(at) = self.line.windows(OPENED.len()).position(|w| w == OPENED) else { return };
        let name = self.line[at + OPENED.len()..].trim_ascii();
        // A folder name, and nothing that could lead elsewhere.
        if !name.is_empty() && name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') {
            self.level = Some(String::from_utf8_lossy(name).into_owned());
            self.opened += 1;
        }
    }
}

/// Reads the log as it grows.
pub struct Follow {
    path: PathBuf,
    at: u64,
    /// When the file was made, to notice a new one of the same length.
    made: Option<SystemTime>,
    lines: Lines,
}

impl Follow {
    pub fn new(root: &Path) -> Self {
        Self { path: log_path(root), at: 0, made: None, lines: Lines::default() }
    }

    /// Reads what is new. Says whether the game opened a level since the last look.
    pub fn look(&mut self) -> io::Result<bool> {
        let mut f = File::open(&self.path)?;
        let about = f.metadata()?;
        let made = about.created().ok();
        if about.len() < self.at || (self.made.is_some() && made != self.made) {
            // The game has started anew.
            (self.at, self.lines) = (0, Lines::default());
        }
        self.made = made;
        let before = self.lines.opened;
        if about.len() > self.at {
            f.seek(SeekFrom::Start(self.at))?;
            let mut piece = vec![0; PIECE];
            // Only up to where the file ended now: the game may write faster than this reads.
            let mut left = about.len() - self.at;
            while left > 0 {
                let want = piece.len().min(usize::try_from(left).unwrap_or(PIECE));
                let n = f.read(&mut piece[..want])?;
                if n == 0 {
                    break;
                }
                self.lines.take(&piece[..n]);
                self.at += n as u64;
                left -= n as u64;
            }
        }
        Ok(self.lines.opened != before)
    }

    /// Folder name of the level the game opened last.
    pub fn level(&self) -> Option<&str> {
        self.lines.level.as_deref()
    }
}

/// What there is to see of the game from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub runs: bool,
    /// Folder name of the level it opened last; of its last run while it does not run.
    pub level: Option<String>,
}

#[derive(Default)]
struct Watching {
    stop: bool,
    /// Nobody looks.
    resting: bool,
    seen: Option<Seen>,
}

/// Looks at the log and at the running programs once a second, on a thread of its own.
pub struct Watch {
    shared: Arc<(Mutex<Watching>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

const BETWEEN: Duration = Duration::from_secs(1);

impl Watch {
    /// `wake` is called from the thread when something has changed.
    pub fn start(root: &Path, wake: impl Fn() + Send + 'static) -> Self {
        if data::paths::flatpak_id().is_some() {
            // The sandbox hides other programs. The game's log is the next best sign.
            let log = log_path(root);
            return Self::with(root, move || written_lately(&log), wake);
        }
        Self::with(root, game_runs, wake)
    }

    fn with(root: &Path, runs: impl Fn() -> bool + Send + 'static, wake: impl Fn() + Send + 'static) -> Self {
        let shared = Arc::new((Mutex::new(Watching::default()), Condvar::new()));
        let (mut follow, s) = (Follow::new(root), shared.clone());
        let thread = std::thread::Builder::new().name("follow".into()).spawn(move || {
            loop {
                // Without a log there is no level, which is all there is to say about it.
                let _ = follow.look();
                let new = Seen { runs: runs(), level: follow.level().map(str::to_owned) };
                let mut w = lock(&s.0);
                if w.seen.as_ref() != Some(&new) {
                    w.seen = Some(new);
                    drop(w);
                    wake();
                    w = lock(&s.0);
                }
                let mut left = Some(BETWEEN);
                while !w.stop && (w.resting || left.is_some()) {
                    w = s.1.wait_timeout(w, left.take().unwrap_or(BETWEEN * 60)).unwrap_or_else(|e| e.into_inner()).0;
                }
                if w.stop {
                    break;
                }
            }
        });
        Self { shared, thread: thread.ok() }
    }

    /// The last look; `None` before the first is over.
    pub fn seen(&self) -> Option<Seen> {
        lock(&self.shared.0).seen.clone()
    }

    /// Stops looking until told otherwise.
    pub fn rest(&self, resting: bool) {
        let mut w = lock(&self.shared.0);
        if w.resting != resting {
            w.resting = resting;
            self.shared.1.notify_all();
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        lock(&self.shared.0).stop = true;
        self.shared.1.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the game wrote into its log in the last minutes.
fn written_lately(log: &Path) -> bool {
    const QUIET: Duration = Duration::from_secs(300);
    let at = log.metadata().and_then(|m| m.modified());
    at.is_ok_and(|t| t.elapsed().map_or(true, |e| e < QUIET))
}

/// Whether the game runs, by the names of the running programs and nothing else about them.
pub fn game_runs() -> bool {
    running(&["Sky.exe", "Sky"])
}

#[cfg(target_os = "linux")]
fn running(names: &[&str]) -> bool {
    let Ok(all) = std::fs::read_dir("/proc") else { return false };
    all.flatten()
        .filter(|e| e.file_name().as_encoded_bytes().first().is_some_and(u8::is_ascii_digit))
        .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
        .any(|n| names.contains(&n.trim()))
}

#[cfg(windows)]
fn running(names: &[&str]) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    // SAFETY: the list is made, read entry by entry into a structure of the right size, closed.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut e) != 0;
        let mut found = false;
        while more && !found {
            let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            found = names.contains(&String::from_utf16_lossy(&e.szExeFile[..end]).as_str());
            more = Process32NextW(list, &mut e) != 0;
        }
        CloseHandle(list);
        found
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn running(names: &[&str]) -> bool {
    // `ps` gives the names alone.
    let Ok(out) = std::process::Command::new("ps").args(["-axco", "comm="]).output() else { return false };
    String::from_utf8_lossy(&out.stdout).lines().any(|l| names.contains(&l.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("toybox-follow-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_last_level_counts_however_the_lines_arrive() {
        let text = b"start\nLevel load: CandleSpace\nnoise Level loads: No\r\n12:03 Level load: Dawn_Cave\r\nLevel load: ../../etc\nLevel load: \nLevel load: Rain";
        for size in [1, 3, 7, 1000] {
            let mut l = Lines::default();
            text.chunks(size).for_each(|c| l.take(c));
            assert_eq!((l.level.as_deref(), l.opened), (Some("Dawn_Cave"), 2), "in pieces of {size}");
            l.take(b"Forest\n");
            assert_eq!(l.level.as_deref(), Some("RainForest"), "the line ends only now");
        }
        let mut l = Lines::default();
        l.take(&[vec![b'x'; 5000], b" Level load: Dawn\nLevel load: Dusk\n".to_vec()].concat());
        assert_eq!(l.level.as_deref(), Some("Dusk"));
    }

    #[test]
    fn a_log_is_followed_and_a_new_one_noticed() {
        let dir = folder("log");
        let mut follow = Follow::new(&dir);
        assert!(follow.look().is_err(), "no log yet");
        let path = log_path(&dir);
        let mut f = File::create(&path).unwrap();
        f.write_all(b"Level load: Dawn\n").unwrap();
        assert!(follow.look().unwrap());
        assert_eq!(follow.level(), Some("Dawn"));
        assert!(!follow.look().unwrap(), "nothing new");
        f.write_all(&[vec![b'.'; PIECE * 2], b"\nLevel load: Prairie_Island\n".to_vec()].concat()).unwrap();
        assert!(follow.look().unwrap());
        assert_eq!(follow.level(), Some("Prairie_Island"));
        // The game starts anew: a shorter file, at first without a level.
        std::fs::write(&path, b"hello\n").unwrap();
        follow.look().unwrap();
        assert_eq!(follow.level(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_watch_tells_what_changes_and_rests() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        let dir = folder("watch");
        let (runs, woken) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let (r, w) = (runs.clone(), woken.clone());
        let watch = Watch::with(&dir, move || r.load(Ordering::Relaxed), move || _ = w.fetch_add(1, Ordering::Relaxed));
        let until = |what: &str, fits: &dyn Fn(&Seen) -> bool| {
            for _ in 0..400 {
                if watch.seen().is_some_and(|s| fits(&s)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{what}: {:?}", watch.seen());
        };
        until("the first look", &|s| !s.runs && s.level.is_none());
        std::fs::write(log_path(&dir), b"Level load: Dawn\n").unwrap();
        runs.store(true, Ordering::Relaxed);
        until("the game", &|s| s.runs && s.level.as_deref() == Some("Dawn"));
        watch.rest(true);
        std::thread::sleep(Duration::from_millis(50));
        runs.store(false, Ordering::Relaxed);
        std::thread::sleep(BETWEEN + Duration::from_millis(300));
        assert!(watch.seen().unwrap().runs, "nobody looks while it rests");
        watch.rest(false);
        until("the end", &|s| !s.runs);
        assert!(woken.load(Ordering::Relaxed) >= 3);
        drop(watch);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_fresh_log_is_a_sign_of_the_game() {
        let dir = folder("fresh");
        let log = log_path(&dir);
        assert!(!written_lately(&log));
        std::fs::write(&log, b"Level load: Dawn\n").unwrap();
        assert!(written_lately(&log));
        File::options().write(true).open(&log).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
        assert!(!written_lately(&log));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn programs_are_found_by_name() {
        assert!(!running(&["no program has this name"]));
        #[cfg(target_os = "linux")]
        {
            let own = std::fs::read_to_string("/proc/self/comm").unwrap();
            assert!(running(&[own.trim()]));
        }
    }

    /// The names the game writes are the names of its level folders.
    #[test]
    fn the_games_log_names_levels_of_the_install() {
        let Some(root) = data::testing::game_root("the_games_log_names_levels_of_the_install") else { return };
        let mut follow = Follow::new(&data::game::install::resolve_install_root(&root));
        if follow.look().is_err() {
            return;
        }
        let Some(level) = follow.level() else { return };
        let install = data::game::install::GameInstall::open(&root).unwrap();
        assert!(install.level(level).is_some(), "{level}");
    }
}

//! A note about what went wrong, written when the app stops on an error.
//!
//! The window is gone by then and few people start the app from a terminal, so the next start
//! offers the text to copy. It stays on this computer.

use super::DIRS;
use std::path::PathBuf;

fn file() -> PathBuf {
    DIRS.data_dir().join("crash.txt")
}

/// Writes every panic to the file as well as to the terminal.
pub fn install() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        let thread = std::thread::current();
        note(&format!("thread {}: {info}\n\n{}", thread.name().unwrap_or("unnamed"), std::backtrace::Backtrace::force_capture()));
    }));
}

/// Leaves `what` behind for the next start, with the version and system it happened on.
pub fn note(what: &str) {
    let text = format!("{} {} on {}\n{what}\n", super::APP_NAME, env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    let to = file();
    let _ = to.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(to, text);
}

/// What the last run that stopped on an error left behind.
pub fn report() -> Option<String> {
    std::fs::read_to_string(file()).ok().filter(|t| !t.is_empty())
}

pub fn forget() {
    let _ = std::fs::remove_file(file());
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panic_leaves_a_report() {
        // The hook is for the whole program, so it goes straight back.
        super::install();
        let r = std::thread::Builder::new().name("worker".into()).spawn(|| panic!("out of candles")).unwrap().join();
        let _ = std::panic::take_hook();
        assert!(r.is_err());
        let text = super::report().unwrap();
        assert!(text.contains("thread worker") && text.contains("out of candles"), "{text}");
        super::forget();
        assert!(super::report().is_none());
    }
}

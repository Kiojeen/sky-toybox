//! A way to stop or pause the sheet being sent to the game without leaving the game: a small
//! program on a status bar (Waybar and the like) asks the running app, over a local socket, how
//! it stands and tells it what to do. `docs/autoplay.md` has the Waybar settings.
//!
//! Only the user's own account can reach the socket: it lives in the runtime folder, which is
//! private to them, and what it understands is a handful of words.

use super::game::{View, describe, place};
use music::autoplay::{Control, State};
use std::sync::Arc;

/// What the status bar shows, as Waybar reads it from a program's output.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Report {
    /// Empty when nothing is being sent, which makes Waybar hide the module.
    pub text: String,
    pub tooltip: String,
    /// `playing`, `paused`, `waiting` or `off`.
    pub class: &'static str,
}

impl Report {
    pub fn off() -> Self {
        Self { text: String::new(), tooltip: String::new(), class: "off" }
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// The run that can be asked after.
struct Run {
    control: Arc<Control>,
    view: Arc<View>,
}

/// How a run stands, in the words of a status bar.
pub fn report(control: &Control, view: &View) -> Report {
    let s = control.status();
    let (mark, class) = match &s.state {
        State::Playing => ("\u{266a}", "playing"),
        State::CountIn { .. } => ("\u{266a}", "waiting"),
        State::Held { started: true, .. } => ("\u{266a} paused", "paused"),
        State::Held { .. } => ("\u{266a} waiting", "waiting"),
        _ => return Report::off(),
    };
    let at = place(s.tick, view.bpm, view.bar);
    let text = match class {
        "playing" => format!("{mark} {at}"),
        _ => mark.to_string(),
    };
    Report { text, tooltip: format!("{}\n{at}. Layers: {}\nClick: pause or go on. Right click: stop", describe(&s.state), view.layers), class }
}

/// What a request does to a run. Returns the answer line.
fn answer(run: Option<&Run>, word: &str) -> String {
    let Some(run) = run else {
        return if word == "status" { Report::off().json() } else { "no run".into() };
    };
    let c = &run.control;
    match word {
        "status" => report(c, &run.view).json(),
        "stop" => {
            c.end();
            "ok".into()
        }
        "pause" => {
            c.hold(true);
            "ok".into()
        }
        "resume" => {
            c.hold(false);
            "ok".into()
        }
        "toggle" => {
            c.hold(!c.hand.load(std::sync::atomic::Ordering::Relaxed));
            "ok".into()
        }
        _ => "unknown".into(),
    }
}

/// The words the program understands.
pub const WORDS: [&str; 5] = ["status", "toggle", "pause", "resume", "stop"];

#[cfg(unix)]
mod socket {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::DirBuilderExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    static RUN: Mutex<Option<Run>> = Mutex::new(None);
    static SERVER: OnceLock<bool> = OnceLock::new();

    /// The socket's place: the runtime folder, which the system keeps private to the user.
    pub fn path() -> Option<PathBuf> {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
        Some(PathBuf::from(dir).join("sky-toybox").join("music.sock"))
    }

    pub fn publish(run: Option<(Arc<Control>, Arc<View>)>) {
        *RUN.lock().unwrap_or_else(|e| e.into_inner()) = run.map(|(control, view)| Run { control, view });
        if RUN.lock().is_ok_and(|r| r.is_some()) {
            SERVER.get_or_init(serve);
        }
    }

    /// Starts listening, unless another copy of the app already does. Whether it could.
    fn serve() -> bool {
        path().is_some_and(|p| serve_at(&p))
    }

    #[cfg(test)]
    pub(super) fn put(run: Option<Run>) {
        *RUN.lock().unwrap_or_else(|e| e.into_inner()) = run;
    }

    pub(super) fn serve_at(path: &std::path::Path) -> bool {
        let Some(dir) = path.parent() else { return false };
        if std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_err() {
            return false;
        }
        if UnixStream::connect(path).is_ok() {
            return false;
        }
        let _ = std::fs::remove_file(path);
        let Ok(listener) = UnixListener::bind(path) else { return false };
        std::thread::Builder::new()
            .name("autoplay-remote".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = handle(stream);
                }
            })
            .is_ok()
    }

    fn handle(stream: UnixStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let mut line = String::new();
        // A short line at most, so that nothing sent here can fill the memory.
        BufReader::new(std::io::Read::take(&stream, 64)).read_line(&mut line)?;
        let reply = {
            let run = RUN.lock().unwrap_or_else(|e| e.into_inner());
            answer(run.as_ref(), line.trim())
        };
        (&stream).write_all(format!("{reply}\n").as_bytes())
    }

    /// Asks the running app. `None` when there is none to ask.
    pub fn ask(word: &str) -> Option<String> {
        ask_at(&path()?, word)
    }

    pub(super) fn ask_at(path: &std::path::Path, word: &str) -> Option<String> {
        let mut s = UnixStream::connect(path).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        s.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
        s.write_all(format!("{word}\n").as_bytes()).ok()?;
        let mut reply = String::new();
        BufReader::new(s).read_line(&mut reply).ok()?;
        Some(reply.trim().to_string())
    }
}

#[cfg(not(unix))]
mod socket {
    use super::*;

    pub fn path() -> Option<std::path::PathBuf> {
        None
    }
    pub fn publish(_: Option<(Arc<Control>, Arc<View>)>) {}
    pub fn ask(_: &str) -> Option<String> {
        None
    }
}

/// Makes a run known to the status bar, or forgets it.
pub fn publish(run: Option<(Arc<Control>, Arc<View>)>) {
    socket::publish(run);
}

/// `sky-toybox music <word>`: what a status bar runs. The exit code is 0 when it worked.
pub fn command(args: &[String]) -> i32 {
    let word = args.first().map(String::as_str).unwrap_or("status");
    if !WORDS.contains(&word) {
        eprintln!("Usage: sky-toybox music [{}]", WORDS.join("|"));
        return 2;
    }
    match socket::ask(word) {
        Some(reply) if reply == "no run" => {
            eprintln!("Nothing is being sent to the game");
            1
        }
        Some(reply) => {
            if word == "status" {
                println!("{reply}");
            }
            0
        }
        // The app is not there: a status bar must still get something it can read.
        None if word == "status" => {
            println!("{}", Report::off().json());
            0
        }
        None => {
            eprintln!("Sky Toybox is not running, or cannot be reached");
            1
        }
    }
}

/// The settings to paste into Waybar's configuration and style.
pub fn waybar_settings(program: &str) -> String {
    format!(
        "\"custom/toybox\": {{\n  \"exec\": \"{program} music status\",\n  \"return-type\": \"json\",\n  \"interval\": 1,\n  \"on-click\": \"{program} music toggle\",\n  \"on-click-right\": \"{program} music stop\"\n}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn nothing_running_hides_the_module() {
        assert_eq!(answer(None, "status"), Report::off().json());
        assert!(Report::off().text.is_empty());
        assert_eq!(answer(None, "stop"), "no run");
    }

    #[test]
    fn words_reach_the_run() {
        let run = Run { control: Arc::new(Control::default()), view: Arc::new(View { layers: "Piano".into(), bpm: 120.0, bar: 1920 }) };
        assert_eq!(answer(Some(&run), "pause"), "ok");
        assert!(run.control.hand.load(Ordering::Relaxed));
        answer(Some(&run), "toggle");
        assert!(!run.control.hand.load(Ordering::Relaxed));
        answer(Some(&run), "toggle");
        assert!(run.control.hand.load(Ordering::Relaxed));
        answer(Some(&run), "resume");
        assert!(!run.control.hand.load(Ordering::Relaxed));
        assert_eq!(answer(Some(&run), "stop"), "ok");
        assert!(run.control.stop.load(Ordering::Relaxed));
        assert_eq!(answer(Some(&run), "dance"), "unknown");
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_answers_and_stops_a_run() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tests/remote");
        let path = dir.join("music.sock");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(socket::serve_at(&path));
        assert_eq!(socket::ask_at(&path, "status").unwrap(), Report::off().json());
        let run = Run { control: Arc::new(Control::default()), view: Arc::new(View::default()) };
        let control = Arc::clone(&run.control);
        socket::put(Some(run));
        assert!(socket::ask_at(&path, "status").unwrap().contains("waiting"));
        assert_eq!(socket::ask_at(&path, "stop").unwrap(), "ok");
        assert!(control.stop.load(Ordering::Relaxed));
        socket::put(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_counting_run_reports_waiting() {
        let c = Control::default();
        let r = report(&c, &View::default());
        assert_eq!(r.class, "waiting");
        assert!(r.tooltip.contains("Right click"));
    }

    #[test]
    fn the_settings_name_the_program() {
        let s = waybar_settings("sky-toybox");
        assert!(s.contains("sky-toybox music toggle"));
        assert!(serde_json::from_str::<serde_json::Value>(&format!("{{{s}}}")).is_ok());
    }
}

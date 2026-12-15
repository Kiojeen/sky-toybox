//! The local channel. The app waits for the layer in a folder only the user can open; the layer
//! looks for it now and then, so either side may start first.

use crate::message::{HEADER, Message};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

/// How long a wait lasts before the caller is asked whether to go on.
const PATIENCE: Duration = Duration::from_millis(100);

/// The app's folder for the channel and the layer's marks. It is found through `HOME` alone:
/// Steam's container shares the home folder but may set the XDG variables its own way.
pub fn folder() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|p| p.join("sky-toybox").join("live"))
    } else {
        var("HOME").map(|p| p.join(".cache").join("sky-toybox").join("live"))
    }
}

/// Where the two meet: a socket, or the name of a pipe.
pub fn place() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(crate::CHANNEL_OVERRIDE).filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    if cfg!(windows) {
        let user: String = std::env::var("USERNAME").ok()?.chars().filter(|c| c.is_alphanumeric()).collect();
        return Some(format!(r"\\.\pipe\toybox-live-{user}").into());
    }
    folder().map(|f| f.join("channel"))
}

/// A note the layer leaves when a program loads it, so the app can tell "not loaded" from
/// "loaded, but nothing drawn yet". Holds the program's file name.
pub fn mark() -> Option<PathBuf> {
    Some(folder()?.join("loaded"))
}

fn broken(e: crate::wire::Broken) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

fn gone() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "the other side has gone")
}

/// One open connection.
pub struct Link(imp::Link);

impl Link {
    /// The layer's side: connects if the app is waiting.
    pub fn connect() -> io::Result<Self> {
        let place = place().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
        imp::Link::connect(&place).map(Self)
    }

    pub fn send(&mut self, m: &Message) -> io::Result<()> {
        self.0.write_all(&m.pack())?;
        self.0.flush()
    }

    /// The next message. `None` once `go_on` says no; it is asked about ten times a second.
    pub fn receive(&mut self, go_on: &dyn Fn() -> bool) -> io::Result<Option<Message>> {
        let mut head = [0u8; HEADER];
        if !self.fill(&mut head, go_on)? {
            return Ok(None);
        }
        let (kind, len) = Message::header(&head).map_err(broken)?;
        // Grows with what arrives, so a false length costs nothing.
        let mut body = Vec::new();
        let mut left = len as usize;
        while left > 0 {
            let n = left.min(1 << 20);
            let at = body.len();
            body.resize(at + n, 0);
            if !self.fill(&mut body[at..], go_on)? {
                return Ok(None);
            }
            left -= n;
        }
        Message::unpack(kind, &body).map(Some).map_err(broken)
    }

    fn fill(&mut self, mut buf: &mut [u8], go_on: &dyn Fn() -> bool) -> io::Result<bool> {
        while !buf.is_empty() {
            match self.0.read_some(buf) {
                Ok(0) => return Err(gone()),
                Ok(n) => buf = &mut buf[n..],
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {
                    if !go_on() {
                        return Ok(false);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }
}

/// The app's side: waits for the layer.
pub struct Door(imp::Door);

impl Door {
    /// Fails with `AddrInUse` when another copy of the app waits already.
    pub fn open() -> io::Result<Self> {
        let place = place().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
        imp::Door::open(&place).map(Self)
    }

    /// Someone at the door, or `None` after a moment.
    pub fn answer(&mut self) -> io::Result<Option<Link>> {
        Ok(self.0.answer()?.map(Link))
    }
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;

    pub struct Link(UnixStream);

    impl Link {
        pub fn connect(place: &Path) -> io::Result<Self> {
            Self::with(UnixStream::connect(place)?)
        }

        fn with(s: UnixStream) -> io::Result<Self> {
            s.set_nonblocking(false)?;
            s.set_read_timeout(Some(PATIENCE))?;
            // A side that stops reading altogether is given up after this.
            s.set_write_timeout(Some(Duration::from_secs(10)))?;
            Ok(Self(s))
        }

        pub fn read_some(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }

        pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.0.write_all(bytes)
        }

        pub fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    pub struct Door {
        listener: UnixListener,
        place: PathBuf,
    }

    impl Door {
        pub fn open(place: &Path) -> io::Result<Self> {
            if let Some(dir) = place.parent() {
                std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
                // Also when the folder was there before.
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
            if place.exists() {
                if UnixStream::connect(place).is_ok() {
                    return Err(io::ErrorKind::AddrInUse.into());
                }
                // Left behind by an app that did not close properly.
                std::fs::remove_file(place)?;
            }
            let listener = UnixListener::bind(place)?;
            listener.set_nonblocking(true)?;
            Ok(Self { listener, place: place.to_path_buf() })
        }

        pub fn answer(&mut self) -> io::Result<Option<Link>> {
            match self.listener.accept() {
                Ok((s, _)) => Link::with(s).map(Some),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(PATIENCE);
                    Ok(None)
                }
                Err(e) => Err(e),
            }
        }
    }

    impl Drop for Door {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.place);
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::Path;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_WAIT, PeekNamedPipe, SetNamedPipeHandleState,
    };

    /// Either end of a pipe. The two sides never talk at the same time, so one plain handle,
    /// which does one thing at a time, is enough.
    pub struct Link(File);

    impl Link {
        pub fn connect(place: &Path) -> io::Result<Self> {
            OpenOptions::new().read(true).write(true).open(place).map(Self)
        }

        /// Waits a little for something to read, as a pipe has no read timeout of its own.
        pub fn read_some(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let step = Duration::from_millis(5);
            let mut waited = Duration::ZERO;
            loop {
                let mut ready = 0u32;
                // SAFETY: the handle is open, and only the count of waiting bytes is written.
                let ok = unsafe {
                    PeekNamedPipe(self.0.as_raw_handle() as HANDLE, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut ready, std::ptr::null_mut())
                };
                if ok == 0 {
                    return Err(super::gone());
                }
                if ready > 0 {
                    let n = buf.len().min(ready as usize);
                    return self.0.read(&mut buf[..n]);
                }
                if waited >= PATIENCE {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(step);
                waited += step;
            }
        }

        pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.0.write_all(bytes)
        }

        pub fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    pub struct Door {
        name: Vec<u16>,
        waiting: File,
    }

    /// A new end of the pipe for the next caller. Other accounts and other machines are refused
    /// by the pipe's own rules.
    fn instance(name: &[u16], first: bool) -> io::Result<File> {
        let open = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
        // SAFETY: `name` ends in a zero, and the handle is owned by the file made from it.
        unsafe {
            let h = CreateNamedPipeW(name.as_ptr(), open, mode, 2, 1 << 20, 1 << 16, 0, std::ptr::null());
            if h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(File::from_raw_handle(h as _))
        }
    }

    impl Door {
        pub fn open(place: &Path) -> io::Result<Self> {
            let name: Vec<u16> = place.as_os_str().encode_wide().chain([0]).collect();
            let waiting = instance(&name, true).map_err(|e| {
                if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) { io::ErrorKind::AddrInUse.into() } else { e }
            })?;
            Ok(Self { name, waiting })
        }

        pub fn answer(&mut self) -> io::Result<Option<Link>> {
            let h = self.waiting.as_raw_handle() as HANDLE;
            // SAFETY: the handle is open; no overlapped structure is used.
            let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0;
            let code = io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
            if !connected && code != ERROR_PIPE_CONNECTED {
                if code == ERROR_NO_DATA {
                    // Came and went; make the end ready for the next.
                    unsafe { DisconnectNamedPipe(h) };
                }
                if code == ERROR_PIPE_LISTENING || code == ERROR_NO_DATA {
                    std::thread::sleep(PATIENCE);
                    return Ok(None);
                }
                return Err(io::Error::from_raw_os_error(code as i32));
            }
            let next = instance(&self.name, false)?;
            let taken = std::mem::replace(&mut self.waiting, next);
            let wait = PIPE_READMODE_BYTE | PIPE_WAIT;
            // SAFETY: the handle is open; only its mode is set.
            if unsafe { SetNamedPipeHandleState(taken.as_raw_handle() as HANDLE, &wait, std::ptr::null(), std::ptr::null()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(Link(taken)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{Ask, Content, Done, Hello};

    /// The only test that sets the variable, so nothing else in this process may read it.
    #[test]
    fn both_sides_meet_and_talk() {
        let name = format!("toybox-channel-{}", std::process::id());
        let place = if cfg!(windows) { PathBuf::from(format!(r"\\.\pipe\{name}")) } else { std::env::temp_dir().join(&name).join("channel") };
        // SAFETY: see above.
        unsafe { std::env::set_var(crate::CHANNEL_OVERRIDE, &place) };
        assert!(Link::connect().is_err(), "nobody waits yet");
        let mut door = Door::open().unwrap();
        assert!(door.answer().unwrap().is_none());
        assert_eq!(Door::open().err().map(|e| e.kind()), Some(io::ErrorKind::AddrInUse));

        let layer = std::thread::spawn(|| {
            let mut l = Link::connect().unwrap();
            l.send(&Message::Hello(Hello { program: "a".into(), ..Default::default() })).unwrap();
            let Some(Message::Ask(a)) = l.receive(&|| true).unwrap() else { panic!("an ask") };
            let bytes = vec![7u8; 3 << 20];
            l.send(&Message::Content(Content::Image { image: 1, probe: false, first_mip: 0, mips: vec![bytes] })).unwrap();
            l.send(&Message::Done(Done { ask: a.id, ..Default::default() })).unwrap();
            // The app hangs up.
            assert!(l.receive(&|| true).is_err());
        });
        // The probe above that found the door taken also came by; skip callers who say nothing.
        let mut link = loop {
            if let Some(mut l) = door.answer().unwrap()
                && let Ok(Some(Message::Hello(h))) = l.receive(&|| true)
            {
                assert_eq!(h.program, "a");
                break l;
            }
        };
        link.send(&Message::Ask(Ask { id: 5, ..Default::default() })).unwrap();
        let Some(Message::Content(Content::Image { mips, .. })) = link.receive(&|| true).unwrap() else { panic!("a texture") };
        assert_eq!(mips[0].len(), 3 << 20);
        assert_eq!(link.receive(&|| true).unwrap(), Some(Message::Done(Done { ask: 5, ..Default::default() })));
        assert_eq!(link.receive(&|| false).unwrap(), None, "a quiet wait ends when told to");
        drop(link);
        layer.join().unwrap();
        drop(door);
        if let Some(dir) = place.parent().filter(|_| !cfg!(windows)) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

//! Reading the game's files, wherever they are: in a folder, or inside the packages Android has
//! installed ([`crate::game::apk`]). The functions are those of `std::fs` and go there for every
//! path that is not below [`apk::ROOT`], so files of the user's own may come through here too.

use crate::game::apk::{self, Found};
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What is known of a file or folder without opening it.
#[derive(Clone, Copy, Debug)]
pub struct Metadata {
    pub(crate) dir: bool,
    pub(crate) len: u64,
    pub(crate) modified: Option<SystemTime>,
}

impl Metadata {
    fn new(m: &std::fs::Metadata) -> Self {
        Self { dir: m.is_dir(), len: m.len(), modified: m.modified().ok() }
    }

    pub fn is_dir(&self) -> bool {
        self.dir
    }

    pub fn is_file(&self) -> bool {
        !self.dir
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn modified(&self) -> io::Result<SystemTime> {
        self.modified.ok_or_else(|| io::ErrorKind::Unsupported.into())
    }
}

pub struct DirEntry {
    path: PathBuf,
    /// Known already for a packed file.
    about: Option<Metadata>,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }

    pub fn file_name(&self) -> OsString {
        self.path.file_name().unwrap_or_default().to_owned()
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        self.about.map_or_else(|| metadata(&self.path), Ok)
    }
}

pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let path = path.as_ref();
    match apk::find(path) {
        Some(found) => found.map(|f| f.about()),
        None => std::fs::metadata(path).map(|m| Metadata::new(&m)),
    }
}

pub fn is_dir(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_dir())
}

pub fn is_file(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_file())
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    match apk::find(path) {
        Some(found) => found?.read(),
        None => std::fs::read(path),
    }
}

pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    match apk::find(path) {
        Some(found) => String::from_utf8(found?.read()?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        None => std::fs::read_to_string(path),
    }
}

/// What is in a folder. In the order of the names for packed files, in any order otherwise.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<std::vec::IntoIter<io::Result<DirEntry>>> {
    let path = path.as_ref();
    let list: Vec<_> = match apk::find(path) {
        Some(found) => found?.inside()?.into_iter().map(|(name, about)| Ok(DirEntry { path: path.join(name), about: Some(about) })).collect(),
        None => std::fs::read_dir(path)?.map(|e| e.map(|e| DirEntry { path: e.path(), about: None })).collect(),
    };
    Ok(list.into_iter())
}

/// An open file, to read parts of.
pub enum File {
    Plain(std::fs::File),
    /// A packed one and how far it has been read.
    Packed(Found, u64),
}

impl File {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        match apk::find(path) {
            Some(found) => found?.ready().map(|f| File::Packed(f, 0)),
            None => std::fs::File::open(path).map(File::Plain),
        }
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        match self {
            File::Plain(f) => f.metadata().map(|m| Metadata::new(&m)),
            File::Packed(f, _) => Ok(f.about()),
        }
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            File::Plain(f) => f.read(buf),
            File::Packed(f, at) => {
                let n = f.read_at(*at, buf)?;
                *at += n as u64;
                Ok(n)
            }
        }
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            File::Plain(f) => f.seek(to),
            File::Packed(f, at) => {
                let to = match to {
                    SeekFrom::Start(n) => Some(n),
                    SeekFrom::End(n) => f.about().len.checked_add_signed(n),
                    SeekFrom::Current(n) => at.checked_add_signed(n),
                };
                *at = to.ok_or(io::ErrorKind::InvalidInput)?;
                Ok(*at)
            }
        }
    }
}

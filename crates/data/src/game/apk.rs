//! The game's Android version, as it is installed: one package with the program and one for each
//! part of the game's files (`split_initial.apk`, `split_dawn.apk`, ...). Each is a zip file that
//! any app may read, and in each the files lie under `assets/Data/` as in the PC game's
//! `data/assets/<part>/Data/`.
//!
//! [`mount`] lists what is in them, and from then on [`crate::files`] shows them below [`ROOT`] as
//! if they were a folder laid out as the PC version is. Nothing is copied: each file is read from
//! its package when it is asked for. The game's files are not even compressed there.
//!
//! Three things differ from the PC: textures are packed another way ([`super::etc`]), the game's
//! words are in Android's own table ([`crate::world::arsc`]) and are shown as the PC's files of
//! them, and the tables of the sound library are in `libfmod.so`.

use super::install::ASSET_MARKERS;
use crate::files::Metadata;
use crate::world::{arsc, strings};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::SystemTime;

/// Where the packed game is shown. No folder has this name; people see it as the game's place.
pub const ROOT: &str = "/Sky on this device";
/// Where the game's words are, below that.
const WORDS: &str = "data/Strings";
/// No table of texts or list of files is nearly this large, nor is any compressed file.
const MOST: u64 = 256 << 20;

/// One file inside a zip file.
#[derive(Clone, Copy, Debug)]
struct Packed {
    package: usize,
    deflated: bool,
    stored: u64,
    size: u64,
    /// Where its own header starts.
    at: u64,
}

#[derive(Default)]
struct Folder {
    /// Names, and whether each is a folder.
    inside: BTreeMap<String, bool>,
}

/// The installed game's files, by their paths in the PC version.
pub struct Packages {
    paths: Vec<PathBuf>,
    open: Vec<(File, Option<SystemTime>)>,
    folders: HashMap<String, Folder>,
    files: HashMap<String, Packed>,
    texts: Vec<Packed>,
    /// The string file of each language, made when the first is asked for.
    words: OnceLock<BTreeMap<String, Arc<Vec<u8>>>>,
}

static MOUNTED: RwLock<Option<Arc<Packages>>> = RwLock::new(None);

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Reads without moving a shared place in the file, so that many threads may at once.
fn read_at(f: &File, at: u64, buf: &mut [u8]) -> io::Result<usize> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(f, buf, at);
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(f, buf, at);
}

fn read_exact_at(f: &File, mut at: u64, mut buf: &mut [u8]) -> io::Result<()> {
    while !buf.is_empty() {
        match read_at(f, at, buf) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buf = &mut buf[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The list at the end of a zip file.
fn entries(f: &mut File, package: usize) -> Result<Vec<(String, Packed)>> {
    let len = f.seek(SeekFrom::End(0))?;
    // The end record is 22 bytes and may have up to 64 KiB of comment after it.
    let tail = len.min(22 + 0xffff);
    f.seek(SeekFrom::Start(len - tail))?;
    let mut end = Vec::with_capacity(tail as usize);
    f.take(tail).read_to_end(&mut end)?;
    let at = end.windows(4).rposition(|w| w == b"PK\x05\x06").context("not a zip file")?;
    let (size, start) = u32_at(&end, at + 12).zip(u32_at(&end, at + 16)).context("the zip file is cut off")?;
    if size as u64 > MOST || start as u64 + size as u64 > len {
        bail!("the zip file's list of files is damaged");
    }
    f.seek(SeekFrom::Start(start as u64))?;
    let mut list = vec![0; size as usize];
    f.read_exact(&mut list)?;
    let mut out = Vec::new();
    let mut p = 0;
    while list.get(p..p + 4) == Some(b"PK\x01\x02") {
        let read = || -> Option<(String, Packed, usize)> {
            let [name, extra, comment] = [28, 30, 32].map(|o| u16_at(&list, p + o));
            let (name, more) = (name? as usize, extra? as usize + comment? as usize);
            let [stored, size, at] = [20, 24, 42].map(|o| u32_at(&list, p + o));
            let (stored, size, at) = (stored? as u64, size? as u64, at? as u64);
            let method = u16_at(&list, p + 10)?;
            let file = Packed { package, deflated: method == 8, stored, size, at };
            // Packing methods other than these two do not occur in Android packages.
            let sound = (method == 0 && stored == size) || (method == 8 && size <= MOST);
            let name = String::from_utf8_lossy(list.get(p + 46..p + 46 + name)?).into_owned();
            (sound && at + stored <= len).then(|| (name.clone(), file, 46 + name.len() + more))
        };
        let (name, file, step) = read().context("the zip file's list of files is damaged")?;
        out.push((name, file));
        p += step;
    }
    Ok(out)
}

/// The folder of `data/assets` that a package's files belong in. Those of a package that is not
/// split are all in one.
fn part(package: &Path) -> &str {
    let name = package.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    let name = name.strip_prefix("split_").and_then(|n| n.split('.').next()).unwrap_or_default();
    if ASSET_MARKERS.contains(&name) { name } else { "initial" }
}

/// Where the PC version has a file of a package, if the app has any use for it.
fn place(package: &Path, name: &str) -> Option<String> {
    if name.starts_with("lib/") && name.ends_with("/libfmod.so") {
        return Some("libfmod.so".into());
    }
    let path = name.strip_prefix("assets/")?;
    // The game's shaders are compiled for its own renderer.
    let used = path.starts_with("Data/") && !path.starts_with("Data/Shaders/");
    let sound = path.split('/').all(|c| !matches!(c, "" | "." | "..") && !c.contains(['\\', ':']));
    (used && sound).then(|| format!("data/assets/{}/{path}", part(package)))
}

impl Packages {
    /// Lists what is in the installed packages.
    pub fn open(paths: &[PathBuf]) -> Result<Self> {
        let mut out = Packages {
            paths: paths.to_vec(),
            open: Vec::new(),
            folders: HashMap::new(),
            files: HashMap::new(),
            texts: Vec::new(),
            words: OnceLock::new(),
        };
        for (package, path) in paths.iter().enumerate() {
            let mut read = || -> Result<_> {
                let mut f = File::open(path)?;
                let list = entries(&mut f, package)?;
                let changed = f.metadata().and_then(|m| m.modified()).ok();
                out.open.push((f, changed));
                Ok(list)
            };
            for (name, file) in read().with_context(|| format!("reading {}", path.display()))? {
                if name == "resources.arsc" {
                    out.texts.push(file);
                } else if let Some(to) = place(path, &name) {
                    out.add(&to, false);
                    out.files.insert(to, file);
                }
            }
        }
        let has = |end: &str| out.files.keys().any(|f| f.ends_with(end));
        if !has("Data/Resources/MeshDefs.lua") || !has("/Objects.level.bin") {
            bail!("Android keeps the files of this Sky where other apps cannot read them.");
        }
        // Folders by which an install is known, also where the packages are not split.
        for part in ASSET_MARKERS {
            out.add(&format!("data/assets/{part}"), true);
        }
        out.add(WORDS, true);
        Ok(out)
    }

    /// Enters a path in the folder it is in, and that one in its own.
    fn add(&mut self, path: &str, folder: bool) {
        if folder {
            self.folders.entry(path.into()).or_default();
        }
        let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
        let known = self.folders.contains_key(above);
        self.folders.entry(above.into()).or_default().inside.insert(name.into(), folder);
        if !known && !above.is_empty() {
            self.add(above, true);
        }
    }

    /// The content of a file, unpacked.
    fn content(&self, e: &Packed) -> io::Result<Vec<u8>> {
        let mut raw = vec![0; e.stored as usize];
        let (f, start) = self.start(e)?;
        read_exact_at(f, start, &mut raw)?;
        if !e.deflated {
            return Ok(raw);
        }
        let mut out = Vec::with_capacity(e.size as usize);
        flate2::read::DeflateDecoder::new(&raw[..]).take(e.size + 1).read_to_end(&mut out)?;
        if out.len() as u64 != e.size {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a packed file is damaged"));
        }
        Ok(out)
    }

    /// Where the bytes of a file start: after a header, whose length only that itself says.
    fn start(&self, e: &Packed) -> io::Result<(&File, u64)> {
        let f = &self.open[e.package].0;
        let mut head = [0; 30];
        read_exact_at(f, e.at, &mut head)?;
        match (u16_at(&head, 26), u16_at(&head, 28), &head[..4]) {
            (Some(name), Some(extra), b"PK\x03\x04") => Ok((f, e.at + 30 + name as u64 + extra as u64)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "a package is damaged")),
        }
    }

    /// The game's words, which may be spread over a package for each language.
    fn words(&self) -> &BTreeMap<String, Arc<Vec<u8>>> {
        self.words.get_or_init(|| {
            let mut all: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
            for e in self.texts.iter().filter(|e| e.size <= MOST) {
                match self.content(e).map_err(anyhow::Error::from).and_then(|table| arsc::read(&table)) {
                    Ok(found) => found.into_iter().for_each(|(language, words)| all.entry(language).or_default().extend(words)),
                    Err(e) => eprintln!("the game's words cannot be read: {e:#}"),
                }
            }
            all.into_iter().map(|(language, words)| (format!("{language}.lproj"), Arc::new(arsc::as_strings_file(&words).into_bytes()))).collect()
        })
    }

    fn find(self: Arc<Self>, path: String) -> io::Result<Found> {
        let what = if let Some(e) = self.files.get(&path) {
            What::File(*e)
        } else if let Some(language) = path.strip_prefix(WORDS).and_then(|p| p.strip_prefix('/')) {
            match language.split_once('/') {
                None if self.words().contains_key(language) => What::Folder(path),
                Some((l, strings::FILE)) if self.words().contains_key(l) => What::Memory(self.words()[l].clone()),
                _ => return Err(io::ErrorKind::NotFound.into()),
            }
        } else if self.folders.contains_key(&path) {
            What::Folder(path)
        } else {
            return Err(io::ErrorKind::NotFound.into());
        };
        Ok(Found { packages: self, what })
    }
}

enum What {
    Folder(String),
    File(Packed),
    /// A file that was unpacked or made.
    Memory(Arc<Vec<u8>>),
}

/// A file or folder of the packed game.
pub struct Found {
    packages: Arc<Packages>,
    what: What,
}

impl Found {
    pub(crate) fn about(&self) -> Metadata {
        // An update of the game brings new packages, so their time stands for that of the files.
        let of = |package: usize| self.packages.open.get(package).and_then(|p| p.1);
        match &self.what {
            What::Folder(_) => Metadata { dir: true, len: 0, modified: of(0) },
            What::File(e) => Metadata { dir: false, len: e.size, modified: of(e.package) },
            What::Memory(b) => Metadata { dir: false, len: b.len() as u64, modified: of(0) },
        }
    }

    pub(crate) fn read(&self) -> io::Result<Vec<u8>> {
        match &self.what {
            What::Folder(_) => Err(io::ErrorKind::IsADirectory.into()),
            What::File(e) => self.packages.content(e),
            What::Memory(b) => Ok(b.to_vec()),
        }
    }

    /// Ready for [`Found::read_at`]: a compressed file cannot be read in parts.
    pub(crate) fn ready(mut self) -> io::Result<Self> {
        match &self.what {
            What::Folder(_) => return Err(io::ErrorKind::IsADirectory.into()),
            What::File(e) if e.deflated => self.what = What::Memory(self.packages.content(e)?.into()),
            // From here on this is where the bytes start.
            What::File(e) => self.what = What::File(Packed { at: self.packages.start(e)?.1, ..*e }),
            What::Memory(_) => {}
        }
        Ok(self)
    }

    pub(crate) fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.about().len.saturating_sub(at);
        let n = left.min(buf.len() as u64) as usize;
        match &self.what {
            _ if n == 0 => Ok(0),
            What::Folder(_) => Err(io::ErrorKind::IsADirectory.into()),
            What::File(e) => read_at(&self.packages.open[e.package].0, e.at + at, &mut buf[..n]),
            What::Memory(b) => {
                buf[..n].copy_from_slice(&b[at as usize..at as usize + n]);
                Ok(n)
            }
        }
    }

    pub(crate) fn inside(&self) -> io::Result<Vec<(String, Metadata)>> {
        let What::Folder(path) = &self.what else { return Err(io::ErrorKind::NotADirectory.into()) };
        let names: Vec<String> = if path == WORDS {
            self.packages.words().keys().cloned().collect()
        } else if path.starts_with(WORDS) {
            vec![strings::FILE.into()]
        } else {
            self.packages.folders[path].inside.keys().cloned().collect()
        };
        let about = |name: String| {
            let path = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
            Ok((name, self.packages.clone().find(path)?.about()))
        };
        names.into_iter().map(about).collect()
    }
}

/// What a path below [`ROOT`] leads to. `None` for all other paths.
pub(crate) fn find(path: &Path) -> Option<io::Result<Found>> {
    let below = path.strip_prefix(ROOT).ok()?;
    let mut names = Vec::new();
    for c in below.components() {
        match c {
            Component::Normal(n) => names.push(n.to_str()?),
            Component::ParentDir => {
                names.pop();
            }
            _ => {}
        }
    }
    let mounted = MOUNTED.read().unwrap_or_else(|e| e.into_inner()).clone();
    Some(mounted.ok_or(io::ErrorKind::NotFound.into()).and_then(|m| m.find(names.join("/"))))
}

/// Shows the game in these packages below [`ROOT`], which is also the answer.
pub fn mount(packages: &[PathBuf]) -> Result<PathBuf> {
    let mut mounted = MOUNTED.write().unwrap_or_else(|e| e.into_inner());
    if mounted.as_ref().is_none_or(|m| m.paths != packages) {
        *mounted = Some(Arc::new(Packages::open(packages)?));
    }
    Ok(ROOT.into())
}

/// The packages in a folder, for trying the Android version on a computer.
pub fn packages_in(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let mut found: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e == "apk")).collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    use std::io::Write;

    /// A zip file; every second entry is deflated.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (i, (name, data)) in files.iter().enumerate() {
            let packed = if i % 2 == 1 {
                let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
                z.write_all(data).unwrap();
                z.finish().unwrap()
            } else {
                data.to_vec()
            };
            let method = if i % 2 == 1 { 8u16 } else { 0 };
            let at = out.len() as u32;
            let mut middle = method.to_le_bytes().to_vec();
            middle.extend([0; 8]);
            middle.extend((packed.len() as u32).to_le_bytes());
            middle.extend((data.len() as u32).to_le_bytes());
            middle.extend((name.len() as u16).to_le_bytes());
            // Android aligns files with padding here, which the list at the end does not have.
            out.extend(b"PK\x03\x04\x14\0\0\0");
            out.extend(&middle);
            out.extend(3u16.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend([0; 3]);
            out.extend(&packed);
            list.extend(b"PK\x01\x02\x14\0\x14\0\0\0");
            list.extend(&middle);
            list.extend([0; 12]);
            list.extend(at.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let start = out.len() as u32;
        out.extend(&list);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([(files.len() as u16).to_le_bytes(); 2].concat());
        out.extend((list.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn an_installed_game_reads_like_the_pcs() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/apk");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let level: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let words = arsc::tests::table(&[b"\0\0\0\0", b"de\0\0"], 1100);
        let all = [
            ("base.apk", zip(&[("classes.dex", b"program"), ("resources.arsc", &words), ("assets/fonts/a.data", b"font")])),
            ("split_config.arm64_v8a.apk", zip(&[("lib/arm64-v8a/libfmod.so", b"sounds"), ("lib/arm64-v8a/libBootloader.so", b"program")])),
            (
                "split_initial.apk",
                zip(&[
                    ("assets/Data/Resources/MeshDefs.lua", b"-- meshes"),
                    ("assets/Data/Resources/Packed.lua", b"-- packed"),
                    ("assets/Data/../../../out.txt", b"no"),
                    ("assets/Data/Shaders/Bin/a.spv", b"shader"),
                ]),
            ),
            ("split_dawn.apk", zip(&[("assets/Data/Levels/Dawn/Objects.level.bin", &level), ("assets/Data/Levels/Dusk/Objects.level.bin", &level)])),
        ];
        for (name, bytes) in &all {
            std::fs::write(base.join(name), bytes).unwrap();
        }
        let paths = packages_in(&base);
        assert_eq!(paths.len(), 4);
        assert!(Packages::open(&paths[..1]).is_err(), "no levels to be had");
        // Not `mount`: other tests may have the real game there.
        let p = Arc::new(Packages::open(&paths).unwrap());
        let find = |path: &str| p.clone().find(path.into());
        let names = |path: &str| find(path).unwrap().inside().unwrap().into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names(""), ["data", "libfmod.so"]);
        assert_eq!(names("data"), ["Strings", "assets"]);
        assert_eq!(names("data/assets").len(), ASSET_MARKERS.len());
        assert_eq!(names("data/assets/initial/Data"), ["Resources"], "no shaders and nothing that leads out");
        assert_eq!(names("data/assets/dawn/Data/Levels"), ["Dawn", "Dusk"]);
        assert_eq!(names("data/Strings"), ["Base.lproj", "de.lproj"]);
        assert_eq!(find("data/assets/initial/Data/Resources/Packed.lua").unwrap().read().unwrap(), b"-- packed");
        assert_eq!(find("libfmod.so").unwrap().read().unwrap(), b"sounds");
        for missing in ["data/x", "data/Strings/fr.lproj", "data/Strings/de.lproj/x", "libfmod.so/x"] {
            assert!(find(missing).is_err(), "{missing}");
        }
        let de = String::from_utf8(find("data/Strings/de.lproj/Localizable.strings").unwrap().read().unwrap()).unwrap();
        assert!(strings::parse_table(&de)["text_9"].starts_with("9 de\n"));
        // Whole and in parts, stored and compressed.
        for l in ["Dawn", "Dusk"] {
            let of = || find(&format!("data/assets/dawn/Data/Levels/{l}/Objects.level.bin")).unwrap();
            assert_eq!(of().read().unwrap(), level);
            let mut f = files::File::Packed(of().ready().unwrap(), 0);
            assert_eq!(f.metadata().unwrap().len(), level.len() as u64);
            let mut some = [0; 100];
            f.seek(SeekFrom::Start(500_000)).unwrap();
            f.read_exact(&mut some).unwrap();
            assert_eq!(some, level[500_000..500_100]);
            f.seek(SeekFrom::End(-10)).unwrap();
            assert_eq!(f.read(&mut some).unwrap(), 10);
            assert_eq!(f.read(&mut some).unwrap(), 0);
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn damaged_packages_never_panic() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/apk-bad");
        std::fs::create_dir_all(&base).unwrap();
        let good = zip(&[("assets/Data/Resources/MeshDefs.lua", b"m"), ("assets/Data/Levels/A/Objects.level.bin", &[1; 40])]);
        let path = base.join("base.apk");
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            for bytes in [&bad[..], &good[..i]] {
                std::fs::write(&path, bytes).unwrap();
                if let Ok(p) = Packages::open(std::slice::from_ref(&path)) {
                    let p = Arc::new(p);
                    for f in p.files.keys() {
                        let _ = p.clone().find(f.clone()).unwrap().read();
                        let _ = p.clone().find(f.clone()).unwrap().ready().map(|f| f.read_at(1, &mut [0; 9]));
                    }
                }
            }
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}

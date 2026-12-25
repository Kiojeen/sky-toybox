//! The game's Android version, as it is installed: one package with the program and one for each
//! part of the game's files (`split_initial.apk`, `split_dawn.apk`, ...). Each is a zip file that
//! any app may read, and in each the files lie under `assets/Data/` as in the PC game's
//! `data/assets/<part>/Data/`. [`Packages::unpack`] puts them there, so that everything else reads
//! one kind of install.
//!
//! Three things differ: textures are packed another way ([`super::etc`]), the game's words are in
//! Android's own table ([`crate::world::arsc`]), and the tables of the sound library are in
//! `libfmod.so`.

use super::install::ASSET_MARKERS;
use crate::world::{arsc, strings};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Which version of the game a copy was made from.
const NOTE: &str = "from-android.txt";
/// No table of texts or list of files is nearly this large.
const MOST: u64 = 256 << 20;

/// One file inside a zip file.
struct Entry {
    name: String,
    deflated: bool,
    stored: u64,
    size: u64,
    /// Where its own header starts.
    at: u64,
}

struct Item {
    package: usize,
    entry: Entry,
    to: PathBuf,
}

/// What there is to take from the installed game.
pub struct Packages {
    paths: Vec<PathBuf>,
    files: Vec<Item>,
    texts: Vec<(usize, Entry)>,
    /// Bytes to write.
    pub size: u64,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// The list at the end of a zip file.
fn entries(f: &mut File) -> Result<Vec<Entry>> {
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
        let read = || -> Option<(Entry, usize)> {
            let [name, extra, comment] = [28, 30, 32].map(|o| u16_at(&list, p + o));
            let (name, more) = (name? as usize, extra? as usize + comment? as usize);
            let [stored, size, at] = [20, 24, 42].map(|o| u32_at(&list, p + o));
            let method = u16_at(&list, p + 10)?;
            let entry = Entry {
                name: String::from_utf8_lossy(list.get(p + 46..p + 46 + name)?).into_owned(),
                deflated: method == 8,
                stored: stored? as u64,
                size: size? as u64,
                at: at? as u64,
            };
            // Packing methods other than these two do not occur in Android packages.
            (method == 0 || method == 8).then_some((entry, 46 + name + more))
        };
        let (entry, step) = read().context("the zip file's list of files is damaged")?;
        out.push(entry);
        p += step;
    }
    Ok(out)
}

/// The content of `e`, unpacked.
fn open<'a>(f: &'a mut File, e: &Entry) -> Result<Box<dyn Read + 'a>> {
    f.seek(SeekFrom::Start(e.at))?;
    let mut head = [0; 30];
    f.read_exact(&mut head)?;
    let (Some(name), Some(extra), b"PK\x03\x04") = (u16_at(&head, 26), u16_at(&head, 28), &head[..4]) else {
        bail!("{} is damaged", e.name);
    };
    f.seek(SeekFrom::Current(name as i64 + extra as i64))?;
    let packed = f.take(e.stored);
    Ok(if e.deflated { Box::new(flate2::read::DeflateDecoder::new(packed)) } else { Box::new(packed) })
}

/// The folder of `data/assets` that a package's files belong in. Those of a package that is not
/// split are all in one.
fn part(package: &Path) -> &str {
    let name = package.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    let name = name.strip_prefix("split_").and_then(|n| n.split('.').next()).unwrap_or_default();
    if ASSET_MARKERS.contains(&name) { name } else { "initial" }
}

/// Where a file of a package goes, if the app has any use for it.
fn place(package: &Path, name: &str) -> Option<PathBuf> {
    if name.starts_with("lib/") && name.ends_with("/libfmod.so") {
        return Some("libfmod.so".into());
    }
    let path = name.strip_prefix("assets/")?;
    // The game's shaders are compiled for its own renderer.
    if !path.starts_with("Data/") || path.starts_with("Data/Shaders/") || path.ends_with('/') {
        return None;
    }
    let inside = path.split('/').all(|c| !matches!(c, "" | "." | "..") && !c.contains(['\\', ':']));
    inside.then(|| Path::new("data/assets").join(part(package)).join(path))
}

impl Packages {
    /// Looks through the installed packages.
    pub fn open(paths: &[PathBuf]) -> Result<Self> {
        let mut out = Packages { paths: paths.to_vec(), files: Vec::new(), texts: Vec::new(), size: 0 };
        for (package, path) in paths.iter().enumerate() {
            let read = || entries(&mut File::open(path)?);
            for entry in read().with_context(|| format!("reading {}", path.display()))? {
                if entry.name == "resources.arsc" {
                    out.texts.push((package, entry));
                } else if let Some(to) = place(path, &entry.name) {
                    out.size += entry.size;
                    out.files.push(Item { package, entry, to });
                }
            }
        }
        let has = |end: &str| out.files.iter().any(|f| f.entry.name.ends_with(end));
        if !has("Data/Resources/MeshDefs.lua") || !has("/Objects.level.bin") {
            bail!("Android keeps the files of this Sky where other apps cannot read them. Bring the PC version's over instead.");
        }
        Ok(out)
    }

    /// Writes the game to `to` as the PC version has it. What is there already from the same
    /// `version` stays, and anything else in that folder is deleted. `step` gets the bytes done and stops it by returning false; then the answer is false.
    pub fn unpack(&self, to: &Path, version: &str, step: &mut dyn FnMut(u64) -> bool) -> Result<bool> {
        let mut packages = self.paths.iter().map(File::open).collect::<std::io::Result<Vec<_>>>()?;
        if to.exists() && version_of(to).as_deref() != Some(version) {
            std::fs::remove_dir_all(to)?;
        }
        std::fs::create_dir_all(to)?;
        std::fs::write(to.join(NOTE), version)?;
        for part in ASSET_MARKERS {
            std::fs::create_dir_all(to.join("data/assets").join(part))?;
        }
        let (mut done, mut some) = (0, vec![0; 1 << 18]);
        for f in &self.files {
            let whole = to.join(&f.to);
            if std::fs::metadata(&whole).is_ok_and(|m| m.is_file() && m.len() == f.entry.size) {
                done += f.entry.size;
                if !step(done) {
                    return Ok(false);
                }
                continue;
            }
            std::fs::create_dir_all(whole.parent().unwrap_or(to))?;
            // Under another name until it is whole, so that a broken-off file is not taken for it.
            let part = PathBuf::from(format!("{}.part", whole.display()));
            let mut out = File::create(&part)?;
            let (mut from, mut got) = (open(&mut packages[f.package], &f.entry)?, 0);
            loop {
                let n = from.read(&mut some)?;
                if n == 0 {
                    break;
                }
                got += n as u64;
                if got > f.entry.size {
                    break;
                }
                out.write_all(&some[..n])?;
                if !step(done + got) {
                    return Ok(false);
                }
            }
            if got != f.entry.size {
                bail!("{} is damaged", f.entry.name);
            }
            drop(out);
            std::fs::rename(&part, &whole)?;
            done += got;
        }
        self.write_texts(&mut packages, &to.join("data/Strings"))?;
        Ok(true)
    }

    /// The game's words, which may be spread over a package for each language.
    fn write_texts(&self, packages: &mut [File], to: &Path) -> Result<()> {
        let mut all: std::collections::BTreeMap<String, HashMap<String, String>> = Default::default();
        for (package, entry) in &self.texts {
            if entry.size > MOST {
                bail!("the game's words are damaged");
            }
            let mut table = Vec::with_capacity(entry.size as usize);
            open(&mut packages[*package], entry)?.take(entry.size).read_to_end(&mut table)?;
            for (language, words) in arsc::read(&table)? {
                all.entry(language).or_default().extend(words);
            }
        }
        for (language, words) in all {
            let dir = to.join(format!("{language}.lproj"));
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(strings::FILE), arsc::as_strings_file(&words))?;
        }
        Ok(())
    }
}

/// The version of the game that the copy at `root` was unpacked from, if it came from Android.
pub fn version_of(root: &Path) -> Option<String> {
    std::fs::read_to_string(root.join(NOTE)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn an_installed_game_becomes_one_like_the_pcs() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/apk");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let level = vec![7u8; 700_000];
        let words = arsc::tests::table(&[b"\0\0\0\0", b"de\0\0"], 1100);
        let packages: Vec<PathBuf> = [
            ("base.apk", zip(&[("classes.dex", b"program"), ("resources.arsc", &words), ("assets/fonts/a.data", b"font")])),
            ("split_config.arm64_v8a.apk", zip(&[("lib/arm64-v8a/libfmod.so", b"sounds"), ("lib/arm64-v8a/libBootloader.so", b"program")])),
            (
                "split_initial.apk",
                zip(&[
                    ("assets/Data/Resources/MeshDefs.lua", b"-- meshes"),
                    ("assets/Data/Shaders/Bin/a.spv", b"shader"),
                    ("assets/Data/../../../out.txt", b"no"),
                    ("assets/Data/Images/Bin/ETC2/A.ktx", b"picture"),
                ]),
            ),
            ("split_dawn.apk", zip(&[("assets/Data/Levels/Dawn/a.bin", b"x"), ("assets/Data/Levels/Dawn/Objects.level.bin", &level)])),
        ]
        .into_iter()
        .map(|(name, bytes)| {
            std::fs::write(base.join(name), bytes).unwrap();
            base.join(name)
        })
        .collect();

        assert!(Packages::open(&packages[..3]).is_err(), "no levels to be had");
        let p = Packages::open(&packages).unwrap();
        let to = base.join("Sky");
        let mut calls = 0;
        let stopped = p.unpack(&to, "0.1", &mut |_| {
            calls += 1;
            calls < 3
        });
        assert!(!stopped.unwrap());
        let half = to.join("data/assets/initial/Data/Resources/MeshDefs.lua");
        std::fs::write(&half, "== meshes").unwrap();
        let mut last = 0;
        assert!(p.unpack(&to, "0.1", &mut |done| { last = done; true }).unwrap());
        assert_eq!(last, p.size);
        assert_eq!(version_of(&to).as_deref(), Some("0.1"));
        assert_eq!(std::fs::read(&half).unwrap(), b"== meshes", "whole files stay");
        assert!(p.unpack(&to, "0.2", &mut |_| true).unwrap());
        assert_eq!(std::fs::read(&half).unwrap(), b"-- meshes", "but not those of another version");
        assert!(super::super::install::looks_like_sky_assets(&to));
        assert_eq!(std::fs::read(to.join("data/assets/dawn/Data/Levels/Dawn/Objects.level.bin")).unwrap(), level);
        assert_eq!(std::fs::read(to.join("data/assets/initial/Data/Images/Bin/ETC2/A.ktx")).unwrap(), b"picture");
        assert_eq!(std::fs::read(to.join("libfmod.so")).unwrap(), b"sounds");
        assert!(!base.join("out.txt").exists() && !to.join("data/assets/initial/Data/Shaders").exists());
        assert_eq!(strings::languages(&to), ["Base", "de"]);
        let words = strings::Strings::load(&to, "de").unwrap();
        assert!(words.get("text_9").unwrap().starts_with("9 de\n"));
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
                    let _ = p.unpack(&base.join("Sky"), "", &mut |_| true);
                }
                let _ = std::fs::remove_dir_all(base.join("Sky"));
            }
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// The whole way with a real one: `SKY_APKS` is a folder with the packages of the Android
    /// version. What comes out stays in `target/tests/android-sky`, for `SKY_PATH`.
    #[test]
    #[ignore = "needs the packages of the Android version"]
    fn the_real_game_unpacks() {
        let Some(dir) = std::env::var_os("SKY_APKS") else { return };
        let files = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path());
        let packages: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| e == "apk")).collect();
        let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/android-sky");
        let _ = std::fs::remove_dir_all(&to);
        let p = Packages::open(&packages).unwrap();
        let start = std::time::Instant::now();
        assert!(p.unpack(&to, "test", &mut |_| true).unwrap());
        let words = strings::languages(&to);
        eprintln!("{} files, {:.2} GB in {:.1} s; words in {words:?}", p.files.len(), p.size as f64 / 1e9, start.elapsed().as_secs_f32());
        assert!(words.len() > 10);
        assert!(super::super::install::GameInstall::open(&to).unwrap().levels.len() > 100);
    }
}

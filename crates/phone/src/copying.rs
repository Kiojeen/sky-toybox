//! Copies the game's files out of a folder or a zip file, on systems where the app may read what
//! the user chose as files. On Android `Fetch.java` does the same.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Gets the bytes done and to do, and stops the copying by returning false.
pub type Step<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

/// Why it ended early.
#[derive(Debug, PartialEq)]
pub enum End {
    Stopped,
    Failed(String),
}

impl From<io::Error> for End {
    fn from(e: io::Error) -> Self {
        End::Failed(e.to_string())
    }
}

fn failed<T>(why: &str) -> Result<T, End> {
    Err(End::Failed(why.into()))
}

/// Programs and logs of the PC version are of no use here. The sound library is: the tables that
/// most of the recordings are packed with are in it.
fn wanted(path: &str) -> bool {
    let p = path.to_lowercase();
    let name = p.rsplit('/').next().unwrap_or_default();
    if name.starts_with("fmod") && name.ends_with(".dll") && !name.contains("studio") {
        return true;
    }
    let useless = [".exe", ".dll", ".lib", ".res", ".log", ".pdb", ".spv"].iter().any(|e| p.ends_with(e));
    !useless && !p.contains("crash_reports/") && !p.starts_with("__macosx/")
}

/// Where a file goes; never outside the folder, whatever its name says.
fn place(to: &Path, path: &str) -> Result<PathBuf, End> {
    let path = Path::new(path);
    if path.as_os_str().is_empty() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return failed("A file in there has a path that leads out of it");
    }
    Ok(to.join(path))
}

fn room(need: u64, free: Option<u64>) -> Result<(), End> {
    match free {
        Some(free) if free < need => {
            Err(End::Failed(format!("There is not enough room: the game takes {:.1} GB and {:.1} GB are free", need as f64 / 1e9, free as f64 / 1e9)))
        }
        _ => Ok(()),
    }
}

struct Count<'a> {
    step: Step<'a>,
    done: u64,
    all: u64,
    told: Option<Instant>,
}

impl Count<'_> {
    fn more(&mut self, n: u64) -> Result<(), End> {
        self.done += n;
        if self.told.is_none_or(|t| t.elapsed() > Duration::from_millis(100)) {
            self.told = Some(Instant::now());
            if !(self.step)(self.done, self.all) {
                return Err(End::Stopped);
            }
        }
        Ok(())
    }
}

/// Writes under another name until the file is whole, so that a broken-off copy is not taken for it.
fn write(to: &Path, fill: impl FnOnce(&mut File) -> Result<(), End>) -> Result<(), End> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    fill(&mut File::create(&part)?)?;
    Ok(std::fs::rename(&part, to)?)
}

fn has(to: &Path, size: u64) -> bool {
    to.metadata().is_ok_and(|m| m.is_file() && m.len() == size)
}

/// iCloud leaves `.name.icloud` where a file is that it has not brought to the device.
fn in_the_cloud(name: &str) -> Option<&str> {
    name.strip_prefix('.')?.strip_suffix(".icloud").filter(|n| !n.is_empty())
}

struct Item {
    from: PathBuf,
    path: String,
    /// Not known of a file that is not on the device yet.
    size: Option<u64>,
}

/// Copies a folder into `to`, leaving out what is there already. `bring` gets a file onto the
/// device that is still in the cloud, and waits for it.
pub fn folder(from: &Path, to: &Path, free: Option<u64>, bring: &dyn Fn(&Path) -> Result<(), String>, step: Step) -> Result<(), End> {
    let mut count = Count { step, done: 0, all: 0, told: None };
    let mut items = Vec::new();
    let mut folders = vec![(from.to_path_buf(), String::new())];
    while let Some((dir, above)) = folders.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            count.more(0)?;
            // The game has no such names.
            let Ok(name) = e.file_name().into_string() else { continue };
            let kind = e.file_type()?;
            if kind.is_dir() {
                folders.push((e.path(), format!("{above}{name}/")));
            } else if kind.is_file() {
                let away = in_the_cloud(&name);
                let name = away.unwrap_or(&name);
                let path = format!("{above}{name}");
                if wanted(&path) {
                    let size = if away.is_some() { None } else { Some(e.metadata()?.len()) };
                    items.push(Item { from: dir.join(name), path, size });
                }
            }
        }
    }
    let need = |i: &Item| i.size.filter(|s| !has(&to.join(&i.path), *s)).unwrap_or(0);
    room(items.iter().map(need).sum(), free)?;
    count.all = items.iter().filter_map(|i| i.size).sum();
    let mut some = vec![0; 1 << 18];
    for i in items {
        let size = match i.size {
            Some(s) => s,
            None => {
                bring(&i.from).map_err(End::Failed)?;
                let size = i.from.metadata()?.len();
                count.all += size;
                size
            }
        };
        let to = place(to, &i.path)?;
        if has(&to, size) {
            count.more(size)?;
            continue;
        }
        let mut file = File::open(&i.from)?;
        write(&to, |out| {
            loop {
                match file.read(&mut some)? {
                    0 => return Ok(()),
                    n => {
                        out.write_all(&some[..n])?;
                        count.more(n as u64)?;
                    }
                }
            }
        })?;
    }
    Ok(())
}

/// One file inside a zip file.
struct Packed {
    path: String,
    deflated: bool,
    stored: u64,
    size: u64,
    crc: u32,
    /// Where its own header starts.
    at: u64,
}

/// The list at the end of a zip file is never nearly this long.
const MOST: u64 = 256 << 20;

fn number<const N: usize>(b: &[u8], at: usize) -> Option<u64> {
    let mut all = [0; 8];
    all[..N].copy_from_slice(b.get(at..at.checked_add(N)?)?);
    Some(u64::from_le_bytes(all))
}

fn some_at(f: &mut File, at: u64, n: u64) -> io::Result<Vec<u8>> {
    f.seek(SeekFrom::Start(at))?;
    let mut out = vec![0; n as usize];
    f.read_exact(&mut out)?;
    Ok(out)
}

/// Where the list is and how long. Zip files over 4 GB keep that in a second record, as the first
/// has no room for such numbers.
fn list_of(f: &mut File, len: u64) -> Option<(u64, u64)> {
    // The end record is 22 bytes and may have up to 64 KiB of comment after it.
    let tail = len.min(22 + 0xffff);
    let end = some_at(f, len - tail, tail).ok()?;
    let at = end.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let (size, start) = (number::<4>(&end, at + 12)?, number::<4>(&end, at + 16)?);
    let big = [number::<2>(&end, at + 10)? == 0xffff, size == 0xffff_ffff, start == 0xffff_ffff].contains(&true);
    // Right before the end record: where the large one is.
    let known = (len - tail + at as u64).checked_sub(20).and_then(|p| some_at(f, p, 20).ok()).filter(|l| big && l.starts_with(b"PK\x06\x07"));
    let Some(place) = known else { return Some((start, size)) };
    let at = number::<8>(&place, 8)?;
    let large = some_at(f, at, 56).ok().filter(|l| l.starts_with(b"PK\x06\x06"))?;
    Some((number::<8>(&large, 48)?, number::<8>(&large, 40)?))
}

fn entry(list: &[u8], p: usize) -> Option<(Packed, usize)> {
    let [name, extra, comment] = [28, 30, 32].map(|o| number::<2>(list, p + o).map(|n| n as usize));
    let (name, extra, comment) = (name?, extra?, comment?);
    let mut sizes = [number::<4>(list, p + 24)?, number::<4>(list, p + 20)?, number::<4>(list, p + 42)?];
    let more = list.get(p + 46 + name..p + 46 + name + extra)?;
    let mut at = 0;
    while let (Some(kind), Some(n)) = (number::<2>(more, at), number::<2>(more, at + 2)) {
        if kind == 1 {
            // Large numbers, in this order, and only those that did not fit in their usual place.
            let mut from = at + 4;
            for s in sizes.iter_mut().filter(|s| **s == 0xffff_ffff) {
                *s = number::<8>(more, from)?;
                from += 8;
            }
        }
        at += 4 + n as usize;
    }
    let [size, stored, start] = sizes;
    let path = String::from_utf8_lossy(list.get(p + 46..p + 46 + name)?).replace('\\', "/");
    let deflated = match number::<2>(list, p + 10)? {
        0 if stored == size => false,
        8 => true,
        _ => return None,
    };
    Some((Packed { path, deflated, stored, size, crc: number::<4>(list, p + 16)? as u32, at: start }, 46 + name + extra + comment))
}

fn entries(f: &mut File) -> Result<Vec<Packed>, End> {
    const DAMAGED: &str = "The zip file is damaged, or packed in a way that is not known here";
    let len = f.metadata()?.len();
    let Some((start, size)) = list_of(f, len) else { return failed("This is not a zip file, or it did not arrive whole") };
    if size > MOST || start.checked_add(size).is_none_or(|end| end > len) {
        return failed(DAMAGED);
    }
    let list = some_at(f, start, size)?;
    let (mut out, mut p) = (Vec::new(), 0);
    while list.get(p..p + 4) == Some(b"PK\x01\x02") {
        let Some((e, step)) = entry(&list, p) else { return failed(DAMAGED) };
        if e.at.checked_add(e.stored).is_none_or(|end| end > len) {
            return failed(DAMAGED);
        }
        if !e.path.ends_with('/') && wanted(&e.path) {
            out.push(e);
        }
        p += step;
    }
    Ok(out)
}

/// Unpacks a zip file into `to`, leaving out what is there already.
pub fn zip(from: &Path, to: &Path, free: Option<u64>, step: Step) -> Result<(), End> {
    let mut f = File::open(from)?;
    let all = entries(&mut f)?;
    room(all.iter().filter(|e| !has(&to.join(&e.path), e.size)).map(|e| e.size).sum(), free)?;
    let mut count = Count { step, done: 0, all: all.iter().map(|e| e.size).sum(), told: None };
    let mut some = vec![0; 1 << 18];
    for e in all {
        let to = place(to, &e.path)?;
        if has(&to, e.size) {
            count.more(e.size)?;
            continue;
        }
        // Its own header has a name and an extra part as well, and how long only it says.
        let head = some_at(&mut f, e.at, 30)?;
        let (Some(name), Some(extra), true) = (number::<2>(&head, 26), number::<2>(&head, 28), head.starts_with(b"PK\x03\x04")) else {
            return failed("The zip file is damaged");
        };
        f.seek(SeekFrom::Start(e.at + 30 + name + extra))?;
        let raw = BufReader::with_capacity(1 << 18, (&mut f).take(e.stored));
        let mut data: Box<dyn Read> = if e.deflated { Box::new(flate2::bufread::DeflateDecoder::new(raw)) } else { Box::new(raw) };
        write(&to, |out| {
            let mut sum = flate2::Crc::new();
            let mut done = 0;
            loop {
                let n = data.read(&mut some)?;
                done += n as u64;
                if n == 0 || done > e.size {
                    break;
                }
                sum.update(&some[..n]);
                out.write_all(&some[..n])?;
                count.more(n as u64)?;
            }
            if done != e.size || sum.sum() != e.crc { failed(&format!("The zip file is damaged at {}", e.path)) } else { Ok(()) }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room_for(name: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/copying").join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A zip file; every second entry is deflated. `large` writes the numbers the way files over
    /// 4 GB have them.
    fn pack(files: &[(&str, &[u8])], large: bool) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (i, (name, data)) in files.iter().enumerate() {
            let method = (i % 2 * 8) as u16;
            let packed = if method == 8 {
                let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
                z.write_all(data).unwrap();
                z.finish().unwrap()
            } else {
                data.to_vec()
            };
            let mut sum = flate2::Crc::new();
            sum.update(data);
            let at = out.len() as u64;
            let small = |n: u64| if large { u32::MAX } else { n as u32 }.to_le_bytes();
            out.extend(b"PK\x03\x04\x2d\0\0\0");
            out.extend(method.to_le_bytes());
            out.extend([0; 16]);
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(3u16.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend([0; 3]);
            out.extend(&packed);
            list.extend(b"PK\x01\x02\x2d\0\x2d\0\0\0");
            list.extend(method.to_le_bytes());
            list.extend([0; 4]);
            list.extend(sum.sum().to_le_bytes());
            list.extend(small(packed.len() as u64));
            list.extend(small(data.len() as u64));
            list.extend((name.len() as u16).to_le_bytes());
            list.extend(if large { 32u16 } else { 0 }.to_le_bytes());
            list.extend([0; 10]);
            list.extend(small(at));
            list.extend(name.as_bytes());
            if large {
                // Another program's note first.
                list.extend([0x55, 0x54, 0, 0, 1, 0, 24, 0]);
                [data.len() as u64, packed.len() as u64, at].iter().for_each(|n| list.extend(n.to_le_bytes()));
            }
        }
        let (start, size) = (out.len() as u64, list.len() as u64);
        out.extend(&list);
        if large {
            let at = out.len() as u64;
            out.extend(b"PK\x06\x06");
            out.extend([0; 36]);
            out.extend(size.to_le_bytes());
            out.extend(start.to_le_bytes());
            out.extend(b"PK\x06\x07\0\0\0\0");
            out.extend(at.to_le_bytes());
            out.extend([0; 4]);
        }
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([if large { u16::MAX } else { files.len() as u16 }.to_le_bytes(); 2].concat());
        out.extend(if large { u32::MAX } else { size as u32 }.to_le_bytes());
        out.extend(if large { u32::MAX } else { start as u32 }.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    fn all_in(dir: &Path) -> Vec<String> {
        let (mut out, mut todo) = (Vec::new(), vec![dir.to_path_buf()]);
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() { todo.push(e.path()) } else { out.push(e.path().strip_prefix(dir).unwrap().display().to_string()) }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn only_what_is_of_use_is_taken() {
        for yes in ["Sky/data/assets/a.mesh", "Sky/fmod.dll", "Sky/FMOD64.DLL"] {
            assert!(wanted(yes), "{yes}");
        }
        for no in ["Sky/Sky.exe", "Sky/steam_api64.dll", "Sky/fmodstudio.dll", "x/a.SPV", "x/Crash_Reports/a.txt", "__MACOSX/x"] {
            assert!(!wanted(no), "{no}");
        }
    }

    #[test]
    fn a_folder_is_copied_and_gone_on_with() {
        let base = room_for("folder");
        let (from, to) = (base.join("from"), base.join("to"));
        std::fs::create_dir_all(from.join("data/assets")).unwrap();
        std::fs::write(from.join("data/assets/a.mesh"), vec![7; 600_000]).unwrap();
        std::fs::write(from.join("data/assets/.b.mesh.icloud"), b"away").unwrap();
        std::fs::write(from.join("Sky.exe"), b"program").unwrap();
        // Brought to where it belongs, as iCloud does.
        let bring = |p: &Path| std::fs::write(p, b"from the cloud").map_err(|e| e.to_string());
        let full = folder(&from, &to, Some(10), &bring, &mut |_, _| true);
        assert!(matches!(full, Err(End::Failed(e)) if e.contains("not enough room")));
        assert_eq!(folder(&from, &to, None, &bring, &mut |_, _| false), Err(End::Stopped));
        let mut last = (0, 0);
        folder(&from, &to, None, &bring, &mut |a, b| {
            last = (a, b);
            true
        })
        .unwrap();
        assert!(last.0 <= last.1);
        assert_eq!(all_in(&to), ["data/assets/a.mesh", "data/assets/b.mesh"]);
        assert_eq!(std::fs::read(to.join("data/assets/b.mesh")).unwrap(), b"from the cloud");
        // What is there needs no room.
        folder(&from, &to, Some(0), &bring, &mut |_, _| true).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn zip_files_of_any_size_unpack() {
        let level: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let files: [(&str, &[u8]); 5] =
            [("Sky/data/a.level.bin", &level), ("Sky\\data\\b.level.bin", &level), ("Sky/data/", b""), ("Sky/Sky.exe", b"program"), ("Sky/data/empty", b"")];
        for large in [false, true] {
            let base = room_for(if large { "zip-large" } else { "zip" });
            let (from, to) = (base.join("sky.zip"), base.join("to"));
            std::fs::write(&from, pack(&files, large)).unwrap();
            zip(&from, &to, None, &mut |_, _| true).unwrap();
            assert_eq!(all_in(&to), ["Sky/data/a.level.bin", "Sky/data/b.level.bin", "Sky/data/empty"]);
            for f in ["a", "b"] {
                assert!(std::fs::read(to.join(format!("Sky/data/{f}.level.bin"))).unwrap() == level);
            }
            zip(&from, &to, Some(0), &mut |_, _| true).unwrap();
            std::fs::remove_dir_all(&base).unwrap();
        }
    }

    #[test]
    fn a_zip_file_never_leads_out_of_its_folder() {
        let base = room_for("zip-out");
        for name in ["../out.txt", "/out.txt", "a/../../out.txt"] {
            std::fs::write(base.join("x.zip"), pack(&[(name, b"no")], false)).unwrap();
            assert!(zip(&base.join("x.zip"), &base.join("to"), None, &mut |_, _| true).is_err(), "{name}");
        }
        assert_eq!(all_in(&base), ["x.zip"]);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn damaged_zip_files_never_panic() {
        let base = room_for("zip-bad");
        let path = base.join("x.zip");
        for large in [false, true] {
            let good = pack(&[("a", b"some bytes"), ("b", &[1; 40])], large);
            for i in 0..good.len() {
                let mut bad = good.clone();
                bad[i] ^= 0xff;
                for bytes in [&bad[..], &good[..i]] {
                    std::fs::write(&path, bytes).unwrap();
                    let _ = zip(&path, &base.join("to"), None, &mut |_, _| true);
                    let _ = std::fs::remove_dir_all(base.join("to"));
                }
            }
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}

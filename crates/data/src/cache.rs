//! Small tables that take seconds to work out from the game's files, kept on disk.
//!
//! Everything lives in a folder named after the state of the install: when the game updates,
//! the name changes, the tables are worked out again and the old folder is removed. The cache
//! holds names, colours and sizes, and can be deleted at any time.

use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// Raise when the meaning of any cached table changes.
const VERSION: u64 = 2;

#[derive(Clone, Debug)]
pub struct Cache {
    dir: Option<PathBuf>,
}

impl Cache {
    /// The cache for the install at `root`, in `base/<app>/<state>`.
    pub fn open(app: &str, root: &Path) -> Self {
        let Some(base) = crate::paths::cache_base().map(|b| b.join(app)) else {
            return Self { dir: None };
        };
        let dir = base.join(format!("{:016x}", signature(root)));
        // Tables of earlier game versions.
        if let Ok(old) = crate::files::read_dir(&base) {
            for e in old.flatten() {
                let stale = e.path() != dir && e.file_name().to_str().is_some_and(|n| n.len() == 16 && u64::from_str_radix(n, 16).is_ok());
                if stale {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        Self { dir: Some(dir) }
    }

    /// A cache that remembers nothing, for tests and timing.
    pub fn none() -> Self {
        Self { dir: None }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let text = crate::files::read(self.dir.as_ref()?.join(name).with_extension("json")).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// Failing to write only costs time at the next start, so errors are not reported.
    pub fn put<T: Serialize>(&self, name: &str, value: &T) {
        let Some(dir) = &self.dir else { return };
        let path = dir.join(name).with_extension("json");
        let tmp = path.with_extension("tmp");
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(dir)?;
            std::fs::write(&tmp, serde_json::to_vec(value)?)?;
            std::fs::rename(&tmp, &path)
        };
        let _ = write();
    }

    pub fn get_or<T: Serialize + DeserializeOwned>(&self, name: &str, make: impl FnOnce() -> T) -> T {
        self.get(name).unwrap_or_else(|| {
            let v = make();
            self.put(name, &v);
            v
        })
    }
}

/// Changes whenever a game update could have changed a table: sizes and times of the resource
/// lists and of the folders meshes, images and levels sit in.
fn signature(root: &Path) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    h.add(VERSION);
    let assets = crate::game::install::assets_dir(root);
    let mut stamp = |p: &Path| {
        if let Ok(m) = crate::files::metadata(p) {
            h.add(m.len());
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            h.add(t.map_or(0, |t| t.as_nanos() as u64));
        }
    };
    let mut packs: Vec<PathBuf> = crate::files::read_dir(&assets).into_iter().flatten().flatten().map(|e| e.path()).collect();
    packs.sort();
    for pack in packs {
        for sub in ["Data", "Data/Resources", "Data/Meshes", "Data/Images", "Data/Levels"] {
            stamp(&pack.join(sub));
        }
    }
    let res = assets.join("initial/Data/Resources");
    for f in ["OutfitDefs.json", "MeshDefs.lua", "ImageDefs.lua", "UIPackedAtlas.lua", "AnimationList.dat"] {
        stamp(&res.join(f));
    }
    h.0
}

struct Fnv(u64);

impl Fnv {
    fn add(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_until_the_install_changes() {
        let t = std::env::temp_dir().join(format!("toybox-cache-{}", std::process::id()));
        let res = t.join("data/assets/initial/Data/Resources");
        std::fs::create_dir_all(&res).unwrap();
        std::fs::write(res.join("OutfitDefs.json"), "[]").unwrap();
        let a = signature(&t);
        assert_eq!(a, signature(&t));
        std::fs::write(res.join("OutfitDefs.json"), "[1]").unwrap();
        assert_ne!(a, signature(&t));

        let c = Cache { dir: Some(t.join("cache")) };
        assert_eq!(c.get::<Vec<u32>>("x"), None);
        assert_eq!(c.get_or("x", || vec![1u32, 2]), vec![1, 2]);
        assert_eq!(c.get_or("x", || -> Vec<u32> { panic!("cached") }), vec![1, 2]);
        let _ = std::fs::remove_dir_all(&t);
    }
}

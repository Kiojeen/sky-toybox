//! Animations from other programs: glTF (`.glb`, `.gltf`) and motion capture (`.bvh`).

use super::{bvh, gltf, retarget};
use anyhow::{Context, Result, bail};
use data::kid::motion::{Rest, Track};
use glam::{Quat, Vec3};
use std::path::Path;

/// The file extensions [`load_moves`] reads.
pub const MOVES_EXTENSIONS: [&str; 3] = ["glb", "gltf", "bvh"];
/// The largest file that is read, in bytes.
const MAX_FILE: u64 = 256 << 20;

/// One animation from a file, laid on the kid.
#[derive(Clone, Debug)]
pub struct Moves {
    pub name: String,
    pub track: Track,
    /// It was longer than an animation may be.
    pub cut: bool,
}

/// A joint of the file's own skeleton as it rests.
#[derive(Clone, Debug)]
pub(super) struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub place: Vec3,
    pub turn: Quat,
}

/// An animation as the file has it, at [`data::kid::motion::RATE`] frames a second: every
/// joint's turn in the world, and where each is.
#[derive(Clone, Debug, Default)]
pub(super) struct Recorded {
    pub name: String,
    pub turns: Vec<Vec<Quat>>,
    pub places: Vec<Vec<Vec3>>,
    pub cut: bool,
}

/// Reads every animation of a file. Joints are found by the names common programs give them.
pub fn load_moves(path: &Path, rest: &Rest) -> Result<Vec<Moves>> {
    let size = std::fs::metadata(path).with_context(|| format!("open {}", path.display()))?.len();
    if size > MAX_FILE {
        bail!("the file is larger than 256 MB");
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (joints, mut found) = match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "glb" | "gltf" => gltf::recordings(path)?,
        "bvh" => {
            let bytes = std::fs::read(path)?;
            let (joints, r) = bvh::read(&String::from_utf8_lossy(&bytes))?;
            (joints, vec![r])
        }
        _ => bail!("only .glb, .gltf and .bvh files can be read"),
    };
    let only = found.len() == 1;
    for r in &mut found {
        if r.name.trim().is_empty() || only {
            r.name = stem.clone();
        }
    }
    found.into_iter().map(|r| Ok(Moves { track: retarget::lay_on(&joints, &r, rest)?, name: r.name, cut: r.cut })).collect()
}

#[cfg(test)]
mod tests;

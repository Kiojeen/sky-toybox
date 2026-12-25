//! Which of the install's textures a captured one is, and captured ones as they are.

use capture::{ImageInfo, probe};
use data::game::etc::Etc;
use data::game::install::GameInstall;
use data::game::ktx::{Codec, KtxImage, level_size};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Largest side a texture of the game has.
const LARGEST: u32 = 16384;

/// The install's textures by [`probe::name`].
#[derive(Default)]
pub struct Pictures {
    names: HashMap<u64, String>,
}

impl Pictures {
    /// Reads a few hundred bytes of each texture file.
    pub fn read(install: &GameInstall) -> Self {
        let mut files: Vec<(&str, &Path)> = install.images().collect();
        files.sort_unstable();
        let names = data::par::map(&files, |(_, path)| name(path));
        let mut out = Self::default();
        for (n, (name, _)) in names.into_iter().zip(files) {
            // Two files that look the same from afar: the first name stays.
            if let Some(n) = n {
                out.names.entry(n).or_insert_with(|| name.to_owned());
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The file a texture came from; `bytes` are its probe.
    pub fn find(&self, about: &ImageInfo, bytes: &[u8]) -> Option<&str> {
        let part = probe::region(about.size, about.mips);
        self.names.get(&probe::name(about.format, part.size, bytes)).map(String::as_str)
    }
}

/// A Vulkan format laid out like this codec.
fn format(codec: Codec) -> u32 {
    match codec {
        Codec::Bc1 { .. } => 131,
        Codec::Bc2 => 135,
        Codec::Bc3 => 137,
        Codec::Bc4 | Codec::Bc4Snorm => 139,
        Codec::Bc5 | Codec::Bc5Snorm => 141,
        Codec::Bc7 => 145,
        Codec::Etc(Etc::Rgb) => 147,
        Codec::Etc(Etc::Rgba1) => 149,
        Codec::Etc(Etc::Rgba) => 151,
        Codec::Etc(Etc::R) => 153,
        Codec::Etc(Etc::Rg) => 155,
        Codec::Rgba8 => 37,
        Codec::R8 => 9,
    }
}

/// The probe of a KTX file, without reading the rest of it.
fn name(path: &Path) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let mut head = [0u8; 64];
    f.read_exact(&mut head).ok()?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    if &head[1..4] != b"KTX" || word(12) != 0x0403_0201 {
        return None;
    }
    let (codec, _) = Codec::from_gl(word(28))?;
    let size = [word(36).max(1), word(40).max(1)];
    let (layers, faces, mips) = (word(48).max(1), word(52).max(1), word(56).clamp(1, 16));
    if size.iter().any(|s| *s > LARGEST) || layers > 2048 || faces != 1 {
        return None;
    }
    let part = probe::region(size, mips);
    // Each mip follows its length, on multiples of four. All its layers are together, and the
    // first stands for the file.
    let mut at = 64 + u64::from(word(60));
    for m in 0..part.mip {
        let [w, h] = probe::mip_size(size, m);
        at += 4 + (level_size(codec, w, h) * u64::from(layers)).next_multiple_of(4);
    }
    let format = format(codec);
    let (bw, bh, n) = probe::block(format)?;
    let [w, _] = probe::mip_size(size, part.mip);
    let row = u64::from(w.div_ceil(bw)) * u64::from(n);
    let wanted = part.size[0].div_ceil(bw) as usize * n as usize;
    let mut bytes = Vec::with_capacity(wanted * part.size[1].div_ceil(bh) as usize);
    for y in 0..part.size[1].div_ceil(bh) {
        f.seek(SeekFrom::Start(at + 4 + u64::from(part.at[1] / bh + y) * row)).ok()?;
        let from = bytes.len();
        bytes.resize(from + wanted, 0);
        f.read_exact(&mut bytes[from..]).ok()?;
    }
    Some(probe::name(format, part.size, &bytes))
}

/// A captured texture as the app reads its own.
pub fn picture(about: &ImageInfo, first_mip: u32, mips: Vec<Vec<u8>>) -> Option<KtxImage> {
    let (codec, srgb, swap) = match about.format {
        9 => (Codec::R8, false, false),
        37 => (Codec::Rgba8, false, false),
        43 => (Codec::Rgba8, true, false),
        44 => (Codec::Rgba8, false, true),
        50 => (Codec::Rgba8, true, true),
        // A8B8G8R8 in one number is the same four bytes.
        51 => (Codec::Rgba8, false, false),
        57 => (Codec::Rgba8, true, false),
        131 => (Codec::Bc1 { alpha: false }, false, false),
        132 => (Codec::Bc1 { alpha: false }, true, false),
        133 => (Codec::Bc1 { alpha: true }, false, false),
        134 => (Codec::Bc1 { alpha: true }, true, false),
        135 => (Codec::Bc2, false, false),
        136 => (Codec::Bc2, true, false),
        137 => (Codec::Bc3, false, false),
        138 => (Codec::Bc3, true, false),
        139 => (Codec::Bc4, false, false),
        140 => (Codec::Bc4Snorm, false, false),
        141 => (Codec::Bc5, false, false),
        142 => (Codec::Bc5Snorm, false, false),
        145 => (Codec::Bc7, false, false),
        146 => (Codec::Bc7, true, false),
        _ => return None,
    };
    let [width, height] = probe::mip_size(about.size, first_mip);
    let mut levels: Vec<Vec<u8>> = Vec::with_capacity(mips.len());
    for (m, mut bytes) in (0u32..).zip(mips) {
        let [w, h] = probe::mip_size([width, height], m);
        if bytes.len() as u64 != level_size(codec, w, h) {
            break;
        }
        if swap {
            bytes.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        }
        levels.push(bytes);
    }
    (!levels.is_empty()).then_some(KtxImage { width, height, codec, srgb, levels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swapped_channels_are_put_right_and_odd_sizes_refused() {
        let about = ImageInfo { image: 1, format: 50, size: [4, 2], mips: 2, readable: true };
        let p = picture(&about, 1, vec![vec![3, 2, 1, 4, 7, 6, 5, 8]]).unwrap();
        assert_eq!((p.width, p.height, p.srgb), (2, 1, true));
        assert_eq!(p.levels, [[1, 2, 3, 4, 5, 6, 7, 8]]);
        assert!(picture(&about, 0, vec![vec![0; 8]]).is_none());
        assert!(picture(&ImageInfo { format: 126, ..about }, 0, vec![vec![0; 32]]).is_none());
    }

    /// The few bytes read from a file are those a program that loaded the file would give.
    #[test]
    fn every_texture_of_the_install_is_found_by_its_probe() {
        let Some(root) = data::testing::game_root("every_texture_of_the_install_is_found_by_its_probe") else { return };
        let install = GameInstall::open(&root).unwrap();
        let start = std::time::Instant::now();
        let all = Pictures::read(&install);
        println!("{} textures, {} of them look different, in {:?}", install.images().count(), all.len(), start.elapsed());
        let (mut other, mut lost) = (0, Vec::new());
        let mut files: Vec<_> = install.images().collect();
        files.sort_unstable();
        for (name, path) in files {
            let Ok(k) = data::game::ktx::load(path) else { continue };
            // As it is, and as if the game had left out the largest mip.
            for skip in 0..=usize::from(k.levels.len() > 5) {
                let [w, h] = probe::mip_size([k.width, k.height], skip as u32);
                let about = ImageInfo { image: 1, format: format(k.codec), size: [w, h], mips: (k.levels.len() - skip) as u32, readable: true };
                let part = probe::region(about.size, about.mips);
                let mip = &k.levels[part.mip as usize + skip];
                let (bw, bh, n) = probe::block(about.format).unwrap();
                let [mw, _] = probe::mip_size(about.size, part.mip);
                let row = (mw.div_ceil(bw) * n) as usize;
                let bytes: Vec<u8> = (0..part.size[1].div_ceil(bh))
                    .flat_map(|y| {
                        let at = (part.at[1] / bh + y) as usize * row;
                        mip[at..at + (part.size[0].div_ceil(bw) * n) as usize].iter().copied()
                    })
                    .collect();
                match all.find(&about, &bytes) {
                    Some(found) => other += usize::from(found != name),
                    None => lost.push(format!("{name} ({}x{}, {} mips, {:?}, {skip} left out)", k.width, k.height, k.levels.len(), k.codec)),
                }
            }
        }
        assert!(lost.is_empty(), "{} are not found: {lost:#?}", lost.len());
        println!("{other} are taken for one that looks the same");
    }
}

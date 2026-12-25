//! ETC2 and EAC blocks, the packed textures of the game's Android version.

use anyhow::{Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Etc {
    Rgb,
    /// With one bit of alpha.
    Rgba1,
    Rgba,
    /// One channel.
    R,
    Rg,
}

impl Etc {
    /// The kind and sRGB flag for a GL internal format.
    pub fn from_gl(internal: u32) -> Option<(Etc, bool)> {
        Some(match internal {
            0x9270 => (Etc::R, false),
            0x9272 => (Etc::Rg, false),
            0x9274 => (Etc::Rgb, false),
            0x9275 => (Etc::Rgb, true),
            0x9276 => (Etc::Rgba1, false),
            0x9277 => (Etc::Rgba1, true),
            0x9278 => (Etc::Rgba, false),
            0x9279 => (Etc::Rgba, true),
            _ => return None,
        })
    }

    pub fn block_bytes(self) -> usize {
        match self {
            Etc::Rgb | Etc::Rgba1 | Etc::R => 8,
            Etc::Rgba | Etc::Rg => 16,
        }
    }

    pub fn wgpu(self, srgb: bool) -> wgpu::TextureFormat {
        use wgpu::TextureFormat as F;
        match (self, srgb) {
            (Etc::R, _) => F::EacR11Unorm,
            (Etc::Rg, _) => F::EacRg11Unorm,
            (Etc::Rgb, false) => F::Etc2Rgb8Unorm,
            (Etc::Rgb, true) => F::Etc2Rgb8UnormSrgb,
            (Etc::Rgba1, false) => F::Etc2Rgb8A1Unorm,
            (Etc::Rgba1, true) => F::Etc2Rgb8A1UnormSrgb,
            (Etc::Rgba, false) => F::Etc2Rgba8Unorm,
            (Etc::Rgba, true) => F::Etc2Rgba8UnormSrgb,
        }
    }

    /// Decodes a `w` x `h` surface into `out`, RGBA8. One channel gives `(r, 0, 0, 255)`, two
    /// `(r, g, 0, 255)`, as BC4 and BC5 do.
    pub fn decode_rgba8(self, src: &[u8], w: usize, h: usize, out: &mut [u8]) -> Result<()> {
        let size = self.block_bytes();
        let across = w.div_ceil(4);
        if across.checked_mul(h.div_ceil(4)).and_then(|n| n.checked_mul(size)).is_none_or(|n| src.len() < n) || out.len() < w * h * 4 {
            bail!("ETC2 data too short for {w}x{h}");
        }
        // The decoder works in words of B, G, R, A.
        let decode: fn(&[u8], &mut [u32]) = match self {
            Etc::Rgb => texture2ddecoder::decode_etc2_rgb_block,
            Etc::Rgba1 => texture2ddecoder::decode_etc2_rgba1_block,
            Etc::Rgba => texture2ddecoder::decode_etc2_rgba8_block,
            Etc::R => texture2ddecoder::decode_eacr_block,
            Etc::Rg => texture2ddecoder::decode_eacrg_block,
        };
        let opaque = !matches!(self, Etc::Rgba | Etc::Rgba1);
        for (i, block) in src.chunks_exact(size).take(across * h.div_ceil(4)).enumerate() {
            let mut px = [0u32; 16];
            decode(block, &mut px);
            let (bx, by) = (i % across * 4, i / across * 4);
            for y in 0..4.min(h - by) {
                for x in 0..4.min(w - bx) {
                    let [b, g, r, a] = px[y * 4 + x].to_le_bytes();
                    let o = ((by + y) * w + bx + x) * 4;
                    out[o..o + 4].copy_from_slice(&match self {
                        Etc::R => [r, 0, 0, 255],
                        Etc::Rg => [r, g, 0, 255],
                        _ => [r, g, b, if opaque { 255 } else { a }],
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ETC1 individual-mode block of one grey: 4 bits a channel, table 0, every index 0 (+2).
    fn flat(v: u8) -> [u8; 8] {
        let c = (v >> 4) * 0x11;
        [c, c, c, 0, 0, 0, 0, 0]
    }

    #[test]
    fn blocks_land_in_their_place_at_odd_sizes() {
        for (w, h) in [(8usize, 8usize), (6, 5), (4, 4), (2, 2), (1, 9)] {
            let across = w.div_ceil(4);
            let src: Vec<u8> = (0..across * h.div_ceil(4)).flat_map(|b| flat(b as u8 * 32)).collect();
            let mut out = vec![0; w * h * 4];
            Etc::Rgb.decode_rgba8(&src, w, h, &mut out).unwrap();
            for y in 0..h {
                for x in 0..w {
                    let want = (y / 4 * across + x / 4) as u8 * 2 * 17 + 2;
                    let px = &out[(y * w + x) * 4..][..4];
                    assert_eq!(px, [want, want, want, 255], "{w}x{h} at {x},{y}");
                }
            }
            assert!(Etc::Rgba.decode_rgba8(&src, w, h, &mut out).is_err(), "half the data");
        }
    }

    #[test]
    fn one_channel_is_red_alone() {
        // EAC: base 128, multiplier 0, any table: the base itself.
        let mut out = vec![0; 64];
        Etc::R.decode_rgba8(&[128, 0, 0, 0, 0, 0, 0, 0], 4, 4, &mut out).unwrap();
        assert!(out.chunks(4).all(|p| p[0].abs_diff(128) <= 1 && p[1..] == [0, 0, 255]), "{out:?}");
    }

    /// The PC's and Android's textures of one name show the same picture. Needs both: the PC game,
    /// and what `apk::tests::the_real_game_unpacks` leaves behind.
    #[test]
    #[ignore = "needs the PC and the Android version"]
    fn both_versions_show_the_same_pictures() {
        use crate::game::{install::GameInstall, ktx};
        let Some(pc) = crate::testing::game_root("both_versions") else { return };
        let android = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/android-sky");
        let (pc, android) = (GameInstall::open(&pc).unwrap(), GameInstall::open(&android).unwrap());
        // The atlases have their sprites in another order in each version of the game.
        let names: Vec<_> = android.images().filter(|(n, _)| !n.starts_with("UIPackedAtlas")).map(|(n, p)| (n.to_owned(), p.to_owned())).collect();
        let all = crate::par::map(&names, |(name, path)| {
            let a = ktx::load(path).unwrap_or_else(|e| panic!("{e:#}"));
            let b = ktx::load(pc.image_path(name)?).unwrap();
            let same = |a: &ktx::KtxImage, b: &ktx::KtxImage| (a.width, a.height, a.srgb) == (b.width, b.height, b.srgb);
            if !same(&a, &b) {
                return Some((name.clone(), a.codec, b.codec, None));
            }
            let (x, y) = (ktx::decode_rgba(&a).unwrap(), ktx::decode_rgba(&b).unwrap());
            // Colour under nothing is never seen: compare it with the alpha in.
            let seen = |p: &[u8], c: usize| if c < 3 { p[c] as i64 * p[3] as i64 / 255 } else { p[3] as i64 };
            let off: u64 = x.chunks(4).zip(y.chunks(4)).flat_map(|(p, q)| (0..4).map(move |c| (seen(p, c) - seen(q, c)).unsigned_abs())).sum();
            Some((name.clone(), a.codec, b.codec, Some(off as f32 / x.len() as f32)))
        });
        let mut all: Vec<_> = all.into_iter().flatten().collect();
        all.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap());
        for a in all.iter().take(12).chain(all.iter().filter(|a| a.3.is_none())) {
            eprintln!("{a:?}");
        }
        let far = all.iter().filter(|a| a.3.is_some_and(|d| d > 8.0)).count();
        eprintln!("{} compared, {far} differ by more than 8 of 255", all.len());
        assert!(all.len() > 600 && far < 15);
    }
}

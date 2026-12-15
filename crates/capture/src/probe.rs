//! A few texels that stand for a whole texture. The layer copies only these at first; the app
//! takes the same ones from the files it can read, and so finds out which file a texture came
//! from without copying it.

/// Width, height and bytes of the blocks of a Vulkan format; `None` for formats we do not read.
pub fn block(format: u32) -> Option<(u32, u32, u32)> {
    Some(match format {
        // R8
        9..=15 => (1, 1, 1),
        // R8G8
        16..=22 => (1, 1, 2),
        // R8G8B8A8, B8G8R8A8, A8B8G8R8, the 10-bit ones
        37..=69 => (1, 1, 4),
        // R16
        70..=76 => (1, 1, 2),
        // R16G16
        77..=83 => (1, 1, 4),
        // R16G16B16A16
        91..=97 => (1, 1, 8),
        // R32
        98..=100 => (1, 1, 4),
        // R32G32
        101..=103 => (1, 1, 8),
        // R32G32B32A32
        107..=109 => (1, 1, 16),
        // B10G11R11, E5B9G9R9
        122 | 123 => (1, 1, 4),
        // BC1, with and without alpha
        131..=134 => (4, 4, 8),
        // BC2, BC3
        135..=138 => (4, 4, 16),
        // BC4
        139 | 140 => (4, 4, 8),
        // BC5, BC6H, BC7
        141..=146 => (4, 4, 16),
        _ => return None,
    })
}

/// Bytes of a `w` by `h` picture.
pub fn bytes(format: u32, w: u32, h: u32) -> Option<u64> {
    let (bw, bh, n) = block(format)?;
    Some(u64::from(w.max(1).div_ceil(bw)) * u64::from(h.max(1).div_ceil(bh)) * u64::from(n))
}

pub fn mip_size(size: [u32; 2], mip: u32) -> [u32; 2] {
    size.map(|s| s.checked_shr(mip).unwrap_or(0).max(1))
}

/// The part of a texture to compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub mip: u32,
    pub at: [u32; 2],
    pub size: [u32; 2],
}

/// Longest side of the mip that stands for the texture: small enough to cost nothing, large
/// enough that two textures rarely agree.
const SIDE: u32 = 16;
/// Width of the strip taken from a texture that has no such mip.
const STRIP: u32 = 256;

/// The first mip that fits [`SIDE`]; without one, a strip across the middle of the smallest mip.
/// A texture loaded without its largest mips gives the same part as one with all of them.
pub fn region(size: [u32; 2], mips: u32) -> Region {
    let mips = mips.max(1);
    let small = (0..mips).find(|&m| mip_size(size, m).into_iter().max().unwrap_or(1) <= SIDE);
    if let Some(mip) = small {
        return Region { mip, at: [0, 0], size: mip_size(size, mip) };
    }
    let mip = mips - 1;
    let [w, h] = mip_size(size, mip);
    // On a multiple of 4, where every format's blocks start.
    let y = (h / 2) & !3;
    Region { mip, at: [0, y], size: [w.min(STRIP), (h - y).min(4)] }
}

/// The number a probe is compared by. `size` is the region's.
pub fn name(format: u32, size: [u32; 2], bytes: &[u8]) -> u64 {
    // The same data can be read as colour or as plain numbers, so only its layout counts.
    let (w, h, n) = block(format).unwrap_or_default();
    let seed = [w, h, n, size[0], size[1]].iter().fold(0xcbf2_9ce4_8422_2325u64, |a, v| (a ^ u64::from(*v)).wrapping_mul(0x0000_0100_0000_01b3));
    bytes.iter().fold(seed, |a, b| (a ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BC7: u32 = 145;

    #[test]
    fn the_same_part_whatever_mips_are_loaded() {
        assert_eq!(region([2048, 1024], 12), Region { mip: 7, at: [0, 0], size: [16, 8] });
        assert_eq!(region([512, 256], 10), Region { mip: 5, at: [0, 0], size: [16, 8] });
        assert_eq!(bytes(BC7, 16, 8), Some(128));
    }

    #[test]
    fn a_texture_without_small_mips_gives_a_strip() {
        let r = region([1000, 600], 1);
        assert_eq!(r, Region { mip: 0, at: [0, 300], size: [256, 4] });
        assert!(region([40, 7], 1).size[1] <= 4);
        assert_eq!(region([8, 8], 1).size, [8, 8]);
    }

    #[test]
    fn colour_or_not_makes_no_difference() {
        assert_eq!(name(145, [16, 16], &[1, 2]), name(146, [16, 16], &[1, 2]));
        assert_ne!(name(145, [16, 16], &[1, 2]), name(145, [16, 16], &[2, 1]));
    }
}

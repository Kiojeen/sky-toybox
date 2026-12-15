//! Sky's audio: FMOD Studio banks.
//!
//! The game keeps its sound in about two hundred `.bank` files under
//! `data/assets/<pack>/Data/Audio/Fmod/<platform>/`. Each bank comes in up to three
//! parts that share a name: `Music_Rain.bank` (events, timelines, instruments),
//! `Music_Rain.assets.bank` (sounds loaded into memory) and
//! `Music_Rain.streams.bank` (sounds streamed from disk). Every part is a RIFF
//! container (`RIFF....FEV `); the samples sit in an `FSB5` sound bank inside a
//! `SND ` chunk.
//!
//! * [`riff`]: the RIFF chunk tree, read from headers only.
//! * [`fev`]: one bank file: where its FSB5 is, its waveform table and the
//!   event/instrument objects used to name sounds.
//! * [`fsb5`]: the FSB5 header: subsounds, codec, loop points, names.
//! * [`fadpcm`], [`decode`]: decoders to `f32` PCM (FADPCM, PCM, and Vorbis
//!   with the `vorbis` feature).
//! * [`vorbis`]: the Vorbis setup headers FSB5 leaves out, read from the
//!   game's own `fmod.dll`, and the Vorbis decoder.
//! * [`wav`]: WAV writing (16-bit or float, optional loop points) and reading.
//! * [`strings`]: GUIDs and the `*.strings.bank` event path listing.
//! * [`patch`]: an instrument's event as something to play: which sound each pitch takes, how
//!   loud, how far it is bent, how it starts and ends.
//! * [`index`]: finding the banks of an install and indexing every sound.
//!
//! Every parser is bounds-checked and never panics on bad input.

pub mod decode;
pub mod fadpcm;
pub mod fev;
pub mod fsb5;
pub mod index;
pub mod patch;
pub mod riff;
pub mod strings;
pub mod vorbis;
pub mod wav;

pub use decode::Pcm;
pub use fsb5::{Codec, Subsound};
pub use index::{AudioIndex, BankFile, BankGroup, BankPart, Category, SoundEntry};
pub use patch::Patch;
pub use strings::Guid;

/// Bounds-checked little-endian reads.
pub(crate) mod le {
    pub fn u16(d: &[u8], o: usize) -> Option<u16> {
        Some(u16::from_le_bytes(d.get(o..o.checked_add(2)?)?.try_into().ok()?))
    }
    pub fn i16(d: &[u8], o: usize) -> Option<i16> {
        u16(d, o).map(|v| v as i16)
    }
    pub fn u32(d: &[u8], o: usize) -> Option<u32> {
        Some(u32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?))
    }
    pub fn u64(d: &[u8], o: usize) -> Option<u64> {
        Some(u64::from_le_bytes(d.get(o..o.checked_add(8)?)?.try_into().ok()?))
    }
}

/// CRC-32 (IEEE, as zlib), used to verify Vorbis setup headers.
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    let mut c = !0u32;
    for &b in data {
        c = table[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc32_matches_zlib() {
        assert_eq!(super::crc32(b""), 0);
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn le_reads_are_bounded() {
        let d = [1u8, 2, 3];
        assert_eq!(super::le::u16(&d, 1), Some(0x0302));
        assert_eq!(super::le::u16(&d, 2), None);
        assert_eq!(super::le::u32(&d, 0), None);
        assert_eq!(super::le::u64(&d, usize::MAX), None);
    }
}

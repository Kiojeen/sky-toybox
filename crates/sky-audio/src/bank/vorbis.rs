//! Vorbis in FSB5 (codec 15).
//!
//! FSB5 strips the three Vorbis header packets. Identification and comment
//! headers are trivial to rebuild (FMOD always uses 256/2048-sample blocks), but
//! the setup header (codebooks, floors, residues) depends on the encoder
//! settings; FSB5 only stores its CRC-32 in the subsound's extra chunk `0x0B`.
//! FMOD's runtime carries every setup header it can produce in a table of
//! `{pointer, size, crc32}` entries, so [`VorbisSetups`] reads them from the
//! game's own `fmod.dll` and verifies each one against its CRC. Nothing from
//! FMOD is bundled here.
//!
//! Audio packets are stored back to back, each prefixed with a 16-bit size.
//! Decoding them needs the `vorbis` feature (the pure-Rust `lewton` decoder).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{crc32, le};

/// Largest plausible setup header.
const MAX_SETUP: u32 = 64 << 10;
const SETUP_MAGIC: &[u8; 7] = b"\x05vorbis";

/// Vorbis setup headers by CRC-32, as FSB5 subsounds refer to them.
#[derive(Clone, Debug, Default)]
pub struct VorbisSetups {
    headers: HashMap<u32, Vec<u8>>,
    /// Libraries the headers came from.
    pub sources: Vec<PathBuf>,
}

impl VorbisSetups {
    pub fn len(&self) -> usize {
        self.headers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.headers.is_empty()
    }

    pub fn get(&self, crc: u32) -> Option<&[u8]> {
        self.headers.get(&crc).map(Vec::as_slice)
    }

    pub fn insert(&mut self, header: Vec<u8>) -> u32 {
        let crc = crc32(&header);
        self.headers.insert(crc, header);
        crc
    }

    /// Looks for FMOD's runtime next to the game (`fmod.dll`, `fmodL.dll` in the
    /// install folder) given its `data/assets` folder or the install folder, and
    /// reads the setup headers from every one found.
    pub fn find_for_install(dir: &Path) -> Self {
        let mut out = Self::default();
        let mut dirs = vec![dir.to_path_buf()];
        let mut d = dir;
        for _ in 0..3 {
            match d.parent() {
                Some(p) => {
                    dirs.push(p.to_path_buf());
                    d = p;
                }
                None => break,
            }
        }
        for dir in dirs {
            for name in ["fmod.dll", "fmodL.dll", "fmod64.dll"] {
                let path = dir.join(name);
                if out.sources.contains(&path) {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(&path) {
                    let before = out.len();
                    out.add_from_library(&bytes);
                    if out.len() > before {
                        out.sources.push(path);
                    }
                }
            }
        }
        out
    }

    /// Adds every verified setup header found in a Windows PE library.
    /// Returns how many were added.
    pub fn add_from_library(&mut self, pe: &[u8]) -> usize {
        let Some(image) = PeImage::parse(pe) else {
            return 0;
        };
        // Virtual addresses of every "\x05vorbis" in the file.
        let mut magic_at: HashMap<u64, usize> = HashMap::new();
        let mut i = 0;
        while let Some(p) = find(&pe[i..], SETUP_MAGIC) {
            let off = i + p;
            if let Some(va) = image.va_of(off) {
                magic_at.insert(va, off);
            }
            i = off + 1;
        }
        if magic_at.is_empty() {
            return 0;
        }
        let before = self.len();
        // Table entries: {pointer, u32 size, u32 crc}, pointer 8 bytes (PE32+) or 4.
        let ptr_size = if image.is_64 { 8 } else { 4 };
        let mut o = 0;
        while o + ptr_size + 8 <= pe.len() {
            let ptr = if image.is_64 { le::u64(pe, o) } else { le::u32(pe, o).map(u64::from) };
            if let Some(ptr) = ptr
                && let Some(&file_off) = magic_at.get(&ptr)
                && let (Some(size), Some(crc)) = (le::u32(pe, o + ptr_size), le::u32(pe, o + ptr_size + 4))
                && (16..=MAX_SETUP).contains(&size)
                && let Some(blob) = pe.get(file_off..file_off + size as usize)
                && crc32(blob) == crc
            {
                self.headers.entry(crc).or_insert_with(|| blob.to_vec());
            }
            o += 4;
        }
        self.len() - before
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

struct PeImage {
    is_64: bool,
    image_base: u64,
    /// (virtual address, virtual size, raw offset, raw size)
    sections: Vec<(u64, u64, u64, u64)>,
}

impl PeImage {
    fn parse(d: &[u8]) -> Option<Self> {
        if d.get(0..2)? != b"MZ" {
            return None;
        }
        let pe = le::u32(d, 0x3C)? as usize;
        if d.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let nsec = le::u16(d, pe + 6)? as usize;
        let opt_size = le::u16(d, pe + 20)? as usize;
        let opt = pe + 24;
        let (is_64, image_base) = match le::u16(d, opt)? {
            0x20B => (true, le::u64(d, opt + 24)?),
            0x10B => (false, u64::from(le::u32(d, opt + 28)?)),
            _ => return None,
        };
        let mut sections = Vec::new();
        for i in 0..nsec.min(96) {
            let s = opt + opt_size + i * 40;
            sections.push((
                u64::from(le::u32(d, s + 12)?),
                u64::from(le::u32(d, s + 8)?),
                u64::from(le::u32(d, s + 20)?),
                u64::from(le::u32(d, s + 16)?),
            ));
        }
        Some(Self { is_64, image_base, sections })
    }

    /// Virtual address of a file offset.
    fn va_of(&self, off: usize) -> Option<u64> {
        let off = off as u64;
        self.sections
            .iter()
            .find(|&&(_, _, raw, raw_size)| off >= raw && off < raw + raw_size)
            .map(|&(va, _, raw, _)| self.image_base + va + (off - raw))
    }
}

/// The identification header FMOD leaves out (always 256/2048-sample blocks).
pub fn identification_header(channels: u8, sample_rate: u32) -> Vec<u8> {
    let mut h = b"\x01vorbis".to_vec();
    h.extend_from_slice(&0u32.to_le_bytes());
    h.push(channels);
    h.extend_from_slice(&sample_rate.to_le_bytes());
    h.extend_from_slice(&[0; 12]); // bitrates
    h.push((11 << 4) | 8);
    h.push(1);
    h
}

/// Splits FSB Vorbis data into packets (16-bit size prefixes; 0 or 0xFFFF ends).
pub fn packets(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        let size = le::u16(data, pos)? as usize;
        if size == 0 || size == 0xFFFF {
            return None;
        }
        let p = data.get(pos + 2..pos + 2 + size)?;
        pos += 2 + size;
        Some(p)
    })
}

/// Decodes a Vorbis subsound to interleaved `f32`, at most `samples` frames.
#[cfg(feature = "vorbis")]
pub fn decode(data: &[u8], channels: u16, sample_rate: u32, samples: u32, setup: &[u8]) -> anyhow::Result<Vec<f32>> {
    use anyhow::{Context, bail};
    use lewton::audio::{PreviousWindowRight, read_audio_packet_generic};
    use lewton::samples::InterleavedSamples;

    let ch = u8::try_from(channels).ok().filter(|&c| c > 0).context("bad channel count")?;
    let run = || -> anyhow::Result<Vec<f32>> {
        let ident = lewton::header::read_header_ident(&identification_header(ch, sample_rate))
            .map_err(|e| anyhow::anyhow!("identification header: {e:?}"))?;
        let setup = lewton::header::read_header_setup(setup, ch, (ident.blocksize_0, ident.blocksize_1))
            .map_err(|e| anyhow::anyhow!("setup header: {e:?}"))?;
        let want = samples as usize * usize::from(ch);
        let mut out = Vec::with_capacity(want.min(64 << 20));
        let mut pwr = PreviousWindowRight::new();
        let mut errors = 0;
        for packet in packets(data) {
            match read_audio_packet_generic::<InterleavedSamples<f32>>(&ident, &setup, packet, &mut pwr) {
                Ok(s) => out.extend_from_slice(&s.samples),
                Err(_) => {
                    errors += 1;
                    if errors > 8 {
                        bail!("too many corrupt Vorbis packets");
                    }
                }
            }
            if out.len() >= want {
                break;
            }
        }
        out.truncate(want);
        Ok(out)
    };
    // lewton is careful, but a decoder bug on odd data must not take the app down.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| bail!("the Vorbis decoder failed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal PE32+ image with one section holding a fake setup header and a
    /// `{ptr, size, crc}` table entry pointing at it.
    fn fake_pe(header: &[u8], good_crc: bool) -> Vec<u8> {
        let mut d = vec![0u8; 0x400];
        d[0..2].copy_from_slice(b"MZ");
        d[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        d[0x80..0x84].copy_from_slice(b"PE\0\0");
        d[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // one section
        d[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes()); // optional header size
        let opt = 0x98;
        d[opt..opt + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        d[opt + 24..opt + 32].copy_from_slice(&0x1_8000_0000u64.to_le_bytes());
        let sec = opt + 0xF0;
        d[sec..sec + 6].copy_from_slice(b".rdata");
        d[sec + 8..sec + 12].copy_from_slice(&0x1000u32.to_le_bytes()); // virtual size
        d[sec + 12..sec + 16].copy_from_slice(&0x2000u32.to_le_bytes()); // virtual address
        d[sec + 16..sec + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // raw size
        d[sec + 20..sec + 24].copy_from_slice(&0x400u32.to_le_bytes()); // raw offset
        d.resize(0x1400, 0);
        let blob_off = 0x500;
        d[blob_off..blob_off + header.len()].copy_from_slice(header);
        let va = 0x1_8000_0000u64 + 0x2000 + (blob_off as u64 - 0x400);
        let entry = 0x900;
        d[entry..entry + 8].copy_from_slice(&va.to_le_bytes());
        d[entry + 8..entry + 12].copy_from_slice(&(header.len() as u32).to_le_bytes());
        let crc = if good_crc { crc32(header) } else { crc32(header) ^ 1 };
        d[entry + 12..entry + 16].copy_from_slice(&crc.to_le_bytes());
        d
    }

    #[test]
    fn reads_verified_setup_headers_from_a_library() {
        let mut header = b"\x05vorbis".to_vec();
        header.extend((0..200u32).map(|i| (i * 7) as u8));
        let mut s = VorbisSetups::default();
        assert_eq!(s.add_from_library(&fake_pe(&header, true)), 1);
        assert_eq!(s.get(crc32(&header)), Some(header.as_slice()));
        let mut bad = VorbisSetups::default();
        assert_eq!(bad.add_from_library(&fake_pe(&header, false)), 0);
        assert_eq!(VorbisSetups::default().add_from_library(b"MZ not really"), 0);
        assert_eq!(VorbisSetups::default().add_from_library(&[]), 0);
    }

    #[test]
    fn packet_split_stops_at_end_markers() {
        let data = [2, 0, 9, 9, 1, 0, 7, 0, 0, 5];
        let p: Vec<&[u8]> = packets(&data).collect();
        assert_eq!(p, vec![&[9u8, 9][..], &[7u8][..]]);
        assert_eq!(packets(&[5, 0, 1]).count(), 0);
        assert_eq!(identification_header(2, 48000).len(), 30);
    }
}

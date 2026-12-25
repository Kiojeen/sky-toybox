//! One FMOD Studio bank file (`RIFF....FEV `).
//!
//! What matters for browsing sounds:
//!
//! * `SND ` chunks hold an FSB5 sound bank, after zero padding that aligns it
//!   to 32 bytes in the file. The FSB5 is located through the chunk tree, never
//!   by scanning for its magic (sample data may contain the bytes `FSB5`).
//! * `LIST WAVS` / `WAV ` chunks map a waveform GUID to a subsound index.
//! * Event, timeline and instrument lists (`EVNT`, `TMLN`, `WAIT`, `MUIT`,
//!   `SPIT`, `EVIT`) start with their own GUID and refer to other objects by
//!   GUID. Following those references from an event reaches the waveforms it
//!   plays; see [`super::index`].

use anyhow::{Context, Result, bail};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::fsb5::{self, Fsb5};
use super::riff::{self, Chunk};
use super::strings::Guid;
use super::le;

/// List forms that make up the event → waveform graph.
pub const OBJECT_LISTS: [&[u8; 4]; 7] = [b"EVNT", b"TMLN", b"PMLO", b"WAIT", b"MUIT", b"SPIT", b"EVIT"];
/// Bank metadata larger than this is not read for names.
const MAX_META_BYTES: u64 = 64 << 20;
/// Padding allowed before the FSB5 inside a `SND ` chunk.
const MAX_SND_PADDING: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub struct FsbInFile {
    /// Absolute file offset of the `FSB5` magic.
    pub offset: u64,
    pub fsb: Fsb5,
}

impl FsbInFile {
    /// Absolute file offset and size of a subsound's data.
    pub fn data_range(&self, sub: &fsb5::Subsound) -> (u64, u64) {
        (self.offset + self.fsb.data_start + sub.data_offset, sub.data_size)
    }
}

/// A `WAV ` entry: which subsound plays for a waveform GUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaveformRef {
    pub guid: Guid,
    /// Index of the FSB5 in this file. Many stream banks hold two: one FADPCM, one Vorbis.
    pub fsb: u32,
    pub subsound: u32,
}

/// An event, timeline or instrument: its GUID and the rest of its bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct FevObject {
    pub kind: [u8; 4],
    pub guid: Guid,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FevFile {
    pub fsbs: Vec<FsbInFile>,
    pub waveforms: Vec<WaveformRef>,
    pub objects: Vec<FevObject>,
    /// Problems that didn't stop the rest of the file from loading.
    pub warnings: Vec<String>,
}

impl FevFile {
    pub fn open(path: &Path) -> Result<Self> {
        let f = data::files::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::read(&mut BufReader::with_capacity(16 << 10, f))
    }

    pub fn read<R: Read + Seek>(r: &mut R) -> Result<Self> {
        let root = riff::read_tree(r, Some(b"FEV "))?;
        let mut out = Self::default();
        for snd in root.find_all(b"SND ") {
            match read_fsb(r, snd) {
                Ok(f) => out.fsbs.push(f),
                Err(e) => out.warnings.push(format!("SND at {}: {e:#}", snd.offset)),
            }
        }
        // Metadata: everything except the sound data, read in one go per list.
        for list in root.children.iter().filter(|c| c.is_list() && c.size <= MAX_META_BYTES) {
            let bytes = match riff::read_payload(r, list, MAX_META_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    out.warnings.push(format!("reading {:?}: {e:#}", String::from_utf8_lossy(&list.kind())));
                    continue;
                }
            };
            collect_meta(list, list.offset, &bytes, &mut out);
        }
        Ok(out)
    }
}

fn slice<'a>(bytes: &'a [u8], base: u64, c: &Chunk) -> &'a [u8] {
    let start = c.offset.saturating_sub(base) as usize;
    let end = (start as u64 + c.size).min(bytes.len() as u64) as usize;
    bytes.get(start..end).unwrap_or(&[])
}

fn collect_meta(c: &Chunk, base: u64, bytes: &[u8], out: &mut FevFile) {
    if let Some(form) = c.form
        && OBJECT_LISTS.contains(&&form)
    {
        let leaves = c.leaves();
        let Some(first) = leaves.first() else { return };
        let head = slice(bytes, base, first);
        let Some(guid) = Guid::from_slice(head) else { return };
        let mut body = head[16..].to_vec();
        for l in &leaves[1..] {
            body.extend_from_slice(slice(bytes, base, l));
        }
        out.objects.push(FevObject { kind: form, guid, body });
        return;
    }
    if &c.id == b"WAV " && !c.is_list() {
        let p = slice(bytes, base, c);
        if let (Some(guid), Some(fsb), Some(subsound)) = (Guid::from_slice(p), le::u32(p, 18), le::u32(p, 22)) {
            out.waveforms.push(WaveformRef { guid, fsb, subsound });
        }
        return;
    }
    for child in &c.children {
        collect_meta(child, base, bytes, out);
    }
}

fn read_fsb<R: Read + Seek>(r: &mut R, snd: &Chunk) -> Result<FsbInFile> {
    let mut head = vec![0u8; (snd.size as usize).min(MAX_SND_PADDING + fsb5::HEADER_V0)];
    r.seek(SeekFrom::Start(snd.offset))?;
    r.read_exact(&mut head)?;
    let pad = head.iter().position(|&b| b != 0).context("empty SND chunk")?;
    if pad > MAX_SND_PADDING || head.get(pad..pad + 4) != Some(b"FSB5") {
        bail!("SND chunk does not start with an FSB5 sound bank");
    }
    let offset = snd.offset + pad as u64;
    let avail = snd.size - pad as u64;
    let mut prefix = vec![0u8; (avail as usize).min(fsb5::HEADER_V0)];
    r.seek(SeekFrom::Start(offset))?;
    r.read_exact(&mut prefix)?;
    let need = fsb5::header_len(&prefix)?;
    if need > avail {
        bail!("FSB5 tables run past the SND chunk");
    }
    let mut tables = vec![0u8; need as usize];
    r.seek(SeekFrom::Start(offset))?;
    r.read_exact(&mut tables)?;
    let mut fsb = fsb5::parse(&tables)?;
    // Sound data may not run past the chunk.
    let room = avail - fsb.data_start;
    if fsb.data_size > room {
        fsb.data_size = room;
        for s in &mut fsb.subsounds {
            s.data_size = s.data_size.min(room.saturating_sub(s.data_offset));
        }
    }
    Ok(FsbInFile { offset, fsb })
}

/// Reads `size` bytes at `offset` of a file.
pub fn read_range(path: &Path, offset: u64, size: u64) -> Result<Vec<u8>> {
    let mut f = data::files::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let len = f.metadata()?.len();
    if offset.checked_add(size).is_none_or(|end| end > len) {
        bail!("sound data runs past the end of {}", path.display());
    }
    let mut buf = vec![0u8; usize::try_from(size)?];
    f.seek(SeekFrom::Start(offset))?;
    f.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::bank::fsb5::build_test_fsb;
    use crate::bank::riff::tests::{chunk, list};
    use std::io::Cursor;

    /// A bank file with a decoy "FSB5" in metadata, one WAV entry, one event
    /// object and a padded SND chunk holding `fsb`.
    pub fn bank(fsb: &[u8], wav_guid: Guid, event: Option<(Guid, Vec<u8>)>) -> Vec<u8> {
        let mut wav = wav_guid.0.to_vec();
        wav.extend_from_slice(&12u16.to_le_bytes()); // size of what follows
        wav.extend_from_slice(&0u32.to_le_bytes()); // the first FSB5
        wav.extend_from_slice(&1u32.to_le_bytes()); // subsound 1
        wav.extend_from_slice(&2u32.to_le_bytes()); // streamed
        let mut proj = vec![
            chunk(b"BNKI", b"FSB5 decoy inside metadata!!"),
            list(b"LIST", b"WAVS", &[chunk(b"LCNT", &1u32.to_le_bytes()), chunk(b"WAV ", &wav)]),
        ];
        if let Some((g, body)) = event {
            let mut evtb = g.0.to_vec();
            evtb.extend_from_slice(&body);
            proj.push(list(b"LIST", b"EVTS", &[list(b"LIST", b"EVNT", &[chunk(b"EVTB", &evtb)])]));
        }
        let mut head = list(b"RIFF", b"FEV ", &[chunk(b"FMT ", &[0; 8]), list(b"LIST", b"PROJ", &proj)]);
        // SND payload: zero padding up to a 32-byte boundary, then the FSB5.
        let payload_at = head.len() + 8;
        let pad = (32 - payload_at % 32) % 32;
        let mut snd = vec![0u8; pad];
        snd.extend_from_slice(fsb);
        head.extend_from_slice(&chunk(b"SND ", &snd));
        let size = (head.len() - 8) as u32;
        head[4..8].copy_from_slice(&size.to_le_bytes());
        head
    }

    #[test]
    fn finds_fsb_waveforms_and_objects_through_the_chunk_tree() {
        let fsb = build_test_fsb(2, &[("a", 8000, 1, 4, None, vec![1; 8]), ("b", 8000, 1, 4, None, vec![2; 8])]);
        let wav = Guid([7; 16]);
        let ev = Guid([9; 16]);
        let file = bank(&fsb, wav, Some((ev, vec![1, 2, 3])));
        let f = FevFile::read(&mut Cursor::new(&file)).unwrap();
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        assert_eq!(f.fsbs.len(), 1);
        assert_eq!(f.fsbs[0].offset % 32, 0);
        let sub = &f.fsbs[0].fsb.subsounds[1];
        let (off, size) = f.fsbs[0].data_range(sub);
        assert_eq!(&file[off as usize..(off + size) as usize][..8], &[2; 8]);
        assert_eq!(f.waveforms, vec![WaveformRef { guid: wav, fsb: 0, subsound: 1 }]);
        assert_eq!(f.objects.len(), 1);
        assert_eq!((f.objects[0].kind, f.objects[0].guid, f.objects[0].body.as_slice()), (*b"EVNT", ev, &[1u8, 2, 3][..]));
    }

    #[test]
    fn a_waveform_says_which_fsb_it_is_in() {
        let fsb = build_test_fsb(2, &[("a", 8000, 1, 4, None, vec![1; 8])]);
        let wav = Guid([7; 16]);
        let mut file = bank(&fsb, wav, None);
        let at = file.windows(16).position(|w| w == wav.0).unwrap();
        file[at + 18] = 1;
        let f = FevFile::read(&mut Cursor::new(&file)).unwrap();
        assert_eq!(f.waveforms, vec![WaveformRef { guid: wav, fsb: 1, subsound: 1 }]);
    }

    #[test]
    fn corrupt_banks_do_not_panic() {
        let fsb = build_test_fsb(16, &[("a", 8000, 1, 256, None, vec![1; 0x8c])]);
        let file = bank(&fsb, Guid([1; 16]), Some((Guid([2; 16]), vec![0; 40])));
        let mut seed = 99u32;
        for n in 0..1500 {
            let mut d = file.clone();
            for _ in 0..1 + n % 4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (seed as usize >> 4) % d.len();
                d[i] = (seed >> 24) as u8;
            }
            if n % 50 == 0 {
                d.truncate((seed as usize >> 8) % d.len());
            }
            let _ = FevFile::read(&mut Cursor::new(&d));
        }
        // A SND chunk with junk instead of FSB5 is a warning, not a crash.
        let junk = list(b"RIFF", b"FEV ", &[chunk(b"SND ", b"\0\0\0\0NOPE but FSB5 later")]);
        let f = FevFile::read(&mut Cursor::new(&junk)).unwrap();
        assert!(f.fsbs.is_empty());
        assert_eq!(f.warnings.len(), 1);
    }
}

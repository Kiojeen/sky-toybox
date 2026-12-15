//! RIFF chunk trees as FMOD Studio writes them.
//!
//! Only chunk headers are read, so walking a 500 MB stream bank costs a few
//! hundred small reads. Odd-sized chunks are padded to an even offset, as in
//! every RIFF file. A chunk that claims more bytes than its parent holds is cut
//! at the parent's end and ends the walk of that parent.

use anyhow::{Result, bail};
use std::io::{Read, Seek, SeekFrom};

/// Deepest nesting followed.
pub const MAX_DEPTH: usize = 24;
/// Most chunks read from one file.
pub const MAX_CHUNKS: usize = 4_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// Four-character id: `RIFF`, `LIST`, `SND `, ...
    pub id: [u8; 4],
    /// Form type of `RIFF`/`LIST` chunks (`FEV `, `PROJ`, `EVNT`, ...).
    pub form: Option<[u8; 4]>,
    /// Absolute offset of the payload: after the 8-byte header, and for lists
    /// after the form type too.
    pub offset: u64,
    /// Payload size in bytes (for lists, without the form type).
    pub size: u64,
    pub children: Vec<Chunk>,
}

impl Chunk {
    pub fn is_list(&self) -> bool {
        self.form.is_some()
    }

    /// The id or, for lists, the form type: what the chunk holds.
    pub fn kind(&self) -> [u8; 4] {
        self.form.unwrap_or(self.id)
    }

    pub fn end(&self) -> u64 {
        self.offset + self.size
    }

    /// Depth-first visit of this chunk and everything below it.
    pub fn visit<'a>(&'a self, f: &mut impl FnMut(&'a Chunk)) {
        f(self);
        for c in &self.children {
            c.visit(f);
        }
    }

    /// Every chunk below this one (any depth) with the given id or form type.
    pub fn find_all(&self, kind: &[u8; 4]) -> Vec<&Chunk> {
        let mut out = Vec::new();
        self.visit(&mut |c| {
            if &c.kind() == kind {
                out.push(c);
            }
        });
        out
    }

    /// Leaf (non-list) chunks below this one, in file order.
    pub fn leaves(&self) -> Vec<&Chunk> {
        let mut out = Vec::new();
        self.visit(&mut |c| {
            if !c.is_list() {
                out.push(c);
            }
        });
        out
    }
}

/// Reads the chunk tree of a RIFF file. `expect_form` (e.g. `b"FEV "`) is checked
/// when given.
pub fn read_tree<R: Read + Seek>(r: &mut R, expect_form: Option<&[u8; 4]>) -> Result<Chunk> {
    let len = r.seek(SeekFrom::End(0))?;
    let mut head = [0u8; 12];
    r.seek(SeekFrom::Start(0))?;
    if len < 12 || r.read_exact(&mut head).is_err() {
        bail!("too short for a RIFF file");
    }
    if &head[0..4] != b"RIFF" {
        bail!("not a RIFF file");
    }
    let form: [u8; 4] = head[8..12].try_into()?;
    if let Some(want) = expect_form
        && &form != want
    {
        bail!("RIFF form is {:?}, expected {:?}", String::from_utf8_lossy(&form), String::from_utf8_lossy(want));
    }
    let declared = u64::from(u32::from_le_bytes(head[4..8].try_into()?));
    // The size counts the form type; files cut short keep what they have.
    let size = declared.saturating_sub(4).min(len - 12);
    let mut root = Chunk { id: *b"RIFF", form: Some(form), offset: 12, size, children: Vec::new() };
    let mut count = 0;
    read_children(r, &mut root, 1, &mut count)?;
    Ok(root)
}

fn read_children<R: Read + Seek>(r: &mut R, parent: &mut Chunk, depth: usize, count: &mut usize) -> Result<()> {
    let end = parent.end();
    let mut pos = parent.offset;
    while pos + 8 <= end {
        *count += 1;
        if *count > MAX_CHUNKS {
            bail!("too many chunks");
        }
        let mut head = [0u8; 8];
        r.seek(SeekFrom::Start(pos))?;
        r.read_exact(&mut head)?;
        let id: [u8; 4] = head[0..4].try_into()?;
        let size = u64::from(u32::from_le_bytes(head[4..8].try_into()?));
        let avail = end - (pos + 8);
        let truncated = size > avail;
        let size = size.min(avail);
        let mut chunk = if (&id == b"LIST" || &id == b"RIFF") && size >= 4 {
            let mut form = [0u8; 4];
            r.read_exact(&mut form)?;
            Chunk { id, form: Some(form), offset: pos + 12, size: size - 4, children: Vec::new() }
        } else {
            Chunk { id, form: None, offset: pos + 8, size, children: Vec::new() }
        };
        if chunk.is_list() && depth < MAX_DEPTH {
            read_children(r, &mut chunk, depth + 1, count)?;
        }
        parent.children.push(chunk);
        if truncated {
            break;
        }
        pos += 8 + size + (size & 1);
    }
    Ok(())
}

/// Reads a chunk's payload, up to `limit` bytes.
pub fn read_payload<R: Read + Seek>(r: &mut R, chunk: &Chunk, limit: u64) -> Result<Vec<u8>> {
    let n = chunk.size.min(limit);
    let mut buf = vec![0u8; usize::try_from(n)?];
    r.seek(SeekFrom::Start(chunk.offset))?;
    r.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// A chunk with its header (odd payloads padded).
    pub fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        v.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            v.push(0);
        }
        v
    }

    pub fn list(id: &[u8; 4], form: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
        let mut body = form.to_vec();
        for c in children {
            body.extend_from_slice(c);
        }
        chunk(id, &body)
    }

    #[test]
    fn walks_nested_lists_and_padding() {
        let file = list(
            b"RIFF",
            b"FEV ",
            &[
                chunk(b"FMT ", &[1, 2, 3, 4, 5, 6, 7, 8]),
                list(b"LIST", b"PROJ", &[chunk(b"ODD ", &[9; 21]), chunk(b"NEXT", &[7; 4])]),
                chunk(b"SND ", &[0; 16]),
            ],
        );
        let root = read_tree(&mut Cursor::new(&file), Some(b"FEV ")).unwrap();
        assert_eq!(root.children.len(), 3);
        let proj = &root.children[1];
        assert_eq!(proj.kind(), *b"PROJ");
        assert_eq!(proj.children.len(), 2);
        assert_eq!(proj.children[1].id, *b"NEXT");
        assert_eq!(root.find_all(b"SND ").len(), 1);
        assert_eq!(read_payload(&mut Cursor::new(&file), &proj.children[1], 100).unwrap(), vec![7; 4]);
        assert!(read_tree(&mut Cursor::new(&file), Some(b"WAVE")).is_err());
    }

    #[test]
    fn oversized_and_garbage_chunks_do_not_panic() {
        let mut file = list(b"RIFF", b"FEV ", &[chunk(b"AAAA", &[1; 8])]);
        // Claim a huge child.
        file[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        let root = read_tree(&mut Cursor::new(&file), None).unwrap();
        assert_eq!(root.children.len(), 1);
        assert!(root.children[0].end() <= file.len() as u64);

        let mut seed = 0x1234_5678u32;
        for n in 0..300 {
            let mut d = list(b"RIFF", b"FEV ", &[list(b"LIST", b"PROJ", &[chunk(b"X   ", &[0; 40])])]);
            for b in d.iter_mut().skip(8) {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if (seed >> 24) % 7 == n % 7 {
                    *b = (seed >> 16) as u8;
                }
            }
            let _ = read_tree(&mut Cursor::new(&d), None);
        }
        assert!(read_tree(&mut Cursor::new(b"RIFF"), None).is_err());
    }
}

//! Bytes of the game's buffers that have been asked for, kept while they are still true.

use capture::{BufferSlice, Content, Scene};
use std::collections::HashMap;
use std::sync::Arc;

struct Stored {
    bytes: Arc<Vec<u8>>,
    /// Newest change of the buffer that is in it.
    serial: u64,
    /// The answer it was last needed in.
    used: u32,
}

/// Memory for all of it.
const ROOM: usize = 192 << 20;
/// Answers it may go unused before it is let go.
const IDLE: u32 = 40;

#[derive(Default)]
pub struct Store {
    all: HashMap<(u64, u64), Stored>,
    asked: Vec<(u64, u64, u64)>,
    size: usize,
}

impl Store {
    /// Takes what came with a scene.
    pub fn take(&mut self, scene: &Scene, contents: &mut Vec<Content>, answer: u32) {
        let mut newest: HashMap<u64, u64> = HashMap::new();
        let mut note = |s: &BufferSlice| {
            let n = newest.entry(s.buffer).or_default();
            *n = (*n).max(s.serial);
        };
        for d in &scene.draws {
            d.vertices.iter().for_each(|v| note(&v.slice));
            d.indices.iter().for_each(|i| note(&i.0));
            d.bound.iter().for_each(|b| if let capture::Resource::Slice(s) = &b.what { note(s) });
        }
        contents.retain_mut(|c| {
            let Content::Slice { slice, bytes } = c else { return true };
            let serial = newest.get(&slice.buffer).copied().unwrap_or_default().max(slice.serial);
            self.size += bytes.len();
            let new = Stored { bytes: Arc::new(std::mem::take(bytes)), serial, used: answer };
            if let Some(old) = self.all.insert((slice.buffer, slice.offset), new) {
                self.size -= old.bytes.len();
            }
            false
        });
        self.asked.clear();
        if answer.is_multiple_of(8) || self.size > ROOM {
            let idle = if self.size > ROOM { 1 } else { IDLE };
            self.all.retain(|_, s| {
                let keep = answer.saturating_sub(s.used) <= idle;
                if !keep {
                    self.size -= s.bytes.len();
                }
                keep
            });
        }
    }

    /// Bytes `from..from + size` of a slice. What is not here yet goes on the list to ask for.
    pub fn get(&mut self, slice: &BufferSlice, from: u64, size: u64, answer: u32) -> Option<Arc<Vec<u8>>> {
        let at = slice.offset.checked_add(from)?;
        if let Some(s) = self.all.get_mut(&(slice.buffer, at)).filter(|s| s.serial >= slice.serial && s.bytes.len() as u64 >= size) {
            s.used = answer;
            return Some(s.bytes.clone());
        }
        if !self.asked.contains(&(slice.buffer, at, size)) {
            self.asked.push((slice.buffer, at, size));
        }
        None
    }

    pub fn asked(&self) -> &[(u64, u64, u64)] {
        &self.asked
    }

    pub fn size(&self) -> usize {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capture::{Binding, Draw};

    #[test]
    fn bytes_are_kept_until_they_change() {
        let slice = BufferSlice { buffer: 5, offset: 100, size: 50, serial: 3, block: None };
        let scene = |serial: u64| Scene {
            draws: vec![Draw { vertices: vec![Binding { slot: 0, stride: 4, slice: BufferSlice { serial, ..slice } }], ..Default::default() }],
            ..Default::default()
        };
        let mut s = Store::default();
        assert!(s.get(&slice, 8, 16, 1).is_none());
        assert_eq!(s.asked(), [(5, 108, 16)]);
        // The part itself was last written before the rest of the slice.
        let part = BufferSlice { offset: 108, size: 16, serial: 2, ..slice };
        let mut contents = vec![Content::Slice { slice: part, bytes: vec![7; 16] }, Content::Shader { hash: 1, code: vec![] }];
        s.take(&scene(3), &mut contents, 2);
        assert_eq!(contents.len(), 1, "other contents are left alone");
        assert_eq!(*s.get(&slice, 8, 16, 2).unwrap(), [7; 16]);
        assert!(s.get(&slice, 8, 17, 2).is_none(), "longer than what came");
        assert!(s.get(&BufferSlice { serial: 4, ..slice }, 8, 16, 3).is_none(), "written since");
        s.take(&scene(4), &mut Vec::new(), 2 + IDLE * 2);
        s.take(&scene(4), &mut Vec::new(), 8 * IDLE);
        assert_eq!(s.size(), 0, "let go once nothing needs it");
    }
}

//! What is remembered about buffers, textures, shaders and pipelines.

use ash::vk;
use capture::{Attribute, VertexBinding};

pub struct Buffer {
    /// Its number in the capture; a handle may be used again, a number is not.
    pub id: u64,
    pub size: u64,
    /// The layer may copy from it.
    pub readable: bool,
    /// It lies in memory the program can write to without telling anyone.
    pub open: bool,
    /// A shader may write to it.
    pub shaded: bool,
    writes: Writes,
}

impl Buffer {
    pub fn new(id: u64, size: u64, readable: bool, shaded: bool) -> Self {
        Self { id, size, readable, open: false, shaded, writes: Writes::default() }
    }

    /// Whether its contents may change unnoticed. On cards that share the program's memory every
    /// buffer is open to it, but one that was filled by a copy command is not written to directly.
    pub fn restless(&self) -> bool {
        (self.open || self.shaded) && self.writes.0.is_empty()
    }

    /// `size` may be `VK_WHOLE_SIZE`.
    pub fn written(&mut self, offset: u64, size: u64, serial: u64) {
        let end = offset.saturating_add(size).min(self.size);
        if offset < end {
            self.writes.add(offset, end, serial);
        }
    }

    pub fn serial(&self, offset: u64, size: u64) -> u64 {
        self.writes.latest(offset, offset.saturating_add(size))
    }
}

/// The latest write to each part of a buffer.
#[derive(Default)]
struct Writes(Vec<(u64, u64, u64)>);

impl Writes {
    /// With more parts than this the buffer is treated as one.
    const MOST: usize = 4096;

    fn add(&mut self, from: u64, to: u64, serial: u64) {
        // Sorted by start, none overlap: a new write replaces what it covers.
        let first = self.0.partition_point(|w| w.1 <= from);
        let last = self.0.partition_point(|w| w.0 < to);
        let mut new = Vec::with_capacity(3);
        if let Some(&(a, _, s)) = self.0.get(first).filter(|w| first < last && w.0 < from) {
            new.push((a, from, s));
        }
        new.push((from, to, serial));
        if let Some(&(_, b, s)) = last.checked_sub(1).and_then(|i| self.0.get(i)).filter(|w| first < last && w.1 > to) {
            new.push((to, b, s));
        }
        self.0.splice(first..last.max(first), new);
        if self.0.len() > Self::MOST {
            let whole = (self.0[0].0, self.0.last().map_or(to, |w| w.1), serial);
            self.0 = vec![whole];
        }
    }

    fn latest(&self, from: u64, to: u64) -> u64 {
        let first = self.0.partition_point(|w| w.1 <= from);
        self.0[first..].iter().take_while(|w| w.0 < to).map(|w| w.2).max().unwrap_or(0)
    }
}

#[derive(Clone, Copy)]
pub struct Image {
    pub size: [u32; 2],
    pub mips: u32,
    pub layers: u32,
    pub readable: bool,
}

#[derive(Clone, Copy)]
pub struct View {
    /// Its number in the capture. A view and not the texture has one, as a texture whose larger
    /// mips arrive later gets a new view of them.
    pub id: u64,
    pub image: vk::Image,
    pub format: vk::Format,
    pub aspect: vk::ImageAspectFlags,
    pub first_mip: u32,
    pub mips: u32,
    pub layer: u32,
}

#[derive(Clone, Copy)]
pub struct Shader {
    pub hash: u64,
}

/// True if the module has an entry point for the vertex stage.
pub fn draws_vertices(code: &[u32]) -> bool {
    const ENTRY_POINT: u32 = 15;
    const FUNCTION: u32 = 54;
    let mut at = 5;
    while let Some(&w) = code.get(at) {
        let (len, op) = ((w >> 16) as usize, w & 0xffff);
        if len == 0 || op == FUNCTION {
            break;
        }
        // Execution model 0 is the vertex stage.
        if op == ENTRY_POINT && code.get(at + 1) == Some(&0) {
            return true;
        }
        at += len;
    }
    false
}

#[derive(Clone, Default)]
pub struct Pipeline {
    pub vertex: u64,
    pub fragment: u64,
    pub topology: u8,
    pub blends: bool,
    pub factors: [u8; 2],
    pub depth_test: bool,
    pub depth_write: bool,
    pub bindings: Vec<VertexBinding>,
    pub attributes: Vec<Attribute>,
    pub constants: Vec<(u32, u32)>,
}

impl Pipeline {
    /// Adds the parts another pipeline was made with, for programs that make them in pieces.
    pub fn join(&mut self, part: &Self) {
        if part.vertex != 0 {
            (self.vertex, self.constants) = (part.vertex, part.constants.clone());
        }
        if part.fragment != 0 {
            (self.fragment, self.depth_test, self.depth_write) = (part.fragment, part.depth_test, part.depth_write);
        }
        if !part.attributes.is_empty() {
            (self.topology, self.bindings, self.attributes) = (part.topology, part.bindings.clone(), part.attributes.clone());
        }
        if part.blends {
            (self.blends, self.factors) = (true, part.factors);
        }
    }

    pub fn described(&self) -> capture::Pipeline {
        capture::Pipeline {
            vertex: self.vertex,
            fragment: self.fragment,
            topology: self.topology,
            blends: self.blends,
            factors: self.factors,
            depth_test: self.depth_test,
            depth_write: self.depth_write,
            bindings: self.bindings.clone(),
            attributes: self.attributes.clone(),
            constants: self.constants.clone(),
        }
    }
}

/// Formats of one subpass.
#[derive(Clone, Default)]
pub struct Targets {
    pub colour: Vec<u32>,
    pub depth: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_knows_its_latest_write() {
        let mut b = Buffer::new(1, 1000, true, false);
        b.written(0, vk::WHOLE_SIZE, 1);
        assert_eq!(b.serial(10, 10), 1);
        b.written(100, 100, 2);
        b.written(150, 100, 3);
        assert_eq!(b.serial(0, 100), 1);
        assert_eq!(b.serial(0, 101), 2);
        assert_eq!(b.serial(120, 10), 2);
        assert_eq!(b.serial(149, 2), 3);
        assert_eq!(b.serial(250, 750), 1);
        b.written(120, 10, 4);
        assert_eq!((b.serial(119, 1), b.serial(125, 1), b.serial(130, 1)), (2, 4, 2));
        b.written(90, 200, 5);
        assert_eq!((b.serial(80, 10), b.serial(80, 11), b.serial(289, 1), b.serial(290, 1)), (1, 5, 5, 1));
        // Outside, and nothing at all.
        b.written(2000, 10, 9);
        assert_eq!(b.serial(0, 1000), 5);
        assert_eq!(Buffer::new(2, 10, true, false).serial(0, 10), 0);
    }

    #[test]
    fn random_writes_agree_with_a_plain_list() {
        let mut b = Buffer::new(1, 256, true, false);
        let mut plain = [0u64; 256];
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            (seed >> 33) % n
        };
        for serial in 1..3000u64 {
            let (at, size) = (next(256), next(40) + 1);
            b.written(at, size, serial);
            for p in plain.iter_mut().skip(at as usize).take(size as usize) {
                *p = serial;
            }
            let (at, size) = (next(250), next(60) + 1);
            let want = plain.iter().skip(at as usize).take(size as usize).max().copied().unwrap();
            assert_eq!(b.serial(at, size), want, "after {serial}");
        }
    }

    #[test]
    fn the_stage_is_read_from_the_code() {
        let head = [0x0723_0203, 0x0001_0500, 0, 10, 0, 0x0002_0011, 1];
        let entry = |model: u32| [head.as_slice(), &[0x0004_000f, model, 4, 0]].concat();
        assert!(draws_vertices(&entry(0)));
        assert!(!draws_vertices(&entry(4)));
        assert!(!draws_vertices(&[0x0723_0203, 1, 1, 1, 0, 0]));
    }
}

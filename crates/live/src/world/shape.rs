//! The triangles of one draw, where the game's own vertex shader puts them.

use anyhow::{Context, Result, ensure};
use capture::{Draw, Pipeline};
use data::game::mesh::{DEFAULT_COLOR, Mesh, smooth_normals};
use glam::{Vec2, Vec3};
use std::collections::HashMap;

use super::eye::Place;
use crate::shaders::{Meaning, Reflection};
use crate::spirv::{LANES, Shader, half};

/// Vertices of one draw at most, over all its copies.
pub const MOST_VERTICES: usize = 400_000;
/// Indices of one draw at most.
const MOST_INDICES: usize = 3_000_000;

/// Baked light of one vertex: three times four bytes.
pub type Baked = [u8; 12];

/// Geometry in the world.
#[derive(Clone, Debug)]
pub struct Shape {
    /// Four sets of texture coordinates, as a mesh file has them.
    pub mesh: Mesh,
    /// One per vertex, or none.
    pub light: Vec<Baked>,
    /// One per copy the draw makes: its triangles and its box.
    pub copies: Vec<Copied>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Copied {
    /// First index, and how many.
    pub indices: (u32, u32),
    pub min: Vec3,
    pub max: Vec3,
}

/// A part of a buffer that is needed, counted from the start of the draw's slice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: u64,
    pub size: u64,
}

/// The triangles of a draw as vertex numbers, whatever way they are strung together.
pub fn triangles(topology: u8, indices: Option<(&[u8], bool)>, count: u32) -> Result<Vec<u32>> {
    let count = count as usize;
    ensure!(count <= MOST_INDICES, "{count} indices in one draw");
    let list: Vec<u32> = match indices {
        None => (0..count as u32).collect(),
        Some((b, true)) => b.as_chunks::<4>().0.iter().take(count).map(|b| u32::from_le_bytes(*b)).collect(),
        Some((b, false)) => {
            let wide = |b: &[u8; 2]| match u16::from_le_bytes(*b) {
                u16::MAX => u32::MAX,
                i => u32::from(i),
            };
            b.as_chunks::<2>().0.iter().take(count).map(wide).collect()
        }
    };
    ensure!(list.len() == count, "the indices end too early");
    let mut out = Vec::with_capacity(list.len());
    match topology {
        // VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST
        3 => out.extend(list.as_chunks::<3>().0.iter().filter(|t| t.iter().all(|i| *i != u32::MAX)).flatten()),
        // _STRIP and _FAN; the highest number starts a new one.
        4 | 5 => {
            for part in list.split(|i| *i == u32::MAX) {
                for (n, w) in part.windows(3).enumerate() {
                    let t = match (topology, n % 2) {
                        (5, _) => [part[0], w[1], w[2]],
                        (_, 0) => [w[0], w[1], w[2]],
                        _ => [w[1], w[0], w[2]],
                    };
                    if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
                        out.extend(t);
                    }
                }
            }
        }
        t => anyhow::bail!("not made of triangles ({t})"),
    }
    Ok(out)
}

/// Bytes of each bound vertex buffer the triangles read, by slot.
pub fn spans(pipeline: &Pipeline, draw: &Draw, triangles: &[u32]) -> Vec<(u32, Span)> {
    let (Some(lo), Some(hi)) = (triangles.iter().min(), triangles.iter().max()) else { return Vec::new() };
    let spans = draw.vertices.iter().filter_map(|v| {
        let b = pipeline.bindings.iter().find(|b| b.slot == v.slot)?;
        // From the first to the end of the last element's last attribute.
        let end = pipeline.attributes.iter().filter(|a| a.slot == v.slot).map(|a| u64::from(a.offset) + format(a.format).map_or(0, |f| u64::from(f.bytes))).max()?;
        let (first, last) = if b.per_instance { (0, draw.instances.max(1) - 1) } else { (*lo, *hi) };
        let from = u64::from(first) * u64::from(v.stride);
        let size = u64::from(last - first) * u64::from(v.stride) + end;
        // What lies outside the buffer reads as zero, here as there.
        Some((v.slot, Span { from, size: size.min(v.slice.size.checked_sub(from)?) })).filter(|s| s.1.size > 0)
    });
    spans.collect()
}

#[derive(Clone, Copy)]
enum Part {
    U8,
    S8,
    U16,
    S16,
    F16,
    U32,
    F32,
}

/// How a Vulkan vertex format is read.
#[derive(Clone, Copy)]
struct Format {
    part: Part,
    n: u32,
    bytes: u32,
    /// Whole numbers divided by their largest.
    norm: bool,
    /// Whole numbers given as such, not turned into floats.
    whole: bool,
    /// Blue and red change places.
    swap: bool,
    /// 10, 10, 10 and 2 bits in one number.
    tens: bool,
}

fn format(f: u32) -> Option<Format> {
    let make = |part: Part, n: u32, kind: u32| {
        let size = match part {
            Part::U8 | Part::S8 => 1,
            Part::U16 | Part::S16 | Part::F16 => 2,
            Part::U32 | Part::F32 => 4,
        };
        // Kinds go UNORM, SNORM, USCALED, SSCALED, UINT, SINT, then SRGB or SFLOAT.
        Some(Format { part, n, bytes: n * size, norm: kind < 2, whole: kind == 4 || kind == 5, swap: false, tens: false })
    };
    let eight = |n: u32, first: u32| {
        let kind = f - first;
        make(if kind % 2 == 1 && kind < 6 { Part::S8 } else { Part::U8 }, n, kind.min(if kind == 6 { 0 } else { 5 }))
    };
    let sixteen = |n: u32, first: u32| {
        let kind = f - first;
        make(if kind == 6 { Part::F16 } else if kind % 2 == 1 { Part::S16 } else { Part::U16 }, n, kind)
    };
    let thirty_two = |n: u32, first: u32| make(if f - first == 2 { Part::F32 } else { Part::U32 }, n, if f - first == 2 { 6 } else { 4 });
    match f {
        9..=15 => eight(1, 9),
        16..=22 => eight(2, 16),
        23..=29 => eight(3, 23),
        37..=43 => eight(4, 37),
        44..=50 => eight(4, 44).map(|f| Format { swap: true, ..f }),
        // A8B8G8R8, the same four bytes.
        51..=57 => eight(4, 51),
        // A2R10G10B10, A2B10G10R10.
        58 | 64 => Some(Format { part: Part::U32, n: 4, bytes: 4, norm: true, whole: false, swap: f == 58, tens: true }),
        70..=76 => sixteen(1, 70),
        77..=83 => sixteen(2, 77),
        84..=90 => sixteen(3, 84),
        91..=97 => sixteen(4, 91),
        98..=100 => thirty_two(1, 98),
        101..=103 => thirty_two(2, 101),
        104..=106 => thirty_two(3, 104),
        107..=109 => thirty_two(4, 107),
        _ => None,
    }
}

impl Format {
    /// One value as a shader gets it: floats or whole numbers as their bits; missing parts are
    /// 0, 0, 0 and 1.
    fn read(&self, b: &[u8]) -> [u32; 4] {
        let one = if self.whole { 1 } else { 1f32.to_bits() };
        let mut out = [0, 0, 0, one];
        let Some(b) = b.get(..self.bytes as usize) else { return [0, 0, 0, one] };
        if self.tens {
            let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let ten = |s: u32| ((v >> s & 1023) as f32 / 1023.0).to_bits();
            out = [ten(0), ten(10), ten(20), ((v >> 30) as f32 / 3.0).to_bits()];
        } else {
            for (i, out) in out.iter_mut().enumerate().take(self.n as usize) {
                let short = |i: usize| [b[i * 2], b[i * 2 + 1]];
                let long = |i: usize| [b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]];
                let (v, most) = match self.part {
                    Part::U8 => (i32::from(b[i]), 255.0),
                    Part::S8 => (i32::from(b[i] as i8), 127.0),
                    Part::U16 => (i32::from(u16::from_le_bytes(short(i))), 65535.0),
                    Part::S16 => (i32::from(i16::from_le_bytes(short(i))), 32767.0),
                    Part::F16 => {
                        *out = half(u16::from_le_bytes(short(i))).to_bits();
                        continue;
                    }
                    Part::U32 | Part::F32 => {
                        *out = u32::from_le_bytes(long(i));
                        continue;
                    }
                };
                *out = match (self.whole, self.norm) {
                    (true, _) => v as u32,
                    (_, true) => (v as f32 / most).max(-1.0).to_bits(),
                    _ => (v as f32).to_bits(),
                };
            }
        }
        if self.swap {
            out.swap(0, 2);
        }
        out
    }
}

/// One vertex input with the bytes it comes from.
struct Stream<'a> {
    input: usize,
    meaning: Option<Meaning>,
    format: Format,
    /// Where the value of vertex (or copy) 0 would lie in `bytes`.
    at: i64,
    stride: i64,
    per_instance: bool,
    bytes: &'a [u8],
}

impl Stream<'_> {
    fn read(&self, n: u32) -> [u32; 4] {
        let at = self.at + i64::from(n) * self.stride;
        self.format.read(usize::try_from(at).ok().and_then(|at| self.bytes.get(at..)).unwrap_or_default())
    }
}

/// What a draw is made of, all in memory.
pub struct Source<'a> {
    pub pipeline: &'a Pipeline,
    pub draw: &'a Draw,
    pub shader: &'a Shader,
    pub about: &'a Reflection,
    /// From [`triangles`].
    pub triangles: &'a [u32],
    /// By slot: the bytes and where in the draw's slice they start.
    pub vertices: &'a [(u32, &'a [u8], u64)],
    /// As [`Shader::blocks`] lists them.
    pub blocks: &'a [&'a [u8]],
    pub place: &'a Place,
    /// Colours are what the shader makes of them.
    pub sparks: bool,
}

impl Source<'_> {
    fn streams(&self) -> Vec<Stream<'_>> {
        let inputs = self.shader.inputs().iter().enumerate();
        let streams = inputs.filter_map(|(input, port)| {
            let a = self.pipeline.attributes.iter().find(|a| a.location == port.location)?;
            let binding = self.pipeline.bindings.iter().find(|b| b.slot == a.slot)?;
            // More than any card allows; it would only count past the end.
            let stride = self.draw.vertices.iter().find(|v| v.slot == a.slot)?.stride.min(1 << 16);
            let (_, bytes, from) = self.vertices.iter().find(|v| v.0 == a.slot)?;
            Some(Stream {
                input,
                meaning: self.about.vertex.inputs.iter().find(|i| i.location == a.location).map(|i| i.meaning),
                format: format(a.format)?,
                at: i64::from(a.offset) - *from as i64,
                stride: i64::from(stride),
                per_instance: binding.per_instance,
                bytes,
            })
        });
        streams.collect()
    }

    /// Runs the shader over every vertex of every copy.
    pub fn shape(&self) -> Result<Shape> {
        let mut used: Vec<u32> = self.triangles.to_vec();
        used.sort_unstable();
        used.dedup();
        let copies = self.draw.instances.max(1) as usize;
        ensure!(!used.is_empty(), "nothing to draw");
        let total = used.len().checked_mul(copies).filter(|n| *n <= MOST_VERTICES).context("too many vertices in one draw")?;
        ensure!(self.triangles.len().saturating_mul(copies) <= MOST_INDICES, "too many triangles in one draw");
        let compact: HashMap<u32, u32> = used.iter().copied().zip(0..).collect();
        let streams = self.streams();
        ensure!(!self.shader.inputs().is_empty() || self.draw.vertices.is_empty(), "no vertex data");
        let raw = |m: Meaning| streams.iter().find(|s| s.meaning == Some(m));
        let output = |names: &[&str]| {
            let at = names.iter().find_map(|n| self.about.vertex.output(n))?;
            self.shader.outputs().iter().position(|o| o.location == at)
        };
        let (normal_at, pairs) = (output(&["v_norm", "v_normal"]), [output(&["v_uv01", "v_uvPair", "v_texUv", "v_uv0", "v_uv", "v_vertPos"]), output(&["v_uv23"])]);
        let raw_pairs = [raw(Meaning::Uv(0)), raw(Meaning::Uv(1))];
        let colour = raw(Meaning::Colour);
        // Sparks fade with their age, which only the shader knows.
        let faded = output(&["v_color"]).filter(|_| self.sparks);
        let light = [raw(Meaning::Light(0)), raw(Meaning::Light(1)), raw(Meaning::Light(2))];

        let mut positions = Vec::with_capacity(total);
        let mut normals = Vec::with_capacity(total);
        let mut colors = Vec::with_capacity(total);
        let mut uv: [Vec<Vec2>; 4] = Default::default();
        let mut baked = Vec::new();
        let floats = |v: [u32; 4]| v.map(f32::from_bits);
        let bytes = |v: [u32; 4]| floats(v).map(|f| (f.clamp(0.0, 1.0) * 255.0).round() as u8);
        // Draws of menus and effects that never reach the world put vertices nowhere; a few are
        // how shaders drop a part, more make the whole draw useless.
        let mut lost = 0;
        let mut machine = self.shader.machine();
        for copy in 0..copies as u32 {
            for part in used.chunks(LANES) {
                for (lane, &v) in part.iter().enumerate() {
                    for s in &streams {
                        machine.set_input(s.input, lane, s.read(if s.per_instance { copy } else { v }));
                    }
                    // Vertex numbers include the draw's own first one, copy numbers do not count it
                    // in the attributes but do in the shader.
                    let first = if self.draw.indices.is_some() { self.draw.vertex_offset as u32 } else { self.draw.first };
                    machine.set_numbers(lane, v.wrapping_add(first), copy.wrapping_add(self.draw.first_instance));
                }
                machine.run(part.len(), self.blocks)?;
                for (lane, &v) in part.iter().enumerate() {
                    let at = self.place.of(machine.position(lane));
                    lost += usize::from(at.is_none());
                    positions.push(at.unwrap_or(Vec3::NAN));
                    if let Some(n) = normal_at {
                        let [x, y, z, _] = machine.output(n, lane);
                        normals.push(Vec3::new(x, y, z).try_normalize().unwrap_or(Vec3::Y));
                    }
                    for (i, (from, raw)) in pairs.iter().zip(raw_pairs).enumerate() {
                        let pair = match (from, raw) {
                            (Some(o), _) => machine.output(*o, lane),
                            (None, Some(s)) => floats(s.read(if s.per_instance { copy } else { v })),
                            _ => [0.0; 4],
                        };
                        let pair = pair.map(|f| if f.is_finite() { f } else { 0.0 });
                        uv[i * 2].push(Vec2::new(pair[0], pair[1]));
                        uv[i * 2 + 1].push(Vec2::new(pair[2], pair[3]));
                    }
                    if let Some(o) = faded {
                        colors.push(machine.output(o, lane).map(|f| (f.clamp(0.0, 1.0) * 255.0).round() as u8));
                    } else {
                        colors.push(colour.map_or(DEFAULT_COLOR, |s| bytes(s.read(if s.per_instance { copy } else { v }))));
                    }
                    if let [Some(a), Some(b), Some(c)] = light {
                        let mut all = [0; 12];
                        for (to, s) in all.as_chunks_mut::<4>().0.iter_mut().zip([a, b, c]) {
                            *to = bytes(s.read(if s.per_instance { copy } else { v }));
                        }
                        baked.push(all);
                    }
                }
            }
        }
        ensure!(lost * 4 < total, "{lost} of {total} vertices are nowhere");

        let mut indices = Vec::with_capacity(self.triangles.len() * copies);
        let mut boxes = Vec::with_capacity(copies);
        for copy in 0..copies {
            let base = copy * used.len();
            let start = indices.len();
            let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for t in self.triangles.as_chunks::<3>().0 {
                let t = t.map(|i| base + compact[&i] as usize);
                if t.iter().all(|i| positions[*i].is_finite()) {
                    for i in t {
                        min = min.min(positions[i]);
                        max = max.max(positions[i]);
                        indices.push(i as u32);
                    }
                }
            }
            if indices.len() > start && max != min {
                boxes.push(Copied { indices: (start as u32, (indices.len() - start) as u32), min, max });
            } else {
                indices.truncate(start);
            }
        }
        ensure!(!boxes.is_empty(), "nothing of it is in the world");
        positions.iter_mut().filter(|p| !p.is_finite()).for_each(|p| *p = boxes[0].min);
        if normal_at.is_none() {
            normals = smooth_normals(&positions, &indices);
        }
        let (bbox_min, bbox_max) = boxes.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), b| (lo.min(b.min), hi.max(b.max)));
        Ok(Shape {
            mesh: Mesh {
                name: String::new(),
                bbox_min,
                bbox_max,
                positions,
                normals,
                colors,
                uv,
                indices,
                light_remap: Vec::new(),
                skinned: false,
                bone_indices: Vec::new(),
                bone_weights: Vec::new(),
                bones: Vec::new(),
                markers: Vec::new(),
                skeleton_tail: Vec::new(),
            },
            light: baked,
            copies: boxes,
        })
    }
}

impl Shape {
    /// Without the copies `drop` points at.
    pub fn without(&self, drop: &dyn Fn(usize) -> bool) -> Option<Self> {
        let copies: Vec<Copied> = self.copies.iter().enumerate().filter(|(i, _)| !drop(*i)).map(|(_, c)| *c).collect();
        if copies.is_empty() {
            return None;
        }
        let mut out = self.clone();
        out.mesh.indices.clear();
        out.copies.clear();
        for c in copies {
            let start = out.mesh.indices.len() as u32;
            out.mesh.indices.extend_from_slice(&self.mesh.indices[c.indices.0 as usize..(c.indices.0 + c.indices.1) as usize]);
            out.copies.push(Copied { indices: (start, c.indices.1), ..c });
        }
        let boxes = out.copies.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), b| (lo.min(b.min), hi.max(b.max)));
        (out.mesh.bbox_min, out.mesh.bbox_max) = boxes;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_fans_and_breaks_become_triangles() {
        let short = |v: &[u16]| v.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>();
        let strip = short(&[0, 1, 2, 3, u16::MAX, 4, 5, 6]);
        assert_eq!(triangles(4, Some((&strip, false)), 8).unwrap(), [0, 1, 2, 2, 1, 3, 4, 5, 6]);
        assert_eq!(triangles(5, None, 4).unwrap(), [0, 1, 2, 0, 2, 3]);
        assert_eq!(triangles(3, None, 7).unwrap(), [0, 1, 2, 3, 4, 5]);
        assert!(triangles(3, Some((&strip, true)), 8).is_err(), "too short for wide indices");
        assert!(triangles(1, None, 4).is_err(), "lines");
        assert!(triangles(3, None, u32::MAX).is_err());
    }

    #[test]
    fn formats_are_read_as_vulkan_reads_them() {
        let f = |n: u32, b: &[u8]| format(n).unwrap().read(b);
        let floats = |v: [u32; 4]| v.map(f32::from_bits);
        // R8G8B8A8_UNORM, _SNORM, _UINT, _SINT, _SRGB (linear here: only colours use it).
        assert_eq!(floats(f(37, &[0, 255, 51, 102])), [0.0, 1.0, 0.2, 0.4]);
        assert_eq!(floats(f(38, &[0, 127, 129, 128])), [0.0, 1.0, -1.0, -1.0]);
        assert_eq!(f(41, &[0, 1, 2, 255]), [0, 1, 2, 255]);
        assert_eq!(f(42, &[255, 1, 2, 3]), [u32::MAX, 1, 2, 3]);
        // B8G8R8A8_UNORM.
        assert_eq!(floats(f(44, &[255, 0, 0, 255])), [0.0, 0.0, 1.0, 1.0]);
        // R16G16_SNORM, _SFLOAT; what is missing is 0 and 1.
        assert_eq!(floats(f(78, &[0xff, 0x7f, 0, 0])), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(floats(f(83, &[0, 0x3c, 0, 0xc0])), [1.0, -2.0, 0.0, 1.0]);
        // R32G32B32_SFLOAT, R32_UINT.
        let v: Vec<u8> = [1.5f32, -2.0, 3.0].iter().flat_map(|f| f.to_le_bytes()).collect();
        assert_eq!(floats(f(106, &v)), [1.5, -2.0, 3.0, 1.0]);
        assert_eq!(f(98, &[7, 0, 0, 0]), [7, 0, 0, 1]);
        // A2B10G10R10_UNORM.
        assert_eq!(floats(f(64, &(1023u32 | 3 << 30).to_le_bytes())), [1.0, 0.0, 0.0, 1.0]);
        // Too short gives what a missing input gives; depth formats are no vertex data.
        assert_eq!(floats(f(106, &v[..8])), [0.0, 0.0, 0.0, 1.0]);
        assert!(format(126).is_none());
    }
}

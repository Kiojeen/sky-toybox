//! Full texture access for browsing and exporting Sky's `.ktx` files.
//!
//! [`ktx`](super::ktx) stays the fast path for rendering (mip 0 or a GPU upload);
//! this module reads *everything* a KTX 1.1 file holds:
//!
//! * [`Texture`]: every stored mip level and every array layer / cube face /
//!   depth slice, the key/value metadata (Kram's channel and address notes) and
//!   the GL header. [`Header`] is the same without the pixel data, for indexing
//!   hundreds of files quickly.
//! * [`Format`]: every format Sky ships (BC1-5, BC7, RGBA8, R8, and ETC2 and EAC on
//!   Android) plus the rest of
//!   the common GL set (BC6H, RG8, RGB8, 16/32-bit float), with GL names, block
//!   sizes and channel counts.
//! * [`Image`]: one decoded surface, 8-bit or float.
//! * [`channels`]: swizzles, channel extraction/packing, BC5 normal Z
//!   reconstruction, statistics and histograms, normal/mask heuristics.
//! * [`defs`]: `ImageDefs.lua`: logical image names and their import settings.
//! * [`atlas`]: `ImageRegion` sprites from `UIPackedAtlas.lua` and friends.
//! * [`catalog`]: every texture of an install with category, names, sprites
//!   and where outfits and levels use it.
//! * [`export`]: PNG writing, 8 and 16 bits per channel.
//! * [`items`]: textures and sprites as one list to search, filter, sort and group.
//! * [`uses`]: which levels use a texture.
//! * [`decode`], [`edits`], [`save`]: one item as pixels, adjusted, and as files.
//!
//! Like the rest of the crate nothing here panics on bad input: header sizes are
//! checked against the payload before anything is allocated.

pub mod atlas;
pub mod catalog;
pub mod channels;
pub mod decode;
pub mod defs;
pub mod edits;
pub mod export;
pub mod items;
pub mod save;
pub mod uses;

use anyhow::{Context, Result, bail};
use super::etc::Etc;
use crate::bytes::u32_at;
use std::ops::Range;
use std::path::Path;

const MAGIC: [u8; 12] = [0xAB, b'K', b'T', b'X', b' ', b'1', b'1', 0xBB, b'\r', b'\n', 0x1A, b'\n'];
const MAX_DIMENSION: u32 = 16384;
const MAX_MIPS: u32 = 16;
const MAX_SURFACES: u32 = 4096;
/// Largest decoded surface (RGBA f32) we are willing to allocate: 1 GiB.
const MAX_DECODED_BYTES: u64 = 1 << 30;

/// Pixel formats a KTX file can hold that this module can decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Bc1,
    /// BC1 with 1-bit alpha.
    Bc1a,
    Bc2,
    Bc3,
    Bc4,
    Bc4Snorm,
    Bc5,
    Bc5Snorm,
    Bc6hUfloat,
    Bc6hSfloat,
    Bc7,
    Etc(Etc),
    Rgba8,
    Rgb8,
    Rg8,
    R8,
    R16f,
    Rg16f,
    Rgb16f,
    Rgba16f,
    R32f,
    Rg32f,
    Rgb32f,
    Rgba32f,
}

/// What a [`Format`] is made of.
#[derive(Clone, Copy, Debug)]
pub struct FormatInfo {
    /// Short label, e.g. `BC7`.
    pub label: &'static str,
    /// The common name (`BC7 (BPTC)`, `RGBA8`).
    pub long: &'static str,
    /// Bytes per 4x4 block for compressed formats.
    pub block_bytes: Option<u32>,
    /// Bytes per pixel for uncompressed formats.
    pub pixel_bytes: Option<u32>,
    /// Meaningful channels (1 = R, 2 = RG, 3 = RGB, 4 = RGBA).
    pub channels: u8,
    pub float: bool,
    pub snorm: bool,
}

impl Format {
    pub const ALL: [Format; 28] = [
        Format::Bc1,
        Format::Bc1a,
        Format::Bc2,
        Format::Bc3,
        Format::Bc4,
        Format::Bc4Snorm,
        Format::Bc5,
        Format::Bc5Snorm,
        Format::Bc6hUfloat,
        Format::Bc6hSfloat,
        Format::Bc7,
        Format::Etc(Etc::Rgb),
        Format::Etc(Etc::Rgba1),
        Format::Etc(Etc::Rgba),
        Format::Etc(Etc::R),
        Format::Etc(Etc::Rg),
        Format::Rgba8,
        Format::Rgb8,
        Format::Rg8,
        Format::R8,
        Format::R16f,
        Format::Rg16f,
        Format::Rgb16f,
        Format::Rgba16f,
        Format::R32f,
        Format::Rg32f,
        Format::Rgb32f,
        Format::Rgba32f,
    ];

    /// The format and sRGB flag for a GL internal format.
    pub fn from_gl(internal: u32) -> Option<(Format, bool)> {
        use Format::*;
        Some(match internal {
            0x83F0 => (Bc1, false),
            0x8C4C => (Bc1, true),
            0x83F1 => (Bc1a, false),
            0x8C4D => (Bc1a, true),
            0x83F2 => (Bc2, false),
            0x8C4E => (Bc2, true),
            0x83F3 => (Bc3, false),
            0x8C4F => (Bc3, true),
            0x8DBB => (Bc4, false),
            0x8DBC => (Bc4Snorm, false),
            0x8DBD => (Bc5, false),
            0x8DBE => (Bc5Snorm, false),
            0x8E8F => (Bc6hUfloat, false),
            0x8E8E => (Bc6hSfloat, false),
            0x8E8C => (Bc7, false),
            0x8E8D => (Bc7, true),
            0x8058 => (Rgba8, false),
            0x8C43 => (Rgba8, true),
            0x8051 => (Rgb8, false),
            0x8C41 => (Rgb8, true),
            0x822B => (Rg8, false),
            0x8229 => (R8, false),
            0x822D => (R16f, false),
            0x822F => (Rg16f, false),
            0x881B => (Rgb16f, false),
            0x881A => (Rgba16f, false),
            0x822E => (R32f, false),
            0x8230 => (Rg32f, false),
            0x8815 => (Rgb32f, false),
            0x8814 => (Rgba32f, false),
            _ => return super::etc::Etc::from_gl(internal).map(|(e, srgb)| (Etc(e), srgb)),
        })
    }

    pub fn info(self) -> FormatInfo {
        use super::etc::Etc as E;
        use Format::*;
        let (label, long, block, pixel, channels, float, snorm) = match self {
            Bc1 => ("BC1", "BC1 (DXT1)", Some(8), None, 3, false, false),
            Bc1a => ("BC1A", "BC1 with 1-bit alpha (DXT1a)", Some(8), None, 4, false, false),
            Bc2 => ("BC2", "BC2 (DXT3)", Some(16), None, 4, false, false),
            Bc3 => ("BC3", "BC3 (DXT5)", Some(16), None, 4, false, false),
            Bc4 => ("BC4", "BC4 (RGTC1, one channel)", Some(8), None, 1, false, false),
            Bc4Snorm => ("BC4s", "BC4 signed (RGTC1)", Some(8), None, 1, false, true),
            Bc5 => ("BC5", "BC5 (RGTC2, two channels)", Some(16), None, 2, false, false),
            Bc5Snorm => ("BC5s", "BC5 signed (RGTC2)", Some(16), None, 2, false, true),
            Bc6hUfloat => ("BC6H", "BC6H unsigned float (BPTC)", Some(16), None, 3, true, false),
            Bc6hSfloat => ("BC6Hs", "BC6H signed float (BPTC)", Some(16), None, 3, true, false),
            Bc7 => ("BC7", "BC7 (BPTC)", Some(16), None, 4, false, false),
            Etc(E::Rgb) => ("ETC2", "ETC2 (RGB)", Some(8), None, 3, false, false),
            Etc(E::Rgba1) => ("ETC2 A1", "ETC2 with 1-bit alpha", Some(8), None, 4, false, false),
            Etc(E::Rgba) => ("ETC2 A8", "ETC2 with EAC alpha", Some(16), None, 4, false, false),
            Etc(E::R) => ("EAC R", "EAC (one channel)", Some(8), None, 1, false, false),
            Etc(E::Rg) => ("EAC RG", "EAC (two channels)", Some(16), None, 2, false, false),
            Rgba8 => ("RGBA8", "RGBA 8-bit", None, Some(4), 4, false, false),
            Rgb8 => ("RGB8", "RGB 8-bit", None, Some(3), 3, false, false),
            Rg8 => ("RG8", "RG 8-bit", None, Some(2), 2, false, false),
            R8 => ("R8", "R 8-bit", None, Some(1), 1, false, false),
            R16f => ("R16F", "R 16-bit float", None, Some(2), 1, true, false),
            Rg16f => ("RG16F", "RG 16-bit float", None, Some(4), 2, true, false),
            Rgb16f => ("RGB16F", "RGB 16-bit float", None, Some(6), 3, true, false),
            Rgba16f => ("RGBA16F", "RGBA 16-bit float", None, Some(8), 4, true, false),
            R32f => ("R32F", "R 32-bit float", None, Some(4), 1, true, false),
            Rg32f => ("RG32F", "RG 32-bit float", None, Some(8), 2, true, false),
            Rgb32f => ("RGB32F", "RGB 32-bit float", None, Some(12), 3, true, false),
            Rgba32f => ("RGBA32F", "RGBA 32-bit float", None, Some(16), 4, true, false),
        };
        FormatInfo { label, long, block_bytes: block, pixel_bytes: pixel, channels, float, snorm }
    }

    pub fn label(self) -> &'static str {
        self.info().label
    }

    pub fn is_compressed(self) -> bool {
        self.info().block_bytes.is_some()
    }

    /// Decodes to floats ([`Pixels::RgbaF32`]) rather than bytes.
    pub fn is_float(self) -> bool {
        let i = self.info();
        i.float || i.snorm
    }

    /// One meaningful channel (masks): BC4 and R8/R16F/R32F.
    pub fn is_single_channel(self) -> bool {
        self.info().channels == 1
    }

    /// Bytes one `w` x `h` surface needs.
    pub fn surface_size(self, w: u32, h: u32) -> u64 {
        let (w, h) = (w as u64, h as u64);
        let i = self.info();
        match (i.block_bytes, i.pixel_bytes) {
            (Some(b), _) => w.div_ceil(4) * h.div_ceil(4) * b as u64,
            (None, Some(p)) => w * h * p as u64,
            (None, None) => 0,
        }
    }

    /// The GL constant name for this format.
    pub fn gl_name(self, srgb: bool) -> &'static str {
        use super::etc::Etc as E;
        use Format::*;
        match (self, srgb) {
            (Bc1, false) => "GL_COMPRESSED_RGB_S3TC_DXT1_EXT",
            (Bc1, true) => "GL_COMPRESSED_SRGB_S3TC_DXT1_EXT",
            (Bc1a, false) => "GL_COMPRESSED_RGBA_S3TC_DXT1_EXT",
            (Bc1a, true) => "GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT1_EXT",
            (Bc2, false) => "GL_COMPRESSED_RGBA_S3TC_DXT3_EXT",
            (Bc2, true) => "GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT3_EXT",
            (Bc3, false) => "GL_COMPRESSED_RGBA_S3TC_DXT5_EXT",
            (Bc3, true) => "GL_COMPRESSED_SRGB_ALPHA_S3TC_DXT5_EXT",
            (Bc4, _) => "GL_COMPRESSED_RED_RGTC1",
            (Bc4Snorm, _) => "GL_COMPRESSED_SIGNED_RED_RGTC1",
            (Bc5, _) => "GL_COMPRESSED_RG_RGTC2",
            (Bc5Snorm, _) => "GL_COMPRESSED_SIGNED_RG_RGTC2",
            (Bc6hUfloat, _) => "GL_COMPRESSED_RGB_BPTC_UNSIGNED_FLOAT",
            (Bc6hSfloat, _) => "GL_COMPRESSED_RGB_BPTC_SIGNED_FLOAT",
            (Bc7, false) => "GL_COMPRESSED_RGBA_BPTC_UNORM",
            (Bc7, true) => "GL_COMPRESSED_SRGB_ALPHA_BPTC_UNORM",
            (Etc(E::Rgb), false) => "GL_COMPRESSED_RGB8_ETC2",
            (Etc(E::Rgb), true) => "GL_COMPRESSED_SRGB8_ETC2",
            (Etc(E::Rgba1), false) => "GL_COMPRESSED_RGB8_PUNCHTHROUGH_ALPHA1_ETC2",
            (Etc(E::Rgba1), true) => "GL_COMPRESSED_SRGB8_PUNCHTHROUGH_ALPHA1_ETC2",
            (Etc(E::Rgba), false) => "GL_COMPRESSED_RGBA8_ETC2_EAC",
            (Etc(E::Rgba), true) => "GL_COMPRESSED_SRGB8_ALPHA8_ETC2_EAC",
            (Etc(E::R), _) => "GL_COMPRESSED_R11_EAC",
            (Etc(E::Rg), _) => "GL_COMPRESSED_RG11_EAC",
            (Rgba8, false) => "GL_RGBA8",
            (Rgba8, true) => "GL_SRGB8_ALPHA8",
            (Rgb8, false) => "GL_RGB8",
            (Rgb8, true) => "GL_SRGB8",
            (Rg8, _) => "GL_RG8",
            (R8, _) => "GL_R8",
            (R16f, _) => "GL_R16F",
            (Rg16f, _) => "GL_RG16F",
            (Rgb16f, _) => "GL_RGB16F",
            (Rgba16f, _) => "GL_RGBA16F",
            (R32f, _) => "GL_R32F",
            (Rg32f, _) => "GL_RG32F",
            (Rgb32f, _) => "GL_RGB32F",
            (Rgba32f, _) => "GL_RGBA32F",
        }
    }

    fn bcn(self) -> Option<bcn_decode::Format> {
        use bcn_decode::Format as B;
        Some(match self {
            Format::Bc1 => B::Bc1,
            Format::Bc1a => B::Bc1Alpha,
            Format::Bc2 => B::Bc2,
            Format::Bc3 => B::Bc3,
            Format::Bc4 => B::Bc4,
            Format::Bc4Snorm => B::Bc4Snorm,
            Format::Bc5 => B::Bc5,
            Format::Bc5Snorm => B::Bc5Snorm,
            Format::Bc6hUfloat => B::Bc6hUf16,
            Format::Bc6hSfloat => B::Bc6hSf16,
            Format::Bc7 => B::Bc7,
            _ => return None,
        })
    }
}

/// The parts of a KTX header that describe the image, plus its key/value notes.
#[derive(Clone, Debug)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    /// 1 for 2D textures.
    pub depth: u32,
    /// Array elements (1 for plain textures).
    pub layers: u32,
    /// 6 for cube maps.
    pub faces: u32,
    /// Mip levels the header claims.
    pub mip_count: u32,
    pub gl_type: u32,
    pub gl_format: u32,
    pub gl_internal: u32,
    pub gl_base_internal: u32,
    /// `None` for formats this module cannot decode.
    pub format: Option<Format>,
    pub srgb: bool,
    pub key_values: Vec<(String, String)>,
    /// Offset of the first mip's size field.
    data_offset: usize,
}

impl Header {
    /// Reads a header from the start of a KTX file (64 bytes plus the key/value block suffice).
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 64 || bytes[..12] != MAGIC {
            bail!("not a KTX 1.1 file");
        }
        let endianness = u32_at(bytes, 12)?;
        if endianness != 0x0403_0201 {
            bail!("unsupported KTX endianness 0x{endianness:08x}");
        }
        let gl_type = u32_at(bytes, 16)?;
        let gl_format = u32_at(bytes, 24)?;
        let gl_internal = u32_at(bytes, 28)?;
        let gl_base_internal = u32_at(bytes, 32)?;
        let width = u32_at(bytes, 36)?.max(1);
        let height = u32_at(bytes, 40)?.max(1);
        let depth = u32_at(bytes, 44)?.max(1);
        let layers = u32_at(bytes, 48)?.max(1);
        let faces = u32_at(bytes, 52)?.max(1);
        let mip_count = u32_at(bytes, 56)?.max(1);
        let kv_len = u32_at(bytes, 60)? as usize;
        if width > MAX_DIMENSION || height > MAX_DIMENSION || depth > MAX_DIMENSION {
            bail!("unsupported KTX size {width}x{height}x{depth}");
        }
        if faces != 1 && faces != 6 {
            bail!("KTX face count {faces} is neither 1 nor 6");
        }
        if layers.saturating_mul(faces).saturating_mul(depth) > MAX_SURFACES {
            bail!("KTX has too many surfaces ({layers} layers x {faces} faces x {depth} slices)");
        }
        let (format, srgb) = match Format::from_gl(gl_internal) {
            Some((f, s)) => (Some(f), s),
            None => (None, false),
        };
        let data_offset = 64usize.checked_add(kv_len).context("KTX key/value size overflows")?;
        let key_values = bytes.get(64..data_offset).map(parse_key_values).unwrap_or_default();
        Ok(Header {
            width,
            height,
            depth,
            layers,
            faces,
            mip_count,
            gl_type,
            gl_format,
            gl_internal,
            gl_base_internal,
            format,
            srgb,
            key_values,
            data_offset,
        })
    }

    /// Reads just the header of a file on disk.
    pub fn read(path: &Path) -> Result<Self> {
        use std::io::Read;
        let mut file = crate::files::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut buf = vec![0u8; 64];
        file.read_exact(&mut buf).with_context(|| format!("reading {}", path.display()))?;
        let kv = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
        // Key/value blocks are small; anything huge is corrupt, read what we can.
        let kv = kv.min(64 * 1024);
        buf.resize(64 + kv, 0);
        let got = file.read(&mut buf[64..]).unwrap_or(0);
        buf.truncate(64 + got);
        Header::parse(&buf).with_context(|| format!("reading {}", path.display()))
    }

    pub fn value(&self, key: &str) -> Option<&str> {
        self.key_values.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Kram's per-channel note, e.g. `Alb.ra,Alb.ga,Alb.ba,Alb.a` (premultiplied albedo).
    pub fn kram_channels(&self) -> Option<&str> {
        self.value("KramChannels")
    }

    /// Kram wrote premultiplied colour (`Alb.ra`).
    pub fn premultiplied(&self) -> bool {
        self.kram_channels().is_some_and(|c| c.contains(".ra"))
    }

    /// Array layers x faces x depth slices at mip 0.
    pub fn surfaces(&self) -> u32 {
        self.layers * self.faces * self.depth
    }

    pub fn is_cube(&self) -> bool {
        self.faces == 6
    }

    pub fn is_array(&self) -> bool {
        self.layers > 1
    }

    /// A complete mip chain down to 1x1.
    pub fn full_mip_count(&self) -> u32 {
        32 - self.width.max(self.height).max(self.depth).leading_zeros()
    }

    /// Size of mip `level` (clamped to 1).
    pub fn mip_size(&self, level: u32) -> (u32, u32) {
        let s = |v: u32| v.checked_shr(level).unwrap_or(0).max(1);
        (s(self.width), s(self.height))
    }

    /// GPU memory the claimed mip chain occupies in its stored format.
    pub fn memory_bytes(&self) -> u64 {
        let Some(format) = self.format else {
            return 0;
        };
        (0..self.mip_count.min(MAX_MIPS))
            .map(|l| {
                let (w, h) = self.mip_size(l);
                let d = self.depth.checked_shr(l).unwrap_or(0).max(1) as u64;
                format.surface_size(w, h) * d * (self.layers * self.faces) as u64
            })
            .sum()
    }

    /// Format label with an sRGB marker, e.g. `BC7 sRGB`, or the raw GL value.
    pub fn format_label(&self) -> String {
        match self.format {
            Some(f) if self.srgb => format!("{} sRGB", f.label()),
            Some(f) => f.label().to_string(),
            None => format!("GL 0x{:04X}", self.gl_internal),
        }
    }

    /// The GL internal format's name, or its hex value.
    pub fn gl_internal_name(&self) -> String {
        match self.format {
            Some(f) => f.gl_name(self.srgb).to_string(),
            None => format!("0x{:04X}", self.gl_internal),
        }
    }
}

/// KTX key/value pairs: `u32 size`, `key\0value\0`, padded to 4 bytes.
fn parse_key_values(block: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 4 <= block.len() && out.len() < 256 {
        let Ok(size) = u32_at(block, off) else { break };
        let size = size as usize;
        let Some(entry) = off.checked_add(4).and_then(|s| s.checked_add(size).map(|e| (s, e))).and_then(|(s, e)| block.get(s..e))
        else {
            break;
        };
        let mut parts = entry.splitn(2, |&b| b == 0);
        let key = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
        let value = parts.next().unwrap_or_default();
        let value = value.strip_suffix(&[0]).unwrap_or(value);
        let value = String::from_utf8_lossy(value).trim_end_matches('\0').to_string();
        if !key.is_empty() {
            out.push((key, value));
        }
        off = off + 4 + size.div_ceil(4) * 4;
    }
    out
}

/// One stored mip level: its size and where each surface's bytes are.
#[derive(Clone, Debug)]
pub struct Mip {
    pub width: u32,
    pub height: u32,
    /// Byte ranges into the texture's data, ordered layer, face, depth slice.
    surfaces: Vec<Range<usize>>,
}

impl Mip {
    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }
}

/// A whole KTX file: header, every stored mip and every surface of each mip.
#[derive(Clone, Debug)]
pub struct Texture {
    pub header: Header,
    /// Stored mips, largest first; always at least one. Truncated files keep
    /// the complete levels they have.
    pub mips: Vec<Mip>,
    data: Vec<u8>,
}

/// A decoded surface. 8-bit formats decode to bytes, float and signed formats to `f32`.
#[derive(Clone, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
}

#[derive(Clone, Debug)]
pub enum Pixels {
    /// RGBA8, channels as stored: one-channel data is `(r, 0, 0, 255)`, two-channel `(r, g, 0, 255)`.
    Rgba8(Vec<u8>),
    /// RGBA f32: HDR values for BC6H and float formats, -1..1 for signed formats.
    RgbaF32(Vec<f32>),
}

impl Texture {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = crate::files::read(path).with_context(|| format!("reading {}", path.display()))?;
        Texture::parse(bytes).with_context(|| format!("decoding {}", path.display()))
    }

    /// Parses a KTX 1.1 file, locating every mip and surface.
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let header = Header::parse(&bytes)?;
        let Some(format) = header.format else {
            bail!("unsupported KTX format 0x{:04x}", header.gl_internal);
        };
        let per_mip_surfaces = |level: u32| {
            let d = header.depth.checked_shr(level).unwrap_or(0).max(1);
            (header.layers * header.faces * d) as usize
        };
        // Non-array cube maps store imageSize per face, each face padded to 4 bytes.
        let cube_per_face = header.faces == 6 && u32_at(&bytes, 48).map(|l| l == 0).unwrap_or(true);

        let mut mips = Vec::new();
        let mut off = header.data_offset;
        for level in 0..header.mip_count.min(MAX_MIPS) {
            let (w, h) = header.mip_size(level);
            let need = format.surface_size(w, h);
            let count = per_mip_surfaces(level);
            let image_size = match u32_at(&bytes, off) {
                Ok(s) => s as u64,
                Err(e) if level == 0 => return Err(e.context("KTX mip 0 missing")),
                Err(_) => break,
            };
            off += 4;
            let mut surfaces = Vec::with_capacity(count);
            let mut ok = true;
            if cube_per_face {
                // Each face: `image_size` bytes, padded to 4.
                let mut face_off = off;
                for _ in 0..count {
                    let end = (face_off as u64).checked_add(need);
                    match end.filter(|&e| image_size >= need && e <= bytes.len() as u64) {
                        Some(e) => surfaces.push(face_off..e as usize),
                        None => {
                            ok = false;
                            break;
                        }
                    }
                    face_off = face_off.saturating_add((image_size as usize).div_ceil(4) * 4);
                }
                off = face_off;
            } else {
                let total = need.saturating_mul(count as u64);
                if image_size < total || (off as u64).saturating_add(image_size) > bytes.len() as u64 {
                    ok = false;
                } else {
                    for i in 0..count {
                        let s = off + i * need as usize;
                        surfaces.push(s..s + need as usize);
                    }
                    off = off.saturating_add((image_size as usize).div_ceil(4) * 4);
                }
            }
            if !ok {
                if level == 0 {
                    bail!(
                        "KTX mip 0 data too short for {}x{} x{count}: {} bytes per surface needed",
                        header.width,
                        header.height,
                        need
                    );
                }
                break;
            }
            mips.push(Mip { width: w, height: h, surfaces });
        }
        Ok(Texture { header, mips, data: bytes })
    }

    pub fn format(&self) -> Format {
        // `parse` refuses unknown formats.
        self.header.format.unwrap_or(Format::Rgba8)
    }

    /// Surfaces per mip at mip 0 (layers x faces x depth).
    pub fn surface_count(&self) -> usize {
        self.mips.first().map(Mip::surface_count).unwrap_or(0)
    }

    /// The stored bytes of one surface.
    pub fn raw_surface(&self, mip: usize, surface: usize) -> Option<&[u8]> {
        let r = self.mips.get(mip)?.surfaces.get(surface)?.clone();
        self.data.get(r)
    }

    /// Decodes one surface of one mip.
    pub fn decode(&self, mip: usize, surface: usize) -> Result<Image> {
        let m = self.mips.get(mip).with_context(|| format!("mip {mip} not stored ({} available)", self.mips.len()))?;
        let src = self
            .raw_surface(mip, surface)
            .with_context(|| format!("surface {surface} not stored ({} available)", m.surfaces.len()))?;
        decode_surface(self.format(), m.width, m.height, src)
    }

    /// Decodes every stored mip and surface: `result[mip][surface]`.
    pub fn decode_all(&self) -> Result<Vec<Vec<Image>>> {
        (0..self.mips.len())
            .map(|m| (0..self.mips[m].surfaces.len()).map(|s| self.decode(m, s)).collect())
            .collect()
    }

    /// Human label for surface `i`: `Layer 2`, `+X`, `Slice 3`...
    pub fn surface_label(&self, i: usize) -> String {
        surface_label(&self.header, i)
    }
}

/// Human label for surface `i` of a texture with `header`.
pub fn surface_label(header: &Header, i: usize) -> String {
    const FACES: [&str; 6] = ["+X", "-X", "+Y", "-Y", "+Z", "-Z"];
    let depth = header.depth.max(1) as usize;
    let faces = header.faces.max(1) as usize;
    let slice = i % depth;
    let face = (i / depth) % faces;
    let layer = i / depth / faces;
    let mut parts = Vec::new();
    if header.layers > 1 {
        parts.push(format!("Layer {layer}"));
    }
    if faces == 6 {
        parts.push(format!("Face {}", FACES[face]));
    }
    if depth > 1 {
        parts.push(format!("Slice {slice}"));
    }
    if parts.is_empty() { "Surface 0".to_string() } else { parts.join(" · ") }
}

/// Decodes `src` (one `w` x `h` surface of `format`).
pub fn decode_surface(format: Format, w: u32, h: u32, src: &[u8]) -> Result<Image> {
    let need = format.surface_size(w, h);
    if (src.len() as u64) < need {
        bail!("surface data too short: {} bytes, {need} needed", src.len());
    }
    let px = w as u64 * h as u64;
    if px * 16 > MAX_DECODED_BYTES {
        bail!("{w}x{h} is too large to decode");
    }
    let (wu, hu) = (w as usize, h as usize);
    let n = wu * hu;
    let pixels = if format.is_float() {
        let mut out = vec![0f32; n * 4];
        match format.bcn() {
            Some(f) => bcn_decode::decode_rgba_f32(f, src, wu, hu, &mut out)
                .map_err(|e| anyhow::anyhow!("BC decode failed: {e:?}"))?,
            None => decode_float(format, src, &mut out),
        }
        Pixels::RgbaF32(out)
    } else {
        let mut out = vec![0u8; n * 4];
        match format.bcn() {
            Some(f) => {
                bcn_decode::decode_rgba8(f, src, wu, hu, &mut out).map_err(|e| anyhow::anyhow!("BC decode failed: {e:?}"))?
            }
            None => {
                let o = out.as_chunks_mut::<4>().0;
                match format {
                    Format::Etc(e) => e.decode_rgba8(src, wu, hu, &mut out)?,
                    Format::Rgba8 => out.copy_from_slice(&src[..n * 4]),
                    Format::Rgb8 => {
                        for (p, s) in o.iter_mut().zip(src.as_chunks::<3>().0) {
                            *p = [s[0], s[1], s[2], 255];
                        }
                    }
                    Format::Rg8 => {
                        for (p, s) in o.iter_mut().zip(src.as_chunks::<2>().0) {
                            *p = [s[0], s[1], 0, 255];
                        }
                    }
                    _ => {
                        for (p, &r) in o.iter_mut().zip(src) {
                            *p = [r, 0, 0, 255];
                        }
                    }
                }
            }
        }
        Pixels::Rgba8(out)
    };
    Ok(Image { width: w, height: h, pixels })
}

fn decode_float(format: Format, src: &[u8], out: &mut [f32]) {
    let info = format.info();
    let channels = info.channels as usize;
    let half = info.pixel_bytes.unwrap_or(0) as usize == channels * 2;
    let comp = if half { 2 } else { 4 };
    let stride = channels * comp;
    for (px, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(src.chunks_exact(stride)) {
        *px = [0.0, 0.0, 0.0, 1.0];
        for c in 0..channels {
            let b = &s[c * comp..c * comp + comp];
            px[c] = if half {
                half::f16::from_bits(u16::from_le_bytes([b[0], b[1]])).to_f32()
            } else {
                f32::from_le_bytes([b[0], b[1], b[2], b[3]])
            };
        }
    }
}

impl Image {
    pub fn new_rgba8(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        if rgba.len() as u64 != width as u64 * height as u64 * 4 {
            bail!("{} bytes is not a {width}x{height} RGBA8 image", rgba.len());
        }
        Ok(Image { width, height, pixels: Pixels::Rgba8(rgba) })
    }

    pub fn is_float(&self) -> bool {
        matches!(self.pixels, Pixels::RgbaF32(_))
    }

    /// RGBA8: bytes as stored, floats clamped to 0..1 (signed values mapped from -1..1 when `signed`).
    pub fn to_rgba8(&self) -> Vec<u8> {
        match &self.pixels {
            Pixels::Rgba8(v) => v.clone(),
            Pixels::RgbaF32(v) => v.iter().map(|&f| (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect(),
        }
    }

    /// RGBA8 with signed (-1..1) data remapped to 0..255 so it can be viewed.
    pub fn to_rgba8_signed(&self) -> Vec<u8> {
        match &self.pixels {
            Pixels::Rgba8(v) => v.clone(),
            Pixels::RgbaF32(v) => v
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| {
                    let m = |f: f32| ((f.clamp(-1.0, 1.0) * 0.5 + 0.5) * 255.0 + 0.5) as u8;
                    [m(p[0]), m(p[1]), m(p[2]), (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8]
                })
                .collect(),
        }
    }

    /// RGBA16 (0..65535): 8-bit values are widened exactly (`v * 257`), floats clamped to 0..1.
    pub fn to_rgba16(&self) -> Vec<u16> {
        match &self.pixels {
            Pixels::Rgba8(v) => v.iter().map(|&b| b as u16 * 257).collect(),
            Pixels::RgbaF32(v) => v.iter().map(|&f| (f.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16).collect(),
        }
    }

    /// The pixel at `(x, y)` as 0..1 floats (raw floats for float images).
    pub fn pixel(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        match &self.pixels {
            Pixels::Rgba8(v) => v.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]].map(|c| c as f32 / 255.0)),
            Pixels::RgbaF32(v) => v.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]]),
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod scan;

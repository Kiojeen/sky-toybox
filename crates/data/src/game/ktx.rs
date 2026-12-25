//! KTX 1.1 textures as shipped by Sky (BC1/2/3/4/5/7, RGBA8, R8; ETC2 and EAC in its
//! Android version), with their mip chains.
//!
//! Two ways in, one parser underneath ([`parse`] -> [`KtxImage`]):
//! * GPU upload (Sky Map Loader): [`prepare_upload`] picks the best
//!   representation: the compressed mip chain when the device takes it ([`Packed`]) and
//!   the file carries full mips, otherwise a CPU-decoded RGBA8 image with a
//!   generated, gamma-correct mip chain. Missing mips were the main cause of
//!   shimmering, noisy textures at distance.
//! * CPU decode (Sky Kid Studio): [`decode_ktx_bytes`] / [`load_ktx_file`] give a
//!   [`DecodedImage`] (mip 0 as RGBA8, channels exactly as the BC decoder wrote
//!   them, plus `is_single_channel` for BC4/R8 masks) with sampling and
//!   icon-cropping helpers.
//!
//! Sizes in the header are checked against the payload before anything is
//! allocated; corrupt files give an error, never a panic.

use anyhow::{Context, Result, bail};
use super::etc::Etc;
use bcn_decode::Format;
use crate::bytes::u32_at;
use crate::srgb::{linear_to_srgb, srgb_to_linear};
use std::path::Path;

const MAGIC: [u8; 12] = [0xAB, b'K', b'T', b'X', b' ', b'1', b'1', 0xBB, b'\r', b'\n', 0x1A, b'\n'];
const MAX_DIMENSION: u32 = 16384;
const MAX_MIPS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Bc1 { alpha: bool },
    Bc2,
    Bc3,
    Bc4,
    Bc4Snorm,
    Bc5,
    Bc5Snorm,
    Bc7,
    Etc(Etc),
    Rgba8,
    /// Uncompressed single channel (`GL_R8`).
    R8,
}

impl Codec {
    /// The GL internal format this codec is read from (sRGB variants map to the same codec).
    pub fn from_gl(gl_format: u32) -> Option<(Codec, bool)> {
        Some(match gl_format {
            0x8E8D => (Codec::Bc7, true),
            0x8E8C => (Codec::Bc7, false),
            0x8DBB => (Codec::Bc4, false),
            0x8DBC => (Codec::Bc4Snorm, false),
            0x8DBD => (Codec::Bc5, false),
            0x8DBE => (Codec::Bc5Snorm, false),
            0x83F0 => (Codec::Bc1 { alpha: false }, false),
            0x83F1 => (Codec::Bc1 { alpha: true }, false),
            0x8C4C => (Codec::Bc1 { alpha: false }, true),
            0x8C4D => (Codec::Bc1 { alpha: true }, true),
            0x83F2 => (Codec::Bc2, false),
            0x8C4E => (Codec::Bc2, true),
            0x83F3 => (Codec::Bc3, false),
            0x8C4F => (Codec::Bc3, true),
            0x8058 => (Codec::Rgba8, false),
            0x8C43 => (Codec::Rgba8, true),
            0x8229 => (Codec::R8, false),
            _ => return Etc::from_gl(gl_format).map(|(e, srgb)| (Codec::Etc(e), srgb)),
        })
    }

    /// One-channel data (masks, sheens): BC4, EAC and R8.
    pub fn is_single_channel(self) -> bool {
        matches!(self, Codec::Bc4 | Codec::Bc4Snorm | Codec::Etc(Etc::R) | Codec::R8)
    }

    pub fn block_bytes(self) -> Option<u64> {
        match self {
            Codec::Bc1 { .. } | Codec::Bc4 | Codec::Bc4Snorm => Some(8),
            Codec::Etc(e) => Some(e.block_bytes() as u64),
            Codec::Rgba8 | Codec::R8 => None,
            _ => Some(16),
        }
    }

    fn bcn(self) -> Option<Format> {
        Some(match self {
            Codec::Bc1 { alpha: false } => Format::Bc1,
            Codec::Bc1 { alpha: true } => Format::Bc1Alpha,
            Codec::Bc2 => Format::Bc2,
            Codec::Bc3 => Format::Bc3,
            Codec::Bc4 => Format::Bc4,
            Codec::Bc4Snorm => Format::Bc4Snorm,
            Codec::Bc5 => Format::Bc5,
            Codec::Bc5Snorm => Format::Bc5Snorm,
            Codec::Bc7 => Format::Bc7,
            Codec::Etc(_) | Codec::Rgba8 | Codec::R8 => return None,
        })
    }

    /// Decodes a surface of whole or cut-off blocks. False for formats that have none.
    fn decode_blocks(self, src: &[u8], w: usize, h: usize, out: &mut [u8]) -> Result<bool> {
        if let Codec::Etc(e) = self {
            e.decode_rgba8(src, w, h, out)?;
        } else if let Some(fmt) = self.bcn() {
            bcn_decode::decode_rgba8(fmt, src, w, h, out).map_err(|e| anyhow::anyhow!("BC decode failed: {e:?}"))?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }
}

/// The packed textures a device takes as they are in the files. The PC game has BC, which few
/// phones read; its Android version has ETC2, which few computers do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Packed {
    pub bc: bool,
    pub etc2: bool,
}

impl Packed {
    pub const ALL: Packed = Packed { bc: true, etc2: true };

    pub fn of(features: wgpu::Features) -> Self {
        Packed {
            bc: features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            etc2: features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2),
        }
    }

    pub fn takes(self, codec: Codec) -> bool {
        match codec {
            Codec::Etc(_) => self.etc2,
            Codec::Rgba8 | Codec::R8 => true,
            _ => self.bc,
        }
    }
}

/// Bytes one mip level of `codec` needs at `w` x `h`.
pub fn level_size(codec: Codec, w: u32, h: u32) -> u64 {
    let (w, h) = (w as u64, h as u64);
    match codec {
        Codec::Rgba8 => w * h * 4,
        Codec::R8 => w * h,
        _ => w.div_ceil(4) * h.div_ceil(4) * codec.block_bytes().unwrap_or(16),
    }
}

#[derive(Clone)]
pub struct KtxImage {
    pub width: u32,
    pub height: u32,
    pub codec: Codec,
    pub srgb: bool,
    /// Raw bytes for each stored mip level, largest first. Always at least one.
    pub levels: Vec<Vec<u8>>,
}

impl KtxImage {
    pub fn is_single_channel(&self) -> bool {
        self.codec.is_single_channel()
    }
}

/// Image data ready for `queue.write_texture`, one entry per mip.
pub struct Upload {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub levels: Vec<Vec<u8>>,
}

pub fn load(path: &Path) -> Result<KtxImage> {
    let bytes = crate::files::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&bytes).with_context(|| format!("decoding {}", path.display()))
}

pub fn parse(bytes: &[u8]) -> Result<KtxImage> {
    if bytes.len() < 64 || bytes[..12] != MAGIC {
        bail!("not a KTX 1.1 file");
    }
    let endianness = u32_at(bytes, 12)?;
    if endianness != 0x0403_0201 {
        bail!("unsupported KTX endianness 0x{endianness:08x}");
    }
    let gl_format = u32_at(bytes, 28)?;
    let width = u32_at(bytes, 36)?.max(1);
    let height = u32_at(bytes, 40)?.max(1);
    let faces = u32_at(bytes, 52)?.max(1);
    let mips = u32_at(bytes, 56)?.max(1);
    let kv = u32_at(bytes, 60)? as usize;
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        bail!("unsupported KTX size {width}x{height}");
    }
    let Some((codec, srgb)) = Codec::from_gl(gl_format) else {
        bail!("unsupported KTX format 0x{gl_format:04x}");
    };

    let mut levels = Vec::with_capacity(mips.min(MAX_MIPS) as usize);
    let mut off = 64usize.checked_add(kv).context("KTX key/value size overflows")?;
    // Cube maps and arrays: only the first face of mip 0 is kept.
    let mip_count = if faces == 1 { mips.min(MAX_MIPS) } else { 1 };
    for level in 0..mip_count {
        let (w, h) = ((width >> level).max(1), (height >> level).max(1));
        let need = level_size(codec, w, h);
        let size = match u32_at(bytes, off) {
            Ok(s) => s as usize,
            Err(e) if level == 0 => return Err(e.context("KTX mip 0 missing")),
            Err(_) => break,
        };
        off += 4;
        let Some(data) = off.checked_add(size).and_then(|end| bytes.get(off..end)) else {
            if level == 0 {
                bail!("KTX mip 0 data truncated");
            }
            break;
        };
        if (size as u64) < need {
            if level == 0 {
                bail!("KTX mip 0 data too short for {width}x{height}: got {size}, expected {need}");
            }
            break;
        }
        levels.push(data[..need as usize].to_vec());
        off += size.div_ceil(4) * 4;
    }
    Ok(KtxImage { width, height, codec, srgb, levels })
}

fn wgpu_format(codec: Codec, srgb: bool) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as F;
    Some(match (codec, srgb) {
        (Codec::Bc1 { .. }, false) => F::Bc1RgbaUnorm,
        (Codec::Bc1 { .. }, true) => F::Bc1RgbaUnormSrgb,
        (Codec::Bc2, false) => F::Bc2RgbaUnorm,
        (Codec::Bc2, true) => F::Bc2RgbaUnormSrgb,
        (Codec::Bc3, false) => F::Bc3RgbaUnorm,
        (Codec::Bc3, true) => F::Bc3RgbaUnormSrgb,
        (Codec::Bc7, false) => F::Bc7RgbaUnorm,
        (Codec::Bc7, true) => F::Bc7RgbaUnormSrgb,
        (Codec::Bc5, _) => F::Bc5RgUnorm,
        (Codec::Bc5Snorm, _) => F::Bc5RgSnorm,
        (Codec::Etc(e), _) if e != Etc::R => e.wgpu(srgb),
        // Single-channel data is expanded to grey RGBA so every shader can sample `.rgb`/`.a` alike.
        _ => return None,
    })
}

fn full_mip_count(w: u32, h: u32) -> usize {
    32 - w.max(h).leading_zeros() as usize
}

/// The texture to upload for `img`: its own packed mip chain when the device takes it and
/// the chain is complete and block aligned, otherwise RGBA8 with generated mips.
pub fn prepare_upload(img: &KtxImage, packed: Packed) -> Result<Upload> {
    let full_chain = img.levels.len() >= full_mip_count(img.width, img.height);
    let block_aligned = img.width.is_multiple_of(4) && img.height.is_multiple_of(4);
    if let Some(format) = wgpu_format(img.codec, img.srgb)
        && packed.takes(img.codec)
        && full_chain
        && block_aligned
    {
        return Ok(Upload { width: img.width, height: img.height, format, levels: img.levels.clone() });
    }

    let rgba = decode_rgba(img)?;
    let format = if img.srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
    Ok(Upload { width: img.width, height: img.height, format, levels: build_mips(rgba, img.width, img.height, img.srgb) })
}

/// Decodes mip 0 to RGBA8 exactly as stored: BC4 gives `(r, 0, 0, 255)`, BC5
/// `(r, g, 0, 255)`, R8 `(r, 0, 0, 255)`.
pub fn decode_rgba_raw(img: &KtxImage) -> Result<Vec<u8>> {
    let (w, h) = (img.width as usize, img.height as usize);
    let src = img.levels.first().context("KTX has no image data")?;
    if (src.len() as u64) < level_size(img.codec, img.width, img.height) {
        bail!("KTX mip 0 data too short");
    }
    let mut out = vec![0u8; w * h * 4];
    if img.codec.decode_blocks(src, w, h, &mut out)? {
        return Ok(out);
    }
    if img.codec == Codec::R8 {
        for (px, &r) in out.as_chunks_mut::<4>().0.iter_mut().zip(src) {
            *px = [r, 0, 0, 255];
        }
    } else {
        let n = out.len();
        out.copy_from_slice(&src[..n]);
    }
    Ok(out)
}

/// Decodes the part of mip 0 at `x`, `y` of size `w` x `h` as [`decode_rgba_raw`] would,
/// touching only the blocks under it. Parts outside the image are transparent.
pub fn decode_region(img: &KtxImage, x: u32, y: u32, w: u32, h: u32) -> Result<Vec<u8>> {
    let src = img.levels.first().context("KTX has no image data")?;
    if w > img.width || h > img.height {
        bail!("region {w}x{h} is larger than the image");
    }
    let (x, y) = (x.min(img.width - w), y.min(img.height - h));
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let Some(block) = img.codec.block_bytes() else {
        let step = if img.codec == Codec::R8 { 1 } else { 4 };
        for row in 0..h {
            for col in 0..w {
                let s = ((y + row) as usize * img.width as usize + (x + col) as usize) * step;
                let o = (row * w + col) as usize * 4;
                match src.get(s..s + step) {
                    Some([r]) => out[o..o + 4].copy_from_slice(&[*r, 0, 0, 255]),
                    Some(px) => out[o..o + 4].copy_from_slice(px),
                    None => {}
                }
            }
        }
        return Ok(out);
    };
    let (bx0, by0) = (x / 4, y / 4);
    let (bx1, by1) = ((x + w).div_ceil(4), (y + h).div_ceil(4));
    let (bw, bh) = ((bx1 - bx0) as usize, (by1 - by0) as usize);
    let stride = img.width.div_ceil(4) as usize * block as usize;
    let mut blocks = Vec::with_capacity(bw * bh * block as usize);
    for by in by0 as usize..by1 as usize {
        let s = by * stride + bx0 as usize * block as usize;
        blocks.extend_from_slice(src.get(s..s + bw * block as usize).context("KTX mip 0 data too short")?);
    }
    let mut px = vec![0u8; bw * bh * 64];
    img.codec.decode_blocks(&blocks, bw * 4, bh * 4, &mut px)?;
    for row in 0..h as usize {
        let s = ((row + (y - by0 * 4) as usize) * bw * 4 + (x - bx0 * 4) as usize) * 4;
        let o = row * w as usize * 4;
        out[o..o + w as usize * 4].copy_from_slice(&px[s..s + w as usize * 4]);
    }
    Ok(out)
}

/// Decodes mip 0 to RGBA8 for display: single-channel data is spread to grey
/// with matching alpha, everything else as [`decode_rgba_raw`].
pub fn decode_rgba(img: &KtxImage) -> Result<Vec<u8>> {
    let mut out = decode_rgba_raw(img)?;
    if matches!(img.codec, Codec::Bc4 | Codec::Etc(Etc::R) | Codec::R8) {
        for px in out.as_chunks_mut::<4>().0 {
            *px = [px[0]; 4];
        }
    }
    Ok(out)
}

fn srgb_to_linear_table() -> [f32; 256] {
    std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0))
}

fn linear_to_srgb_byte(v: f32) -> u8 {
    (linear_to_srgb(v) * 255.0 + 0.5) as u8
}

/// 2x2 box-filtered mip chain; colour channels are averaged in linear space for sRGB data.
pub fn build_mips(level0: Vec<u8>, width: u32, height: u32, srgb: bool) -> Vec<Vec<u8>> {
    let lut = srgb_to_linear_table();
    let mut levels = vec![level0];
    let (mut w, mut h) = (width as usize, height as usize);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let prev = levels.last().expect("at least one level");
        if prev.len() < w * h * 4 {
            break;
        }
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    let p = &prev[(sy * w + sx) * 4..][..4];
                    for c in 0..3 {
                        acc[c] += if srgb { lut[p[c] as usize] } else { p[c] as f32 / 255.0 };
                    }
                    acc[3] += p[3] as f32 / 255.0;
                }
                let o = &mut next[(y * nw + x) * 4..][..4];
                for c in 0..3 {
                    let v = acc[c] * 0.25;
                    o[c] = if srgb { linear_to_srgb_byte(v) } else { (v * 255.0 + 0.5) as u8 };
                }
                o[3] = (acc[3] * 0.25 * 255.0 + 0.5) as u8;
            }
        }
        levels.push(next);
        (w, h) = (nw, nh);
    }
    levels
}

// --- CPU-side images (Sky Kid Studio) ------------------------------------------

/// Mip 0 of a KTX decoded to RGBA8, as Sky Kid Studio's `data::ktx::DecodedImage`.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub srgb: bool,
    /// BC4 / R8 data: only the red channel is meaningful.
    pub is_single_channel: bool,
    pub rgba: Vec<u8>,
}

pub fn load_ktx_file(path: &Path) -> Result<DecodedImage> {
    let bytes = crate::files::read(path).with_context(|| format!("failed to read KTX file {}", path.display()))?;
    decode_ktx_bytes(&bytes).with_context(|| format!("failed to decode KTX file {}", path.display()))
}

pub fn decode_ktx_bytes(bytes: &[u8]) -> Result<DecodedImage> {
    let img = parse(bytes)?;
    Ok(DecodedImage {
        width: img.width,
        height: img.height,
        srgb: img.srgb,
        is_single_channel: img.is_single_channel(),
        rgba: decode_rgba_raw(&img)?,
    })
}

impl DecodedImage {
    /// Sample bilinearly at normalized (u, v), wrapping, returning 0..1 RGBA as stored.
    pub fn sample_rgba(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [1.0; 4];
        }
        let u = u.rem_euclid(1.0);
        let v = v.rem_euclid(1.0);
        let fx = u * self.width.saturating_sub(1) as f32;
        let fy = v * self.height.saturating_sub(1) as f32;
        let x0 = (fx.floor() as u32).min(self.width - 1);
        let y0 = (fy.floor() as u32).min(self.height - 1);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let (p00, p10, p01, p11) = (self.pixel(x0, y0), self.pixel(x1, y0), self.pixel(x0, y1), self.pixel(x1, y1));
        std::array::from_fn(|c| {
            let top = p00[c] * (1.0 - tx) + p10[c] * tx;
            let bot = p01[c] * (1.0 - tx) + p11[c] * tx;
            top * (1.0 - ty) + bot * ty
        })
    }

    fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        let idx = (y as usize * self.width as usize + x as usize) * 4;
        match self.rgba.get(idx..idx + 4) {
            Some(p) => [p[0], p[1], p[2], p[3]].map(|c| c as f32 / 255.0),
            None => [1.0; 4],
        }
    }

    /// Crop a UV rectangle `[u0, v0, u1, v1]` into an `egui::ColorImage` for icon thumbnails,
    /// tinting single-channel BC4/R8 atlas masks with `tint` instead of showing the raw red channel.
    pub fn crop_uv_to_tinted_color_image(&self, uv: [f32; 4], tint: [u8; 3]) -> egui::ColorImage {
        let px = |t: f32, size: u32| ((t * size as f32).round() as i64).clamp(0, size as i64) as u32;
        let (x0, y0) = (px(uv[0], self.width), px(uv[1], self.height));
        let (x1, y1) = (px(uv[2], self.width), px(uv[3], self.height));
        let cw = x1.saturating_sub(x0).max(1);
        let ch = y1.saturating_sub(y0).max(1);
        let mut pixels = Vec::with_capacity(cw as usize * ch as usize * 4);
        for y in y0..y0 + ch {
            for x in x0..x0 + cw {
                let sy = y.min(self.height.saturating_sub(1)) as usize;
                let sx = x.min(self.width.saturating_sub(1)) as usize;
                let idx = (sy * self.width as usize + sx) * 4;
                let Some(src) = self.rgba.get(idx..idx + 4) else {
                    pixels.extend_from_slice(&[0, 0, 0, 0]);
                    continue;
                };
                if self.is_single_channel {
                    // Match Sky's TguiBox UI shader: interior darker line/crease cuts
                    // mix toward a deep outline shade while preserving solid opacity.
                    let m = src[0] as f32 / 255.0;
                    let alpha = (m.powf(0.55).clamp(0.0, 1.0) * 255.0).round() as u8;
                    let shade = 0.28 + 0.72 * m.powf(2.4);
                    pixels.extend_from_slice(&[
                        (tint[0] as f32 * shade).round() as u8,
                        (tint[1] as f32 * shade).round() as u8,
                        (tint[2] as f32 * shade).round() as u8,
                        alpha,
                    ]);
                } else {
                    pixels.extend_from_slice(src);
                }
            }
        }
        egui::ColorImage::from_rgba_unmultiplied([cw as usize, ch as usize], &pixels)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    const BC: Packed = Packed { bc: true, etc2: false };

    fn ktx(gl: u32, w: u32, h: u32, mips: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[..12].copy_from_slice(&MAGIC);
        b[12..16].copy_from_slice(&0x0403_0201u32.to_le_bytes());
        b[28..32].copy_from_slice(&gl.to_le_bytes());
        b[36..40].copy_from_slice(&w.to_le_bytes());
        b[40..44].copy_from_slice(&h.to_le_bytes());
        b[52..56].copy_from_slice(&1u32.to_le_bytes());
        b[56..60].copy_from_slice(&(mips.len() as u32).to_le_bytes());
        for m in mips {
            b.extend_from_slice(&(m.len() as u32).to_le_bytes());
            b.extend_from_slice(m);
            b.resize(b.len().div_ceil(4) * 4, 0);
        }
        b
    }

    #[test]
    fn mip_chain_reaches_one_pixel() {
        let levels = build_mips(vec![255; 8 * 4 * 4], 8, 4, true);
        assert_eq!(levels.len(), 4);
        assert_eq!(levels.last().unwrap().len(), 4);
        assert_eq!(levels[1][0], 255);
    }

    #[test]
    fn a_region_matches_the_whole_decode() {
        // BC4 blocks with varied content: 32x16 px.
        let (w, h) = (32u32, 16u32);
        let data: Vec<u8> = (0..(w / 4 * h / 4) * 8).map(|i| (i * 37 % 251) as u8).collect();
        let img = parse(&ktx(0x8DBB, w, h, &[data])).unwrap();
        let whole = decode_rgba_raw(&img).unwrap();
        let (x, y, rw, rh) = (5, 3, 14, 9);
        let part = decode_region(&img, x, y, rw, rh).unwrap();
        for r in 0..rh {
            for c in 0..rw {
                let a = ((y + r) * w + x + c) as usize * 4;
                let b = (r * rw + c) as usize * 4;
                assert_eq!(whole[a..a + 4], part[b..b + 4], "{c},{r}");
            }
        }
        assert!(decode_region(&img, 0, 0, 64, 4).is_err());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(&[0u8; 10]).is_err());
        let mut fake = MAGIC.to_vec();
        fake.resize(80, 0xff);
        assert!(parse(&fake).is_err());
    }

    #[test]
    fn oversized_dimensions_with_tiny_payload_return_err() {
        let mut b = vec![0u8; 80];
        b[..12].copy_from_slice(&MAGIC);
        b[12..16].copy_from_slice(&0x04030201u32.to_le_bytes());
        b[28..32].copy_from_slice(&0x8058u32.to_le_bytes());
        b[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
        b[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        b[64..68].copy_from_slice(&8u32.to_le_bytes());
        assert!(decode_ktx_bytes(&b).is_err());
        b[28..32].copy_from_slice(&0x8E8Cu32.to_le_bytes());
        assert!(decode_ktx_bytes(&b).is_err());
        // Plausible size, payload too short.
        b[36..40].copy_from_slice(&64u32.to_le_bytes());
        b[40..44].copy_from_slice(&64u32.to_le_bytes());
        assert!(decode_ktx_bytes(&b).is_err());
        assert!(decode_ktx_bytes(&[0u8; 10]).is_err());
    }

    #[test]
    fn rgba_with_partial_mip_chain_keeps_what_is_there() {
        let mip0 = vec![10u8; 4 * 4 * 4];
        let mip1 = vec![20u8; 2 * 2 * 4];
        let mut bytes = ktx(0x8C43, 4, 4, &[mip0, mip1]);
        // Claim three mips but cut the file after two.
        bytes[56..60].copy_from_slice(&3u32.to_le_bytes());
        let img = parse(&bytes).expect("parse");
        assert_eq!(img.levels.len(), 2);
        assert!(img.srgb);
        let up = prepare_upload(&img, BC).expect("upload");
        assert_eq!(up.format, wgpu::TextureFormat::Rgba8UnormSrgb);
        assert_eq!(up.levels.len(), 3);
    }

    #[test]
    fn single_channel_raw_vs_display() {
        let bytes = ktx(0x8229, 2, 1, &[vec![200, 50]]);
        let raw = decode_ktx_bytes(&bytes).expect("decode");
        assert!(raw.is_single_channel);
        assert_eq!(raw.rgba, vec![200, 0, 0, 255, 50, 0, 0, 255]);
        let img = parse(&bytes).unwrap();
        assert_eq!(decode_rgba(&img).unwrap(), vec![200, 200, 200, 200, 50, 50, 50, 50]);
        let icon = raw.crop_uv_to_tinted_color_image([0.0, 0.0, 1.0, 1.0], [255, 255, 255]);
        assert_eq!(icon.size, [2, 1]);
    }

    #[test]
    fn bc_upload_uses_compressed_chain_only_when_complete() {
        // 4x4 BC1: 8 bytes for mip 0; 1x1 mips each still take one block.
        let mips = vec![vec![0u8; 8], vec![0u8; 8], vec![0u8; 8]];
        let img = parse(&ktx(0x83F0, 4, 4, &mips)).unwrap();
        assert_eq!(prepare_upload(&img, BC).unwrap().format, wgpu::TextureFormat::Bc1RgbaUnorm);
        assert_eq!(prepare_upload(&img, Packed::default()).unwrap().format, wgpu::TextureFormat::Rgba8Unorm);
        let one = parse(&ktx(0x83F0, 4, 4, &mips[..1])).unwrap();
        assert_eq!(prepare_upload(&one, BC).unwrap().format, wgpu::TextureFormat::Rgba8Unorm);
    }

    #[test]
    fn truncations_and_bit_flips_never_panic() {
        let full = ktx(0x8E8C, 8, 8, &[vec![7u8; 64], vec![7u8; 16], vec![7u8; 16], vec![7u8; 16]]);
        for len in 0..full.len() {
            if let Ok(img) = parse(&full[..len]) {
                let _ = prepare_upload(&img, BC);
                let _ = decode_rgba_raw(&img);
            }
        }
        for i in 0..full.len() {
            let mut bad = full.clone();
            bad[i] ^= 0xff;
            if let Ok(img) = parse(&bad) {
                let _ = prepare_upload(&img, Packed::default());
            }
        }
    }

    /// A block of the format `gl` that is one flat value `v`, so a decoded picture shows which block
    /// went where.
    fn flat_block(gl: u32, v: u8) -> Vec<u8> {
        let rgb565 = (((v as u16 >> 3) << 11) | ((v as u16 >> 2) << 5) | (v as u16 >> 3)).to_le_bytes();
        // Two equal end points and every index 0.
        let colour = [rgb565[0], rgb565[1], rgb565[0], rgb565[1], 0, 0, 0, 0].to_vec();
        let single = |v: u8| vec![v, v, 0, 0, 0, 0, 0, 0];
        match gl {
            0x83F0 | 0x83F1 => colour,
            0x83F2 => [vec![0xff; 8], colour].concat(),
            0x83F3 => [single(255), colour].concat(),
            0x8DBB => single(v),
            0x8DBD => [single(v), single(255 - v)].concat(),
            _ => unreachable!(),
        }
    }

    /// Blocks land where the file puts them, also when the picture is no whole number of blocks wide
    /// or high and the last blocks hang over the edge.
    #[test]
    fn blocks_land_in_their_place_for_every_format_and_odd_sizes() {
        for (w, h) in [(8u32, 8u32), (12, 8), (6, 5), (5, 9), (4, 4), (2, 2)] {
            let (bx, by) = (w.div_ceil(4), h.div_ceil(4));
            for gl in [0x83F0u32, 0x83F2, 0x83F3, 0x8DBB, 0x8DBD] {
                let level: Vec<u8> = (0..bx * by).flat_map(|b| flat_block(gl, 32 + b as u8 * 24)).collect();
                let img = parse(&ktx(gl, w, h, &[level])).expect("parse");
                let px = decode_rgba_raw(&img).unwrap_or_else(|e| panic!("{gl:#x} {w}x{h}: {e:#}"));
                assert_eq!(px.len(), (w * h * 4) as usize, "{gl:#x} {w}x{h}");
                for y in 0..h {
                    for x in 0..w {
                        let b = (y / 4) * bx + x / 4;
                        let want = 32 + b as u8 * 24;
                        let got = px[((y * w + x) * 4) as usize];
                        // Colour blocks keep 5 or 6 bits of the value.
                        assert!(got.abs_diff(want) <= 8, "{gl:#x} {w}x{h} at {x},{y}: block {b} should be near {want}, is {got}");
                    }
                }
            }
        }
    }

    /// Mips of a picture whose rows are not a multiple of four bytes sit on four-byte boundaries,
    /// and each is read from its own place.
    #[test]
    fn padded_mips_are_read_from_their_own_offsets() {
        let mips = [vec![1u8; 5 * 3], vec![2u8; 2], vec![3u8; 1]];
        let img = parse(&ktx(0x8229, 5, 3, &mips)).expect("parse");
        assert_eq!(img.levels.len(), 3);
        assert_eq!(img.levels[0], vec![1u8; 15]);
        assert_eq!(img.levels[1], vec![2u8; 2]);
        assert_eq!(img.levels[2], vec![3u8; 1]);
        let rgba = [vec![5u8; 5 * 3 * 4], vec![6u8; 2 * 1 * 4], vec![7u8; 4]];
        let img = parse(&ktx(0x8058, 5, 3, &rgba)).expect("parse");
        assert_eq!(img.levels.iter().map(|l| l[0]).collect::<Vec<_>>(), [5, 6, 7]);
    }

    #[test]
    fn sampling_wraps_and_handles_empty() {
        let img = DecodedImage { width: 2, height: 1, srgb: false, is_single_channel: false, rgba: vec![0, 0, 0, 255, 255, 255, 255, 255] };
        assert_eq!(img.sample_rgba(0.0, 0.0), [0.0, 0.0, 0.0, 1.0]);
        let mid = img.sample_rgba(0.5, 0.0);
        assert!((mid[0] - 0.5).abs() < 1e-6);
        let empty = DecodedImage { width: 0, height: 0, srgb: false, is_single_channel: false, rgba: vec![] };
        assert_eq!(empty.sample_rgba(0.3, 0.3), [1.0; 4]);
    }
}

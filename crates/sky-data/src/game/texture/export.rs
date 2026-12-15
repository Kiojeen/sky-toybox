//! PNG export: RGBA 8-bit (sRGB tagged or not), RGBA 16-bit for float data, and
//! one-channel grey for masks.

use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::Path;

use super::Image;

/// How a PNG should be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngDepth {
    Eight,
    Sixteen,
}

/// Encodes RGBA8 pixels as PNG bytes. `srgb` adds the sRGB chunk.
pub fn encode_rgba8(w: u32, h: u32, rgba: &[u8], srgb: bool) -> Result<Vec<u8>> {
    if rgba.len() as u64 != w as u64 * h as u64 * 4 {
        bail!("{} bytes is not a {w}x{h} RGBA image", rgba.len());
    }
    encode(w, h, png::ColorType::Rgba, png::BitDepth::Eight, rgba, srgb)
}

/// Encodes RGBA16 pixels (native `u16`s, written big-endian as PNG requires).
pub fn encode_rgba16(w: u32, h: u32, rgba: &[u16], srgb: bool) -> Result<Vec<u8>> {
    if rgba.len() as u64 != w as u64 * h as u64 * 4 {
        bail!("{} values is not a {w}x{h} RGBA image", rgba.len());
    }
    let bytes: Vec<u8> = rgba.iter().flat_map(|v| v.to_be_bytes()).collect();
    encode(w, h, png::ColorType::Rgba, png::BitDepth::Sixteen, &bytes, srgb)
}

/// Encodes one byte per pixel as a greyscale PNG.
pub fn encode_grey8(w: u32, h: u32, grey: &[u8]) -> Result<Vec<u8>> {
    if grey.len() as u64 != w as u64 * h as u64 {
        bail!("{} bytes is not a {w}x{h} grey image", grey.len());
    }
    encode(w, h, png::ColorType::Grayscale, png::BitDepth::Eight, grey, false)
}

fn encode(w: u32, h: u32, color: png::ColorType, depth: png::BitDepth, data: &[u8], srgb: bool) -> Result<Vec<u8>> {
    if w == 0 || h == 0 {
        bail!("cannot write an empty {w}x{h} image");
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color);
        enc.set_depth(depth);
        enc.set_compression(png::Compression::Balanced);
        if srgb {
            enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        }
        let mut writer = enc.write_header()?;
        writer.write_image_data(data)?;
        writer.finish()?;
    }
    Ok(out)
}

/// Writes `bytes` to `path`, creating the parent folder.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut f = std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    f.write_all(bytes).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

pub fn write_rgba8(path: &Path, w: u32, h: u32, rgba: &[u8], srgb: bool) -> Result<()> {
    write_file(path, &encode_rgba8(w, h, rgba, srgb)?)
}

pub fn write_rgba16(path: &Path, w: u32, h: u32, rgba: &[u16], srgb: bool) -> Result<()> {
    write_file(path, &encode_rgba16(w, h, rgba, srgb)?)
}

impl Image {
    /// Encodes the image as PNG: `Sixteen` keeps float precision, `Eight` clamps.
    pub fn encode_png(&self, depth: PngDepth, srgb: bool) -> Result<Vec<u8>> {
        match depth {
            PngDepth::Eight => encode_rgba8(self.width, self.height, &self.to_rgba8(), srgb),
            PngDepth::Sixteen => encode_rgba16(self.width, self.height, &self.to_rgba16(), srgb),
        }
    }

    /// Writes a PNG; float images default to 16 bits when `depth` is `None`.
    pub fn save_png(&self, path: &Path, depth: Option<PngDepth>, srgb: bool) -> Result<()> {
        let depth = depth.unwrap_or(if self.is_float() { PngDepth::Sixteen } else { PngDepth::Eight });
        write_file(path, &self.encode_png(depth, srgb)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::texture::Pixels;

    #[test]
    fn png_8_16_and_grey() {
        let dir = std::env::temp_dir().join(format!("sky-core-tex-export-{}", std::process::id()));
        let img = Image::new_rgba8(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]).unwrap();
        let p8 = dir.join("a.png");
        img.save_png(&p8, None, true).unwrap();
        let back = crate::image::decode_png_rgba(&std::fs::read(&p8).unwrap()).unwrap();
        assert_eq!(back.2, vec![255, 0, 0, 255, 0, 255, 0, 128]);

        let f = Image { width: 1, height: 1, pixels: Pixels::RgbaF32(vec![0.5, 2.0, -1.0, 1.0]) };
        let bytes = f.encode_png(PngDepth::Sixteen, false).unwrap();
        let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
        d.set_transformations(png::Transformations::IDENTITY);
        let mut r = d.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(u16::from_be_bytes([buf[0], buf[1]]), 32768);
        assert_eq!(u16::from_be_bytes([buf[2], buf[3]]), 65535);
        assert_eq!(u16::from_be_bytes([buf[4], buf[5]]), 0);

        assert!(encode_grey8(2, 2, &[0, 1, 2, 3]).is_ok());
        assert!(encode_grey8(2, 2, &[0]).is_err());
        assert!(encode_rgba8(0, 0, &[], false).is_err());
        assert!(encode_rgba16(1, 1, &[0; 3], false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! PNG in and out: app icons, screenshots and captures.

use anyhow::{Context, Result, bail};
use std::io::Cursor;
use std::path::Path;

/// Decodes an 8-bit RGB/RGBA/grey PNG to `(width, height, rgba)`.
pub fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().context("PNG too large")?];
    let info = reader.next_frame(&mut buf)?;
    let (w, h) = (info.width, info.height);
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.as_chunks::<2>().0.iter().flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        other => bail!("unsupported PNG colour type {other:?}"),
    };
    if rgba.len() != w as usize * h as usize * 4 {
        bail!("PNG data size mismatch");
    }
    Ok((w, h, rgba))
}

/// Writes RGBA8 pixels as an sRGB PNG, creating the parent folder.
pub fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
    if rgba.len() != w as usize * h as usize * 4 {
        bail!("{} bytes is not a {w}x{h} RGBA image", rgba.len());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    let file = std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip() {
        let path = std::env::temp_dir().join(format!("sky-core-png-{}.png", std::process::id()));
        let px = vec![255, 0, 0, 255, 0, 255, 0, 128];
        write_png(&path, 2, 1, &px).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(decode_png_rgba(&bytes).unwrap(), (2, 1, px));
        assert!(write_png(&path, 3, 3, &[0; 4]).is_err());
        assert!(decode_png_rgba(b"not a png").is_err());
        let _ = std::fs::remove_file(&path);
    }
}

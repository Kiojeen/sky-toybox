//! Textures as PNG files.

use crate::scene::{ExportAlpha, ExportMesh, ExportSceneData};
use anyhow::Result;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub(super) fn encode_rgba_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w.max(1), h.max(1));
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(rgba)?;
    }
    Ok(buf)
}

pub(super) fn encode_rgb_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w.max(1), h.max(1));
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&rgb)?;
    }
    Ok(buf)
}

/// A file or material name with only letters, digits, `_` and `-`.
pub(super) fn safe_file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if s.is_empty() { "export".to_string() } else { s }
}

/// A mesh's texture in the map from [`write_texture_pngs`]. Meshes the app draws opaque get
/// an RGB file: FBX and OBJ importers make any RGBA diffuse see-through, and Sky textures
/// keep other data in alpha.
pub(super) fn tex_key(mesh: &ExportMesh) -> String {
    match mesh.alpha {
        ExportAlpha::Opaque => mesh.diffuse_tex_name.clone(),
        _ => format!("{}#alpha", mesh.diffuse_tex_name),
    }
}

/// Writes each mesh's texture once as `textures/<name>.png` and returns texture key → path
/// relative to `base_dir`.
pub(super) fn write_texture_pngs(
    scene: &ExportSceneData,
    base_dir: &Path,
    export_textures: bool,
) -> Result<HashMap<String, String>> {
    let mut map = HashMap::new();
    if !export_textures {
        return Ok(map);
    }
    let tex_dir = base_dir.join("textures");
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for mesh in &scene.meshes {
        let key = tex_key(mesh);
        if mesh.diffuse_tex_name.is_empty() || map.contains_key(&key) {
            continue;
        }
        if let Some((w, h, rgba)) = mesh.diffuse_rgba.as_deref() {
            fs::create_dir_all(&tex_dir)?;
            let with_alpha = mesh.alpha != ExportAlpha::Opaque;
            let base = format!("{}{}", safe_file_stem(&mesh.diffuse_tex_name), if with_alpha { "_alpha" } else { "" });
            let mut file = format!("{base}.png");
            let mut n = 2;
            while !used.insert(file.to_ascii_lowercase()) {
                file = format!("{base}_{n}.png");
                n += 1;
            }
            let rel = format!("textures/{file}");
            let png_bytes = if with_alpha {
                encode_rgba_png(*w, *h, rgba)?
            } else {
                encode_rgb_png(*w, *h, rgba)?
            };
            fs::write(base_dir.join(&rel), png_bytes)?;
            map.insert(key, rel);
        }
    }
    Ok(map)
}

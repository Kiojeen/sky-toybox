//! Models made in other tools (Blender and friends) for the scene: glTF 2.0 (`.glb`,
//! `.gltf`) and Wavefront OBJ (`.obj` + `.mtl`). Pure Rust, meshes and base colour only.
//!
//! Files are read as the exporter writes them: meters, Y up, the front facing +Z (Blender's
//! glTF and OBJ exporters do this for a model facing Blender's Front view). The model comes
//! in at its real size, turned to face the app's camera like the kids, so a file exported
//! from the app comes back where it was.
//!
//! Here: what a file is read into. `gltf` and `obj` read the formats, `images` their pictures,
//! and `merge` makes one mesh with one texture of the parts. `moves` reads animations instead
//! (glTF and BVH), and `retarget` lays them on the kid.

mod bvh;
mod gltf;
mod images;
mod merge;
mod moves;
mod obj;
mod retarget;

pub use moves::{MOVES_EXTENSIONS, Moves, load_moves};

use anyhow::{Context, Result, bail};
use glam::{Vec2, Vec3};
use data::game::mesh::GameMesh;
use data::scene::MapSurface;
use std::path::Path;
use std::sync::Arc;

/// Decoded rgba8 image `(width, height, pixels)`, sRGB.
pub type Rgba = Arc<(u32, u32, Vec<u8>)>;

/// The file extensions [`load_model`] reads.
pub const MODEL_EXTENSIONS: [&str; 3] = ["glb", "gltf", "obj"];

/// One model ready for the scene: a single mesh in app units with one texture that holds
/// every material's colour.
#[derive(Clone, Debug)]
pub struct ImportedModel {
    pub mesh: GameMesh,
    /// Base colour texture (material colours baked in).
    pub texture: Rgba,
    pub surface: MapSurface,
    /// Things that were skipped or approximated, for the status line.
    pub warnings: Vec<String>,
}

pub fn is_model_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| MODEL_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Reads a .glb, .gltf or .obj.
pub fn load_model(path: &Path) -> Result<ImportedModel> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut warnings = Vec::new();
    let parts = match ext.as_str() {
        "glb" | "gltf" => gltf::load_gltf(path, &mut warnings),
        "obj" => obj::load_obj(path, &mut warnings),
        _ => bail!("{} is not a .glb, .gltf or .obj file", path.display()),
    }
    .with_context(|| format!("read {}", path.display()))?;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    merge::merge_parts(name, parts, warnings)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AlphaUse {
    Opaque,
    Mask,
    Blend,
}

#[derive(Clone, Debug)]
struct Material {
    /// Linear rgba.
    color: [f32; 4],
    texture: Option<Rgba>,
    alpha: AlphaUse,
}

impl Default for Material {
    fn default() -> Self {
        Self { color: [0.8, 0.8, 0.8, 1.0], texture: None, alpha: AlphaUse::Opaque }
    }
}

/// Triangles with one material, in file space (meters, Y up, +Z front). UVs have their
/// origin at the top left of the image.
#[derive(Default)]
struct Part {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
    material: Material,
}

#[cfg(test)]
mod tests {
    use crate::EXPORT_SCALE;
    use super::images::{base64_decode, percent_decode};
    use super::obj::mtl_map_file;
    use super::*;

    #[test]
    fn base64_and_percent_decoding() {
        assert_eq!(base64_decode("aGVsbG8gd29ybGQ=").unwrap(), b"hello world");
        assert_eq!(base64_decode("AAEC").unwrap(), vec![0, 1, 2]);
        assert_eq!(percent_decode("My%20Kid.bin"), "My Kid.bin");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(mtl_map_file("-s 1 1 1 -bm 0.5 textures/My Wood.png"), "textures/My Wood.png");
        assert_eq!(mtl_map_file("wood.png"), "wood.png");
    }

    /// Prints what each model in `$TOYBOX_IMPORT_PROBE` reads as (manual check).
    #[test]
    fn probe_import_dir() {
        let Ok(dir) = std::env::var("TOYBOX_IMPORT_PROBE") else {
            eprintln!("SKIPPED probe_import_dir: set TOYBOX_IMPORT_PROBE to a folder of models");
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| is_model_file(p)).collect();
        files.sort();
        for f in files {
            match load_model(&f) {
                Ok(m) => {
                    let s = m.mesh.bbox_max - m.mesh.bbox_min;
                    eprintln!(
                        "{}: verts {} tris {} bbox {:?}..{:?} size(m) {:.2} {:.2} {:.2} tex {}x{} {:?} warn {:?}",
                        f.file_name().unwrap().to_string_lossy(),
                        m.mesh.positions.len(),
                        m.mesh.indices.len() / 3,
                        m.mesh.bbox_min,
                        m.mesh.bbox_max,
                        s.x * EXPORT_SCALE,
                        s.y * EXPORT_SCALE,
                        s.z * EXPORT_SCALE,
                        m.texture.0,
                        m.texture.1,
                        m.surface,
                        m.warnings
                    );
                    if let Ok(out) = std::env::var("TOYBOX_IMPORT_TEX_OUT") {
                        let name = format!("{out}/{}.png", f.file_name().unwrap().to_string_lossy());
                        let file = std::fs::File::create(&name).unwrap();
                        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), m.texture.0, m.texture.1);
                        enc.set_color(png::ColorType::Rgba);
                        enc.set_depth(png::BitDepth::Eight);
                        enc.write_header().unwrap().write_image_data(&m.texture.2).unwrap();
                    }
                }
                Err(e) => eprintln!("{}: ERROR {e:#}", f.display()),
            }
        }
    }
}

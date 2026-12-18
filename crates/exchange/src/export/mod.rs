//! Writing a scene for other programs.
//!
//! [`prepare_export_scene`] turns what only the app's shaders can draw into plain geometry and
//! textures (`cover`, `dye`); then one file per format writes it.

mod blender;
mod bvh;
mod collada;
mod cover;
mod dye;
mod fbx;
mod fbx_node;
mod format;
mod gltf;
mod material;
mod obj;
mod prepare;
mod textures;
mod vertices;

pub use bvh::write_bvh;
pub use blender::find_blender_executable;
pub use format::ExportFormat;
pub use prepare::prepare_export_scene;

use crate::scene::ExportSceneData;
use anyhow::Result;
use data::game::Progress;
use std::fs;
use std::path::{Path, PathBuf};
use textures::{safe_file_stem, write_texture_pngs};

/// What an export wrote.
#[derive(Debug)]
pub struct Exported {
    /// The file to show the user (the .blend, or what was saved instead of it).
    pub path: PathBuf,
    /// Something the user needs to know about the result, e.g. why there is no .blend.
    pub note: Option<String>,
}

/// Export to the folder and file name of `target`. The format decides the extension, and
/// side files (textures, .mtl) land next to it.
pub fn export_scene_to(
    scene: &ExportSceneData,
    format: ExportFormat,
    target: &Path,
    export_textures: bool,
) -> Result<Exported> {
    export_scene_watched(scene, format, target, export_textures, &Progress::default())
}

/// [`export_scene_to`] that says what it is doing and stops, Blender included, when `progress`
/// is cancelled.
pub fn export_scene_watched(
    scene: &ExportSceneData,
    format: ExportFormat,
    target: &Path,
    export_textures: bool,
    progress: &Progress,
) -> Result<Exported> {
    export_scene_with(scene, format, target, export_textures, find_blender_executable, blender::TIMEOUT, progress)
}

/// [`export_scene_to`] with the Blender lookup and time limit given (tests use fakes).
fn export_scene_with(
    scene: &ExportSceneData,
    format: ExportFormat,
    target: &Path,
    export_textures: bool,
    find_blender: impl FnOnce() -> Option<PathBuf>,
    blender_timeout: std::time::Duration,
    progress: &Progress,
) -> Result<Exported> {
    if scene.meshes.is_empty() {
        anyhow::bail!("Scene has no meshes to export");
    }
    progress.set_stage("Preparing the model", 0);
    let scene = &prepare_export_scene(scene);
    progress.check_cancelled()?;
    progress.set_stage("Writing the file", 0);
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("scene")
        .to_string();
    let out_dir = match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&out_dir)?;
    let done = |path: PathBuf| Ok(Exported { path, note: None });

    match format {
        ExportFormat::ObjMtl => {
            let obj_path = out_dir.join(format!("{stem}.obj"));
            // `mtllib` and `usemtl` end at whitespace, so the .mtl gets a name without spaces.
            let mtl_path = out_dir.join(format!("{}.mtl", safe_file_stem(&stem)));
            let tex_map = write_texture_pngs(scene, &out_dir, export_textures)?;
            obj::write_obj_mtl(scene, &obj_path, &mtl_path, &tex_map)?;
            done(obj_path)
        }
        ExportFormat::Glb => {
            let glb_path = out_dir.join(format!("{stem}.glb"));
            gltf::write_glb(scene, &glb_path, export_textures)?;
            done(glb_path)
        }
        ExportFormat::FbxBinary => {
            let fbx_path = out_dir.join(format!("{stem}.fbx"));
            let tex_map = write_texture_pngs(scene, &out_dir, export_textures)?;
            fbx::write_fbx_binary(scene, &fbx_path, &tex_map)?;
            done(fbx_path)
        }
        ExportFormat::ColladaDae => {
            let dae_path = out_dir.join(format!("{stem}.dae"));
            let tex_map = write_texture_pngs(scene, &out_dir, export_textures)?;
            collada::write_collada_dae(scene, &dae_path, &tex_map)?;
            done(dae_path)
        }
        ExportFormat::BlenderBundle => {
            blender::write_blend(scene, &out_dir, &stem, export_textures, find_blender, blender_timeout, progress)
        }
    }
}

#[cfg(test)]
mod styles_in_file;
#[cfg(test)]
mod tests;

//! Models in and out: placing the user's own files in a scene, and writing the scene for other
//! programs.

use super::{Selection, Show, Stage};
use crate::core::jobs::{Job, Jobs};
use crate::core::Library;
use crate::core::project::{Project, Scene};
use egui_wgpu::RenderState;
use sky_data::scene::{MapMeshPlacement, MapSurface};
use sky_exchange::import::{ImportedModel, is_model_file, load_model};
use sky_exchange::scene::ExportSceneData;
use sky_render::stage::AvatarRenderState;
use sky_render::stage::maps::infer_world_mesh_texture;
use sky_render::stage::realm::LevelSource;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Mesh name of a placed file of the user's: this and the file's full path.
pub const IMPORT_PREFIX: &str = "import:";
/// Added to that for the name of the model's texture.
const TEXTURE: &str = "#tex";

/// Reads the user's model files that scenes refer to, off the interface thread.
#[derive(Default)]
pub struct Imports {
    loading: HashMap<String, Job<ImportedModel>>,
    failed: HashSet<String>,
    /// How each model is drawn: solid, cut out or see-through.
    surfaces: HashMap<String, MapSurface>,
}

impl Imports {
    pub fn is_loading(&self) -> bool {
        !self.loading.is_empty()
    }

    /// Starts and finishes reads. True when one finished.
    pub(super) fn follow(
        &mut self,
        gpu: &RenderState,
        render: &mut AvatarRenderState,
        props: &[MapMeshPlacement],
        ctx: &egui::Context,
        jobs: &mut Jobs,
        notes: &mut Vec<Result<String, String>>,
    ) -> bool {
        for p in props {
            let Some(path) = p.mesh_name.strip_prefix(IMPORT_PREFIX) else { continue };
            let key = &p.mesh_name;
            if render.has_generated(key) || self.failed.contains(key) || self.loading.contains_key(key) {
                continue;
            }
            let path = PathBuf::from(path);
            let name = file_label(&path);
            self.loading.insert(key.clone(), Job::start(jobs, ctx, format!("Reading {name}"), move |_| load_model(&path)));
        }
        let done: Vec<(String, anyhow::Result<ImportedModel>)> =
            self.loading.iter().filter_map(|(k, j)| Some((k.clone(), j.poll()?))).collect();
        let any = !done.is_empty();
        for (key, model) in done {
            self.loading.remove(&key);
            let path = PathBuf::from(&key[IMPORT_PREFIX.len()..]);
            match model {
                Ok(m) => {
                    if !m.warnings.is_empty() {
                        notes.push(Ok(format!("{}: {}", file_label(&path), m.warnings.join("; "))));
                    }
                    self.surfaces.insert(key.clone(), m.surface);
                    render.insert_generated_texture(&gpu.device, &gpu.queue, &format!("{key}{TEXTURE}"), m.texture);
                    render.insert_generated_mesh(&key, Arc::new(m.mesh));
                    render.map_changed();
                }
                Err(e) => {
                    self.failed.insert(key);
                    notes.push(Err(if path.exists() {
                        format!("{} could not be read: {e:#}", file_label(&path))
                    } else {
                        format!("{} is missing, so it is not shown. It may have been moved.", path.display())
                    }));
                }
            }
        }
        any
    }

    pub(super) fn surface(&self, mesh: &str) -> Option<MapSurface> {
        self.surfaces.get(mesh).copied()
    }
}

fn file_label(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// "my_cool-chair.glb" as "My cool chair".
fn model_label(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().replace(['_', '-'], " ")).unwrap_or_default();
    let words = stem.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = words.chars();
    c.next().map_or("Model".into(), |f| f.to_uppercase().chain(c).collect())
}

pub fn can_place(path: &Path) -> bool {
    is_model_file(path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mesh"))
}

impl Stage {
    /// Places the user's model file beside the selected kid, at its real size or `fit` studio
    /// units tall.
    pub fn import_model(&mut self, project: &mut Project, lib: &Library, path: &Path, fit: Option<f32>) -> anyhow::Result<()> {
        anyhow::ensure!(path.is_file(), "{} does not exist", path.display());
        anyhow::ensure!(can_place(path), "{} is not a glTF, OBJ or Sky mesh file", file_label(path));
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let at = self.free_spot(project);
        let prop = if is_model_file(&path) {
            let key = format!("{IMPORT_PREFIX}{}", path.display());
            // Picking a file again after fixing it should try again.
            self.imports.failed.remove(&key);
            MapMeshPlacement {
                diffuse_tex: format!("{key}{TEXTURE}"),
                mesh_name: key,
                tint: [1.0; 3],
                target_height: fit,
                offset: at,
                label: Some(model_label(&path)),
                ..Default::default()
            }
        } else {
            let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            MapMeshPlacement {
                diffuse_tex: infer_world_mesh_texture(&name, &lib.world_textures),
                mesh_name: name,
                custom_path: Some(path),
                target_height: fit.or(Some(12.0)),
                offset: at,
                ..Default::default()
            }
        };
        let scene = project.scene_mut();
        scene.props.push(prop);
        self.selection = Selection::Prop(scene.props.len() - 1);
        Ok(())
    }

    /// The scene as it stands on the stage, ready for `sky_exchange::export_scene_to`. A level
    /// in it still lacks its own light: see [`Stage::level_source`].
    pub fn export_scene(&self, lib: &Library, scene: &Scene, show: &Show, what: ExportParts) -> anyhow::Result<ExportSceneData> {
        let catalog = lib.outfits.as_ref().ok_or_else(|| anyhow::anyhow!("the closet is still loading"))?;
        let preset = self.presets.iter().find(|p| p.id == scene.stage).unwrap_or(&self.presets[0]);
        let mut out = self.render.build_export_scene_opts(
            catalog,
            what.scenery,
            what.skeleton,
            &show.camera,
            show.style,
            show.lighting,
            &preset.atmosphere,
            what.textures,
        );
        if show.pedestal && !show.bare && scene.level.is_none() {
            out.look.pedestal = show.kids.get(show.active).map(|k| (k.at.offset, k.at.yaw_deg, k.at.scale.clamp(0.1, 4.0)));
        }
        Ok(out)
    }

    /// What `sky_render::stage::realm::light_level` needs to give the exported level its own
    /// light, when a level is on the stage and part of the export.
    pub fn level_source(&self, gpu: &RenderState, lib: &Library, scene: &Scene, show: &Show, what: ExportParts) -> Option<LevelSource> {
        let level = scene.level.as_ref().filter(|_| what.scenery && !show.bare && self.set.scene == scene.id)?;
        let (origin, _) = self.set.start()?;
        let install = lib.install.clone()?;
        let info = install.level(&level.id)?.clone();
        let luminance = self.render.level.adapted_luminance(&gpu.device, &gpu.queue)?;
        Some(LevelSource { install, info, origin, look: show.level.clone(), exposure: show.rig.exposure.clamp(0.1, 4.0), luminance })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportParts {
    pub scenery: bool,
    pub skeleton: bool,
    pub textures: bool,
}

impl Default for ExportParts {
    fn default() -> Self {
        Self { scenery: false, skeleton: true, textures: true }
    }
}

//! Making a whole level ready for the stage on a worker thread, GPU upload included, so that
//! putting it in costs the interface almost nothing.
use super::*;
use super::maps::LoadedLevel;
use super::sync::cpu_part;
use sky_data::game::Progress;
use std::path::PathBuf;

/// A level ready for [`AvatarRenderState::adopt_level`].
pub struct PreparedLevel {
    pub(super) layer: LevelLayer,
    pub(super) parts: Vec<GpuMapPart>,
    pub(super) meshes: Vec<(PathBuf, Arc<SkyMesh>)>,
    pub(super) generated: Vec<(String, Arc<SkyMesh>)>,
    /// The studio placements of its pieces.
    pub placements: Vec<MapMeshPlacement>,
    pub origin: [f32; 3],
    pub spawn: Option<[f32; 3]>,
}

impl PreparedLevel {
    /// Uploads `loaded` and reads the meshes of its pieces. `hidden` are pieces the user hid.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: &str,
        loaded: LoadedLevel,
        hidden: impl Fn(usize) -> bool,
        progress: &Progress,
    ) -> anyhow::Result<Self> {
        let LoadedLevel { mut placements, generated, origin, spawn, scene } = loaded;
        for (i, p) in placements.iter_mut().enumerate() {
            p.visible = !hidden(i);
        }
        progress.set_stage("Sending the level to the graphics card", 0);
        let mut layer = LevelLayer::new(device);
        layer.set_level(device, queue, &scene, id, origin)?;
        drop(scene);
        progress.check_cancelled()?;

        let mut paths: Vec<PathBuf> = placements.iter().filter_map(|p| p.custom_path.clone()).collect();
        paths.sort();
        paths.dedup();
        progress.set_stage("Reading floors and objects", paths.len());
        let meshes: Vec<(PathBuf, Arc<SkyMesh>)> = sky_data::par::map(&paths, |p| {
            progress.step();
            if progress.is_cancelled() {
                return None;
            }
            load_mesh_file(p).ok().map(|m| (p.clone(), Arc::new(m)))
        })
        .into_iter()
        .flatten()
        .collect();
        progress.check_cancelled()?;
        let by_path: HashMap<&std::path::Path, &Arc<SkyMesh>> = meshes.iter().map(|(p, m)| (p.as_path(), m)).collect();
        let by_name: HashMap<&str, &Arc<SkyMesh>> = generated.iter().map(|(n, m)| (n.as_str(), m)).collect();
        let parts = sky_data::par::map(&placements, |p| {
            let mesh = match &p.custom_path {
                Some(path) => by_path.get(path.as_path()),
                None => by_name.get(p.mesh_name.as_str()),
            }?;
            (p.visible && !mesh.positions.is_empty() && !mesh.indices.is_empty()).then(|| cpu_part(p, (*mesh).clone(), None, None))
        })
        .into_iter()
        .flatten()
        .collect();
        Ok(Self { layer, parts, meshes, generated, placements, origin, spawn })
    }
}

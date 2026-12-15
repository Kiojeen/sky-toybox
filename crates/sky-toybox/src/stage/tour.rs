//! Pictures of levels that are not open, one after another, for the level list.

use super::capture::Picture;
use super::level::find_spawn_point;
use super::{Show, Stage};
use crate::core::project::LevelRef;
use crate::core::{Jobs, Library, Project, Scene};
use egui_wgpu::RenderState;
use sky_data::world::camera_spots::CameraSpot;
use sky_render::camera::OrbitCamera;

/// Scene id of the level being pictured; no project reaches it.
const SCENE: u64 = u64::MAX - 1;

impl Stage {
    /// A picture of level `id`, once it has loaded; `None` until then. Called every frame, it
    /// loads on workers beside the open scene. `spot` is a camera of the game's to look through;
    /// without one the level is seen from its start.
    pub fn level_picture(&mut self, gpu: &RenderState, lib: &mut Library, id: &str, spot: Option<&CameraSpot>, size: [u32; 2]) -> Option<anyhow::Result<Vec<u8>>> {
        let was = self.set.scene;
        self.bring(gpu, SCENE);
        let scene = Scene { id: SCENE, kids: Vec::new(), pedestal: false, level: Some(LevelRef::new(id)), ..Scene::default() };
        self.follow_level(gpu, lib, &scene, &egui::Context::default(), &mut Jobs::default());
        let out = if let Some(e) = self.set.failed() {
            Some(Err(anyhow::anyhow!("{e}")))
        } else {
            self.set.start().map(|(origin, spawn)| self.level_view(gpu, lib, scene, origin, spawn, spot, size))
        };
        if was != 0 {
            self.bring(gpu, was);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn level_view(&mut self, gpu: &RenderState, lib: &mut Library, mut scene: Scene, origin: [f32; 3], spawn: Option<[f32; 3]>, spot: Option<&CameraSpot>, size: [u32; 2]) -> anyhow::Result<Vec<u8>> {
        if let Some(l) = &mut scene.level {
            l.origin = Some(origin);
        }
        let project = Project::default();
        let mut show = Show { camera: OrbitCamera::default(), time: 4.0, ..self.portrait_show(OrbitCamera::default(), scene.style, 0) };
        show.lighting = sky_data::look::LightingPreset::AutoFromMap;
        let metered = std::mem::replace(&mut self.render.level.meter_captures, true);
        // The first, tiny picture only puts the pieces in place so the ground can be found.
        let first = self.picture(gpu, lib, &project, &scene, &show, Picture { oversample: 1, ..Picture::new(64, 36) });
        let out = first.and_then(|_| {
            match spot {
                Some(s) => look_through(&mut show.camera, origin, s),
                None => {
                    let [x, y, z] = find_spawn_point(|x, z, y| self.render.map_floor_height_at(x, z, y), spawn).or(spawn).unwrap_or_default();
                    show.camera.target = glam::Vec3::new(x, y + 14.0, z);
                    show.camera.distance = 60.0;
                    show.camera.pitch = 0.12;
                }
            }
            self.picture(gpu, lib, &project, &scene, &show, Picture::new(size[0], size[1]))
        });
        self.render.level.meter_captures = metered;
        out
    }

    /// Lets go of the level pictured last.
    pub fn end_tour(&mut self) {
        self.parked.retain(|(s, _)| s.scene != SCENE);
    }
}

/// Puts `camera` where one of the game's cameras stands, in a level whose world point `origin`
/// is the scene's centre.
pub fn look_through(camera: &mut OrbitCamera, origin: [f32; 3], s: &CameraSpot) {
    let eye = sky_data::scene::level_to_studio(origin.into()).transform_point3(s.pos);
    // The studio camera turns around a point; the focus, or a little ahead, feels right.
    let ahead = s.focus.map_or(3.0, |f| f.distance).clamp(1.5, 30.0) * sky_data::scene::LEVEL_SCALE;
    camera.look(eye, eye + s.look * ahead);
    camera.fov_deg = s.fov.clamp(8.0, 100.0);
    camera.roll_deg = 0.0;
    let (right, up, _) = camera.basis();
    camera.roll_deg = (-s.up.dot(right)).atan2(s.up.dot(up)).to_degrees();
    camera.auto_rotate = false;
}

//! One kid by itself, held at a moment of its emote: what the Print section casts in plastic.

use super::capture::Picture;
use super::{Stage, clips, portrait};
use crate::core::{Kid, Library, Project, Scene};
use egui_wgpu::RenderState;
use glam::Vec3;
use sky_data::kid::wind::{WindSettings, rest_springs};
use sky_data::look::RenderStyle;
use sky_data::scene::AvatarSceneTransform;
use sky_exchange::scene::ExportSceneData;
use sky_render::camera::OrbitCamera;

/// A kid at a moment.
pub struct Held {
    /// A small picture of it from the front, RGBA from the top.
    pub picture: Vec<u8>,
    /// Its meshes in that pose, when asked for.
    pub scene: Option<ExportSceneData>,
}

/// How a kid is held.
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    /// Place in its emote, 0 to 1.
    pub moment: f32,
    /// The wind that moves its clothes; `None` lets them hang.
    pub wind: Option<WindSettings>,
}

/// The kid as a figure sees it: without its name or where in the scene it is. The way it faces
/// stays, as the wind comes from a side.
pub fn bare(kid: &Kid) -> Kid {
    let at = AvatarSceneTransform { yaw_deg: kid.at.yaw_deg, ..Default::default() };
    let mut k = Kid { id: kid.id, name: String::new(), visible: true, at, ..kid.clone() };
    k.play.paused = None;
    k.play.speed = 1.0;
    k.play.label.clear();
    k
}

impl Stage {
    /// Poses `kid`, takes its picture and, with `meshes`, its shape. The open scene is left as it
    /// was.
    pub fn hold(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, kid: &Kid, how: &Hold, size: [u32; 2], meshes: bool) -> anyhow::Result<Held> {
        let mut kid = bare(kid);
        // Just short of the end, where a repeating clip would be back at its beginning.
        let secs = clips::lengths(&kid.play.clips, kid.play.looping, lib).iter().sum::<f32>() * how.moment.clamp(0.0, 0.9999);
        let clip = clips::at(&kid.play.clips, secs, kid.play.looping, lib);
        // Springs of its own, always from rest: the same choices make the same figure.
        let key = kid.id | (1 << 60);
        rest_springs(key);
        let wind = how.wind.as_ref().and_then(|w| {
            self.settle_wind(key, w, None);
            self.step_wind(key, w, kid.at, 0.0, true)
        });
        self.winds.remove(&key);
        kid.at = Default::default();
        let camera = OrbitCamera { yaw: 0.3, pitch: 0.08, distance: 25.5, target: Vec3::new(0.0, 7.5, 0.0), ..OrbitCamera::default() };
        let scene = Scene { id: portrait::SCENE, active: kid.id, kids: vec![kid], pedestal: false, ..Scene::default() };
        let mut show = self.portrait_show(camera, RenderStyle::SkyOriginal, 1);
        (show.kids[0].clip, show.kids[0].wind) = (clip, wind);
        show.transparent = true;
        let was = self.set.scene;
        let picture = self.picture_of(gpu, lib, project, &[(&scene, &show)], Picture::new(size[0], size[1]));
        let shape = match (&picture, meshes) {
            (Ok(_), true) => Some(self.export_scene(lib, &scene, &show, super::exchange::ExportParts { scenery: false, skeleton: true, textures: true })),
            _ => None,
        };
        if was != 0 {
            self.bring(gpu, was);
        }
        Ok(Held { picture: picture?, scene: shape.transpose()? })
    }
}

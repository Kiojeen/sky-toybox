//! One kid by itself: held at a moment of its emote, as the Print section casts it in plastic, or
//! with its movement, as Animate exports it.

use super::capture::Picture;
use super::{Stage, clips, portrait, size_of};
use crate::core::{Kid, Library, Project, Scene};
use egui_wgpu::RenderState;
use data::kid::anim::ClipSample;
use data::kid::motion::Rest;
use data::kid::pose::{CustomPoseBase, CustomPoseState};
use film::ClipRef;
use glam::{Mat4, Vec3};
use std::sync::Arc;
use data::kid::wind::{WindSettings, rest_springs};
use data::look::RenderStyle;
use data::scene::AvatarSceneTransform;
use exchange::scene::{ExportAnimation, ExportSceneData};
use render::camera::OrbitCamera;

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
        let own = lib.clips_of(&kid.play);
        let secs = clips::lengths(&own, kid.play.looping, lib).iter().sum::<f32>() * how.moment.clamp(0.0, 0.9999);
        let clip = clips::at(&own, secs, kid.play.looping, lib).map(|p| p.with_effects(kid.play.effects));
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
        let mut show = self.portrait_show(camera, RenderStyle::Original, 1);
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

/// Movement of a kid, for files.
impl Stage {
    /// The bones of the T-pose and where a clip puts them, frame by frame, `rate` a second.
    pub fn moved_bones(&self, lib: &mut Library, clips: &[ClipRef], frames: u32, rate: f32) -> anyhow::Result<(Arc<Rest>, Vec<Vec<Mat4>>)> {
        let entry = clips.first().and_then(|c| lib.clip(c)).cloned().ok_or_else(|| anyhow::anyhow!("the game's emotes are not there yet"))?;
        let anims = lib.anims.as_mut().ok_or_else(|| anyhow::anyhow!("the game's emotes are not there yet"))?;
        let rest = anims.rest().cloned().ok_or_else(|| anyhow::anyhow!("the kid's skeleton could not be read"))?;
        let worlds = (0..frames)
            .map(|f| {
                let clip = ClipSample { entry: &entry, secs: f as f32 / rate * clips::CLIP_RATE, looping: false, held: None, effects: true };
                Ok(anims.sample_clip(&rest.bones, &clip, None).ok_or_else(|| anyhow::anyhow!("the animation could not be played"))?.1)
            })
            .collect::<anyhow::Result<_>>()?;
        Ok((rest, worlds))
    }

    /// `kid` in the T-pose with a clip to move it, for a glTF file.
    #[allow(clippy::too_many_arguments)]
    pub fn moving_kid(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, kid: &Kid, name: &str, clips: &[ClipRef], frames: u32, rate: f32) -> anyhow::Result<ExportSceneData> {
        let (rest, worlds) = self.moved_bones(lib, clips, frames, rate)?;
        let mut kid = Kid { play: Default::default(), ..bare(kid) };
        kid.at = Default::default();
        kid.pose = CustomPoseState { enabled: true, base_mode: CustomPoseBase::TPose, ..Default::default() };
        let scale = size_of(kid.height, kid.chibi).uniform_scale();
        let camera = OrbitCamera { yaw: 0.3, pitch: 0.08, distance: 25.5, target: Vec3::new(0.0, 7.5, 0.0), ..OrbitCamera::default() };
        let scene = Scene { id: portrait::SCENE, active: kid.id, kids: vec![kid], pedestal: false, ..Scene::default() };
        let show = self.portrait_show(camera, RenderStyle::Original, 1);
        let was = self.set.scene;
        let drawn = self.picture_of(gpu, lib, project, &[(&scene, &show)], Picture::new(64, 64));
        let out = match drawn {
            Ok(_) => self.export_scene(lib, &scene, &show, super::exchange::ExportParts { scenery: false, skeleton: true, textures: true }),
            Err(e) => Err(e),
        };
        if was != 0 {
            self.bring(gpu, was);
        }
        let mut out = out?;
        let Some(skel) = out.skeletons.first() else { anyhow::bail!("the kid has no skeleton") };
        // Each bone goes where the clip moves the body's bone of that name. Bones only a piece
        // of clothing has go with the bone they hang from.
        let grow = Mat4::from_scale(Vec3::splat(scale));
        let shrink = grow.inverse();
        let of: Vec<Option<usize>> = skel.bones.iter().map(|b| rest.index(&b.name)).collect();
        let moved = worlds
            .iter()
            .map(|w| {
                let mut moves: Vec<Mat4> = Vec::with_capacity(skel.bones.len());
                for (b, i) in skel.bones.iter().zip(&of) {
                    let by = match i {
                        Some(i) => grow * w[*i] * rest.bones[*i].inv_bind * shrink,
                        None => usize::try_from(b.parent).ok().and_then(|p| moves.get(p)).copied().unwrap_or(Mat4::IDENTITY),
                    };
                    moves.push(by);
                }
                moves.iter().zip(&skel.bones).map(|(m, b)| *m * b.world_matrix).collect()
            })
            .collect();
        out.animation = Some(ExportAnimation { name: name.to_owned(), skeleton: 0, rate, frames: moved });
        Ok(out)
    }
}

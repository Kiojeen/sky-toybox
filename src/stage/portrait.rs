//! Small pictures of one thing by itself, for lists: a kid in a render style, or a piece of
//! scenery.

use super::{KidShow, Show, Stage, clips};
use super::capture::Picture;
use crate::core::{Kid, Library, Scene};
use egui::{ColorImage, TextureHandle, TextureOptions};
use egui_wgpu::RenderState;
use glam::Vec3;
use data::look::{BackgroundMode, LightRig, LightingPreset, RenderStyle};
use data::scene::MapMeshPlacement;
use render::camera::OrbitCamera;
use render::stage::PendingCapture;
use std::collections::HashMap;

/// Scene id of the portrait stage; no project reaches it.
pub(super) const SCENE: u64 = u64::MAX;

fn bust() -> OrbitCamera {
    OrbitCamera { yaw: 0.38, pitch: 0.06, distance: 15.5, target: Vec3::new(0.0, 10.4, 0.0), ..OrbitCamera::default() }
}

impl Stage {
    pub(super) fn portrait_show(&self, camera: OrbitCamera, style: RenderStyle, kids: usize) -> Show {
        Show {
            camera,
            lighting: LightingPreset::DaylightPrairie,
            style,
            rig: LightRig::default(),
            level: Default::default(),
            background: BackgroundMode::Environment,
            pedestal: false,
            kids: vec![KidShow { visible: true, clip: None, fade: None, layers: Vec::new(), at: Default::default(), wind: None, pose: None }; kids],
            active: 0,
            time: 0.0,
            transparent: false,
            bare: false,
            finish: Default::default(),
        }
    }

    /// The kid from the chest up in `style`.
    pub fn style_portrait(&mut self, gpu: &RenderState, lib: &mut Library, kid: &Kid, style: RenderStyle, size: [u32; 2]) -> anyhow::Result<PendingCapture> {
        let kid = Kid { visible: true, at: Default::default(), play: Default::default(), pose: Default::default(), ..kid.clone() };
        let scene = Scene { id: SCENE, active: kid.id, kids: vec![kid], pedestal: false, ..Scene::default() };
        let mut show = self.portrait_show(bust(), style, 1);
        show.kids[0].clip = clips::at(&lib.clips_of(&scene.kids[0].play), 0.0, true, lib);
        self.picture_later(gpu, lib, &scene, &show, Picture { oversample: 1, ..Picture::new(size[0], size[1]) })
    }

    /// One piece of scenery, framed to fit, on a clear background.
    pub fn piece_portrait(&mut self, gpu: &RenderState, lib: &mut Library, piece: MapMeshPlacement, size: [u32; 2]) -> anyhow::Result<PendingCapture> {
        self.pieces_portrait(gpu, lib, vec![piece], size)
    }

    /// Several pieces together, framed to fit.
    pub fn pieces_portrait(&mut self, gpu: &RenderState, lib: &mut Library, pieces: Vec<MapMeshPlacement>, size: [u32; 2]) -> anyhow::Result<PendingCapture> {
        let scene = Scene { id: SCENE, kids: Vec::new(), props: pieces, pedestal: false, ..Scene::default() };
        let mut show = self.portrait_show(OrbitCamera::default(), RenderStyle::Original, 0);
        show.transparent = true;
        show.background = BackgroundMode::Transparent;
        // Seen small, between dark panels: more light, and less of it from one side.
        show.rig.exposure = 1.5;
        show.rig.fill = 1.6;
        // The first, tiny picture only loads the mesh so it can be measured.
        self.picture_later(gpu, lib, &scene, &show, Picture { oversample: 1, ..Picture::new(64, 64) })?;
        let (lo, hi) = self.portrait_bounds;
        let half = (hi - lo) * 0.5;
        anyhow::ensure!(half.length() > 0.0 && half.is_finite(), "nothing to show");
        show.camera = OrbitCamera { yaw: 0.6, pitch: 0.28, target: (lo + hi) * 0.5, fov_deg: 30.0, ..OrbitCamera::default() };
        // As near as all corners of the box allow.
        let (right, up, back) = show.camera.basis();
        let tall = (show.camera.fov_deg.to_radians() * 0.5).tan();
        let wide = tall * size[0] as f32 / size[1].max(1) as f32;
        let corners = (0..8).map(|i| half * Vec3::new(if i & 1 > 0 { 1.0 } else { -1.0 }, if i & 2 > 0 { 1.0 } else { -1.0 }, if i & 4 > 0 { 1.0 } else { -1.0 }));
        let far = corners.map(|c| (c.dot(up).abs() / tall).max(c.dot(right).abs() / wide) + c.dot(back)).fold(0.0, f32::max);
        show.camera.distance = far * 1.04;
        self.picture_later(gpu, lib, &scene, &show, Picture::new(size[0], size[1]))
    }
}

/// Pictures on their way back from the graphics card at once.
const AT_ONCE: usize = 3;

/// Portraits by name, drawn a few at a time as lists ask for them.
#[derive(Default)]
pub struct Portraits {
    done: HashMap<String, Option<TextureHandle>>,
    /// Drawn, and not here yet.
    coming: Vec<(String, PendingCapture)>,
    /// Asked for this frame and not drawn yet.
    wanted: Vec<String>,
}

impl Portraits {
    /// The picture of `key`, noting that it is wanted.
    pub fn get(&mut self, key: &str) -> Option<TextureHandle> {
        match self.done.get(key) {
            Some(t) => t.clone(),
            None => {
                if self.coming.iter().all(|(k, _)| k != key) {
                    self.wanted.push(key.to_owned());
                }
                None
            }
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Takes in pictures that arrived and draws wanted ones for a few milliseconds. `draw` may
    /// fail; the tile then stays empty.
    pub fn work(&mut self, ctx: &egui::Context, gpu: &RenderState, mut draw: impl FnMut(&str) -> anyhow::Result<PendingCapture>) {
        let done = &mut self.done;
        self.coming.retain(|(key, p)| {
            let Some(picture) = p.poll(&gpu.device) else { return true };
            let texture = picture.ok().map(|c| {
                let image = ColorImage::from_rgba_unmultiplied([c.width as usize, c.height as usize], &c.rgba);
                ctx.load_texture(format!("portrait {key}"), image, TextureOptions::LINEAR)
            });
            done.insert(key.clone(), texture);
            false
        });
        let begun = std::time::Instant::now();
        for key in std::mem::take(&mut self.wanted) {
            if self.coming.len() >= AT_ONCE || begun.elapsed().as_millis() > 8 {
                break;
            }
            match draw(&key) {
                Ok(p) => self.coming.push((key, p)),
                Err(_) => drop(self.done.insert(key, None)),
            }
        }
        if !self.coming.is_empty() {
            ctx.request_repaint();
        }
    }
}

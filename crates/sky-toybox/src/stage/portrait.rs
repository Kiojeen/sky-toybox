//! Small pictures of one thing by itself, for lists: a kid in a render style, or a piece of
//! scenery.

use super::{KidShow, Show, Stage};
use super::capture::Picture;
use crate::core::{Kid, Library, Project, Scene};
use egui::{ColorImage, TextureHandle, TextureOptions};
use egui_wgpu::RenderState;
use glam::Vec3;
use sky_data::look::{BackgroundMode, LightRig, LightingPreset, RenderStyle};
use sky_data::scene::MapMeshPlacement;
use sky_render::camera::OrbitCamera;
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
            kids: vec![KidShow { visible: true, clip: None, fade: None, at: Default::default(), wind: None }; kids],
            active: 0,
            time: 0.0,
            transparent: false,
            bare: false,
            finish: Default::default(),
        }
    }

    /// The kid from the chest up in `style`.
    pub fn style_portrait(&mut self, gpu: &RenderState, lib: &mut Library, kid: &Kid, style: RenderStyle, size: [u32; 2]) -> anyhow::Result<Vec<u8>> {
        let kid = Kid { visible: true, at: Default::default(), play: Default::default(), pose: Default::default(), ..kid.clone() };
        let scene = Scene { id: SCENE, active: kid.id, kids: vec![kid], pedestal: false, ..Scene::default() };
        let show = self.portrait_show(bust(), style, 1);
        self.picture(gpu, lib, &Project::default(), &scene, &show, Picture { oversample: 1, ..Picture::new(size[0], size[1]) })
    }

    /// One piece of scenery, framed to fit, on a clear background.
    pub fn piece_portrait(&mut self, gpu: &RenderState, lib: &mut Library, piece: MapMeshPlacement, size: [u32; 2]) -> anyhow::Result<Vec<u8>> {
        let scene = Scene { id: SCENE, kids: Vec::new(), props: vec![piece], pedestal: false, ..Scene::default() };
        let mut show = self.portrait_show(OrbitCamera::default(), RenderStyle::SkyOriginal, 0);
        show.transparent = true;
        let project = Project::default();
        // The first, tiny picture only loads the mesh so it can be measured.
        self.picture(gpu, lib, &project, &scene, &show, Picture { oversample: 1, ..Picture::new(64, 64) })?;
        let (lo, hi) = self.portrait_bounds;
        let r = (hi - lo).length() * 0.5;
        anyhow::ensure!(r > 0.0 && r.is_finite(), "nothing to show");
        let fov = 30.0f32;
        show.camera = OrbitCamera {
            yaw: 0.6,
            pitch: 0.28,
            distance: r / (fov.to_radians() * 0.5).sin() * 0.92,
            target: (lo + hi) * 0.5,
            fov_deg: fov,
            ..OrbitCamera::default()
        };
        self.picture(gpu, lib, &project, &scene, &show, Picture::new(size[0], size[1]))
    }
}

/// Portraits by name, drawn a few at a time as lists ask for them.
#[derive(Default)]
pub struct Portraits {
    done: HashMap<String, Option<TextureHandle>>,
    /// Asked for this frame and not drawn yet.
    wanted: Vec<String>,
}

impl Portraits {
    /// The picture of `key`, noting that it is wanted.
    pub fn get(&mut self, key: &str) -> Option<TextureHandle> {
        match self.done.get(key) {
            Some(t) => t.clone(),
            None => {
                self.wanted.push(key.to_owned());
                None
            }
        }
    }

    pub fn clear(&mut self) {
        self.done.clear();
        self.wanted.clear();
    }

    /// Draws wanted pictures for a few milliseconds. `draw` may fail; the tile then stays empty.
    pub fn work(&mut self, ctx: &egui::Context, size: [u32; 2], mut draw: impl FnMut(&str) -> anyhow::Result<Vec<u8>>) {
        let begun = std::time::Instant::now();
        let wanted = std::mem::take(&mut self.wanted);
        for key in wanted {
            if begun.elapsed().as_millis() > 8 {
                ctx.request_repaint();
                break;
            }
            let picture = draw(&key).ok().map(|px| {
                let image = ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], &px);
                ctx.load_texture(format!("portrait {key}"), image, TextureOptions::LINEAR)
            });
            self.done.insert(key, picture);
            ctx.request_repaint();
        }
    }
}

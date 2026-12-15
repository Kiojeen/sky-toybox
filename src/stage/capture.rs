//! Pictures of the stage at any size, away from the window.

use super::{Show, Stage};
use crate::core::Library;
use crate::core::jobs::Jobs;
use crate::core::pixels::{blit, make_opaque, plan_tiles, render_limit, tile_ndc};
use crate::core::project::{Project, Scene};
use egui_wgpu::RenderState;
use data::look::BackgroundMode;
use render::camera::CameraCrop;
use render::stage::{CaptureRequest, PendingCapture};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub size: [u32; 2],
    /// Rendered this many times larger and averaged down, for clean edges.
    pub oversample: u32,
    /// Part of the camera's view to take: the view's aspect and a window in -1..1. `None` takes
    /// the camera's own view at the picture's aspect.
    pub window: Option<(f32, [f32; 2], [f32; 2])>,
}

impl Picture {
    pub fn new(width: u32, height: u32) -> Self {
        Self { size: [width, height], oversample: 2, window: None }
    }
}

impl Stage {
    /// Renders `show` of `scene` as straight-alpha RGBA rows from the top. The window's own
    /// picture is left alone.
    pub fn picture(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, scene: &Scene, show: &Show, p: Picture) -> anyhow::Result<Vec<u8>> {
        let was = self.set.scene;
        let out = self.picture_of(gpu, lib, project, &[(scene, show)], p);
        self.back_to(gpu, was);
        out
    }

    /// Pictures of other scenes leave the open one on the stage, as panels read it.
    fn back_to(&mut self, gpu: &RenderState, scene: u64) {
        if scene != 0 {
            self.bring(gpu, scene);
        }
    }

    /// Draws a small picture of a portrait scene without waiting for its pixels.
    pub(super) fn picture_later(&mut self, gpu: &RenderState, lib: &mut Library, scene: &Scene, show: &Show, p: Picture) -> anyhow::Result<PendingCapture> {
        let was = self.set.scene;
        let [width, height] = p.size;
        let background = show.transparent.then_some(BackgroundMode::Transparent);
        self.render.begin_capture(gpu, CaptureRequest { width, height, supersample: p.oversample, background })?;
        self.draw(gpu, lib, &Project::default(), scene, show, &egui::Context::default(), &mut Jobs::default());
        let out = self.render.finish_capture_later(gpu);
        let boxes = self.render.map_layer_world_bounds();
        self.portrait_bounds = boxes.iter().fold((glam::Vec3::INFINITY, glam::Vec3::NEG_INFINITY), |(lo, hi), b| (lo.min(b.1), hi.max(b.2)));
        self.back_to(gpu, was);
        out
    }

    /// Draws `layers` one over the other, as their finish says, and leaves the last one's scene
    /// on the stage.
    pub(super) fn picture_of(&mut self, gpu: &RenderState, lib: &mut Library, project: &Project, layers: &[(&Scene, &Show)], p: Picture) -> anyhow::Result<Vec<u8>> {
        let [w, h] = p.size;
        let limit = render_limit(w, h, p.oversample, gpu.device.limits().max_texture_dimension_2d);
        let plan = plan_tiles(w, h, p.oversample, limit);
        let (aspect, lo, hi) = p.window.unwrap_or((w as f32 / h.max(1) as f32, [-1.0; 2], [1.0; 2]));
        let see_through = layers.iter().any(|(_, s)| s.transparent || s.background == BackgroundMode::Transparent);
        let whole = plan.origins.len() == 1 && p.window.is_none();
        let ctx = egui::Context::default();
        let mut jobs = Jobs::default();
        let mut out = if whole { Vec::new() } else { vec![0u8; w as usize * h as usize * 4] };
        for origin in &plan.origins {
            self.render.begin_capture(
                gpu,
                CaptureRequest {
                    width: plan.tile[0],
                    height: plan.tile[1],
                    supersample: plan.ss,
                    background: see_through.then_some(BackgroundMode::Transparent),
                },
            )?;
            if !whole {
                self.render.screen_window = [
                    origin[0] as f32 / w as f32,
                    origin[1] as f32 / h as f32,
                    plan.tile[0] as f32 / w as f32,
                    plan.tile[1] as f32 / h as f32,
                ];
            }
            for (scene, show) in layers {
                let mut show = (*show).clone();
                if see_through {
                    show.background = BackgroundMode::Transparent;
                    show.transparent = true;
                }
                if !whole {
                    let (min, max) = tile_ndc(lo, hi, w, h, *origin, plan.tile);
                    show.camera.crop = Some(CameraCrop { aspect, min, max });
                }
                self.draw(gpu, lib, project, scene, &show, &ctx, &mut jobs);
            }
            self.render.screen_window = [0.0, 0.0, 1.0, 1.0];
            let tile = self.render.finish_capture(gpu)?;
            if whole {
                out = tile.rgba;
            } else {
                blit(&mut out, w, h, &tile.rgba, tile.width, tile.height, *origin);
            }
        }
        if !see_through {
            make_opaque(&mut out);
        }
        Ok(out)
    }
}

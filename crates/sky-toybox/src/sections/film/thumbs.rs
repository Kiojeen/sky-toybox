//! Small pictures of the shots for the timeline, made one at a time while nothing else is busy.

use super::Film;
use crate::core::{Cx, Scene};
use crate::stage::Stage;
use crate::stage::capture::Picture;
use egui::{ColorImage, TextureHandle, TextureOptions};
use sky_film::{Aspect, Join, Shot};

/// Height in pixels.
const TALL: u32 = 96;

pub struct Thumb {
    pub image: TextureHandle,
    /// What it shows, to see when it is out of date.
    shot: Shot,
    scene: Scene,
    aspect: Aspect,
}

impl Film {
    pub(super) fn draw_thumbs(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let film = &cx.session.project.film;
        self.thumbs.retain(|id, _| film.shot(*id).is_some());
        if self.playing || self.export.is_running() || cx.lib.outfits.is_none() || !stage.render.is_ready() || cx.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let next = film.shots.iter().find(|s| {
            let Some(scene) = cx.session.project.scene_by_id(s.scene) else { return false };
            let old = self.thumbs.get(&s.id).is_some_and(|t| t.aspect == film.aspect && same(&t.shot, s) && t.scene == *scene);
            !old && stage.has_level(scene)
        });
        let Some(shot) = next.cloned() else { return };
        let Some(scene) = cx.session.project.scene_by_id(shot.scene).cloned() else { return };
        let aspect = film.aspect;
        let wide = ((TALL as f32 * aspect.ratio()).round() as u32).max(16);
        let Cx { gpu, lib, session, ctx, .. } = cx;
        let px = stage.film_still(gpu, lib, &session.project, &shot, Picture::new(wide, TALL));
        // One that cannot be drawn is not tried again until it changes.
        let px = px.unwrap_or_else(|_| vec![0; (wide * TALL * 4) as usize]);
        let image = ctx.load_texture(format!("shot {}", shot.id), ColorImage::from_rgba_unmultiplied([wide as usize, TALL as usize], &px), TextureOptions::LINEAR);
        self.thumbs.insert(shot.id, Thumb { image, shot, scene, aspect });
        ctx.request_repaint();
    }
}

/// Whether two states of a shot begin with the same picture.
fn same(a: &Shot, b: &Shot) -> bool {
    let plain = |s: &Shot| Shot { name: String::new(), secs: 0.0, join: Join::Cut, ..s.clone() };
    a == b || plain(a) == plain(b)
}

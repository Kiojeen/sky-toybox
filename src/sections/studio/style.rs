//! Render styles as pictures of the selected kid.

use super::tiles::{Face, LABEL, Tile, tile};
use crate::core::{Cx, Outfit};
use crate::stage::Stage;
use crate::stage::portrait::Portraits;
use egui::vec2;
use data::look::{RenderStyle, RenderStyleGroup};
use ui::widgets::{scroll_body, section_label};

const SIZE: [u32; 2] = [208, 156];
const LEAST: f32 = 92.0;

#[derive(Default)]
pub struct Styles {
    pictures: Portraits,
    of: Option<Outfit>,
}

impl Styles {
    /// A picker for `now`. Returns the style clicked.
    pub fn pick(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage, now: RenderStyle) -> Option<RenderStyle> {
        let kid = cx.session.project.kid().cloned().unwrap_or_default();
        if self.of.as_ref() != Some(&kid.outfit) && !ui.input(|i| i.pointer.any_down()) {
            self.of = Some(kid.outfit.clone());
            self.pictures.clear();
        }
        let mut out = None;
        const GAP: f32 = 4.0;
        let wide = ui.available_width();
        let cols = ((wide + GAP) / (LEAST + GAP)).floor().max(1.0);
        let w = ((wide - GAP * (cols - 1.0)) / cols).floor();
        let size = vec2(w, (w * 0.75).round() + LABEL);
        for g in RenderStyleGroup::ALL {
            section_label(ui, g.label());
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                let all: Vec<_> = RenderStyle::ALL.into_iter().filter(|s| s.group() == g).collect();
                for line in all.chunks(cols as usize) {
                    ui.horizontal(|ui| {
                        for &s in line {
                            // Only asked for when in view, so opening the panel stays quick.
                            let at = egui::Rect::from_min_size(ui.cursor().min, size);
                            let picture = if ui.is_rect_visible(at) { self.pictures.get(s.name()) } else { None };
                            let t = Tile { name: s.label(), face: Face::Picture(picture.as_ref()), on: s == now, dot: None, mark: None };
                            if tile(ui, size, &t).on_hover_text(s.description()).clicked() {
                                out = Some(s);
                            }
                        }
                    });
                }
            });
        }
        if cx.lib.outfits.is_some() && (cx.lib.anims.is_some() || !cx.lib.is_loading()) {
            let Cx { gpu, lib, ctx, .. } = cx;
            self.pictures.work(ctx, gpu, |name| {
                let s = RenderStyle::from_name(name).unwrap_or_default();
                stage.style_portrait(gpu, lib, &kid, s, SIZE)
            });
        }
        out
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        scroll_body(ui, "styles", |ui| {
            let now = cx.session.project.scene().style;
            if let Some(s) = self.pick(ui, cx, stage, now) {
                cx.session.project.scene_mut().style = s;
            }
        });
    }
}

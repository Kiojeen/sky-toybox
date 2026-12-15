//! Who stands on the plate: the kid at a moment of its emote, followed as it changes.

use crate::core::{Cx, Kid, PrintPlan, Project};
use crate::stage::Stage;
use crate::stage::figure::{Hold, bare};
use egui::{ColorImage, TextureHandle, TextureOptions};
use sky_exchange::scene::ExportSceneData;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Size of the small picture in pixels.
pub const PORTRAIT: [u32; 2] = [168, 220];

#[derive(Clone, PartialEq)]
struct Key {
    kid: Kid,
    how: Hold,
    repaints: BTreeMap<String, PathBuf>,
}

#[derive(Default)]
pub struct Subject {
    /// What the picture shows, and what the meshes are.
    seen: Option<Key>,
    cast: Option<Key>,
    pub portrait: Option<TextureHandle>,
    pub scene: Option<Arc<ExportSceneData>>,
    /// Counts the meshes taken, to tell one from the next.
    pub version: u64,
    pub error: Option<String>,
}

/// The kid the plan names, or the selected one.
pub fn kid(project: &Project) -> Option<&Kid> {
    project.print.kid.and_then(|id| project.find_kid(id)).or(project.kid())
}

/// The moment the kid is held at: the plan's, or where it is paused.
pub fn moment(plan: &PrintPlan, kid: &Kid) -> f32 {
    plan.moment.or(kid.play.paused).unwrap_or(0.0).clamp(0.0, 1.0)
}

fn hold(project: &Project, kid: &Kid) -> Hold {
    let scene = project.scenes.iter().find(|s| s.kid(kid.id).is_some());
    Hold { moment: moment(&project.print, kid), wind: scene.filter(|_| project.print.wind).map(|s| s.wind) }
}

impl Subject {
    /// Takes the kid again when it looks different. Meshes wait until the pointer is let go.
    pub fn follow(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let project = &cx.session.project;
        let Some(k) = kid(project) else {
            *self = Self { version: self.version, ..Self::default() };
            return;
        };
        let reading = cx.lib.outfits.is_none() || !stage.render.is_ready() || (!k.play.clips.is_empty() && cx.lib.anims.is_none() && cx.lib.is_loading());
        if reading {
            return;
        }
        let key = Key { kid: bare(k), how: hold(project, k), repaints: project.repaints.clone() };
        let meshes = self.cast.as_ref() != Some(&key) && !cx.ctx.input(|i| i.pointer.any_down());
        if !meshes && self.seen.as_ref() == Some(&key) {
            return;
        }
        match stage.hold(cx.gpu, cx.lib, project, k, &key.how, PORTRAIT, meshes) {
            Ok(held) => {
                let [w, h] = PORTRAIT.map(|v| v as usize);
                let image = ColorImage::from_rgba_unmultiplied([w, h], &held.picture);
                match &mut self.portrait {
                    Some(t) => t.set(image, TextureOptions::LINEAR),
                    None => self.portrait = Some(cx.ctx.load_texture("print portrait", image, TextureOptions::LINEAR)),
                }
                if let Some(s) = held.scene {
                    (self.scene, self.cast) = (Some(Arc::new(s)), Some(key.clone()));
                    self.version += 1;
                }
                self.error = None;
            }
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                self.cast = Some(key.clone());
            }
        }
        self.seen = Some(key);
        cx.ctx.request_repaint();
    }
}

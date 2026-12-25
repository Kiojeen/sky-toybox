//! Things to put in a scene: the game's scenery, props from the closet and the user's models.

use super::tiles::{self, Face, Tile, item_face};
use crate::core::pick::{self, Pick};
use crate::core::{Action, Cx};
use crate::stage::Stage;
use crate::stage::place::{Dragged, Kind, pretty_name, scenery};
use crate::stage::portrait::Portraits;
use data::kid::catalog::OutfitSlot;
use ui::icon::{Icon, icon_text_button};
use ui::theme::space;
use ui::widgets::{empty_state, hint, search_field_id, tab_strip};
use std::path::PathBuf;
use std::sync::Arc;

const SIZE: [u32; 2] = [144, 108];

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Scenery,
    Closet,
    Yours,
}

#[derive(Default)]
pub struct Props {
    tab: Tab,
    text: String,
    kind: Option<Kind>,
    pictures: Portraits,
    /// What was asked for and the meshes that match.
    shown: Option<((String, Option<Kind>, usize), Vec<usize>)>,
    pick: Option<Pick>,
}

impl Props {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if let Some(path) = pick::chosen(&mut self.pick) {
            import(cx, stage, &path);
        }
        if cx.lib.outfits.is_none() || cx.lib.stage_meshes.is_empty() {
            super::waiting(ui, cx);
            return;
        }
        self.tab = tab_strip(ui, self.tab, &[(Tab::Scenery, "Scenery"), (Tab::Closet, "Held props"), (Tab::Yours, "Your models")]);
        if self.tab != Tab::Yours {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                search_field_id(ui, &mut self.text, "Search props", Some(egui::Id::unique("prop-search")), ui.available_width());
            });
        }
        egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 2, top: 0, bottom: 4 }).show(ui, |ui| match self.tab {
            Tab::Scenery => self.scenery(ui, cx, stage),
            Tab::Closet => self.closet(ui, cx),
            Tab::Yours => self.yours(ui, cx, stage),
        });
    }

    fn scenery(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            if ui.selectable_label(self.kind.is_none(), "All").clicked() {
                self.kind = None;
            }
            for k in Kind::ALL {
                if ui.selectable_label(self.kind == Some(k), k.label()).clicked() {
                    self.kind = Some(k);
                }
            }
        });
        ui.add_space(space::XS);
        let meshes = Arc::clone(&cx.lib.stage_meshes);
        let want = (self.text.trim().to_lowercase(), self.kind, meshes.len());
        if self.shown.as_ref().is_none_or(|(w, _)| *w != want) {
            let words: Vec<&str> = want.0.split_whitespace().collect();
            let fits = |name: &str| {
                let (raw, nice) = (name.to_lowercase(), pretty_name(name).to_lowercase());
                words.iter().all(|w| raw.contains(w) || nice.contains(w))
            };
            let mut list: Vec<usize> = (0..meshes.len()).filter(|&i| want.1.is_none_or(|k| Kind::of(&meshes[i].name) == k) && fits(&meshes[i].name)).collect();
            list.sort_by_cached_key(|&i| pretty_name(&meshes[i].name).to_lowercase());
            self.shown = Some((want, list));
        }
        let Some((_, list)) = &self.shown else { return };
        if list.is_empty() {
            empty_state(ui, Icon::Search, "Nothing by that name", "The game names its meshes in English: try rock, tree, temple or lantern.", None);
            return;
        }
        let pictures = &mut self.pictures;
        tiles::grid(ui, "scenery", list.len(), 92.0, 0.75, |ui, i, size| {
            let m = &meshes[list[i]];
            let name = pretty_name(&m.name);
            let picture = pictures.get(&m.name);
            let r = tiles::tile(ui, size, &Tile { name: &name, face: Face::Picture(picture.as_ref()), on: false, dot: None, mark: None });
            r.dnd_set_drag_payload(Dragged::Scenery(m.name.clone()));
            if r.clicked() {
                cx.act(Action::PlaceProp(m.name.clone()));
            }
            r.on_hover_text(format!("{}\nClick to place it by the kid, or drag it into the view", m.name));
        });
        if cx.lib.outfits.is_none() {
            return;
        }
        let crate::core::Cx { gpu, lib, ctx, .. } = cx;
        self.pictures.work(ctx, gpu, |name| {
            let e = meshes.iter().find(|m| m.name == name).ok_or_else(|| anyhow::anyhow!("gone"))?;
            let piece = scenery(e, &lib.world_textures, [0.0; 3]);
            stage.piece_portrait(gpu, lib, piece, SIZE)
        });
    }

    fn closet(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(c) = cx.lib.outfits.clone() else { return };
        let q = self.text.trim().to_lowercase();
        let list: Vec<usize> = c
            .by_slot
            .get(&OutfitSlot::Prop)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&i| {
                let it = &c.items[i];
                !it.slot.is_none_item(it) && crate::stage::place::can_place(it) && (q.is_empty() || it.display_name.to_lowercase().contains(&q) || it.name.to_lowercase().contains(&q))
            })
            .collect();
        if list.is_empty() {
            empty_state(ui, Icon::Search, "Nothing by that name", "These are the props kids can carry: instruments, umbrellas, lanterns and toys.", None);
            return;
        }
        tiles::grid(ui, "held", list.len(), 84.0, 0.8, |ui, i, size| {
            let it = &c.items[list[i]];
            let face = item_face(ui.ctx(), cx.lib, it, None, 48.0);
            let r = tiles::tile(ui, size, &Tile { name: &it.display_name, face, on: false, dot: None, mark: None });
            r.dnd_set_drag_payload(Dragged::Prop(it.name.clone()));
            if r.clicked() {
                cx.act(Action::PlaceProp(it.name.clone()));
            }
            r.on_hover_text("Click to stand it by the kid, or drag it into the view. To carry it, pick it in the closet.");
        });
    }

    fn yours(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        ui.add_space(space::S);
        if icon_text_button(ui, Icon::Import, "Open a model").clicked() {
            let start = cx.prefs.exports();
            self.pick = Some(Pick::open(cx.ctx, &start, "Open a model", Some(("Models", &["glb", "gltf", "obj", "mesh"]))));
        }
        let drop = if phone::HERE { "" } else { " You can also drop files on the window." };
        hint(ui, format!("glTF, OBJ and Sky .mesh files, placed at their real size beside the selected kid.{drop}"));
        let mut again: Option<PathBuf> = None;
        let mut seen = std::collections::BTreeSet::new();
        for s in &cx.session.project.scenes {
            for p in &s.props {
                if let Some(f) = p.mesh_name.strip_prefix(crate::stage::exchange::IMPORT_PREFIX) && seen.insert(f.to_owned()) {
                    if seen.len() == 1 {
                        ui::widgets::section_label(ui, "In this project");
                    }
                    let name = std::path::Path::new(f).file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if ui::widgets::text_row(ui, false, Some(Icon::Grid), &name, "add again").on_hover_text(f).clicked() {
                        again = Some(f.into());
                    }
                }
            }
        }
        if let Some(p) = again {
            import(cx, stage, &p);
        }
    }
}

pub fn import(cx: &mut Cx, stage: &mut Stage, path: &std::path::Path) {
    if let Err(e) = stage.import_model(&mut cx.session.project, cx.lib, path, None) {
        cx.notes.error(format!("{e:#}"));
    }
}

/// Models dropped on the window.
pub fn take_files(cx: &mut Cx, stage: &mut Stage) {
    let files: Vec<PathBuf> = cx.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    for f in files.into_iter().filter(|f| crate::stage::exchange::can_place(f)) {
        import(cx, stage, &f);
    }
}

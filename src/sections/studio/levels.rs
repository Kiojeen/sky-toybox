//! Every level of the game by realm, and the small built-in sets.

use super::tiles::readable;
use crate::core::thumbs::{self, Thumbs, level_key};
use crate::core::{Action, Cx};
use crate::stage::Stage;
use crate::stage::capture::Picture;
use crate::stage::place::Dragged;
use egui::{Color32, Rect, pos2, vec2};
use data::game::LevelInfo;
use data::world::World;
use data::world::camera_spots::{CameraSpot, SpotKind};
use ui::icon::{Icon, icon_button, icon_text_button, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::{empty_state, fold, hint, paint_text, progress_bar, row, scroll_body, search_field_id, text_row};
use std::collections::HashMap;
use std::sync::Arc;

const ROW: f32 = 44.0;
/// A level stands this long before its picture is taken, so late textures are in.
const SETTLE: f64 = 2.5;

#[derive(Default)]
pub struct Levels {
    pub(super) text: String,
    pub(super) thumbs: Thumbs,
    /// The realm the cards of a phone are kept to.
    pub(super) realm: Option<&'static str>,
    /// Landmark icon of each level that has one.
    pub(super) icons: Option<HashMap<String, String>>,
    /// The level on the stage, when it got there, and whether its picture was taken.
    stood: Option<(String, f64, bool)>,
    tour: Option<Tour>,
    /// Levels without a picture.
    missing: Option<Vec<String>>,
}

/// Going through every level that has no picture yet.
struct Tour {
    /// Still to do, last first.
    left: Vec<String>,
    total: usize,
}

impl Levels {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if cx.lib.levels.is_empty() {
            super::waiting(ui, cx);
            return;
        }
        if ui::form::has_head() {
            self.cards(ui, cx, stage);
            let inset = egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 0));
            inset.show(ui, |ui| {
                super::level_music::card(ui, cx);
                self.tour_row(ui, cx, stage);
            });
            ui.add_space(space::L);
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            search_field_id(ui, &mut self.text, "Search levels, spirits, realms", Some(egui::Id::unique("level-search")), ui.available_width());
        });
        // On a phone the list comes first, and what is needed now and then below it.
        let after = ui::form::flows();
        if !after {
            self.tour_row(ui, cx, stage);
            super::level_music::card(ui, cx);
        }
        self.landmarks(cx);
        let levels = Arc::clone(&cx.lib.levels);
        let now = cx.session.project.scene().level.as_ref().map(|l| l.id.clone());
        let found = self.find(&levels, cx);
        scroll_body(ui, "levels", |ui| {
            if let Some(l) = now.as_ref().and_then(|n| levels.iter().find(|l| &l.id == n)) {
                let what = format!("{} with everything placed in it, for Blender and other programs", l.title);
                if icon_text_button(ui, Icon::Export, "Save this level as a 3D model\u{2026}").on_hover_text(what).clicked() {
                    cx.act(Action::Export);
                }
                ui.add_space(space::XS);
            }
            if self.text.trim().is_empty() {
                if text_row(ui, now.is_none(), Some(Icon::Home), "No level", "studio and small sets").clicked() && now.is_some() {
                    to_studio(cx, stage);
                }
                let mut realm = "";
                for l in levels.iter() {
                    if l.realm == realm {
                        continue;
                    }
                    realm = l.realm;
                    let of: Vec<&LevelInfo> = levels.iter().filter(|x| x.realm == realm).collect();
                    let open = now.as_ref().map_or(realm == "Isle of Dawn" || realm == "Home", |n| of.iter().any(|l| &l.id == n));
                    fold(ui, realm, open, |ui| {
                        for l in &of {
                            self.level(ui, cx, l, now.as_deref() == Some(&l.id), "");
                        }
                    });
                }
            } else if found.is_empty() {
                empty_state(ui, Icon::Search, "No level found", "Search by level, realm or the name of a spirit you meet there.", None);
            } else {
                for (i, why) in &found {
                    let l = &levels[*i];
                    self.level(ui, cx, l, now.as_deref() == Some(&l.id), why);
                }
            }
            ui.add_space(space::M);
            if now.is_none() && self.text.trim().is_empty() {
                hint(ui, if after { "Tap a level to load it. Small sets are under Light, Background." } else { "Click a level to load it, or drag it onto the view. Small sets are under Light, Background." });
            }
        });
        if after {
            super::level_music::card(ui, cx);
            self.tour_row(ui, cx, stage);
            ui.add_space(space::L);
        }
    }

    pub(super) fn landmarks(&mut self, cx: &Cx) {
        if self.icons.is_none() && let Some(w) = &cx.lib.world {
            self.icons = Some(w.landmarks.iter().filter(|l| !l.icon.is_empty()).map(|l| (l.level.clone(), l.icon.clone())).collect());
        }
    }

    /// Matches by title, folder, realm and the spirits found there, with the reason.
    pub(super) fn find(&self, levels: &[LevelInfo], cx: &Cx) -> Vec<(usize, String)> {
        let q = self.text.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let world = cx.lib.world.as_deref();
        levels
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                if l.title.to_lowercase().contains(&q) || l.id.to_lowercase().contains(&q) {
                    return Some((0, i, l.realm.to_owned()));
                }
                if let Some(s) = world.and_then(|w| w.spirits.iter().find(|s| s.named && s.levels.contains(&l.id) && s.name.to_lowercase().contains(&q))) {
                    return Some((1, i, format!("{} is here", s.name)));
                }
                l.realm.to_lowercase().contains(&q).then(|| (2, i, l.realm.to_owned()))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|(_, i, why)| (i, why))
            .collect()
    }

    fn level(&mut self, ui: &mut egui::Ui, cx: &mut Cx, l: &LevelInfo, on: bool, why: &str) {
        let (rect, r) = row(ui, on, ROW);
        if ui.is_rect_visible(rect) {
            let p = palette();
            let pic = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(64.0, ROW - 8.0));
            match self.thumbs.get(ui.ctx(), &level_key(&l.id)) {
                Some(t) => {
                    ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    ui.painter().rect_filled(pic, 3.0, p.inset);
                    let icon = self.icons.as_ref().and_then(|m| m.get(&l.id)).and_then(|n| cx.lib.icons.get(ui.ctx(), n, 24.0));
                    let at = Rect::from_center_size(pic.center(), vec2(24.0, 24.0));
                    match icon {
                        Some(i) => i.paint(ui.painter(), at, readable([0.72, 0.74, 0.78])),
                        None => paint_icon(ui.painter(), at.shrink(3.0), Icon::World, p.text_weak.gamma_multiply(0.6)),
                    }
                }
            }
            let (x, w) = (pic.right() + space::S, rect.right() - pic.right() - 2.0 * space::S);
            let note = if why.is_empty() { l.id.as_str() } else { why };
            paint_text(ui.painter(), pos2(x, rect.center().y - 8.0), &l.title, Type::Body.font(), p.text, w);
            paint_text(ui.painter(), pos2(x, rect.center().y + 9.0), note, Type::Caption.font(), p.text_weak, w);
        }
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, &l.title));
        r.dnd_set_drag_payload(Dragged::Level(l.id.clone()));
        if r.clicked() && !on {
            cx.act(Action::UseLevel(l.id.clone()));
        }
        r.on_hover_ui(|ui| about(ui, cx, l));
    }

    /// Offers to make the pictures that are missing, or says how far that has come.
    pub(super) fn tour_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let inset = egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 8, top: 0, bottom: 4 });
        if let Some(t) = &self.tour {
            let mut stop = false;
            inset.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(Type::Caption.weak(format!("Picture {} of {}", t.total - t.left.len() + 1, t.total)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        stop = icon_button(ui, Icon::Close, "Stop making pictures").clicked();
                        let w = ui.available_width();
                        progress_bar(ui, w, Some((t.total - t.left.len()) as f32 / t.total.max(1) as f32));
                    });
                });
            });
            if stop {
                self.tour = None;
                stage.end_tour();
            }
            return;
        }
        let missing = self.missing.get_or_insert_with(|| cx.lib.levels.iter().filter(|l| !thumbs::exists(&level_key(&l.id))).map(|l| l.id.clone()).collect());
        if missing.len() > 4 && self.text.trim().is_empty() {
            inset.show(ui, |ui| {
                let about = "Opens each level behind the scenes and keeps a small picture of it. You can go on working.";
                if icon_text_button(ui, Icon::Image, &format!("Make pictures of {} levels", missing.len())).on_hover_text(about).clicked() {
                    let mut left = std::mem::take(missing);
                    left.reverse();
                    self.tour = Some(Tour { total: left.len(), left });
                }
            });
        }
    }

    /// Goes on with the pictures that were asked for.
    pub fn tour(&mut self, cx: &mut Cx, stage: &mut Stage) {
        let Some(t) = &mut self.tour else { return };
        let Some(id) = t.left.last() else {
            self.tour = None;
            self.missing = None;
            stage.end_tour();
            return;
        };
        cx.ctx.request_repaint_after(std::time::Duration::from_millis(60));
        // The level the user is waiting for comes first.
        if stage.set().loading().is_some() {
            return;
        }
        let world = cx.lib.world.clone();
        let spot = world.as_ref().and_then(|w| overlook(w, id));
        if let Some(done) = stage.level_picture(cx.gpu, cx.lib, id, spot, thumbs::SIZE) {
            match done {
                Ok(px) => thumbs::save(&level_key(id), px),
                Err(e) => eprintln!("no picture of {id}: {e:#}"),
            }
            t.left.pop();
        }
    }

    /// Takes a picture of a freshly loaded level for the list, and goes on with the others.
    pub fn watch(&mut self, cx: &mut Cx, stage: &mut Stage) {
        self.tour(cx, stage);
        let scene = cx.session.project.scene();
        let Some(level) = scene.level.as_ref().filter(|_| stage.set().is_ready()) else {
            self.stood = None;
            return;
        };
        let (_, since, taken) = match &mut self.stood {
            Some(s) if s.0 == level.id => s,
            s => s.insert((level.id.clone(), cx.now, false)),
        };
        if *taken || cx.now - *since < SETTLE || level.origin.is_none() {
            return;
        }
        *taken = true;
        let key = level_key(&level.id);
        if self.thumbs.get(cx.ctx, &key).is_some() {
            return;
        }
        // From the game's own overlook where there is one, without kids.
        let own = stage.camera.clone();
        if let Some(s) = cx.lib.world.as_ref().and_then(|w| overlook(w, &level.id)) {
            super::spots::use_spot(stage, scene, s);
        }
        let mut show = stage.live(scene, cx.lib, 0.0);
        stage.camera = own;
        for k in &mut show.kids {
            k.visible = false;
        }
        show.style = Default::default();
        let [w, h] = thumbs::SIZE;
        if let Ok(px) = stage.picture(cx.gpu, cx.lib, &cx.session.project, scene, &show, Picture::new(w, h)) {
            thumbs::save(&key, px);
        }
    }
}

/// The game's own view over a level, where it has one.
fn overlook<'a>(w: &'a World, id: &'a str) -> Option<&'a CameraSpot> {
    w.spots_in(id).find(|s| s.kind == SpotKind::Shrine)
}

fn about(ui: &mut egui::Ui, cx: &Cx, l: &LevelInfo) {
    ui.set_max_width(280.0);
    ui.label(Type::Strong.text(&l.title));
    ui.label(Type::Caption.weak(format!("{}, folder {}", l.realm, l.id)));
    let Some(w) = &cx.lib.world else { return };
    let here: Vec<&str> = w.spirits.iter().filter(|s| s.named && s.levels.first() == Some(&l.id)).map(|s| s.name.as_str()).collect();
    if !here.is_empty() {
        ui.add_space(space::XS);
        let more = if here.len() > 8 { format!(" and {} more", here.len() - 8) } else { String::new() };
        ui.label(format!("Spirits: {}{more}", here[..here.len().min(8)].join(", ")));
    }
    let spots = w.spots_in(&l.id).count();
    if spots > 0 {
        ui.label(format!("{spots} of the game's cameras, under Camera"));
    }
}

/// Leaves the level for the studio: the kid on the floor again, the view where the kid is.
/// Shots already filmed in the scene keep their level: the studio is then a scene of its own.
pub fn to_studio(cx: &mut Cx, stage: &mut Stage) {
    if let Some(said) = crate::sections::film::keep_filmed(&mut cx.session.project, cx.lib, &None) {
        stage.stop_walk(&mut cx.session.project);
        cx.notes.info(said);
    } else {
        let scene = cx.session.project.scene_mut();
        scene.level = None;
        scene.pedestal = true;
        for k in &mut scene.kids {
            k.at.offset[1] = 0.0;
        }
    }
    let scene = cx.session.project.scene();
    stage.camera = Default::default();
    if let Some(k) = scene.active_kid() {
        stage.camera.target += glam::Vec3::from(k.at.offset);
    }
}

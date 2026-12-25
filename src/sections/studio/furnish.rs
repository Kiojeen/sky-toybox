//! Furniture, lights, plants and everything else the game lets players put down, to place in any
//! level or the studio, and small sets of them.

use super::tiles::{self, Face, Tile};
use crate::core::Cx;
use crate::stage::Stage;
use crate::stage::build::{fresh, hung};
use crate::stage::place::Dragged;
use crate::stage::portrait::Portraits;
use data::scene::LEVEL_SCALE;
use egui::{Color32, Rect, pos2, vec2};
use glam::{Quat, Vec3};
use items::sets::{Laid, SETS};
use items::{Item, Shelf};
use std::f32::consts::PI;
use ui::icon::{Icon, icon_text_button};
use ui::palette;
use ui::theme::{self, Type, space};
use ui::widgets::{empty_state, floating_frame, hint, paint_text, row, scroll_body, search_field_id, tab_strip};

const SIZE: [u32; 2] = [160, 124];

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Items,
    Sets,
}

#[derive(Default)]
pub struct Furnish {
    tab: Tab,
    items: Browser,
    sets: Sets,
}

impl Furnish {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        if cx.lib.items.is_none() {
            super::waiting(ui, cx);
            return;
        }
        self.tab = tab_strip(ui, self.tab, &[(Tab::Items, "All"), (Tab::Sets, "Sets")]);
        match self.tab {
            Tab::Items => tiles::margin(ui, |ui| self.items.show(ui, cx, stage)),
            Tab::Sets => self.sets.show(ui, cx, stage),
        }
    }
}

/// What was asked of the list: words and shelf.
type Asked = (String, Option<Shelf>);

#[derive(Default)]
struct Browser {
    text: String,
    shelf: Option<Shelf>,
    pictures: Portraits,
    shown: Option<(Asked, Vec<usize>)>,
}

impl Browser {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(items) = cx.lib.items.clone() else { return };
        search_field_id(ui, &mut self.text, "Search items", Some(egui::Id::unique("item-search")), ui.available_width());
        ui.add_space(space::XS);
        let now = self.shelf.map_or("Every shelf", Shelf::label);
        // Tall enough for every shelf without scrolling.
        egui::ComboBox::from_id_salt("shelf").width(ui.available_width()).height(480.0).selected_text(now).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.shelf, None, "Every shelf");
            for s in Shelf::ALL {
                ui.selectable_value(&mut self.shelf, Some(s), s.label());
            }
        });
        ui.add_space(space::XS);

        let want: Asked = (self.text.trim().to_lowercase(), self.shelf);
        if self.shown.as_ref().is_none_or(|(w, _)| *w != want) {
            let words: Vec<&str> = want.0.split_whitespace().collect();
            let fits = |i: &Item| {
                let (title, shelf) = (i.title.to_lowercase(), i.shelf.label().to_lowercase());
                words.iter().all(|w| title.contains(w) || shelf.contains(w) || i.def.to_lowercase().contains(w))
            };
            let list = items.all().iter().enumerate();
            let list = list.filter(|(_, i)| want.1.is_none_or(|s| i.shelf == s) && fits(i)).map(|(n, _)| n).collect();
            self.shown = Some((want, list));
        }
        let Some((_, list)) = &self.shown else { return };
        if list.is_empty() {
            empty_state(ui, Icon::Search, "Nothing by that name", "Try chair, table, lamp, plant or rug.", None);
            return;
        }
        let mut place = None;
        let pictures = &mut self.pictures;
        tiles::grid(ui, "placeables", list.len(), 92.0, 0.78, |ui, n, size| {
            let i = &items.all()[list[n]];
            let picture = pictures.get(&i.id);
            let r = tiles::tile(ui, size, &Tile { name: &i.title, face: Face::Picture(picture.as_ref()), on: false, dot: None, mark: None });
            r.dnd_set_drag_payload(Dragged::Placeable(i.id.clone()));
            if r.clicked() {
                place = Some(i);
            }
            r.on_hover_ui(|ui| about(ui, i));
        });
        if let Some(i) = place {
            stage.place_item(&mut cx.session.project, i, None);
        }
        if cx.lib.outfits.is_none() {
            // Nothing can be drawn yet, and a picture that failed is not tried again.
            return;
        }
        let crate::core::Cx { gpu, lib, ctx, .. } = cx;
        self.pictures.work(ctx, gpu, |id| {
            let i = items.get(id).ok_or_else(|| anyhow::anyhow!("gone"))?;
            // Seen from -Z, where items face.
            let turn = if i.wall { hung(180.0, 0.0) } else { Quat::from_rotation_y(if i.away { PI } else { 0.0 }) };
            stage.piece_portrait(gpu, lib, fresh(i, Vec3::ZERO, turn), SIZE)
        });
    }
}

fn about(ui: &mut egui::Ui, i: &Item) {
    ui.set_max_width(260.0);
    ui.label(Type::Strong.text(&i.title));
    if i.stretches {
        ui.label("A building block: its width, height and depth can be changed.");
    }
    ui.label(Type::Caption.weak(if ui::form::touch(ui.ctx()) { "Tap it to place it" } else if i.wall { "Drag it onto a wall, or click to place it" } else { "Click to place it, or drag it into the view" }));
}

#[derive(Default)]
struct Sets {
    pictures: Portraits,
}

const SET_ROW: f32 = 74.0;

impl Sets {
    fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(items) = cx.lib.items.clone() else { return };
        let mut place = None;
        scroll_body(ui, "sets", |ui| {
            hint(ui, "Ready-made corners, made for this app. Each comes as a group that you can take apart.");
            ui.add_space(space::S);
            for (n, s) in SETS.iter().enumerate() {
                let r = self.set_row(ui, n, s.title, s.about);
                r.dnd_set_drag_payload(Dragged::Set(n));
                if r.clicked() {
                    place = Some(s);
                }
                r.on_hover_text("Click to place it, or drag it into the view");
                ui.add_space(2.0);
            }
        });
        if let Some(s) = place {
            stage.place_set(&mut cx.session.project, cx.lib, s, None);
        }
        if cx.lib.outfits.is_none() {
            return;
        }
        let Cx { gpu, lib, ctx, .. } = cx;
        self.pictures.work(ctx, gpu, |n| {
            let s = n.parse().ok().and_then(|n: usize| SETS.get(n)).ok_or_else(|| anyhow::anyhow!("gone"))?;
            // Sets open towards +z and are seen from the other side.
            let half = Quat::from_rotation_y(PI);
            let place = |l: &Laid| fresh(l.item, half * Vec3::from(l.at) * LEVEL_SCALE, half * Quat::from_rotation_y(l.yaw.to_radians()));
            let pieces = s.lay(&items).iter().map(place).collect();
            stage.pieces_portrait(gpu, lib, pieces, [200, 132])
        });
    }

    fn set_row(&mut self, ui: &mut egui::Ui, n: usize, title: &str, about: &str) -> egui::Response {
        let (rect, r) = row(ui, false, SET_ROW);
        let p = palette();
        if ui.is_rect_visible(rect) {
            let pic = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(100.0, SET_ROW - 8.0));
            ui.painter().rect_filled(pic, theme::radius(), p.inset);
            if let Some(t) = self.pictures.get(&n.to_string()) {
                ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            let (x, w) = (pic.right() + space::S, rect.right() - pic.right() - 2.0 * space::S);
            paint_text(ui.painter(), pos2(x, rect.top() + 14.0), title, Type::Strong.font(), p.text, w);
            let mut job = egui::text::LayoutJob::simple(about.to_owned(), Type::Caption.font(), p.text_weak, w);
            job.wrap.max_rows = 2;
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(x, rect.top() + 25.0), g, p.text_weak);
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
        r
    }
}

/// Offers to take away walls that hide the room the camera looks into, and to put them back.
pub fn see_in(ui: &egui::Ui, rect: Rect, cx: &mut Cx, stage: &mut Stage) {
    if stage.walk.is_some() || stage.fly {
        return;
    }
    let scene = cx.session.project.scene();
    if scene.level.is_none() {
        return;
    }
    let pieces = stage.in_the_way(scene).to_vec();
    let hidden = scene.level.as_ref().map_or(0, |l| l.hidden.len());
    if pieces.is_empty() && hidden == 0 {
        return;
    }
    egui::Area::new(egui::Id::unique("see-in")).order(egui::Order::Middle).fixed_pos(rect.left_top() + vec2(space::S, 50.0)).constrain_to(rect).show(ui.ctx(), |ui| {
        floating_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let Some(level) = &mut cx.session.project.scene_mut().level else { return };
                if !pieces.is_empty() && icon_text_button(ui, Icon::EyeClosed, "Hide what is in the way").on_hover_text("Takes the walls or ceiling between you and the room out of the picture.").clicked() {
                    level.hidden.extend(pieces);
                }
                if hidden > 0 && icon_text_button(ui, Icon::Eye, "Show all walls").on_hover_text(format!("Pieces of the level that are hidden: {hidden}")).clicked() {
                    level.hidden.clear();
                }
            });
        });
    });
}

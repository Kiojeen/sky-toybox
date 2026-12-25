//! The items the game lets a player place, with pictures, and small arrangements of them.

use super::super::studio::tiles::{self, Face, Tile};
use super::super::studio::waiting;
use super::model;
use crate::core::Cx;
use crate::stage::Stage;
use crate::stage::build::{fresh, hung};
use crate::stage::place::Dragged;
use crate::stage::portrait::Portraits;
use data::scene::LEVEL_SCALE;
use egui::{Align2, Color32, Rect, Sense, Stroke, pos2, vec2};
use glam::{Quat, Vec3};
use spaces::sets::{Laid, SETS};
use spaces::{Item, Shelf};
use std::f32::consts::PI;
use ui::icon::{Icon, icon_toggle, paint_icon};
use ui::palette;
use ui::theme::{self, Type, height, space};
use ui::widgets::{empty_state, hint, paint_text, row, scroll_body, search_field_id};

const SIZE: [u32; 2] = [160, 124];

/// What was asked of the list: words, shelf, only what the user has, and the place.
type Asked = (String, Option<Shelf>, bool, usize, String);

#[derive(Default)]
pub struct Browser {
    text: String,
    shelf: Option<Shelf>,
    pictures: Portraits,
    shown: Option<(Asked, Vec<usize>)>,
}

impl Browser {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(items) = cx.lib.items.clone() else {
            waiting(ui, cx);
            return;
        };
        let level = cx.session.project.scene().space.as_ref().map(|s| s.place.level.clone()).unwrap_or_default();
        let lends = cx.session.project.scene().space.as_ref().map(|s| s.place.lends.clone()).unwrap_or_default();
        let lent = |i: &Item| lends.contains(&i.def) || i.is_free_in(&level);

        search_field_id(ui, &mut self.text, "Search items", Some(egui::Id::unique("item-search")), ui.available_width());
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            let w = ui.available_width() - height::CONTROL - space::S;
            let now = self.shelf.map_or("All items", Shelf::label);
            // Tall enough for every shelf without scrolling.
            egui::ComboBox::from_id_salt("shelf").width(w).height(480.0).selected_text(now).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.shelf, None, "All items");
                for s in Shelf::ALL {
                    ui.selectable_value(&mut self.shelf, Some(s), s.label());
                }
            });
            let only = &mut cx.prefs.spaces.only_mine;
            let tip = "Only items marked as yours and those this place lends. Right-click an item to mark it";
            if icon_toggle(ui, *only, if *only { Icon::StarFilled } else { Icon::Star }, tip).clicked() {
                *only = !*only;
            }
        });
        ui.add_space(space::XS);

        let mine = &cx.prefs.spaces.mine;
        let want: Asked = (self.text.trim().to_lowercase(), self.shelf, cx.prefs.spaces.only_mine, mine.len(), level.clone());
        if self.shown.as_ref().is_none_or(|(w, _)| *w != want) {
            let words: Vec<&str> = want.0.split_whitespace().collect();
            let fits = |i: &Item| {
                let (title, shelf) = (i.title.to_lowercase(), i.shelf.label().to_lowercase());
                words.iter().all(|w| title.contains(w) || shelf.contains(w) || i.def.to_lowercase().contains(w))
            };
            let list = items.all().iter().enumerate().filter(|(_, i)| i.can_place() && want.1.is_none_or(|s| i.shelf == s));
            let list = list.filter(|(_, i)| (!want.2 || mine.contains(&i.id) || lent(i)) && fits(i)).map(|(n, _)| n).collect();
            self.shown = Some((want, list));
        }
        let Some((_, list)) = &self.shown else { return };
        if list.is_empty() {
            if cx.prefs.spaces.only_mine {
                if empty_state(ui, Icon::Star, "Nothing marked as yours here", "Right-click an item to say that you have it in the game. Loading one of your spaces marks what stands in it.", Some("Show every item")) {
                    cx.prefs.spaces.only_mine = false;
                }
            } else {
                empty_state(ui, Icon::Search, "Nothing by that name", "Try chair, table, lamp, plant or rug.", None);
            }
            return;
        }
        let mut place = None;
        let mut mark = None;
        let pictures = &mut self.pictures;
        tiles::grid(ui, "placeables", list.len(), 92.0, 0.78, |ui, n, size| {
            let i = &items.all()[list[n]];
            let has = mine.contains(&i.id);
            let picture = pictures.get(&i.id);
            let r = tiles::tile(ui, size, &Tile { name: &i.title, face: Face::Picture(picture.as_ref()), on: false, dot: None, mark: if has { Some(Icon::StarFilled) } else { None } });
            points(ui, r.rect, i.points);
            r.dnd_set_drag_payload(Dragged::Placeable(i.id.clone()));
            if r.clicked() {
                place = Some(i);
            }
            r.context_menu(|ui| {
                if ui.button(if has { "I do not have this" } else { "I have this in the game" }).clicked() {
                    mark = Some((i.id.clone(), !has));
                }
            });
            r.on_hover_ui(|ui| about(ui, i, lent(i)));
        });
        if let Some((id, on)) = mark {
            if on {
                cx.prefs.spaces.mine.insert(id);
            } else {
                cx.prefs.spaces.mine.remove(&id);
            }
        }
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

/// How many points an item takes, at the top left of its tile.
fn points(ui: &egui::Ui, tile: Rect, n: u32) {
    let p = palette();
    let g = ui.painter().layout_no_wrap(n.to_string(), Type::Caption.font(), p.text);
    let r = Rect::from_min_size(tile.min + vec2(4.0, 4.0), g.size() + vec2(8.0, 2.0));
    ui.painter().rect_filled(r, 3.0, p.region.gamma_multiply(0.82));
    ui.painter().galley(r.min + vec2(4.0, 1.0), g, p.text);
}

fn about(ui: &mut egui::Ui, i: &Item, lent: bool) {
    ui.set_max_width(260.0);
    ui.label(Type::Strong.text(&i.title));
    let copies = if i.most > i.copies { format!("{} at first, {} once upgraded", i.copies, i.most) } else { format!("{}", i.copies) };
    ui.label(format!("{} points. Copies in one place: {copies}.", i.points));
    if lent {
        ui.label("This place lends it to everyone.");
    }
    for line in traits(i) {
        ui.label(line);
    }
    ui.add_space(space::XS);
    ui.label(Type::Caption.weak(if i.wall { "Drag it onto a wall, or click to place it" } else { "Click to place it, or drag it into the view" }));
}

/// What sets an item apart, in sentences.
pub fn traits(i: &Item) -> Vec<String> {
    let mut v = Vec::new();
    if i.wall {
        v.push("Hangs on a wall.".to_owned());
    }
    if i.water {
        v.push("Has to stand in water.".to_owned());
    }
    if i.floor {
        v.push("Has to stand on the ground.".to_owned());
    }
    if i.stretches {
        v.push("A building block: its width, height and depth can be changed.".to_owned());
    }
    if i.dyes {
        v.push("Can be dyed in the game. The colour belongs to the item, not to the space.".to_owned());
    }
    if i.lift.abs() > 0.2 {
        v.push(format!("The game seems to show it {:.1} units above its spot. Here it stands on the spot.", i.lift));
    }
    v
}

#[derive(Default)]
pub struct Sets {
    pictures: Portraits,
}

const SET_ROW: f32 = 74.0;

impl Sets {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let Some(items) = cx.lib.items.clone() else {
            waiting(ui, cx);
            return;
        };
        let scene = cx.session.project.scene();
        let left = scene.space.as_ref().map(|s| model::tally(scene, s, &items)).map(|t| t.limit.saturating_sub(t.used));
        let mine = &cx.prefs.spaces.mine;
        let mut place = None;
        scroll_body(ui, "sets", |ui| {
            hint(ui, "Ready-made corners, made for this app. Each comes as a group that you can take apart.");
            ui.add_space(space::S);
            for (n, s) in SETS.iter().enumerate() {
                let cost = s.points(&items, |i| mine.contains(&i.id));
                let r = self.set_row(ui, n, s.title, s.about, cost, left.is_some_and(|l| cost > l));
                r.dnd_set_drag_payload(Dragged::Arrangement(n));
                if r.clicked() {
                    place = Some(s);
                }
                r.on_hover_text("Click to place it, or drag it into the view");
                ui.add_space(2.0);
            }
        });
        if let Some(s) = place {
            let Cx { lib, session, prefs, .. } = cx;
            stage.place_set(&mut session.project, lib, s, None, |i| prefs.spaces.mine.contains(&i.id));
        }
        if cx.lib.outfits.is_none() {
            return;
        }
        let Cx { gpu, lib, ctx, prefs, .. } = cx;
        let mine = &prefs.spaces.mine;
        self.pictures.work(ctx, gpu, |n| {
            let s = n.parse().ok().and_then(|n: usize| SETS.get(n)).ok_or_else(|| anyhow::anyhow!("gone"))?;
            // Sets open towards +z and are seen from the other side.
            let half = Quat::from_rotation_y(PI);
            let place = |l: &Laid| fresh(l.item, half * Vec3::from(l.at) * LEVEL_SCALE, half * Quat::from_rotation_y(l.yaw.to_radians()));
            let pieces = s.lay(&items, |i| mine.contains(&i.id)).iter().map(place).collect();
            stage.pieces_portrait(gpu, lib, pieces, [200, 132])
        });
    }

    fn set_row(&mut self, ui: &mut egui::Ui, n: usize, title: &str, about: &str, cost: u32, over: bool) -> egui::Response {
        let (rect, r) = row(ui, false, SET_ROW);
        let p = palette();
        if ui.is_rect_visible(rect) {
            let pic = Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(100.0, SET_ROW - 8.0));
            ui.painter().rect_filled(pic, theme::RADIUS, p.inset);
            if let Some(t) = self.pictures.get(&n.to_string()) {
                ui.painter().image(t.id(), pic, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            let (x, w) = (pic.right() + space::S, rect.right() - pic.right() - 2.0 * space::S);
            paint_text(ui.painter(), pos2(x, rect.top() + 14.0), title, Type::Strong.font(), p.text, w);
            let mut job = egui::text::LayoutJob::simple(about.to_owned(), Type::Caption.font(), p.text_weak, w);
            job.wrap.max_rows = 2;
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(x, rect.top() + 25.0), g, p.text_weak);
            let ink = if over { ui::widgets::StatusKind::Warning.color(p) } else { p.text_weak };
            let text = if over { format!("{cost} points, more than are left") } else { format!("{cost} points") };
            ui.painter().text(pos2(x, rect.bottom() - 11.0), Align2::LEFT_CENTER, text, Type::Caption.font(), ink);
        }
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
        r
    }
}

/// A button-sized star that says whether the user has an item.
pub fn mine_toggle(ui: &mut egui::Ui, has: bool, name: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(height::CONTROL, height::CONTROL), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, has, format!("I have {name}")));
    let p = palette();
    if r.hovered() || r.has_focus() {
        ui.painter().rect(rect, theme::RADIUS, p.widget_hover, Stroke::NONE, egui::StrokeKind::Inside);
    }
    paint_icon(ui.painter(), rect.shrink(5.0), if has { Icon::StarFilled } else { Icon::Star }, if has { p.accent } else { p.text_weak });
    r.on_hover_text(if has { "Marked as yours. Click if you do not have it" } else { "Click if you have this in the game" }).clicked()
}

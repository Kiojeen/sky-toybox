//! Sky's levels as cards for a phone: what World begins with, and what its Levels sheet shows.

use super::levels::{Levels, to_studio};
use super::{P, Studio, tiles};
use crate::core::thumbs::level_key;
use crate::core::{Action, Cx};
use crate::stage::Stage;
use data::game::LevelInfo;
use egui::{Color32, Rect, Sense, Stroke, pos2, vec2};
use std::sync::Arc;
use ui::icon::{Icon, ROUND, icon_text_button, paint_icon};
use ui::palette;
use ui::theme::{Type, radius, space};
use ui::widgets::{empty_state, paint_text, search_field_id};

/// The least width of a card, and the room for its name.
const CARD: f32 = 136.0;
const NAME: f32 = 40.0;
const GAP: f32 = 10.0;

impl Studio {
    /// The page World begins with. False once there is something on the stage.
    pub(super) fn places(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) -> bool {
        let scene = cx.session.project.scene();
        if scene.level.is_some() || !scene.props.is_empty() || cx.lib.levels.is_empty() {
            self.at_places = false;
        }
        if !self.at_places {
            // Without the game there is nothing to choose from yet.
            self.at_places = cx.lib.levels.is_empty() && scene.level.is_none();
            return false;
        }
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, palette().window);
        let area = all.with_min_y(cx.ctx.content_rect().top());
        let mut c = ui.new_child(egui::UiBuilder::new().id_salt("places").max_rect(area.shrink2(vec2(space::M, 0.0))));
        c.set_clip_rect(area);
        // The Levels panel by another name, for a tutorial that points at it.
        c.interact(area, c.scope_id().with("panel"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::TabPanel, true, P::Levels.title_of()));
        c.add_space(space::L);
        c.label(Type::Display.text("World"));
        c.label(Type::Body.weak("Choose a place to explore and to furnish."));
        c.add_space(space::S);
        let levels = &mut self.panels.levels;
        levels.tour(cx, stage);
        let mut chosen = false;
        ui::form::flowing(&mut c, "places", |ui| {
            chosen = levels.cards(ui, cx, stage);
            ui.add_space(space::M);
            levels.tour_row(ui, cx, stage);
            ui.add_space(space::XL);
        });
        self.at_places = !chosen;
        true
    }

    /// Where one is, between the buttons at the top. A tap offers the other places.
    pub(super) fn whereabouts(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(name) = cx.session.project.scene().level.as_ref().and_then(|l| cx.lib.level(&l.id)).map(|l| l.title.clone()) else { return };
        let top = cx.ctx.content_rect();
        // As wide as the buttons on both sides leave it.
        let beside = if cx.session.can_redo().is_some() { 2.0 } else { 1.0 };
        let most = top.width() - 2.0 * (beside * (ROUND + space::S) + space::S);
        let p = palette();
        let mut hit = false;
        egui::Area::new(egui::Id::unique("whereabouts"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(top.center_top() + vec2(0.0, space::S + 3.0))
            .constrain(false)
            .show(ui.ctx(), |ui| {
                let text = ui.painter().layout_no_wrap(name.clone(), Type::Strong.font(), p.text);
                let (r, resp) = ui.allocate_exact_size(vec2((text.size().x + 28.0).min(most), 36.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name}, other places")));
                ui.painter().rect(r, 18.0, if resp.is_pointer_button_down_on() { p.widget_active } else { p.region }, Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
                let w = text.size().x.min(r.width() - 28.0);
                paint_text(ui.painter(), pos2(r.center().x - w * 0.5, r.center().y), &name, Type::Strong.font(), p.text, r.width() - 24.0);
                hit = resp.clicked();
            });
        if hit {
            self.world.reveal(P::Levels, ui::dock::Edge::Left);
        }
    }
}

impl P {
    fn title_of(self) -> &'static str {
        ui::dock::Panel::title(self)
    }
}

impl Levels {
    /// The search, the realms and a card for each level. True when a place was chosen.
    pub(super) fn cards(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) -> bool {
        self.landmarks(cx);
        let levels = Arc::clone(&cx.lib.levels);
        let now = cx.session.project.scene().level.as_ref().map(|l| l.id.clone());
        let sheet = ui::form::has_head();
        let margin = if sheet { space::M } else { 0.0 };
        let mut chosen = false;
        egui::Frame::new().inner_margin(egui::Margin::symmetric(margin as i8, 0)).show(ui, |ui| {
            let width = ui.available_width();
            search_field_id(ui, &mut self.text, "Search levels, spirits, realms", Some(egui::Id::unique("level-search")), width);
            ui.add_space(space::XS);
            let searching = !self.text.trim().is_empty();
            if !searching {
                self.realms(ui, &levels);
            }
            let found: Vec<(usize, String)> = if searching {
                self.find(&levels, cx)
            } else {
                levels.iter().enumerate().filter(|(_, l)| self.realm.is_none_or(|r| r == l.realm)).map(|(i, l)| (i, l.realm.to_owned())).collect()
            };
            if searching && found.is_empty() {
                empty_state(ui, Icon::Search, "No level found", "Search by level, realm or the name of a spirit you meet there.", None);
                return;
            }
            // The studio stands before the levels, as a place of its own.
            let first = usize::from(!searching && self.realm.is_none());
            let n = found.len() + first;
            let cols = ((width + GAP) / (CARD + GAP)).floor().max(1.0) as usize;
            let w = ((width - GAP * (cols as f32 - 1.0)) / cols as f32).floor();
            let size = vec2(w, (w * 9.0 / 16.0).round() + NAME);
            for row in 0..n.div_ceil(cols) {
                let (line, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
                if !ui.is_rect_visible(line) {
                    continue;
                }
                for i in row * cols..((row + 1) * cols).min(n) {
                    let at = Rect::from_min_size(line.min + vec2((i - row * cols) as f32 * (w + GAP), 0.0), size);
                    let Some((k, note)) = i.checked_sub(first).map(|k| &found[k]) else {
                        if self.card(ui, cx, at, None, "an empty floor and a sky", now.is_none() && sheet) {
                            chosen = true;
                            if now.is_some() {
                                to_studio(cx, stage);
                            }
                        }
                        continue;
                    };
                    let l = &levels[*k];
                    let on = now.as_deref() == Some(&l.id);
                    if self.card(ui, cx, at, Some(l), note, on) {
                        chosen = true;
                        if !on {
                            cx.act(Action::UseLevel(l.id.clone()));
                        }
                    }
                }
                ui.add_space(2.0);
            }
            if let Some(l) = now.as_ref().and_then(|n| levels.iter().find(|l| &l.id == n)) {
                ui.add_space(space::S);
                let what = format!("{} with everything placed in it, for Blender and other programs", l.title);
                if icon_text_button(ui, Icon::Export, "Save this level as a 3D model\u{2026}").on_hover_text(what).clicked() {
                    cx.act(Action::Export);
                }
            }
        });
        chosen
    }

    fn realms(&mut self, ui: &mut egui::Ui, levels: &[LevelInfo]) {
        let mut names: Vec<&'static str> = Vec::new();
        for l in levels {
            if !names.contains(&l.realm) {
                names.push(l.realm);
            }
        }
        ui::form::bar(ui, "realms", |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let choice = std::iter::once((None, "Everywhere")).chain(names.into_iter().map(|n| (Some(n), n)));
            for (realm, name) in choice {
                let r = tiles::chip(ui, name, self.realm == realm, |ui, at, ink| match realm {
                    None => paint_icon(ui.painter(), at.shrink(2.0), Icon::World, ink),
                    Some(n) => {
                        ui.painter().circle_filled(at.center(), 7.0, tones(n)[0]);
                    }
                });
                if r.clicked() {
                    self.realm = realm;
                    r.scroll_to_me(None);
                }
            }
        });
        ui.add_space(space::S);
    }

    fn card(&mut self, ui: &mut egui::Ui, cx: &mut Cx, at: Rect, level: Option<&LevelInfo>, note: &str, on: bool) -> bool {
        let p = palette();
        let title = level.map_or("Empty studio", |l| l.title.as_str());
        let r = ui.interact(at, ui.scope_id().with(("card", level.map(|l| &l.id))), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, title));
        let pic = at.with_max_y(at.bottom() - NAME);
        let round = radius();
        match level.and_then(|l| self.thumbs.get(ui.ctx(), &level_key(&l.id))) {
            Some(t) => egui::Image::new(&t).corner_radius(round).paint_at(ui, pic),
            None => {
                let sky = sky(ui.ctx(), level.map_or("", |l| l.realm));
                egui::Image::new(&sky).corner_radius(round).paint_at(ui, pic);
                let mark = Rect::from_center_size(pic.center(), vec2(30.0, 30.0));
                let ink = Color32::from_white_alpha(205);
                let icon = level.and_then(|l| self.icons.as_ref()?.get(&l.id)).and_then(|n| cx.lib.icons.get(ui.ctx(), n, 30.0));
                match icon {
                    Some(i) => i.paint(ui.painter(), mark, ink),
                    None => paint_icon(ui.painter(), mark.shrink(3.0), if level.is_some() { Icon::World } else { Icon::Kid }, ink),
                }
            }
        }
        if on || r.is_pointer_button_down_on() || r.has_focus() {
            ui.painter().rect_stroke(pic, round, Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        }
        paint_text(ui.painter(), pos2(at.left() + 2.0, pic.bottom() + 11.0), title, Type::Strong.font(), p.text, at.width() - 4.0);
        paint_text(ui.painter(), pos2(at.left() + 2.0, pic.bottom() + 27.0), note, Type::Caption.font(), p.text_weak, at.width() - 4.0);
        r.clicked()
    }
}

/// Two colours that stand for a realm, above and below, until its levels have pictures.
fn tones(realm: &str) -> [Color32; 2] {
    let c = Color32::from_rgb;
    match realm {
        "Isle of Dawn" => [c(118, 158, 196), c(224, 190, 150)],
        "Daylight Prairie" => [c(104, 170, 196), c(142, 178, 98)],
        "Hidden Forest" => [c(66, 108, 116), c(46, 84, 74)],
        "Valley of Triumph" => [c(206, 132, 146), c(232, 178, 124)],
        "Golden Wasteland" => [c(104, 106, 70), c(158, 130, 72)],
        "Vault of Knowledge" => [c(44, 58, 116), c(70, 104, 168)],
        "Eye of Eden" => [c(92, 44, 52), c(48, 40, 50)],
        "" => [c(92, 104, 122), c(140, 150, 164)],
        _ => [c(110, 96, 158), c(170, 140, 178)],
    }
}

fn sky(ctx: &egui::Context, realm: &str) -> egui::TextureHandle {
    let id = egui::Id::unique(("realm-sky", realm));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let [top, low] = tones(realm);
    let px = (0..16).flat_map(|i| [top.lerp_to_gamma(low, i as f32 / 15.0); 2]).collect();
    let t = ctx.load_texture("realm-sky", egui::ColorImage::new([2, 16], px), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

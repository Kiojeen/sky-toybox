//! The panels on the right: what is shown of the world, and what is in it.

use super::Live;
use super::shown::wanted;
use super::view::speed_and_lens;
use crate::core::Cx;
use crate::stage::place::pretty_name;
use egui::Sense;
use live::world::who::Sort;
use std::collections::BTreeMap;
use ui::icon::{Icon, icon_text_button};
use ui::theme::{Type, space};
use ui::widgets::{count, empty_state, fold, hint, property, scroll_body, section_label, segmented, text_row, toggle_row};

impl Live {
    pub(super) fn view_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let live = self.link.is_live();
        scroll_body(ui, "live-view", |ui| {
            section_label(ui, "Show");
            if !live {
                self.needs_add_on(ui, "People, creatures, effects and the light of the moment");
                ui.add_space(space::XS);
            }
            let l = &mut cx.prefs.live;
            if live {
                segmented(ui, &mut l.only_drawn, &[(false, "The whole level"), (true, "What Sky draws")]);
                hint(ui, if l.only_drawn { "Only what the game draws from where its camera is. Everything else is left out." } else { "The level from end to end, and what the game has added to it." });
                ui.add_space(space::XS);
                toggle_row(ui, "People and spirits", &mut l.people);
                toggle_row(ui, "Creatures", &mut l.creatures);
                toggle_row(ui, "Effects", &mut l.effects);
                toggle_row(ui, "Other things", &mut l.things);
                toggle_row(ui, "Position marks", &mut l.marks);
            }
            toggle_row(ui, "Fog and haze", &mut l.fog);
            toggle_row(ui, "Go easy on the game", &mut l.gentle);
            hint(ui, "While Sky runs, the picture here is coarser and drawn less often, as both share your graphics card.");
            if live {
                section_label(ui, "Light");
                segmented(ui, &mut l.game_light, &[(true, "As it is now"), (false, "As the level starts")]);
            }
            section_label(ui, "Camera");
            speed_and_lens(ui, cx);
            let Some(view) = self.link.moment.as_ref().and_then(|m| m.view).filter(|_| live) else { return };
            ui.add_space(space::XS);
            ui.add_enabled_ui(view.player.is_some(), |ui| {
                if icon_text_button(ui, Icon::Kid, "Go to your kid").clicked() {
                    self.go_to_kid(cx);
                }
            });
            if icon_text_button(ui, Icon::Camera, "Go to the game's camera").clicked() {
                self.flight.go(super::fly::Flight::of_game(&view.camera));
            }
            toggle_row(ui, "Ride along with the game's camera", &mut self.flight.riding);
        });
    }

    pub(super) fn loaded_panel(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(l) = self.shown.loaded() else {
            empty_state(ui, Icon::Layers, "No level is open", "What is in the level appears here once one is.", None);
            return;
        };
        let (id, title, realm) = (l.info.id.clone(), l.info.title.clone(), l.info.realm);
        let (objects, triangles) = (l.objects.len(), l.triangles);
        let live = self.link.is_live();
        scroll_body(ui, "live-loaded", |ui| {
            ui.add_space(space::XS);
            ui.label(Type::Strong.text(title));
            ui.label(Type::Caption.weak(format!("{realm}, folder {id}")));
            ui.add_space(space::S);
            property(ui, "Objects", count(objects));
            property(ui, "Triangles", count(triangles));
            if live {
                let [drawn, on, moved] = self.shown.counts();
                property(ui, "Drawn now", count(drawn));
                property(ui, "Switched on", count(on));
                property(ui, "Moved", count(moved));
            }
            ui.add_space(space::XS);
            let about = "Loads this level into the open scene, to place kids and props in it";
            if icon_text_button(ui, Icon::World, "Open this level in World").on_hover_text(about).clicked() {
                super::setup::use_level(cx, &id);
            }
            section_label(ui, "Added by the game");
            if !live {
                self.needs_add_on(ui, "The people and things in the level");
            } else if self.found.is_empty() {
                let waiting = self.link.moment.as_ref().is_none_or(|m| m.counts.waiting > 0);
                hint(ui, if waiting { "Looking around\u{2026}" } else { "Nothing beside the level itself." });
            } else {
                self.added(ui, cx);
            }
        });
    }

    /// Everything the game has put into the level, the same things counted together.
    fn added(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let mut go = None;
        for sort in Sort::ALL {
            let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (i, f) in self.found.iter().enumerate().filter(|(_, f)| f.sort == sort) {
                let name = match sort {
                    Sort::You => "You".into(),
                    Sort::Person => "Someone".into(),
                    _ => pretty_name(&f.name),
                };
                by.entry(name).or_default().push(i);
            }
            if by.is_empty() {
                continue;
            }
            let (title, icon) = heading(sort);
            let total: usize = by.values().map(Vec::len).sum();
            let mut rows = |ui: &mut egui::Ui| {
                for (name, all) in &by {
                    let hidden = !wanted(sort, &cx.prefs.live);
                    let near = |i: &&usize| self.found[**i].middle().distance(self.flight.now.eye);
                    // The nearest first; another click goes on to the next.
                    let mut order: Vec<&usize> = all.iter().collect();
                    order.sort_by(|a, b| near(a).total_cmp(&near(b)));
                    let Some(first) = order.first() else { continue };
                    let note = match (hidden, all.len()) {
                        (true, _) => "hidden".to_owned(),
                        (_, 1) => format!("{:.0} m", near(first)),
                        (_, n) => format!("{n}, nearest {:.0} m", near(first)),
                    };
                    let r = text_row(ui, false, Some(icon), name, &note);
                    if r.on_hover_text(if all.len() > 1 { "Fly there. Click again for the next one" } else { "Fly there" }).clicked() {
                        let n = if self.visited.0 == *name { self.visited.1 + 1 } else { 0 };
                        self.visited = (name.clone(), n);
                        go = Some(*order[n % order.len()]);
                    }
                }
            };
            if sort == Sort::You {
                rows(ui);
            } else {
                fold(ui, &format!("{title} ({total})"), true, rows);
            }
        }
        if let Some(f) = go.and_then(|i| self.found.get(i)) {
            self.placed = true;
            self.flight.go_see(f.middle(), size(f), cx.prefs.live.fov);
            cx.ctx.request_repaint();
        }
        ui.allocate_exact_size(egui::vec2(1.0, space::S), Sense::hover());
    }
}

fn size(f: &live::world::who::Found) -> f32 {
    (f.max - f.min).length()
}

fn heading(s: Sort) -> (&'static str, Icon) {
    match s {
        Sort::You | Sort::Person => ("People", Icon::Kid),
        Sort::Spirit => ("Spirits", Icon::Sparkle),
        Sort::Creature => ("Creatures", Icon::Fly),
        Sort::Effect => ("Effects", Icon::Sun),
        Sort::Thing => ("Things", Icon::Cube),
    }
}

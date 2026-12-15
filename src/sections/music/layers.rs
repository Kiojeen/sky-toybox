//! The layers beside the timeline: which one is played and edited, what it sounds like and how
//! loud it is.

use super::{Room, layer_colour};
use crate::core::Cx;
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2};
use music::Layer;
use music::sheet::MOST_LAYERS;
use ui::icon::{Icon, icon_button, icon_text_button, paint_icon};
use ui::palette;
use ui::theme::{Type, space};
use ui::widgets::paint_text;

pub const WIDTH: f32 = 236.0;
/// Here only the name, the silence button and the menu have room; the menu has the rest.
pub const NARROW: f32 = 150.0;
/// Width that has only the instrument's picture and the menu.
pub const TINY: f32 = 64.0;
const ROW: f32 = 32.0;

enum Ask {
    Pick(usize),
    Rename(usize, String),
    Copy(usize),
    Clear(usize),
    Remove(usize),
    /// Swap with the one after it.
    Down(usize),
    Mute(usize),
    Solo(usize),
}

/// A layer whose name is being typed.
#[derive(Default)]
pub struct Naming(Option<(usize, String)>);

impl Room {
    /// What a layer is called: its name, or else its instrument's.
    pub fn layer_name(&self, i: usize) -> String {
        let l = &self.desk.sheet().layers[i];
        if !l.name.trim().is_empty() {
            return l.name.clone();
        }
        self.stand.instrument(&l.instrument).map_or_else(|| l.instrument.clone(), |i| i.title.clone())
    }

    pub fn layers_column(&mut self, ui: &mut egui::Ui, cx: &mut Cx, head: f32) {
        let p = palette();
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, p.region);
        let (top, body) = rect.split_top_bottom_at_y(rect.top() + head);
        ui.painter().text(top.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, "Layers", Type::Caption.font(), p.text_weak);
        ui.painter().hline(top.x_range(), top.bottom() - 0.5, Stroke::new(1.0, p.hairline));
        let mut ask = None;
        let mut inner = ui.new_child(UiBuilder::new().id_salt("rows").max_rect(body));
        inner.set_clip_rect(body.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("layers").auto_shrink(false).show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for i in 0..self.desk.sheet().layers.len() {
                if let Some(a) = self.layer_row(ui, cx, i) {
                    ask = Some(a);
                }
            }
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                ui.add_space(space::S);
                let full = self.desk.sheet().layers.len() >= MOST_LAYERS;
                let small = ui.available_width() < 100.0;
                let r = ui.add_enabled_ui(!full, |ui| if small { icon_button(ui, Icon::Plus, "Add a layer") } else { icon_text_button(ui, Icon::Plus, "Add a layer") }).inner;
                if r.on_hover_text("Another instrument that plays along").on_disabled_hover_text("A sheet has twelve layers at most").clicked() {
                    self.add_layer(cx);
                }
            });
            ui.add_space(space::XS);
        });
        if let Some(a) = ask {
            self.change_layer(cx, a);
        }
    }

    pub fn add_layer(&mut self, cx: &mut Cx) {
        let layer = Layer::of(self.desk.now().instrument.clone());
        if let Some(i) = self.desk.edit("add layer", |s| s.add_layer(layer)) {
            self.pick_layer(cx, i);
        }
    }

    pub fn pick_layer(&mut self, cx: &Cx, i: usize) {
        if i != self.desk.layer {
            self.lift_all(cx);
            self.desk.layer = i;
            self.desk.picked.clear();
            // A lesson is about the layer it began with.
            if self.stand.lesson().is_some() {
                self.stop(cx);
            }
        }
    }

    fn layer_row(&mut self, ui: &mut egui::Ui, cx: &mut Cx, i: usize) -> Option<Ask> {
        let p = palette();
        let sheet = std::sync::Arc::clone(self.desk.sheet());
        let l = &sheet.layers[i];
        let on = i == self.desk.layer;
        let mut ask = None;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if on {
            ui.painter().rect_filled(r, 0.0, p.select_bg);
        } else if resp.contains_pointer() {
            ui.painter().rect_filled(r, 0.0, p.widget);
        }
        let heard = sheet.heard(i);
        let colour = layer_colour(i);
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())).shrink2(vec2(0.0, 2.0)), 0.0, if heard { colour } else { colour.gamma_multiply(0.35) });
        let icon = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(20.0, 20.0));
        if let Some(inst) = self.stand.instrument(&l.instrument).cloned() {
            Self::instrument_icon(ui, cx, &inst, icon, on && heard);
        } else {
            paint_icon(ui.painter(), icon.shrink(3.0), Icon::Music, p.text_weak);
        }

        // From the right: menu, solo, silence, volume.
        let mut x = r.right() - 6.0;
        let mut cell = |w: f32| {
            x -= w;
            Rect::from_min_size(pos2(x, r.center().y - 11.0), vec2(w, 22.0))
        };
        let id = ui.scope_id().with(("layer", i));
        let name = self.layer_name(i);
        let more = cell(20.0);
        let mr = ui.interact(more, id.with("more"), Sense::click());
        mr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("More for {name}")));
        paint_icon(ui.painter(), more.shrink2(vec2(3.0, 4.0)), Icon::More, if mr.hovered() { p.text } else { p.text_weak });
        let small = |ui: &egui::Ui, at: Rect, what: &str, on: bool, tip: &str| {
            let r = ui.interact(at, id.with(what), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{what} {name}")));
            let hover = r.hovered();
            (r.on_hover_text(tip).clicked(), hover)
        };
        let narrow = r.width() <= NARROW;
        // Too narrow for a name that says anything: the picture stands for it.
        let tiny = r.width() < 110.0;
        let only_this = if l.solo { "Hear the others again" } else { "Hear only this one" };
        if !narrow {
            let solo = cell(20.0);
            let (hit, hover) = small(ui, solo, "Only", l.solo, only_this);
            if hit {
                ask = Some(Ask::Solo(i));
            }
            let key = solo.shrink2(vec2(1.5, 2.5));
            if l.solo {
                ui.painter().rect_filled(key, 3.0, p.accent);
            } else if hover {
                ui.painter().rect_filled(key, 3.0, p.widget_hover);
            }
            ui.painter().text(key.center(), Align2::CENTER_CENTER, "S", Type::Caption.font(), if l.solo { p.on_accent() } else if hover { p.text } else { p.text_weak });
        }
        let silence = if l.muted { "Hear it again" } else { "Silence it" };
        if !tiny {
            let mute = cell(22.0);
            let (hit, hover) = small(ui, mute, "Silence", l.muted, silence);
            if hit {
                ask = Some(Ask::Mute(i));
            }
            paint_icon(ui.painter(), mute.shrink(3.0), if l.muted { Icon::Mute } else { Icon::Speaker }, if l.muted { p.warn() } else if hover { p.text } else { p.text_weak });
        }
        if !narrow {
            let level = cell(44.0);
            self.level(ui, level.shrink2(vec2(4.0, 0.0)), i, colour, heard);
        }

        let at = r.left() + 36.0;
        let room = x - at - 4.0;
        if let Some((n, text)) = self.naming.0.as_mut().filter(|n| n.0 == i) {
            let field = Rect::from_min_max(pos2(at, r.top() + 4.0), pos2(x - 4.0, r.bottom() - 4.0));
            let e = ui.put(field, egui::TextEdit::singleline(text));
            if !e.has_focus() && !e.lost_focus() {
                e.request_focus();
            }
            if e.lost_focus() {
                if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    ask = Some(Ask::Rename(*n, text.trim().to_owned()));
                }
                self.naming.0 = None;
            }
        } else if !tiny {
            let ink = if heard { p.text } else { p.text_weak.gamma_multiply(0.8) };
            paint_text(ui.painter(), pos2(at, r.center().y), &name, Type::Body.font(), ink, room);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, on, &name));
        if resp.double_clicked() && !tiny {
            self.naming.0 = Some((i, name.clone()));
        } else if resp.clicked() {
            ask = Some(Ask::Pick(i));
        }
        let last = i + 1 == sheet.layers.len();
        let only = sheet.layers.len() == 1;
        let mut menu = |ui: &mut egui::Ui| {
            ui.set_min_width(170.0);
            if narrow {
                ui.label(Type::Caption.weak("Volume"));
                let (at, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                self.level(ui, at.shrink2(vec2(8.0, 0.0)), i, colour, heard);
                if tiny && ui.button(silence).clicked() {
                    ask = Some(Ask::Mute(i));
                }
                if ui.button(only_this).clicked() {
                    ask = Some(Ask::Solo(i));
                }
                ui.separator();
            }
            if !tiny && ui.button("Rename").clicked() {
                self.naming.0 = Some((i, name.clone()));
            }
            let full = sheet.layers.len() >= MOST_LAYERS;
            if ui.add_enabled(!full, egui::Button::new("Make a copy")).clicked() {
                ask = Some(Ask::Copy(i));
            }
            if ui.add_enabled(i > 0, egui::Button::new("Move up")).clicked() {
                ask = Some(Ask::Down(i - 1));
            }
            if ui.add_enabled(!last, egui::Button::new("Move down")).clicked() {
                ask = Some(Ask::Down(i));
            }
            ui.separator();
            if ui.add_enabled(!l.notes.is_empty(), egui::Button::new("Take out its notes")).clicked() {
                ask = Some(Ask::Clear(i));
            }
            if ui.add_enabled(!only, egui::Button::new("Delete the layer")).on_disabled_hover_text("A sheet has one layer at least").clicked() {
                ask = Some(Ask::Remove(i));
            }
        };
        egui::Popup::menu(&mr).show(&mut menu);
        resp.context_menu(&mut menu);
        ask
    }

    /// A small slider for how loud a layer is.
    fn level(&mut self, ui: &egui::Ui, at: Rect, i: usize, colour: Color32, heard: bool) {
        let p = palette();
        let r = ui.interact(at, ui.scope_id().with(("level", i)), Sense::click_and_drag());
        let now = self.desk.sheet().layers[i].volume;
        const MOST: f32 = 1.5;
        r.widget_info(|| egui::WidgetInfo::slider(true, f64::from(now), "Layer volume"));
        let line = Rect::from_center_size(at.center(), vec2(at.width(), 4.0));
        ui.painter().rect_filled(line, 2.0, p.widget_active);
        let x = line.left() + line.width() * now / MOST;
        ui.painter().rect_filled(line.with_max_x(x), 2.0, if heard { colour } else { colour.gamma_multiply(0.4) });
        ui.painter().circle(pos2(x, line.center().y), if r.hovered() || r.dragged() { 5.0 } else { 4.0 }, p.text, Stroke::NONE);
        if r.has_focus() {
            ui.painter().rect_stroke(at.shrink2(vec2(0.0, 5.0)), 3.0, Stroke::new(1.0, p.focus), StrokeKind::Outside);
        }
        if r.double_clicked() {
            self.desk.slide(&r, "layer volume", |s| s.layers[i].volume = 1.0);
        } else if let Some(to) = r.interact_pointer_pos() {
            let v = ((to.x - line.left()) / line.width() * MOST).clamp(0.0, MOST);
            // The game's own level catches.
            let v = if (v - 1.0).abs() < 0.06 { 1.0 } else { (v * 100.0).round() / 100.0 };
            if v != now {
                self.desk.slide(&r, "layer volume", |s| s.layers[i].volume = v);
            }
        }
        r.on_hover_text(format!("Volume {:.0}%. Double-click for 100%, the game's own", now * 100.0));
    }

    fn change_layer(&mut self, cx: &mut Cx, a: Ask) {
        match a {
            Ask::Pick(i) => self.pick_layer(cx, i),
            Ask::Rename(i, name) => {
                // The instrument's own name follows the instrument.
                let own = self.stand.instrument(&self.desk.sheet().layers[i].instrument).is_some_and(|x| x.title == name);
                self.desk.edit("rename layer", |s| s.layers[i].name = if own { String::new() } else { name });
            }
            Ask::Copy(i) => {
                let at = self.desk.edit("copy layer", |s| {
                    let l = s.layers[i].clone();
                    s.layers.insert(i + 1, l);
                    i + 1
                });
                self.pick_layer(cx, at);
            }
            Ask::Clear(i) => self.desk.edit("take out notes", |s| s.layers[i].notes.clear()),
            Ask::Remove(i) => {
                self.lift_all(cx);
                self.desk.picked.clear();
                self.desk.edit("delete layer", |s| {
                    if s.layers.len() > 1 {
                        s.layers.remove(i);
                    }
                });
                if self.desk.layer > i {
                    self.desk.layer -= 1;
                }
            }
            Ask::Down(i) => {
                self.desk.picked.clear();
                self.desk.edit("move layer", |s| s.layers.swap(i, i + 1));
                if self.desk.layer == i {
                    self.desk.layer += 1;
                } else if self.desk.layer == i + 1 {
                    self.desk.layer -= 1;
                }
            }
            Ask::Mute(i) => self.desk.edit("silence layer", |s| s.layers[i].muted = !s.layers[i].muted),
            Ask::Solo(i) => self.desk.edit("hear one layer", |s| s.layers[i].solo = !s.layers[i].solo),
        }
    }
}

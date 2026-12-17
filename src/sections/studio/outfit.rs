//! What the kid wears: the pieces, their dyes, which ones suggestions keep, and the body.

use super::tiles::{caption_row, dye_name, item_face, same_colour, slot_icon, swatch};
use super::{closet, tiles};
use crate::core::{Action, Cx};
use egui::{Align, Layout, Rect, Sense, Stroke, pos2, vec2};
use data::kid::catalog::{AssetCatalog, OutfitItem, OutfitSlot};
use data::kid::pose::{CapeLevel, SIZE_RANGE};
use ui::icon::{Icon, icon_button, icon_toggle};
use ui::theme::{Type, height, space};
use ui::widgets::{ValueFormat, paint_text, property_with, scroll_body, section_label, segmented, slider_row, toggle_row};
use ui::palette;
use std::collections::HashSet;

#[derive(Default)]
pub struct Worn {
    /// Pieces that suggestions and the dice leave alone.
    pub locked: HashSet<OutfitSlot>,
    /// The piece whose dyes are open.
    open: Option<OutfitSlot>,
}

impl Worn {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, slot: &mut OutfitSlot) {
        let Some(c) = cx.lib.outfits.clone() else {
            super::waiting(ui, cx);
            return;
        };
        scroll_body(ui, "worn", |ui| {
            let Some(kid) = cx.session.project.kid() else {
                super::no_kid(ui, cx);
                return;
            };
            let worn = kid.outfit.indices(&c);
            for s in OutfitSlot::ALL {
                let Some(item) = worn.get(&s).map(|&i| &c.items[i]) else { continue };
                self.piece(ui, cx, &c, item, slot);
            }
            body(ui, cx, &c);
        });
    }

    fn piece(&mut self, ui: &mut egui::Ui, cx: &mut Cx, c: &AssetCatalog, item: &OutfitItem, slot: &mut OutfitSlot) {
        let p = palette();
        let s = item.slot;
        let none = s.is_none_item(item);
        let dyes = item.raw.dyeable_primary || item.raw.dyeable_secondary;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let hot = ui.rect_contains_pointer(r);
        // The row goes to the closet; the buttons at its end have their own clicks on top.
        let go = ui.interact(r, ui.scope_id().with(("piece", s)), Sense::click());
        go.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {}", s.label(), item.display_name)));
        if hot || *slot == s {
            ui.painter().rect_filled(r, 3.0, if *slot == s { p.select_bg.gamma_multiply(0.5) } else { p.widget });
        }
        let art = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(28.0, 28.0));
        let kid = cx.session.project.kid();
        let dye = kid.and_then(|k| k.outfit.primary.get(&s).copied());
        if none {
            if let Some(i) = cx.lib.icons.get(ui.ctx(), slot_icon(s), 22.0) {
                i.paint(ui.painter(), art.shrink(4.0), p.text_weak.gamma_multiply(0.6));
            }
        } else if let tiles::Face::Icon(Some(i), tint) = item_face(ui.ctx(), cx.lib, item, dye, 28.0) {
            i.paint(ui.painter(), art, tint);
        }
        let right = r.right() - 84.0;
        let x = r.left() + 42.0;
        paint_text(ui.painter(), pos2(x, r.top() + 10.0), s.label(), Type::Caption.font(), p.text_weak, right - x);
        let (name, ink) = if none { ("Nothing", p.text_weak) } else { (item.display_name.as_str(), p.text) };
        paint_text(ui.painter(), pos2(x, r.top() + 25.0), name, Type::Body.font(), ink, right - x);
        let mut tools = ui.new_child(
            egui::UiBuilder::new().id_salt(("tools", s)).max_rect(Rect::from_min_max(pos2(right, r.top()), r.max)).layout(Layout::right_to_left(Align::Center)),
        );
        tools.spacing_mut().item_spacing.x = 2.0;
        let locked = self.locked.contains(&s);
        let tip = if locked { "Suggestions keep this piece" } else { "Keep this piece when trying suggestions" };
        if (hot || locked) && icon_toggle(&mut tools, locked, if locked { Icon::Lock } else { Icon::Unlock }, tip).clicked() && !self.locked.remove(&s) {
            self.locked.insert(s);
        }
        if !hot && !locked {
            tools.add_space(26.0);
        }
        if dyes {
            let open = self.open == Some(s);
            if icon_toggle(&mut tools, open, Icon::Droplet, "Dyes").clicked() {
                self.open = (!open).then_some(s);
            }
        }
        if hot
            && !none
            && let Some(n) = closet::nothing(c, s)
            && icon_button(&mut tools, Icon::Close, "Take it off").clicked()
            && let Some(kid) = cx.session.project.kid_mut()
        {
            closet::wear(kid, n);
        }
        if go.clicked() {
            *slot = s;
        }
        go.context_menu(|ui| {
            if ui.button("Show its texture").clicked() {
                cx.act(Action::ShowTexture(item.raw.diffuse_tex.clone()));
                ui.close();
            }
        });
        if s == OutfitSlot::Wing && !none {
            let emblems = item.raw.wing_star.as_deref().is_some_and(|n| !n.is_empty() && n != "None");
            cape_level(ui, cx, emblems);
        }
        if s == OutfitSlot::Prop && !none {
            super::held::show(ui, cx, item);
        }
        if self.open == Some(s) && dyes {
            ui.indent(("dyes", s), |ui| {
                for (primary, can) in [(true, item.raw.dyeable_primary), (false, item.raw.dyeable_secondary)] {
                    if can {
                        self.dye(ui, cx, c, item, primary);
                    }
                }
            });
        }
    }

    fn dye(&mut self, ui: &mut egui::Ui, cx: &mut Cx, c: &AssetCatalog, item: &OutfitItem, primary: bool) {
        let Some(kid) = cx.session.project.kid() else { return };
        let set = if primary { &kid.outfit.primary } else { &kid.outfit.secondary };
        let now = set.get(&item.slot).copied();
        let mut to: Option<Option<[f32; 3]>> = None;
        ui.push_id(("dye", primary), |ui| {
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                let p = palette();
                ui.painter().rect(r, 3.0, now.map_or(p.inset, tiles::colour), Stroke::new(1.0, p.outline), egui::StrokeKind::Inside);
                let name = match now {
                    None => "Its own colour".to_owned(),
                    Some(d) => c.dye_colors.iter().find(|x| same_colour(x.rgb(), d)).map_or("Your colour".into(), dye_name),
                };
                ui.label(Type::Body.weak(if primary { "Dye 1" } else { "Dye 2" }));
                ui.label(name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if now.is_some() && icon_button(ui, Icon::Undo, "Back to its own colour").clicked() {
                        to = Some(None);
                    }
                    let mut any = now.unwrap_or(item.swatch_rgb);
                    if ui.color_edit_button_rgb(&mut any).on_hover_text("Any colour, also ones Sky has no dye for").changed() {
                        to = Some(Some(any));
                    }
                });
            });
            if let Some(ix) = cx.lib.styles.clone() {
                let fits = suggest::dyes_for_piece(&ix, item.id, &kid.outfit.indices(c), 9);
                if !fits.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.label(Type::Caption.weak("Goes well"));
                        for d in fits.into_iter().filter_map(|i| c.dye_colors.get(i)) {
                            if swatch(ui, d.rgb(), now.is_some_and(|n| same_colour(n, d.rgb())), 18.0).on_hover_text(dye_name(d)).clicked() {
                                to = Some(Some(d.rgb()));
                            }
                        }
                    });
                }
            }
            if let Some(d) = bench(ui, c, now) {
                to = Some(Some(d));
            }
            ui.add_space(space::XS);
        });
        if let (Some(to), Some(kid)) = (to, cx.session.project.kid_mut()) {
            let set = if primary { &mut kid.outfit.primary } else { &mut kid.outfit.secondary };
            match to {
                Some(d) => set.insert(item.slot, d),
                None => set.remove(&item.slot),
            };
        }
    }
}

/// How many of the emblems down the back of a cape with levels are there, and how framed.
fn cape_level(ui: &mut egui::Ui, cx: &mut Cx, emblems: bool) {
    let Some(kid) = cx.session.project.kid_mut() else { return };
    ui.indent("cape-level", |ui| {
        let mut level = kid.cape;
        if !emblems {
            ui.label(Type::Caption.weak("Cape level: this cape has no emblems on its back, so there is nothing to set"));
            return;
        }
        section_label(ui, "Cape level");
        let diamonds: Vec<(u8, String)> = (0..=CapeLevel::DIAMONDS).map(|n| (n, n.to_string())).collect();
        property_with(ui, "Diamonds", |ui| segmented(ui, &mut level.diamonds, &diamonds.iter().map(|(n, t)| (*n, t.as_str())).collect::<Vec<_>>()));
        property_with(ui, "Frames", |ui| segmented(ui, &mut level.frames, &[(0, "None"), (1, "One"), (2, "Two")]));
        if level != kid.cape {
            kid.cape = level;
        }
    });
}

/// Every colour Sky's dye bench can make: a row for each dye, alone and then mixed with each of
/// the others.
fn bench(ui: &mut egui::Ui, c: &AssetCatalog, now: Option<[f32; 3]>) -> Option<[f32; 3]> {
    let mut bases: Vec<_> = c.dye_colors.iter().filter(|d| !d.primary_dye.is_empty() && d.secondary_dye.is_empty()).collect();
    bases.sort_by_key(|d| d.id);
    let gap = 2.0;
    let n = bases.len() as f32 + 1.0;
    let side = ((ui.available_width() - gap * (n - 1.0)) / n).floor().clamp(12.0, 22.0);
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for base in &bases {
            ui.horizontal(|ui| {
                let mixes = bases.iter().filter_map(|b| c.dye_colors.iter().find(|d| d.primary_dye == base.primary_dye && d.secondary_dye == b.primary_dye));
                for d in std::iter::once(*base).chain(mixes) {
                    if swatch(ui, d.rgb(), now.is_some_and(|n| same_colour(n, d.rgb())), side).on_hover_text(dye_name(d)).clicked() {
                        picked = Some(d.rgb());
                    }
                }
            });
        }
    });
    picked
}

/// Height, chibi form, name, and where the kid can go from here.
fn body(ui: &mut egui::Ui, cx: &mut Cx, c: &AssetCatalog) {
    section_label(ui, "Body");
    let Some(kid) = cx.session.project.kid_mut() else { return };
    property_with(ui, "Name", |ui| ui.add(egui::TextEdit::singleline(&mut kid.name).desired_width(f32::INFINITY)));
    let masked = wears_chibi_mask(c, kid);
    ui.add_enabled_ui(!kid.chibi && !masked, |ui| {
        slider_row(ui, "Height", &mut kid.height, -SIZE_RANGE..=SIZE_RANGE, 0.0, ValueFormat::plain(2));
    });
    if masked {
        caption_row(ui, "Chibi form", "From the mask");
    } else {
        toggle_row(ui, "Chibi form", &mut kid.chibi);
    }
    let umbrella = kid.outfit.index(OutfitSlot::Prop, c).is_some_and(|i| c.items[i].can_hold_open());
    if umbrella {
        property_with(ui, "Umbrella", |ui| segmented(ui, &mut kid.pose.prop_in_hand, &[(false, "On the back"), (true, "Held open")]));
    }
    ui.add_space(height::ROW);
}

/// Sky's chibi masks shrink whoever wears one.
pub fn wears_chibi_mask(c: &AssetCatalog, kid: &crate::core::Kid) -> bool {
    kid.outfit.items.get(&OutfitSlot::Mask).and_then(|n| c.by_name.get(n)).is_some_and(|&i| c.items[i].raw.mesh == "Mask_BasicQ")
}

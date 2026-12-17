//! Outfits that go together: whole looks, single pieces, and looks around a colour.

use super::closet::{self, starter};
use super::tiles::{colour, item_face};
use crate::core::project::{Kid, Outfit};
use crate::core::{Cx, Library};
use egui::{Align, Layout, Sense, Stroke, vec2};
use data::kid::catalog::{AssetCatalog, OutfitSlot};
use suggest::{OutfitScore, OutfitSuggestion, ScoreBreakdown, SlotRecommendation, StyleIndex, SuggestMode, SuggestRequest};
use ui::icon::{Icon, icon_button, icon_text_button};
use ui::theme::{self, Type, space};
use ui::widgets::{hint, scroll_body, section_label};
use ui::palette;
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq)]
struct Asked {
    outfit: Outfit,
    slot: OutfitSlot,
    mode: SuggestMode,
    seed: u64,
    hidden: bool,
    locked: Vec<OutfitSlot>,
}

struct Answer {
    looks: Vec<OutfitSuggestion>,
    pieces: Vec<SlotRecommendation>,
    score: OutfitScore,
}

pub struct Suggest {
    mode: SuggestMode,
    seed: u64,
    /// Rolls of the dice so far.
    rolls: u64,
    colour: [f32; 3],
    answer: Option<(Asked, Answer)>,
}

impl Default for Suggest {
    fn default() -> Self {
        Self { mode: SuggestMode::Mix, seed: 1, rolls: 0, colour: [0.32, 0.55, 0.78], answer: None }
    }
}

type Slots = HashMap<OutfitSlot, usize>;
type Dyes = HashMap<OutfitSlot, [f32; 3]>;

fn worn(kid: &Kid, c: &AssetCatalog) -> (Slots, Dyes) {
    (kid.outfit.indices(c), kid.outfit.primary.iter().map(|(s, d)| (*s, *d)).collect())
}

fn put_on(kid: &mut Kid, c: &AssetCatalog, look: &OutfitSuggestion, locked: &HashSet<OutfitSlot>) {
    for (slot, &i) in &look.slots {
        if !locked.contains(slot) {
            closet::wear(kid, &c.items[i]);
        }
    }
    for d in look.dyes.iter().filter(|d| !locked.contains(&d.slot)) {
        kid.outfit.primary.insert(d.slot, d.rgb);
    }
}

impl Suggest {
    /// The dice: one new look in the current mode.
    pub fn roll(&mut self, lib: &Library, kid: &mut Kid, locked: &HashSet<OutfitSlot>, hidden: bool) -> Option<String> {
        let (c, ix) = (lib.outfits.as_ref()?, lib.styles.as_ref()?);
        // The dice has a seed of its own, from the clock, so that no two rolls or launches alike.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        self.rolls = self.rolls.wrapping_add(1);
        let (equipped, dyes) = worn(kid, c);
        let mut request = self.request(&equipped, &dyes, locked, self.mode, 1, hidden);
        request.seed = now ^ self.rolls.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let look = suggest::random_outfit(ix, &request);
        put_on(kid, c, &look, locked);
        Some(look.title)
    }

    pub fn starter(kid: &mut Kid, locked: &HashSet<OutfitSlot>) {
        if locked.is_empty() {
            starter(kid);
            return;
        }
        kid.outfit.items.retain(|s, _| locked.contains(s));
        kid.outfit.primary.retain(|s, _| locked.contains(s));
        kid.outfit.secondary.retain(|s, _| locked.contains(s));
    }

    fn request<'a>(&self, equipped: &'a Slots, dyes: &'a Dyes, locked: &'a HashSet<OutfitSlot>, mode: SuggestMode, count: usize, hidden: bool) -> SuggestRequest<'a> {
        SuggestRequest { equipped, primary_dyes: Some(dyes), locked, mode, seed: self.seed, count, include_non_closet: hidden }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, slot: OutfitSlot, locked: &HashSet<OutfitSlot>, hidden: bool) {
        let (Some(c), Some(ix)) = (cx.lib.outfits.clone(), cx.lib.styles.clone()) else {
            super::waiting(ui, cx);
            return;
        };
        let Some(kid) = cx.session.project.kid_mut() else { return };
        // Not while a colour is being dragged: every step of the drag would ask again.
        if !ui.input(|i| i.pointer.any_down()) || self.answer.is_none() {
            self.ask(&c, &ix, kid, slot, locked, hidden);
        }
        let Some((_, a)) = &self.answer else { return };
        let mut seed = self.seed;
        let mut mode = self.mode;
        let mut look = None;
        let mut piece = None;
        let mut around = false;
        scroll_body(ui, "suggest", |ui| {
            score(ui, &a.score);
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                let w = ui.available_width() - 2.0 * 32.0;
                egui::ComboBox::from_id_salt("mode").width(w).selected_text(mode.label()).show_ui(ui, |ui| {
                    for m in SuggestMode::ALL {
                        ui.selectable_value(&mut mode, m, m.label()).on_hover_text(m.hint());
                    }
                });
                if ui.add_enabled_ui(seed > 1, |ui| icon_button(ui, Icon::StepBack, "The looks before")).inner.clicked() {
                    seed -= 1;
                }
                if icon_button(ui, Icon::StepForward, "Other looks").clicked() {
                    seed += 1;
                }
            });
            if !locked.is_empty() {
                hint(ui, format!("Keeps {} locked {}", locked.len(), if locked.len() == 1 { "piece" } else { "pieces" }));
            }
            ui.add_space(space::XS);
            for (i, s) in a.looks.iter().enumerate() {
                if self::look(ui, cx.lib, &c, s, i) {
                    look = Some(i);
                }
                ui.add_space(space::XS);
            }
            section_label(ui, &format!("{} for this outfit", slot.label()));
            for r in a.pieces.iter().take(4) {
                let item = &c.items[r.item_id];
                let (rect, resp) = ui::widgets::row(ui, false, 36.0);
                if let super::tiles::Face::Icon(Some(i), tint) = item_face(ui.ctx(), cx.lib, item, None, 28.0) {
                    i.paint(ui.painter(), egui::Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(28.0, 28.0)), tint);
                }
                let p = palette();
                let room = rect.width() - 50.0;
                ui::widgets::paint_text(ui.painter(), rect.left_top() + vec2(42.0, 10.0), &item.display_name, Type::Body.font(), p.text, room);
                ui::widgets::paint_text(ui.painter(), rect.left_top() + vec2(42.0, 26.0), &r.reason, Type::Caption.font(), p.text_weak, room);
                if resp.on_hover_text(format!("Wear it. {}", r.reason)).clicked() {
                    piece = Some(r.item_id);
                }
            }
            section_label(ui, "Around a colour");
            ui.horizontal(|ui| {
                ui.color_edit_button_rgb(&mut self.colour);
                around = icon_text_button(ui, Icon::Brush, "Make an outfit").clicked();
            });
        });
        if let Some(i) = look {
            put_on(kid, &c, &a.looks[i], locked);
        }
        if let Some(i) = piece {
            closet::wear(kid, &c.items[i]);
        }
        (self.mode, self.seed) = (mode, seed);
        if around {
            self.around(&c, &ix, kid, locked, hidden);
        }
    }

    fn ask(&mut self, c: &AssetCatalog, ix: &StyleIndex, kid: &Kid, slot: OutfitSlot, locked: &HashSet<OutfitSlot>, hidden: bool) {
        let mut l: Vec<_> = locked.iter().copied().collect();
        l.sort();
        let asked = Asked { outfit: kid.outfit.clone(), slot, mode: self.mode, seed: self.seed, hidden, locked: l };
        if self.answer.as_ref().is_some_and(|(a, _)| *a == asked) {
            return;
        }
        let (equipped, dyes) = worn(kid, c);
        let answer = Answer {
            looks: suggest::suggest_outfits(ix, &self.request(&equipped, &dyes, locked, self.mode, 6, hidden)),
            pieces: suggest::recommend_slot(ix, slot, &equipped, Some(&dyes), hidden, 4),
            score: suggest::score_outfit(ix, &equipped, Some(&dyes), SuggestMode::Mix),
        };
        self.answer = Some((asked, answer));
    }

    fn around(&mut self, c: &AssetCatalog, ix: &StyleIndex, kid: &mut Kid, locked: &HashSet<OutfitSlot>, hidden: bool) {
        self.seed = self.seed.wrapping_add(1);
        let (equipped, dyes) = worn(kid, c);
        let look = suggest::outfit_for_color(ix, &self.request(&equipped, &dyes, locked, SuggestMode::Harmony, 1, hidden), self.colour);
        put_on(kid, c, &look, locked);
        // Pieces that take dye still get the nearest one when the look asked for none.
        if look.dyes.is_empty()
            && let Some(dye) = suggest::dyes_near(ix, self.colour, 1).first()
        {
            for s in [OutfitSlot::Body, OutfitSlot::Wing] {
                if !locked.contains(&s) && kid.outfit.index(s, c).is_some_and(|i| c.items[i].raw.dyeable_primary) {
                    kid.outfit.primary.insert(s, *dye);
                }
            }
        }
    }
}

/// One suggested look: its pieces as icons, why it works, its colours.
fn look(ui: &mut egui::Ui, lib: &mut Library, c: &AssetCatalog, s: &OutfitSuggestion, at: usize) -> bool {
    let p = palette();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Wear {} ({})", s.title, at + 1)));
    let fill = if resp.hovered() { p.widget_hover } else { p.widget };
    ui.painter().rect_filled(r, theme::RADIUS, fill);
    if resp.has_focus() {
        ui.painter().rect_stroke(r, theme::RADIUS, Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
    }
    let x = r.left() + space::S;
    let room = r.width() - 2.0 * space::S;
    let score = ui.painter().text(r.right_top() + vec2(-space::S, 14.0), egui::Align2::RIGHT_CENTER, format!("{:.0}", s.score), Type::Caption.font(), p.text_weak);
    ui::widgets::paint_text(ui.painter(), egui::pos2(x, r.top() + 14.0), &s.title, Type::Strong.font(), p.text, score.left() - x - space::S);
    ui::widgets::paint_text(ui.painter(), egui::pos2(x, r.top() + 30.0), &s.subtitle, Type::Caption.font(), p.text_weak, room);
    let mut at = x;
    for slot in OutfitSlot::ALL {
        let Some(item) = s.slots.get(&slot).map(|&i| &c.items[i]).filter(|i| !slot.is_none_item(i)) else { continue };
        if at + 30.0 > r.right() - space::S {
            break;
        }
        let dye = s.dyes.iter().find(|d| d.slot == slot).map(|d| d.rgb);
        if let super::tiles::Face::Icon(Some(i), tint) = item_face(ui.ctx(), lib, item, dye, 28.0) {
            i.paint(ui.painter(), egui::Rect::from_min_size(egui::pos2(at, r.top() + 40.0), vec2(28.0, 28.0)), tint);
        }
        at += 31.0;
    }
    let w = room / s.palette.len().max(1) as f32;
    for (i, col) in s.palette.iter().enumerate() {
        let bar = egui::Rect::from_min_size(egui::pos2(x + i as f32 * w, r.bottom() - 9.0), vec2(w, 3.0));
        ui.painter().rect_filled(bar, 0.0, colour(*col));
    }
    resp.on_hover_ui(|ui| {
        ui.label(Type::Strong.text("Wear this look"));
        for slot in OutfitSlot::ALL {
            if let Some(item) = s.slots.get(&slot).map(|&i| &c.items[i]).filter(|i| !slot.is_none_item(i)) {
                ui.label(format!("{}: {}", slot.label(), item.display_name));
            }
        }
        breakdown(ui, &s.breakdown);
    })
    .clicked()
}

fn breakdown(ui: &mut egui::Ui, b: &ScoreBreakdown) {
    ui.label(Type::Body.weak(format!("Colours {:.0}, theme {:.0}, balance {:.0}", b.harmony * 100.0, b.coherence * 100.0, b.balance * 100.0)));
    if b.penalty > 0.0 {
        ui.label(Type::Body.weak("Some pieces clash"));
    }
}

/// How well the present outfit goes together.
fn score(ui: &mut egui::Ui, s: &OutfitScore) {
    let p = palette();
    ui.horizontal(|ui| {
        ui.label(Type::Display.text(format!("{:.0}", s.score)));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(3.0);
            ui.label(Type::Strong.text("This outfit"));
            ui.add(egui::Label::new(Type::Caption.weak(&s.reason)).truncate());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |_| {});
    })
    .response
    .on_hover_ui(|ui| {
        ui.label(format!("{}: {}", s.scheme.label(), s.scheme.explain()));
        breakdown(ui, &s.breakdown);
    });
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
    ui.painter().rect_filled(r, 1.0, p.inset);
    ui.painter().rect_filled(r.with_max_x(r.left() + r.width() * (s.score / 100.0).clamp(0.0, 1.0)), 1.0, p.accent);
}

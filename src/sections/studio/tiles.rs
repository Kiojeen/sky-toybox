//! Picture tiles for outfits, emotes, looks and styles, laid out to fill whatever width a
//! panel has.

use crate::core::Library;
use crate::core::icons::GameIcon;
use egui::{Align2, Color32, Rect, Response, Sense, Stroke, pos2, vec2};
use data::kid::catalog::{DyeColorDef, OutfitItem, OutfitSlot, hsv_deg_pct_to_rgb};
use ui::theme::{self, Type, space};
use ui::{Icon, palette};

const GAP: f32 = 4.0;
/// Two lines of caption text: many pieces differ only in their last word.
pub(super) const LABEL: f32 = 30.0;

/// The margin panels made of tiles keep around themselves.
pub fn margin<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 0 }).show(ui, add).inner
}

pub enum Face<'a> {
    Icon(Option<GameIcon>, Color32),
    Picture(Option<&'a egui::TextureHandle>),
}

pub struct Tile<'a> {
    pub name: &'a str,
    pub face: Face<'a>,
    pub on: bool,
    /// The piece's own colour, at the top left.
    pub dot: Option<Color32>,
    /// At the top right.
    pub mark: Option<Icon>,
}

/// A scrolling grid of `n` tiles at least `least` wide; only the visible rows are asked for.
/// `add` draws one tile with [`tile`].
pub fn grid(ui: &mut egui::Ui, salt: &str, n: usize, least: f32, shape: f32, mut add: impl FnMut(&mut egui::Ui, usize, egui::Vec2)) {
    if ui::form::flows() {
        ui.push_id(salt, |ui| flow(ui, n, least, shape, add));
        return;
    }
    let avail = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(least);
    let cols = ((avail + GAP) / (least + GAP)).floor().max(1.0);
    let w = ((avail - GAP * (cols - 1.0)) / cols).floor();
    let size = vec2(w, (w * shape).round() + LABEL);
    let cols = cols as usize;
    egui::ScrollArea::vertical().id_salt(salt).auto_shrink(false).show_rows(ui, size.y, n.div_ceil(cols), |ui, rows| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for row in rows {
            ui.horizontal(|ui| {
                for i in row * cols..((row + 1) * cols).min(n) {
                    add(ui, i, size);
                }
            });
        }
    });
}

/// Tiles in rows that take the whole width, without a scroll area of their own, for lists made
/// of several groups in one scroll. Rows out of sight are only spaces.
pub fn flow(ui: &mut egui::Ui, n: usize, least: f32, shape: f32, mut add: impl FnMut(&mut egui::Ui, usize, egui::Vec2)) {
    let avail = ui.available_width().max(least);
    let cols = ((avail + GAP) / (least + GAP)).floor().max(1.0);
    let w = ((avail - GAP * (cols - 1.0)) / cols).floor();
    let size = vec2(w, (w * shape).round() + LABEL);
    let cols = cols as usize;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        for row in 0..n.div_ceil(cols) {
            let (rect, _) = ui.allocate_exact_size(vec2(avail, size.y), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let mut line = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Min)));
            line.spacing_mut().item_spacing = vec2(GAP, GAP);
            for i in row * cols..((row + 1) * cols).min(n) {
                add(&mut line, i, size);
            }
        }
    });
}

/// A choice as a pill with a small picture in front, for a row that slides sideways.
pub fn chip(ui: &mut egui::Ui, name: &str, on: bool, icon: impl FnOnce(&mut egui::Ui, Rect, Color32)) -> Response {
    const HIGH: f32 = 36.0;
    let p = palette();
    let ink = if on { p.on_accent() } else { p.text };
    let text = ui.painter().layout_no_wrap(name.to_owned(), Type::Body.font(), ink);
    let (r, resp) = ui.allocate_exact_size(vec2(text.size().x + 46.0, HIGH), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    if ui.is_rect_visible(r) {
        let fill = if on { p.accent } else if resp.is_pointer_button_down_on() { p.widget_active } else { p.widget };
        ui.painter().rect_filled(r, HIGH * 0.5, fill);
        icon(ui, Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(20.0, 20.0)), ink);
        ui.painter().galley(pos2(r.left() + 34.0, r.center().y - text.size().y * 0.5), text, ink);
    }
    resp
}

/// Small dots along the top of a tile, one for each of an emote's levels, lit up to `lit`.
/// Returns the level whose dot was clicked.
pub fn level_dots(ui: &egui::Ui, rect: Rect, name: &str, levels: &[u8], lit: usize) -> Option<u8> {
    let count = levels.len();
    let p = palette();
    // Wide enough apart to be clicked one by one, as the game's are.
    let step = 9.0;
    let left = rect.center().x - step * (count as f32 - 1.0) * 0.5;
    let mut clicked = None;
    for k in 0..count {
        let at = pos2(left + step * k as f32, rect.top() + 7.0);
        let r = ui.interact(Rect::from_center_size(at, vec2(step, 12.0)), ui.scope_id().with(("level-dot", rect.min.x as i32, rect.min.y as i32, k)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} at level {}", levels[k])));
        let c = if k < lit { p.accent } else { p.text_weak.gamma_multiply(0.7) };
        ui.painter().circle_filled(at, if r.hovered() { 3.0 } else { 2.2 }, c);
        if r.clicked() {
            clicked = Some(levels[k]);
        }
        r.on_hover_text(format!("Play at level {}", levels[k]));
    }
    clicked
}

/// A small sign at the bottom right of a tile's picture, such as a clock on a recent one.
pub fn badge(ui: &egui::Ui, rect: Rect, icon: Icon) {
    let p = palette();
    let c = pos2(rect.right() - 10.0, rect.bottom() - LABEL - 8.0);
    ui.painter().circle_filled(c, 7.5, p.window);
    ui::icon::paint_icon(ui.painter(), Rect::from_center_size(c, vec2(11.0, 11.0)), icon, p.text_weak);
}

/// Draws a tile and returns its response; the whole tile can be clicked and dragged.
pub fn tile(ui: &mut egui::Ui, size: egui::Vec2, t: &Tile) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, ui::form::row_sense(ui.ctx()));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, t.on, t.name));
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let p = palette();
    let paint = ui.painter_at(rect);
    let fill = if t.on { p.select_bg } else if r.hovered() { p.widget_hover } else { p.widget };
    paint.rect_filled(rect, theme::radius(), fill);
    let art = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - LABEL));
    match &t.face {
        Face::Icon(Some(icon), tint) => {
            let side = (art.size().min_elem() - 14.0).max(16.0);
            icon.paint(&paint, Rect::from_center_size(art.center() + vec2(0.0, 2.0), vec2(side, side)), *tint);
        }
        Face::Icon(None, _) => {
            let letters: String = t.name.split_whitespace().take(2).filter_map(|w| w.chars().next()).collect();
            paint.text(art.center(), Align2::CENTER_CENTER, letters, Type::Title.font(), p.text_weak);
        }
        Face::Picture(Some(t)) => {
            let to = art.shrink(2.0);
            egui::Image::new(*t).uv(cropped(t.size_vec2(), to.size())).corner_radius(theme::radius().saturating_sub(1)).paint_at(ui, to);
        }
        Face::Picture(None) => {
            paint.rect_filled(art.shrink(2.0), theme::radius().saturating_sub(1), p.inset);
        }
    }
    if let Some(c) = t.dot {
        paint.circle(rect.left_top() + vec2(9.0, 9.0), 3.5, c, Stroke::new(1.0, p.window));
    }
    if let Some(i) = t.mark {
        ui::icon::paint_icon(&paint, Rect::from_center_size(rect.right_top() + vec2(-10.0, 10.0), vec2(12.0, 12.0)), i, if t.on { p.text } else { p.text_weak });
    }
    let ink = if t.on { p.text } else { p.text.gamma_multiply(0.86) };
    let mut name = egui::text::LayoutJob::simple(t.name.to_owned(), Type::Caption.font(), ink, rect.width() - 8.0);
    name.wrap.max_rows = 2;
    name.halign = egui::Align::Center;
    let name = paint.layout_job(name);
    let at = pos2(rect.center().x, rect.bottom() - 3.0 - LABEL * 0.5 - name.size().y * 0.5);
    paint.galley(at, name, ink);
    if t.on || r.has_focus() {
        let edge = if r.has_focus() { p.focus } else { p.accent };
        paint.rect_stroke(rect, theme::radius(), Stroke::new(1.5, edge), egui::StrokeKind::Inside);
    }
    r
}

/// The middle of a picture that has the shape of `to`: a picture is cut to fit, never squeezed.
fn cropped(from: egui::Vec2, to: egui::Vec2) -> Rect {
    let k = (to.x / from.x).max(to.y / from.y).max(1e-6);
    Rect::from_center_size(pos2(0.5, 0.5), to / (from * k))
}

pub fn colour(c: [f32; 3]) -> Color32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(b(c[0]), b(c[1]), b(c[2]))
}

/// The game icon that stands for a slot.
pub fn slot_icon(slot: OutfitSlot) -> &'static str {
    match slot {
        OutfitSlot::Body => "UiOutfitBodyClassicPants",
        OutfitSlot::Wing => "UiOutfitCape",
        OutfitSlot::Hair => "UiOutfitHairBraidSide",
        OutfitSlot::Hat => "UiOutfitHairAP07StrawHat",
        OutfitSlot::Mask => "UiOutfitMaskBasic",
        OutfitSlot::Face => "UiOutfitFacePersonalityPurpleGlasses",
        OutfitSlot::Horn => "UiOutfitHornAP04EarMuffs",
        OutfitSlot::Neck => "UiOutfitNeckRibbonBib",
        OutfitSlot::Feet => "UiOutfitFeetSocks",
        OutfitSlot::Prop => "UiMenuTabLargeProps",
    }
}

/// The icon of a closet piece and the colour the game gives it. Pieces that only have the
/// game's "to do" picture get their slot's icon in the piece's own colour.
pub fn item_face(ctx: &egui::Context, lib: &mut Library, item: &OutfitItem, dye: Option<[f32; 3]>, points: f32) -> Face<'static> {
    let none = item.slot.is_none_item(item);
    let placeholder = matches!(item.raw.icon.as_str(), "" | "UiWip") || (item.raw.icon == "UiOutfitNone" && !none);
    if placeholder {
        return Face::Icon(lib.icons.get(ctx, slot_icon(item.slot), points), readable(item.swatch_rgb));
    }
    let tint = if none {
        palette().text_weak
    } else {
        let own = dye.or_else(|| lib.icons.authored_tint(&item.raw.icon)).or_else(|| item.raw.icon_hsv.map(|[h, s, v]| hsv_deg_pct_to_rgb(h, s, v)));
        readable(own.unwrap_or([0.957, 0.91, 0.878]))
    };
    Face::Icon(lib.icons.get(ctx, &item.raw.icon, points), tint)
}

/// An icon's colour moved away from the tile's own lightness, so dark pieces stay visible on
/// dark tiles and pale ones on light tiles.
pub fn readable(c: [f32; 3]) -> Color32 {
    let luma = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let c = if palette().is_light() {
        let k = (0.55 / luma.max(0.01)).min(1.0);
        c.map(|v| v * k)
    } else {
        const LEAST: f32 = 0.42;
        let lift = ((LEAST - luma) / (1.0 - luma)).max(0.0);
        c.map(|v| v + (1.0 - v) * lift)
    };
    colour(c)
}

/// A colour to pick, ringed when it is the one in use.
pub fn swatch(ui: &mut egui::Ui, c: [f32; 3], on: bool, side: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    let p = palette();
    let (edge, w) = if on { (p.text, 2.0) } else if resp.hovered() || resp.has_focus() { (p.focus, 1.5) } else { (p.outline, 1.0) };
    ui.painter().rect(r, 3.0, colour(c), Stroke::new(w, edge), egui::StrokeKind::Inside);
    resp
}

/// "Red", "Red and blue": what Sky's dye bench calls a colour.
pub fn dye_name(d: &DyeColorDef) -> String {
    let word = |s: &str| crate::stage::place::pretty_name(s.trim_start_matches("Dye").trim_start_matches('_'));
    match (d.primary_dye.as_str(), d.secondary_dye.as_str()) {
        ("", _) => word(&d.name),
        (a, "") => word(a),
        (a, b) => format!("{} and {}", word(a), word(b).to_lowercase()),
    }
}

pub fn same_colour(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 0.004)
}

/// A name, a value and the space between them, one control high.
pub fn caption_row(ui: &mut egui::Ui, left: &str, right: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ui::theme::control() - space::XS), Sense::hover());
    let p = palette();
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, left, Type::Caption.font(), p.text_weak);
    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, right, Type::Caption.font(), p.text_weak);
}

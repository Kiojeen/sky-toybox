//! The sheet on paper: a small pad for every beat that has notes, in rows, as players share them.
//!
//! The same marks are drawn on the screen and into the picture, so one looks like the other.

use super::Room;
use super::colour_on;
use super::pad::{glyph, glyph_filled};
use crate::core::Cx;
use crate::core::pixels::Canvas;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use music::pad::TONICS;
use music::{BEAT, Face, Pad, Sheet};
use std::path::{Path, PathBuf};
use ui::palette;
use ui::theme::{Type, semibold, space};
use ui::widgets::segmented;

/// An A4 page in units of a hundredth of an inch.
const PAGE: Vec2 = vec2(827.0, 1169.0);
/// Pixels of a unit in the picture: 200 to an inch.
const DENSE: f32 = 2.0;
const MARGIN: f32 = 52.0;
/// From one key to the next, and the radius of its shape.
const STEP: f32 = 17.5;
const KEY: f32 = 6.2;
/// Between two pads, where the dots of a rest go.
const GAP: f32 = 24.0;
/// Over a row of pads, for the number of the bar, and under it.
const OVER: f32 = 16.0;
const UNDER: f32 = 18.0;
/// Notes this close are one chord.
const TOGETHER: u32 = BEAT / 24;

/// Something on the page.
enum Mark {
    /// A key of a pad, filled when it is struck.
    Key { at: Pos2, r: f32, face: Face, ink: Color32, filled: bool },
    Box { rect: Rect, round: f32, ink: Color32 },
    Text { at: Pos2, align: Align2, text: String, size: f32, strong: bool, ink: Color32, room: f32 },
}

pub struct Page {
    marks: Vec<Mark>,
    /// Ticks and the pads that show them.
    pads: Vec<(u32, Rect)>,
}

/// What is put on paper.
#[derive(Clone, PartialEq)]
pub struct Choice {
    pub white: bool,
    /// Layers by number, with their names.
    pub layers: Vec<(usize, String)>,
    pub pad: Pad,
}

struct Ink {
    paper: Color32,
    text: Color32,
    weak: Color32,
    /// Keys that are not struck.
    faint: Color32,
}

fn ink(white: bool) -> Ink {
    let c = Color32::from_rgb;
    if white {
        Ink { paper: Color32::WHITE, text: c(28, 34, 46), weak: c(104, 112, 126), faint: c(206, 211, 219) }
    } else {
        Ink { paper: c(21, 26, 36), text: c(240, 243, 248), weak: c(150, 160, 176), faint: c(62, 72, 90) }
    }
}

/// The keys struck together, in order: tick, key, layer.
fn chords(sheet: &Sheet, choice: &Choice) -> Vec<(u32, Vec<(u8, usize)>)> {
    let mut all: Vec<(u32, u8, usize)> = choice.layers.iter().flat_map(|(i, _)| sheet.layers[*i].notes.iter().map(|n| (n.start, n.key, *i))).filter(|n| usize::from(n.1) < choice.pad.keys()).collect();
    all.sort_unstable();
    let mut out: Vec<(u32, Vec<(u8, usize)>)> = Vec::new();
    for (tick, key, layer) in all {
        match out.last_mut() {
            Some((t, keys)) if tick - *t <= TOGETHER => keys.push((key, layer)),
            _ => out.push((tick, vec![(key, layer)])),
        }
    }
    out
}

pub fn lay_out(sheet: &Sheet, choice: &Choice) -> Vec<Page> {
    let i = ink(choice.white);
    let pad = choice.pad;
    let size = vec2((pad.columns() - 1) as f32 * STEP + 2.0 * KEY, (pad.rows() - 1) as f32 * STEP + 2.0 * KEY);
    let across = (((PAGE.x - 2.0 * MARGIN + GAP) / (size.x + GAP)).floor() as usize).max(1);
    // What is left over is shared out, so that the rows end at the margin.
    let gap = ((PAGE.x - 2.0 * MARGIN - across as f32 * size.x) / (across.max(2) - 1) as f32).min(GAP * 1.6);
    let text = |at: Pos2, text: String, size: f32, strong: bool, ink: Color32, align: Align2, room: f32| Mark::Text { at, align, text, size, strong, ink, room };
    let left = MARGIN;
    let wide = PAGE.x - 2.0 * MARGIN;

    let mut marks = vec![text(pos2(left, MARGIN + 12.0), sheet.name.clone(), 25.0, true, i.text, Align2::LEFT_CENTER, wide)];
    let mut y = MARGIN + 36.0;
    let people: Vec<String> = [("Music by", &sheet.author), ("arranged by", &sheet.arranger), ("sheet by", &sheet.transcriber)].into_iter().filter(|p| !p.1.trim().is_empty()).map(|(w, n)| format!("{w} {}", n.trim())).collect();
    if !people.is_empty() {
        marks.push(text(pos2(left, y), people.join(", "), 12.5, false, i.weak, Align2::LEFT_CENTER, wide));
        y += 19.0;
    }
    let facts = format!("Key of {}   \u{b7}   {} beats a minute   \u{b7}   {} beats in a bar", TONICS[usize::from(sheet.tonic) % 12], sheet.bpm.round(), sheet.beats_per_bar);
    marks.push(text(pos2(left, y), facts, 12.5, false, i.weak, Align2::LEFT_CENTER, wide));
    y += 22.0;
    // Which colour is which instrument.
    let mut x = left;
    for (n, name) in &choice.layers {
        let w = 22.0 + name.chars().count() as f32 * 7.0;
        if x + w > left + wide && x > left {
            (x, y) = (left, y + 18.0);
        }
        marks.push(Mark::Key { at: pos2(x + 5.0, y), r: 4.6, face: Face::Circle, ink: colour_on(*n, choice.white), filled: true });
        marks.push(text(pos2(x + 15.0, y), name.clone(), 12.5, false, i.text, Align2::LEFT_CENTER, wide));
        x += w + 10.0;
    }
    y += 22.0;

    let mut pages = Vec::new();
    let mut page = Page { marks, pads: Vec::new() };
    let chords = chords(sheet, choice);
    let bar = sheet.bar();
    let mut bar_before = u32::MAX;
    let foot = PAGE.y - MARGIN - 8.0;
    for (n, (tick, keys)) in chords.iter().enumerate() {
        let column = n % across;
        if column == 0 && n > 0 {
            y += OVER + size.y + UNDER;
        }
        if column == 0 && y + OVER + size.y > foot - 14.0 {
            pages.push(std::mem::replace(&mut page, Page { marks: Vec::new(), pads: Vec::new() }));
            page.marks.push(text(pos2(left, MARGIN), sheet.name.clone(), 12.5, true, i.weak, Align2::LEFT_CENTER, wide));
            y = MARGIN + 20.0;
        }
        let r = Rect::from_min_size(pos2(left + column as f32 * (size.x + gap), y + OVER), size);
        page.pads.push((*tick, r));
        if tick / bar != bar_before {
            bar_before = tick / bar;
            page.marks.push(text(pos2(r.left(), r.top() - 9.0), (bar_before + 1).to_string(), 10.0, true, i.weak, Align2::LEFT_CENTER, 60.0));
        }
        for k in 0..pad.keys() {
            let (row, col) = pad.place(k);
            let at = r.min + vec2(KEY + col as f32 * STEP, KEY + row as f32 * STEP);
            let struck: Vec<usize> = keys.iter().filter(|h| usize::from(h.0) == k).map(|h| h.1).collect();
            let face = pad.face(k);
            match struck.first() {
                None => page.marks.push(Mark::Key { at, r: KEY * 0.72, face, ink: i.faint, filled: false }),
                Some(first) => {
                    page.marks.push(Mark::Key { at, r: KEY, face, ink: colour_on(*first, choice.white), filled: true });
                    // Two layers on one key: the second in the middle of the first.
                    if let Some(second) = struck.get(1) {
                        page.marks.push(Mark::Key { at, r: KEY * 0.45, face: Face::Circle, ink: colour_on(*second, choice.white), filled: true });
                    }
                }
            }
        }
        let quick = |wait: u32| wait * 4 <= BEAT * 3;
        let line = |from: f32, to: f32| Mark::Box { rect: Rect::from_min_max(pos2(from, r.bottom() + 6.0), pos2(to, r.bottom() + 8.0)), round: 1.0, ink: i.weak };
        // A line that the end of the row cut goes on here.
        if column == 0 && n > 0 && quick(tick - chords[n - 1].0) {
            page.marks.push(line(r.left() - gap * 0.5, r.center().x));
        }
        // How long until the next.
        let Some((next, _)) = chords.get(n + 1) else { continue };
        let wait = next - tick;
        let mid = r.right() + gap * 0.5;
        if quick(wait) {
            page.marks.push(line(r.center().x, if column + 1 == across { mid } else { r.right() + gap + size.x * 0.5 }));
        } else {
            let rests = ((f64::from(wait) / f64::from(BEAT)).round() as u32).saturating_sub(1);
            if rests > 6 {
                page.marks.push(text(pos2(mid, r.center().y), rests.to_string(), 12.0, true, i.weak, Align2::CENTER_CENTER, gap));
            }
            for d in (0..rests).filter(|_| rests <= 6) {
                // Threes, one above the other.
                let columns = rests.div_ceil(3);
                let in_column = (rests - d / 3 * 3).min(3);
                let x = mid + ((d / 3) as f32 - (columns - 1) as f32 * 0.5) * 7.0;
                let y = r.center().y + ((d % 3) as f32 - (in_column - 1) as f32 * 0.5) * 8.0;
                page.marks.push(Mark::Key { at: pos2(x, y), r: 1.9, face: Face::Circle, ink: i.weak, filled: true });
            }
        }
    }
    pages.push(page);
    let all = pages.len();
    for (n, p) in pages.iter_mut().enumerate() {
        p.marks.push(text(pos2(left, foot + 8.0), "Small numbers count bars. A dot is a beat to wait, a line joins notes quicker than a beat.".into(), 10.5, false, i.weak, Align2::LEFT_CENTER, wide - 80.0));
        p.marks.push(text(pos2(left + wide, foot + 8.0), format!("{} of {all}", n + 1), 10.5, false, i.weak, Align2::RIGHT_CENTER, 80.0));
    }
    pages
}

fn font(size: f32, strong: bool) -> FontId {
    if strong { FontId::new(size, semibold()) } else { FontId::proportional(size) }
}

fn laid(ctx: &egui::Context, text: &str, font: FontId, room: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(8.0));
    ctx.fonts_mut(|f| f.layout_job(job))
}

impl Page {
    fn show(&self, painter: &egui::Painter, origin: Pos2, scale: f32) {
        let to = |p: Pos2| origin + p.to_vec2() * scale;
        for m in &self.marks {
            match m {
                Mark::Key { at, r, face, ink, filled: true } => glyph_filled(painter, to(*at), r * scale, *face, *ink),
                Mark::Key { at, r, face, ink, .. } => glyph(painter, to(*at), r * scale, *face, Stroke::new((1.1 * scale).max(0.8), *ink)),
                Mark::Box { rect, round, ink } => {
                    painter.rect_filled(Rect::from_min_max(to(rect.min), to(rect.max)), round * scale, *ink);
                }
                Mark::Text { at, align, text, size, strong, ink, room } => {
                    let g = laid(painter.ctx(), text, font(size * scale, *strong), room * scale);
                    painter.galley(align.anchor_size(to(*at), g.size()).min, g, *ink);
                }
            }
        }
    }

    /// The page as a picture.
    pub fn picture(&self, ctx: &egui::Context, white: bool) -> Canvas {
        let mut c = Canvas::new((PAGE.x * DENSE) as u32, (PAGE.y * DENSE) as u32, ink(white).paper);
        let to = |p: Pos2| (p.to_vec2() * DENSE).to_pos2();
        let ppp = ctx.pixels_per_point().max(0.1);
        for m in &self.marks {
            match m {
                Mark::Key { at, r, face, ink, filled } => {
                    let (at, r) = (to(*at), r * DENSE);
                    let circle = move |p: Pos2, r: f32| p.distance(at) - r;
                    let diamond = move |p: Pos2, r: f32| ((p.x - at.x).abs() + (p.y - at.y).abs() - r) * std::f32::consts::FRAC_1_SQRT_2;
                    let around = Rect::from_center_size(at, Vec2::splat(r * 2.8));
                    let half = 0.55 * DENSE;
                    // The sizes of the shapes are those of `glyph`.
                    let mut line = |f: &dyn Fn(Pos2) -> f32| c.fill_shape(around, *ink, |p| f(p).abs() - half);
                    match (filled, face) {
                        (true, Face::Circle) => c.fill_shape(around, *ink, |p| circle(p, r)),
                        (true, Face::Diamond) => c.fill_shape(around, *ink, |p| diamond(p, r * 1.16)),
                        (true, Face::Both) => c.fill_shape(around, *ink, |p| diamond(p, r * 1.3)),
                        (false, Face::Circle) => line(&|p| circle(p, r)),
                        (false, Face::Diamond) => line(&|p| diamond(p, r * 1.16)),
                        (false, Face::Both) => {
                            line(&|p| circle(p, r * 0.74));
                            line(&|p| diamond(p, r * 1.3));
                        }
                    }
                }
                Mark::Box { rect, round, ink } => {
                    let r = Rect::from_min_max(to(rect.min), to(rect.max));
                    let (c0, half, round) = (r.center(), r.size() * 0.5, round * DENSE);
                    c.fill_shape(r, *ink, |p| {
                        let d = vec2((p.x - c0.x).abs() - half.x + round, (p.y - c0.y).abs() - half.y + round);
                        d.max(Vec2::ZERO).length() + d.x.max(d.y).min(0.0) - round
                    });
                }
                Mark::Text { at, align, text, size, strong, ink, room } => {
                    let g = laid(ctx, text, font(size * DENSE / ppp, *strong), room * DENSE / ppp);
                    let min = align.anchor_size(to(*at), g.size() * ppp).min;
                    c.draw_galley(ctx, min, &g, *ink);
                }
            }
        }
        c
    }
}

/// Writes the pages, the first to `path` and the others beside it with their number. Returns how
/// many there are.
pub fn write(ctx: &egui::Context, sheet: &Sheet, choice: &Choice, path: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for (n, page) in lay_out(sheet, choice).iter().enumerate() {
        let c = page.picture(ctx, choice.white);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let to = if n == 0 { path.to_path_buf() } else { path.with_file_name(format!("{stem} {}.png", n + 1)) };
        crate::core::pixels::write_png(&to, c.w, c.h, &c.px)?;
        out.push(to);
    }
    Ok(out)
}

/// The pages of the open sheet, kept while nothing changes.
#[derive(Default)]
pub struct Pages {
    made: Option<((u64, u64), Choice)>,
    list: Vec<Page>,
    /// The pad that sounded a frame ago, counted over all pages.
    at: Option<usize>,
}

impl Room {
    /// What goes on paper: the selected layer, with those that can be shown on the same pad.
    pub fn paper(&self, cx: &Cx) -> Choice {
        let set = &cx.prefs.music;
        let s = self.desk.sheet();
        let pad = self.pad_now();
        let on = |i: usize| i == self.desk.layer || set.every_layer && !s.layers[i].muted && !s.layers[i].notes.is_empty() && self.stand.pad(&s.layers[i].instrument) == pad;
        Choice { white: set.white, layers: (0..s.layers.len()).filter(|i| on(*i)).map(|i| (i, self.layer_name(i))).collect(), pad }
    }

    /// Paper and layers, above the pages.
    pub fn pages_bar(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let layers = self.desk.sheet().layers.len();
        let set = &mut cx.prefs.music;
        segmented(ui, &mut set.white, &[(true, "White paper"), (false, "Dark paper")]);
        if layers > 1 {
            ui.add_space(space::S);
            segmented(ui, &mut set.every_layer, &[(true, "All layers"), (false, "This layer")]);
        }
        ui.add_space(space::S);
        let n = self.pages.list.len();
        ui.label(Type::Caption.weak(format!("{n} {}{}", if n == 1 { "page" } else { "pages" }, if ui::form::touch(ui.ctx()) { "" } else { ". Click a pad to go there" })));
    }

    pub fn show_pages(&mut self, ui: &mut egui::Ui, cx: &mut Cx, area: Rect) {
        let choice = self.paper(cx);
        let now = (self.desk.version(), choice.clone());
        if self.pages.made.as_ref() != Some(&now) {
            self.pages.list = lay_out(self.desk.sheet(), &choice);
            self.pages.made = Some(now);
        }
        let p = palette();
        let wide = (area.width() - 2.0 * space::L).min(980.0);
        // In steps, so that changing the width of the window does not fill the memory for fonts.
        let scale = ((wide / PAGE.x) * 16.0).floor().max(6.0) / 16.0;
        let size = PAGE * scale;
        let position = self.stand.position();
        let mut go = None;
        let playing = self.moving();
        // The pad that sounds, counted over all pages.
        let sounds = self.pages.list.iter().flat_map(|p| &p.pads).take_while(|(t, _)| f64::from(*t) <= position + 1.0).count().checked_sub(1);
        let sounds = sounds.filter(|_| playing || position > 0.0);
        let moved = playing && sounds != self.pages.at;
        self.pages.at = sounds;
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("pages").max_rect(area));
        ui.set_clip_rect(area);
        egui::ScrollArea::both().id_salt("pages").auto_shrink(false).show(&mut ui, |ui| {
            ui.add_space(space::M);
            let mut counted = 0;
            for page in &self.pages.list {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(size.x), size.y + space::L), Sense::click());
                let sheet = Rect::from_min_size(pos2((r.center().x - size.x * 0.5).round(), r.top()), size);
                let spot = |r: Rect| Rect::from_min_max(sheet.min + r.min.to_vec2() * scale, sheet.min + r.max.to_vec2() * scale);
                let here = sounds.and_then(|i| page.pads.get(i.checked_sub(counted)?)).map(|p| spot(p.1));
                counted += page.pads.len();
                if let Some(pad) = here.filter(|_| moved) {
                    ui.scroll_to_rect(pad.expand(size.y * 0.06), None);
                }
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let painter = ui.painter();
                painter.rect(sheet, 2.0, ink(choice.white).paper, Stroke::new(1.0, p.outline), egui::StrokeKind::Outside);
                if let Some(pad) = here {
                    painter.rect_filled(pad.expand(5.0 * scale), 5.0 * scale, p.accent.gamma_multiply(0.22));
                }
                let hit = resp.hover_pos().and_then(|at| page.pads.iter().find(|(_, r)| spot(*r).expand(4.0 * scale).contains(at)));
                if let Some((t, r)) = hit {
                    painter.rect_stroke(spot(*r).expand(5.0 * scale), 5.0 * scale, Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
                    ui.set_cursor_icon(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        go = Some(*t);
                    }
                }
                page.show(painter, sheet.min, scale);
            }
        });
        if let Some(t) = go {
            self.stand.seek(f64::from(t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use music::{Layer, Note};

    fn choice(white: bool) -> Choice {
        Choice { white, layers: vec![(0, "Piano".into())], pad: Pad::Fifteen }
    }

    #[test]
    fn every_chord_gets_a_pad_in_order_and_on_the_paper() {
        let mut s = Sheet::default();
        s.layers[0].notes = (0..400u32).flat_map(|i| [Note::new(i * BEAT, (i % 15) as u8, 480), Note::new(i * BEAT + 20, ((i + 4) % 15) as u8, 480)]).collect();
        s.layers[0].settle();
        let pages = lay_out(&s, &choice(true));
        assert!(pages.len() > 2, "{}", pages.len());
        let ticks: Vec<u32> = pages.iter().flat_map(|p| p.pads.iter().map(|p| p.0)).collect();
        assert_eq!(ticks, (0..400).map(|i| i * BEAT).collect::<Vec<_>>());
        let paper = Rect::from_min_size(Pos2::ZERO, PAGE).shrink(MARGIN - 1.0);
        for p in &pages {
            assert!(p.pads.iter().all(|(_, r)| paper.contains_rect(*r)), "a pad runs off the page");
            assert!(p.pads.iter().enumerate().all(|(i, a)| p.pads[..i].iter().all(|b| !a.1.intersects(b.1))));
        }
        let struck = |p: &Page| p.marks.iter().filter(|m| matches!(m, Mark::Key { filled: true, r, .. } if *r == KEY)).count();
        assert_eq!(pages.iter().map(struck).sum::<usize>(), 800);
    }

    #[test]
    fn rests_are_dots_and_quick_notes_are_joined() {
        let mut s = Sheet { layers: vec![Layer::of("Piano")], ..Sheet::default() };
        s.layers[0].notes = [0, 480, 4 * 960].map(|t| Note::new(t, 2, 100)).into();
        let p = &lay_out(&s, &choice(false))[0];
        let dots = p.marks.iter().filter(|m| matches!(m, Mark::Key { r, filled: true, .. } if *r < 2.0)).count();
        let joined = p.marks.iter().filter(|m| matches!(m, Mark::Box { .. })).count();
        assert_eq!((dots, joined), (3, 1));
        assert_eq!(lay_out(&Sheet::default(), &choice(true)).len(), 1, "an empty sheet is a page with its title");
    }
}

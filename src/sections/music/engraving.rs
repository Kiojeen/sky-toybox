//! Engraved shapes put on the screen and into a picture, so that one looks like the other.

use crate::core::pixels::Canvas;
use egui::{Align2, Color32, FontId, Mesh, Pos2, Rect, Stroke, TextureHandle, TextureOptions, pos2, vec2};
use music::notation::glyph::Glyph;
use music::notation::layout::{Align, Item, Shape, tie_curves};
use music::notation::raster::{self, Outline};
use std::collections::HashMap;
use ui::theme::semibold;

/// Where the shapes of a system go: its origin in points and the points of a staff space.
#[derive(Clone, Copy)]
pub struct Frame {
    pub origin: Pos2,
    pub space: f32,
}

impl Frame {
    fn to(self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.space
    }
}

/// Symbols as textures, each made once for its size.
#[derive(Default)]
pub struct Symbols {
    made: HashMap<(usize, u32, u32), (TextureHandle, [i32; 2])>,
}

impl Symbols {
    fn get(&mut self, ctx: &egui::Context, glyph: &'static Glyph, sx: f32, sy: f32) -> &(TextureHandle, [i32; 2]) {
        // Sizes to a quarter of a pixel, so that a brace of any height does not fill the memory.
        let step = |v: f32| (v * 4.0).round().max(4.0) as u32;
        let key = (std::ptr::from_ref(glyph) as usize, step(sx), step(sy));
        if self.made.len() > 600 {
            self.made.clear();
        }
        self.made.entry(key).or_insert_with(|| {
            let m = raster::mask(glyph, key.1 as f32 / 4.0, key.2 as f32 / 4.0);
            let pixels = m.cover.iter().map(|&a| Color32::from_white_alpha(a)).collect();
            let image = egui::ColorImage::new([m.w, m.h], pixels);
            (ctx.load_texture("music symbol", image, TextureOptions::LINEAR), [m.left, m.top])
        })
    }
}

/// The size of letters for a size in staff spaces: letters of the interface font look smaller than
/// their nominal size.
const LETTERS: f32 = 1.12;

fn font(size: f32, bold: bool) -> FontId {
    FontId::new(size.max(1.0), if bold { semibold() } else { egui::FontFamily::Proportional })
}

fn anchor(align: Align) -> Align2 {
    match align {
        Align::Left => Align2::LEFT_TOP,
        Align::Centre => Align2::CENTER_TOP,
        Align::Right => Align2::RIGHT_TOP,
    }
}

/// Draws one shape. Lines and symbols are put on whole pixels, so that they stay sharp and stems
/// meet their heads.
pub fn paint(painter: &egui::Painter, symbols: &mut Symbols, frame: Frame, item: &Item, ink: Color32) {
    let ppp = painter.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    match &item.shape {
        Shape::Glyph { glyph, x, y, sx, sy } => {
            let at = frame.to(*x, *y);
            let (handle, [left, top]) = symbols.get(painter.ctx(), glyph, sx * frame.space * ppp, sy * frame.space * ppp);
            let size = handle.size_vec2() / ppp;
            let min = pos2(snap(at.x) + *left as f32 / ppp, snap(at.y) + *top as f32 / ppp);
            painter.image(handle.id(), Rect::from_min_size(min, size), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), ink);
        }
        Shape::Rect { x0, y0, x1, y1 } => {
            let (a, b) = (frame.to(*x0, *y0), frame.to(*x1, *y1));
            let one = 1.0 / ppp;
            let min = pos2(snap(a.x), snap(a.y));
            let max = pos2(min.x + snap(b.x - a.x).max(one), min.y + snap(b.y - a.y).max(one));
            painter.rect_filled(Rect::from_min_max(min, max), 0.0, ink);
        }
        Shape::Quad(points) => {
            painter.add(egui::Shape::convex_polygon(points.iter().map(|p| frame.to(p.0, p.1)).collect(), ink, Stroke::NONE));
        }
        Shape::Tie { x0, x1, y, up } => {
            let edges = tie_curves(*x0, *x1, *y, *up).map(|c| {
                let c = c.map(|p| frame.to(p.0, p.1));
                egui::epaint::CubicBezierShape::from_points_stroke(c, false, Color32::TRANSPARENT, Stroke::NONE).flatten(Some(0.2))
            });
            // The same number of points on both edges, to fill between them.
            let at = |e: &[Pos2], i: usize, n: usize| e[i * (e.len() - 1) / n];
            let n = edges[0].len().max(edges[1].len()) - 1;
            let mut mesh = Mesh::default();
            for i in 0..=n {
                mesh.colored_vertex(at(&edges[0], i, n), ink);
                mesh.colored_vertex(at(&edges[1], i, n), ink);
                if i > 0 {
                    let v = 2 * i as u32;
                    mesh.add_triangle(v - 2, v - 1, v);
                    mesh.add_triangle(v - 1, v + 1, v);
                }
            }
            painter.add(mesh);
            for e in edges {
                painter.add(egui::Shape::line(e, Stroke::new(0.7, ink)));
            }
        }
        Shape::Text { x, y, text, size, bold, align } => {
            let size = size * frame.space * LETTERS;
            let galley = painter.layout_no_wrap(text.clone(), font(size, *bold), ink);
            let at = frame.to(*x, *y);
            let rect = anchor(*align).anchor_size(pos2(at.x, at.y - size * 0.98), galley.size());
            painter.galley(rect.min, galley, ink);
        }
    }
}

/// Draws one shape into a picture with `space` pixels to a staff space.
pub fn stamp(ctx: &egui::Context, canvas: &mut Canvas, space: f32, item: &Item, ink: Color32) {
    match &item.shape {
        Shape::Glyph { glyph, x, y, sx, sy } => {
            let m = raster::mask(glyph, sx * space, sy * space);
            canvas.stamp((x * space).round() as i64 + i64::from(m.left), (y * space).round() as i64 + i64::from(m.top), m.w, &m.cover, ink);
        }
        Shape::Rect { x0, y0, x1, y1 } => {
            let left = (x0 * space).round();
            let top = (y0 * space).round();
            let w = ((x1 - x0) * space).round().max(1.0);
            let h = ((y1 - y0) * space).round().max(1.0);
            canvas.fill_rect(Rect::from_min_size(pos2(left, top), vec2(w, h)), ink);
        }
        Shape::Quad(points) => fill(canvas, ink, &points.map(|p| (p.0 * space, p.1 * space)), |o, p| {
            o.move_to(p[0].0, p[0].1);
            p[1..].iter().for_each(|p| o.line_to(p.0, p.1));
        }),
        Shape::Tie { x0, x1, y, up } => {
            let [a, b] = tie_curves(*x0, *x1, *y, *up);
            let p: Vec<(f32, f32)> = a.iter().chain(b.iter().rev()).map(|p| (p.0 * space, p.1 * space)).collect();
            fill(canvas, ink, &p, |o, p| {
                o.move_to(p[0].0, p[0].1);
                o.curve_to(p[1], p[2], p[3]);
                o.line_to(p[4].0, p[4].1);
                o.curve_to(p[5], p[6], p[7]);
            });
        }
        Shape::Text { x, y, text, size, bold, align } => {
            let ppp = ctx.pixels_per_point().max(0.1);
            let size = size * space * LETTERS;
            let galley = ctx.fonts_mut(|f| f.layout_no_wrap(text.clone(), font(size / ppp, *bold), Color32::PLACEHOLDER));
            let at = pos2(x * space, y * space - size * 0.98);
            let min = anchor(*align).anchor_size(at, galley.size() * ppp).min;
            canvas.draw_galley(ctx, min, &galley, ink);
        }
    }
}

/// Fills the outline that `draw` makes of `points`, which are pixels of the picture.
fn fill(canvas: &mut Canvas, ink: Color32, points: &[(f32, f32)], draw: impl Fn(&mut Outline, &[(f32, f32)])) {
    let left = points.iter().map(|p| p.0).fold(f32::MAX, f32::min).floor() - 1.0;
    let top = points.iter().map(|p| p.1).fold(f32::MAX, f32::min).floor() - 1.0;
    let w = (points.iter().map(|p| p.0).fold(f32::MIN, f32::max) - left).ceil().clamp(1.0, 4096.0) as usize + 1;
    let h = (points.iter().map(|p| p.1).fold(f32::MIN, f32::max) - top).ceil().clamp(1.0, 4096.0) as usize + 1;
    let moved: Vec<(f32, f32)> = points.iter().map(|p| (p.0 - left, p.1 - top)).collect();
    let mut o = Outline::default();
    draw(&mut o, &moved);
    canvas.stamp(left as i64, top as i64, w, &o.coverage(w, h), ink);
}

//! A score as shapes on systems and pages. Everything is in staff spaces, the distance between two
//! lines of a staff, with y downwards, so that the screen, a picture and a PDF draw the same.

mod spacing;
mod staff;

use super::Score;
use super::glyph::{self, Glyph};
use crate::sheet::BEAT;

/// Thickness of staff lines and barlines.
pub(super) const LINE: f32 = 0.11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A symbol with its origin at a place, a font's staff space being one of ours.
    Glyph { glyph: &'static Glyph, x: f32, y: f32, sx: f32, sy: f32 },
    Rect { x0: f32, y0: f32, x1: f32, y1: f32 },
    /// A convex shape: a beam.
    Quad([(f32, f32); 4]),
    /// A tie from one head to the next, bent up or down.
    Tie { x0: f32, x1: f32, y: f32, up: bool },
    /// Words with their baseline at `y`.
    Text { x: f32, y: f32, text: String, size: f32, bold: bool, align: Align },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub shape: Shape,
    /// For note heads: the ticks of the sheet in which the note sounds.
    pub when: Option<(u32, u32)>,
}

impl From<Shape> for Item {
    fn from(shape: Shape) -> Self {
        Self { shape, when: None }
    }
}

/// A rectangle that holds a shape: left, top, right, bottom. Words are guessed generously.
pub fn bounds(shape: &Shape) -> [f32; 4] {
    match *shape {
        Shape::Glyph { glyph, x, y, sx, sy } => {
            let [l, t, r, b] = glyph.bounds.map(|v| f32::from(v) / glyph::SPACE);
            [x + l * sx, y + t * sy, x + r * sx, y + b * sy]
        }
        Shape::Rect { x0, y0, x1, y1 } => [x0, y0, x1, y1],
        Shape::Quad(p) => p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]),
        Shape::Tie { x0, x1, y, up } => {
            let h = tie_height(x1 - x0);
            if up { [x0, y - h, x1, y] } else { [x0, y, x1, y + h] }
        }
        Shape::Text { x, y, ref text, size, align, .. } => {
            let w = text.chars().count() as f32 * size * 0.55;
            let l = match align {
                Align::Left => x,
                Align::Centre => x - w * 0.5,
                Align::Right => x - w,
            };
            [l, y - size * 0.8, l + w, y + size * 0.25]
        }
    }
}

fn tie_height(wide: f32) -> f32 {
    (0.35 + wide * 0.1).min(1.1)
}

/// The two edges of a tie, each a cubic curve: the outer one first.
pub fn tie_curves(x0: f32, x1: f32, y: f32, up: bool) -> [[(f32, f32); 4]; 2] {
    let h = tie_height(x1 - x0) * if up { -1.0 } else { 1.0 };
    let inset = (x1 - x0) * 0.22;
    // A cubic reaches three quarters of the way to its control points.
    let edge = |h: f32| [(x0, y), (x0 + inset, y + h * 4.0 / 3.0), (x1 - inset, y + h * 4.0 / 3.0), (x1, y)];
    [edge(h), edge(h - 0.2 * h.signum())]
}

/// A line of music: every staff over a run of bars.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    pub items: Vec<Item>,
    pub height: f32,
    /// What it takes to fit a bar that is wider than the page; 1 otherwise. Its items are then
    /// this much wider than the layout.
    pub scale: f32,
    /// The first and one past the last bar.
    pub bars: (usize, usize),
    /// Ticks and where on the system they are, both rising.
    pub anchors: Vec<(u32, f32)>,
    /// Top line of the first staff and bottom line of the last.
    pub top: f32,
    pub bottom: f32,
}

impl System {
    pub fn starts(&self) -> u32 {
        self.anchors.first().map_or(0, |a| a.0)
    }

    pub fn ends(&self) -> u32 {
        self.anchors.last().map_or(0, |a| a.0)
    }

    /// Where a tick of this system is.
    pub fn x(&self, tick: f64) -> Option<f32> {
        let i = self.anchors.partition_point(|a| f64::from(a.0) <= tick);
        let (a, x) = *self.anchors.get(i.checked_sub(1)?)?;
        let Some(&(b, next)) = self.anchors.get(i) else { return (tick <= f64::from(a)).then_some(x) };
        Some(x + (next - x) * ((tick - f64::from(a)) / f64::from((b - a).max(1))) as f32)
    }

    /// The tick of the column of notes that a click at `x` means: the one it is on or just after.
    pub fn tick(&self, x: f32) -> u32 {
        let all = &self.anchors[..self.anchors.len().saturating_sub(1)];
        all.iter().rev().find(|a| a.1 <= x + 0.8).or(all.first()).map_or(0, |a| a.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Engraved {
    pub width: f32,
    /// Title, names and tempo, above the first system.
    pub head: Vec<Item>,
    pub head_height: f32,
    pub systems: Vec<System>,
}

/// Engraves a score for a page or a window `width` staff spaces wide. `stopped` is asked between
/// the lines; none is made after it says so.
pub fn engrave(score: &Score, width: f32, stopped: &dyn Fn(f32) -> bool) -> Engraved {
    let width = width.max(24.0);
    let (head, head_height) = head(score, width);
    let bars = spacing::bars(score);
    let mut systems = Vec::new();
    let mut from = 0;
    while from < score.bars {
        if stopped(from as f32 / score.bars as f32) {
            break;
        }
        let first = from == 0;
        let header = staff::header_width(score, first);
        let room = (width - header).max(8.0);
        // As many bars as go in at a comfortable width, or a little tighter.
        let mut to = from + 1;
        let mut natural = bars[from].width(1.0);
        while to < score.bars && natural + bars[to].width(1.0) <= room * 1.08 {
            natural += bars[to].width(1.0);
            to += 1;
        }
        let run = &bars[from..to];
        let total = |s: f32| run.iter().map(|b| b.width(s)).sum::<f32>();
        // The stretch that fills the line.
        let (mut low, mut high) = (0.0f32, 12.0f32);
        for _ in 0..40 {
            let mid = (low + high) * 0.5;
            if total(mid) > room { high = mid } else { low = mid }
        }
        let mut stretch = low;
        // A short last line keeps its own spacing rather than being pulled wide.
        if to == score.bars && stretch > 1.35 {
            stretch = 1.1;
        }
        let used = total(stretch);
        let scale = if used > room + 0.01 { (width / (header + used)).min(1.0) } else { 1.0 };
        let widths: Vec<f32> = run.iter().map(|b| b.width(stretch)).collect();
        let mut system = staff::system(score, run, from, &widths, stretch, header);
        system.scale = scale;
        systems.push(system);
        from = to;
    }
    Engraved { width, head, head_height, systems }
}

fn head(score: &Score, width: f32) -> (Vec<Item>, f32) {
    let mut out: Vec<Item> = Vec::new();
    let text = |x: f32, y: f32, text: String, size: f32, bold: bool, align: Align| Item::from(Shape::Text { x, y, text, size, bold, align });
    let mut y = 3.2;
    // A long name is set smaller, so that it stays on the page.
    let size = (width / (score.title.chars().count().max(1) as f32 * 0.55)).clamp(1.6, 3.2);
    out.push(text(width * 0.5, y, score.title.clone(), size, true, Align::Centre));
    y += 1.2;
    if !score.credits.is_empty() {
        for line in wrap(&score.credits, width / (1.3 * 0.55)) {
            y += 1.8;
            out.push(text(width, y, line, 1.3, false, Align::Right));
        }
    }
    if let Some(legend) = &score.legend {
        for line in wrap(legend, width / (1.2 * 0.52)) {
            y += 1.7;
            out.push(text(0.0, y, line, 1.2, false, Align::Left));
        }
    }
    y += 3.4;
    out.push(Item::from(Shape::Glyph { glyph: &glyph::MET_QUARTER, x: 0.3, y, sx: 0.62, sy: 0.62 }));
    out.push(text(1.6, y + 0.1, format!("= {}", score.bpm.round()), 1.6, true, Align::Left));
    if score.cut {
        out.push(text(width, y, format!("Only the first {} bars are written", super::MOST_BARS), 1.2, false, Align::Right));
    }
    (out, y + 0.6)
}

fn wrap(text: &str, chars: f32) -> Vec<String> {
    let mut out = vec![String::new()];
    for word in text.split_whitespace() {
        let line = out.last_mut().filter(|l| l.is_empty() || (l.chars().count() + word.chars().count() + 1) as f32 <= chars);
        match line {
            Some(l) => {
                if !l.is_empty() {
                    l.push(' ');
                }
                l.push_str(word);
            }
            None => out.push(word.to_owned()),
        }
    }
    out
}

/// A page of a printed score.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub items: Vec<Item>,
}

/// An A4 page in staff spaces, with a staff about 7 mm high.
pub const PAGE: (f32, f32) = (120.0, 169.7);
pub const MARGIN: f32 = 8.0;

/// Engraves a score and shares its systems out over pages.
pub fn pages(score: &Score, stopped: &dyn Fn(f32) -> bool) -> Vec<Page> {
    let wide = PAGE.0 - 2.0 * MARGIN;
    let tall = PAGE.1 - 2.0 * MARGIN - 3.0;
    let engraved = engrave(score, wide, stopped);
    let mut pages = vec![Page::default()];
    let mut y = 0.0;
    let place = |page: &mut Page, items: &[Item], scale: f32, y: f32| {
        page.items.extend(items.iter().map(|i| moved(i, MARGIN, MARGIN + y, scale)));
    };
    place(&mut pages[0], &engraved.head, 1.0, 0.0);
    y += engraved.head_height;
    let mut systems_here = 0;
    for s in &engraved.systems {
        let h = s.height * s.scale;
        if y + h > tall && systems_here > 0 {
            pages.push(Page::default());
            y = 0.0;
            systems_here = 0;
        }
        // A system taller than the page is made to fit it.
        let scale = s.scale * ((tall - y) / h).min(1.0);
        place(pages.last_mut().expect("there is one"), &s.items, scale, y);
        y += s.height * scale + 1.5;
        systems_here += 1;
    }
    let count = pages.len();
    for (n, p) in pages.iter_mut().enumerate() {
        if count > 1 {
            p.items.push(Item::from(Shape::Text { x: PAGE.0 * 0.5, y: PAGE.1 - MARGIN * 0.5, text: format!("{} of {count}", n + 1), size: 1.2, bold: false, align: Align::Centre }));
        }
    }
    pages
}

/// An item scaled about the origin and then moved.
fn moved(item: &Item, dx: f32, dy: f32, k: f32) -> Item {
    let x_ = |x: f32| x * k + dx;
    let y_ = |y: f32| y * k + dy;
    let shape = match item.shape.clone() {
        Shape::Glyph { glyph, x, y, sx, sy } => Shape::Glyph { glyph, x: x_(x), y: y_(y), sx: sx * k, sy: sy * k },
        Shape::Rect { x0, y0, x1, y1 } => Shape::Rect { x0: x_(x0), y0: y_(y0), x1: x_(x1), y1: y_(y1) },
        Shape::Quad(p) => Shape::Quad(p.map(|p| (x_(p.0), y_(p.1)))),
        Shape::Tie { x0, x1, y, up } => Shape::Tie { x0: x_(x0), x1: x_(x1), y: y_(y), up },
        Shape::Text { x, y, text, size, bold, align } => Shape::Text { x: x_(x), y: y_(y), text, size: size * k, bold, align },
    };
    Item { shape, when: item.when }
}

/// Ticks in a bar of a score.
fn bar_ticks(score: &Score) -> u32 {
    BEAT * u32::from(score.beats.max(1))
}

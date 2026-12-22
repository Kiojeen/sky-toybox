//! A timeline's words drawn over the picture the way the game draws them: in its typeface, a
//! bubble over whoever speaks, lines at the foot of the screen, hints at the top, a realm's title
//! card in the middle, and text the level places itself where it says. `docs/timelines.md` says what
//! of this comes from the game and what is judged.

use super::plan::Caption;
use data::game::timeline::{Anchor, Look, Placed, Who};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use glam::Vec3;
use std::sync::Arc;
use ui::theme::game_type;

/// Seconds a letter takes to appear when words are typed out.
const TYPING: f32 = 0.05;
/// Ink of a bubble's words, and of the words it marks.
const BUBBLE_INK: Color32 = Color32::from_rgb(56, 56, 66);
const BUBBLE_MARK: Color32 = Color32::from_rgb(150, 104, 24);
/// The warm light the game marks words with on the picture (`<1>` to `<8>`, `<apcolor>`).
const MARK: Color32 = Color32::from_rgb(255, 224, 150);

/// How long words stay when the game leaves it to them: a bubble or a hint for as long as it takes
/// to read, a title card for its own time, and text placed for good until the timeline ends.
pub fn natural_secs(look: &Look, plain: &str, left: f32) -> f32 {
    match look {
        Look::Placed(_) => left.max(0.5),
        Look::Title => 7.0,
        _ => (2.0 + plain.chars().count() as f32 * 0.06).clamp(3.0, 10.0),
    }
}

#[derive(PartialEq)]
enum Slot<'a> {
    Bubble(Option<&'a Who>),
    Subtitle,
    Hint,
    Title,
}

fn slot(c: &Caption) -> Option<Slot<'_>> {
    match c.look {
        Look::Bubble { .. } => Some(Slot::Bubble(c.who.as_ref())),
        Look::Subtitle => Some(Slot::Subtitle),
        Look::Hint => Some(Slot::Hint),
        Look::Title => Some(Slot::Title),
        Look::Placed(_) => None,
    }
}

/// In time order, each line ended where the next in its place begins: one bubble a speaker, one
/// subtitle, one hint and one title at a time. Text the level places is left as it is.
pub fn settle(captions: &mut [Caption]) {
    captions.sort_by(|a, b| a.at.total_cmp(&b.at));
    for i in 0..captions.len() {
        let next = slot(&captions[i]).and_then(|s| captions[i + 1..].iter().find(|n| n.at > captions[i].at && slot(n).as_ref() == Some(&s)).map(|n| n.at));
        let c = &mut captions[i];
        if let Some(n) = next.filter(|n| *n < c.until) {
            c.until = n;
            c.fade_out = c.fade_out.min(0.25);
        }
    }
}

/// How much of a line shows at `t`, 0 to 1.
pub fn alpha(c: &Caption, t: f32) -> f32 {
    if t < c.at || t >= c.until {
        return 0.0;
    }
    let ramp = |u: f32, secs: f32| if secs > 1e-3 { (u / secs).clamp(0.0, 1.0) } else { 1.0 };
    let a = ramp(t - c.at, c.fade_in).min(ramp(c.until - t, c.fade_out));
    a * a * (3.0 - 2.0 * a)
}

/// Where things are on the screen while the words are drawn.
pub struct View<'a> {
    pub rect: Rect,
    /// A place of the level, in metres, on the screen; `None` behind the camera.
    pub place: &'a dyn Fn(Vec3) -> Option<Pos2>,
    /// Just over the head of someone, while they are there.
    pub head: &'a dyn Fn(&Who) -> Option<Pos2>,
}

pub fn paint(painter: &Painter, view: &View, captions: &[Caption], t: f32) {
    let painter = painter.with_clip_rect(view.rect);
    for c in captions {
        let a = alpha(c, t);
        if a > 0.0 {
            one(&painter, view, c, a, c.typed.then(|| ((t - c.at) / TYPING).max(0.0) as usize));
        }
    }
}

fn one(painter: &Painter, view: &View, c: &Caption, a: f32, shown: Option<usize>) {
    match &c.look {
        Look::Bubble { clamp } => match c.who.as_ref().and_then(|w| (view.head)(w)) {
            Some(at) if *clamp || view.rect.contains(at) => bubble(painter, view.rect, c, at, a, shown),
            // Off the screen, or no one stands in for the speaker: a line at the foot instead.
            _ if *clamp || c.who.is_none() => subtitle(painter, view.rect, c, a, shown),
            _ => {}
        },
        Look::Subtitle => subtitle(painter, view.rect, c, a, shown),
        Look::Hint => hint(painter, view.rect, c, a, shown),
        Look::Title => title(painter, view.rect, c, a),
        Look::Placed(p) => placed(painter, view, c, p, a, shown),
    }
}

/// A piece of the text: bold, marked, or plain.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    text: String,
    bold: bool,
    mark: bool,
}

/// The game's markup read into spans: `<b>` is bold; `<1>` to `<8>`, `<apcolor>` and `<warning>`
/// mark words; pictures (`<candle/>`) and placeholders (`{{1}}`) are left out.
fn spans(raw: &str) -> Vec<Span> {
    let raw = raw.replace("\\n", "\n");
    let mut out: Vec<Span> = Vec::new();
    let (mut bold, mut mark) = (0i32, 0i32);
    let mut text = String::new();
    let mut rest = raw.as_str();
    let flush = |text: &mut String, out: &mut Vec<Span>, bold: i32, mark: i32| {
        if !text.is_empty() {
            out.push(Span { text: std::mem::take(text), bold: bold > 0, mark: mark > 0 });
        }
    };
    while let Some(i) = rest.find(['<', '{']) {
        text.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(inner) = tail.strip_prefix("{{") {
            rest = inner.find("}}").map_or("", |e| &inner[e + 2..]);
            continue;
        }
        let close = tail.find('>').filter(|_| tail[1..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '/'));
        let Some(end) = close.filter(|_| tail.starts_with('<')) else {
            text.push_str(&tail[..1]);
            rest = &tail[1..];
            continue;
        };
        let tag = &tail[1..end];
        rest = &tail[end + 1..];
        if tag.ends_with('/') {
            continue;
        }
        let (closing, name) = tag.strip_prefix('/').map_or((false, tag), |n| (true, n));
        let name = name.split_whitespace().next().unwrap_or("");
        let step = if closing { -1 } else { 1 };
        flush(&mut text, &mut out, bold, mark);
        if name == "b" {
            bold = (bold + step).max(0);
        } else if name.chars().all(|c| c.is_ascii_digit()) || name == "apcolor" || name == "warning" {
            mark = (mark + step).max(0);
        }
    }
    text.push_str(rest);
    flush(&mut text, &mut out, bold, mark);
    out
}

/// The text laid out in the game's typeface, `size` points to the line, in `ink` with marked words
/// in `marked`, and only the first `shown` letters when it is being typed.
fn galley(painter: &Painter, raw: &str, size: f32, ink: Color32, marked: Color32, wrap: f32, align: Align, shown: Option<usize>) -> Arc<egui::Galley> {
    let mut job = LayoutJob { halign: align, ..Default::default() };
    job.wrap.max_width = wrap.max(40.0);
    let mut left = shown.unwrap_or(usize::MAX);
    for s in spans(raw.trim()) {
        if left == 0 {
            break;
        }
        let text: String = s.text.chars().take(left).collect();
        left = left.saturating_sub(text.chars().count());
        let format = TextFormat { font_id: FontId::new(size, game_type(s.bold)), color: if s.mark { marked } else { ink }, ..Default::default() };
        job.append(&text, 0.0, format);
    }
    painter.layout_job(job)
}

/// Draws a galley with its box at `min`, with a soft shadow under it when `shadow` is above 0.
fn put(painter: &Painter, g: &Arc<egui::Galley>, min: Pos2, size: f32, shadow: f32) {
    let at = min - g.rect.min.to_vec2();
    if shadow > 0.0 {
        let d = (size / 18.0).max(1.0);
        for (off, k) in [(vec2(d, d), 0.35), (vec2(d * 1.8, d * 1.8), 0.2), (vec2(0.0, d), 0.25)] {
            painter.galley_with_override_text_color(at + off, g.clone(), Color32::from_black_alpha((255.0 * k * shadow) as u8));
        }
    }
    painter.galley(at, g.clone(), Color32::WHITE);
}

fn fade(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

/// Keeps a box of `size` with its top left at `min` inside `rect`, `margin` from its edges.
fn inside(rect: Rect, min: Pos2, size: egui::Vec2, margin: f32) -> Pos2 {
    let r = rect.shrink(margin);
    pos2(min.x.clamp(r.left(), (r.right() - size.x).max(r.left())), min.y.clamp(r.top(), (r.bottom() - size.y).max(r.top())))
}

/// A white bubble over the speaker with its tail pointing down to them, as the game draws a chat.
fn bubble(painter: &Painter, rect: Rect, c: &Caption, head: Pos2, a: f32, shown: Option<usize>) {
    let h = rect.height();
    let size = (h * 0.03).clamp(11.0, 34.0);
    let text = galley(painter, &c.text, size, fade(BUBBLE_INK, a), fade(BUBBLE_MARK, a), rect.width() * 0.32, Align::Center, shown);
    let name = c.speaker.as_ref().map(|n| galley(painter, n, size * 0.8, fade(BUBBLE_MARK, a), fade(BUBBLE_MARK, a), rect.width() * 0.32, Align::Center, None));
    let pad = vec2(size * 0.75, size * 0.45);
    let name_h = name.as_ref().map_or(0.0, |g| g.rect.height() + size * 0.15);
    let inner = vec2(text.rect.width().max(name.as_ref().map_or(0.0, |g| g.rect.width())), text.rect.height() + name_h);
    let boxed = inner + pad * 2.0;
    let tail = size * 0.5;
    let want = pos2(head.x - boxed.x * 0.5, head.y - tail - boxed.y);
    let min = inside(rect, want, boxed, size * 0.5);
    let body = Rect::from_min_size(min, boxed);
    let round = (size * 0.9).min(boxed.y * 0.5);
    // A soft shade first, then the bubble and its tail.
    for (grow, k) in [(size * 0.18, 0.06), (size * 0.08, 0.08)] {
        painter.rect_filled(body.expand(grow).translate(vec2(0.0, size * 0.08)), round + grow, Color32::from_black_alpha((255.0 * k * a) as u8));
    }
    let fill = Color32::from_white_alpha((255.0 * 0.95 * a) as u8);
    painter.rect_filled(body, round, fill);
    let tip_x = head.x.clamp(body.left() + round + tail, body.right() - round - tail);
    let tip = pos2(head.x.clamp(rect.left(), rect.right()), (body.bottom() + tail).min(head.y.max(body.bottom() + tail * 0.4)));
    let tri = vec![pos2(tip_x - tail * 0.7, body.bottom() - 1.0), pos2(tip_x + tail * 0.7, body.bottom() - 1.0), pos2(tip.x.clamp(tip_x - tail, tip_x + tail), tip.y)];
    painter.add(Shape::convex_polygon(tri, fill, Stroke::NONE));
    let mut y = body.top() + pad.y;
    if let Some(n) = &name {
        put(painter, n, pos2(body.center().x - n.rect.width() * 0.5, y), size, 0.0);
        y += name_h;
    }
    put(painter, &text, pos2(body.center().x - text.rect.width() * 0.5, y), size, 0.0);
}

/// A line at the foot of the screen, white with a shadow.
fn subtitle(painter: &Painter, rect: Rect, c: &Caption, a: f32, shown: Option<usize>) {
    let h = rect.height();
    let size = (h * 0.034).clamp(12.0, 38.0);
    let words = match (&c.speaker, &c.look) {
        // Words meant for a bubble shown here name whoever says them.
        (Some(n), _) => format!("<b>{n}</b>\n{}", c.text),
        _ => c.text.clone(),
    };
    let g = galley(painter, &words, size, fade(Color32::WHITE, a), fade(MARK, a), rect.width() * 0.7, Align::Center, shown);
    let min = pos2(rect.center().x - g.rect.width() * 0.5, rect.bottom() - h * 0.1 - g.rect.height());
    put(painter, &g, inside(rect, min, g.rect.size(), size * 0.5), size, a);
}

/// A hint at the top of the screen, on a soft dark ground.
fn hint(painter: &Painter, rect: Rect, c: &Caption, a: f32, shown: Option<usize>) {
    let h = rect.height();
    let size = (h * 0.032).clamp(12.0, 36.0);
    let g = galley(painter, &c.text, size, fade(Color32::WHITE, a), fade(MARK, a), rect.width() * 0.6, Align::Center, shown);
    let pad = vec2(size * 1.1, size * 0.55);
    let min = pos2(rect.center().x - g.rect.width() * 0.5, rect.top() + h * 0.07);
    let ground = Rect::from_min_size(min - pad, g.rect.size() + pad * 2.0);
    for (grow, k) in [(size * 0.5, 0.12), (size * 0.25, 0.14), (0.0, 0.2)] {
        let r = ground.expand(grow);
        painter.rect_filled(r, r.height() * 0.5, Color32::from_black_alpha((255.0 * k * a) as u8));
    }
    put(painter, &g, min, size, a * 0.6);
}

/// A realm's title card: its name large in the middle, the line under it smaller.
fn title(painter: &Painter, rect: Rect, c: &Caption, a: f32) {
    let h = rect.height();
    let (big, small) = ((h * 0.07).clamp(18.0, 80.0), (h * 0.032).clamp(11.0, 36.0));
    let main = galley(painter, &c.text, big, fade(Color32::WHITE, a), fade(MARK, a), rect.width() * 0.8, Align::Center, None);
    let second = c.second.as_ref().map(|s| galley(painter, s, small, fade(Color32::WHITE, a), fade(MARK, a), rect.width() * 0.7, Align::Center, None));
    let gap = small * 0.6;
    let total = main.rect.height() + second.as_ref().map_or(0.0, |g| gap + g.rect.height());
    let mut y = rect.top() + h * 0.42 - total * 0.5;
    put(painter, &main, pos2(rect.center().x - main.rect.width() * 0.5, y), big, a);
    y += main.rect.height() + gap;
    if let Some(g) = second {
        put(painter, &g, pos2(rect.center().x - g.rect.width() * 0.5, y), small, a);
    }
}

/// Text where the level puts it, on the screen or over a place in the level.
fn placed(painter: &Painter, view: &View, c: &Caption, p: &Placed, a: f32, shown: Option<usize>) {
    let rect = view.rect;
    let at = match p.at {
        Anchor::Screen([x, y]) => pos2(rect.center().x + x * rect.width() * 0.5, rect.center().y - y * rect.height() * 0.5),
        Anchor::Level(v) => match (view.place)(v) {
            Some(at) if rect.expand(rect.width() * 0.1).contains(at) => at,
            _ => return,
        },
    };
    let size = (p.size * rect.height()).clamp(9.0, 120.0);
    let [r, g, b, o] = p.colour;
    let ink = Color32::from(egui::Rgba::from_rgba_unmultiplied(r, g, b, (o * a).clamp(0.0, 1.0)));
    let align = match p.align[0] {
        -1 => Align::Min,
        1 => Align::Max,
        _ => Align::Center,
    };
    let text = galley(painter, &c.text, size, ink, fade(MARK, a * o), rect.width() * p.wrap, align, shown);
    let s = text.rect.size();
    let x = match p.align[0] {
        -1 => at.x,
        1 => at.x - s.x,
        _ => at.x - s.x * 0.5,
    };
    let y = match p.align[1] {
        -1 => at.y - s.y,
        1 => at.y,
        _ => at.y - s.y * 0.5,
    };
    let min = inside(rect, pos2(x, y), s, size * 0.6);
    if p.ground {
        let pad = vec2(size * 0.9, size * 0.45);
        let r = Rect::from_min_size(min - pad, s + pad * 2.0);
        painter.rect_filled(r, size * 0.6, Color32::from_black_alpha((255.0 * 0.4 * a) as u8));
        painter.rect_stroke(r, size * 0.6, Stroke::new(size * 0.3, Color32::from_black_alpha((255.0 * 0.12 * a) as u8)), StrokeKind::Outside);
    }
    put(painter, &text, min, size, if p.shadow { a } else { 0.0 });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, at: f32, until: f32, look: Look, who: Option<Who>) -> Caption {
        Caption { at, until, fade_in: 0.5, fade_out: 0.5, text: text.into(), second: None, speaker: None, who, look, typed: false }
    }

    #[test]
    fn markup_becomes_bold_and_marked_words() {
        let s = spans("Hone your skill with their <b>device</b> and meet new <1>spirits</1> <candle/>{{1}}.");
        let parts: Vec<(&str, bool, bool)> = s.iter().map(|s| (s.text.as_str(), s.bold, s.mark)).collect();
        assert_eq!(parts, [("Hone your skill with their ", false, false), ("device", true, false), (" and meet new ", false, false), ("spirits", false, true), (" .", false, false)]);
        assert_eq!(spans("a < b")[0].text, "a < b", "a lone sign is kept");
    }

    #[test]
    fn a_newer_line_takes_the_place_of_the_one_before() {
        let spirit = Who::Npc { node: 3, def: String::new() };
        let mut all = vec![
            line("one", 0.0, 6.0, Look::Bubble { clamp: false }, Some(spirit.clone())),
            line("hint", 1.0, 10.0, Look::Hint, None),
            line("two", 2.0, 8.0, Look::Bubble { clamp: false }, Some(spirit)),
            line("another speaks", 3.0, 8.0, Look::Bubble { clamp: false }, Some(Who::Player)),
        ];
        settle(&mut all);
        let ends: Vec<f32> = all.iter().map(|c| c.until).collect();
        assert_eq!(ends, [2.0, 10.0, 8.0, 8.0]);
        assert_eq!(alpha(&all[0], 1.0), 1.0);
        assert!(alpha(&all[0], 1.9) < 1.0 && alpha(&all[0], 2.0) == 0.0);
        assert!(alpha(&all[1], 1.25) > 0.0 && alpha(&all[1], 1.25) < 1.0, "it comes in over its fade");
    }
}

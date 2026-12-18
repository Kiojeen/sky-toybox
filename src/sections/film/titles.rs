//! Titles and captions over the picture. The view and the exported file lay them out with the
//! same code, so a title breaks and sits the same in both.

use crate::core::pixels::Canvas;
use egui::text::LayoutJob;
use egui::{Align, Color32, FontId, Galley, Pos2, Rect, Vec2, pos2, vec2};
use film::{Film, Title, TitlePlace, TitleStyle};
use std::sync::Arc;

const BAND: f32 = 0.5;

/// A title laid out in a frame, in points from the frame's top left.
struct Laid {
    lines: Vec<(Pos2, Arc<Galley>)>,
    /// The dark strip behind a caption.
    band: Option<Rect>,
    color: Color32,
    /// How far the shadow falls.
    drop: f32,
    alpha: f32,
    style: TitleStyle,
}

fn lay(ctx: &egui::Context, t: &Title, at: f32, w: f32, h: f32) -> Option<Laid> {
    let alpha = t.alpha_at(at);
    if alpha <= 0.0 || (t.text.trim().is_empty() && t.under.trim().is_empty()) {
        return None;
    }
    let size = (t.size.clamp(0.015, 0.4) * w.min(h)).max(4.0);
    let left = t.place == TitlePlace::LowerThird;
    let line = |text: &str, font: FontId| {
        let mut job = LayoutJob::simple(text.trim().to_owned(), font, Color32::PLACEHOLDER, w * 0.86);
        job.halign = if left { Align::LEFT } else { Align::Center };
        ctx.fonts_mut(|f| f.layout_job(job))
    };
    let mut parts = Vec::new();
    if !t.text.trim().is_empty() {
        parts.push(line(&t.text, FontId::new(size, ui::theme::semibold())));
    }
    if !t.under.trim().is_empty() {
        parts.push(line(&t.under, FontId::proportional(size * 0.48)));
    }
    let gap = size * 0.12;
    let tall: f32 = parts.iter().map(|g| g.size().y).sum::<f32>() + gap * (parts.len() - 1) as f32;
    let wide = parts.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let top = match t.place {
        TitlePlace::Centre => (h - tall) * 0.5,
        TitlePlace::LowerThird => h * 0.86 - tall,
        TitlePlace::Caption => h * 0.94 - tall,
        TitlePlace::Top => h * 0.08,
    };
    let x = if left { w * 0.07 } else { w * 0.5 };
    let band = match (t.style, t.place) {
        (TitleStyle::Band, _) => Some(Rect::from_center_size(pos2(w * 0.5, top + tall * 0.5), vec2(w, tall + size * 0.7))),
        // A caption has always sat on a band of its own.
        (TitleStyle::Shadow, TitlePlace::Caption) => Some(Rect::from_center_size(pos2(w * 0.5, top + tall * 0.5), vec2(wide + size * 1.1, tall + size * 0.45))),
        _ => None,
    };
    let mut y = top;
    let lines = parts
        .into_iter()
        .map(|g| {
            let at = pos2(x, y);
            y += g.size().y + gap;
            (at, g)
        })
        .collect();
    let [r, g, b] = t.color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Some(Laid { lines, band, color: Color32::from_rgb(r, g, b), drop: size * 0.035, alpha, style: t.style })
}

/// The shadow: where it falls, in drops, and how dark it is.
const SHADOW: [(f32, f32, f32); 3] = [(0.0, 1.0, 0.45), (0.6, 1.6, 0.2), (-0.6, 1.6, 0.2)];

/// What is drawn under the letters: offsets in drops, the colour and how strong (0 to 1).
fn under(l: &Laid) -> Vec<(Vec2, Color32, f32)> {
    let ring = |n: usize, r: f32, color: Color32, a: f32| {
        (0..n).map(move |i| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            (vec2(t.cos(), t.sin()) * r, color, a)
        })
    };
    // A band is its own backing.
    if l.band.is_some() {
        return Vec::new();
    }
    match l.style {
        TitleStyle::Shadow => SHADOW.iter().map(|&(x, y, dark)| (vec2(x, y), Color32::BLACK, dark)).collect(),
        TitleStyle::Plain | TitleStyle::Band => Vec::new(),
        TitleStyle::Outline => ring(12, 0.9, Color32::BLACK, 0.8).chain(ring(12, 0.5, Color32::BLACK, 0.8)).collect(),
        TitleStyle::Glow => ring(10, 3.2, l.color, 0.07).chain(ring(10, 1.9, l.color, 0.12)).chain(ring(8, 0.9, l.color, 0.18)).collect(),
    }
}

/// Paints the titles showing at `at` over the picture in `frame`.
pub fn paint(ui: &egui::Ui, frame: Rect, film: &Film, at: f32) {
    let p = ui.painter().with_clip_rect(frame.intersect(ui.clip_rect()));
    for l in film.titles.iter().filter_map(|t| lay(ui.ctx(), t, at, frame.width(), frame.height())) {
        if let Some(b) = l.band {
            p.rect_filled(b.translate(frame.min.to_vec2()), 2.0, Color32::BLACK.gamma_multiply(BAND * l.alpha));
        }
        let halo = under(&l);
        for (pos, g) in l.lines {
            let pos = frame.min + pos.to_vec2();
            for (by, color, strength) in &halo {
                p.galley(pos + *by * l.drop, Arc::clone(&g), color.gamma_multiply(strength * l.alpha));
            }
            p.galley(pos, g, l.color.gamma_multiply(l.alpha));
        }
    }
}

/// Draws them into an exported frame.
pub fn burn(ctx: &egui::Context, film: &Film, at: f32, w: u32, h: u32, px: Vec<u8>) -> Vec<u8> {
    if film.titles.iter().all(|t| t.alpha_at(at) <= 0.0) {
        return px;
    }
    let k = ctx.pixels_per_point().max(0.1);
    let mut c = Canvas::over(w, h, px);
    for l in film.titles.iter().filter_map(|t| lay(ctx, t, at, w as f32 / k, h as f32 / k)) {
        let dark = |a: f32| Color32::from_rgba_unmultiplied(0, 0, 0, (a * l.alpha * 255.0).round() as u8);
        if let Some(b) = l.band {
            c.fill_rect(b * k, dark(BAND));
        }
        let halo = under(&l);
        for (pos, g) in &l.lines {
            let pos = (pos.to_vec2() * k).to_pos2();
            for (by, color, strength) in &halo {
                let [r, gr, b, _] = color.to_array();
                c.draw_galley(ctx, pos + *by * l.drop * k, g, Color32::from_rgba_unmultiplied(r, gr, b, (strength * l.alpha * 255.0).round() as u8));
            }
            let [r, gr, b, _] = l.color.to_array();
            c.draw_galley(ctx, pos, g, Color32::from_rgba_unmultiplied(r, gr, b, (l.alpha * 255.0).round() as u8));
        }
    }
    c.px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_sit_inside_the_frame_and_fade() {
        let ctx = egui::Context::default();
        ui::theme::install_fonts(&ctx);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        for (w, h) in [(1920.0, 1080.0), (1080.0, 1920.0), (640.0, 268.0)] {
            for place in TitlePlace::ALL {
                let t = Title { place, text: "A rather long title for a narrow frame".into(), under: "and a line below".into(), ..Title::new(1, 1.0) };
                assert!(lay(&ctx, &t, 0.5, w, h).is_none());
                let l = lay(&ctx, &t, 2.5, w, h).unwrap();
                let all = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
                for (p, g) in &l.lines {
                    assert!(all.contains_rect(g.rect.translate(p.to_vec2())), "{place:?} {w}x{h}: {:?}", g.rect.translate(p.to_vec2()));
                }
            }
        }
        let film = Film { titles: vec![Title::new(1, 0.0)], ..Film::default() };
        let blank = vec![40u8; 320 * 180 * 4];
        let lit = burn(&ctx, &film, 1.5, 320, 180, blank.clone());
        assert!(lit.chunks(4).any(|p| p[0] > 200) && lit.chunks(4).any(|p| p[0] < 30));
        assert_eq!(burn(&ctx, &film, 9.0, 320, 180, blank.clone()), blank);
    }
}

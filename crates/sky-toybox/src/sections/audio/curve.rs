//! The equaliser and the filter drawn as what they do to each pitch, with handles to pull.

use egui::{Align2, CursorIcon, Rect, Sense, Shape, Stroke, pos2, vec2};
use sky_audio::dsp::filters::{Coefs, Shape as Kind};
use sky_audio::dsp::settings::{Band, Eq, Filter, FilterKind};
use sky_ui::palette;
use sky_ui::theme::Type;

const LOW: f32 = 20.0;
const HIGH: f32 = 20_000.0;
/// The rate the curve is worked out for.
const RATE: f32 = 48_000.0;
const HEIGHT: f32 = 116.0;
/// Decibels above and below the middle.
const REACH: f32 = 20.0;

struct Plot {
    rect: Rect,
    /// Decibels at the top and bottom.
    top: f32,
    bottom: f32,
}

impl Plot {
    fn x(&self, hz: f32) -> f32 {
        self.rect.left() + (hz / LOW).ln() / (HIGH / LOW).ln() * self.rect.width()
    }

    fn hz(&self, x: f32) -> f32 {
        LOW * (HIGH / LOW).powf(((x - self.rect.left()) / self.rect.width()).clamp(0.0, 1.0))
    }

    fn y(&self, db: f32) -> f32 {
        egui::remap(db, self.bottom..=self.top, self.rect.bottom()..=self.rect.top())
    }

    fn db(&self, y: f32) -> f32 {
        egui::remap_clamp(y, self.rect.top()..=self.rect.bottom(), self.top..=self.bottom)
    }

    /// Background, grid, and the curve of `gain` (a factor by frequency).
    fn draw(&self, ui: &egui::Ui, on: bool, gain: impl Fn(f32) -> f32) {
        let p = palette();
        let paint = ui.painter_at(self.rect);
        paint.rect_filled(self.rect, 3.0, p.inset);
        for (hz, name) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
            paint.vline(self.x(hz), self.rect.y_range(), Stroke::new(1.0, p.hairline.gamma_multiply(0.7)));
            paint.text(pos2(self.x(hz) + 3.0, self.rect.bottom() - 3.0), Align2::LEFT_BOTTOM, name, Type::Caption.font(), p.text_weak.gamma_multiply(0.8));
        }
        paint.hline(self.rect.x_range(), self.y(0.0), Stroke::new(1.0, p.hairline));
        let points: Vec<_> = (0..=self.rect.width() as usize / 2)
            .map(|i| {
                let x = self.rect.left() + i as f32 * 2.0;
                pos2(x, self.y(20.0 * gain(self.hz(x)).max(1e-6).log10()).clamp(self.rect.top() - 2.0, self.rect.bottom() + 2.0))
            })
            .collect();
        let zero = self.y(0.0);
        let ink = if on { p.accent } else { p.text_weak };
        let mut fill = egui::Mesh::default();
        for w in points.windows(2) {
            let (lo, hi) = (w[0].y.min(zero), w[0].y.max(zero));
            if hi - lo > 0.5 {
                fill.add_colored_rect(Rect::from_min_max(pos2(w[0].x, lo), pos2(w[1].x, hi)), ink.gamma_multiply(0.16));
            }
        }
        paint.add(Shape::mesh(fill));
        paint.add(Shape::line(points, Stroke::new(1.5, ink)));
    }

    /// A handle to drag. Returns where it was dragged to, as frequency and decibels.
    fn handle(&self, ui: &egui::Ui, name: &str, hz: f32, db: f32) -> (egui::Response, Option<(f32, f32)>) {
        let p = palette();
        let at = pos2(self.x(hz), self.y(db).clamp(self.rect.top() + 5.0, self.rect.bottom() - 5.0));
        let r = ui.interact(Rect::from_center_size(at, vec2(18.0, 18.0)), ui.scope_id().with(("handle", name)), Sense::click_and_drag());
        let hot = r.hovered() || r.dragged();
        ui.painter().circle(at, if hot { 5.5 } else { 4.5 }, if hot { p.text } else { p.region }, Stroke::new(1.5, if hot { p.text } else { p.accent }));
        if hot {
            ui.set_cursor_icon(if r.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab });
        }
        let to = r.interact_pointer_pos().filter(|_| r.dragged()).map(|m| (self.hz(m.x), self.db(m.y)));
        (r, to)
    }
}

fn place(ui: &mut egui::Ui, top: f32, bottom: f32, height: f32) -> Plot {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    Plot { rect, top, bottom }
}

fn hertz(hz: f32) -> String {
    if hz >= 1000.0 { format!("{:.1} kHz", hz / 1000.0) } else { format!("{hz:.0} Hz") }
}

pub const BANDS: [(&str, std::ops::RangeInclusive<f32>); 5] =
    [("Low", 30.0..=500.0), ("Low mid", 100.0..=12_000.0), ("Mid", 100.0..=12_000.0), ("High mid", 100.0..=12_000.0), ("High", 2000.0..=16_000.0)];

pub fn band(eq: &mut Eq, i: usize) -> &mut Band {
    match i {
        0 => &mut eq.low,
        1..=3 => &mut eq.mids[i - 1],
        _ => &mut eq.high,
    }
}

/// Drag a point sideways for its pitch and up for its gain, scroll over it for its width.
pub fn equaliser(ui: &mut egui::Ui, eq: &mut Eq) {
    let plot = place(ui, REACH, -REACH, HEIGHT);
    let kinds = [Kind::LowShelf, Kind::Peak, Kind::Peak, Kind::Peak, Kind::HighShelf];
    let coefs: Vec<Coefs> = kinds.iter().enumerate().map(|(i, k)| {
        let b = *band(eq, i);
        Coefs::new(*k, RATE, b.freq, b.q, b.gain_db)
    }).collect();
    plot.draw(ui, eq.on, |hz| coefs.iter().map(|c| c.magnitude(RATE, hz)).product());
    for (i, (name, range)) in BANDS.iter().enumerate() {
        let b = band(eq, i);
        let (r, to) = plot.handle(ui, name, b.freq, b.gain_db);
        if let Some((hz, db)) = to {
            b.freq = hz.clamp(*range.start(), *range.end());
            // Easy to put back on the line.
            b.gain_db = if db.abs() < 0.6 { 0.0 } else { (db.clamp(-18.0, 18.0) * 10.0).round() / 10.0 };
            eq.on = true;
        }
        let b = band(eq, i);
        if r.double_clicked() {
            b.gain_db = 0.0;
        }
        if r.hovered() {
            // The wheel belongs to the point, not to the panel under it.
            let turn = ui.ctx().input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if turn != 0.0 {
                b.q = (b.q * 1.01f32.powf(turn)).clamp(0.2, 8.0);
            }
        }
        let text = format!("{name}: {}, {:+.1} dB, width {:.2}\nDrag to move, scroll for the width, double-click for 0 dB", hertz(b.freq), b.gain_db, b.q);
        r.on_hover_text(text);
    }
}

/// Drag the point sideways for the cutoff and up for the resonance.
pub fn filter(ui: &mut egui::Ui, f: &mut Filter) {
    let plot = place(ui, 24.0, -36.0, 84.0);
    let kind = match f.kind {
        FilterKind::LowPass => Kind::LowPass,
        FilterKind::HighPass => Kind::HighPass,
        FilterKind::BandPass => Kind::BandPass,
    };
    let one = Coefs::new(kind, RATE, f.cutoff, f.resonance, 0.0);
    let two = Coefs::new(kind, RATE, f.cutoff, 0.707, 0.0);
    plot.draw(ui, f.on, |hz| one.magnitude(RATE, hz) * if f.steep { two.magnitude(RATE, hz) } else { 1.0 });
    // At the cutoff the gain is the resonance itself.
    let (r, to) = plot.handle(ui, "Cutoff", f.cutoff, 20.0 * f.resonance.max(0.01).log10());
    if let Some((hz, db)) = to {
        f.cutoff = hz;
        f.resonance = 10f32.powf(db / 20.0).clamp(0.5, 12.0);
        f.on = true;
    }
    r.on_hover_text(format!("{}, resonance {:.1}\nDrag to move", hertz(f.cutoff), f.resonance));
}

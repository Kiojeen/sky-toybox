//! What is heard right now: the spectrum, and how loud each side is.

use super::deck::Deck;
use egui::{Align2, Color32, Rect, Stroke, pos2, vec2};
use sky_audio::Player;
use sky_audio::dsp::analysis::{hann, magnitude_spectrum};
use sky_audio::mix::RATE;
use sky_audio::player::SCOPE_LEN;
use sky_ui::palette;
use sky_ui::theme::Type;

pub const HEIGHT: f32 = 92.0;
const BANDS: usize = 96;
const WINDOW: usize = 4096;
/// Lowest frequency shown, as in the spectrogram.
const LOW: f32 = 30.0;
/// The quietest level shown.
const FLOOR_DB: f32 = -72.0;

pub struct Levels {
    window: Vec<f32>,
    buf: Vec<f32>,
    bands: Vec<f32>,
    held: Vec<f32>,
    /// Level of each side in dB, falling slowly, and the highest of the last moment.
    sides: [f32; 2],
    tops: [f32; 2],
    /// What the still spectrum was taken from.
    still: Option<(u64, usize)>,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            window: hann(WINDOW),
            buf: vec![0.0; WINDOW],
            bands: vec![0.0; BANDS],
            held: vec![0.0; BANDS],
            sides: [FLOOR_DB; 2],
            tops: [FLOOR_DB; 2],
            still: None,
        }
    }
}

impl Levels {
    pub fn show(&mut self, ui: &egui::Ui, rect: Rect, deck: &Deck, player: &Player, dt: f32) {
        let p = palette();
        let Some(o) = &deck.open else { return };
        let playing = player.sound.is_playing();
        let rate = if playing { RATE as f32 } else { o.sound.pcm.sample_rate.max(8000) as f32 };
        // The scope runs at the speed of the mix. Standing still, the sound at the playhead is shown.
        let top = f32::max(o.sound.pcm.sample_rate.max(8000) as f32, 16_000.0) / 2.0;
        let fresh = if playing {
            const { assert!(WINDOW <= SCOPE_LEN) };
            player.scope().snapshot(&mut self.buf);
            self.still = None;
            true
        } else {
            let at = player.sound.position().max(0.0) as usize;
            let new = self.still != Some((deck.serial, at));
            if new {
                self.still = Some((deck.serial, at));
                let (ch, n) = (usize::from(o.sound.pcm.channels.max(1)), o.sound.pcm.frames());
                let from = at.saturating_sub(WINDOW / 2);
                for (k, b) in self.buf.iter_mut().enumerate() {
                    let f = from + k;
                    *b = if f < n { o.sound.pcm.samples[f * ch..f * ch + ch.min(2)].iter().sum::<f32>() / ch.min(2) as f32 } else { 0.0 };
                }
            }
            new
        };
        if fresh {
            self.measure(rate, top, playing, dt);
        }
        let peaks = player.take_peaks();
        for (c, v) in peaks.into_iter().enumerate() {
            let db = if playing { 20.0 * v.max(1e-5).log10() } else { FLOOR_DB };
            self.sides[c] = db.max(self.sides[c] - 40.0 * dt).max(FLOOR_DB);
            self.tops[c] = db.max(self.tops[c] - 10.0 * dt).max(self.sides[c]);
        }
        // Let the meters fall to the bottom after the end, then rest.
        if !playing && self.sides.iter().chain(&self.tops).any(|s| *s > FLOOR_DB) {
            ui.ctx().request_repaint();
        }
        self.draw(ui, rect, top, p, playing);
    }

    fn measure(&mut self, rate: f32, top: f32, playing: bool, dt: f32) {
        let spec = magnitude_spectrum(&self.buf, &self.window);
        let hz = rate / WINDOW as f32;
        let edge = |b: usize| LOW * (top / LOW).powf(b as f32 / BANDS as f32);
        for b in 0..BANDS {
            let (f0, f1) = (edge(b) / hz, edge(b + 1) / hz);
            // Low bands are narrower than a bin: blend the two around it instead of stepping.
            let m = if f1 - f0 < 1.0 {
                let k = (f0 + f1) * 0.5;
                let i = (k as usize).min(spec.len() - 2);
                spec[i] + (spec[i + 1] - spec[i]) * (k - i as f32).clamp(0.0, 1.0)
            } else {
                let a = (f0 as usize).min(spec.len() - 1);
                spec[a..(f1.ceil() as usize).clamp(a + 1, spec.len())].iter().copied().fold(0.0, f32::max)
            };
            let v = (1.0 - 20.0 * m.max(1e-6).log10() / FLOOR_DB).clamp(0.0, 1.0);
            let fall = (-dt * 9.0).exp();
            self.bands[b] = if playing { v.max(self.bands[b] * fall + v * (1.0 - fall)) } else { v };
            self.held[b] = if playing { self.bands[b].max(self.held[b] - dt * 0.35) } else { v };
        }
    }

    fn draw(&self, ui: &egui::Ui, rect: Rect, top: f32, p: sky_ui::Palette, playing: bool) {
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 0.0, p.inset);
        let scale = 18.0;
        let meters = 46.0;
        let bars = Rect::from_min_max(rect.min + vec2(0.0, 8.0), pos2(rect.right() - meters - 14.0, rect.bottom() - scale));
        for (hz, name) in [(50.0f32, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (5000.0, "5k"), (10_000.0, "10k")] {
            if hz < top * 0.9 {
                let x = bars.left() + (hz / LOW).ln() / (top / LOW).ln() * bars.width();
                paint.vline(x, bars.y_range(), Stroke::new(1.0, p.hairline.gamma_multiply(0.6)));
                paint.text(pos2(x, rect.bottom() - 4.0), Align2::CENTER_BOTTOM, name, Type::Caption.font(), p.text_weak);
            }
        }
        // One filled shape with the held peaks as a thin line above it.
        let x = |b: f32| bars.left() + b / BANDS as f32 * bars.width();
        let y = |v: f32| bars.bottom() - v * bars.height();
        let mut mesh = egui::Mesh::default();
        let body = p.accent.gamma_multiply(if playing { 0.75 } else { 0.45 });
        for b in 0..BANDS {
            if self.bands[b] > 0.002 {
                mesh.add_colored_rect(Rect::from_min_max(pos2(x(b as f32) + 0.5, y(self.bands[b])), pos2(x(b as f32 + 1.0) - 0.5, bars.bottom())), body);
            }
            if playing && self.held[b] > self.bands[b] + 0.004 {
                let h = y(self.held[b]);
                mesh.add_colored_rect(Rect::from_min_max(pos2(x(b as f32) + 0.5, h), pos2(x(b as f32 + 1.0) - 0.5, h + 1.0)), p.text_weak);
            }
        }
        paint.add(egui::Shape::mesh(mesh));
        paint.hline(bars.x_range(), bars.bottom(), Stroke::new(1.0, p.hairline));

        let tall = Rect::from_min_max(pos2(rect.right() - meters, bars.top()), pos2(rect.right() - 10.0, bars.bottom()));
        let level = |db: f32| egui::remap_clamp(db, FLOOR_DB..=0.0, tall.bottom()..=tall.top());
        for (c, name) in ["L", "R"].into_iter().enumerate() {
            let m = Rect::from_min_size(tall.min + vec2(c as f32 * 20.0, 0.0), vec2(14.0, tall.height()));
            paint.rect_filled(m, 2.0, p.widget);
            paint.rect_filled(Rect::from_min_max(pos2(m.left(), level(self.sides[c])), m.max), 2.0, loud(self.tops[c], p));
            if self.tops[c] > FLOOR_DB {
                paint.hline(m.x_range(), level(self.tops[c]), Stroke::new(1.5, p.text));
            }
            paint.text(pos2(m.center().x, rect.bottom() - 4.0), Align2::CENTER_BOTTOM, name, Type::Caption.font(), p.text_weak);
        }
    }
}

/// Within half a decibel of full scale the limiter is at work.
fn loud(db: f32, p: sky_ui::Palette) -> Color32 {
    if db > -0.5 { p.warn() } else { p.accent }
}

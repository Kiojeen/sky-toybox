//! Small pieces the section's panels share.

use egui::{Color32, Rect, Sense, Stroke, pos2, vec2};
use sky_data::game::texture::channels::{Channel, ChannelStats};
use sky_data::game::texture::save::ChannelChoice;
use sky_ui::palette;
use sky_ui::theme::{Type, height};

/// Red, green, blue and alpha, wherever a channel is named.
pub const CHANNELS: [(&str, Color32); 4] = [
    ("R", Color32::from_rgb(232, 98, 92)),
    ("G", Color32::from_rgb(104, 192, 112)),
    ("B", Color32::from_rgb(104, 148, 240)),
    ("A", Color32::from_rgb(176, 180, 188)),
];

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let (mut v, mut u) = (n as f64, 0);
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", UNITS[u]) }
}

pub fn hex(c: [u8; 4]) -> String {
    let [r, g, b, a] = c;
    if a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }
}

/// `#RRGGBB` or `RRGGBB`.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// A full-width menu row, marked while `on`. Closes the menu.
pub fn menu_item(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    let hit = ui.add(egui::Button::selectable(on, text).min_size(vec2(ui.available_width().min(260.0), height::CONTROL))).clicked();
    if hit {
        ui.close();
    }
    hit
}

/// Where a name like `UiAccountHTML_Badge02` may go on to the next line, last place first.
fn breaks(name: &str) -> Vec<usize> {
    let c: Vec<(usize, char)> = name.char_indices().collect();
    let between = |w: &[(usize, char)]| (w[1].1.is_uppercase() && !w[0].1.is_uppercase()) || w[0].1 == '_';
    c.windows(2).rev().filter(|w| between(w)).map(|w| w[1].0).collect()
}

/// A caption on up to two lines. Texture names have no spaces, so they break between words.
pub fn two_lines(paint: &egui::Painter, rect: Rect, text: &str, ink: Color32) {
    let width = |t: &str| paint.layout_no_wrap(t.to_owned(), Type::Caption.font(), ink).size().x;
    let mut text = text.to_owned();
    if width(&text) > rect.width()
        && let Some(at) = breaks(&text).into_iter().find(|&at| width(&text[..at]) <= rect.width())
    {
        text.insert(at, '\n');
    }
    let mut job = egui::text::LayoutJob::simple(text, Type::Caption.font(), ink, rect.width());
    job.halign = egui::Align::Center;
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    let g = paint.layout_job(job);
    let y = if g.rows.len() > 1 { rect.top() } else { rect.center().y - g.size().y * 0.5 };
    paint.galley(pos2(rect.center().x, y), g, ink);
}

/// A dark checker behind small pictures with alpha. Dark in every theme: icons are white.
pub fn checker(ctx: &egui::Context, paint: &egui::Painter, rect: Rect) {
    let id = egui::Id::unique("texture-checker");
    let t = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let (a, b) = (Color32::from_gray(58), Color32::from_gray(46));
        let image = egui::ColorImage::new([2, 2], vec![a, b, b, a]);
        let t = ctx.load_texture("checker", image, egui::TextureOptions::NEAREST_REPEAT);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    // Two squares of 6 points.
    let uv = Rect::from_min_size(pos2(0.0, 0.0), rect.size() / 12.0);
    paint.image(t.id(), rect, uv, Color32::WHITE);
}

/// A small square of colour that can be clicked.
pub fn swatch(ui: &mut egui::Ui, c: Color32, on: bool, tip: &str) -> bool {
    let p = palette();
    let (rect, r) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tip));
    let edge = if on { Stroke::new(2.0, p.accent) } else if r.hovered() { Stroke::new(1.0, p.focus) } else { Stroke::new(1.0, p.hairline) };
    ui.painter().rect(rect, 3.0, c, edge, egui::StrokeKind::Inside);
    r.on_hover_text(tip).clicked()
}

/// A field of fixed-width digits.
pub fn mono(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).font(egui::FontId::monospace(Type::Caption.font().size))
}

/// Four lines: channel, value as a byte, value as stored.
pub fn pixel_rows(paint: &egui::Painter, rect: Rect, shown: [u8; 4], raw: [f32; 4]) {
    let p = palette();
    let font = egui::FontId::monospace(Type::Caption.font().size);
    let step = rect.height() / 4.0;
    for (c, (name, ink)) in CHANNELS.into_iter().enumerate() {
        let y = rect.top() + step * (c as f32 + 0.5);
        paint.text(pos2(rect.left(), y), egui::Align2::LEFT_CENTER, name, font.clone(), ink);
        paint.text(pos2(rect.left() + 44.0, y), egui::Align2::RIGHT_CENTER, shown[c].to_string(), font.clone(), p.text);
        paint.text(pos2(rect.left() + 60.0, y), egui::Align2::LEFT_CENTER, format!("{:.4}", raw[c]), font.clone(), p.text_weak);
    }
}

pub fn channel_choice(ui: &mut egui::Ui, id: &str, choice: &mut ChannelChoice) {
    let label = |c: ChannelChoice| match c {
        ChannelChoice::Rgba => "All in one picture".to_owned(),
        ChannelChoice::Split => "One grey picture each".to_owned(),
        ChannelChoice::Only(c) => format!("Only {}", c.label()),
    };
    egui::ComboBox::from_id_salt(id).selected_text(label(*choice)).width(ui.available_width()).show_ui(ui, |ui| {
        let all = [ChannelChoice::Rgba, ChannelChoice::Split].into_iter().chain(Channel::ALL.map(ChannelChoice::Only));
        for c in all {
            ui.selectable_value(choice, c, label(c));
        }
    });
}

pub fn histogram(painter: &egui::Painter, rect: Rect, stats: &ChannelStats, shown: &[usize], log: bool, single: bool) {
    let f = |v: u32| if log { (v as f32 + 1.0).ln() } else { v as f32 };
    // Pure black and white often tower over everything, so they do not set the scale.
    let peak = shown.iter().flat_map(|&c| &stats.histogram[c][1..255]).map(|&v| f(v)).fold(1.0, f32::max);
    for &c in shown {
        let ink = if single { palette().text } else { CHANNELS[c].1 };
        let points: Vec<egui::Pos2> = (0..256)
            .map(|i| {
                let x = egui::lerp(rect.x_range(), i as f32 / 255.0);
                pos2(x, rect.bottom() - rect.height() * (f(stats.histogram[c][i]) / peak).min(1.0))
            })
            .collect();
        let bar = Stroke::new(rect.width() / 128.0, ink.gamma_multiply(0.18));
        for pt in points.iter().step_by(2) {
            painter.line_segment([*pt, pos2(pt.x, rect.bottom())], bar);
        }
        painter.add(egui::Shape::line(points, Stroke::new(1.2, ink)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_read_back() {
        assert_eq!(parse_hex("#0A1bff"), Some([10, 27, 255]));
        assert_eq!(hex([10, 27, 255, 255]), "#0A1BFF");
        assert_eq!(hex([0, 0, 0, 128]), "#00000080");
        assert_eq!(parse_hex("12345"), None);
        assert_eq!(parse_hex("\u{e9}\u{e9}\u{e9}"), None);
    }

    #[test]
    fn names_break_between_words() {
        assert_eq!(breaks("UiGlowHard_01"), [11, 6, 2]);
        assert_eq!(breaks("plain").len(), 0);
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!((human_bytes(12).as_str(), human_bytes(1536).as_str(), human_bytes(5 << 20).as_str()), ("12 B", "1.5 KB", "5.0 MB"));
    }
}

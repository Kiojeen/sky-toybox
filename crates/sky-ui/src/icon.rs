//! Vector icons painted with egui shapes (no textures, any size, any colour)
//! and the Studio icon buttons built on them.
//!
//! The first group (orbit ... realm) are Sky Map Loader's; move/rotate/scale,
//! the chevrons, the filled folder and the kid glyph are Sky Kid Studio's
//! viewport and dock glyphs, scaled to the rect instead of fixed pixels.

use egui::{Color32, Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Orbit,
    Fly,
    Select,
    Eye,
    EyeClosed,
    Focus,
    Camera,
    Trash,
    Folder,
    Bookmark,
    Realm,
    Move,
    Rotate,
    Scale,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    FolderFilled,
    Kid,
    Plus,
    Close,
    Search,
    Settings,
    Play,
    Stop,
    Sun,
    Undo,
    Redo,
    Lock,
    Unlock,
}

impl Icon {
    pub const ALL: [Icon; 31] = [
        Icon::Orbit,
        Icon::Fly,
        Icon::Select,
        Icon::Eye,
        Icon::EyeClosed,
        Icon::Focus,
        Icon::Camera,
        Icon::Trash,
        Icon::Folder,
        Icon::Bookmark,
        Icon::Realm,
        Icon::Move,
        Icon::Rotate,
        Icon::Scale,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::ChevronUp,
        Icon::ChevronDown,
        Icon::FolderFilled,
        Icon::Kid,
        Icon::Plus,
        Icon::Close,
        Icon::Search,
        Icon::Settings,
        Icon::Play,
        Icon::Stop,
        Icon::Sun,
        Icon::Undo,
        Icon::Redo,
        Icon::Lock,
        Icon::Unlock,
    ];
}

/// Paints `icon` centred in `rect` (about 72% of its smaller side).
pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let center = rect.center();
    let size = rect.width().min(rect.height()) * 0.72;
    let stroke = Stroke::new(1.4, color);
    let fill = color;

    match icon {
        Icon::Orbit => {
            // Draw orbit ring and center core
            let r = size * 0.44;
            painter.circle_stroke(center, r, stroke);
            painter.circle_filled(center, r * 0.32, fill);
            let p1 = center + Vec2::new(r * 0.8, -r * 0.5);
            let p2 = center + Vec2::new(-r * 0.8, r * 0.5);
            painter.line_segment([p1, p2], Stroke::new(1.0, color.gamma_multiply(0.6)));
        }
        Icon::Fly => {
            // Sleek paper airplane / glider silhouette
            let tip = center + Vec2::new(0.0, -size * 0.5);
            let left = center + Vec2::new(-size * 0.45, size * 0.45);
            let right = center + Vec2::new(size * 0.45, size * 0.45);
            let notch = center + Vec2::new(0.0, size * 0.2);
            painter.line_segment([tip, left], stroke);
            painter.line_segment([left, notch], stroke);
            painter.line_segment([notch, right], stroke);
            painter.line_segment([right, tip], stroke);
            painter.line_segment([tip, notch], Stroke::new(1.0, color));
        }
        Icon::Select => {
            // Pointer arrow
            let tip = center + Vec2::new(-size * 0.35, -size * 0.45);
            let b1 = center + Vec2::new(-size * 0.35, size * 0.4);
            let b2 = center + Vec2::new(-size * 0.05, size * 0.15);
            let b3 = center + Vec2::new(size * 0.25, size * 0.45);
            let b4 = center + Vec2::new(size * 0.4, size * 0.3);
            let b5 = center + Vec2::new(size * 0.1, 0.0);
            let b6 = center + Vec2::new(size * 0.45, -size * 0.05);
            painter.line_segment([tip, b1], stroke);
            painter.line_segment([b1, b2], stroke);
            painter.line_segment([b2, b3], stroke);
            painter.line_segment([b3, b4], stroke);
            painter.line_segment([b4, b5], stroke);
            painter.line_segment([b5, b6], stroke);
            painter.line_segment([b6, tip], stroke);
        }
        Icon::Eye => {
            // Stylized eye with pupil
            let hw = size * 0.48;
            let hh = size * 0.28;
            let left = center - Vec2::new(hw, 0.0);
            let right = center + Vec2::new(hw, 0.0);
            let top = center - Vec2::new(0.0, hh);
            let bottom = center + Vec2::new(0.0, hh);
            painter.line_segment([left, top], stroke);
            painter.line_segment([top, right], stroke);
            painter.line_segment([right, bottom], stroke);
            painter.line_segment([bottom, left], stroke);
            painter.circle_filled(center, hh * 0.55, fill);
        }
        Icon::EyeClosed => {
            let hw = size * 0.48;
            let hh = size * 0.28;
            let left = center - Vec2::new(hw, 0.0);
            let right = center + Vec2::new(hw, 0.0);
            let top = center - Vec2::new(0.0, hh);
            let bottom = center + Vec2::new(0.0, hh);
            let dim_stroke = Stroke::new(1.0, color.gamma_multiply(0.45));
            painter.line_segment([left, top], dim_stroke);
            painter.line_segment([top, right], dim_stroke);
            painter.line_segment([right, bottom], dim_stroke);
            painter.line_segment([bottom, left], dim_stroke);
            // Slash line
            painter.line_segment(
                [center - Vec2::new(hw, hh), center + Vec2::new(hw, hh)],
                Stroke::new(1.5, color),
            );
        }
        Icon::Focus => {
            // Target reticle
            let r = size * 0.44;
            painter.circle_stroke(center, r, stroke);
            painter.circle_filled(center, r * 0.22, fill);
            let d = r * 1.35;
            painter.line_segment([center - Vec2::new(d, 0.0), center - Vec2::new(r * 0.6, 0.0)], stroke);
            painter.line_segment([center + Vec2::new(r * 0.6, 0.0), center + Vec2::new(d, 0.0)], stroke);
            painter.line_segment([center - Vec2::new(0.0, d), center - Vec2::new(0.0, r * 0.6)], stroke);
            painter.line_segment([center + Vec2::new(0.0, r * 0.6), center + Vec2::new(0.0, d)], stroke);
        }
        Icon::Camera => {
            let w = size * 0.48;
            let h = size * 0.34;
            let body = Rect::from_center_size(center + Vec2::new(0.0, size * 0.08), Vec2::new(w * 2.0, h * 2.0));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Inside);
            // Lens circle
            painter.circle_stroke(body.center(), h * 0.58, stroke);
            // Shutter top bump
            let top_bump = Rect::from_min_size(body.min + Vec2::new(w * 0.35, -h * 0.35), Vec2::new(w * 0.6, h * 0.35));
            painter.rect_filled(top_bump, 1.0, fill);
        }
        Icon::Trash => {
            let w = size * 0.34;
            let h = size * 0.42;
            let body = Rect::from_center_size(center + Vec2::new(0.0, size * 0.08), Vec2::new(w * 2.0, h * 2.0));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Inside);
            let lid_y = body.min.y - 2.0;
            painter.line_segment([Pos2::new(body.min.x - 3.0, lid_y), Pos2::new(body.max.x + 3.0, lid_y)], stroke);
            painter.line_segment([Pos2::new(center.x - 3.0, body.min.y + 4.0), Pos2::new(center.x - 3.0, body.max.y - 4.0)], stroke);
            painter.line_segment([Pos2::new(center.x + 3.0, body.min.y + 4.0), Pos2::new(center.x + 3.0, body.max.y - 4.0)], stroke);
        }
        Icon::Folder => {
            let w = size * 0.46;
            let h = size * 0.32;
            let r = Rect::from_center_size(center + Vec2::new(0.0, size * 0.08), Vec2::new(w * 2.0, h * 2.0));
            painter.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Inside);
            let tab = Rect::from_min_size(r.min - Vec2::new(0.0, 4.0), Vec2::new(w * 0.85, 4.0));
            painter.rect_filled(tab, 1.0, fill);
        }
        Icon::Bookmark => {
            let w = size * 0.35;
            let h = size * 0.5;
            let top = center.y - h;
            let bot = center.y + h;
            let p1 = Pos2::new(center.x - w, top);
            let p2 = Pos2::new(center.x + w, top);
            let p3 = Pos2::new(center.x + w, bot);
            let p4 = Pos2::new(center.x, bot - size * 0.25);
            let p5 = Pos2::new(center.x - w, bot);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
            painter.line_segment([p3, p4], stroke);
            painter.line_segment([p4, p5], stroke);
            painter.line_segment([p5, p1], stroke);
        }
        Icon::Realm => {
            // Planet / compass circle
            let r = size * 0.44;
            painter.circle_stroke(center, r, stroke);
            painter.line_segment([center - Vec2::new(r, 0.0), center + Vec2::new(r, 0.0)], stroke);
            painter.line_segment([center - Vec2::new(0.0, r), center + Vec2::new(0.0, r)], stroke);
        }
        Icon::Move => {
            let arm = size * 0.5;
            let head = size * 0.2;
            painter.line_segment([center - Vec2::new(arm, 0.0), center + Vec2::new(arm, 0.0)], stroke);
            painter.line_segment([center - Vec2::new(0.0, arm), center + Vec2::new(0.0, arm)], stroke);
            for dir in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
                let tip = center + dir * arm;
                let side = Vec2::new(-dir.y, dir.x);
                painter.line_segment([tip, tip - dir * head + side * head * 0.7], stroke);
                painter.line_segment([tip, tip - dir * head - side * head * 0.7], stroke);
            }
        }
        Icon::Rotate => {
            let radius = size * 0.42;
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = -0.6 + (i as f32 / 16.0) * 4.8;
                    center + Vec2::new(t.cos(), t.sin()) * radius
                })
                .collect();
            let end = *pts.last().unwrap_or(&center);
            painter.add(egui::Shape::line(pts, stroke));
            let tangent = Vec2::new(4.2_f32.cos(), 4.2_f32.sin());
            let normal = Vec2::new(-tangent.y, tangent.x);
            let head = size * 0.22;
            painter.line_segment([end, end - tangent * head + normal * head * 0.65], stroke);
            painter.line_segment([end, end - tangent * head - normal * head * 0.65], stroke);
        }
        Icon::Scale => {
            let b = size * 0.42;
            let a = size * 0.22;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let corner = center + Vec2::new(sx * b, sy * b);
                painter.line_segment([corner, corner + Vec2::new(-sx * a, 0.0)], stroke);
                painter.line_segment([corner, corner + Vec2::new(0.0, -sy * a)], stroke);
            }
            painter.rect_stroke(Rect::from_center_size(center, Vec2::splat(b * 0.8)), 1.0, Stroke::new(1.0, color.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        }
        Icon::ChevronLeft => paint_chevron(painter, rect, -Vec2::X, color),
        Icon::ChevronRight => paint_chevron(painter, rect, Vec2::X, color),
        Icon::ChevronUp => paint_chevron(painter, rect, -Vec2::Y, color),
        Icon::ChevronDown => paint_chevron(painter, rect, Vec2::Y, color),
        Icon::FolderFilled => paint_folder_filled(painter, Rect::from_center_size(center, Vec2::splat(size * 1.1)), color),
        Icon::Kid => paint_kid_glyph(painter, Rect::from_center_size(center, Vec2::splat(size * 1.2)), 0.95, color),
        Icon::Plus => {
            let r = size * 0.42;
            painter.line_segment([center - Vec2::new(r, 0.0), center + Vec2::new(r, 0.0)], stroke);
            painter.line_segment([center - Vec2::new(0.0, r), center + Vec2::new(0.0, r)], stroke);
        }
        Icon::Close => {
            let r = size * 0.34;
            painter.line_segment([center - Vec2::splat(r), center + Vec2::splat(r)], stroke);
            painter.line_segment([center + Vec2::new(-r, r), center + Vec2::new(r, -r)], stroke);
        }
        Icon::Search => {
            let r = size * 0.28;
            let c = center - Vec2::splat(size * 0.1);
            painter.circle_stroke(c, r, stroke);
            let d = Vec2::splat(std::f32::consts::FRAC_1_SQRT_2);
            painter.line_segment([c + d * r, center + Vec2::splat(size * 0.42)], Stroke::new(1.8, color));
        }
        Icon::Settings => {
            let r = size * 0.3;
            painter.circle_stroke(center, r, stroke);
            painter.circle_filled(center, r * 0.35, fill);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment([center + d * r, center + d * size * 0.48], Stroke::new(2.0, color));
            }
        }
        Icon::Play => {
            let h = size * 0.42;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    center + Vec2::new(-h * 0.7, -h),
                    center + Vec2::new(h, 0.0),
                    center + Vec2::new(-h * 0.7, h),
                ],
                fill,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            painter.rect_filled(Rect::from_center_size(center, Vec2::splat(size * 0.68)), 1.5, fill);
        }
        Icon::Sun => {
            let r = size * 0.22;
            painter.circle_filled(center, r, fill);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let d = Vec2::new(a.cos(), a.sin());
                painter.line_segment([center + d * r * 1.6, center + d * size * 0.48], stroke);
            }
        }
        Icon::Undo | Icon::Redo => {
            let flip = if icon == Icon::Redo { -1.0 } else { 1.0 };
            let r = size * 0.32;
            let c = center + Vec2::new(0.0, size * 0.08);
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    c + Vec2::new(-t.cos() * flip, t.sin()) * r
                })
                .collect();
            let start = pts[0];
            painter.add(egui::Shape::line(pts, stroke));
            let head = size * 0.18;
            painter.line_segment([start, start + Vec2::new(head * flip, -head * 0.2)], stroke);
            painter.line_segment([start, start + Vec2::new(head * 0.2 * flip, head)], stroke);
        }
        Icon::Lock | Icon::Unlock => {
            let body = Rect::from_center_size(center + Vec2::new(0.0, size * 0.14), Vec2::new(size * 0.7, size * 0.5));
            painter.rect_filled(body, 2.0, fill);
            let r = size * 0.22;
            let shackle_c = Pos2::new(center.x, body.top());
            let lift = if icon == Icon::Unlock { size * 0.14 } else { 0.0 };
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = std::f32::consts::PI * (i as f32 / 12.0);
                    shackle_c + Vec2::new(t.cos() * r, -t.sin() * r - lift)
                })
                .collect();
            painter.add(egui::Shape::line(pts, stroke));
            if icon == Icon::Unlock {
                painter.line_segment([shackle_c + Vec2::new(-r, -lift), shackle_c + Vec2::new(-r, 0.0)], stroke);
            }
        }
    }
}

/// A two-stroke chevron pointing along `dir` (a unit vector), centred in `rect`.
pub fn paint_chevron(painter: &egui::Painter, rect: Rect, dir: Vec2, color: Color32) {
    let center = rect.center();
    let s = rect.width().min(rect.height()) / 16.0;
    let side = Vec2::new(-dir.y, dir.x);
    let tip = center + dir * 2.5 * s;
    let stroke = Stroke::new(1.5, color);
    painter.line_segment([center - dir * 2.5 * s + side * 4.5 * s, tip], stroke);
    painter.line_segment([center - dir * 2.5 * s - side * 4.5 * s, tip], stroke);
}

/// A solid folder filling `rect` (outliner groups).
pub fn paint_folder_filled(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = rect.shrink2(Vec2::new(1.0, 1.5));
    let tab = Rect::from_min_size(r.left_top(), Vec2::new(r.width() * 0.42, r.height() * 0.28));
    let body = Rect::from_min_max(Pos2::new(r.left(), r.top() + r.height() * 0.22), r.right_bottom());
    painter.rect_filled(tab, 1.5, color.gamma_multiply(0.85));
    painter.rect_filled(body, 2.0, color);
}

/// A caped kid standing on the bottom edge of `rect`, `scale` of its height tall.
pub fn paint_kid_glyph(painter: &egui::Painter, rect: Rect, scale: f32, color: Color32) {
    let height = rect.height() * scale;
    let base = rect.bottom() - 1.0;
    let cx = rect.center().x;
    let head = height * 0.19;
    painter.circle_filled(Pos2::new(cx, base - height + head), head, color);
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(cx, base - height + head * 1.7),
            Pos2::new(cx + height * 0.32, base),
            Pos2::new(cx - height * 0.32, base),
        ],
        color,
        Stroke::NONE,
    ));
}

fn widget_colors(ui: &egui::Ui, resp: &egui::Response) -> (Color32, Color32, Color32) {
    let w = &ui.visuals().widgets;
    let v = if resp.is_pointer_button_down_on() {
        &w.active
    } else if resp.hovered() {
        &w.hovered
    } else {
        &w.inactive
    };
    (v.bg_fill, v.bg_stroke.color, v.fg_stroke.color)
}

/// A bare 22 px icon that lights up on hover.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let w = &ui.visuals().widgets;
        let col = if resp.is_pointer_button_down_on() {
            w.active.fg_stroke.color
        } else if resp.hovered() {
            w.hovered.fg_stroke.color
        } else {
            w.noninteractive.fg_stroke.color
        };
        paint_icon(ui.painter(), rect, icon, col);
    }
    if tooltip.is_empty() { resp } else { resp.on_hover_text(tooltip) }
}

/// An icon-only tool button (viewport tools, dock toggles): selected shows the
/// selection fill, an accent outline and the palette's selected-icon tint.
pub fn icon_toggle(ui: &mut egui::Ui, selected: bool, icon: Icon, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = super::theme::palette();
        let (bg, stroke, fg) = if selected {
            let [r, g, b] = p.chrome_icon_selected_rgb();
            (p.select_bg, p.accent, Color32::from_rgb(r, g, b))
        } else if resp.hovered() {
            (p.widget_hover, p.hairline, p.text)
        } else {
            (Color32::TRANSPARENT, Color32::TRANSPARENT, p.text)
        };
        ui.painter().rect(rect, 4.0, bg, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        paint_icon(ui.painter(), rect.shrink(3.0), icon, fg);
    }
    if tooltip.is_empty() { resp } else { resp.on_hover_text(tooltip) }
}

fn icon_text_frame(ui: &mut egui::Ui, text: &str, extra_w: f32) -> (Rect, egui::Response, std::sync::Arc<egui::Galley>) {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.into(), font_id, ui.visuals().widgets.inactive.fg_stroke.color);
    let total_w = ICON_PX + PAD + galley.size().x + extra_w;
    let total_h = 24.0f32.max(galley.size().y + 8.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, total_h), egui::Sense::click());
    (rect, resp, galley)
}

const ICON_PX: f32 = 16.0;
const PAD: f32 = 6.0;

fn paint_icon_text(ui: &egui::Ui, rect: Rect, icon: Icon, galley: std::sync::Arc<egui::Galley>, colors: (Color32, Color32, Color32)) {
    let (bg, stroke_col, fg) = colors;
    ui.painter().rect(rect, 4.0, bg, Stroke::new(1.0, stroke_col), egui::StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(rect.min + Vec2::new(6.0, (rect.height() - ICON_PX) * 0.5), Vec2::splat(ICON_PX));
    paint_icon(ui.painter(), icon_rect, icon, fg);
    let text_pos = Pos2::new(icon_rect.max.x + PAD, rect.min.y + (rect.height() - galley.size().y) * 0.5);
    ui.painter().galley(text_pos, galley, fg);
}

/// Button with an icon and a label.
pub fn icon_text_button(ui: &mut egui::Ui, icon: Icon, text: &str) -> egui::Response {
    let (rect, resp, galley) = icon_text_frame(ui, text, 12.0);
    if ui.is_rect_visible(rect) {
        let colors = widget_colors(ui, &resp);
        paint_icon_text(ui, rect, icon, galley, colors);
    }
    resp
}

/// Selectable button with an icon and a label (mode switches).
pub fn icon_text_toggle(ui: &mut egui::Ui, selected: bool, icon: Icon, text: &str) -> egui::Response {
    let (rect, resp, galley) = icon_text_frame(ui, text, 14.0);
    if ui.is_rect_visible(rect) {
        let colors = if selected {
            let sel = ui.visuals().selection;
            (sel.bg_fill.gamma_multiply(0.45), sel.stroke.color, sel.stroke.color)
        } else {
            widget_colors(ui, &resp)
        };
        paint_icon_text(ui, rect, icon, galley, colors);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_paints_at_any_size() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for size in [0.0, 8.0, 16.0, 48.0] {
                for icon in Icon::ALL {
                    paint_icon(ui.painter(), Rect::from_min_size(Pos2::ZERO, Vec2::splat(size)), icon, Color32::WHITE);
                }
            }
            for icon in Icon::ALL {
                let _ = icon_button(ui, icon, "tip");
                let _ = icon_toggle(ui, true, icon, "");
                let _ = icon_text_button(ui, icon, "Label");
                let _ = icon_text_toggle(ui, false, icon, "Label");
            }
        });
        out.textures_delta.clear();
    }
}

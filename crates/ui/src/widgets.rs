//! The widgets every section uses: tab strips, section headers, property and slider rows, list
//! rows, segmented controls, switches, search, empty states and status messages. Colours come
//! from the active [`palette`], sizes from [`height`] and [`space`], text from [`Type`].

use std::time::{Duration, Instant};

use super::theme::{Palette, Type, height, palette, space};

/// A strip of tabs inside a panel. Returns the tab to show next.
pub fn tab_strip<T: Copy + PartialEq>(ui: &mut egui::Ui, current: T, tabs: &[(T, &str)]) -> T {
    let p = palette();
    let mut next = current;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height::HEADER), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, p.hairline));
    let mut x = rect.left() + space::XS;
    for (i, (value, label)) in tabs.iter().enumerate() {
        let selected = current == *value;
        let galley = ui.painter().layout_no_wrap((*label).to_owned(), Type::Body.font(), egui::Color32::PLACEHOLDER);
        let tab = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(galley.size().x + 16.0, rect.height()));
        x = tab.right();
        let r = ui.interact(tab, ui.scope_id().with(("tab", i, *label)), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, *label));
        let ink = if selected || r.hovered() { p.text } else { p.text_weak };
        ui.painter().galley(tab.center() - galley.size() * 0.5, galley, ink);
        if selected {
            ui.painter().hline(tab.x_range().shrink(8.0), tab.bottom() - 1.0, egui::Stroke::new(2.0, p.accent));
        }
        if r.has_focus() {
            ui.painter().rect_stroke(tab.shrink(2.0), 3.0, egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        if r.clicked() {
            next = *value;
        }
    }
    next
}

/// Lays out `add` inside the remaining space minus `pad` on the left, top and right,
/// clipped so scroll areas stay inside the dock.
pub fn padded_body<R>(ui: &mut egui::Ui, pad: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let full = ui.available_rect_before_wrap();
    let inner = egui::Rect::from_min_max(full.min + egui::vec2(pad, pad), egui::pos2(full.max.x - pad, full.max.y))
        .intersect(ui.clip_rect());
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.set_clip_rect(inner);
        add(ui)
    })
    .inner
}

/// The scrolling body every panel uses: full width, vertical, 8 points of padding.
pub fn scroll_body<R>(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let body = |ui: &mut egui::Ui| {
        let w = ui.available_width();
        egui::Frame::new()
            .inner_margin(egui::Margin { left: 10, right: 10, top: 8, bottom: 16 })
            .show(ui, |ui| {
                ui.set_width((w - 20.0).max(1.0));
                add(ui)
            })
            .inner
    };
    if crate::form::flows() {
        return ui.push_id(salt, body).inner;
    }
    egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show(ui, body).inner
}

/// A section heading inside a panel: semibold, with air above and a hairline beside it.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    let p = palette();
    ui.add_space(space::S);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
    let r = ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, text, Type::Strong.font(), p.text);
    if rect.right() > r.right() + space::S {
        ui.painter().hline(r.right() + space::S..=rect.right(), rect.center().y + 1.0, egui::Stroke::new(1.0, p.hairline));
    }
    ui.add_space(2.0);
}

/// A section that folds. It opens and closes at once; its state is remembered by `title`.
pub fn fold(ui: &mut egui::Ui, title: &str, open_at_first: bool, add: impl FnOnce(&mut egui::Ui)) {
    let p = palette();
    let id = ui.make_persistent_id(("fold", title));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, open_at_first));
    ui.add_space(space::XS);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), super::theme::control()), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, title));
    if r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    if r.hovered() || r.has_focus() {
        ui.painter().rect_filled(rect, 3.0, p.widget);
    }
    let chev = egui::Rect::from_center_size(egui::pos2(rect.left() + 8.0, rect.center().y), egui::vec2(12.0, 12.0));
    let icon = if open { super::icon::Icon::ChevronDown } else { super::icon::Icon::ChevronRight };
    super::icon::paint_icon(ui.painter(), chev, icon, p.text_weak);
    ui.painter().text(rect.left_center() + egui::vec2(20.0, 0.0), egui::Align2::LEFT_CENTER, title, Type::Strong.font(), p.text);
    if open {
        ui.add_space(2.0);
        add(ui);
    }
}

/// Width of the name column in [`property`] rows.
pub const PROPERTY_KEY_WIDTH: f32 = 88.0;

/// One inspector row: full width, at least one control high.
pub fn property_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(w, super::theme::control()),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(w, super::theme::control()));
            ui.set_max_width(w);
            add(ui);
        },
    );
}

/// The name column of a property row.
pub fn property_key(ui: &mut egui::Ui, key: &str) {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(PROPERTY_KEY_WIDTH, super::theme::control()), egui::Sense::hover());
    let mut job = egui::text::LayoutJob::simple_singleline(key.to_owned(), Type::Body.font(), palette().text_weak);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(job);
    let cut = galley.elided;
    ui.painter().galley(egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5), galley, palette().text_weak);
    if cut {
        r.on_hover_text(key);
    }
}

/// `name  value`; long values wrap under themselves.
pub fn property(ui: &mut egui::Ui, key: &str, value: impl Into<egui::WidgetText>) {
    ui.horizontal_top(|ui| {
        property_key(ui, key);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.add(egui::Label::new(value).wrap().selectable(true));
        });
    });
}

/// A property row with a dimmed name and any widget(s) as the value.
pub fn property_with<R>(ui: &mut egui::Ui, key: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let mut out = None;
    property_row(ui, |ui| {
        property_key(ui, key);
        out = Some(add(ui));
    });
    out.expect("property row ran")
}

/// `name  [slider]  [value]`, filling the row. The value can be typed. Double-click the name
/// to go back to `default`. Returns true when the value changed.
pub fn slider_row(
    ui: &mut egui::Ui,
    key: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default: f32,
    format: ValueFormat,
) -> bool {
    let before = *value;
    property_row(ui, |ui| {
        let key_rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(PROPERTY_KEY_WIDTH, super::theme::control()));
        property_key(ui, key);
        let r = ui.interact(key_rect, ui.next_auto_id().with("reset"), egui::Sense::click());
        if r.on_hover_text(format!("Double-click to reset to {}", format.show(default))).double_clicked() {
            *value = default;
        }
        let value_w = 58.0;
        // "100 mm" must fit, or the row and with it the panel would grow.
        ui.spacing_mut().button_padding.x = 4.0;
        let slider_w = (ui.available_width() - value_w - space::S).max(32.0);
        ui.spacing_mut().slider_width = slider_w;
        slider(ui, value, range.clone(), false);
        ui.add_sized([value_w, super::theme::control()], |ui: &mut egui::Ui| format.field(ui, value, range));
    });
    *value != before
}

/// A slider without its number, as wide as `spacing.slider_width`. Fingers move it by its knob, and
/// elsewhere on it they scroll the panel or tap where the knob should go.
pub fn slider(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, logarithmic: bool) -> egui::Response {
    if !crate::form::touch(ui.ctx()) {
        return ui.add(egui::Slider::new(value, range).logarithmic(logarithmic).show_value(false).clamping(egui::SliderClamping::Never));
    }
    let (rect, mut r) = ui.allocate_exact_size(egui::vec2(ui.spacing().slider_width, super::theme::control()), egui::Sense::click());
    let (lo, hi) = (*range.start(), *range.end());
    let logarithmic = logarithmic && lo > 0.0;
    let part = |v: f32| (if logarithmic { (v / lo).ln() / (hi / lo).ln() } else { (v - lo) / (hi - lo) }).clamp(0.0, 1.0);
    let at = |t: f32| if logarithmic { lo * (hi / lo).powf(t) } else { lo + (hi - lo) * t };
    let line = rect.shrink2(egui::vec2(7.0, 0.0));
    let knob = |v: f32| egui::pos2(egui::lerp(line.x_range(), part(v)), rect.center().y);
    let id = r.id.with("knob");
    let grip = egui::Rect::from_center_size(knob(*value), egui::vec2(40.0, rect.height() + 8.0));
    let g = ui.interact(grip, id, egui::Sense::drag());
    let before = *value;
    let to = |x: f32| at(((x - line.left()) / line.width().max(1.0)).clamp(0.0, 1.0));
    if let Some(p) = r.interact_pointer_pos().filter(|_| r.clicked()) {
        *value = to(p.x);
    }
    // The knob keeps its place under the finger.
    if let Some(p) = g.interact_pointer_pos().filter(|_| ui.is_enabled()) {
        if g.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            ui.data_mut(|d| d.insert_temp(id, from.x - knob(*value).x));
        }
        if g.dragged() {
            let off: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
            *value = to(p.x - off);
        }
    }
    if *value != before {
        r.mark_changed();
    }
    let p = palette();
    let (c, ink) = (knob(*value), if ui.is_enabled() { p.text } else { p.text_weak.gamma_multiply(0.5) });
    let bar = egui::Rect::from_center_size(line.center(), egui::vec2(line.width(), 5.0));
    ui.painter().rect_filled(bar, 2.5, p.widget);
    ui.painter().rect_filled(bar.with_max_x(c.x), 2.5, p.select_bg);
    ui.painter().circle(c, if g.dragged() { 9.0 } else { 7.5 }, if g.dragged() { p.accent } else { p.region }, egui::Stroke::new(1.5, ink));
    let (now, enabled) = (f64::from(*value), ui.is_enabled());
    let r = r | g;
    r.widget_info(|| egui::WidgetInfo::slider(enabled, now, ""));
    r
}

/// How a number reads in a field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueFormat {
    pub decimals: usize,
    pub unit: &'static str,
    /// Shown value = stored value x scale (100 for percent).
    pub scale: f32,
}

impl ValueFormat {
    pub const fn plain(decimals: usize) -> Self {
        Self { decimals, unit: "", scale: 1.0 }
    }
    pub const fn unit(decimals: usize, unit: &'static str) -> Self {
        Self { decimals, unit, scale: 1.0 }
    }
    pub const PERCENT: Self = Self { decimals: 0, unit: "%", scale: 100.0 };
    pub const DEGREES: Self = Self { decimals: 0, unit: "\u{b0}", scale: 1.0 };

    pub fn show(self, v: f32) -> String {
        let shown = v * self.scale;
        // No "-0".
        let shown = if shown.abs() < 0.5 * 10f32.powi(-(self.decimals as i32)) { 0.0 } else { shown };
        format!("{shown:.*}{}", self.decimals, self.unit)
    }

    /// The number as a field. Under a finger it is a button until it is tapped to type in, since a
    /// field that takes drags would hold up the scrolling.
    pub fn field(self, ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> egui::Response {
        let id = ui.next_auto_id();
        if !crate::form::touch(ui.ctx()) || ui.memory(|m| m.has_focus(id)) {
            return ui.add(self.drag(value, range));
        }
        let r = ui.add(egui::Button::new(self.show(*value)).min_size(ui.available_size()));
        if r.clicked() {
            // The field takes this place, and with it the focus, in the next frame.
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
        r
    }

    /// A draggable, typeable number field.
    pub fn drag(self, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> egui::DragValue<'_> {
        let span = (range.end() - range.start()).abs().max(1e-6);
        egui::DragValue::new(value)
            .speed(span / 300.0)
            .range(range)
            .clamp_existing_to_range(false)
            .custom_formatter(move |v, _| self.show(v as f32))
            .custom_parser(move |s| {
                let s = s.trim().trim_end_matches(self.unit.trim()).trim();
                s.replace(',', ".").parse::<f64>().ok().map(|v| v / f64::from(self.scale))
            })
    }
}

/// `14,014`.
pub fn count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A selectable list row of fixed height. Paint its content inside the returned rect.
pub fn row(ui: &mut egui::Ui, selected: bool, h: f32) -> (egui::Rect, egui::Response) {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), crate::form::row_sense(ui.ctx()));
    if ui.is_rect_visible(rect) {
        let p = palette();
        let fill = if selected {
            p.select_bg
        } else if r.hovered() {
            p.widget
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 3.0, fill);
        if r.has_focus() {
            ui.painter().rect_stroke(rect, 3.0, egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
    }
    (rect, r)
}

/// One line of text cut with an ellipsis to `max_w`, vertically centred at `left_center`.
/// Returns where it landed.
pub fn paint_text(
    painter: &egui::Painter,
    left_center: egui::Pos2,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    max_w: f32,
) -> egui::Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(4.0));
    let galley = painter.layout_job(job);
    let pos = egui::pos2(left_center.x, left_center.y - galley.size().y * 0.5);
    let rect = egui::Rect::from_min_size(pos, galley.size());
    painter.galley(pos, galley, color);
    rect
}

/// A list row with an icon, a name and an optional weak note at the right end.
pub fn text_row(ui: &mut egui::Ui, selected: bool, icon: Option<super::icon::Icon>, name: &str, note: &str) -> egui::Response {
    let (rect, r) = row(ui, selected, super::theme::row());
    if ui.is_rect_visible(rect) {
        let p = palette();
        let mut x = rect.left() + space::S;
        if let Some(icon) = icon {
            let ir = egui::Rect::from_center_size(egui::pos2(x + 8.0, rect.center().y), egui::vec2(16.0, 16.0));
            super::icon::paint_icon(ui.painter(), ir, icon, if selected { p.text } else { p.text_weak });
            x += 24.0;
        }
        let mut right = rect.right() - space::S;
        if !note.is_empty() {
            let w = ui.painter().layout_no_wrap(note.to_owned(), Type::Caption.font(), p.text_weak).size().x;
            let w = w.min(rect.width() * 0.45);
            paint_text(ui.painter(), egui::pos2(right - w, rect.center().y), note, Type::Caption.font(), p.text_weak, w + 1.0);
            right -= w + space::S;
        }
        paint_text(ui.painter(), egui::pos2(x, rect.center().y), name, Type::Body.font(), p.text, right - x);
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, name));
    r
}

/// The frame of a dialog over the whole window.
pub fn dialog_frame() -> egui::Frame {
    let p = palette();
    egui::Frame::new().fill(p.region).stroke(egui::Stroke::new(1.0, p.outline)).corner_radius(if super::theme::soft() { 18.0 } else { 6.0 }).inner_margin(space::L)
}

/// Frame for toolbars and cards that float over the viewport.
pub fn floating_frame() -> egui::Frame {
    let p = palette();
    egui::Frame::new()
        .fill(p.region)
        .stroke(egui::Stroke::new(1.0, p.hairline))
        .corner_radius(super::theme::radius() + 2)
        .inner_margin(egui::Margin::same(4))
}

/// What a panel shows when it has nothing to show: what is missing and what to do about it.
/// Returns true when the action was clicked.
pub fn empty_state(ui: &mut egui::Ui, icon: super::icon::Icon, title: &str, body: &str, action: Option<&str>) -> bool {
    let p = palette();
    let mut clicked = false;
    let h = ui.available_height();
    ui.vertical_centered(|ui| {
        ui.add_space((h * 0.5 - 70.0).clamp(16.0, 220.0));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
        super::icon::paint_icon(ui.painter(), rect, icon, p.text_weak.gamma_multiply(0.8));
        ui.add_space(space::S);
        ui.label(Type::Strong.text(title));
        let w = (ui.available_width() - 2.0 * space::L).clamp(80.0, 340.0);
        ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.label(Type::Body.weak(tapped(body.to_owned())));
        });
        if let Some(label) = action {
            ui.add_space(space::S);
            clicked = ui.button(label).clicked();
        }
    });
    clicked
}

/// A key or chord as it reads on the keyboard, for menus and the shortcut list.
pub fn key_hint(ui: &mut egui::Ui, keys: &str) -> egui::Response {
    let p = palette();
    let galley = ui.painter().layout_no_wrap(keys.to_owned(), Type::Caption.font(), p.text_weak);
    let (rect, r) = ui.allocate_exact_size(galley.size() + egui::vec2(10.0, 4.0), egui::Sense::hover());
    ui.painter().rect(rect, 3.0, p.inset, egui::Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, p.text_weak);
    r
}

/// A thin determinate bar; `None` slides back and forth while the size of the work is unknown.
pub fn progress_bar(ui: &mut egui::Ui, width: f32, fraction: Option<f32>) -> egui::Response {
    let p = palette();
    let (rect, r) = ui.allocate_exact_size(egui::vec2(width, 4.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, p.widget);
    let (a, b) = match fraction {
        Some(f) => (0.0, f.clamp(0.0, 1.0)),
        None => {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
            let t = (ui.input(|i| i.time) * 0.8).sin() as f32 * 0.5 + 0.5;
            (t * 0.7, t * 0.7 + 0.3)
        }
    };
    let bar = egui::Rect::from_x_y_ranges(
        egui::lerp(rect.x_range(), a)..=egui::lerp(rect.x_range(), b),
        rect.y_range(),
    );
    ui.painter().rect_filled(bar, 2.0, p.accent);
    r
}

/// A card centred on `rect` (welcome and loading states).
pub fn centered_card(ui: &mut egui::Ui, rect: egui::Rect, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(egui::Id::unique(("card", id)))
        .fixed_pos(rect.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            floating_frame().inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                ui.vertical_centered(add);
            });
        });
}

/// Weak, small explanatory text.
pub fn hint(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.add(egui::Label::new(Type::Caption.weak(tapped(text.into()))).wrap())
}

/// One taps on a phone, and clicks elsewhere.
fn tapped(text: String) -> String {
    if super::theme::soft() && text.to_lowercase().contains("click") {
        text.replace("Click", "Tap").replace("click", "tap")
    } else {
        text
    }
}

/// Single-line search box with a magnifier and a clear button. Returns true when the text
/// changed. Escape clears it, then leaves it.
pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint_text: &str) -> bool {
    search_field_id(ui, text, hint_text, None, ui.available_width())
}

/// [`search_field`] with a fixed id (to focus it from a shortcut) and width.
pub fn search_field_id(
    ui: &mut egui::Ui,
    text: &mut String,
    hint_text: &str,
    id: Option<egui::Id>,
    width: f32,
) -> bool {
    let p = palette();
    let width = width.max(60.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, super::theme::control()), egui::Sense::hover());
    let mut changed = false;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let right = if text.is_empty() { 6 } else { 24 };
    // The text in the middle of the field, whatever its height.
    let over = ((rect.height() - 17.0) * 0.5) as i8;
    let mut edit = egui::TextEdit::singleline(text)
        .hint_text(hint_text)
        .margin(egui::Margin { left: 26, right, top: over + 1, bottom: over })
        .desired_width(width);
    if let Some(id) = id {
        edit = edit.id(id);
    }
    let r = child.add_sized(rect.size(), edit);
    changed |= r.changed();
    if super::theme::soft() && !r.has_focus() {
        child.painter().rect_stroke(rect, super::theme::radius(), egui::Stroke::new(1.0, p.hairline), egui::StrokeKind::Inside);
    }
    let mag = egui::Rect::from_center_size(egui::pos2(rect.left() + 14.0, rect.center().y), egui::vec2(13.0, 13.0));
    super::icon::paint_icon(child.painter(), mag, super::icon::Icon::Search, p.text_weak);
    if !text.is_empty() {
        let x = egui::Rect::from_center_size(egui::pos2(rect.right() - 13.0, rect.center().y), egui::vec2(18.0, 18.0));
        let cr = child.interact(x, r.id.with("clear"), egui::Sense::click()).on_hover_text("Clear (Esc)");
        let ink = if cr.hovered() { p.text } else { p.text_weak };
        super::icon::paint_icon(child.painter(), x.shrink(3.0), super::icon::Icon::Close, ink);
        if cr.clicked() || (r.has_focus() || r.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            text.clear();
            changed = true;
        }
    }
    changed
}

/// Segmented control: joined buttons, one selected. Returns true when `current` changed.
pub fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, current: &mut T, options: &[(T, &str)]) -> bool {
    let p = palette();
    let before = *current;
    let font = Type::Body.font();
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, l)| ui.painter().layout_no_wrap((*l).to_owned(), font.clone(), egui::Color32::PLACEHOLDER))
        .collect();
    let natural: f32 = galleys.iter().map(|g| g.size().x + 18.0).sum();
    let width = natural.min(ui.available_width().max(40.0));
    let squeeze = width / natural;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ui.spacing().interact_size.y), egui::Sense::hover());
    ui.painter().rect_filled(rect, super::theme::radius(), p.inset);
    let round = super::theme::radius() - 1;
    let mut x = rect.left();
    for (i, ((value, label), galley)) in options.iter().zip(galleys).enumerate() {
        let w = (galley.size().x + 18.0) * squeeze;
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, rect.height()));
        x += w;
        let r = ui.interact(cell, ui.scope_id().with(("segment", i, *label, rect.left() as i32)), egui::Sense::click());
        let selected = *current == *value;
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, *label));
        if selected {
            ui.painter().rect_filled(cell.shrink(2.0), round, p.select_bg);
        } else if r.hovered() {
            ui.painter().rect_filled(cell.shrink(2.0), round, p.widget);
        }
        if r.has_focus() {
            ui.painter().rect_stroke(cell.shrink(1.0), round, egui::Stroke::new(1.5, p.focus), egui::StrokeKind::Inside);
        }
        let ink = if selected || r.hovered() { p.text } else { p.text_weak };
        let pos = cell.center() - galley.size() * 0.5;
        ui.painter().with_clip_rect(cell.intersect(ui.clip_rect())).galley(pos, galley, ink);
        if r.clicked() {
            *current = *value;
        }
    }
    *current != before
}

/// An on/off switch; `name` is what a screen reader calls it.
pub fn toggle_switch(ui: &mut egui::Ui, name: &str, on: &mut bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(30.0, 16.0), egui::Sense::click());
    flip(ui, rect, r, name, on)
}

/// `label ........ [switch]`; the whole row toggles. Returns true when toggled.
pub fn toggle_row(ui: &mut egui::Ui, label: &str, on: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), super::theme::control()), egui::Sense::click());
    paint_text(ui.painter(), rect.left_center(), label, Type::Body.font(), palette().text, rect.width() - 40.0);
    let track = egui::Rect::from_min_size(egui::pos2(rect.right() - 30.0, rect.center().y - 8.0), egui::vec2(30.0, 16.0));
    flip(ui, track, r, label, on).changed()
}

fn flip(ui: &egui::Ui, track: egui::Rect, mut r: egui::Response, name: &str, on: &mut bool) -> egui::Response {
    let p = palette();
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, name));
    if ui.is_rect_visible(track) {
        let radius = track.height() * 0.5;
        ui.painter().rect_filled(track, radius, if *on { p.accent } else { p.widget_active });
        if r.hovered() || r.has_focus() {
            ui.painter().rect_stroke(track, radius, egui::Stroke::new(1.0, p.focus), egui::StrokeKind::Inside);
        }
        let x = if *on { track.right() - radius } else { track.left() + radius };
        let knob = if *on { p.on_accent() } else { p.text_weak };
        ui.painter().circle_filled(egui::pos2(x, track.center().y), radius * 0.66, knob);
    }
    r
}

/// How a [`StatusMessage`] reads and how long it stays up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Success,
    Warning,
    Error,
    /// Work in progress; stays up until replaced.
    Busy,
}

impl StatusKind {
    pub fn color(self, p: Palette) -> egui::Color32 {
        match self {
            Self::Info | Self::Busy => p.accent,
            Self::Success => p.success(),
            Self::Warning => p.warn(),
            Self::Error => p.error(),
        }
    }

    /// Seconds on screen; `None` = until replaced or dismissed.
    pub fn lifetime(self) -> Option<Duration> {
        match self {
            Self::Info | Self::Success => Some(Duration::from_secs(5)),
            Self::Warning => Some(Duration::from_secs(8)),
            Self::Error => Some(Duration::from_secs(10)),
            Self::Busy => None,
        }
    }
}

/// A transient message ("Saved screenshot to ...", "Loading ...", errors).
#[derive(Clone, Debug)]
pub struct StatusMessage {
    pub text: String,
    pub kind: StatusKind,
    pub at: Instant,
}

impl StatusMessage {
    pub fn new(kind: StatusKind, text: impl Into<String>) -> Self {
        Self { text: text.into(), kind, at: Instant::now() }
    }
    pub fn info(text: impl Into<String>) -> Self {
        Self::new(StatusKind::Info, text)
    }
    pub fn success(text: impl Into<String>) -> Self {
        Self::new(StatusKind::Success, text)
    }
    pub fn warning(text: impl Into<String>) -> Self {
        Self::new(StatusKind::Warning, text)
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self::new(StatusKind::Error, text)
    }
    pub fn busy(text: impl Into<String>) -> Self {
        Self::new(StatusKind::Busy, text)
    }

    /// Time left on screen; `None` for messages that stay.
    pub fn remaining(&self) -> Option<Duration> {
        self.kind.lifetime().map(|life| life.saturating_sub(self.at.elapsed()))
    }

    pub fn expired(&self) -> bool {
        self.remaining().is_some_and(|r| r.is_zero())
    }
}

/// The Studio status toast: a card pinned under the top-right corner of
/// `viewport` (below an orientation gizmo), with a spinner for busy messages,
/// a red card for errors and a dismiss button. Clears `status` when it expires
/// or is dismissed, and schedules the repaint that removes it. While the
/// pointer is over the card it does not expire.
pub fn status_toast(ctx: &egui::Context, viewport: egui::Rect, status: &mut Option<StatusMessage>) {
    status_toast_with(ctx, viewport, status, |_| {});
}

/// [`status_toast`] with extra content under the message, such as
/// "Open folder" / "Copy path" buttons for a saved file.
pub fn status_toast_with(
    ctx: &egui::Context,
    viewport: egui::Rect,
    status: &mut Option<StatusMessage>,
    extra: impl FnOnce(&mut egui::Ui),
) {
    let Some(msg) = status.as_ref() else {
        return;
    };
    if msg.expired() {
        *status = None;
        return;
    }
    if let Some(left) = msg.remaining() {
        ctx.request_repaint_after(left + Duration::from_millis(50));
    }
    let p = palette();
    let (fill, stroke, text_col) = match msg.kind {
        StatusKind::Error => (
            egui::Color32::from_rgb(72, 24, 24),
            egui::Color32::from_rgb(214, 92, 80),
            egui::Color32::from_rgb(255, 222, 214),
        ),
        StatusKind::Warning => (p.region, p.warn(), p.text),
        StatusKind::Success => (p.region, p.success(), p.text),
        StatusKind::Info | StatusKind::Busy => (p.region, p.hairline, p.text),
    };
    let (text, kind) = (msg.text.clone(), msg.kind);
    let mut dismiss = false;
    let shown = egui::Area::new(egui::Id::unique("status_toast"))
        .order(egui::Order::Middle)
        .fixed_pos(viewport.right_top() + egui::vec2(-12.0, 112.0))
        .pivot(egui::Align2::RIGHT_TOP)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0, stroke))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width((viewport.width() * 0.5).clamp(220.0, 520.0));
                    ui.horizontal(|ui| {
                        match kind {
                            StatusKind::Busy => {
                                ui.add(egui::Spinner::new().size(12.0));
                            }
                            StatusKind::Error | StatusKind::Warning => {
                                ui.label(egui::RichText::new("!").color(stroke).font(Type::Strong.font()));
                            }
                            StatusKind::Info | StatusKind::Success => {}
                        }
                        ui.add(egui::Label::new(egui::RichText::new(&text).color(text_col)).wrap());
                        if kind != StatusKind::Busy
                            && super::icon::icon_button(ui, super::icon::Icon::Close, "Dismiss").clicked()
                        {
                            dismiss = true;
                        }
                    });
                    extra(ui);
                });
        });
    if dismiss {
        *status = None;
    } else if shown.response.contains_pointer()
        && let Some(msg) = status.as_mut()
    {
        // Reading it or reaching for its buttons keeps it up.
        msg.at = Instant::now();
    }
}

/// A block-level notice (error box on a welcome card, warnings in a panel).
pub fn status_box(ui: &mut egui::Ui, kind: StatusKind, text: &str) {
    let p = palette();
    let color = kind.color(p);
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_cleanly() {
        assert_eq!(ValueFormat::PERCENT.show(0.455), "46%");
        assert_eq!(ValueFormat::plain(2).show(-0.001), "0.00");
        assert_eq!(ValueFormat::unit(1, " mm").show(35.0), "35.0 mm");
    }

    #[test]
    fn status_messages_expire() {
        let mut m = StatusMessage::success("Saved");
        assert!(!m.expired());
        m.at = Instant::now() - Duration::from_secs(6);
        assert!(m.expired());
        let mut busy = StatusMessage::busy("Loading");
        busy.at = Instant::now() - Duration::from_secs(600);
        assert!(!busy.expired() && busy.remaining().is_none());
        let p = Palette::for_id(super::super::theme::UiThemeId::StudioDark);
        assert_ne!(StatusKind::Error.color(p), StatusKind::Success.color(p));
    }

    #[test]
    fn widgets_lay_out_headless() {
        let ctx = egui::Context::default();
        super::super::theme::install_fonts(&ctx);
        let mut tab = 0;
        let mut seg = 1;
        let mut on = false;
        let mut text = "x".to_string();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            tab = tab_strip(ui, tab, &[(0, "One"), (1, "Two")]);
            section_label(ui, "Section");
            property(ui, "Key", "Value");
            segmented(ui, &mut seg, &[(0, "A"), (1, "B")]);
            toggle_row(ui, "Fog", &mut on);
            search_field(ui, &mut text, "Search");
            let mut toast = Some(StatusMessage::error("bad"));
            status_toast(ui.ctx(), ui.max_rect(), &mut toast);
            assert!(toast.is_some());
            status_box(ui, StatusKind::Warning, "careful");
        });
        out.textures_delta.clear();
        assert_eq!(tab, 0);
        assert_eq!(seg, 1);
    }
}

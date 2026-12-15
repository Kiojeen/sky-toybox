//! Studio widgets shared by both apps: tab strips, section headers, property
//! rows, list rows, segmented controls, toggles, floating cards and status
//! messages. All colours come from the active [`palette`].

use std::time::{Duration, Instant};

use super::theme::{Palette, palette};

/// Dock tab strip: flat tabs on the header colour, the current one raised to
/// the region colour with an accent underline. Returns the tab to show next.
pub fn tab_strip<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: T,
    tabs: &[(T, &str)],
) -> T {
    let p = palette();
    let mut next = current;
    let width = ui.available_width().floor().max(1.0);
    egui::Frame::new().fill(p.header).show(ui, |ui| {
        ui.set_max_width(width);
        ui.set_min_width(0.0);
        ui.horizontal(|ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.x = 0.0;
            for (value, label) in tabs {
                let selected = current == *value;
                let text_color = if selected { p.text } else { p.text_weak };
                let response = ui.add(
                    egui::Button::new(egui::RichText::new(*label).size(13.0).color(text_color))
                        .fill(if selected { p.region } else { p.header })
                        .stroke(egui::Stroke::NONE)
                        .corner_radius(0.0)
                        .min_size(egui::vec2(0.0, 26.0)),
                );
                if selected {
                    let rect = response.rect;
                    ui.painter().hline(
                        rect.x_range().shrink(6.0),
                        rect.bottom() - 1.0,
                        egui::Stroke::new(2.0, p.accent),
                    );
                }
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        response.rect,
                        0.0,
                        egui::Stroke::new(2.0, p.focus),
                        egui::StrokeKind::Inside,
                    );
                }
                if response.clicked() {
                    next = *value;
                }
            }
        });
    });
    next
}

/// Lays out `add` inside the remaining space minus `pad` on the left, top and right,
/// clipped so scroll areas stay inside the dock.
pub fn padded_body<R>(ui: &mut egui::Ui, pad: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let full = ui.available_rect_before_wrap();
    let inner = egui::Rect::from_min_max(
        full.min + egui::vec2(pad, pad),
        egui::pos2(full.max.x - pad, full.max.y),
    )
    .intersect(ui.clip_rect());
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
        // Keep scroll/paint inside the body — never widen clip to content height.
        ui.set_clip_rect(inner);
        add(ui)
    })
    .inner
}

/// Full-width section header bar.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    let p = palette();
    let width = ui.available_width().floor().max(1.0);
    ui.set_max_width(width);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.header);
    ui.painter().text(
        rect.left_center() + egui::vec2(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        p.text,
    );
}

/// One inspector row on the region colour with a hairline underneath.
pub fn property_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let p = palette();
    let margin = egui::Margin::symmetric(8, 5);
    // The frame's margin comes out of the row: content wider than this spills past the dock.
    let row_w = (ui.available_width() - margin.sum().x).max(1.0);
    let response = egui::Frame::new()
        .fill(p.region)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_max_width(row_w);
            ui.set_min_width(0.0);
            add(ui);
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom(),
        egui::Stroke::new(1.0, p.hairline),
    );
}

/// Width of the key column in [`property`] rows.
pub const PROPERTY_KEY_WIDTH: f32 = 90.0;

/// A `key: value` inspector row; long values wrap.
pub fn property(ui: &mut egui::Ui, key: &str, value: impl Into<egui::WidgetText>) {
    property_with(ui, key, |ui| {
        ui.add(egui::Label::new(value).wrap());
    });
}

/// A property row with a dimmed key and any widget(s) as the value.
pub fn property_with<R>(ui: &mut egui::Ui, key: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = palette();
    let mut out = None;
    property_row(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add_sized([PROPERTY_KEY_WIDTH, 18.0], egui::Label::new(egui::RichText::new(key).color(p.text_weak)).truncate());
            out = Some(add(ui));
        });
    });
    out.expect("property row ran")
}

/// A rounded list row (outliner, saved views): selection colour when selected.
pub fn list_row(ui: &mut egui::Ui, selected: bool, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let p = palette();
    let r = egui::Frame::new()
        .fill(if selected { p.select_bg } else { p.widget })
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(add);
        })
        .response;
    ui.add_space(2.0);
    r
}

/// Frame for toolbars and cards that float over the viewport.
pub fn floating_frame() -> egui::Frame {
    let p = palette();
    egui::Frame::new()
        .fill(p.window)
        .stroke(egui::Stroke::new(1.0, p.hairline))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(6, 6))
}

/// A card centred on `rect` (welcome, loading and empty states).
pub fn centered_card(ui: &mut egui::Ui, rect: egui::Rect, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(egui::Id::unique(("sky_core_card", id)))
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
    ui.label(egui::RichText::new(text).color(palette().text_weak).size(11.5))
}

/// Single-line search box with a clear button. Returns true when the text changed.
pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint_text: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let clear_w = if text.is_empty() { 0.0 } else { 30.0 };
        changed |= ui
            .add(egui::TextEdit::singleline(text).hint_text(hint_text).desired_width(ui.available_width() - clear_w))
            .changed();
        if !text.is_empty() && super::icon::icon_button(ui, super::icon::Icon::Close, "Clear").clicked() {
            text.clear();
            changed = true;
        }
    });
    changed
}

/// Segmented control: joined buttons, one selected. Returns true when `current` changed.
pub fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, current: &mut T, options: &[(T, &str)]) -> bool {
    let p = palette();
    let before = *current;
    egui::Frame::new()
        .fill(p.inset)
        .stroke(egui::Stroke::new(1.0, p.outline))
        .corner_radius(5.0)
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (value, label) in options {
                    let selected = *current == *value;
                    let text = egui::RichText::new(*label).color(if selected { p.text } else { p.text_weak });
                    let r = ui.add(
                        egui::Button::new(text)
                            .fill(if selected { p.select_bg } else { egui::Color32::TRANSPARENT })
                            .stroke(if selected { egui::Stroke::new(1.0, p.accent) } else { egui::Stroke::NONE })
                            .corner_radius(4.0)
                            .min_size(egui::vec2(0.0, 20.0)),
                    );
                    if r.clicked() {
                        *current = *value;
                    }
                }
            });
        });
    *current != before
}

/// An on/off switch.
pub fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let p = palette();
    let size = egui::vec2(2.0, 1.0) * ui.spacing().interact_size.y * 0.8;
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, ""));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        let radius = rect.height() * 0.5;
        let track = if *on { p.accent } else { p.widget };
        let stroke = if response.hovered() { p.focus } else { p.outline };
        ui.painter().rect(rect, radius, track, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        let knob = if *on { egui::Color32::WHITE } else { p.text_weak };
        ui.painter().circle_filled(egui::pos2(x, rect.center().y), radius * 0.72, knob);
    }
    response
}

/// `label ........ [switch]` in a property row. Returns true when toggled.
pub fn toggle_row(ui: &mut egui::Ui, label: &str, on: &mut bool) -> bool {
    let mut changed = false;
    property_row(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                changed = toggle_switch(ui, on).changed();
            });
        });
    });
    changed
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

/// Paints a status message in its kind's colour, with the full text on hover
/// (for status bars).
pub fn status_label(ui: &mut egui::Ui, msg: &StatusMessage) -> egui::Response {
    let color = msg.kind.color(palette());
    ui.add(egui::Label::new(egui::RichText::new(&msg.text).color(color)).truncate()).on_hover_text(&msg.text)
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
    let shown = egui::Area::new(egui::Id::unique("sky_core_status_toast"))
        .order(egui::Order::Middle)
        .fixed_pos(viewport.right_top() + egui::vec2(-12.0, 112.0))
        .pivot(egui::Align2::RIGHT_TOP)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0, stroke))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_max_width((viewport.width() * 0.5).clamp(220.0, 520.0));
                    ui.horizontal(|ui| {
                        match kind {
                            StatusKind::Busy => {
                                ui.add(egui::Spinner::new().size(12.0));
                            }
                            StatusKind::Error | StatusKind::Warning => {
                                ui.label(egui::RichText::new("!").strong().color(stroke).size(14.0));
                            }
                            StatusKind::Info | StatusKind::Success => {}
                        }
                        ui.add(egui::Label::new(egui::RichText::new(&text).size(12.0).color(text_col)).wrap());
                        if kind != StatusKind::Busy
                            && ui.add(egui::Button::new("×").frame(false).small()).on_hover_text("Dismiss").clicked()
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
            status_label(ui, &StatusMessage::info("hi"));
            let mut toast = Some(StatusMessage::error("bad"));
            status_toast(ui.ctx(), ui.max_rect(), &mut toast);
            assert!(toast.is_some());
            status_box(ui, StatusKind::Warning, "careful");
            list_row(ui, true, |ui| {
                ui.label("row");
            });
        });
        out.textures_delta.clear();
        assert_eq!(tab, 0);
        assert_eq!(seg, 1);
    }
}

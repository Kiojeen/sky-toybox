//! The look in use: live colour tokens, sizes, fonts and egui visuals.
//!
//! The colours themselves are in [`crate::palette`]. Call [`apply_scaled`] at start-up and whenever the
//! theme, text size or interface scale changes; everything else reads the
//! active palette through [`palette`] or the token functions.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

pub use super::palette::{Group, Palette, UiThemeId};
pub use super::widgets::{padded_body, property_row, section_label, tab_strip};

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);
/// 0x1RRGGBB when the user picked an accent of their own, else 0.
static ACCENT: AtomicU32 = AtomicU32::new(0);


pub fn set_active_theme(id: UiThemeId) {
    ACTIVE_THEME.store(id as u8, Ordering::Relaxed);
}

pub fn active_theme() -> UiThemeId {
    UiThemeId::from_u8(ACTIVE_THEME.load(Ordering::Relaxed))
}

pub fn palette() -> Palette {
    let p = Palette::for_id(active_theme());
    match ACCENT.load(Ordering::Relaxed) {
        0 => p,
        c => p.with_accent([(c >> 16) as u8, (c >> 8) as u8, c as u8]),
    }
}

/// An accent instead of the theme's own, for every theme. Takes effect with [`apply_scaled`].
pub fn set_accent(rgb: Option<[u8; 3]>) {
    let packed = rgb.map_or(0, |[r, g, b]| 0x100_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b));
    ACCENT.store(packed, Ordering::Relaxed);
}

// Live theme tokens — these follow the active palette (do not hardcode dark RGB).
#[inline]
pub fn window() -> egui::Color32 {
    palette().window
}
#[inline]
pub fn region() -> egui::Color32 {
    palette().region
}
#[inline]
pub fn header() -> egui::Color32 {
    palette().header
}
#[inline]
pub fn inset() -> egui::Color32 {
    palette().inset
}
#[inline]
pub fn widget_hover() -> egui::Color32 {
    palette().widget_hover
}
#[inline]
pub fn hairline() -> egui::Color32 {
    palette().hairline
}
#[inline]
pub fn outline() -> egui::Color32 {
    palette().outline
}
#[inline]
pub fn text() -> egui::Color32 {
    palette().text
}
#[inline]
pub fn text_weak() -> egui::Color32 {
    palette().text_weak
}
#[inline]
pub fn accent() -> egui::Color32 {
    palette().accent
}
#[inline]
pub fn focus() -> egui::Color32 {
    palette().focus
}

/// Corner radius of controls and floating cards with a mouse. Panels and docks have square corners.
pub const RADIUS: u8 = 4;
/// The same on a phone, where controls are larger.
const ROUND: u8 = 10;

thread_local!(static SOFT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Corner radius of controls and floating cards in the window as it is now.
pub fn radius() -> u8 {
    if soft() { ROUND } else { RADIUS }
}

/// Whether [`soften`] is on.
pub fn soft() -> bool {
    SOFT.get()
}

/// The height of buttons, fields and property rows in the window as it is now.
pub fn control() -> f32 {
    if soft() { 34.0 } else { height::CONTROL }
}

/// The height of a row of a list in the window as it is now.
pub fn row() -> f32 {
    if soft() { 40.0 } else { height::ROW }
}

/// Has controls look and measure as on a phone, or as on a computer.
pub fn soften(ctx: &egui::Context, on: bool) {
    SOFT.set(on);
    let id = egui::Id::unique("soft-style");
    if ctx.data(|d| d.get_temp(id)) != Some(on) {
        ctx.data_mut(|d| d.insert_temp(id, on));
        ctx.all_styles_mut(shape);
    }
}

/// What of the style depends on [`soften`].
fn shape(style: &mut egui::Style) {
    let soft = soft();
    style.visuals = visuals_for(palette());
    let s = &mut style.spacing;
    s.button_padding = if soft { egui::vec2(12.0, 6.0) } else { egui::vec2(10.0, 3.0) };
    s.interact_size.y = control();
    s.item_spacing = egui::vec2(space::S, if soft { 6.0 } else { space::XS });
    s.menu_margin = egui::Margin::same(if soft { 10 } else { 6 });
}

/// Spacing steps, in points. Gaps and paddings use only these.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Heights shared by every control and row, in points.
pub mod height {
    /// Buttons, fields, sliders, property rows.
    pub const CONTROL: f32 = 24.0;
    /// Rows of a selectable list.
    pub const ROW: f32 = 28.0;
    /// Dock tabs and section headers.
    pub const HEADER: f32 = 28.0;
}

/// The heavier weight, for titles and the odd value that must stand out.
pub fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name("semibold".into())
}

/// The typeface the game sets its words in (Lato, light, as its font list names it), for showing
/// them as the game does; `bold` is the weight it uses for `<b>`.
pub fn game_type(bold: bool) -> egui::FontFamily {
    egui::FontFamily::Name(if bold { "game-bold" } else { "game" }.into())
}

/// The type scale. Sizes are relative to the body size from Preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    /// Units, counters, meta lines: body - 2.
    Caption,
    /// Everything else.
    Body,
    /// Section headers, names of things: body, semibold.
    Strong,
    /// Dialog and page headings: body + 4, semibold.
    Title,
    /// The name of a section on a phone: body + 7, semibold.
    Head,
    /// Pages one begins on: body + 15, semibold.
    Display,
}

static BODY_SIZE: AtomicU8 = AtomicU8::new(13);

impl Type {
    pub fn font(self) -> egui::FontId {
        let body = f32::from(BODY_SIZE.load(Ordering::Relaxed));
        match self {
            Self::Caption => egui::FontId::proportional((body - 2.0).max(10.0)),
            Self::Body => egui::FontId::proportional(body),
            Self::Strong => egui::FontId::new(body, semibold()),
            Self::Title => egui::FontId::new(body + 4.0, semibold()),
            Self::Head => egui::FontId::new(body + 7.0, semibold()),
            Self::Display => egui::FontId::new(body + 15.0, semibold()),
        }
    }

    pub fn text(self, s: impl Into<String>) -> egui::RichText {
        egui::RichText::new(s).font(self.font())
    }

    /// The same in the weak text colour.
    pub fn weak(self, s: impl Into<String>) -> egui::RichText {
        self.text(s).color(palette().text_weak)
    }
}

/// The heavier weight of the interface font, as a file.
pub const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf");

/// Installs the app's fonts. Once per context, before the first frame.
pub fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(FontData::from_static(bytes)));
    };
    add("plex", include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"));
    add("plex-semibold", SEMIBOLD);
    add("mono", include_bytes!("../assets/fonts/JetBrainsMono.ttf"));
    add("lato-light", include_bytes!("../assets/fonts/Lato-Light.ttf"));
    add("lato", include_bytes!("../assets/fonts/Lato-Regular.ttf"));
    fonts.families.insert(FontFamily::Proportional, vec!["plex".into(), "mono".into()]);
    fonts.families.insert(game_type(false), vec!["lato-light".into(), "plex".into()]);
    fonts.families.insert(game_type(true), vec!["lato".into(), "plex".into()]);
    fonts.families.insert(semibold(), vec!["plex-semibold".into(), "plex".into()]);
    fonts.families.insert(FontFamily::Monospace, vec!["mono".into(), "plex".into()]);
    ctx.set_fonts(fonts);
}

pub fn apply_scaled(ctx: &egui::Context, font_size: f32, ui_scale: f32, theme: UiThemeId) {
    set_active_theme(theme);
    BODY_SIZE.store(font_size.clamp(11.0, 18.0).round() as u8, Ordering::Relaxed);
    ctx.set_zoom_factor(ui_scale.clamp(0.75, 2.0));
    ctx.all_styles_mut(|style| {
        // Nothing eases open: panels, menus and switches are at their final size at once.
        style.animation_time = 0.0;
        shape(style);
        let s = &mut style.spacing;
        s.icon_width = 16.0;
        s.icon_width_inner = 10.0;
        s.icon_spacing = 6.0;
        s.combo_width = 96.0;
        s.window_margin = egui::Margin::same(16);
        s.tooltip_width = 320.0;
        // Lists slide under a finger, so the bar only has to show how far.
        s.scroll.bar_width = if phone::HERE { 4.0 } else { 8.0 };
        s.scroll.floating = false;
        s.scroll.bar_inner_margin = 4.0;
        s.scroll.bar_outer_margin = 0.0;
        s.scroll.handle_min_length = 24.0;
        s.scroll.foreground_color = false;
        for (name, font) in [
            (egui::TextStyle::Heading, Type::Title.font()),
            (egui::TextStyle::Body, Type::Body.font()),
            (egui::TextStyle::Button, Type::Body.font()),
            (egui::TextStyle::Small, Type::Caption.font()),
            (egui::TextStyle::Monospace, egui::FontId::monospace((font_size - 1.0).clamp(11.0, 17.0))),
        ] {
            style.text_styles.insert(name, font);
        }
    });
}

fn widget(
    fill: egui::Color32,
    stroke: egui::Color32,
    text: egui::Color32,
    radius: u8,
) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: egui::Stroke::new(1.0, stroke),
        corner_radius: egui::CornerRadius::same(radius),
        fg_stroke: egui::Stroke::new(1.0, text),
        expansion: 0.0,
    }
}

/// egui visuals for a palette (what [`apply_scaled`] installs).
pub fn visuals_for(p: Palette) -> egui::Visuals {
    let mut visuals = if p.is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.dark_mode = !p.is_light();
    visuals.override_text_color = Some(p.text);
    visuals.weak_text_color = Some(p.text_weak);
    visuals.widgets.noninteractive = widget(p.region, p.hairline, p.text, 0);
    visuals.widgets.inactive = widget(p.widget, egui::Color32::TRANSPARENT, p.text, radius());
    visuals.widgets.hovered = widget(p.widget_hover, egui::Color32::TRANSPARENT, p.text, radius());
    visuals.widgets.active = widget(p.widget_active, p.focus, p.text, radius());
    visuals.widgets.open = widget(p.widget_hover, p.accent, p.text, radius());
    visuals.selection.bg_fill = p.select_bg;
    visuals.selection.stroke = egui::Stroke::new(1.0, p.text);
    visuals.hyperlink_color = p.accent;
    visuals.faint_bg_color = p.header;
    visuals.extreme_bg_color = p.inset;
    visuals.text_edit_bg_color = Some(p.inset);
    visuals.code_bg_color = p.inset;
    visuals.warn_fg_color = p.warn();
    visuals.error_fg_color = p.error();
    visuals.window_corner_radius = egui::CornerRadius::same(radius());
    visuals.window_fill = p.region;
    visuals.window_stroke = egui::Stroke::new(1.0, p.hairline);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: egui::Color32::from_black_alpha(if p.is_light() { 36 } else { 120 }),
    };
    visuals.window_highlight_topmost = false;
    visuals.menu_corner_radius = egui::CornerRadius::same(radius());
    visuals.panel_fill = p.window;
    visuals.popup_shadow = visuals.window_shadow;
    visuals.text_cursor.stroke = egui::Stroke::new(1.5, p.focus);
    visuals.slider_trailing_fill = true;
    visuals.interact_cursor = None;
    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_theme_round_trips() {
        set_active_theme(UiThemeId::WarmEmber);
        assert_eq!(active_theme(), UiThemeId::WarmEmber);
        assert_eq!(palette().accent, Palette::for_id(UiThemeId::WarmEmber).accent);
        set_active_theme(UiThemeId::StudioDark);
    }
}

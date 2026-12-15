//! The Studio theme: ten palettes, live colour tokens and egui visuals.
//!
//! This is Sky Kid Studio's original theme, shared so Sky Map Loader and Sky Kid
//! Studio look the same. Call [`apply_scaled`] at start-up and whenever the
//! theme, text size or interface scale changes; everything else reads the
//! active palette through [`palette`] or the token functions.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

pub use super::widgets::{padded_body, property_row, section_label, tab_strip};

/// The ten Studio palettes. Stored in prefs by variant name (`"StudioDark"`).
///
/// Reading is lenient so older and newer prefs of either app load: the names
/// `"Dark"` / `"Light"` (Sky Kid Studio's two-theme builds) map to Studio Dark /
/// Paper Light, and any unknown name falls back to Studio Dark instead of
/// failing the whole prefs file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[repr(u8)]
pub enum UiThemeId {
    #[default]
    StudioDark = 0,
    SoftNight = 1,
    CoolGraphite = 2,
    WarmEmber = 3,
    HighContrast = 4,
    Blender = 5,
    PaperLight = 6,
    SkyDay = 7,
    SlateLight = 8,
    NordFrost = 9,
}

impl UiThemeId {
    pub const ALL: [UiThemeId; 10] = [
        UiThemeId::StudioDark,
        UiThemeId::SoftNight,
        UiThemeId::CoolGraphite,
        UiThemeId::WarmEmber,
        UiThemeId::HighContrast,
        UiThemeId::Blender,
        UiThemeId::PaperLight,
        UiThemeId::SkyDay,
        UiThemeId::SlateLight,
        UiThemeId::NordFrost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::StudioDark => "Studio Dark",
            Self::SoftNight => "Soft Night",
            Self::CoolGraphite => "Cool Graphite",
            Self::WarmEmber => "Warm Ember",
            Self::HighContrast => "High Contrast",
            Self::Blender => "Blender",
            Self::PaperLight => "Paper Light",
            Self::SkyDay => "Sky Day",
            Self::SlateLight => "Slate Light",
            Self::NordFrost => "Nord Frost",
        }
    }

    /// The stored name (`"StudioDark"`), as serde writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::StudioDark => "StudioDark",
            Self::SoftNight => "SoftNight",
            Self::CoolGraphite => "CoolGraphite",
            Self::WarmEmber => "WarmEmber",
            Self::HighContrast => "HighContrast",
            Self::Blender => "Blender",
            Self::PaperLight => "PaperLight",
            Self::SkyDay => "SkyDay",
            Self::SlateLight => "SlateLight",
            Self::NordFrost => "NordFrost",
        }
    }

    /// Reads a stored theme name, including the names other builds wrote.
    pub fn from_name(name: &str) -> Self {
        if let Some(id) = Self::ALL.into_iter().find(|id| id.name() == name) {
            return id;
        }
        match name.to_ascii_lowercase().as_str() {
            "light" => Self::PaperLight,
            _ => Self::ALL
                .into_iter()
                .find(|id| id.name().eq_ignore_ascii_case(name) || id.label().eq_ignore_ascii_case(name))
                .unwrap_or_default(),
        }
    }

    pub fn is_light(self) -> bool {
        Palette::for_id(self).is_light()
    }

    fn from_u8(v: u8) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or_default()
    }
}

impl<'de> Deserialize<'de> for UiThemeId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Anything that is not a known name (including non-strings) falls back to the default.
        let value = serde_json::Value::deserialize(d)?;
        Ok(value.as_str().map(Self::from_name).unwrap_or_default())
    }
}

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);


#[derive(Clone, Copy)]
pub struct Palette {
    pub window: egui::Color32,
    pub region: egui::Color32,
    pub header: egui::Color32,
    pub inset: egui::Color32,
    pub widget: egui::Color32,
    pub widget_hover: egui::Color32,
    pub widget_active: egui::Color32,
    pub hairline: egui::Color32,
    pub outline: egui::Color32,
    pub text: egui::Color32,
    pub text_weak: egui::Color32,
    pub select_bg: egui::Color32,
    pub accent: egui::Color32,
    pub focus: egui::Color32,
}

impl Palette {
    /// Light paper/day themes — chrome icons and egui base visuals flip for contrast.
    pub fn is_light(self) -> bool {
        let [r, g, b, _] = self.region.to_array();
        (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000 > 160
    }

    /// Tint for toolbar / dock chrome icons (not outfit item icons).
    pub fn chrome_icon_rgb(self) -> [u8; 3] {
        let c = self.text;
        [c.r(), c.g(), c.b()]
    }

    pub fn chrome_icon_selected_rgb(self) -> [u8; 3] {
        if self.is_light() {
            let c = self.accent;
            [c.r(), c.g(), c.b()]
        } else {
            [255, 224, 150]
        }
    }

    pub fn chrome_icon_muted_rgb(self) -> [u8; 3] {
        let c = self.text_weak;
        [c.r(), c.g(), c.b()]
    }

    /// Alternating / open-folder wash that stays readable on light and dark.
    pub fn row_wash(self) -> egui::Color32 {
        if self.is_light() {
            egui::Color32::from_rgba_unmultiplied(
                self.header.r(),
                self.header.g(),
                self.header.b(),
                160,
            )
        } else {
            egui::Color32::from_rgba_unmultiplied(40, 48, 62, 70)
        }
    }

    pub fn tile_bg(self, selected: bool, hovered: bool) -> egui::Color32 {
        if selected {
            self.select_bg
        } else if hovered {
            self.widget_hover
        } else {
            self.widget
        }
    }

    pub fn tile_stroke(self, selected: bool, hovered: bool) -> egui::Stroke {
        if selected {
            egui::Stroke::new(1.5, self.accent)
        } else if hovered {
            egui::Stroke::new(1.0, self.focus)
        } else {
            egui::Stroke::new(1.0, self.hairline)
        }
    }

    /// The accent under the pointer.
    pub fn accent_hover(self) -> egui::Color32 {
        self.accent.lerp_to_gamma(self.text, 0.16)
    }

    /// Text and icons on the accent colour.
    pub fn on_accent(self) -> egui::Color32 {
        let [r, g, b, _] = self.accent.to_array();
        let luma = (u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114) / 1000;
        if luma > 120 { egui::Color32::from_rgb(12, 18, 26) } else { egui::Color32::WHITE }
    }

    /// Text colour for warnings, readable on this palette.
    pub fn warn(self) -> egui::Color32 {
        if self.is_light() { egui::Color32::from_rgb(160, 104, 20) } else { egui::Color32::from_rgb(214, 168, 92) }
    }

    /// Text colour for errors, readable on this palette.
    pub fn error(self) -> egui::Color32 {
        if self.is_light() { egui::Color32::from_rgb(178, 52, 52) } else { egui::Color32::from_rgb(214, 112, 112) }
    }

    /// Text colour for confirmations ("Saved ..."), readable on this palette.
    pub fn success(self) -> egui::Color32 {
        if self.is_light() { egui::Color32::from_rgb(40, 124, 64) } else { egui::Color32::from_rgb(126, 196, 138) }
    }

    pub fn for_id(id: UiThemeId) -> Self {
        match id {
            UiThemeId::StudioDark => Self {
                window: egui::Color32::from_rgb(14, 15, 17),
                region: egui::Color32::from_rgb(23, 24, 27),
                header: egui::Color32::from_rgb(30, 32, 36),
                inset: egui::Color32::from_rgb(14, 15, 17),
                widget: egui::Color32::from_rgb(40, 42, 47),
                widget_hover: egui::Color32::from_rgb(51, 54, 60),
                widget_active: egui::Color32::from_rgb(60, 64, 71),
                hairline: egui::Color32::from_rgb(42, 45, 51),
                outline: egui::Color32::from_rgb(34, 36, 41),
                text: egui::Color32::from_rgb(230, 232, 237),
                text_weak: egui::Color32::from_rgb(152, 157, 168),
                select_bg: egui::Color32::from_rgb(37, 63, 94),
                accent: egui::Color32::from_rgb(92, 148, 208),
                focus: egui::Color32::from_rgb(162, 202, 242),
            },
            UiThemeId::SoftNight => Self {
                window: egui::Color32::from_rgb(14, 16, 22),
                region: egui::Color32::from_rgb(26, 30, 40),
                header: egui::Color32::from_rgb(34, 40, 54),
                inset: egui::Color32::from_rgb(16, 18, 26),
                widget: egui::Color32::from_rgb(44, 50, 66),
                widget_hover: egui::Color32::from_rgb(54, 62, 82),
                widget_active: egui::Color32::from_rgb(62, 72, 94),
                hairline: egui::Color32::from_rgb(52, 60, 78),
                outline: egui::Color32::from_rgb(18, 20, 28),
                text: egui::Color32::from_rgb(228, 232, 244),
                text_weak: egui::Color32::from_rgb(148, 156, 176),
                select_bg: egui::Color32::from_rgb(48, 72, 118),
                accent: egui::Color32::from_rgb(120, 168, 232),
                focus: egui::Color32::from_rgb(180, 210, 255),
            },
            UiThemeId::CoolGraphite => Self {
                window: egui::Color32::from_rgb(10, 12, 14),
                region: egui::Color32::from_rgb(22, 26, 28),
                header: egui::Color32::from_rgb(32, 38, 40),
                inset: egui::Color32::from_rgb(12, 14, 16),
                widget: egui::Color32::from_rgb(40, 46, 48),
                widget_hover: egui::Color32::from_rgb(50, 58, 60),
                widget_active: egui::Color32::from_rgb(58, 66, 68),
                hairline: egui::Color32::from_rgb(48, 56, 58),
                outline: egui::Color32::from_rgb(10, 12, 14),
                text: egui::Color32::from_rgb(220, 228, 230),
                text_weak: egui::Color32::from_rgb(140, 152, 156),
                select_bg: egui::Color32::from_rgb(36, 78, 82),
                accent: egui::Color32::from_rgb(88, 186, 178),
                focus: egui::Color32::from_rgb(150, 220, 214),
            },
            UiThemeId::WarmEmber => Self {
                window: egui::Color32::from_rgb(16, 12, 10),
                region: egui::Color32::from_rgb(28, 22, 18),
                header: egui::Color32::from_rgb(40, 32, 26),
                inset: egui::Color32::from_rgb(18, 14, 12),
                widget: egui::Color32::from_rgb(50, 40, 32),
                widget_hover: egui::Color32::from_rgb(62, 50, 40),
                widget_active: egui::Color32::from_rgb(70, 56, 44),
                hairline: egui::Color32::from_rgb(64, 48, 38),
                outline: egui::Color32::from_rgb(18, 12, 10),
                text: egui::Color32::from_rgb(240, 230, 218),
                text_weak: egui::Color32::from_rgb(168, 148, 128),
                select_bg: egui::Color32::from_rgb(92, 54, 36),
                accent: egui::Color32::from_rgb(214, 140, 84),
                focus: egui::Color32::from_rgb(240, 186, 130),
            },
            UiThemeId::HighContrast => Self {
                window: egui::Color32::from_rgb(0, 0, 0),
                region: egui::Color32::from_rgb(8, 8, 8),
                header: egui::Color32::from_rgb(18, 18, 18),
                inset: egui::Color32::from_rgb(0, 0, 0),
                widget: egui::Color32::from_rgb(28, 28, 28),
                widget_hover: egui::Color32::from_rgb(48, 48, 48),
                widget_active: egui::Color32::from_rgb(64, 64, 64),
                hairline: egui::Color32::from_rgb(90, 90, 90),
                outline: egui::Color32::from_rgb(0, 0, 0),
                text: egui::Color32::from_rgb(255, 255, 255),
                text_weak: egui::Color32::from_rgb(200, 200, 200),
                select_bg: egui::Color32::from_rgb(0, 80, 160),
                accent: egui::Color32::from_rgb(80, 180, 255),
                focus: egui::Color32::from_rgb(255, 220, 80),
            },
            // Blender-like dark UI: charcoal panels, muted blue selection.
            UiThemeId::Blender => Self {
                window: egui::Color32::from_rgb(30, 30, 30),
                region: egui::Color32::from_rgb(47, 47, 47),
                header: egui::Color32::from_rgb(56, 56, 56),
                inset: egui::Color32::from_rgb(24, 24, 24),
                widget: egui::Color32::from_rgb(66, 66, 66),
                widget_hover: egui::Color32::from_rgb(78, 78, 78),
                widget_active: egui::Color32::from_rgb(88, 88, 88),
                hairline: egui::Color32::from_rgb(28, 28, 28),
                outline: egui::Color32::from_rgb(18, 18, 18),
                text: egui::Color32::from_rgb(220, 220, 220),
                text_weak: egui::Color32::from_rgb(150, 150, 150),
                select_bg: egui::Color32::from_rgb(71, 114, 179),
                accent: egui::Color32::from_rgb(71, 114, 179),
                focus: egui::Color32::from_rgb(145, 185, 240),
            },
            UiThemeId::PaperLight => Self {
                window: egui::Color32::from_rgb(244, 244, 242),
                region: egui::Color32::from_rgb(252, 252, 250),
                header: egui::Color32::from_rgb(232, 232, 228),
                inset: egui::Color32::from_rgb(236, 236, 232),
                widget: egui::Color32::from_rgb(224, 224, 220),
                widget_hover: egui::Color32::from_rgb(212, 212, 206),
                widget_active: egui::Color32::from_rgb(200, 200, 194),
                hairline: egui::Color32::from_rgb(198, 198, 190),
                outline: egui::Color32::from_rgb(180, 180, 172),
                text: egui::Color32::from_rgb(28, 28, 26),
                text_weak: egui::Color32::from_rgb(98, 98, 92),
                select_bg: egui::Color32::from_rgb(196, 214, 236),
                accent: egui::Color32::from_rgb(56, 112, 176),
                focus: egui::Color32::from_rgb(40, 90, 150),
            },
            UiThemeId::SkyDay => Self {
                window: egui::Color32::from_rgb(228, 238, 248),
                region: egui::Color32::from_rgb(242, 248, 255),
                header: egui::Color32::from_rgb(210, 226, 242),
                inset: egui::Color32::from_rgb(220, 232, 244),
                widget: egui::Color32::from_rgb(200, 218, 236),
                widget_hover: egui::Color32::from_rgb(186, 208, 230),
                widget_active: egui::Color32::from_rgb(172, 198, 224),
                hairline: egui::Color32::from_rgb(168, 192, 216),
                outline: egui::Color32::from_rgb(150, 176, 204),
                text: egui::Color32::from_rgb(22, 36, 52),
                text_weak: egui::Color32::from_rgb(72, 96, 120),
                select_bg: egui::Color32::from_rgb(164, 204, 236),
                accent: egui::Color32::from_rgb(48, 124, 188),
                focus: egui::Color32::from_rgb(28, 96, 160),
            },
            UiThemeId::SlateLight => Self {
                window: egui::Color32::from_rgb(232, 234, 238),
                region: egui::Color32::from_rgb(246, 247, 250),
                header: egui::Color32::from_rgb(220, 224, 230),
                inset: egui::Color32::from_rgb(226, 230, 236),
                widget: egui::Color32::from_rgb(210, 214, 222),
                widget_hover: egui::Color32::from_rgb(198, 204, 214),
                widget_active: egui::Color32::from_rgb(186, 194, 206),
                hairline: egui::Color32::from_rgb(176, 182, 194),
                outline: egui::Color32::from_rgb(160, 168, 180),
                text: egui::Color32::from_rgb(24, 28, 36),
                text_weak: egui::Color32::from_rgb(88, 96, 110),
                select_bg: egui::Color32::from_rgb(180, 196, 220),
                accent: egui::Color32::from_rgb(64, 108, 168),
                focus: egui::Color32::from_rgb(40, 80, 140),
            },
            UiThemeId::NordFrost => Self {
                window: egui::Color32::from_rgb(46, 52, 64),
                region: egui::Color32::from_rgb(59, 66, 82),
                header: egui::Color32::from_rgb(67, 76, 94),
                inset: egui::Color32::from_rgb(40, 46, 58),
                widget: egui::Color32::from_rgb(76, 86, 106),
                widget_hover: egui::Color32::from_rgb(86, 98, 120),
                widget_active: egui::Color32::from_rgb(94, 108, 132),
                hairline: egui::Color32::from_rgb(76, 86, 106),
                outline: egui::Color32::from_rgb(36, 42, 54),
                text: egui::Color32::from_rgb(236, 239, 244),
                text_weak: egui::Color32::from_rgb(180, 190, 206),
                select_bg: egui::Color32::from_rgb(94, 129, 172),
                accent: egui::Color32::from_rgb(136, 192, 208),
                focus: egui::Color32::from_rgb(163, 190, 140),
            },
        }
    }
}

pub fn set_active_theme(id: UiThemeId) {
    ACTIVE_THEME.store(id as u8, Ordering::Relaxed);
}

pub fn active_theme() -> UiThemeId {
    UiThemeId::from_u8(ACTIVE_THEME.load(Ordering::Relaxed))
}

pub fn palette() -> Palette {
    Palette::for_id(active_theme())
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

/// Corner radius of controls and floating cards. Panels and docks have square corners.
pub const RADIUS: u8 = 4;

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
    /// The Home page only: body + 15, semibold.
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
    fonts.families.insert(FontFamily::Proportional, vec!["plex".into(), "mono".into()]);
    fonts.families.insert(semibold(), vec!["plex-semibold".into(), "plex".into()]);
    fonts.families.insert(FontFamily::Monospace, vec!["mono".into(), "plex".into()]);
    ctx.set_fonts(fonts);
}

pub fn apply_scaled(ctx: &egui::Context, font_size: f32, ui_scale: f32, theme: UiThemeId) {
    set_active_theme(theme);
    BODY_SIZE.store(font_size.clamp(11.0, 18.0).round() as u8, Ordering::Relaxed);
    ctx.set_zoom_factor(ui_scale.clamp(0.75, 2.0));
    let p = Palette::for_id(theme);
    ctx.all_styles_mut(|style| {
        // Nothing eases open: panels, menus and switches are at their final size at once.
        style.animation_time = 0.0;
        style.visuals = visuals_for(p);
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(space::S, space::XS);
        s.button_padding = egui::vec2(10.0, 3.0);
        s.interact_size.y = height::CONTROL;
        s.icon_width = 16.0;
        s.icon_width_inner = 10.0;
        s.icon_spacing = 6.0;
        s.combo_width = 96.0;
        s.menu_margin = egui::Margin::same(6);
        s.window_margin = egui::Margin::same(16);
        s.tooltip_width = 320.0;
        s.scroll.bar_width = 8.0;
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

pub fn region_frame() -> egui::Frame {
    let p = palette();
    egui::Frame::new()
        .fill(p.region)
        .stroke(egui::Stroke::new(1.0, p.hairline))
}

pub fn header_frame() -> egui::Frame {
    let p = palette();
    egui::Frame::new()
        .fill(p.header)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .stroke(egui::Stroke::new(1.0, p.hairline))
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
    visuals.widgets.inactive = widget(p.widget, egui::Color32::TRANSPARENT, p.text, RADIUS);
    visuals.widgets.hovered = widget(p.widget_hover, egui::Color32::TRANSPARENT, p.text, RADIUS);
    visuals.widgets.active = widget(p.widget_active, p.focus, p.text, RADIUS);
    visuals.widgets.open = widget(p.widget_hover, p.accent, p.text, RADIUS);
    visuals.selection.bg_fill = p.select_bg;
    visuals.selection.stroke = egui::Stroke::new(1.0, p.text);
    visuals.hyperlink_color = p.accent;
    visuals.faint_bg_color = p.header;
    visuals.extreme_bg_color = p.inset;
    visuals.text_edit_bg_color = Some(p.inset);
    visuals.code_bg_color = p.inset;
    visuals.warn_fg_color = p.warn();
    visuals.error_fg_color = p.error();
    visuals.window_corner_radius = egui::CornerRadius::same(RADIUS);
    visuals.window_fill = p.region;
    visuals.window_stroke = egui::Stroke::new(1.0, p.hairline);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: egui::Color32::from_black_alpha(if p.is_light() { 36 } else { 120 }),
    };
    visuals.window_highlight_topmost = false;
    visuals.menu_corner_radius = egui::CornerRadius::same(RADIUS);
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
    fn theme_names_from_both_apps_load() {
        for (name, want) in [
            ("StudioDark", UiThemeId::StudioDark),
            ("Blender", UiThemeId::Blender),
            ("NordFrost", UiThemeId::NordFrost),
            ("PaperLight", UiThemeId::PaperLight),
            ("SkyDay", UiThemeId::SkyDay),
            ("SlateLight", UiThemeId::SlateLight),
            ("Light", UiThemeId::PaperLight),
            ("Dark", UiThemeId::StudioDark),
            ("SomethingNew", UiThemeId::StudioDark),
        ] {
            let parsed: UiThemeId = serde_json::from_str(&format!("\"{name}\"")).unwrap();
            assert_eq!(parsed, want, "{name}");
        }
        let parsed: UiThemeId = serde_json::from_str("3").unwrap();
        assert_eq!(parsed, UiThemeId::StudioDark);
        for id in UiThemeId::ALL {
            assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{}\"", id.name()));
            assert_eq!(UiThemeId::from_u8(id as u8), id);
        }
    }

    #[test]
    fn light_and_dark_palettes() {
        assert!(!UiThemeId::StudioDark.is_light());
        assert!(UiThemeId::PaperLight.is_light());
        assert!(UiThemeId::SkyDay.is_light());
        assert!(!UiThemeId::NordFrost.is_light());
    }

    #[test]
    fn active_theme_round_trips() {
        set_active_theme(UiThemeId::WarmEmber);
        assert_eq!(active_theme(), UiThemeId::WarmEmber);
        assert_eq!(palette().accent, Palette::for_id(UiThemeId::WarmEmber).accent);
        set_active_theme(UiThemeId::StudioDark);
    }
}

//! Every theme's colours, and the names they are stored under.

use serde::{Deserialize, Serialize};

/// The themes. Stored in prefs by variant name (`"StudioDark"`); new ones go at the end.
///
/// Reading is lenient so prefs of other builds load: `"Dark"` and `"Light"` (Sky Kid Studio's
/// first themes) map to Studio Dark and Paper Light, and an unknown name falls back to Studio
/// Dark instead of failing the whole file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[repr(u8)]
pub enum UiThemeId {
    #[default]
    StudioDark,
    SoftNight,
    CoolGraphite,
    WarmEmber,
    HighContrast,
    Blender,
    PaperLight,
    ClearDay,
    SlateLight,
    NordFrost,
    PureBlack,
    IsleOfDawn,
    DaylightPrairie,
    HiddenForest,
    ValleyOfTriumph,
    GoldenWasteland,
    VaultOfKnowledge,
    EyeOfEden,
    CherryBlossom,
    StrawberryMilk,
    LavenderDream,
    PeachSorbet,
    Bubblegum,
    RoseGold,
    BerryNight,
    MermaidLagoon,
    DeepOcean,
    Aurora,
    RoyalPurple,
    Crimson,
    MintCream,
}

/// How the themes are sorted in Preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Dark,
    Light,
    /// Pinks and pastels.
    Sweet,
    /// Named after places in the game and coloured like them.
    Realm,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Dark, Group::Light, Group::Sweet, Group::Realm];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Sweet => "Sweet",
            Self::Realm => "Realms",
        }
    }

    pub fn themes(self) -> impl Iterator<Item = UiThemeId> {
        THEMES.iter().filter(move |t| t.group == self).map(|t| t.id)
    }
}

/// Contrast of two opaque colours, 1 to 21 (WCAG).
fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
    let luma = |c: egui::Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luma(a), luma(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

struct Theme {
    id: UiThemeId,
    name: &'static str,
    label: &'static str,
    group: Group,
    /// 0xRRGGBB in the order of [`Palette`]'s fields, window to focus.
    tones: [u32; 14],
}

/// In the order of [`UiThemeId`].
static THEMES: [Theme; 31] = [
    Theme { id: UiThemeId::StudioDark, name: "StudioDark", label: "Studio Dark", group: Group::Dark, tones: STUDIO_DARK },
    Theme { id: UiThemeId::SoftNight, name: "SoftNight", label: "Soft Night", group: Group::Dark, tones: SOFT_NIGHT },
    Theme { id: UiThemeId::CoolGraphite, name: "CoolGraphite", label: "Cool Graphite", group: Group::Dark, tones: COOL_GRAPHITE },
    Theme { id: UiThemeId::WarmEmber, name: "WarmEmber", label: "Warm Ember", group: Group::Dark, tones: WARM_EMBER },
    Theme { id: UiThemeId::HighContrast, name: "HighContrast", label: "High Contrast", group: Group::Dark, tones: HIGH_CONTRAST },
    Theme { id: UiThemeId::Blender, name: "Blender", label: "Blender", group: Group::Dark, tones: BLENDER },
    Theme { id: UiThemeId::PaperLight, name: "PaperLight", label: "Paper Light", group: Group::Light, tones: PAPER_LIGHT },
    Theme { id: UiThemeId::ClearDay, name: "ClearDay", label: "Clear Day", group: Group::Light, tones: CLEAR_DAY },
    Theme { id: UiThemeId::SlateLight, name: "SlateLight", label: "Slate Light", group: Group::Light, tones: SLATE_LIGHT },
    Theme { id: UiThemeId::NordFrost, name: "NordFrost", label: "Nord Frost", group: Group::Dark, tones: NORD_FROST },
    Theme { id: UiThemeId::PureBlack, name: "PureBlack", label: "Pure Black", group: Group::Dark, tones: PURE_BLACK },
    Theme { id: UiThemeId::IsleOfDawn, name: "IsleOfDawn", label: "Isle of Dawn", group: Group::Realm, tones: ISLE_OF_DAWN },
    Theme { id: UiThemeId::DaylightPrairie, name: "DaylightPrairie", label: "Daylight Prairie", group: Group::Realm, tones: DAYLIGHT_PRAIRIE },
    Theme { id: UiThemeId::HiddenForest, name: "HiddenForest", label: "Hidden Forest", group: Group::Realm, tones: HIDDEN_FOREST },
    Theme { id: UiThemeId::ValleyOfTriumph, name: "ValleyOfTriumph", label: "Valley of Triumph", group: Group::Realm, tones: VALLEY_OF_TRIUMPH },
    Theme { id: UiThemeId::GoldenWasteland, name: "GoldenWasteland", label: "Golden Wasteland", group: Group::Realm, tones: GOLDEN_WASTELAND },
    Theme { id: UiThemeId::VaultOfKnowledge, name: "VaultOfKnowledge", label: "Vault of Knowledge", group: Group::Realm, tones: VAULT_OF_KNOWLEDGE },
    Theme { id: UiThemeId::EyeOfEden, name: "EyeOfEden", label: "Eye of Eden", group: Group::Realm, tones: EYE_OF_EDEN },
    Theme { id: UiThemeId::CherryBlossom, name: "CherryBlossom", label: "Cherry Blossom", group: Group::Sweet, tones: CHERRY_BLOSSOM },
    Theme { id: UiThemeId::StrawberryMilk, name: "StrawberryMilk", label: "Strawberry Milk", group: Group::Sweet, tones: STRAWBERRY_MILK },
    Theme { id: UiThemeId::LavenderDream, name: "LavenderDream", label: "Lavender Dream", group: Group::Sweet, tones: LAVENDER_DREAM },
    Theme { id: UiThemeId::PeachSorbet, name: "PeachSorbet", label: "Peach Sorbet", group: Group::Sweet, tones: PEACH_SORBET },
    Theme { id: UiThemeId::Bubblegum, name: "Bubblegum", label: "Bubblegum", group: Group::Sweet, tones: BUBBLEGUM },
    Theme { id: UiThemeId::RoseGold, name: "RoseGold", label: "Rose Gold", group: Group::Sweet, tones: ROSE_GOLD },
    Theme { id: UiThemeId::BerryNight, name: "BerryNight", label: "Berry Night", group: Group::Sweet, tones: BERRY_NIGHT },
    Theme { id: UiThemeId::MermaidLagoon, name: "MermaidLagoon", label: "Mermaid Lagoon", group: Group::Sweet, tones: MERMAID_LAGOON },
    Theme { id: UiThemeId::DeepOcean, name: "DeepOcean", label: "Deep Ocean", group: Group::Dark, tones: DEEP_OCEAN },
    Theme { id: UiThemeId::Aurora, name: "Aurora", label: "Aurora", group: Group::Dark, tones: AURORA },
    Theme { id: UiThemeId::RoyalPurple, name: "RoyalPurple", label: "Royal Purple", group: Group::Dark, tones: ROYAL_PURPLE },
    Theme { id: UiThemeId::Crimson, name: "Crimson", label: "Crimson", group: Group::Dark, tones: CRIMSON },
    Theme { id: UiThemeId::MintCream, name: "MintCream", label: "Mint Cream", group: Group::Light, tones: MINT_CREAM },
];

impl UiThemeId {
    fn theme(self) -> &'static Theme {
        &THEMES[self as usize]
    }

    pub fn all() -> impl Iterator<Item = UiThemeId> {
        THEMES.iter().map(|t| t.id)
    }

    pub fn label(self) -> &'static str {
        self.theme().label
    }

    /// The stored name (`"StudioDark"`), as serde writes it.
    pub fn name(self) -> &'static str {
        self.theme().name
    }

    /// Reads a stored theme name, including the names other builds wrote.
    pub fn from_name(name: &str) -> Self {
        match name {
            "Light" | "light" => return Self::PaperLight,
            "SkyDay" => return Self::ClearDay,
            _ => {}
        }
        let same = |t: &&Theme| t.name.eq_ignore_ascii_case(name) || t.label.eq_ignore_ascii_case(name);
        THEMES.iter().find(same).map(|t| t.id).unwrap_or_default()
    }

    pub fn is_light(self) -> bool {
        Palette::for_id(self).is_light()
    }

    pub(crate) fn from_u8(v: u8) -> Self {
        THEMES.get(v as usize).map(|t| t.id).unwrap_or_default()
    }
}

impl<'de> Deserialize<'de> for UiThemeId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Anything that is not a known name (including non-strings) falls back to the default.
        let value = serde_json::Value::deserialize(d)?;
        Ok(value.as_str().map(Self::from_name).unwrap_or_default())
    }
}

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

    /// The same theme about another accent, made light or dark enough to read on its panels.
    pub fn with_accent(self, [r, g, b]: [u8; 3]) -> Self {
        let light = self.is_light();
        let mut accent = egui::Color32::from_rgb(r, g, b);
        for _ in 0..12 {
            if contrast(accent, self.region) >= 3.2 {
                break;
            }
            accent = accent.lerp_to_gamma(if light { egui::Color32::BLACK } else { egui::Color32::WHITE }, 0.12);
        }
        // As much of it behind selected rows as their text stands.
        let wash = |k: f32| self.region.lerp_to_gamma(accent, k);
        let most = [0.32, 0.28, 0.24, 0.2, 0.16].into_iter().find(|k| contrast(wash(*k), self.text) >= 4.5);
        Self {
            accent,
            focus: accent.lerp_to_gamma(self.text, if light { 0.35 } else { 0.4 }),
            select_bg: wash(most.unwrap_or(0.12)),
            ..self
        }
    }

    pub fn for_id(id: UiThemeId) -> Self {
        let c = id.theme().tones.map(|v| egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8));
        let [window, region, header, inset, widget, widget_hover, widget_active, hairline, outline, text, text_weak, select_bg, accent, focus] = c;
        Self {
            window,
            region,
            header,
            inset,
            widget,
            widget_hover,
            widget_active,
            hairline,
            outline,
            text,
            text_weak,
            select_bg,
            accent,
            focus,
        }
    }
}

const STUDIO_DARK: [u32; 14] = [
    0x0e0f11, 0x17181b, 0x1e2024, 0x0e0f11, 0x282a2f, 0x33363c, 0x3c4047,
    0x2a2d33, 0x222429, 0xe6e8ed, 0x989da8, 0x253f5e, 0x5c94d0, 0xa2caf2,
];
const SOFT_NIGHT: [u32; 14] = [
    0x0e1016, 0x1a1e28, 0x222836, 0x10121a, 0x2c3242, 0x363e52, 0x3e485e,
    0x343c4e, 0x12141c, 0xe4e8f4, 0x949cb0, 0x304876, 0x78a8e8, 0xb4d2ff,
];
const COOL_GRAPHITE: [u32; 14] = [
    0x0a0c0e, 0x161a1c, 0x202628, 0x0c0e10, 0x282e30, 0x323a3c, 0x3a4244,
    0x30383a, 0x0a0c0e, 0xdce4e6, 0x8c989c, 0x244e52, 0x58bab2, 0x96dcd6,
];
const WARM_EMBER: [u32; 14] = [
    0x100c0a, 0x1c1612, 0x28201a, 0x120e0c, 0x322820, 0x3e3228, 0x46382c,
    0x403026, 0x120c0a, 0xf0e6da, 0xa89480, 0x5c3624, 0xd68c54, 0xf0ba82,
];
const HIGH_CONTRAST: [u32; 14] = [
    0x000000, 0x080808, 0x121212, 0x000000, 0x1c1c1c, 0x303030, 0x404040,
    0x5a5a5a, 0x000000, 0xffffff, 0xc8c8c8, 0x0050a0, 0x50b4ff, 0xffdc50,
];
const BLENDER: [u32; 14] = [
    0x1e1e1e, 0x2f2f2f, 0x383838, 0x181818, 0x424242, 0x4e4e4e, 0x585858,
    0x1c1c1c, 0x121212, 0xdcdcdc, 0x969696, 0x4772b3, 0x4772b3, 0x91b9f0,
];
const PAPER_LIGHT: [u32; 14] = [
    0xf4f4f2, 0xfcfcfa, 0xe8e8e4, 0xecece8, 0xe0e0dc, 0xd4d4ce, 0xc8c8c2,
    0xc6c6be, 0xb4b4ac, 0x1c1c1a, 0x62625c, 0xc4d6ec, 0x3870b0, 0x285a96,
];
const CLEAR_DAY: [u32; 14] = [
    0xe4eef8, 0xf2f8ff, 0xd2e2f2, 0xdce8f4, 0xc8daec, 0xbad0e6, 0xacc6e0,
    0xa8c0d8, 0x96b0cc, 0x162434, 0x486078, 0xa4ccec, 0x307cbc, 0x1c60a0,
];
const SLATE_LIGHT: [u32; 14] = [
    0xe8eaee, 0xf6f7fa, 0xdce0e6, 0xe2e6ec, 0xd2d6de, 0xc6ccd6, 0xbac2ce,
    0xb0b6c2, 0xa0a8b4, 0x181c24, 0x58606e, 0xb4c4dc, 0x406ca8, 0x28508c,
];
const NORD_FROST: [u32; 14] = [
    0x2e3440, 0x3b4252, 0x434c5e, 0x282e3a, 0x4c566a, 0x566278, 0x5e6c84,
    0x4c566a, 0x242a36, 0xeceff4, 0xb4bece, 0x5e81ac, 0x88c0d0, 0xa3be8c,
];
const PURE_BLACK: [u32; 14] = [
    0x000000, 0x0a0a0b, 0x121214, 0x000000, 0x1d1d20, 0x2a2a2e, 0x36363b,
    0x242428, 0x1a1a1d, 0xededf0, 0x96969e, 0x26364d, 0x8fb7ff, 0xc4d9ff,
];
const ISLE_OF_DAWN: [u32; 14] = [
    0xefe4d2, 0xfaf3e6, 0xecdfca, 0xf0e6d4, 0xe6d7be, 0xdccaac, 0xd1bc9a,
    0xd6c4a6, 0xc4b08f, 0x3a2c1c, 0x7d6a52, 0xf0d3a0, 0xb06a1e, 0x8a4e10,
];
const DAYLIGHT_PRAIRIE: [u32; 14] = [
    0xdfeadb, 0xf0f7ec, 0xd3e3cd, 0xe0ecdb, 0xcbdec4, 0xbcd3b4, 0xadc7a4,
    0xb4ccab, 0x9cb892, 0x1d3020, 0x57705a, 0xb4dcb0, 0x2f7d46, 0x1e6234,
];
const HIDDEN_FOREST: [u32; 14] = [
    0x0b1412, 0x13201d, 0x1a2a26, 0x0c1613, 0x22362f, 0x2c453c, 0x365348,
    0x243a33, 0x1a2b26, 0xdfeee6, 0x8fab9f, 0x1f5547, 0x5fd0a6, 0xa5ecd0,
];
const VALLEY_OF_TRIUMPH: [u32; 14] = [
    0x1d1220, 0x2b1c2e, 0x39253b, 0x1f1421, 0x472f48, 0x573a57, 0x654465,
    0x4a3049, 0x38243a, 0xfbe9e4, 0xc3a2aa, 0x7a3b4e, 0xff9a76, 0xffc4a6,
];
const GOLDEN_WASTELAND: [u32; 14] = [
    0x121510, 0x1d211a, 0x282d22, 0x141711, 0x343a2b, 0x424936, 0x4e5640,
    0x3a4030, 0x292e22, 0xece9d6, 0xa7a78c, 0x5b5426, 0xd9b44a, 0xf3d88c,
];
const VAULT_OF_KNOWLEDGE: [u32; 14] = [
    0x0d0f24, 0x161934, 0x1f2346, 0x0f1129, 0x2a2f5c, 0x363c73, 0x414887,
    0x2d3263, 0x20244a, 0xe6e8ff, 0x9da3d3, 0x3a3f96, 0x8fa2ff, 0xc4ccff,
];
const EYE_OF_EDEN: [u32; 14] = [
    0x0e0808, 0x1a1010, 0x261617, 0x100909, 0x341e1f, 0x43282a, 0x513133,
    0x3c2325, 0x2a1819, 0xf5e4e1, 0xb59591, 0x6a2326, 0xf0604f, 0xffa899,
];const CHERRY_BLOSSOM: [u32; 14] = [
    0xfbe9ef, 0xfff6f9, 0xfadce6, 0xfbeaf0, 0xf6d0dd, 0xf0bfd0, 0xe9adc3,
    0xefc3d2, 0xdfa5ba, 0x42202f, 0x8d5c70, 0xfcacc9, 0xd6417d, 0xa82660,
];
const STRAWBERRY_MILK: [u32; 14] = [
    0xfdeeea, 0xfffaf7, 0xfbe0da, 0xfcefeb, 0xf8d5cf, 0xf2c4bd, 0xeab2aa,
    0xf0c8c1, 0xdeaaa2, 0x452522, 0x8e615c, 0xfdb5b4, 0xd94a55, 0xab2c3a,
];
const LAVENDER_DREAM: [u32; 14] = [
    0xece6f8, 0xf8f5fe, 0xe0d7f3, 0xede7f9, 0xd6caee, 0xc8b9e6, 0xb9a8dd,
    0xcbbde6, 0xae9cd3, 0x2c2145, 0x6d5f91, 0xd7c6fa, 0x7a4fd0, 0x5a32ab,
];
const PEACH_SORBET: [u32; 14] = [
    0xfdebdd, 0xfff8f1, 0xfbdcc7, 0xfcede1, 0xf8cfb5, 0xf2bd9e, 0xeaab88,
    0xefc5aa, 0xdca883, 0x43291c, 0x8b6450, 0xfdbd93, 0xcf5a2c, 0xa03f18,
];
const BUBBLEGUM: [u32; 14] = [
    0x1f1024, 0x301a38, 0x41244a, 0x221228, 0x4e2c58, 0x60376b, 0x70427c,
    0x53305e, 0x3c2146, 0xffe9fb, 0xcf9fca, 0x7d2f74, 0xff7ad1, 0xffb3e6,
];
const ROSE_GOLD: [u32; 14] = [
    0x1d1416, 0x2b1f22, 0x3a2a2d, 0x201619, 0x47343a, 0x574047, 0x664c53,
    0x4b373c, 0x35262a, 0xfbeae6, 0xc3a09f, 0x6f3f48, 0xeda69b, 0xffd0c4,
];
const BERRY_NIGHT: [u32; 14] = [
    0x180a17, 0x271225, 0x371a34, 0x1b0c1a, 0x44223f, 0x552c4f, 0x65365e,
    0x492545, 0x32182f, 0xfde6f3, 0xc091b1, 0x7b1f55, 0xff5c9e, 0xff9fc8,
];
const MERMAID_LAGOON: [u32; 14] = [
    0x0d1a26, 0x152838, 0x1e374a, 0x101e2b, 0x24425a, 0x2e536e, 0x386381,
    0x28475e, 0x1b3347, 0xe6faff, 0x92b8c9, 0x5b3f86, 0x7fe3d4, 0xffb0dc,
];
const DEEP_OCEAN: [u32; 14] = [
    0x07121f, 0x0d1e31, 0x142a42, 0x091625, 0x1b3553, 0x244367, 0x2d517a,
    0x1f3a58, 0x12263b, 0xe2f0ff, 0x8dabc9, 0x14507d, 0x3db2f5, 0x93d8ff,
];
const AURORA: [u32; 14] = [
    0x0b1020, 0x141b30, 0x1d2742, 0x0e1426, 0x253253, 0x2f4067, 0x394e7b,
    0x293659, 0x1a2340, 0xe8f2ff, 0x98a8cb, 0x1c5a63, 0x4fe0b0, 0xc69cff,
];
const ROYAL_PURPLE: [u32; 14] = [
    0x130d20, 0x20172f, 0x2c2140, 0x161025, 0x382a52, 0x463566, 0x54417a,
    0x3b2d56, 0x291e3c, 0xefe7ff, 0xa899c8, 0x4d2f8c, 0xb48cff, 0xd9c3ff,
];
const CRIMSON: [u32; 14] = [
    0x140a0c, 0x211215, 0x2f1a1e, 0x180c0f, 0x3c2227, 0x4c2b32, 0x5b353d,
    0x41252b, 0x2c181c, 0xfde8e8, 0xbd9599, 0x741c2c, 0xf2536a, 0xffa0ac,
];
const MINT_CREAM: [u32; 14] = [
    0xe2f3ec, 0xf3fbf7, 0xd3ebe0, 0xe4f4ed, 0xc7e3d6, 0xb6d8c9, 0xa5cdbb,
    0xb4d6c7, 0x98c2b0, 0x17332a, 0x4e7466, 0xaee4cf, 0x14805f, 0x0b6047,
];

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
            ("SkyDay", UiThemeId::ClearDay),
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
        for id in UiThemeId::all() {
            assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{}\"", id.name()));
            assert_eq!(UiThemeId::from_u8(id as u8), id);
        }
    }

    #[test]
    fn light_and_dark_palettes() {
        assert!(!UiThemeId::StudioDark.is_light());
        assert!(UiThemeId::PaperLight.is_light());
        assert!(UiThemeId::ClearDay.is_light());
        assert!(!UiThemeId::NordFrost.is_light());
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        for id in UiThemeId::all() {
            let p = Palette::for_id(id);
            for (what, back) in [("panel", p.region), ("header", p.header)] {
                assert!(contrast(p.text, back) >= 7.0, "{id:?} text on {what}: {}", contrast(p.text, back));
                assert!(contrast(p.text_weak, back) >= 3.6, "{id:?} weak text on {what}: {}", contrast(p.text_weak, back));
            }
            assert!(contrast(p.on_accent(), p.accent) >= 3.0, "{id:?} on accent: {}", contrast(p.on_accent(), p.accent));
            for rgb in [[255, 255, 255], [0, 0, 0], [255, 92, 158], [250, 220, 60]] {
                let a = p.with_accent(rgb);
                assert!(contrast(a.accent, p.region) >= 2.8, "{id:?} with accent {rgb:?}");
                assert!(contrast(p.text, a.select_bg) >= 4.5, "{id:?} selected with {rgb:?}: {}", contrast(p.text, a.select_bg));
            }
        }
    }
}

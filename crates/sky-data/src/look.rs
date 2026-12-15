//! Render styles, backdrops and light: how a scene looks, independent of the renderer.

use glam::Vec3;
/// Look of the kid and the frame: per-material shading in `avatar.wgsl` plus, for most
/// styles, a screen-space pass (`post.wgsl`) over the whole frame (kid, set and sky) for
/// outlines, halftones, brush strokes, paper, pixels, scanlines and glow.
///
/// The discriminant is the id the shaders and exporters use; ids 0..=22 are the original 23
/// styles and never change. Saved values go through [`RenderStyle::from_name`], so ids, variant
/// names and labels from every earlier version still load.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum RenderStyle {
    /// The game's own look: wrap-lit textures with the sky's colour in the shadows.
    #[default]
    SkyOriginal = 0,
    /// A three-tone toon ramp, a bright rim and thin colour-matched outlines; the set in bands.
    CelToon = 1,
    /// Lifted pastel colours, airy shadows and a soft pastel sky.
    SoftPastel = 2,
    /// Crisp key light and specular on a dark seamless studio sweep.
    StudioPbr = 3,
    /// A low sun behind the kid: a hot golden rim, deep shadows and a warm graded frame.
    GoldenRim = 4,
    /// A luminous azure-and-gold spirit with a blue glow in a moonlit frame.
    SpiritGlow = 5,
    /// Everything in one matte sculpting clay so the shapes read.
    ClaySculpt = 6,
    /// Saturated cel bands, a thick rim light and clean outlines under a bright cartoon sky.
    FortniteHero = 7,
    /// Hand-painted planes, brush-stroke texture, warm/teal split toning and inked contours.
    ArcanePainterly = 8,
    /// Ben-Day halftone dots, CMYK misregistration, hatched shadows and bold ink outlines.
    SpiderVerseComic = 9,
    /// Crisp two-tone cel shading, a warm terminator, a bright rim and fine lines.
    AnimeCel = 10,
    /// Soft opaque gouache: warm pastels, flattened brushwork and paper grain.
    GhibliGouache = 11,
    /// Flat colour fills and thick black outlines.
    Cartoon2D = 12,
    /// Graphite hatching and pencil lines on paper.
    Sketch = 13,
    /// Pencil lines and coloured-pencil hatching over flat colour on paper.
    SketchColor = 14,
    /// High-contrast black and white with a hard key, film grain and a vignette.
    Noir = 15,
    /// A dark frame lit by glowing neon edges.
    NeonPop = 16,
    /// Soft washes that pool at the edges, wobbly lines and grainy paper.
    Watercolor = 17,
    /// Chunky low-resolution pixels, a small palette and a dark outline.
    PixelArt = 18,
    /// Thick oil paint (a Kuwahara filter) with impasto ridges on canvas.
    OilPaint = 19,
    /// Sumi-e: grey ink washes that bleed into rice paper, with brush contours.
    InkWash = 20,
    /// An old curved tube: scanlines, an RGB mask, colour fringes and glow.
    RetroCrt = 21,
    /// Separate ribbons of thick paint on every surface, as in the Dear Van Gogh season.
    VanGogh = 22,
    /// Clean product-shot lighting: soft key, neutral fill, a bright rim on a light sweep.
    SoftStudio = 23,
    /// The game's colours with solid black shadow shapes and bold ink contours.
    InkOutline = 24,
    /// Pastel colours, a warm glowing rim and soft bloom.
    DreamyGlow = 25,
}

/// Sections of the style picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderStyleGroup {
    Game,
    ToonAnime,
    Painterly,
    SketchInk,
    RetroFx,
}

impl RenderStyleGroup {
    pub const ALL: [RenderStyleGroup; 5] =
        [Self::Game, Self::ToonAnime, Self::Painterly, Self::SketchInk, Self::RetroFx];

    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "Game & studio",
            Self::ToonAnime => "Toon & anime",
            Self::Painterly => "Painterly",
            Self::SketchInk => "Sketch & ink",
            Self::RetroFx => "Retro & FX",
        }
    }
}

impl RenderStyle {
    /// Every style, in picker order (grouped by [`RenderStyle::group`]).
    pub const ALL: [RenderStyle; 26] = [
        RenderStyle::SkyOriginal,
        RenderStyle::SoftStudio,
        RenderStyle::StudioPbr,
        RenderStyle::GoldenRim,
        RenderStyle::SoftPastel,
        RenderStyle::SpiritGlow,
        RenderStyle::ClaySculpt,
        RenderStyle::CelToon,
        RenderStyle::AnimeCel,
        RenderStyle::FortniteHero,
        RenderStyle::Cartoon2D,
        RenderStyle::SpiderVerseComic,
        RenderStyle::ArcanePainterly,
        RenderStyle::GhibliGouache,
        RenderStyle::Watercolor,
        RenderStyle::OilPaint,
        RenderStyle::VanGogh,
        RenderStyle::Sketch,
        RenderStyle::SketchColor,
        RenderStyle::InkOutline,
        RenderStyle::InkWash,
        RenderStyle::Noir,
        RenderStyle::PixelArt,
        RenderStyle::RetroCrt,
        RenderStyle::NeonPop,
        RenderStyle::DreamyGlow,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SkyOriginal => "Sky Original",
            Self::CelToon => "Cel / Toon",
            Self::SoftPastel => "Soft Pastel",
            Self::StudioPbr => "Studio PBR",
            Self::GoldenRim => "Golden Rim",
            Self::SpiritGlow => "Spirit Glow",
            Self::ClaySculpt => "Clay Sculpt",
            Self::FortniteHero => "Fortnite Hero",
            Self::ArcanePainterly => "Arcane Painterly",
            Self::SpiderVerseComic => "Spider-Verse Ink",
            Self::AnimeCel => "Anime / Genshin",
            Self::GhibliGouache => "Ghibli Gouache",
            Self::Cartoon2D => "Cartoon 2D",
            Self::Sketch => "Sketch",
            Self::SketchColor => "Sketch Color",
            Self::Noir => "Noir",
            Self::NeonPop => "Neon Pop",
            Self::Watercolor => "Watercolor",
            Self::PixelArt => "Pixel Art",
            Self::OilPaint => "Oil Paint",
            Self::InkWash => "Ink Wash",
            Self::RetroCrt => "Retro CRT",
            Self::VanGogh => "Van Gogh",
            Self::SoftStudio => "Soft Studio",
            Self::InkOutline => "Ink Outline",
            Self::DreamyGlow => "Dreamy Glow",
        }
    }

    /// One line for the style picker.
    pub fn description(self) -> &'static str {
        match self {
            Self::SkyOriginal => "The game's own shading and colours.",
            Self::CelToon => "Three-tone toon ramp, bright rim, thin lines; the set in flat bands.",
            Self::SoftPastel => "Lifted pastel colours, airy shadows and a pastel sky.",
            Self::StudioPbr => "Crisp key light and specular on a dark studio sweep.",
            Self::GoldenRim => "Low sun behind the kid: a hot golden rim and a warm grade.",
            Self::SpiritGlow => "A luminous azure-and-gold spirit glowing in moonlight.",
            Self::ClaySculpt => "Matte sculpting clay, so shapes and folds read clearly.",
            Self::FortniteHero => "Saturated cel bands, thick rim light, clean bright cartoon sky.",
            Self::ArcanePainterly => "Hand-painted brushwork, warm/teal split toning, inked contours.",
            Self::SpiderVerseComic => "Ben-Day dots, misprinted colour, hatched shadows, bold ink.",
            Self::AnimeCel => "Crisp two-tone cel shading, bright rim, fine lines, soft bloom.",
            Self::GhibliGouache => "Soft gouache in warm pastels with painted clouds and paper grain.",
            Self::Cartoon2D => "Flat colour fills and thick black outlines.",
            Self::Sketch => "Graphite hatching and pencil lines on paper.",
            Self::SketchColor => "Pencil lines and coloured-pencil hatching over flat colour.",
            Self::Noir => "High-contrast black and white with film grain.",
            Self::NeonPop => "A dark frame lit by glowing neon edges.",
            Self::Watercolor => "Soft washes, pooled edges and paper grain.",
            Self::PixelArt => "Chunky pixels, a small palette and a dark outline.",
            Self::OilPaint => "Thick oil paint with impasto ridges on canvas.",
            Self::InkWash => "Sumi-e grey ink washes bleeding into rice paper.",
            Self::RetroCrt => "Curved tube, scanlines, RGB mask, colour fringes and glow.",
            Self::VanGogh => "Thick strokes of real paint, like the Dear Van Gogh season.",
            Self::SoftStudio => "Soft key, neutral fill and a bright rim, like a product shot.",
            Self::InkOutline => "The game's colours with black shadow shapes and bold ink lines.",
            Self::DreamyGlow => "Pastel colours with a warm glowing rim and bloom.",
        }
    }

    /// Section of the style picker.
    pub fn group(self) -> RenderStyleGroup {
        match self {
            Self::SkyOriginal
            | Self::SoftStudio
            | Self::StudioPbr
            | Self::GoldenRim
            | Self::SoftPastel
            | Self::SpiritGlow
            | Self::ClaySculpt => RenderStyleGroup::Game,
            Self::CelToon | Self::AnimeCel | Self::FortniteHero | Self::Cartoon2D | Self::SpiderVerseComic => {
                RenderStyleGroup::ToonAnime
            }
            Self::ArcanePainterly | Self::GhibliGouache | Self::Watercolor | Self::OilPaint | Self::VanGogh => {
                RenderStyleGroup::Painterly
            }
            Self::Sketch | Self::SketchColor | Self::InkOutline | Self::InkWash | Self::Noir => {
                RenderStyleGroup::SketchInk
            }
            Self::PixelArt | Self::RetroCrt | Self::NeonPop | Self::DreamyGlow => RenderStyleGroup::RetroFx,
        }
    }

    /// Stable id: the variant name. This is what [`Serialize`](serde::Serialize) writes.
    pub fn name(self) -> &'static str {
        match self {
            Self::SkyOriginal => "SkyOriginal",
            Self::CelToon => "CelToon",
            Self::SoftPastel => "SoftPastel",
            Self::StudioPbr => "StudioPbr",
            Self::GoldenRim => "GoldenRim",
            Self::SpiritGlow => "SpiritGlow",
            Self::ClaySculpt => "ClaySculpt",
            Self::FortniteHero => "FortniteHero",
            Self::ArcanePainterly => "ArcanePainterly",
            Self::SpiderVerseComic => "SpiderVerseComic",
            Self::AnimeCel => "AnimeCel",
            Self::GhibliGouache => "GhibliGouache",
            Self::Cartoon2D => "Cartoon2D",
            Self::Sketch => "Sketch",
            Self::SketchColor => "SketchColor",
            Self::Noir => "Noir",
            Self::NeonPop => "NeonPop",
            Self::Watercolor => "Watercolor",
            Self::PixelArt => "PixelArt",
            Self::OilPaint => "OilPaint",
            Self::InkWash => "InkWash",
            Self::RetroCrt => "RetroCrt",
            Self::VanGogh => "VanGogh",
            Self::SoftStudio => "SoftStudio",
            Self::InkOutline => "InkOutline",
            Self::DreamyGlow => "DreamyGlow",
        }
    }

    /// Shader / exporter id (the discriminant).
    pub fn id(self) -> u32 {
        self as u32
    }

    /// The style with shader id `id`.
    pub fn from_id(id: u32) -> Option<RenderStyle> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Accepts any saved form from any version: a variant name (`"SpiderVerseComic"`), a label
    /// (`"Spider-Verse Ink"`), a numeric id (the 23 original styles kept theirs), or a name from
    /// the short-lived ten-style list (`"CelShaded"`, `"Pencil Sketch"`, `"Pixel"`, …).
    pub fn from_name(name: &str) -> Option<RenderStyle> {
        let norm = |t: &str| -> String {
            t.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect()
        };
        let key = norm(name);
        if key.is_empty() {
            return None;
        }
        if let Some(s) = Self::ALL.into_iter().find(|s| norm(s.name()) == key || norm(s.label()) == key) {
            return Some(s);
        }
        let style = match key.as_str() {
            // The ten-style list (names and labels) and loose spellings.
            "sky" | "skyoriginal" | "original" => Self::SkyOriginal,
            "celshaded" | "cel" | "toon" => Self::CelToon,
            "pencilsketch" | "pencil" => Self::Sketch,
            "pixel" => Self::PixelArt,
            "clay" => Self::ClaySculpt,
            "watercolorwash" | "watercolour" | "watercolourwash" => Self::Watercolor,
            "anime" | "genshin" => Self::AnimeCel,
            "spiderverse" | "spiderverseink" | "comic" => Self::SpiderVerseComic,
            "arcane" | "leagueoflegends" | "painterly" => Self::ArcanePainterly,
            "ghibli" | "gouache" => Self::GhibliGouache,
            "fortnite" => Self::FortniteHero,
            "crt" | "retro" => Self::RetroCrt,
            "studio" => Self::SoftStudio,
            "dreamy" | "glow" => Self::DreamyGlow,
            "ink" => Self::InkOutline,
            _ => return key.parse::<u32>().ok().and_then(Self::from_id),
        };
        Some(style)
    }

    /// Whether the frame is built from separate brush strokes.
    pub fn painted_in_strokes(self) -> bool {
        self == Self::VanGogh
    }

    /// Whether the frame goes through the screen-space pass.
    pub fn needs_post(self) -> bool {
        self != Self::SkyOriginal
    }
}

impl serde::Serialize for RenderStyle {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> serde::Deserialize<'de> for RenderStyle {
    /// Never fails on an unknown or retired name: it falls back to Sky (Original).
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
        let style = match &v {
            serde_json::Value::String(s) => RenderStyle::from_name(s),
            serde_json::Value::Number(n) => RenderStyle::from_name(&n.to_string()),
            _ => None,
        };
        Ok(style.unwrap_or_default())
    }
}

/// Fill behind the scene, for the viewport and for captures alike.
///
/// Colours are sRGB in 0..=1, exactly what lands in the image (styles never recolour a
/// Solid or Gradient backdrop, so a green screen stays keyable). Set it with
/// the `background` field.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize, Default)]
#[serde(tag = "mode")]
pub enum BackgroundMode {
    /// The lighting preset's sky gradient (and any loaded set), stylised by the render style.
    #[default]
    Environment,
    /// One flat colour.
    Solid { color: [f32; 3] },
    /// Vertical gradient from `top` to `bottom`.
    Gradient { top: [f32; 3], bottom: [f32; 3] },
    /// No backdrop: captures get real alpha (straight, not premultiplied, in the RGBA8 output).
    /// The interactive viewport shows a checkerboard instead.
    Transparent,
}

impl BackgroundMode {
    /// Shader id: 0 environment, 1 solid, 2 gradient, 3 transparent.
    pub fn id(self) -> f32 {
        match self {
            Self::Environment => 0.0,
            Self::Solid { .. } => 1.0,
            Self::Gradient { .. } => 2.0,
            Self::Transparent => 3.0,
        }
    }
    pub fn colors(self) -> ([f32; 3], [f32; 3]) {
        match self {
            Self::Solid { color } => (color, color),
            Self::Gradient { top, bottom } => (top, bottom),
            _ => ([0.0; 3], [0.0; 3]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LightingPreset {
    #[default]
    AutoFromMap,
    DaylightPrairie,
    GoldenSunset,
    StarlightVault,
    StudioNeutral,
}

/// Light adjustments made from the viewport, layered over a [`LightingPreset`].
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LightRig {
    /// Aim the key light by hand instead of taking the preset's direction.
    pub custom_direction: bool,
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    /// Key light strength.
    pub key: f32,
    /// Key light colour (sRGB 0..=1); `None` keeps the preset's.
    pub key_color: Option<[f32; 3]>,
    /// Sky and ground fill strength.
    pub fill: f32,
    /// Rim (back) light strength, as a multiple of the preset's rim. 0 turns it off.
    pub rim: f32,
    /// Rim light colour (sRGB 0..=1); `None` keeps the preset's.
    pub rim_color: Option<[f32; 3]>,
    pub exposure: f32,
}

impl Default for LightRig {
    fn default() -> Self {
        Self {
            custom_direction: false,
            azimuth_deg: 40.0,
            elevation_deg: 46.0,
            key: 1.0,
            key_color: None,
            fill: 1.0,
            rim: 1.0,
            rim_color: None,
            exposure: 1.0,
        }
    }
}

impl LightRig {
    /// Direction toward the key light. Azimuth 0 lights the kid's face (which looks down -Z).
    pub fn direction(&self) -> Vec3 {
        let az = self.azimuth_deg.to_radians();
        let el = self.elevation_deg.clamp(-10.0, 89.0).to_radians();
        Vec3::new(-az.sin() * el.cos(), el.sin(), -az.cos() * el.cos())
    }
}

/// Everything a [`LightingPreset`] decides. Colours are sRGB 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightSetup {
    /// Direction toward the key light.
    pub key_dir: [f32; 3],
    pub key_color: [f32; 3],
    pub sky_top: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub ground: [f32; 3],
    pub rim_color: [f32; 3],
    /// Rim strength before [`LightRig::rim`].
    pub rim: f32,
    /// Exposure before [`LightRig::exposure`].
    pub exposure: f32,
}

impl LightingPreset {
    pub const ALL: [LightingPreset; 5] = [
        LightingPreset::AutoFromMap,
        LightingPreset::DaylightPrairie,
        LightingPreset::GoldenSunset,
        LightingPreset::StarlightVault,
        LightingPreset::StudioNeutral,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::AutoFromMap => "Map Matched",
            Self::DaylightPrairie => "Daylight Prairie",
            Self::GoldenSunset => "Golden Sunset",
            Self::StarlightVault => "Starlight Vault",
            Self::StudioNeutral => "Studio Neutral",
        }
    }

    /// Stable id (the variant name), as serde writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::AutoFromMap => "AutoFromMap",
            Self::DaylightPrairie => "DaylightPrairie",
            Self::GoldenSunset => "GoldenSunset",
            Self::StarlightVault => "StarlightVault",
            Self::StudioNeutral => "StudioNeutral",
        }
    }

    /// Variant name or label, any case.
    pub fn from_name(name: &str) -> Option<LightingPreset> {
        let norm = |t: &str| -> String {
            t.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect()
        };
        let key = norm(name);
        Self::ALL
            .into_iter()
            .find(|p| norm(p.name()) == key || norm(p.label()) == key)
    }

    /// `(key_dir, key_color, sky_top, sky_horizon, ground)` of [`Self::setup`].
    pub fn colors(self, map_atmo: &MapAtmosphere) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let s = self.setup(map_atmo);
        (s.key_dir, s.key_color, s.sky_top, s.sky_horizon, s.ground)
    }

    pub fn setup(self, map_atmo: &MapAtmosphere) -> LightSetup {
        match self {
            Self::AutoFromMap => LightSetup {
                key_dir: map_atmo.sun_dir,
                key_color: map_atmo.sun_color,
                sky_top: map_atmo.sky_top,
                sky_horizon: map_atmo.sky_bottom,
                ground: map_atmo.floor_tint,
                rim_color: map_atmo.rim_color,
                rim: 0.55,
                exposure: 1.0,
            },
            Self::DaylightPrairie => LightSetup {
                key_dir: [-0.45, 0.72, -0.52],
                key_color: [1.00, 0.96, 0.88],
                sky_top: [0.44, 0.71, 0.96],
                sky_horizon: [0.86, 0.93, 0.98],
                ground: [0.42, 0.48, 0.36],
                rim_color: [0.92, 0.97, 1.00],
                rim: 0.5,
                exposure: 1.0,
            },
            Self::GoldenSunset => LightSetup {
                key_dir: [-0.50, 0.45, -0.74],
                key_color: [1.05, 0.72, 0.46],
                sky_top: [0.40, 0.34, 0.62],
                sky_horizon: [0.98, 0.64, 0.42],
                ground: [0.34, 0.24, 0.28],
                rim_color: [1.00, 0.70, 0.40],
                rim: 1.0,
                exposure: 1.05,
            },
            Self::StarlightVault => LightSetup {
                key_dir: [-0.35, 0.70, -0.62],
                key_color: [0.80, 0.88, 1.00],
                sky_top: [0.10, 0.13, 0.30],
                sky_horizon: [0.26, 0.34, 0.60],
                ground: [0.14, 0.16, 0.28],
                rim_color: [0.55, 0.75, 1.00],
                rim: 1.1,
                exposure: 1.15,
            },
            // A light grey sweep with a soft key and a cool back light: the neutral
            // product-shot setup. It used to sit on a near-black ambient.
            Self::StudioNeutral => LightSetup {
                key_dir: [-0.50, 0.62, -0.60],
                key_color: [1.00, 0.98, 0.95],
                sky_top: [0.60, 0.62, 0.66],
                sky_horizon: [0.74, 0.75, 0.78],
                ground: [0.42, 0.42, 0.45],
                rim_color: [0.90, 0.95, 1.00],
                rim: 0.8,
                exposure: 1.05,
            },
        }
    }
}

/// Atmospheric sky & directional lighting paired with a real Sky map stage.
#[derive(Clone, Copy, Debug)]
pub struct MapAtmosphere {
    pub sky_top: [f32; 3],
    pub sky_bottom: [f32; 3],
    pub sun_dir: [f32; 3],
    pub sun_color: [f32; 3],
    pub ambient_color: [f32; 3],
    pub rim_color: [f32; 3],
    pub floor_tint: [f32; 3],
}

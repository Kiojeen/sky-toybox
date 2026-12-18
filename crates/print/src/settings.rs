//! Everything the user chooses, as plain serialisable data. Lengths are millimetres.
//!
//! Every struct fills missing fields from its defaults and ignores unknown ones, and every enum
//! falls back to its default on an unknown name, so files from older and newer versions load.

use serde::{Deserialize, Deserializer, Serialize};
use std::sync::Arc;

/// Unknown enum names load as the default instead of failing the whole file.
fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let content = JsonLike::deserialize(d)?;
    Ok(match content {
        JsonLike::Name(s) => T::deserialize(serde::de::value::StringDeserializer::<serde::de::value::Error>::new(s))
            .unwrap_or_default(),
        JsonLike::Other(_) => T::default(),
    })
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JsonLike {
    Name(String),
    Other(serde::de::IgnoredAny),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Detail {
    Draft,
    #[default]
    Normal,
    Fine,
}

impl Detail {
    pub const ALL: [Detail; 3] = [Detail::Draft, Detail::Normal, Detail::Fine];

    pub fn label(self) -> &'static str {
        match self {
            Detail::Draft => "Draft",
            Detail::Normal => "Normal",
            Detail::Fine => "Fine",
        }
    }

    /// Grid cells over the figure's height; the surface itself is placed much finer than a cell.
    ///
    /// The grid is what limits detail, not the triangle count: cloth hems and slits between strips
    /// only come out clean when a wall is several cells thick. At 100 mm: 0.25, 0.147 and 0.1 mm.
    pub(crate) fn cells(self) -> f32 {
        match self {
            Detail::Draft => 400.0,
            Detail::Normal => 680.0,
            Detail::Fine => 1000.0,
        }
    }

    /// Width of one grid cell in millimetres for a figure of this height.
    pub fn cell_mm(self, height_mm: f32) -> f32 {
        height_mm / self.cells()
    }

    /// Most triangles the solid keeps, unless the user sets a number. Simplifying stops earlier
    /// where the surface would move more than [`Detail::max_error`], so this is rarely reached:
    /// a kid takes a fifth of it.
    pub fn triangle_budget(self) -> usize {
        match self {
            Detail::Draft => 150_000,
            Detail::Normal => 500_000,
            Detail::Fine => 1_000_000,
        }
    }

    /// How far simplifying may move the surface, in grid cells (a mean square measure, which
    /// the farthest vertex stays within a few times). 0.05 is 0.007 mm at normal detail; measured
    /// against the grid's own surface 99 in 100 vertices are within 0.01 mm.
    pub(crate) fn max_error(self) -> f32 {
        0.05
    }
}

/// What happens to pieces that touch nothing (halos, floating trinkets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoosePieces {
    /// Join each to the nearest solid part with a thin strut.
    #[default]
    Connect,
    Remove,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PostMode {
    /// Only when the figure barely touches the ground (jumping, flying, tiptoe).
    #[default]
    Auto,
    Off,
    On,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PostSettings {
    #[serde(deserialize_with = "lenient")]
    pub mode: PostMode,
    pub diameter: f32,
    /// How far the figure is raised above the stand when a post carries it.
    pub lift: f32,
}

impl Default for PostSettings {
    fn default() -> Self {
        Self { mode: PostMode::Auto, diameter: 4.0, lift: 8.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HollowSettings {
    pub enabled: bool,
    pub wall: f32,
    /// Round holes from the cavity to the outside, at the back of the figure.
    pub drain_holes: u32,
    pub drain_diameter: f32,
    /// Height of the lowest hole above the figure's lowest point.
    pub drain_height: f32,
}

impl Default for HollowSettings {
    fn default() -> Self {
        Self { enabled: false, wall: 2.0, drain_holes: 2, drain_diameter: 3.0, drain_height: 30.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandShape {
    #[default]
    Round,
    RoundedSquare,
    Hexagon,
    /// The four-pointed star of Sky's candles and constellations.
    Star,
    Diamond,
    Cloud,
    Stone,
    /// No stand: the feet are cut flat.
    None,
}

impl StandShape {
    pub const ALL: [StandShape; 8] = [
        StandShape::Round,
        StandShape::RoundedSquare,
        StandShape::Hexagon,
        StandShape::Star,
        StandShape::Diamond,
        StandShape::Cloud,
        StandShape::Stone,
        StandShape::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StandShape::Round => "Round",
            StandShape::RoundedSquare => "Rounded square",
            StandShape::Hexagon => "Hexagon",
            StandShape::Star => "Star",
            StandShape::Diamond => "Diamond",
            StandShape::Cloud => "Cloud",
            StandShape::Stone => "Stone",
            StandShape::None => "None",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StandSettings {
    #[serde(deserialize_with = "lenient")]
    pub shape: StandShape,
    /// Widest size; `None` fits the figure. It never gets smaller than the feet need.
    pub diameter: Option<f32>,
    pub height: f32,
    pub bevel: f32,
    /// Positive: a raised platform inside the edge. Negative: a dished top with a rim.
    pub step: f32,
    /// How far in from the edge the step sits.
    pub step_inset: f32,
    /// How deep the feet sink into the stand (or how much is cut off them without one).
    pub sink: f32,
    /// Picks another outline for the cloud and the stone.
    pub seed: u32,
    pub color: [u8; 3],
}

impl Default for StandSettings {
    fn default() -> Self {
        Self {
            shape: StandShape::Round,
            diameter: None,
            height: 8.0,
            bevel: 1.0,
            step: 0.0,
            step_inset: 3.0,
            sink: 1.0,
            seed: 1,
            color: [92, 98, 112],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextPlace {
    /// On the side of the stand, facing the front.
    #[default]
    Rim,
    /// On top, in front of the feet.
    Top,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextStyle {
    #[default]
    Embossed,
    Engraved,
}

/// A TrueType or OpenType file; never written to settings files.
#[derive(Clone, Default)]
pub struct Font(pub Option<Arc<[u8]>>);

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Font({:?} bytes)", self.0.as_ref().map(|b| b.len()))
    }
}

impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextSettings {
    /// Empty for a plain stand.
    pub text: String,
    #[serde(deserialize_with = "lenient")]
    pub place: TextPlace,
    #[serde(deserialize_with = "lenient")]
    pub style: TextStyle,
    /// Height of a capital letter; `None` picks the largest that fits well.
    pub size: Option<f32>,
    /// How far the letters stand out or go in.
    pub depth: f32,
    /// Extra space between letters, as a share of the letter height.
    pub spacing: f32,
    /// Widens thin strokes by this much so they print.
    pub embolden: f32,
    /// On top of the stand, bend the line along the front edge.
    pub curved: bool,
    pub color: [u8; 3],
    #[serde(skip)]
    pub font: Font,
}

impl Default for TextSettings {
    fn default() -> Self {
        Self {
            text: String::new(),
            place: TextPlace::Rim,
            style: TextStyle::Embossed,
            size: None,
            depth: 0.6,
            spacing: 0.04,
            embolden: 0.1,
            curved: true,
            color: [236, 214, 160],
            font: Font::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum CutAt {
    Neck,
    #[default]
    Waist,
    /// Millimetres above the bed, in the assembled figure.
    Height(f32),
    /// Any plane in the assembled figure: a point on it and the direction of the upper piece.
    Plane { point: [f32; 3], normal: [f32; 3] },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SplitSettings {
    pub enabled: bool,
    pub cuts: Vec<CutAt>,
    pub peg_diameter: f32,
    pub peg_length: f32,
    /// Gap between a peg and its socket, on every side.
    pub tolerance: f32,
}

impl Default for SplitSettings {
    fn default() -> Self {
        Self { enabled: false, cuts: vec![CutAt::Waist], peg_diameter: 5.0, peg_length: 5.0, tolerance: 0.15 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintSettings {
    /// Height of the figure from its lowest point to its highest, without the stand.
    pub height: f32,
    /// Make [`Self::height`] include the stand.
    pub height_includes_stand: bool,
    #[serde(deserialize_with = "lenient")]
    pub detail: Detail,
    pub triangles: Option<usize>,
    /// Anything thinner than this is thickened to it.
    pub min_wall: f32,
    /// Rounds the creases where parts meet; 0 keeps them sharp.
    pub blend: f32,
    #[serde(deserialize_with = "lenient")]
    pub loose: LoosePieces,
    pub post: PostSettings,
    pub hollow: HollowSettings,
    pub stand: StandSettings,
    pub text: TextSettings,
    pub split: SplitSettings,
    /// Number of filament colours, 2 to 8; `None` keeps full colour.
    pub palette: Option<u32>,
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            height: 100.0,
            height_includes_stand: false,
            detail: Detail::Normal,
            triangles: None,
            min_wall: 1.0,
            blend: 0.0,
            loose: LoosePieces::Connect,
            post: PostSettings::default(),
            hollow: HollowSettings::default(),
            stand: StandSettings::default(),
            text: TextSettings::default(),
            split: SplitSettings::default(),
            palette: None,
        }
    }
}

impl PrintSettings {
    /// Every number pulled into the range the job can build; NaN becomes the default.
    pub fn sanitized(&self) -> Self {
        let mut s = self.clone();
        let d = Self::default();
        let fix = |v: &mut f32, lo: f32, hi: f32, def: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { def };
        };
        fix(&mut s.height, 20.0, 500.0, d.height);
        fix(&mut s.min_wall, 0.2, 5.0, d.min_wall);
        fix(&mut s.blend, 0.0, 5.0, d.blend);
        fix(&mut s.post.diameter, 1.0, 20.0, d.post.diameter);
        fix(&mut s.post.lift, 0.0, 100.0, d.post.lift);
        fix(&mut s.hollow.wall, 0.6, 10.0, d.hollow.wall);
        fix(&mut s.hollow.drain_diameter, 0.5, 15.0, d.hollow.drain_diameter);
        fix(&mut s.hollow.drain_height, 0.0, 500.0, d.hollow.drain_height);
        s.hollow.drain_holes = s.hollow.drain_holes.min(6);
        if let Some(v) = &mut s.stand.diameter {
            fix(v, 10.0, 400.0, 50.0);
        }
        fix(&mut s.stand.height, 1.5, 60.0, d.stand.height);
        fix(&mut s.stand.bevel, 0.0, 10.0, d.stand.bevel);
        fix(&mut s.stand.step, -20.0, 20.0, d.stand.step);
        fix(&mut s.stand.step_inset, 0.8, 50.0, d.stand.step_inset);
        fix(&mut s.stand.sink, 0.1, 10.0, d.stand.sink);
        if let Some(v) = &mut s.text.size {
            fix(v, 1.5, 60.0, 6.0);
        }
        fix(&mut s.text.depth, 0.1, 5.0, d.text.depth);
        fix(&mut s.text.spacing, -0.3, 2.0, d.text.spacing);
        fix(&mut s.text.embolden, 0.0, 1.0, d.text.embolden);
        fix(&mut s.split.peg_diameter, 1.0, 30.0, d.split.peg_diameter);
        fix(&mut s.split.peg_length, 1.0, 40.0, d.split.peg_length);
        fix(&mut s.split.tolerance, 0.0, 1.0, d.split.tolerance);
        s.split.cuts.truncate(6);
        s.triangles = s.triangles.map(|n| n.clamp(2_000, 4_000_000));
        s.palette = s.palette.map(|n| n.clamp(2, 8));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_older_and_newer_files() {
        let s: PrintSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, PrintSettings::default());
        let s: PrintSettings = serde_json::from_str(
            r#"{"height": 150, "detail": "Ultra", "new_thing": [1], "stand": {"shape": "Moon", "height": 9}}"#,
        )
        .unwrap();
        assert_eq!(s.height, 150.0);
        assert_eq!(s.detail, Detail::Normal);
        assert_eq!(s.stand.shape, StandShape::Round);
        assert_eq!(s.stand.height, 9.0);
        let mut full = PrintSettings::default();
        full.stand.shape = StandShape::Cloud;
        full.split.cuts = vec![CutAt::Neck, CutAt::Height(30.0)];
        let json = serde_json::to_string(&full).unwrap();
        assert_eq!(serde_json::from_str::<PrintSettings>(&json).unwrap(), full);
        full.height = f32::NAN;
        assert_eq!(full.sanitized().height, 100.0);
    }
}

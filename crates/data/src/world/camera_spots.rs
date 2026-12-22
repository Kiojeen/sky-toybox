//! Ready-made camera positions: the shots the game itself uses in each level.
//!
//! They come from `CameraKeyFrame` objects in `Objects.level.bin`. A key frame's matrix has the
//! camera's axes in its rows and looks along its -Z; the field of view is vertical. Where another
//! object owns the key frame (a map shrine, a bench, a spirit) the spot is named after it.
//! `CameraQuestDefs.json` only lists things to photograph, no positions.

use super::strings::Strings;
use super::tgcl_scan::{Record, Scan, Val};
use glam::{Mat3, Quat, Vec3};
use std::collections::HashMap;

/// The classes [`collect`] needs to see.
pub const CLASSES: &[&str] = &[
    "CameraKeyFrame",
    "MapShrine",
    "MeditationArea",
    "SeasonMeditationShrine",
    "BenchChat",
    "AncientSpirit",
    "StreamingCrystal",
    "Collectible",
];

/// Where a key frame sets neither a lens nor a usable angle, the 35 mm lens.
const DEFAULT_FOV: f32 = 33.7;

#[derive(Clone, Debug, PartialEq)]
pub struct CameraSpot {
    /// Level folder name.
    pub level: String,
    pub kind: SpotKind,
    /// Landmark or spirit id behind the spot; empty for the others.
    pub subject: String,
    pub label: String,
    pub pos: Vec3,
    /// Unit vector the camera looks along.
    pub look: Vec3,
    pub up: Vec3,
    /// Vertical field of view in degrees.
    pub fov: f32,
    pub lens: Option<Lens>,
    /// Slow drift in the camera's own axes, metres per second.
    pub drift: Vec3,
    pub focus: Option<Focus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SpotKind {
    /// Overlooks of the map shrines, one or two per level. The best establishing shots.
    Shrine,
    /// Close framings of a spirit being found and freed.
    Spirit,
    /// Behind a meditation circle.
    Meditation,
    /// Behind a bench.
    Bench,
    /// In front of a memory crystal.
    Memory,
    /// Shots of cut scenes, several thousand in all. No names.
    CutScene,
}

impl SpotKind {
    pub const ALL: [SpotKind; 6] =
        [Self::Shrine, Self::Spirit, Self::Meditation, Self::Bench, Self::Memory, Self::CutScene];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shrine => "Map shrine",
            Self::Spirit => "Spirit",
            Self::Meditation => "Meditation circle",
            Self::Bench => "Bench",
            Self::Memory => "Memory crystal",
            Self::CutScene => "Cut scene",
        }
    }
}

/// The game's own lens set. Angles are for its 21.2 mm high frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lens {
    Tele80,
    Long50,
    Normal35,
    Wide22,
    UltraWide16,
}

impl Lens {
    /// Number as stored in the level; 0 means the key frame's own angle counts.
    fn from_preset(n: u32) -> Option<Self> {
        [Self::Tele80, Self::Long50, Self::Normal35, Self::Wide22, Self::UltraWide16]
            .get((n as usize).checked_sub(1)?)
            .copied()
    }

    pub fn millimetres(self) -> f32 {
        match self {
            Self::Tele80 => 80.0,
            Self::Long50 => 50.0,
            Self::Normal35 => 35.0,
            Self::Wide22 => 22.0,
            Self::UltraWide16 => 16.0,
        }
    }

    /// Vertical field of view in degrees.
    pub fn fov(self) -> f32 {
        2.0 * (10.6 / self.millimetres()).atan().to_degrees()
    }
}

/// Depth of field as stored, in metres from the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focus {
    pub distance: f32,
    /// Depth over which the picture goes from sharp to fully blurred.
    pub zone: f32,
    /// 0..1 strength in front of and behind the focus.
    pub near_blur: f32,
    pub far_blur: f32,
}

impl CameraSpot {
    /// Camera rotation: -Z forward, +Y up.
    pub fn rotation(&self) -> Quat {
        let back = -self.look;
        let right = self.up.cross(back).normalize_or(Vec3::X);
        Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back))
    }

    /// Fills in `label`. `nth` counts spots of one kind and subject in the level, from 1.
    pub(super) fn name(&mut self, strings: &Strings, titles: &HashMap<&str, &str>, nth: usize) {
        let subject = match self.kind {
            SpotKind::Shrine => titles.get(self.subject.as_str()).and_then(|key| strings.plain(key)),
            SpotKind::Spirit => strings.spirit_name(&self.subject),
            _ => None,
        };
        let base = subject.unwrap_or_else(|| self.kind.label().to_string());
        self.label = if nth > 1 { format!("{base} {nth}") } else { base };
    }
}

/// Reads every key frame of a level. `scan` must have kept [`CLASSES`].
pub fn collect(scan: &Scan, level: &str) -> Vec<CameraSpot> {
    let mut owners: HashMap<u32, (SpotKind, String)> = HashMap::new();
    for r in &scan.records {
        let (kind, fields): (SpotKind, &[&str]) = match r.class {
            "MapShrine" => (SpotKind::Shrine, &["cameraKeyFrame"]),
            "MeditationArea" | "SeasonMeditationShrine" => (SpotKind::Meditation, &["keyFrame"]),
            "BenchChat" => (SpotKind::Bench, &["keyFrameCam"]),
            "StreamingCrystal" => (SpotKind::Memory, &["onEverViewedKeyFrame"]),
            "AncientSpirit" => {
                (SpotKind::Spirit, &["entranceCamera", "emoteCamera", "tombstoneCamera", "soulPresentCamera"])
            }
            _ => continue,
        };
        let subject = match kind {
            // Shrines without a landmark say "null".
            SpotKind::Shrine => {
                let id = scan.get(r, "landmarkId").and_then(Val::str).filter(|id| *id != "null");
                id.unwrap_or("").to_string()
            }
            SpotKind::Spirit => scan
                .get(r, "collectible")
                .and_then(Val::target)
                .and_then(|i| scan.record(i))
                .and_then(|c| scan.get(c, "name"))
                .and_then(Val::str)
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        for key in fields.iter().filter_map(|f| scan.get(r, f).and_then(Val::target)) {
            owners.entry(key).or_insert_with(|| (kind, subject.clone()));
        }
    }
    let frames = scan.records.iter().filter(|r| r.class == "CameraKeyFrame");
    frames
        .filter_map(|r| {
            let (kind, subject) = owners.remove(&r.index).unwrap_or((SpotKind::CutScene, String::new()));
            key_frame(scan, r, level, kind, subject)
        })
        .collect()
}

fn key_frame(scan: &Scan, r: &Record, level: &str, kind: SpotKind, subject: String) -> Option<CameraSpot> {
    let (mut matrix, mut preset, mut fov) = (None, 0, 0.0);
    let (mut pan, mut pan_speed) = (Vec3::ZERO, 0.0);
    let mut focus = Focus { distance: 0.0, zone: 0.0, near_blur: 0.0, far_blur: 0.0 };
    scan.each(r, |name, v| {
        let f = || v.f32().unwrap_or(0.0);
        match name {
            "transform" => matrix = v.floats::<16>(),
            "lensPreset" => preset = v.u32().unwrap_or(0),
            "fov" => fov = f(),
            "panDirection" => pan = v.floats::<3>().map_or(Vec3::ZERO, Vec3::from_array),
            "panSpeed" => pan_speed = f(),
            "depthOfFieldFocusPlane" => focus.distance = f(),
            "depthOfFieldFocusZone" => focus.zone = f(),
            "depthOfFieldNearBlur" => focus.near_blur = f(),
            "depthOfFieldFarBlur" => focus.far_blur = f(),
            _ => {}
        }
        true
    })
    .ok()?;
    let mut spot = from_parts(&matrix?, preset, fov, pan * pan_speed, focus)?;
    (spot.level, spot.kind, spot.subject) = (level.to_string(), kind, subject);
    Some(spot)
}

/// A key frame from its fields: the matrix as stored, `lensPreset`, `fov`, the drift (pan
/// direction times pan speed) and the depth of field. `None` for a matrix that looks nowhere.
/// The spot is a cut scene camera of no level until the caller says otherwise.
pub fn from_parts(m: &[f32; 16], preset: u32, fov: f32, drift: Vec3, focus: Focus) -> Option<CameraSpot> {
    let row = |i: usize| Vec3::new(m[4 * i], m[4 * i + 1], m[4 * i + 2]);
    let look = -row(2).try_normalize()?;
    let up = row(1);
    let up = (up - look * up.dot(look)).try_normalize()?;
    let lens = Lens::from_preset(preset);
    Some(CameraSpot {
        level: String::new(),
        kind: SpotKind::CutScene,
        subject: String::new(),
        label: String::new(),
        pos: row(3),
        look,
        up,
        fov: lens.map_or(if (5.0..=120.0).contains(&fov) { fov } else { DEFAULT_FOV }, Lens::fov),
        lens,
        drift,
        focus: (focus.distance > 0.0 && focus.near_blur.max(focus.far_blur) > 0.0).then_some(focus),
    })
}

#[cfg(test)]
mod tests {
    use super::super::tgcl_scan::{NO_REF, tests::Builder};
    use super::*;

    fn bytes(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    #[test]
    fn finds_key_frames_and_their_owners() {
        let mut b = Builder::default();
        let key = b.class(
            "CameraKeyFrame",
            &[
                ("lensPreset", 0, 4, 0),
                ("transform", 0, 64, 0),
                ("fov", 0, 4, 0),
                ("depthOfFieldFocusPlane", 0, 4, 0),
                ("depthOfFieldFarBlur", 0, 4, 0),
            ],
        );
        let shrine = b.class("MapShrine", &[("landmarkId", 1, 0, 0), ("cameraKeyFrame", 2, 0, 0)]);
        // Looks along +X: the Z row points back along -X.
        let facing_x = bytes(&[0., 0., 2., 0., 0., 2., 0., 0., -2., 0., 0., 0., 5., 6., 7., 1.]);
        b.object(key, "", &[&3u32.to_le_bytes(), &facing_x, &bytes(&[60.0, 0.0, 0.0])]);
        b.object(key, "", &[&0u32.to_le_bytes(), &facing_x, &bytes(&[41.0, 12.0, 0.8])]);
        b.object(key, "", &[&0u32.to_le_bytes(), &bytes(&[0.0; 16]), &bytes(&[41.0, 0.0, 0.0])]);
        b.object(shrine, "", &[b"Old_Hill\0", &0u32.to_le_bytes()]);
        b.object(shrine, "", &[b"None\0", &NO_REF.to_le_bytes()]);
        let data = b.build();
        let scan = Scan::new(&data, |c| CLASSES.contains(&c)).unwrap();
        let mut spots = collect(&scan, "Hill");
        assert_eq!(spots.len(), 2, "a key frame without a usable matrix is dropped");
        assert_eq!((spots[0].kind, spots[0].subject.as_str()), (SpotKind::Shrine, "Old_Hill"));
        assert_eq!((spots[0].pos, spots[0].look, spots[0].up), (Vec3::new(5., 6., 7.), Vec3::X, Vec3::Y));
        assert!((spots[0].fov - 33.7).abs() < 0.1 && spots[0].focus.is_none());
        assert_eq!((spots[1].kind, spots[1].fov, spots[1].lens), (SpotKind::CutScene, 41.0, None));
        assert_eq!(spots[1].focus.unwrap().distance, 12.0);
        assert!((spots[0].rotation() * Vec3::NEG_Z - Vec3::X).length() < 1e-5);
        assert!((spots[0].rotation() * Vec3::Y - Vec3::Y).length() < 1e-5);

        let strings = [("title_hill".to_string(), "The Hill".to_string())].into();
        let strings = Strings::from_tables("Base", HashMap::new(), strings);
        spots[0].name(&strings, &HashMap::from([("Old_Hill", "title_hill")]), 2);
        spots[1].name(&strings, &HashMap::new(), 1);
        assert_eq!((spots[0].label.as_str(), spots[1].label.as_str()), ("The Hill 2", "Cut scene"));
    }
}

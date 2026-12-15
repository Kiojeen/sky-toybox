//! Where the game has a shared space: the nests, and shrines in the realms. Each is an object of
//! its level that names the space, its points, the box it may fill and the items it lends.

use crate::layout::Layout;
use anyhow::{Context, Result};
use data::game::LevelInfo;
use data::world::tgcl_scan::{Record, Scan, Val};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// The box a space fills, in level units. Its middle is also what layouts are measured from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub centre: [f32; 3],
    /// Quaternion x, y, z, w.
    pub turn: [f32; 4],
    /// Whole width, height and depth.
    pub size: [f32; 3],
}

impl Area {
    pub fn rotation(&self) -> Quat {
        crate::layout::whole(self.turn)
    }

    /// Whether a level position is inside, with `slack` level units to spare.
    pub fn holds(&self, p: Vec3, slack: f32) -> bool {
        let local = self.rotation().inverse() * (p - Vec3::from(self.centre));
        local.abs().cmple(Vec3::from(self.size) * 0.5 + slack).all()
    }

    /// The eight corners, the bottom four first, each ring in order.
    pub fn corners(&self) -> [Vec3; 8] {
        let (c, r, h) = (Vec3::from(self.centre), self.rotation(), Vec3::from(self.size) * 0.5);
        let at = |x: f32, y: f32, z: f32| c + r * (h * Vec3::new(x, y, z));
        [
            at(-1.0, -1.0, -1.0),
            at(1.0, -1.0, -1.0),
            at(1.0, -1.0, 1.0),
            at(-1.0, -1.0, 1.0),
            at(-1.0, 1.0, -1.0),
            at(1.0, 1.0, -1.0),
            at(1.0, 1.0, 1.0),
            at(-1.0, 1.0, 1.0),
        ]
    }
}

/// What the positions of a layout are measured from. For shrines with a box it is known to be the
/// middle of the box; whether the box's turn counts is not, and the nests have no box. So a layout
/// from the game is tried against its level, and the user can overrule the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Origin {
    /// The middle of the box, along the level's axes.
    #[default]
    Area,
    /// The middle of the box, along the box's axes.
    AreaTurned,
    /// The shrine.
    Shrine,
    /// The level's own zero point.
    Level,
}

impl Origin {
    pub const ALL: [Origin; 4] = [Self::Area, Self::AreaTurned, Self::Shrine, Self::Level];

    pub fn label(self) -> &'static str {
        match self {
            Self::Area => "The middle of the area",
            Self::AreaTurned => "The middle of the area, turned with it",
            Self::Shrine => "The shrine",
            Self::Level => "The level's zero point",
        }
    }
}

/// A shared space of the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub level: String,
    /// The name the game's service knows it by.
    pub stage: String,
    /// What the items in it may add up to.
    pub points: u32,
    pub nest: bool,
    /// The shrine is open when the level loads. The others wait for an event or a quest.
    pub open: bool,
    /// Where the shrine stands, in level units.
    pub shrine: [f32; 3],
    /// `None` for the nests: they take the whole level.
    pub area: Option<Area>,
    /// Items the shrine lends, by the name levels use.
    pub lends: Vec<String>,
}

/// Origin and axes of a layout in its level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: Vec3,
    pub turn: Quat,
}

impl Frame {
    pub fn to_level(self, pos: Vec3, turn: Quat) -> (Vec3, Quat) {
        (self.at + self.turn * pos, self.turn * turn)
    }

    pub fn from_level(self, pos: Vec3, turn: Quat) -> (Vec3, Quat) {
        let back = self.turn.inverse();
        (back * (pos - self.at), back * turn)
    }
}

impl Place {
    /// The point designs are built around, shown at the middle of the stage.
    pub fn middle(&self) -> Vec3 {
        Vec3::from(self.area.map_or(self.shrine, |a| a.centre))
    }

    pub fn frame(&self, o: Origin) -> Frame {
        let plain = |at: Vec3| Frame { at, turn: Quat::IDENTITY };
        match (o, self.area) {
            (Origin::Area, Some(a)) => plain(a.centre.into()),
            (Origin::AreaTurned, Some(a)) => Frame { at: a.centre.into(), turn: a.rotation() },
            (Origin::Level, _) => plain(Vec3::ZERO),
            _ => plain(self.shrine.into()),
        }
    }

    /// The origins that differ for this place.
    pub fn origins(&self) -> Vec<Origin> {
        let turned = self.area.is_some_and(|a| a.rotation().angle_between(Quat::IDENTITY) > 0.01);
        Origin::ALL
            .into_iter()
            .filter(|o| match o {
                Origin::Area => self.area.is_some(),
                Origin::AreaTurned => turned,
                Origin::Shrine | Origin::Level => self.area.is_none(),
            })
            .collect()
    }

    /// The origin that puts most items of a layout from the game on something to stand on. `None`
    /// when the items do not tell. `floor(x, z, below)` gives the highest ground under `below`, in
    /// level units.
    pub fn fit(&self, layout: &Layout, floor: impl Fn(f32, f32, f32) -> Option<f32>) -> Option<Origin> {
        /// Grounded items lie this close to what is under them, in level units.
        const TOUCH: f32 = 0.12;
        let origins = self.origins();
        if let [only] = origins[..] {
            return Some(only);
        }
        let score = |o: Origin| {
            let f = self.frame(o);
            let mut n = 0;
            for p in &layout.props {
                let (at, _) = f.to_level(p.pos, p.turn);
                let inside = self.area.is_none_or(|a| a.holds(at, 0.5));
                let stands = floor(at.x, at.z, at.y + TOUCH).is_some_and(|y| (y - at.y).abs() <= TOUCH);
                n += usize::from(inside && stands);
            }
            n
        };
        let mut all: Vec<(usize, Origin)> = origins.into_iter().map(|o| (score(o), o)).collect();
        all.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        match all[..] {
            [(best, o), (next, _), ..] if best > next => Some(o),
            _ => None,
        }
    }
}

/// Every place with a shared space, the nests first. Reads every level; run it on a worker. Levels
/// that cannot be read are left out.
pub fn load(levels: &[LevelInfo]) -> Vec<Place> {
    let found = data::par::map(levels, |l| std::fs::read(l.objects_path()).ok().and_then(|d| read(&l.id, &d).ok()).unwrap_or_default());
    let mut all: Vec<Place> = found.into_iter().flatten().collect();
    all.sort_by_key(|p| (!p.nest, !p.open));
    all
}

/// The shared spaces of one level.
pub fn read(level: &str, data: &[u8]) -> Result<Vec<Place>> {
    let scan = Scan::new(data, |c| matches!(c, "SharedSpaceShrine" | "Marker" | "Clump" | "PlaceableOption"))?;
    scan.records.iter().filter(|r| r.class == "SharedSpaceShrine").map(|r| place(level, &scan, r)).collect()
}

fn place(level: &str, scan: &Scan, r: &Record) -> Result<Place> {
    let flag = |n: &str| scan.get(r, n).is_some_and(|v| matches!(v, Val::Raw([b, ..]) if *b != 0));
    let m = scan.get(r, "transform").and_then(Val::floats::<16>).context("a shrine has no place")?;
    let (_, _, shrine) = Mat4::from_cols_array(&m).to_scale_rotation_translation();
    let mut lends = Vec::new();
    for list in ["freePlaceableOptions", "questPlaceableOptions"] {
        if let Some(i) = scan.get(r, list).and_then(Val::target) {
            options(scan, i, 0, &mut lends);
        }
    }
    let area = scan.get(r, "space").and_then(Val::target).and_then(|i| scan.record(i)).and_then(|m| {
        let three = |n: &str| scan.get(m, n).and_then(Val::floats::<3>);
        let turn = scan.get(m, "quat").and_then(Val::floats::<4>)?;
        Some(Area { centre: three("pos")?, turn, size: three("scale")?.map(f32::abs) })
    });
    Ok(Place {
        level: level.to_owned(),
        stage: scan.get(r, "sharedSpaceId").and_then(Val::str).filter(|s| !s.is_empty()).context("a shrine has no name")?.to_owned(),
        points: scan.get(r, "totalVolume").and_then(Val::u32).filter(|p| *p <= 1_000_000).context("a shrine has no limit")?,
        nest: flag("isHome"),
        open: flag("enabled"),
        shrine: shrine.to_array(),
        area,
        lends,
    })
}

/// Items named by an option, or by the options of a clump.
fn options(scan: &Scan, index: u32, depth: usize, out: &mut Vec<String>) {
    let Some(r) = scan.record(index) else { return };
    match r.class {
        "PlaceableOption" => {
            if let Some(n) = scan.get(r, "defName").and_then(Val::str).filter(|n| !out.iter().any(|o| o == n)) {
                out.push(n.to_owned());
            }
        }
        // Clumps can hold clumps; a damaged file could make that a ring.
        "Clump" if depth < 4 => {
            if let Some(Val::Refs(b)) = scan.get(r, "data") {
                for i in b.as_chunks::<4>().0.iter().take(1000) {
                    options(scan, u32::from_le_bytes(*i), depth + 1, out);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
pub(crate) fn sample() -> Place {
    Place {
        level: "Some_Level".into(),
        stage: "some_stage".into(),
        points: 20,
        nest: false,
        open: true,
        shrine: [12.0, 1.0, 20.0],
        area: Some(Area { centre: [10.0, 2.0, 20.0], turn: Quat::from_rotation_y(0.5).to_array(), size: [10.0, 4.0, 6.0] }),
        lends: vec!["Lent".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Placed;

    #[test]
    fn frames_go_both_ways() {
        let p = sample();
        for o in Origin::ALL {
            let f = p.frame(o);
            let (at, turn) = (Vec3::new(1.5, -2.0, 0.25), Quat::from_rotation_y(1.0));
            let (a, t) = f.to_level(at, turn);
            let (b, u) = f.from_level(a, t);
            assert!(b.distance(at) < 1e-4 && u.angle_between(turn) < 1e-3, "{o:?}");
        }
        assert_eq!(p.origins(), [Origin::Area, Origin::AreaTurned]);
        assert_eq!(Place { area: None, ..p }.origins(), [Origin::Shrine, Origin::Level]);
    }

    #[test]
    fn the_box_turns_with_its_marker() {
        let a = sample().area.unwrap();
        let r = a.rotation();
        assert!(a.holds(Vec3::from(a.centre) + r * Vec3::new(4.9, 1.9, 2.9), 0.0));
        assert!(!a.holds(Vec3::from(a.centre) + r * Vec3::new(5.2, 0.0, 0.0), 0.0));
        assert!(a.holds(Vec3::from(a.centre) + r * Vec3::new(5.2, 0.0, 0.0), 0.3));
        assert!(a.corners().iter().all(|c| a.holds(*c, 0.01)));
    }

    #[test]
    fn the_origin_is_found_by_the_ground() {
        // Ground that slopes along x, so only one reading puts the items on it.
        let p = sample();
        let floor = |x: f32, _z: f32, below: f32| Some(x * 0.3 - 2.0).filter(|y| *y <= below);
        for o in [Origin::Area, Origin::AreaTurned] {
            let f = p.frame(o);
            let props = [(2.0, 1.0), (-2.0, 1.5), (0.5, -2.0)]
                .map(|(x, z)| {
                    let at = Vec3::new(10.0 + x, (10.0 + x) * 0.3 - 2.0, 20.0 + z);
                    Placed::new("a", f.from_level(at, Quat::IDENTITY).0, Quat::IDENTITY)
                })
                .to_vec();
            assert_eq!(p.fit(&Layout { props, ..Layout::default() }, floor), Some(o));
        }
        assert_eq!(p.fit(&Layout::default(), floor), None);
    }

    #[test]
    fn damaged_levels_are_errors() {
        assert!(read("x", b"").is_err() && read("x", b"TGCL").is_err());
        assert!(read("x", &[0x41; 400]).is_err());
    }

    #[test]
    fn the_install_has_its_places() {
        let Some(root) = data::testing::game_root("the_install_has_its_places") else { return };
        let install = data::game::GameInstall::open(&root).unwrap();
        let places = load(&install.levels);
        assert!(places.len() > 15, "{}", places.len());
        assert!(places[0].nest, "the nests come first");
        let nest = places.iter().find(|p| p.level == "MainStreet_Apartment" && p.stage == "Home").expect("the nest");
        assert!(nest.nest && nest.points >= 100 && nest.area.is_none());
        for p in places.iter().filter(|p| !p.nest) {
            let a = p.area.unwrap_or_else(|| panic!("{} has no area", p.stage));
            assert!(a.size.iter().all(|s| *s > 1.0), "{}", p.stage);
        }
        assert!(places.iter().any(|p| !p.lends.is_empty()));
    }
}

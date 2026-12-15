//! Small arrangements to start from, made for this app out of items the game has. Most use the
//! plain stone furniture the nests lend to everyone.

use crate::items::{Item, Items};

/// One item of a set. `any` lists items that can stand in for each other, best first.
struct Part {
    any: &'static [&'static str],
    /// Sideways, up and forward from the set's middle, in level units.
    at: [f32; 3],
    /// Degrees about the vertical; 0 faces forward, towards +z.
    yaw: f32,
}

pub struct Set {
    pub title: &'static str,
    pub about: &'static str,
    parts: &'static [Part],
}

const fn part(any: &'static [&'static str], x: f32, y: f32, z: f32, yaw: f32) -> Part {
    Part { any, at: [x, y, z], yaw }
}

const STOOL: &[&str] = &["StoneStool", "IceStool", "Stool"];
const SMALL_TABLE: &[&str] = &["StoneTableSmall", "IceTableSmall"];
const CANDLE: &[&str] = &["StoneCandleHolder"];
const CHAIR: &[&str] = &["StoneChair", "StoneStool"];
const CUSHION: &[&str] = &["DecorPillowA", "DecorPillowB", "AP10Pillow_01"];
const POST: &[&str] = &["LanternPost", "AP10Torch_01", "StoneCandleLight"];
/// Height of a small table's top.
const TOP: f32 = 0.62;

pub const SETS: &[Set] = &[
    Set {
        title: "Tea for two",
        about: "A small table, two stools and a candle on a rug",
        parts: &[
            part(&["RugSmallSolid", "RugSmallClassic"], 0.0, 0.0, 0.0, 0.0),
            part(SMALL_TABLE, 0.0, 0.0, 0.0, 0.0),
            part(STOOL, -1.0, 0.0, 0.0, 90.0),
            part(STOOL, 1.0, 0.0, 0.0, -90.0),
            part(CANDLE, 0.0, TOP, 0.0, 0.0),
        ],
    },
    Set {
        title: "Reading corner",
        about: "A shelf, an armchair, a side table and something soft",
        parts: &[
            part(&["AP10Bookshelf_01", "StoneDresserTall"], 0.0, 0.0, -1.2, 0.0),
            part(&["StoneArmchair", "StoneChair"], 1.3, 0.0, -0.1, -60.0),
            part(&["RugSmallClassic", "RugSmallSolid"], 0.1, 0.0, 0.1, 0.0),
            part(&["StoneCubeSmall", "StoneCubeWide"], -1.2, 0.0, 0.0, 90.0),
            part(CANDLE, -1.2, TOP, 0.0, 0.0),
            part(CUSHION, 0.0, 0.04, 0.2, 20.0),
        ],
    },
    Set {
        title: "Round the fire",
        about: "Four seats around a fire",
        parts: &[
            part(&["AP04Bonfire", "AP08Brazier_01", "StoneCandleLight"], 0.0, 0.0, 0.0, 0.0),
            part(STOOL, 0.0, 0.0, 1.5, 180.0),
            part(STOOL, 1.5, 0.0, 0.0, -90.0),
            part(STOOL, 0.0, 0.0, -1.5, 0.0),
            part(STOOL, -1.5, 0.0, 0.0, 90.0),
        ],
    },
    Set {
        title: "Long table",
        about: "Dinner for six, with light",
        parts: &[
            part(&["StoneDiningTableLong", "StoneDiningTableSquare"], 0.0, 0.0, 0.0, 0.0),
            part(CHAIR, -0.75, 0.0, -1.1, 0.0),
            part(CHAIR, 0.75, 0.0, -1.1, 0.0),
            part(CHAIR, -0.75, 0.0, 1.1, 180.0),
            part(CHAIR, 0.75, 0.0, 1.1, 180.0),
            part(STOOL, -1.9, 0.0, 0.0, 90.0),
            part(STOOL, 1.9, 0.0, 0.0, -90.0),
            part(CANDLE, -0.6, 1.15, 0.0, 0.0),
            part(CANDLE, 0.6, 1.15, 0.0, 0.0),
        ],
    },
    Set {
        title: "Little stage",
        about: "A stage of rugs, two spotlights and two rows of seats",
        parts: &[
            part(&["RugMediumSolid", "RugMediumDiamonds"], 0.0, 0.0, -1.4, 0.0),
            part(&["AP10Spotlight_01", "StoneCandleLight"], -1.9, 0.0, -0.3, 135.0),
            part(&["AP10Spotlight_01", "StoneCandleLight"], 1.9, 0.0, -0.3, -135.0),
            part(&["StoneBenchSingle", "StoneStool"], -0.6, 0.0, 1.0, 180.0),
            part(&["StoneBenchSingle", "StoneStool"], 0.6, 0.0, 1.0, 180.0),
            part(&["StoneBenchSingle", "StoneStool"], -0.6, 0.0, 2.0, 180.0),
            part(&["StoneBenchSingle", "StoneStool"], 0.6, 0.0, 2.0, 180.0),
        ],
    },
    Set {
        title: "Bedroom",
        about: "A bed, a rug beside it, a drawer and a night light",
        parts: &[
            part(&["StoneBedSingle", "AP22BedSingle", "AP31Bed"], 0.0, 0.0, 0.0, 0.0),
            part(&["RugSmallSolid", "RugSmallClassic"], 1.25, 0.0, 0.1, 90.0),
            part(&["StoneCubeSmall", "StoneCubeWide"], -1.15, 0.0, -0.7, 0.0),
            part(CANDLE, -1.15, TOP, -0.7, 0.0),
            part(&["StoneDresserLong"], 0.0, 0.0, 1.9, 180.0),
        ],
    },
    Set {
        title: "Lantern path",
        about: "Four lights in two rows, to walk between",
        parts: &[
            part(POST, -1.0, 0.0, -1.5, 90.0),
            part(POST, 1.0, 0.0, -1.5, -90.0),
            part(POST, -1.0, 0.0, 1.5, 90.0),
            part(POST, 1.0, 0.0, 1.5, -90.0),
        ],
    },
    Set {
        title: "Picnic",
        about: "A blanket in the shade with cushions",
        parts: &[
            part(&["PicnicBlanket", "RugMediumCircle"], 0.0, 0.0, 0.0, 0.0),
            part(&["IslandUmbrella_01"], -1.3, 0.0, -1.2, 0.0),
            part(CUSHION, 1.2, 0.0, 0.3, 30.0),
            part(CUSHION, 0.2, 0.0, 1.3, -15.0),
            part(CUSHION, -1.2, 0.0, 0.7, 60.0),
        ],
    },
];

/// An item of a set with its place from the set's middle.
pub struct Laid<'a> {
    pub item: &'a Item,
    pub at: [f32; 3],
    /// How far to turn it, in degrees.
    pub yaw: f32,
}

impl Set {
    /// The set out of what this install has. `prefer` says which items the player can use for
    /// sure: of several that would do, the first of those is taken.
    pub fn lay<'a>(&self, items: &'a Items, prefer: impl Fn(&Item) -> bool) -> Vec<Laid<'a>> {
        let choose = |any: &[&str]| {
            let have = || any.iter().filter_map(|d| items.by_def(d));
            have().find(|i| prefer(i)).or_else(|| have().next())
        };
        self.parts.iter().filter_map(|p| Some(Laid { item: choose(p.any)?, at: p.at, yaw: p.yaw + 180.0 })).collect()
    }

    pub fn points(&self, items: &Items, prefer: impl Fn(&Item) -> bool) -> u32 {
        self.lay(items, prefer).iter().map(|l| l.item.points).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins_are_preferred_when_owned() {
        let items = Items::sample(&[("StoneStool", "Chairs", 5, 4), ("Stool", "Chairs", 3, 4), ("StoneTableSmall", "Tables", 15, 2)]);
        let tea = &SETS[0];
        let names = |v: &[Laid]| v.iter().map(|l| l.item.def.clone()).collect::<Vec<_>>();
        assert_eq!(names(&tea.lay(&items, |_| false)), ["StoneTableSmall", "StoneStool", "StoneStool"]);
        assert_eq!(names(&tea.lay(&items, |i| i.def == "Stool")), ["StoneTableSmall", "Stool", "Stool"]);
        assert_eq!(tea.points(&items, |_| false), 25);
    }

    #[test]
    fn the_install_can_lay_every_set() {
        let Some(root) = data::testing::game_root("the_install_can_lay_every_set") else { return };
        let strings = data::world::strings::Strings::load(&root, "Base").unwrap();
        let items = Items::load(&root, &strings).unwrap();
        for s in SETS {
            let laid = s.lay(&items, |_| false);
            assert_eq!(laid.len(), s.parts.len(), "{} misses something", s.title);
            assert!(s.points(&items, |i| i.is_free_in("MainStreet_Apartment")) <= 100, "{} does not fit a new nest", s.title);
            let mut each = std::collections::BTreeMap::new();
            for l in &laid {
                *each.entry(&l.item.id).or_insert(0) += 1;
            }
            for (id, n) in each {
                assert!(n <= items.get(id).unwrap().most, "{}: {n} of {id}", s.title);
            }
        }
    }
}

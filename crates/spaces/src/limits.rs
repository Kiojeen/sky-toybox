//! What the game lets a place hold, checked the way the game counts it: points per place, copies
//! per item, the area, and what an item may do.

use crate::items::Items;
use crate::places::Place;
use glam::{Quat, Vec3};
use std::collections::BTreeMap;

/// An item of a design, in level units.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its number in the scene, to find it again.
    pub index: usize,
    /// `None` for scenery and models that are not items of the game.
    pub item: Option<String>,
    pub at: Vec3,
    pub turn: Quat,
    /// Made larger or smaller by hand, which only building blocks keep.
    pub resized: bool,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// Over the place's points.
    Points { used: u32, limit: u32 },
    /// More copies than the game allows even with upgrades.
    Copies { item: String, have: u32, most: u32 },
    /// More copies than the item starts with; upgrades allow them.
    Upgrade { item: String, have: u32, free: u32, most: u32 },
    Outside { index: usize, item: String },
    /// Scenery or a model of the user's.
    NotAnItem { index: usize },
    /// Not in this version of the game.
    Unknown { index: usize, item: String },
    Resized { index: usize, item: String },
    Leans { index: usize, item: String },
    NeedsWater { item: String },
    Hidden { count: usize },
}

impl Problem {
    /// The game would not take the layout, or would show something else.
    pub fn stops(&self) -> bool {
        !matches!(self, Self::Upgrade { .. } | Self::NeedsWater { .. } | Self::Leans { .. })
    }

    /// The things it is about, for pointing at them.
    pub fn index(&self) -> Option<usize> {
        match self {
            Self::Outside { index, .. } | Self::NotAnItem { index } | Self::Unknown { index, .. } | Self::Resized { index, .. } | Self::Leans { index, .. } => {
                Some(*index)
            }
            _ => None,
        }
    }

    pub fn text(&self, items: &Items) -> String {
        let name = |id: &str| items.get(id).map_or_else(|| id.to_owned(), |i| i.title.clone());
        match self {
            Self::Points { used, limit } => format!("{used} points are used and this place takes {limit}. Remove items worth {} points.", used - limit),
            Self::Copies { item, have, most } => format!("{}: {have} placed, and the game allows {most}.", name(item)),
            Self::Upgrade { item, have, free, most } => {
                format!("{}: {have} placed. The game allows {free} at first, and {most} once you have upgraded the item there.", name(item))
            }
            Self::Outside { item, .. } => format!("{} is outside the area of this place.", name(item)),
            Self::NotAnItem { .. } => "This is scenery or a model of your own. The game cannot hold it; it stays in your design only.".into(),
            Self::Unknown { item, .. } => format!("{item} is not in this version of the game."),
            Self::Resized { item, .. } => format!("{} has another size. The game shows it at its normal size.", name(item)),
            Self::Leans { item, .. } => format!("{} leans. In the game it only turns about the vertical.", name(item)),
            Self::NeedsWater { item } => format!("{} has to stand in water.", name(item)),
            Self::Hidden { count: 1 } => "One item is hidden. It is not sent to the game.".into(),
            Self::Hidden { count } => format!("{count} items are hidden. They are not sent to the game."),
        }
    }
}

/// What a design adds up to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub used: u32,
    pub limit: u32,
    /// Copies of each item.
    pub copies: BTreeMap<String, u32>,
    pub problems: Vec<Problem>,
}

impl Tally {
    pub fn fits(&self) -> bool {
        !self.problems.iter().any(|p| p.stops() && !matches!(p, Problem::Hidden { .. }))
    }
}

/// Items reach a little over the edge of an area before the game minds, as far as is known.
const SLACK: f32 = 0.25;
/// A lean the eye does not see, in radians.
const UPRIGHT: f32 = 0.02;

/// Counts `pieces` against `place`. `limit` takes the place of the place's own points, for a nest
/// whose owner raised them.
pub fn tally(pieces: &[Piece], items: &Items, place: &Place, limit: Option<u32>) -> Tally {
    let mut t = Tally { limit: limit.unwrap_or(place.points), ..Tally::default() };
    let mut hidden = 0;
    let mut wet: Vec<&str> = Vec::new();
    let mut each = Vec::new();
    for p in pieces {
        if p.hidden {
            hidden += 1;
            continue;
        }
        let index = p.index;
        let Some(id) = &p.item else {
            each.push(Problem::NotAnItem { index });
            continue;
        };
        let Some(it) = items.get(id) else {
            each.push(Problem::Unknown { index, item: id.clone() });
            continue;
        };
        t.used = t.used.saturating_add(it.points);
        *t.copies.entry(id.clone()).or_default() += 1;
        if place.area.is_some_and(|a| !a.holds(p.at, SLACK)) {
            each.push(Problem::Outside { index, item: id.clone() });
        }
        if p.resized && !it.stretches {
            each.push(Problem::Resized { index, item: id.clone() });
        }
        let level = (p.turn * Vec3::Y).angle_between(start(it.turn) * Vec3::Y);
        if !it.leans && !it.wall && level > UPRIGHT {
            each.push(Problem::Leans { index, item: id.clone() });
        }
        if it.water && !wet.contains(&id.as_str()) {
            wet.push(id);
        }
    }
    if t.used > t.limit {
        t.problems.push(Problem::Points { used: t.used, limit: t.limit });
    }
    for (id, &have) in &t.copies {
        let Some(it) = items.get(id) else { continue };
        if have > it.most {
            t.problems.push(Problem::Copies { item: id.clone(), have, most: it.most });
        } else if have > it.copies {
            t.problems.push(Problem::Upgrade { item: id.clone(), have, free: it.copies, most: it.most });
        }
    }
    t.problems.extend(each);
    t.problems.extend(wet.into_iter().map(|id| Problem::NeedsWater { item: id.to_owned() }));
    if hidden > 0 {
        t.problems.push(Problem::Hidden { count: hidden });
    }
    t
}

/// The turn an item starts with.
pub fn start([x, y, z]: [f32; 3]) -> Quat {
    Quat::from_euler(glam::EulerRot::YXZ, y.to_radians(), x.to_radians(), z.to_radians())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Items {
        Items::sample(&[("Chair", "Chairs", 5, 2), ("Table", "Tables", 12, 1)])
    }

    fn at(index: usize, item: &str, at: Vec3) -> Piece {
        Piece { index, item: Some(item.into()), at, turn: Quat::IDENTITY, resized: false, hidden: false }
    }

    #[test]
    fn points_and_copies_are_counted() {
        let (items, place) = (items(), crate::places::sample());
        let c = Vec3::new(10.0, 2.0, 20.0);
        let t = tally(&[at(0, "Item_Chair", c), at(1, "Item_Table", c)], &items, &place, None);
        assert_eq!((t.used, t.limit, t.problems.len()), (17, 20, 0));
        assert!(t.fits());
        let many: Vec<Piece> = (0..3).map(|i| at(i, "Item_Chair", c)).collect();
        let t = tally(&many, &items, &place, Some(10));
        assert_eq!(t.problems, [Problem::Points { used: 15, limit: 10 }, Problem::Copies { item: "Item_Chair".into(), have: 3, most: 2 }]);
        assert!(!t.fits());
        assert!(t.problems[0].text(&items).contains("5 points"));
    }

    #[test]
    fn what_the_game_would_not_take_is_found() {
        let (items, place) = (items(), crate::places::sample());
        let c = Vec3::new(10.0, 2.0, 20.0);
        let mut odd = at(1, "Item_Chair", c);
        odd.resized = true;
        let hidden = Piece { hidden: true, ..at(2, "Item_Table", c) };
        let scenery = Piece { item: None, ..at(3, "", c) };
        let t = tally(&[at(0, "Item_Chair", c + Vec3::X * 30.0), odd, hidden, scenery, at(4, "Gone", c)], &items, &place, None);
        assert_eq!(t.used, 10);
        assert_eq!(
            t.problems,
            [
                Problem::Outside { index: 0, item: "Item_Chair".into() },
                Problem::Resized { index: 1, item: "Item_Chair".into() },
                Problem::NotAnItem { index: 3 },
                Problem::Unknown { index: 4, item: "Gone".into() },
                Problem::Hidden { count: 1 },
            ]
        );
        assert!(!t.fits() && t.problems.iter().all(|p| !p.text(&items).is_empty()));
        // Hiding something is a choice, not a mistake.
        assert!(tally(&[Piece { hidden: true, ..at(0, "Item_Chair", c) }], &items, &place, None).fits());
    }
}

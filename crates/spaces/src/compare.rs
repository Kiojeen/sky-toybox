//! What posting a layout would change, item by item.

use crate::layout::{Layout, Placed};
use std::collections::BTreeMap;

/// Closer than the game's three decimals can tell, with room for its rounding.
const SAME_PLACE: f32 = 0.002;
const SAME_TURN: f32 = 0.01;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Item name and how many.
    pub added: BTreeMap<String, usize>,
    pub removed: BTreeMap<String, usize>,
    pub moved: BTreeMap<String, usize>,
    pub kept: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.moved.is_empty()
    }
}

pub fn same(a: &Placed, b: &Placed) -> bool {
    a.name == b.name && a.pos.distance(b.pos) <= SAME_PLACE && a.turn.angle_between(b.turn) <= SAME_TURN && a.stretch.distance(b.stretch) <= SAME_PLACE && a.flag == b.flag
}

/// What turns `before` into `after`. Items have no identity in the game: one that went and one of
/// the same kind that came are counted as moved.
pub fn changes(before: &Layout, after: &Layout) -> Changes {
    let mut out = Changes::default();
    let mut left: BTreeMap<&str, Vec<&Placed>> = BTreeMap::new();
    for p in &before.props {
        left.entry(&p.name).or_default().push(p);
    }
    let mut fresh: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &after.props {
        let old = left.entry(&p.name).or_default();
        match old.iter().position(|o| same(o, p)) {
            Some(i) => {
                old.swap_remove(i);
                out.kept += 1;
            }
            None => *fresh.entry(&p.name).or_default() += 1,
        }
    }
    for (name, n) in fresh {
        let gone = left.get_mut(name).map_or(0, |v| {
            let k = v.len().min(n);
            v.truncate(v.len() - k);
            k
        });
        if gone > 0 {
            out.moved.insert(name.to_owned(), gone);
        }
        if n > gone {
            out.added.insert(name.to_owned(), n - gone);
        }
    }
    out.removed = left.into_iter().filter(|(_, v)| !v.is_empty()).map(|(n, v)| (n.to_owned(), v.len())).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};

    fn layout(items: &[(&str, f32)]) -> Layout {
        Layout { props: items.iter().map(|(n, x)| Placed::new(*n, Vec3::X * *x, Quat::IDENTITY)).collect(), ..Layout::default() }
    }

    #[test]
    fn changes_are_counted_by_item() {
        let before = layout(&[("a", 0.0), ("a", 1.0), ("b", 0.0), ("c", 5.0)]);
        let after = layout(&[("a", 0.001), ("a", 2.0), ("a", 3.0), ("c", 5.0)]);
        let c = changes(&before, &after);
        assert_eq!(c.kept, 2);
        assert_eq!(c.moved, [("a".to_owned(), 1)].into());
        assert_eq!(c.added, [("a".to_owned(), 1)].into());
        assert_eq!(c.removed, [("b".to_owned(), 1)].into());
        assert!(changes(&before, &before).is_empty());
        assert_eq!(changes(&before, &Layout::default()).removed.len(), 3);
    }

    #[test]
    fn a_turn_the_other_way_round_is_the_same_turn() {
        let mut a = Placed::new("a", Vec3::ZERO, Quat::from_rotation_y(1.0));
        let b = a.clone();
        a.turn = -a.turn;
        assert!(same(&a, &b));
    }
}

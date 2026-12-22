//! Emote levels as the interface and the agent see them: one tile per emote, a level to choose.
//!
//! The grouping itself is `data::kid::anim::group_emotes`; this keeps the result by clip so a tile
//! from any of the lists finds its emote, and turns a level into what to play.

use crate::core::Library;
use crate::stage::clips;
use data::kid::anim::{AnimBrowserItem, EmoteFamily, EmoteLevel, group_emotes};
use film::ClipRef;
use std::collections::HashMap;

/// What picking an emote plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub label: String,
    pub clips: Vec<ClipRef>,
    /// The clip's particle effects are shown: the even levels of an emote.
    pub effects: bool,
}

/// Every emote of the game that has levels, found by any of its clips.
pub struct Families {
    list: Vec<Entry>,
    /// The emote each clip is a tile's icon of, by pack and clip name.
    of_clip: HashMap<(String, String), usize>,
}

struct Entry {
    family: EmoteFamily,
    /// The tiles of each clip set, in the order of `family.sets`; the first stands for the set.
    sets: Vec<Vec<AnimBrowserItem>>,
}

impl Families {
    pub fn build(lib: &Library) -> Option<Self> {
        let (world, anims) = (lib.world.as_ref()?, lib.anims.as_ref()?);
        let lessons = world.emote_lessons();
        Some(Self::from(&anims.browser_items, &lessons))
    }

    pub fn from(items: &[AnimBrowserItem], lessons: &[&data::world::spirits::Lesson]) -> Self {
        let mut of_clip = HashMap::new();
        let mut list = Vec::new();
        for family in group_emotes(items, lessons) {
            let sets: Vec<Vec<AnimBrowserItem>> = family.sets.iter().map(|(_, at)| at.iter().map(|&i| items[i].clone()).collect()).collect();
            for t in sets.iter().flatten() {
                let e = t.icon_entry();
                of_clip.insert((e.pack_name.clone(), e.name.clone()), list.len());
            }
            list.push(Entry { family, sets });
        }
        Self { list, of_clip }
    }

    /// The emote a tile belongs to.
    pub fn of(&self, item: &AnimBrowserItem) -> Option<Family<'_>> {
        let e = item.icon_entry();
        self.of_clip.get(&(e.pack_name.clone(), e.name.clone())).map(|&at| Family(&self.list[at]))
    }

    /// The emote the game calls `id` (`wave`, `bow`).
    pub fn named(&self, id: &str) -> Option<Family<'_>> {
        self.list.iter().find(|e| e.family.id.eq_ignore_ascii_case(id)).map(Family)
    }

    /// The emote that has a tile playing `clip`.
    pub fn of_clip(&self, pack: &str, name: &str) -> Option<Family<'_>> {
        self.list.iter().find(|e| e.sets.iter().flatten().any(|t| t.contains_clip(pack, name))).map(Family)
    }
}

/// One emote with levels.
#[derive(Clone, Copy)]
pub struct Family<'a>(&'a Entry);

impl Family<'_> {
    pub fn levels(&self) -> Vec<EmoteLevel> {
        self.0.family.levels()
    }

    pub fn id(&self) -> &str {
        &self.0.family.id
    }

    /// The tile of a set of clips: the one that stands for the set.
    fn tile_of_set(&self, set: u8) -> Option<&AnimBrowserItem> {
        let k = self.0.family.sets.iter().position(|(s, _)| *s == set)?;
        self.0.sets[k].first()
    }

    /// The tile that stands for the emote in a list.
    pub fn first_tile(&self) -> Option<&AnimBrowserItem> {
        self.tile_of_set(self.0.family.first()?.set)
    }

    /// The tile that plays `level`.
    pub fn tile(&self, level: u8) -> Option<&AnimBrowserItem> {
        self.tile_of_set(self.0.family.level(level)?.set)
    }

    /// What the emote is called: its lowest level's tile.
    pub fn label(&self) -> &str {
        self.first_tile().map_or(self.id(), |t| t.display_name())
    }

    /// What to play at `level`, if the emote has it.
    pub fn pick(&self, level: u8) -> Option<Pick> {
        let l = self.0.family.level(level)?;
        let clips = match self.tile_of_set(l.set)? {
            AnimBrowserItem::Single(e) => vec![clips::of_entry(e)],
            AnimBrowserItem::Sequence(s) => clips::of_sequence(s),
        };
        Some(Pick { label: self.label().to_owned(), clips, effects: l.enhanced })
    }

    /// The level `clips` are at, played with or without effects.
    pub fn level_of(&self, clips: &[ClipRef], effects: bool) -> Option<EmoteLevel> {
        let last = clips.last()?;
        let k = self.0.sets.iter().position(|set| set.iter().any(|t| t.contains_clip(&last.pack, &last.name)))?;
        let set = self.0.family.sets[k].0;
        Some(if effects { EmoteLevel::enhanced(set) } else { EmoteLevel::plain(set) }).filter(|l| self.0.family.level(l.number).is_some())
    }

    /// The levels in one line: "1, 2 with effects, 3, 4 with effects".
    pub fn describe(&self) -> String {
        self.levels().iter().map(|l| if l.enhanced { format!("{} with effects", l.number) } else { l.number.to_string() }).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::kid::anim::{AnimCategory, AnimEntryMeta};
    use data::world::spirits::{Lesson, LessonKind};

    fn tile(name: &str) -> AnimBrowserItem {
        AnimBrowserItem::Single(AnimEntryMeta {
            pack_name: "CharKidAnimEmote_B".into(),
            name: name.into(),
            display_name: name.into(),
            category: AnimCategory::Emote,
            start_frame: 1,
            end_frame: 40,
            is_loop: true,
            speed: 1.0,
            particle_events: Vec::new(),
        })
    }

    fn lesson(id: &str, param: &str, max: u32) -> Lesson {
        Lesson { id: id.into(), kind: LessonKind::Emote, param: param.into(), icon: String::new(), level: String::new(), max_level: max, category: "gesture".into() }
    }

    #[test]
    fn a_level_plays_its_set_and_the_even_ones_show_effects() {
        let items = [tile("shrugEmoteLv1"), tile("shrugEmoteLv2"), tile("nodEmoteLv1"), tile("sitDown")];
        let (shrug, nod) = (lesson("shrug", "ShrugEmote", 4), lesson("nod", "NodEmote", 2));
        let all = Families::from(&items, &[&shrug, &nod]);
        let f = all.of(&items[1]).unwrap();
        assert_eq!(f.id(), "shrug");
        let name = |n: u8| f.pick(n).map(|p| (p.clips[0].name.clone(), p.effects));
        assert_eq!(name(1), Some(("shrugEmoteLv1".into(), false)));
        assert_eq!(name(2), Some(("shrugEmoteLv1".into(), true)));
        assert_eq!(name(3), Some(("shrugEmoteLv2".into(), false)));
        assert_eq!(name(4), Some(("shrugEmoteLv2".into(), true)));
        assert_eq!(name(5), None);
        assert_eq!(f.describe(), "1, 2 with effects, 3, 4 with effects");
        // Both tiles are the one emote, and what plays says which level it is.
        assert_eq!(all.of(&items[0]).unwrap().id(), "shrug");
        let playing = f.pick(4).unwrap();
        assert_eq!(f.level_of(&playing.clips, playing.effects).map(|l| l.number), Some(4));
        assert_eq!(f.level_of(&playing.clips, false).map(|l| l.number), Some(3));
    }

    #[test]
    fn an_emote_with_fewer_levels_offers_only_its_own() {
        let items = [tile("nodEmoteLv1"), tile("sitDown")];
        let all = Families::from(&items, &[&lesson("nod", "NodEmote", 2)]);
        let nod = all.of(&items[0]).unwrap();
        assert_eq!(nod.levels().iter().map(|l| l.number).collect::<Vec<_>>(), [1, 2]);
        assert!(nod.pick(3).is_none() && nod.tile(3).is_none());
        // A pose with no emote is not in any.
        assert!(all.of(&items[1]).is_none());
        assert!(all.of_clip("CharKidAnimEmote_B", "nodEmoteLv1").is_some());
    }
}

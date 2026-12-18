//! Emote levels: how the game's four (or two, or six) levels sit on the clips it ships.
//!
//! Most emotes can be taken to level 4, but the animation list only has clips for two sets of them,
//! named `...Lv1` and `...Lv2` (older ones `..._2`, `..._3`). The odd levels are those clips as
//! they are: level 1 plays set 1 and level 3 plays set 2. The even levels play the same clip as the
//! level below and add the particle effects the clip lists, so level 2 is "level 1 with effects"
//! and level 4 is "level 3 with effects". Sound events agree: they exist for levels 1, 3 and 5
//! (`anim_shrug`, `anim_shrugLv3`, `anim_cryLv5`) and none for the even ones.
//!
//! An emote with one set has two levels, one with sets 2 and 3 (`cry`) has levels 3 to 6. Levels
//! the game reaches past that have no clip here, so they are not offered. `CollectibleDefs`'
//! `max_level` caps it: an emote made for two levels has no level 3 even if it had a second set.

use super::{AnimBrowserItem, level_of_name};
use crate::world::spirits::Lesson;

/// One level of an emote and what plays at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EmoteLevel {
    /// The game's level, from 1.
    pub number: u8,
    /// Which set of clips plays: 1 is `...Lv1`, 2 is `...Lv2`.
    pub set: u8,
    /// The particle effects the clip lists are shown. The clip itself is that of the level below.
    pub enhanced: bool,
}

impl EmoteLevel {
    /// The level that plays `set` as it is.
    pub fn plain(set: u8) -> Self {
        Self { number: set.saturating_mul(2).saturating_sub(1), set, enhanced: false }
    }

    /// The level that plays `set` with its effects.
    pub fn enhanced(set: u8) -> Self {
        Self { number: set.saturating_mul(2), set, enhanced: true }
    }

    /// What this level is, for a tooltip.
    pub fn describe(&self) -> String {
        if self.enhanced {
            format!("Level {}: level {} with particle effects", self.number, self.number - 1)
        } else {
            format!("Level {}: its own animation", self.number)
        }
    }
}

/// An emote of the game and where each of its clip sets shows up in the list of tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct EmoteFamily {
    /// The collectible's name: `shrug`, `armwave`.
    pub id: String,
    /// The game's own group for it, `gesture` and the like.
    pub category: String,
    /// How far the game lets a player take it.
    pub max_level: u32,
    /// For each clip set, lowest first, the indices into the tile list that play it. The first is
    /// the one that stands for the emote; the rest are further poses of the same set.
    pub sets: Vec<(u8, Vec<usize>)>,
}

impl EmoteFamily {
    /// The levels there are clips for, lowest first.
    pub fn levels(&self) -> Vec<EmoteLevel> {
        let top = self.max_level.max(1);
        let mut out = Vec::new();
        for &(set, _) in &self.sets {
            for level in [EmoteLevel::plain(set), EmoteLevel::enhanced(set)] {
                if u32::from(level.number) <= top {
                    out.push(level);
                }
            }
        }
        out
    }

    pub fn level(&self, number: u8) -> Option<EmoteLevel> {
        self.levels().into_iter().find(|l| l.number == number)
    }

    /// The tile that plays `level`.
    pub fn tile(&self, level: EmoteLevel) -> Option<usize> {
        self.sets.iter().find(|(s, _)| *s == level.set)?.1.first().copied()
    }

    /// The first level it has.
    pub fn first(&self) -> Option<EmoteLevel> {
        self.levels().first().copied()
    }

    pub fn has_tile(&self, item: usize) -> bool {
        self.sets.iter().any(|(_, tiles)| tiles.contains(&item))
    }

    /// The tile and set of one of its tiles.
    pub fn set_of(&self, item: usize) -> Option<u8> {
        self.sets.iter().find(|(_, tiles)| tiles.contains(&item)).map(|(s, _)| *s)
    }
}

/// Sorts the tiles into the emotes of `lessons`. A tile whose name carries no set number
/// (`JuggleEmote`, a lone pose) stays out, as does one no emote claims.
pub fn group_emotes(items: &[AnimBrowserItem], lessons: &[&Lesson]) -> Vec<EmoteFamily> {
    // `dance` also starts `dancePoseHuge`, so the longest name gets first pick of a clip.
    let mut order: Vec<&Lesson> = lessons.to_vec();
    order.sort_by_key(|l| std::cmp::Reverse(l.param.len()));
    let mut found: Vec<EmoteFamily> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let name = &item.icon_entry().name;
        let Some(set) = item.level().or_else(|| level_of_name(name)) else { continue };
        if !item.is_animated() && !item.is_sequence() {
            continue;
        }
        let Some(lesson) = order.iter().find(|l| l.uses_clip(name)) else { continue };
        let at = match found.iter().position(|f| f.id == lesson.id) {
            Some(at) => at,
            None => {
                found.push(EmoteFamily { id: lesson.id.clone(), category: lesson.category.clone(), max_level: lesson.max_level, sets: Vec::new() });
                found.len() - 1
            }
        };
        let family = &mut found[at];
        match family.sets.iter_mut().find(|(s, _)| *s == set) {
            // A sequence stands for the emote better than a lone clip of the same set.
            Some((_, tiles)) if item.is_sequence() => tiles.insert(0, i),
            Some((_, tiles)) => tiles.push(i),
            None => family.sets.push((set, vec![i])),
        }
    }
    for f in &mut found {
        f.sets.sort_by_key(|(s, _)| *s);
    }
    found.retain(|f| !f.levels().is_empty());
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kid::anim::{AnimCategory, AnimEntryMeta, AnimSeqPhase, AnimSequence};
    use crate::world::spirits::LessonKind;

    fn clip(name: &str, frames: u32) -> AnimEntryMeta {
        AnimEntryMeta {
            pack_name: "CharKidAnimEmote_B".into(),
            name: name.into(),
            display_name: name.into(),
            category: AnimCategory::Emote,
            start_frame: 0,
            end_frame: frames,
            is_loop: true,
            speed: 1.0,
            particle_events: Vec::new(),
        }
    }

    fn single(name: &str) -> AnimBrowserItem {
        AnimBrowserItem::Single(clip(name, 40))
    }

    fn sequence(base: &str, level: &str) -> AnimBrowserItem {
        let parts = [(AnimSeqPhase::Intro, "Enter"), (AnimSeqPhase::Loop, "Loop"), (AnimSeqPhase::Outro, "End")]
            .map(|(p, w)| (p, clip(&format!("{base}Emote{w}{level}"), 30)))
            .to_vec();
        AnimBrowserItem::Sequence(AnimSequence { display_name: base.into(), category: AnimCategory::Emote, parts })
    }

    fn lesson(id: &str, param: &str, max_level: u32) -> Lesson {
        Lesson { id: id.into(), kind: LessonKind::Emote, param: param.into(), icon: String::new(), level: String::new(), max_level, category: "gesture".into() }
    }

    #[test]
    fn levels_come_two_to_a_set() {
        assert_eq!(EmoteLevel::plain(1).number, 1);
        assert_eq!(EmoteLevel::enhanced(1).number, 2);
        assert_eq!((EmoteLevel::plain(2).number, EmoteLevel::enhanced(2).number), (3, 4));
        assert!(EmoteLevel::enhanced(2).enhanced && !EmoteLevel::plain(2).enhanced);
        assert!(EmoteLevel::enhanced(1).describe().contains("effects"));
    }

    #[test]
    fn an_emote_with_two_sets_has_four_levels() {
        let items = [single("shrugEmoteLv1"), single("shrugEmoteLv2"), single("nodEmoteLv1")];
        let (shrug, nod) = (lesson("shrug", "ShrugEmote", 4), lesson("nod", "NodEmote", 4));
        let found = group_emotes(&items, &[&shrug, &nod]);
        let shrug = found.iter().find(|f| f.id == "shrug").unwrap();
        let numbers: Vec<_> = shrug.levels().iter().map(|l| (l.number, l.set, l.enhanced)).collect();
        assert_eq!(numbers, [(1, 1, false), (2, 1, true), (3, 2, false), (4, 2, true)]);
        // Level 2 plays the clip of level 1, and level 4 that of level 3.
        let tile = |n: u8| shrug.tile(shrug.level(n).unwrap());
        assert_eq!((tile(1), tile(2), tile(3), tile(4)), (Some(0), Some(0), Some(1), Some(1)));
        // One set is two levels.
        let nod = found.iter().find(|f| f.id == "nod").unwrap();
        assert_eq!(nod.levels().len(), 2);
        assert!(nod.level(3).is_none() && nod.level(2).is_some_and(|l| l.enhanced));
    }

    #[test]
    fn the_game_caps_the_levels() {
        let items = [single("penguinDanceEmoteLv1"), single("penguinDanceEmoteLv2")];
        let found = group_emotes(&items, &[&lesson("penguindance", "PenguinDanceEmote", 2)]);
        assert_eq!(found[0].levels().len(), 2, "a second set does not give an emote made for two levels more");
        let one = group_emotes(&items, &[&lesson("penguindance", "PenguinDanceEmote", 1)]);
        assert_eq!(one[0].levels().iter().map(|l| l.number).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn an_emote_that_starts_at_its_second_set_has_only_its_own_levels() {
        // The clips of `cry` are `cryEmote_2` and `cryEmote_3`: levels 3 to 6.
        let items = [single("cryEmote_2"), single("cryEmote_2Enter"), single("cryEmote_3")];
        let found = group_emotes(&items, &[&lesson("cry", "CryEmote", 6)]);
        assert_eq!(found[0].levels().iter().map(|l| l.number).collect::<Vec<_>>(), [3, 4, 5, 6]);
        let yawn = group_emotes(&[single("yawnEmote_2")], &[&lesson("yawn", "YawnEmote", 4)]);
        assert_eq!(yawn[0].levels().iter().map(|l| l.number).collect::<Vec<_>>(), [3, 4]);
        assert!(yawn[0].level(1).is_none());
    }

    #[test]
    fn a_sequence_stands_for_its_set_and_the_longest_name_claims_a_clip() {
        let items = [single("armWavePoseLv1"), sequence("armWave", "Lv1"), single("dancePoseHuge01")];
        let (wave, dance) = (lesson("armwave", "ArmWaveEmote", 4), lesson("dance", "DanceEmote", 4));
        let found = group_emotes(&items, &[&dance, &wave]);
        let wave = found.iter().find(|f| f.id == "armwave").unwrap();
        assert_eq!(wave.sets, [(1, vec![1, 0])]);
        assert!(wave.has_tile(0) && wave.set_of(1) == Some(1));
        // A pose with no set number is not an emote level.
        assert!(found.iter().all(|f| !f.has_tile(2)));
    }

    #[test]
    fn what_no_emote_claims_is_left_out() {
        let found = group_emotes(&[single("bowlingLv1"), single("wipeBrowEmote_2")], &[&lesson("bow", "BowEmote", 4)]);
        assert!(found.is_empty());
    }
}

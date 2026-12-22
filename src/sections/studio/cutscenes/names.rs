//! The clips a timeline names, found among the kid's.
//!
//! Timelines name clips as the characters' animation packs do (`NodEmote_1`, `PullupEmote_1Exit`,
//! `IdleStandNeutralAct`); the kid's packs have the same movements as `nodEmoteLv1`,
//! `pullupEmoteEndLv1` and `idleStandNeutral`. A name is tried as it is, whatever its case, then in
//! the kid's spelling, then with another level of the emote when the kid has only that one.

use crate::core::Library;
use crate::stage::clips;
use film::ClipRef;
use std::collections::HashMap;

/// The kid's clips by name in lower case, and its sequences by the names of their parts.
pub struct Clips {
    by_name: HashMap<String, ClipRef>,
    sequences: Vec<(Vec<String>, Vec<ClipRef>)>,
}

impl Clips {
    pub fn new(lib: &Library) -> Option<Self> {
        let anims = lib.anims.as_ref()?;
        let mut by_name = HashMap::new();
        for e in &anims.all_entries {
            by_name.entry(e.name.to_ascii_lowercase()).or_insert_with(|| clips::of_entry(e));
        }
        let sequences = anims
            .browser_items
            .iter()
            .filter_map(|item| match item {
                data::kid::anim::AnimBrowserItem::Sequence(s) => Some((s.parts.iter().map(|(_, e)| e.name.to_ascii_lowercase()).collect(), clips::of_sequence(s))),
                data::kid::anim::AnimBrowserItem::Single(_) => None,
            })
            .collect();
        Some(Self { by_name, sequences })
    }

    /// The clips to play for a name of the game's: one clip, a clip that starts something with
    /// the loop that goes on from it, or a whole sequence.
    pub fn named(&self, name: &str) -> Option<Vec<ClipRef>> {
        spellings(name).iter().find_map(|s| self.find(s))
    }

    fn find(&self, lower: &str) -> Option<Vec<ClipRef>> {
        if let Some(c) = self.by_name.get(lower) {
            let mut out = vec![c.clone()];
            if let Some(i) = lower.rfind("enter") {
                let looped = format!("{}loop{}", &lower[..i], &lower[i + 5..]);
                if let Some(l) = self.by_name.get(&looped).filter(|l| l.pack == c.pack) {
                    out.push(l.clone());
                }
            }
            return Some(out);
        }
        self.sequences.iter().find(|(parts, _)| parts.iter().any(|p| p.starts_with(lower))).map(|(_, c)| c.clone())
    }
}

/// The ways the kid's packs may spell a clip of the game's, in lower case, likeliest first.
pub fn spellings(name: &str) -> Vec<String> {
    let lower = name.trim().to_ascii_lowercase();
    let mut out = vec![lower.clone()];
    if let Some(s) = lower.strip_suffix("act").filter(|s| !s.is_empty()) {
        out.push(s.to_owned());
    }
    // `stem_1`, `stemEmote_2Enter`, `stem_1Exit`: a level and what part of it.
    if let Some(u) = lower.rfind('_')
        && let Some(n) = lower[u + 1..].chars().next().filter(char::is_ascii_digit)
    {
        let stem = &lower[..u];
        let bare = stem.strip_suffix("emote").unwrap_or(stem);
        let rest = &lower[u + 2..];
        let parts: Vec<&str> = match rest {
            "" => vec!["", "enter"],
            "exit" => vec!["end", "exit"],
            r => vec![r],
        };
        for k in std::iter::once(n).chain(('1'..='4').filter(|d| *d != n)) {
            for base in [format!("{bare}emote"), bare.to_owned()] {
                for p in &parts {
                    out.push(format!("{base}{p}lv{k}"));
                }
            }
            out.push(format!("{stem}_{k}{rest}"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|s| seen.insert(s.clone()));
    out
}

#[cfg(test)]
mod tests {
    use super::spellings;

    #[test]
    fn the_games_names_in_the_kids_spelling() {
        let s = spellings("NodEmote_1");
        assert_eq!(s[0], "nodemote_1");
        assert!(s.iter().position(|x| x == "nodemotelv1") < s.iter().position(|x| x == "nodemotelv2"));
        assert!(spellings("PullupEmote_1Exit").contains(&"pullupemoteendlv1".to_owned()));
        assert!(spellings("LoopDanceEmote_2Enter").contains(&"loopdanceenterlv2".to_owned()));
        assert!(spellings("IdleStandNeutralAct").contains(&"idlestandneutral".to_owned()));
        assert_eq!(spellings("Skating"), ["skating"]);
    }
}

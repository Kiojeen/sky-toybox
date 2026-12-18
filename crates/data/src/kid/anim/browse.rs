//! The list of clips to pick from: names for people, kinds, and intros, loops and outros joined into one entry.

use super::*;

/// Phase within a multi-clip emote (intro→loop→outro / enter→loop→end).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimSeqPhase {
    Intro,
    Loop,
    Outro,
}

/// Grouped intro/loop/outro (or enter/loop/end) clips shown as one browser tile.
#[derive(Clone, Debug)]
pub struct AnimSequence {
    pub display_name: String,
    pub category: AnimCategory,
    pub parts: Vec<(AnimSeqPhase, AnimEntryMeta)>,
}

impl AnimSequence {
    pub fn icon_entry(&self) -> &AnimEntryMeta {
        self.parts
            .iter()
            .find(|(p, _)| *p == AnimSeqPhase::Loop)
            .or_else(|| self.parts.first())
            .map(|(_, e)| e)
            .expect("sequence has parts")
    }

    pub fn contains(&self, pack: &str, name: &str) -> bool {
        self.parts
            .iter()
            .any(|(_, e)| e.pack_name == pack && e.name == name)
    }

    /// Clips to play when the tile is clicked: intro/enter then loop/body (outro skipped).
    pub fn playback_parts(&self) -> Vec<AnimEntryMeta> {
        let mut intro = None;
        let mut mid = None;
        for (phase, entry) in &self.parts {
            match phase {
                AnimSeqPhase::Intro if intro.is_none() => intro = Some(entry.clone()),
                AnimSeqPhase::Loop if mid.is_none() => mid = Some(entry.clone()),
                AnimSeqPhase::Outro => {}
                _ => {}
            }
        }
        let mut out = Vec::new();
        if let Some(e) = intro {
            out.push(e);
        }
        if let Some(e) = mid {
            out.push(e);
        }
        if out.is_empty() {
            self.parts.iter().map(|(_, e)| e.clone()).collect()
        } else {
            out
        }
    }
}

/// One tile in the emote/pose browser: a lone clip or a multi-part sequence.
#[derive(Clone, Debug)]
pub enum AnimBrowserItem {
    Single(AnimEntryMeta),
    Sequence(AnimSequence),
}

impl AnimBrowserItem {
    pub fn display_name(&self) -> &str {
        match self {
            Self::Single(e) => &e.display_name,
            Self::Sequence(s) => &s.display_name,
        }
    }

    pub fn category(&self) -> AnimCategory {
        match self {
            Self::Single(e) => e.category,
            Self::Sequence(s) => s.category,
        }
    }

    pub fn icon_entry(&self) -> &AnimEntryMeta {
        match self {
            Self::Single(e) => e,
            Self::Sequence(s) => s.icon_entry(),
        }
    }

    pub fn is_sequence(&self) -> bool {
        matches!(self, Self::Sequence(_))
    }

    pub fn is_animated(&self) -> bool {
        match self {
            Self::Single(e) => e.is_animated(),
            Self::Sequence(_) => true,
        }
    }

    /// True for the Emotes tab: playable emote animations and sequences (not stances/idles).
    pub fn is_emote_anim(&self) -> bool {
        match self {
            Self::Single(e) => e.category == AnimCategory::Emote && e.is_animated(),
            Self::Sequence(s) => {
                s.category == AnimCategory::Emote
                    || s.parts
                        .iter()
                        .any(|(_, e)| e.category == AnimCategory::Emote)
            }
        }
    }

    pub fn matches_search(&self, q: &str) -> bool {
        if q.is_empty() {
            return true;
        }
        let q = q.to_ascii_lowercase();
        match self {
            Self::Single(e) => {
                e.display_name.to_ascii_lowercase().contains(&q)
                    || e.name.to_ascii_lowercase().contains(&q)
            }
            Self::Sequence(s) => {
                s.display_name.to_ascii_lowercase().contains(&q)
                    || s.parts.iter().any(|(_, e)| {
                        e.display_name.to_ascii_lowercase().contains(&q)
                            || e.name.to_ascii_lowercase().contains(&q)
                    })
            }
        }
    }

    /// The emote level the tile is for: the 1 in `armWaveEmoteLoopLv1`, the 2 in `hopLv2As01`. Emotes
    /// have clips for levels 1 and 2 only, however many levels the game lets a player reach.
    pub fn level(&self) -> Option<u8> {
        level_of_name(&self.icon_entry().name)
    }

    pub fn contains_clip(&self, pack: &str, name: &str) -> bool {
        match self {
            Self::Single(e) => e.pack_name == pack && e.name == name,
            Self::Sequence(s) => s.contains(pack, name),
        }
    }
}

pub(super) fn is_internal_variant(pack: &str, name: &str) -> bool {
    let nl = name.to_ascii_lowercase();
    // `dancePoseHugeIntroNoSound01` keeps trailing digits, so check the token itself.
    nl.contains("nosound")
        || nl.ends_with("silent")
        || nl.ends_with("alt")
        || nl.contains("cutstart")
        || nl.contains("cutend")
        || nl.contains("cuthold")
        || nl.starts_with("cine")
        || nl.contains("_cine")
        || (pack == "CharKidAnimGroundState" && nl.ends_with("act"))
        || nl.contains("sleepOnBed".to_ascii_lowercase().as_str())
        || nl.contains("sleeptostand")
        || nl.ends_with("dup")
}

pub(super) fn classify_anim(pack: &str, name: &str, start_frame: u32, end_frame: u32) -> AnimCategory {
    let nl = name.to_ascii_lowercase();
    let is_single_idle = start_frame == end_frame
        && (nl.starts_with("idlestand")
            || nl.starts_with("idlesit")
            || nl.starts_with("idlesleep")
            || nl.starts_with("idlesquat"));
    if (pack == "CharKidAnimGroundState" && is_single_idle) || is_single_idle {
        AnimCategory::Stance
    } else if nl.starts_with("modifyreaction") || nl.contains("selfexam") {
        AnimCategory::Closet
    } else if pack.contains("Fly") || nl.starts_with("air") || nl.contains("dive") {
        AnimCategory::Flight
    } else if pack.contains("Emote")
        || nl.starts_with("wave")
        || nl == "small_clap"
        || nl.starts_with("gratitude")
        || nl.contains("dance")
    {
        AnimCategory::Emote
    } else {
        AnimCategory::Action
    }
}

pub(super) fn humanize_anim_name(raw: &str) -> String {
    let mut s = raw
        .replace("Emote_2", "")
        .replace("EmoteLv1", "")
        .replace("EmoteLv2", " Lv2")
        .replace("Emotelvl2", " Lv2")
        .replace("Emotelvl", "")
        .replace("Emote", "")
        .replace("ModifyReaction", "Try On ")
        .replace("modifyReaction", "Try On ");
    s = s.replace('_', " ");
    let mut out = String::with_capacity(s.len() + 8);
    let mut prev_lower = false;
    for ch in s.chars() {
        if ch.is_ascii_uppercase() && prev_lower {
            out.push(' ');
        }
        if out.is_empty() {
            out.extend(ch.to_uppercase());
        } else {
            out.push(ch);
        }
        prev_lower = ch.is_ascii_lowercase();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse enter/loop/end or intro/outro phase markers used by Sky emote clips.
fn parse_seq_phase(name: &str) -> Option<(String, AnimSeqPhase, String)> {
    // Trailing level: Lv1 / lvl2 / _Lv1
    let (stem, level) = split_level_suffix(name);

    // IntroNN → body is stem+NN (e.g. dancePoseHugeIntro01 + dancePoseHuge01).
    if let Some((base, digits)) = split_intro_with_digits(&stem) {
        return Some((base, AnimSeqPhase::Intro, format!("{level}{digits}")));
    }

    let stem_l = stem.to_ascii_lowercase();
    let phase_suf = [
        ("enter", AnimSeqPhase::Intro),
        ("intro", AnimSeqPhase::Intro),
        ("loop", AnimSeqPhase::Loop),
        ("end", AnimSeqPhase::Outro),
        ("outro", AnimSeqPhase::Outro),
    ];
    for (suf, phase) in phase_suf {
        if let Some(base) = stem_l.strip_suffix(suf) {
            if base.is_empty() {
                continue;
            }
            // Keep original casing for the base prefix length.
            let base_owned = stem[..base.len()].to_string();
            return Some((base_owned, phase, level));
        }
    }
    None
}

fn split_level_suffix(name: &str) -> (String, String) {
    let bytes = name.as_bytes();
    let n = bytes.len();
    // ...Lv1 / ...lvl2 / ...LV12
    if n >= 3 {
        let tail3 = &name[n.saturating_sub(3)..];
        let tl = tail3.to_ascii_lowercase();
        if tl.starts_with("lv") && tl.as_bytes().get(2).is_some_and(|c| c.is_ascii_digit()) {
            // extend through extra digits
            let mut i = n - 1;
            while i > 0 && bytes[i].is_ascii_digit() {
                i -= 1;
            }
            // i points at last non-digit; expect 'v' then 'l'
            if i >= 1
                && (bytes[i] == b'v' || bytes[i] == b'V')
                && (bytes[i - 1] == b'l' || bytes[i - 1] == b'L')
            {
                let start = i - 1;
                return (name[..start].to_string(), name[start..].to_string());
            }
        }
    }
    (name.to_string(), String::new())
}

fn split_intro_with_digits(stem: &str) -> Option<(String, String)> {
    let bytes = stem.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == bytes.len() || i == 0 {
        return None;
    }
    let digits = &stem[i..];
    let head = &stem[..i];
    let hl = head.to_ascii_lowercase();
    let base = hl.strip_suffix("intro")?;
    if base.is_empty() {
        return None;
    }
    Some((head[..base.len()].to_string(), digits.to_string()))
}

fn seq_group_key(pack: &str, base: &str, tag: &str) -> String {
    format!("{}|{}|{}", pack, base.to_ascii_lowercase(), tag.to_ascii_lowercase())
}

pub(super) fn build_browser_items(all: &[AnimEntryMeta]) -> Vec<AnimBrowserItem> {
    use std::collections::HashSet;

    // Index by pack+lowercase name for intro→body pairing.
    let mut by_name: HashMap<(String, String), &AnimEntryMeta> = HashMap::new();
    for e in all {
        by_name.insert((e.pack_name.clone(), e.name.to_ascii_lowercase()), e);
    }

    // group_key → (phase, entry)
    let mut groups: HashMap<String, Vec<(AnimSeqPhase, AnimEntryMeta)>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut claimed: HashSet<(String, String)> = HashSet::new();

    // Pass 1: enter/loop/end (and intro/outro without required digits).
    for e in all {
        let Some((base, phase, tag)) = parse_seq_phase(&e.name) else {
            continue;
        };
        // Digit-tagged intros are handled in pass 2 with their body partner.
        if phase == AnimSeqPhase::Intro && !tag.is_empty() && tag.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let key = seq_group_key(&e.pack_name, &base, &tag);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push((phase, e.clone()));
    }

    // Pass 2: IntroNN + bodyNN (dancePoseHugeIntro01 + dancePoseHuge01).
    for e in all {
        let Some((base, phase, tag)) = parse_seq_phase(&e.name) else {
            continue;
        };
        if phase != AnimSeqPhase::Intro || tag.is_empty() || !tag.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let body_name = format!("{base}{tag}");
        let Some(body) = by_name.get(&(e.pack_name.clone(), body_name.to_ascii_lowercase())) else {
            continue;
        };
        let key = seq_group_key(&e.pack_name, &base, &tag);
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        let slot = groups.entry(key).or_default();
        if !slot.iter().any(|(p, x)| *p == AnimSeqPhase::Intro && x.name == e.name) {
            slot.push((AnimSeqPhase::Intro, e.clone()));
        }
        if !slot
            .iter()
            .any(|(p, x)| *p == AnimSeqPhase::Loop && x.name == body.name)
        {
            slot.push((AnimSeqPhase::Loop, (*body).clone()));
        }
    }

    let mut items = Vec::new();
    for key in &order {
        let Some(parts) = groups.get_mut(key) else {
            continue;
        };
        parts.sort_by_key(|(p, e)| (*p, e.name.clone()));
        parts.dedup_by(|a, b| a.0 == b.0 && a.1.name == b.1.name && a.1.pack_name == b.1.pack_name);

        let phases: HashSet<AnimSeqPhase> = parts.iter().map(|(p, _)| *p).collect();
        // A real sequence needs a mid/body plus at least one enter/intro or end/outro.
        let is_seq = phases.contains(&AnimSeqPhase::Loop)
            && (phases.contains(&AnimSeqPhase::Intro) || phases.contains(&AnimSeqPhase::Outro));

        if !is_seq {
            continue;
        }

        for (_, e) in parts.iter() {
            claimed.insert((e.pack_name.clone(), e.name.clone()));
        }

        let category = parts
            .iter()
            .map(|(_, e)| e.category)
            .find(|c| *c == AnimCategory::Emote)
            .unwrap_or(parts[0].1.category);

        // Display from the loop/body name with phase tokens stripped.
        let label_src = parts
            .iter()
            .find(|(p, _)| *p == AnimSeqPhase::Loop)
            .or_else(|| parts.iter().find(|(p, _)| *p == AnimSeqPhase::Intro))
            .map(|(_, e)| e.name.as_str())
            .unwrap_or(parts[0].1.name.as_str());
        let display_name = humanize_seq_name(label_src);

        items.push(AnimBrowserItem::Sequence(AnimSequence {
            display_name,
            category,
            parts: parts.clone(),
        }));
    }

    for e in all {
        if claimed.contains(&(e.pack_name.clone(), e.name.clone())) {
            continue;
        }
        items.push(AnimBrowserItem::Single(e.clone()));
    }
    items
}

fn humanize_seq_name(raw: &str) -> String {
    let (stem, level) = split_level_suffix(raw);
    let bl = stem.to_ascii_lowercase();
    let mut base = stem.clone();
    for suf in ["enter", "intro", "loop", "end", "outro"] {
        if let Some(prefix) = bl.strip_suffix(suf)
            && !prefix.is_empty() {
                base = stem[..prefix.len()].to_string();
                break;
            }
    }
    let mut name = base;
    // Keep pose index digits that were part of IntroNN pairing.
    if let Some((b, digits)) = split_intro_with_digits(&name) {
        name = format!("{b}{digits}");
    }
    if !level.is_empty() {
        name.push_str(&level);
    }
    humanize_anim_name(&name)
}

pub(super) fn build_curated_browser_items(
    browser: &[AnimBrowserItem],
    curated: &[AnimEntryMeta],
) -> Vec<AnimBrowserItem> {
    use std::collections::HashSet;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for clip in curated {
        let Some(item) = browser
            .iter()
            .find(|i| i.contains_clip(&clip.pack_name, &clip.name))
        else {
            continue;
        };
        let key = match item {
            AnimBrowserItem::Single(e) => format!("s:{}:{}", e.pack_name, e.name),
            AnimBrowserItem::Sequence(s) => {
                format!(
                    "q:{}:{}",
                    s.icon_entry().pack_name,
                    s.parts
                        .iter()
                        .map(|(_, e)| e.name.as_str())
                        .collect::<Vec<_>>()
                        .join("+")
                )
            }
        };
        if seen.insert(key) {
            out.push(item.clone());
        }
    }
    out
}

pub(super) fn build_curated_entries(all: &[AnimEntryMeta]) -> Vec<AnimEntryMeta> {
    // High-signal curated poses & looping animations showcased at the top of the Pose/Anim picker.
    let priority: &[(&str, &str)] = &[
        ("CharKidAnimGroundState", "idleStand"),
        ("CharKidAnimGroundState", "idleStandHandsOut"),
        ("CharKidAnimGroundState", "idleStandProud"),
        ("CharKidAnimGroundState", "idleStandSassy"),
        ("CharKidAnimGroundState", "idleStandTough"),
        ("CharKidAnimGroundState", "idleSitState"),
        ("CharKidAnimGroundState", "idleSquatNeutral"),
        ("CharKidAnimGroundState", "idleSleepState"),
        ("CharKidAnimEmote_B", "loopDanceLoopLv1"),
        ("CharKidAnimEmote_E", "showDanceEmoteLv2"),
        ("CharKidAnimEmote_G", "jollyDanceEmoteLoopLv1"),
        ("CharKidAnimEmote_G", "penguinDanceEmoteLoopLv1"),
        ("CharKidAnimEmote_H", "hypedanceEmoteLoopLv1"),
        ("CharKidAnimEmote_H", "jellyDanceEmoteLoopLv2"),
        ("CharKidAnimEmote_F", "headbobEmoteLoopLv1"),
        ("CharKidAnimEmote_E", "spinTrickEmoteLoopLv1"),
        ("CharKidAnimPlayerAct", "waveLarge"),
        ("CharKidAnimEmote_C", "RespectEmotelvl2"),
        ("CharKidAnimEmote_C", "SalutationEmotelvl"),
        ("CharKidAnimEmote_C", "JoyEmotelvl"),
        ("CharKidAnimEmote_B", "bowEmote_2"),
        ("CharKidAnimEmote_B", "cheerEmote_2"),
        ("CharKidAnimEmote_B", "backFlipEmote_2"),
        ("CharKidAnimEmote_B", "sparklerLoopLv1"),
        ("CharKidAnimEmote_C", "KungFuEmotelvl"),
        ("CharKidAnimEmote_C", "JuggleEmote"),
        ("CharKidAnimEmote_B", "thumbsUpEmote_2Loop"),
        ("CharKidAnimEmote_B", "yawnEmote_2"),
        ("CharKidAnimEmote_H", "readingEmoteLoopLv1"),
        ("CharKidAnimEmote_H", "cartwheelEmoteLoopLv1"),
        ("CharKidAnimEmote_I", "airplaneArmsEmoteLoopLv1"),
        ("CharKidAnimEmote_E", "peekEmoteLoopLv1"),
        ("CharKidAnimPlayerAct", "modifyReactionCape01"),
        ("CharKidAnimFlyState", "airIdle"),
        ("CharKidAnimFlyState", "dive"),
        ("CharKidAnimSceneAct", "selfExamA"),
    ];
    let mut curated = Vec::new();
    for (pack, clip) in priority {
        if let Some(found) = all
            .iter()
            .find(|e| e.pack_name == *pack && e.name == *clip)
        {
            curated.push(found.clone());
        }
    }
    curated
}

/// Which set of clips an emote clip belongs to, from its name: the 1 in `armWaveEmoteLoopLv1`, the 2
/// in `hopLv2As01` or `yawnEmote_2`. A bare `lvl` is level 1 (`SalutationEmotelvl`). `None` when the
/// name carries no set. The game's own levels are two to a set: see [`super::levels`].
pub fn level_of_name(name: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let by_lv = (0..bytes.len().saturating_sub(2)).find_map(|i| {
        let rest = lower.get(i..)?.strip_prefix("lv")?;
        let (rest, typo) = rest.strip_prefix('l').map_or((rest, false), |r| (r, true));
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        match rest.get(..end)?.parse() {
            Ok(n) => Some(n).filter(|n| (1..=9).contains(n)),
            // `lvl` with no number is how a few clips spell level 1.
            Err(_) => typo.then_some(1),
        }
    });
    by_lv.or_else(|| {
        // Older emotes count their clips `blowKissEmote_2`.
        let rest = lower.split_once("emote_")?.1;
        let digit = rest.chars().next()?.to_digit(10)?;
        (1..=3).contains(&digit).then_some(digit as u8)
    })
}

#[cfg(test)]
mod level_tests {
    use super::level_of_name;

    #[test]
    fn levels_are_read_from_names() {
        assert_eq!(level_of_name("armWaveEmoteEnterLv1"), Some(1));
        assert_eq!(level_of_name("evillaughEmoteLvl2"), Some(2));
        assert_eq!(level_of_name("hopLv2As01"), Some(2));
        assert_eq!(level_of_name("dancePoseHuge01"), None);
        assert_eq!(level_of_name("elves3"), None);
        assert_eq!(level_of_name("Lv"), None);
        assert_eq!(level_of_name("SalutationEmotelvl"), Some(1));
        assert_eq!(level_of_name("KungFuEmotelv2"), Some(2));
        assert_eq!(level_of_name("yawnEmote_2"), Some(2));
        assert_eq!(level_of_name("cryEmote_3Loop"), Some(3));
        assert_eq!(level_of_name("breakdance_lv2enter"), Some(2));
        assert_eq!(level_of_name("JuggleEmote_4"), None);
        assert_eq!(level_of_name("silverCape"), None);
        assert_eq!(level_of_name("kaffeeLv\u{e9}2"), None);
    }
}

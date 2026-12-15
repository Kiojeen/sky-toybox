//! Spirits, guides, shopkeepers and other characters from `NpcDefs.json`, with what they wear and
//! teach.
//!
//! An NPC's outfit is stored as name hashes, so every piece resolves to an outfit name and a
//! spirit can be loaded like any kid. `CollectibleDefs.json` uses the same names for what the
//! spirit teaches, and the levels refer to both.

use super::constellations::Constellation;
use super::outfits::OutfitIndex;
use super::source::{EMPTY_HASH, read_list, sentence};
use super::strings::Strings;
use crate::kid::catalog::OutfitSlot;
use anyhow::Result;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Spirit {
    /// `NpcDefs` name, e.g. `bellyscratch`.
    pub id: String,
    /// The game's name, or a readable form of the id when it has none.
    pub name: String,
    /// Whether `name` came from the game's strings.
    pub named: bool,
    pub role: Role,
    /// `season_07` or `mischief_25`; empty for spirits of the main story and where unknown.
    pub season: String,
    /// Level folders the spirit appears in. The one where it is found comes first.
    pub levels: Vec<String>,
    /// Outfit names by slot, ready for `AssetCatalog::by_name`.
    pub outfit: Vec<(OutfitSlot, String)>,
    /// Pieces whose id matches no outfit in this install.
    pub unknown_pieces: usize,
    /// Extra size on top of height. Kids are 1; tall spirits reach 3.5.
    pub scale: f32,
    /// -2 (short) to 2 (tall), like a kid's height; spirits may go past it.
    pub height: f32,
    /// Drives the body's small random proportions.
    pub seed: u32,
    /// Empty for the kid's own skeleton.
    pub skeleton: String,
    pub anim_packs: Vec<String>,
    /// Shader the game draws the body with once the spirit is freed, e.g. `SpiritBody`.
    pub shader: String,
    /// Drawn see-through.
    pub ghost: bool,
    /// 0 to 12: how much cape energy it has.
    pub cape_level: u32,
    pub teaches: Option<Lesson>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Spirit,
    /// Season and event guides.
    Guide,
    Shop,
    /// People in crowds, quest characters and cut-scene doubles.
    Extra,
    /// Avatars of people who work at the studio. Keep them out of lists.
    Staff,
    /// Test entries.
    Test,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    /// Collectible name, the same as the spirit's id.
    pub id: String,
    pub kind: LessonKind,
    /// What the game fires: `BellyScratchEmote`, a stance number such as `14`, or a call name.
    pub param: String,
    /// Icon region name. Animated icons end in `Anim`; their first frame is the stem plus `0`.
    pub icon: String,
    /// Level the spirit is found in.
    pub level: String,
    pub max_level: u32,
    /// `gesture`, `dance`...; `emote_category_<x>` names it.
    pub category: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LessonKind {
    Emote,
    /// Done with another player: hugs, carries, handshakes.
    Action,
    Stance,
    Call,
}

/// Emotes whose clips are not named after them.
const RENAMED: &[(&str, &str)] = &[
    ("doze", "dozingOff"),
    ("draw", "drawing"),
    ("frustration", "frustrated"),
    ("mope", "mopey"),
    ("muscle", "ap21Muscle"),
    ("seek", "hideSeek"),
];

/// Stance id and the word its idle clips end in. The definitions only hold a number; the first few
/// were matched by comparing the poses with the icons (wide, hands on hips, crossed arms).
const STANCES: &[(&str, &str)] = &[
    ("normal", "Neutral"),
    ("brave", "HandsOut"),
    ("strong", "Proud"),
    ("sneaky", "Sneaky"),
    ("proud", "Tough"),
    ("love", "Solemn"),
    ("sass", "Sassy"),
    ("lazycool", "Lazy"),
    ("wise", "Wise"),
    ("timid", "Timid"),
    ("nerdy", "Nerdy"),
    ("injured", "Injured"),
    ("sad", "Sad"),
    ("guard", "Guard"),
];

impl Lesson {
    /// Whether a clip plays this: entering, looping and leaving, at every level.
    /// `BellyScratchEmote` owns `bellyScratchEnterLv1` and its siblings; a stance owns one idle
    /// each for standing, sitting, squatting and sleeping.
    pub fn uses_clip(&self, clip: &str) -> bool {
        let starts = |stem: &str| {
            let head = clip.get(..stem.len()).is_some_and(|h| h.eq_ignore_ascii_case(stem));
            // `bow` must not claim `bowlingLv1`.
            stem.len() > 2 && head && !clip[stem.len()..].starts_with(|c: char| c.is_ascii_lowercase())
        };
        if let Some((_, stem)) = RENAMED.iter().find(|(id, _)| *id == self.id) {
            return starts(stem);
        }
        match self.kind {
            LessonKind::Call => false,
            LessonKind::Stance => STANCES.iter().find(|(id, _)| *id == self.id).is_some_and(|(_, name)| {
                ["idleStand", "idleSit", "idleSquat", "idleSleep"].iter().any(|idle| {
                    clip.strip_prefix(idle).is_some_and(|rest| rest == *name || rest.strip_suffix("Act") == Some(name))
                })
            }),
            LessonKind::Emote | LessonKind::Action => {
                let stem = self.param.strip_suffix("Emote").unwrap_or(&self.param);
                starts(stem) || stem.strip_prefix("Offer").is_some_and(starts)
            }
        }
    }

    /// A label made from the id, for the many the game never names: "Belly scratch", "Cross arm",
    /// "Night bird". Try [`Strings::emote_name`] first.
    pub fn label(&self) -> String {
        match self.kind {
            // The icon says what the pose looks like: `UiEmoteStanceCrossArm`.
            LessonKind::Stance => sentence(self.icon.strip_prefix("UiEmoteStance").unwrap_or(&self.id)),
            _ => {
                let stem = self.param.strip_suffix("Emote").unwrap_or(&self.param);
                let stem = stem.strip_prefix("Offer").unwrap_or(stem);
                sentence(if stem.is_empty() { &self.id } else { stem })
            }
        }
    }

    /// The sound event of a call.
    pub fn call_event(&self) -> Option<String> {
        let mut chars = self.param.chars();
        let first = chars.next().filter(|_| self.kind == LessonKind::Call)?;
        Some(format!("Shout{}{}Collectible", first.to_ascii_uppercase(), chars.as_str()))
    }

    /// Region to draw for the icon.
    pub fn icon_region(&self) -> String {
        self.icon.strip_suffix("Anim").map_or_else(|| self.icon.clone(), |stem| format!("{stem}0"))
    }
}

/// A row of `CollectibleDefs.json`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Collectible {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub icon: String,
    pub level: String,
    pub params: String,
    pub emote_category: String,
    pub max_level: u32,
}

impl Collectible {
    pub fn lesson(&self) -> Option<Lesson> {
        let kind = match self.kind.as_str() {
            "emote" => LessonKind::Emote,
            "action" => LessonKind::Action,
            "attitude" => LessonKind::Stance,
            "voice" => LessonKind::Call,
            _ => return None,
        };
        Some(Lesson {
            id: self.name.clone(),
            kind,
            param: self.params.clone(),
            icon: self.icon.clone(),
            level: self.level.clone(),
            max_level: self.max_level.max(1),
            category: self.emote_category.clone(),
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct RawNpc {
    name: String,
    skeleton: String,
    #[serde(rename = "animPack")]
    anim_pack: String,
    #[serde(rename = "animPack2")]
    anim_pack2: String,
    outfit: BTreeMap<String, serde_json::Value>,
    npc_pool: String,
    spirit: bool,
    ghost: bool,
    #[serde(rename = "capeLevel")]
    cape_level: f32,
}

pub fn load_npcs(resources: &Path) -> Result<Vec<RawNpc>> {
    read_list(&resources.join("NpcDefs.json"))
}

pub fn load_collectibles(resources: &Path) -> Result<Vec<Collectible>> {
    read_list(&resources.join("CollectibleDefs.json"))
}

/// Joins the tables. `seen_in` lists the levels each NPC is placed in.
pub fn build(
    npcs: &[RawNpc],
    collectibles: &[Collectible],
    outfits: &OutfitIndex,
    maps: &[Constellation],
    strings: &Strings,
    seen_in: &HashMap<String, Vec<String>>,
) -> Vec<Spirit> {
    let by_name: HashMap<&str, &Collectible> = collectibles.iter().map(|c| (c.name.as_str(), c)).collect();
    let mut season_of: HashMap<&str, String> = HashMap::new();
    for map in maps {
        for star in &map.stars {
            let season = map.season.map_or(String::new(), |n| format!("season_{n:02}"));
            season_of.entry(star.item.as_str()).or_insert(season);
        }
    }
    npcs.iter()
        .filter(|n| !n.name.is_empty())
        .map(|npc| {
            let collectible = by_name.get(npc.name.as_str()).copied();
            let name = strings.spirit_name(&npc.name);
            let (mut outfit, mut unknown_pieces) = (Vec::new(), 0);
            for slot in OutfitSlot::ALL {
                let key = slot.label().to_ascii_lowercase();
                let id = npc.outfit.get(&key).or_else(|| npc.outfit.get(type_key(slot)));
                let Some(hash) = id.and_then(|v| v.get("id")).and_then(|v| v.as_u64()) else { continue };
                match outfits.by_hash(hash as u32) {
                    Some(def) => outfit.push((slot, def.name.clone())),
                    None => unknown_pieces += usize::from(hash as u32 != EMPTY_HASH),
                }
            }
            let mut levels: Vec<String> = collectible.map(|c| c.level.clone()).into_iter().collect();
            levels.extend(seen_in.get(&npc.name).into_iter().flatten().cloned());
            levels.retain(|l| !l.is_empty());
            let mut unique = Vec::new();
            for l in levels {
                if !unique.contains(&l) {
                    unique.push(l);
                }
            }
            let number = |key: &str| npc.outfit.get(key).and_then(|v| v.as_f64()).map(|v| v as f32);
            let season = match season_of.get(npc.name.as_str()) {
                Some(s) => s.clone(),
                None => season_from(&npc.name, &outfit, outfits),
            };
            let body = outfit.iter().find(|(s, _)| *s == OutfitSlot::Body).and_then(|(_, n)| outfits.by_name(n));
            Spirit {
                role: role(npc, name.is_some(), season_of.contains_key(npc.name.as_str()), collectible),
                named: name.is_some(),
                name: name.unwrap_or_else(|| sentence(&npc.name)),
                id: npc.name.clone(),
                season,
                levels: unique,
                shader: body.map(|b| b.spirit_shader.clone()).unwrap_or_default(),
                outfit,
                unknown_pieces,
                scale: number("scale").filter(|s| *s > 0.0).unwrap_or(1.0),
                height: number("height").unwrap_or(0.0),
                seed: npc.outfit.get("seed").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                skeleton: npc.skeleton.clone(),
                anim_packs: [&npc.anim_pack, &npc.anim_pack2].into_iter().filter(|p| !p.is_empty()).cloned().collect(),
                ghost: npc.ghost,
                cape_level: npc.cape_level.max(0.0) as u32,
                teaches: collectible.and_then(Collectible::lesson),
            }
        })
        .collect()
}

fn type_key(slot: OutfitSlot) -> &'static str {
    match slot {
        OutfitSlot::Body => "body",
        OutfitSlot::Wing => "wing",
        OutfitSlot::Hair => "hair",
        OutfitSlot::Hat => "hat",
        OutfitSlot::Mask => "mask",
        OutfitSlot::Face => "face",
        OutfitSlot::Horn => "horn",
        OutfitSlot::Neck => "neck",
        OutfitSlot::Feet => "feet",
        OutfitSlot::Prop => "prop",
    }
}

fn role(npc: &RawNpc, named: bool, on_a_map: bool, collectible: Option<&Collectible>) -> Role {
    let id = npc.name.to_ascii_lowercase();
    if id.starts_with("tgc") || npc.npc_pool.contains("TGC") {
        return Role::Staff;
    }
    if id.starts_with("test") || id.contains("marketing") || id.contains("dummy") {
        return Role::Test;
    }
    if id.contains("shop") || id.contains("iap") {
        return Role::Shop;
    }
    match collectible.map(|c| c.kind.as_str()) {
        Some("quest_giver") => return Role::Guide,
        Some("emote" | "attitude" | "voice" | "action") if npc.spirit || named => return Role::Spirit,
        // Some seasons have spirits that teach nothing, only sell items.
        _ if on_a_map && named => return Role::Spirit,
        _ => {}
    }
    if id.starts_with("quest") && named { Role::Guide } else { Role::Extra }
}

/// `questap07` and `ap24_home` carry the season in the id. Otherwise the pieces decide, when at
/// least two agree and nothing else comes close.
fn season_from(id: &str, outfit: &[(OutfitSlot, String)], outfits: &OutfitIndex) -> String {
    let lower = id.to_ascii_lowercase();
    let tail = lower.strip_prefix("quest").unwrap_or(&lower);
    if let Some(digits) = tail.strip_prefix("ap").and_then(|t| t.get(..2))
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("season_{digits}");
    }
    let mut votes: BTreeMap<&str, usize> = BTreeMap::new();
    for season in outfit.iter().filter_map(|(_, n)| outfits.by_name(n)).map(|o| o.season.as_str()) {
        if super::seasons::is_dated(season) {
            *votes.entry(season).or_default() += 1;
        }
    }
    let total: usize = votes.values().sum();
    match votes.into_iter().max_by_key(|(_, n)| *n) {
        Some((season, n)) if n >= 2 && n * 2 > total => season.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::source::{fnv1a, parse_list};
    use super::*;

    fn fixture() -> Vec<Spirit> {
        let outfits = OutfitIndex::new(
            parse_list(
                br#"[{"name":"CharSkyKid_Body_T","type":"body","season":"season_09","spiritShader":"SpiritBody"},
                {"name":"CharSkyKid_Hair_T","type":"hair","season":"season_09"}]"#,
            )
            .unwrap(),
            Vec::new(),
        );
        let json = format!(
            r#"[{{"name":"hop","spirit":true,"animPack":"PackA","outfit":{{"body":{{"id":{}}},"hair":{{"id":{}}},
                "hat":{{"id":{}}},"mask":{{"id":12345}},"scale":1.5,"height":-0.5,"seed":9}}}},
              {{"name":"tgc_someone"}},{{"name":"questap24","outfit":{{}}}},{{"name":""}}]"#,
            fnv1a("CharSkyKid_Body_T"),
            fnv1a("CharSkyKid_Hair_T"),
            EMPTY_HASH
        );
        let npcs: Vec<RawNpc> = parse_list(json.as_bytes()).unwrap();
        let collectibles: Vec<Collectible> = parse_list(
            br#"[{"name":"hop","type":"emote","params":"HopAboutEmote","level":"Hill","icon":"UiHopAnim","max_level":4},
                {"name":"questap24","type":"quest_giver"}]"#,
        )
        .unwrap();
        let strings =
            Strings::from_tables("Base", HashMap::new(), [("name_hop".to_string(), "Hopper".to_string())].into());
        let seen = HashMap::from([("hop".to_string(), vec!["Valley".to_string(), "Hill".to_string()])]);
        build(&npcs, &collectibles, &outfits, &[], &strings, &seen)
    }

    #[test]
    fn joins_outfit_lesson_and_levels() {
        let all = fixture();
        assert_eq!(all.len(), 3);
        let hop = &all[0];
        assert_eq!((hop.name.as_str(), hop.named, hop.role), ("Hopper", true, Role::Spirit));
        assert_eq!(hop.season, "season_09");
        assert_eq!(hop.levels, ["Hill", "Valley"]);
        assert_eq!(hop.outfit[0], (OutfitSlot::Body, "CharSkyKid_Body_T".to_string()));
        assert_eq!((hop.outfit.len(), hop.unknown_pieces), (2, 1));
        assert_eq!((hop.scale, hop.height, hop.seed), (1.5, -0.5, 9));
        assert_eq!(hop.shader, "SpiritBody");
        let lesson = hop.teaches.as_ref().unwrap();
        assert!(lesson.uses_clip("hopAboutEnterLv1") && lesson.uses_clip("hopAbout"));
        assert!(!lesson.uses_clip("hopAboutsLv1") && !lesson.uses_clip("hop"));
        assert_eq!(lesson.icon_region(), "UiHop0");
    }

    #[test]
    fn roles_and_seasons_from_ids() {
        let all = fixture();
        assert_eq!(all[1].role, Role::Staff);
        assert_eq!((all[2].role, all[2].season.as_str()), (Role::Guide, "season_24"));
        assert_eq!((all[2].name.as_str(), all[2].named), ("Questap24", false));
    }

    #[test]
    fn lessons_know_their_clips_and_calls() {
        let of = |name: &str, kind: &str, params: &str| {
            let c = Collectible { name: name.into(), kind: kind.into(), params: params.into(), ..Default::default() };
            c.lesson().unwrap()
        };
        let shake = of("shake", "action", "OfferHandShakeEmote");
        assert!(shake.uses_clip("offerHandShakeLv1") && shake.uses_clip("handShakeTakeLv2"));
        assert!(of("doze", "emote", "DozeEmote").uses_clip("dozingOffLoopLv1"));
        let proud = of("proud", "attitude", "5");
        assert!(proud.uses_clip("idleSitTough") && proud.uses_clip("idleStandToughAct"));
        assert!(!proud.uses_clip("idleStandProud") && !proud.uses_clip("idleStand"));
        let call = of("nightbird", "voice", "nightBird");
        assert_eq!(call.call_event().as_deref(), Some("ShoutNightBirdCollectible"));
        assert_eq!([shake.label(), proud.label(), call.label()], ["Hand shake", "Proud", "Night bird"]);
        assert!(!call.uses_clip("nightBird") && proud.call_event().is_none());
        assert!(Collectible { kind: "item".into(), ..Default::default() }.lesson().is_none());
    }
}

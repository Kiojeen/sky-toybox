//! Per-item style features, computed once per catalog.
//!
//! Everything the outfit search needs (perceptual colours, set / spirit grouping,
//! theme words, compatibility flags) is pulled out of `OutfitDefs.json` here so scoring a
//! candidate is a handful of float ops, not string work.

use super::color::Lab;
use sky_data::kid::catalog::{AssetCatalog, OutfitItem, OutfitSlot};
use std::collections::HashMap;

pub const SLOT_COUNT: usize = 10;

/// Position of a slot in [`OutfitSlot::ALL`].
pub fn slot_index(slot: OutfitSlot) -> usize {
    match slot {
        OutfitSlot::Body => 0,
        OutfitSlot::Wing => 1,
        OutfitSlot::Hair => 2,
        OutfitSlot::Hat => 3,
        OutfitSlot::Mask => 4,
        OutfitSlot::Face => 5,
        OutfitSlot::Horn => 6,
        OutfitSlot::Neck => 7,
        OutfitSlot::Feet => 8,
        OutfitSlot::Prop => 9,
    }
}

/// How much of the kid a slot covers on screen; colour and set scores are weighted by it.
pub fn slot_weight(slot: OutfitSlot) -> f32 {
    match slot {
        OutfitSlot::Body => 1.0,
        OutfitSlot::Wing => 1.0,
        OutfitSlot::Hair => 0.7,
        OutfitSlot::Mask => 0.45,
        OutfitSlot::Hat => 0.45,
        OutfitSlot::Prop => 0.5,
        OutfitSlot::Neck => 0.35,
        OutfitSlot::Horn => 0.3,
        OutfitSlot::Feet => 0.3,
        OutfitSlot::Face => 0.3,
    }
}

/// Small, optional pieces: leaving them empty is a real choice.
pub fn is_accessory(slot: OutfitSlot) -> bool {
    matches!(
        slot,
        OutfitSlot::Hat | OutfitSlot::Horn | OutfitSlot::Face | OutfitSlot::Neck | OutfitSlot::Prop
    )
}

/// Loose aesthetic themes, matched on whole name words (not substrings, so "Season"
/// is not "sea" and every cape is not "flight").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Cozy,
    Spooky,
    Floral,
    Royal,
    Ocean,
    Music,
    Flight,
    Playful,
}

impl Theme {
    pub const ALL: [Theme; 8] = [
        Theme::Cozy,
        Theme::Spooky,
        Theme::Floral,
        Theme::Royal,
        Theme::Ocean,
        Theme::Music,
        Theme::Flight,
        Theme::Playful,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Cozy => "cozy winter",
            Theme::Spooky => "spooky",
            Theme::Floral => "floral",
            Theme::Royal => "regal",
            Theme::Ocean => "seaside",
            Theme::Music => "musician",
            Theme::Flight => "feathered",
            Theme::Playful => "playful",
        }
    }

    fn words(self) -> &'static [&'static str] {
        match self {
            Theme::Cozy => &[
                "cozy", "scarf", "sweater", "winter", "yeti", "wool", "fluffy", "fur", "muff",
                "muffs", "slipper", "slippers", "snowman", "snowflake", "xmas", "pinecone",
                "elk", "warmers", "mittens",
            ],
            Theme::Spooky => &[
                "witch", "bat", "spider", "pumpkin", "skull", "krill", "goth", "crabula",
                "mischief", "shadow", "raven", "withered", "curse", "smoked", "candy",
            ],
            Theme::Floral => &[
                "bloom", "flower", "flowers", "petal", "petals", "rose", "sunflower", "blossom",
                "leaf", "lily", "sakura", "lotus", "poppy", "wreath", "sprout", "sapling",
                "wisteria", "calla", "almond", "garden", "gardener",
            ],
            Theme::Royal => &[
                "crown", "prince", "king", "queen", "royal", "regal", "tiara", "pearl", "laurel",
                "fancy", "gown", "scepter", "fascinator", "ruler", "noble",
            ],
            Theme::Ocean => &[
                "ocean", "wave", "waves", "sea", "shell", "crab", "fish", "manta", "jellyfish",
                "jelly", "coral", "water", "swim", "snorkel", "seahorse", "seastar", "surfer",
                "beach", "manatee", "turtle", "pirate", "sailor", "foam", "flippers",
            ],
            Theme::Music => &[
                "guitar", "piano", "pianist", "harp", "flute", "lute", "drum", "music", "violin",
                "cello", "cellist", "bass", "saxophone", "ocarina", "bugle", "pan", "dundun",
                "mic", "band", "tune", "musician", "marching", "note", "sequencer",
            ],
            Theme::Flight => &[
                "feather", "feathers", "bird", "dove", "plume", "plumed", "aviator", "goggles",
                "pilot", "owl", "puffin", "dodo", "phoenix", "pigeon", "quail", "sparrow",
                "peacock",
            ],
            Theme::Playful => &[
                "jester", "bunny", "cat", "fox", "chibi", "rainbow", "balloon", "party",
                "birthday", "confetti", "juggler", "clown", "duck", "puppy", "pastry",
            ],
        }
    }

    fn families(self) -> &'static [&'static str] {
        match self {
            Theme::Cozy => &["feast"],
            Theme::Spooky => &["mischief"],
            Theme::Floral => &["bloom", "nature"],
            Theme::Royal => &[],
            Theme::Ocean => &["sunlight"],
            Theme::Music => &["music"],
            Theme::Flight => &[],
            Theme::Playful => &["color", "rainbow", "anniv"],
        }
    }

    fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// Everything the scorer knows about one catalog item.
#[derive(Clone, Debug)]
pub struct ItemFeat {
    pub slot: OutfitSlot,
    pub none: bool,
    pub color: Lab,
    pub accent: Lab,
    pub dyeable_primary: bool,
    /// Index into [`StyleIndex::sets`]: the season or event this piece came from.
    pub set: Option<u16>,
    /// Recurring event family ("mischief" for every Days of Mischief).
    pub family: Option<u16>,
    /// Name words rare enough to tie a spirit's pieces together ("bell", "triangle").
    pub tokens: Vec<u32>,
    pub themes: u16,
    /// Same garment in another colour ("Classic One Orange" / "Classic One Blue").
    pub variant: u64,
    /// Hair that already wears a hat or hood: a hair accessory would sit inside it.
    pub headwear_hair: bool,
    /// Face accessory that covers the whole face (elder masks, helms).
    pub covers_face: bool,
    pub onesie: bool,
    /// Furniture-sized back prop (couch, table, swing): fine in Sky, rarely the look.
    pub bulky: bool,
}

#[derive(Clone, Debug)]
pub struct SetInfo {
    /// "Season of Moomin", "Days of Mischief '25".
    pub label: String,
    /// Short name used in reasons: "Moomin", "Days of Mischief '25".
    pub short: String,
    /// Event family for recurring events (every Days of Mischief).
    pub family: Option<u16>,
    /// Eligible closet items per slot.
    pub slot_counts: [u16; SLOT_COUNT],
}

impl SetInfo {
    /// How much of a kid this set can dress, `0..=~5`.
    pub fn coverage(&self) -> f32 {
        OutfitSlot::ALL
            .iter()
            .map(|&s| {
                if self.slot_counts[slot_index(s)] > 0 {
                    slot_weight(s)
                } else {
                    0.0
                }
            })
            .sum()
    }
}

#[derive(Clone, Debug)]
pub struct DyeFeat {
    pub rgb: [f32; 3],
    pub lab: Lab,
    pub name: String,
}

/// Precomputed features for every catalog item. Build once after swatches are resolved.
#[derive(Clone, Debug, Default)]
pub struct StyleIndex {
    pub items: Vec<ItemFeat>,
    /// Eligible (closet) non-empty item ids per slot, and with non-closet items included.
    pub closet_by_slot: [Vec<usize>; SLOT_COUNT],
    pub any_by_slot: [Vec<usize>; SLOT_COUNT],
    /// The "None" item of each slot, when the slot can be left empty.
    pub none_item: [Option<usize>; SLOT_COUNT],
    pub sets: Vec<SetInfo>,
    pub token_names: Vec<String>,
    pub dyes: Vec<DyeFeat>,
}

/// Seasons that are not real outfit sets.
fn is_junk_season(season: &str) -> bool {
    matches!(season, "test" | "unused" | "furniture")
}

/// Props that are home furniture, debug shapes or stage pieces rather than something a kid
/// would carry on their back for a look.
fn is_odd_prop(item: &OutfitItem, words: &[String]) -> bool {
    if item.raw.season == "furniture" {
        return true;
    }
    const ODD: &[&str] = &[
        "unit", "cube", "cylinder", "sphere", "screen", "curtain", "window", "ceiling", "rug",
        "mural", "test", "pickup", "placeable", "goals", "fence", "brick", "bathtub", "sink",
        "stove", "oven", "dresser", "drawers", "cabinet", "bed", "sofa", "pillow", "cannon",
        "pin", "station", "recliner",
    ];
    words.iter().any(|w| ODD.contains(&w.as_str()))
}

const BULKY: &[&str] = &[
    "couch", "sofa", "chair", "armchair", "table", "bench", "bed", "divider", "perch", "shelf",
    "bookshelf", "lamp", "boat", "swing", "seesaw", "tent", "arch", "fountain", "stand", "stool",
    "carousel", "ladder", "blanket", "recliner", "cake", "bonfire", "post", "projector",
    "spotlight", "booth", "desk", "door", "wardrobe", "barrel", "crate", "stage", "station",
];

const HEADWEAR: &[&str] = &[
    "hat", "hood", "helmet", "cap", "bonnet", "turban", "crown", "goggles", "pumpkin", "snowman",
    "wrap", "yeti", "beanie", "witch", "xmas", "bandana", "dance",
];

/// Words that only say what kind of garment or which colour variant it is.
const GENERIC: &[&str] = &[
    "the", "and", "of", "body", "wing", "hair", "hat", "mask", "face", "horn", "neck", "feet",
    "prop", "classic", "basic", "default", "cape", "pants", "shoes", "boots", "dress", "short",
    "long", "small", "big", "large", "medium", "one", "two", "three", "new", "old", "red",
    "blue", "green", "yellow", "orange", "purple", "pink", "black", "white", "gold", "silver",
    "bronze", "dark", "light", "none",
];

const COLOR_WORDS: &[&str] = &[
    "red", "blue", "green", "yellow", "orange", "purple", "pink", "black", "white", "gold",
    "silver", "bronze", "teal", "ancestor", "dark", "light", "tgc",
];

/// Splits `CharSkyKid_Hat_AP24BellRibbon_01` into `["bell", "ribbon"]`.
pub fn name_words(raw_name: &str) -> Vec<String> {
    let mut s = raw_name;
    for p in ["CharSkyKid_", "CharSkyNPC_", "CharSky_"] {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest;
            break;
        }
    }
    for p in [
        "Body_", "Wing_", "Hair_", "Hat_", "Mask_", "Face_", "Horn_", "Neck_", "Feet_", "Prop_",
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest;
            break;
        }
    }
    // Season prefixes: AP24, AP, AP04 ...
    if let Some(rest) = s.strip_prefix("AP") {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if rest[digits..].starts_with(|c: char| c.is_ascii_uppercase() || c == '_') {
            s = &rest[digits..];
        }
    }
    let mut words = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let boundary = if c == '_' || c == ' ' || c == '-' {
            true
        } else if c.is_ascii_digit() {
            !cur.is_empty() && !cur.chars().last().is_some_and(|p| p.is_ascii_digit())
        } else if c.is_uppercase() {
            let prev = if i > 0 { chars[i - 1] } else { ' ' };
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower)
        } else {
            cur.chars().last().is_some_and(|p| p.is_ascii_digit())
        };
        if boundary && !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
        if c != '_' && c != ' ' && c != '-' {
            cur.extend(c.to_lowercase());
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words.retain(|w| !w.chars().all(|c| c.is_ascii_digit()));
    words
}

fn fnv(words: impl Iterator<Item = impl AsRef<str>>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in words {
        for b in w.as_ref().bytes().chain(std::iter::once(b' ')) {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// "Season of Moomin" for `season_24`, the event label for events.
fn set_labels(season: &str, label: &str) -> (String, String) {
    if season.starts_with("season_") {
        if label.starts_with("Season ") {
            (label.to_string(), label.to_string())
        } else {
            let short = label.trim_start_matches("The ").to_string();
            (format!("Season of {label}"), short)
        }
    } else {
        (label.to_string(), label.to_string())
    }
}

impl StyleIndex {
    pub fn new(catalog: &AssetCatalog) -> Self {
        let n = catalog.items.len();
        let words: Vec<Vec<String>> = catalog.items.iter().map(|it| name_words(&it.name)).collect();

        let mut set_ids: HashMap<String, u16> = HashMap::new();
        let mut sets: Vec<SetInfo> = Vec::new();
        let mut family_ids: HashMap<String, u16> = HashMap::new();
        let mut families: Vec<String> = Vec::new();
        let mut token_ids: HashMap<String, u32> = HashMap::new();
        let mut token_names: Vec<String> = Vec::new();
        let mut token_df: Vec<u16> = Vec::new();

        // Pass 1: which closet items are wearable at all, and token document frequencies.
        let mut wearable = vec![false; n];
        for (id, it) in catalog.items.iter().enumerate() {
            let none = it.slot.is_none_item(it);
            let ok = !none
                && !is_junk_season(&it.raw.season)
                && (it.slot != OutfitSlot::Prop
                    || (it.raw.shows_on_back() && !is_odd_prop(it, &words[id])));
            wearable[id] = ok;
            if ok && it.raw.in_closet {
                let mut seen = Vec::new();
                for w in &words[id] {
                    if GENERIC.contains(&w.as_str()) || w.len() < 3 || seen.contains(w) {
                        continue;
                    }
                    seen.push(w.clone());
                    let tid = *token_ids.entry(w.clone()).or_insert_with(|| {
                        token_names.push(w.clone());
                        token_df.push(0);
                        (token_names.len() - 1) as u32
                    });
                    token_df[tid as usize] += 1;
                }
            }
        }

        let mut items = Vec::with_capacity(n);
        let mut closet_by_slot: [Vec<usize>; SLOT_COUNT] = Default::default();
        let mut any_by_slot: [Vec<usize>; SLOT_COUNT] = Default::default();
        let mut none_item: [Option<usize>; SLOT_COUNT] = [None; SLOT_COUNT];

        for (id, it) in catalog.items.iter().enumerate() {
            let si = slot_index(it.slot);
            let none = it.slot.is_none_item(it);
            if none && none_item[si].is_none() {
                none_item[si] = Some(id);
            }
            let season = it.raw.season.as_str();
            let set = if season.is_empty() || is_junk_season(season) {
                None
            } else {
                let next = sets.len() as u16;
                let sid = *set_ids.entry(season.to_string()).or_insert_with(|| {
                    let (label, short) = set_labels(season, &it.season_label);
                    sets.push(SetInfo {
                        label,
                        short,
                        family: None,
                        slot_counts: [0; SLOT_COUNT],
                    });
                    next
                });
                Some(sid)
            };
            let family = season
                .split_once('_')
                .filter(|(f, _)| *f != "season" && !is_junk_season(season))
                .map(|(f, _)| {
                    let next = families.len() as u16;
                    *family_ids.entry(f.to_string()).or_insert_with(|| {
                        families.push(f.to_string());
                        next
                    })
                });
            if let Some(s) = set {
                sets[s as usize].family = family;
            }
            let w = &words[id];
            let tokens: Vec<u32> = w
                .iter()
                .filter_map(|t| token_ids.get(t).copied())
                .filter(|&t| (2..=12).contains(&token_df[t as usize]))
                .fold(Vec::new(), |mut v, t| {
                    if !v.contains(&t) {
                        v.push(t);
                    }
                    v
                });
            let mut themes = 0u16;
            let fam_name = season.split_once('_').map(|(f, _)| f).unwrap_or("");
            for th in Theme::ALL {
                if w.iter().any(|x| th.words().contains(&x.as_str()))
                    || th.families().contains(&fam_name)
                {
                    themes |= th.bit();
                }
            }
            let variant = fnv(
                w.iter()
                    .filter(|x| !COLOR_WORDS.contains(&x.as_str()) && x.len() > 1),
            ) ^ (si as u64);
            let headwear_hair =
                it.slot == OutfitSlot::Hair && w.iter().any(|x| HEADWEAR.contains(&x.as_str()));
            let covers_face = it.slot == OutfitSlot::Face
                && w.iter().any(|x| {
                    matches!(x.as_str(), "elder" | "helm" | "skull" | "jaw" | "crab")
                });
            let closet_ok = wearable[id] && it.raw.in_closet;
            let any_ok = wearable[id];
            if !none {
                if closet_ok {
                    closet_by_slot[si].push(id);
                    if let Some(s) = set {
                        sets[s as usize].slot_counts[si] += 1;
                    }
                }
                if any_ok {
                    any_by_slot[si].push(id);
                }
            }
            items.push(ItemFeat {
                slot: it.slot,
                none,
                color: Lab::from_rgb(it.swatch_rgb),
                accent: Lab::from_rgb(it.accent_rgb),
                dyeable_primary: it.raw.dyeable_primary,
                set,
                family,
                tokens,
                themes,
                variant,
                headwear_hair,
                covers_face,
                onesie: it.raw.is_onesie,
                bulky: it.slot == OutfitSlot::Prop
                    && w.iter().any(|x| BULKY.contains(&x.as_str())),
            });
        }

        let dyes = catalog
            .dye_colors
            .iter()
            .map(|d| {
                let rgb = d.rgb();
                DyeFeat {
                    rgb,
                    lab: Lab::from_rgb(rgb),
                    name: dye_label(&d.name),
                }
            })
            .collect();

        Self {
            items,
            closet_by_slot,
            any_by_slot,
            none_item,
            sets,
            token_names,
            dyes,
        }
    }

    pub fn candidates(&self, slot: OutfitSlot, include_non_closet: bool) -> &[usize] {
        let si = slot_index(slot);
        if include_non_closet {
            &self.any_by_slot[si]
        } else {
            &self.closet_by_slot[si]
        }
    }

    pub fn none_for(&self, slot: OutfitSlot) -> Option<usize> {
        self.none_item[slot_index(slot)]
    }

    /// Theme names an item carries.
    pub fn themes_of(&self, id: usize) -> Vec<Theme> {
        let bits = self.items.get(id).map(|f| f.themes).unwrap_or(0);
        Theme::ALL.into_iter().filter(|t| bits & t.bit() != 0).collect()
    }
}

/// `black_blue` -> "Black + Blue".
pub fn dye_label(raw: &str) -> String {
    raw.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_words_split_seasons_and_camel_case() {
        assert_eq!(name_words("CharSkyKid_Hat_AP24BellRibbon"), ["bell", "ribbon"]);
        assert_eq!(name_words("CharSkyKid_Hair_AP06WizardHat_01"), ["wizard", "hat"]);
        assert_eq!(name_words("CharSkyKid_Body_APMerchantPants_01"), ["merchant", "pants"]);
        assert_eq!(name_words("CharSkyKid_Wing_ClassicOne_Default"), ["classic", "one", "default"]);
        assert_eq!(name_words("CharSkyKid_Hair_AP16Fire"), ["fire"]);
        assert_eq!(dye_label("black_blue"), "Black + Blue");
    }
}

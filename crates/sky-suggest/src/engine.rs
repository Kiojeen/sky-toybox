//! Outfit scoring and generation.
//!
//! A look is scored on three things, each in `[0, 1]`:
//! - **harmony**: perceptual (OKLab) pair harmony between every two visible pieces, weighted by
//!   how much of the kid each covers and whether they touch (cape vs pants counts most),
//!   minus a penalty for more than three distinct hues;
//! - **coherence**: how much of the look comes from one season / spirit / event and shares a
//!   theme;
//! - **balance**: a sensible number of accessories, a cape that reads against the pants.
//!
//! Mode weights blend them and soft-rule penalties are subtracted; the result is shown 0–100
//! with a short reason ("Analogous blues · 4 Moomin pieces").
//!
//! Generation is a seeded, randomised greedy build (GRASP): a *plan* (colour scheme around a
//! base hue, or a target set) is drawn first, then slots are filled in order of visual weight
//! by sampling from the top candidates under the plan's utility. Several candidates are built
//! per requested look and picked with maximal marginal relevance so the list isn't five
//! variations of one outfit. Locked slots are copied in before anything else and every hard
//! compatibility rule is checked against them.

use super::color::{Lab, article, hue_diff, hue_name, mean_hue, pair_harmony, plural, smoothstep};
use super::index::{
    ItemFeat, SLOT_COUNT, StyleIndex, Theme, is_accessory, slot_index, slot_weight,
};
use sky_data::kid::catalog::OutfitSlot;
use std::collections::{HashMap, HashSet};

/// What kind of looks to build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SuggestMode {
    /// A spread: colour-harmony looks, matching sets and a minimal one.
    #[default]
    Mix,
    /// Pieces from any season chosen to form a colour scheme.
    Harmony,
    /// As much as possible from one season / spirit, filled in by colour.
    MatchingSet,
    /// Few accessories, quiet colours.
    Minimal,
    /// Anything goes (still no clipping combos).
    Wild,
}

impl SuggestMode {
    pub const ALL: [SuggestMode; 5] = [
        SuggestMode::Mix,
        SuggestMode::Harmony,
        SuggestMode::MatchingSet,
        SuggestMode::Minimal,
        SuggestMode::Wild,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SuggestMode::Mix => "Mix",
            SuggestMode::Harmony => "Colour harmony",
            SuggestMode::MatchingSet => "Matching set",
            SuggestMode::Minimal => "Minimal",
            SuggestMode::Wild => "Wild",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            SuggestMode::Mix => "A spread of colour-matched looks, season sets and a minimal one",
            SuggestMode::Harmony => "Pieces from any season that form a colour scheme",
            SuggestMode::MatchingSet => "Mostly one season or spirit, filled in by colour",
            SuggestMode::Minimal => "Few accessories and quiet colours",
            SuggestMode::Wild => "Anything goes, except pieces that clip into each other",
        }
    }

    fn weights(self) -> (f32, f32, f32) {
        match self {
            SuggestMode::Harmony | SuggestMode::Mix | SuggestMode::Wild => (0.6, 0.15, 0.25),
            SuggestMode::MatchingSet => (0.35, 0.45, 0.2),
            SuggestMode::Minimal => (0.45, 0.1, 0.45),
        }
    }
}

/// The colour scheme a look reads as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Neutral,
    NeutralAccent,
    Monochrome,
    Analogous,
    Complementary,
    SplitComplementary,
    Triadic,
    Mixed,
}

impl Scheme {
    pub fn label(self) -> &'static str {
        match self {
            Scheme::Neutral => "Neutrals",
            Scheme::NeutralAccent => "Neutral + accent",
            Scheme::Monochrome => "Monochrome",
            Scheme::Analogous => "Analogous",
            Scheme::Complementary => "Complementary",
            Scheme::SplitComplementary => "Split complementary",
            Scheme::Triadic => "Triadic",
            Scheme::Mixed => "Mixed",
        }
    }

    /// One-line description of the scheme for reasons.
    pub fn explain(self) -> &'static str {
        match self {
            Scheme::Neutral => "quiet tones only",
            Scheme::NeutralAccent => "neutrals let one colour stand out",
            Scheme::Monochrome => "one hue in several shades",
            Scheme::Analogous => "neighbouring hues",
            Scheme::Complementary => "opposite hues for contrast",
            Scheme::SplitComplementary => "one hue against two near its opposite",
            Scheme::Triadic => "three evenly spaced hues",
            Scheme::Mixed => "a free mix of colours",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScoreBreakdown {
    pub harmony: f32,
    pub coherence: f32,
    pub balance: f32,
    pub penalty: f32,
}

#[derive(Clone, Debug)]
pub struct OutfitScore {
    /// `0..=100`.
    pub score: f32,
    pub breakdown: ScoreBreakdown,
    pub scheme: Scheme,
    /// "Analogous blues", "Neutrals with a red accent".
    pub palette_label: String,
    /// Best set with at least two pieces: (set index, number of pieces).
    pub set: Option<(u16, usize)>,
    /// One line, fragments joined by " · ".
    pub reason: String,
}

/// A dye chosen for a suggested piece.
#[derive(Clone, Debug, PartialEq)]
pub struct DyePick {
    pub slot: OutfitSlot,
    pub rgb: [f32; 3],
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct OutfitSuggestion {
    pub title: String,
    /// The reason line, e.g. "Analogous blues · 4 Moomin pieces".
    pub subtitle: String,
    /// `0..=100`.
    pub score: f32,
    pub mode: SuggestMode,
    pub breakdown: ScoreBreakdown,
    pub slots: HashMap<OutfitSlot, usize>,
    /// Primary dyes to apply with the look.
    pub dyes: Vec<DyePick>,
    /// Representative colours, biggest piece first.
    pub palette: Vec<[f32; 3]>,
}

#[derive(Clone, Debug)]
pub struct SlotRecommendation {
    pub item_id: usize,
    /// `0..=100`.
    pub score: f32,
    pub reason: String,
}

/// Inputs shared by every suggestion call.
#[derive(Clone, Copy, Debug)]
pub struct SuggestRequest<'a> {
    pub equipped: &'a HashMap<OutfitSlot, usize>,
    /// Dyes on the current look, so locked dyed pieces are matched by their dyed colour.
    pub primary_dyes: Option<&'a HashMap<OutfitSlot, [f32; 3]>>,
    /// Slots kept exactly as equipped.
    pub locked: &'a HashSet<OutfitSlot>,
    pub mode: SuggestMode,
    /// Same seed, same inputs: same looks.
    pub seed: u64,
    pub count: usize,
    pub include_non_closet: bool,
}

pub type Outfit = [Option<usize>; SLOT_COUNT];

/// Fill order: big pieces first so small ones are matched to them.
const FILL_ORDER: [OutfitSlot; SLOT_COUNT] = [
    OutfitSlot::Body,
    OutfitSlot::Wing,
    OutfitSlot::Hair,
    OutfitSlot::Mask,
    OutfitSlot::Hat,
    OutfitSlot::Horn,
    OutfitSlot::Neck,
    OutfitSlot::Feet,
    OutfitSlot::Face,
    OutfitSlot::Prop,
];

// ---------------------------------------------------------------- rng

#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Rng(seed ^ 0x6A09_E667_F3BC_C908);
        r.next_u64();
        r
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next_u64() % n as u64) as usize }
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }

    /// Index drawn proportionally to `weights` (all zero: uniform).
    pub fn weighted(&mut self, weights: &[f32]) -> usize {
        let total: f32 = weights.iter().map(|w| w.max(0.0)).sum();
        if total <= 0.0 {
            return self.below(weights.len());
        }
        let mut x = self.f32() * total;
        for (i, w) in weights.iter().enumerate() {
            x -= w.max(0.0);
            if x <= 0.0 {
                return i;
            }
        }
        weights.len() - 1
    }
}

fn derive_seed(seed: u64, k: u64) -> u64 {
    Rng::new(seed ^ k.wrapping_mul(0xD1B5_4A32_D192_ED03)).next_u64()
}

// ---------------------------------------------------------------- colours of a look

/// A piece as the scorer sees it: colours after dye, and its weight.
#[derive(Clone, Copy, Debug)]
struct Member {
    slot: OutfitSlot,
    id: usize,
    color: Lab,
    accent: Lab,
    w: f32,
}

/// How much a dye takes over a piece's look. Sky dyes the main fabric region.
const DYE_COVER: f32 = 0.6;

fn dyed(f: &ItemFeat, dye: Option<Lab>) -> (Lab, Lab) {
    match dye {
        Some(d) => (f.color.mix(d, DYE_COVER), f.accent.mix(d, DYE_COVER * 0.5)),
        None => (f.color, f.accent),
    }
}

fn members(ix: &StyleIndex, outfit: &Outfit, dyes: &[Option<Lab>; SLOT_COUNT]) -> Vec<Member> {
    let mut out = Vec::with_capacity(SLOT_COUNT);
    for slot in OutfitSlot::ALL {
        let si = slot_index(slot);
        let Some(id) = outfit[si] else { continue };
        let Some(f) = ix.items.get(id) else { continue };
        if f.none {
            continue;
        }
        let (color, accent) = dyed(f, dyes[si]);
        out.push(Member { slot, id, color, accent, w: slot_weight(slot) });
    }
    out
}

/// Pieces that touch on screen are judged together more strictly.
fn adjacency(a: OutfitSlot, b: OutfitSlot) -> f32 {
    use OutfitSlot::*;
    match (a.min(b), a.max(b)) {
        (Body, Wing) => 1.6,
        (Body, Feet) => 1.4,
        (Hair, Hat) => 1.4,
        (Wing, Prop) => 1.3,
        (Hair, Horn) | (Hair, Mask) | (Mask, Face) | (Wing, Neck) => 1.2,
        (Body, Neck) => 1.1,
        _ => 1.0,
    }
}

fn piece_pair(a: &Member, b: &Member) -> f32 {
    0.85 * pair_harmony(a.color, b.color)
        + 0.075 * (pair_harmony(a.accent, b.color) + pair_harmony(a.color, b.accent))
}

/// Coherence link between two pieces in `[0, 1]`.
fn link(a: &ItemFeat, b: &ItemFeat) -> f32 {
    let shared_token = a.tokens.iter().any(|t| b.tokens.contains(t));
    if a.set.is_some() && a.set == b.set {
        return if shared_token { 1.0 } else { 0.75 };
    }
    if a.family.is_some() && a.family == b.family {
        return if shared_token { 0.6 } else { 0.45 };
    }
    if shared_token {
        // Base-game families (elder hair + elder mask) have no season to match on.
        return if a.set.is_none() || b.set.is_none() { 0.5 } else { 0.2 };
    }
    if a.themes & b.themes != 0 { 0.2 } else { 0.0 }
}

/// Distinct hues worn, as (mean hue, chromatic weight), heaviest first.
fn hue_clusters(ms: &[Member]) -> Vec<(f32, f32)> {
    let mut pts: Vec<(f32, f32)> = ms
        .iter()
        .flat_map(|m| {
            [
                (m.color.h, m.w * m.color.colorfulness()),
                (m.accent.h, 0.3 * m.w * m.accent.colorfulness()),
            ]
        })
        .filter(|p| p.1 > 0.05)
        .collect();
    pts.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut clusters: Vec<(Vec<(f32, f32)>, f32)> = Vec::new();
    for p in pts {
        if let Some(c) = clusters
            .iter_mut()
            .find(|c| hue_diff(mean_hue(&c.0), p.0) < 32.0)
        {
            c.0.push(p);
            c.1 += p.1;
        } else {
            clusters.push((vec![p], p.1));
        }
    }
    let mut out: Vec<(f32, f32)> = clusters.iter().map(|c| (mean_hue(&c.0), c.1)).collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

fn classify_scheme(ms: &[Member]) -> (Scheme, String) {
    let total_w: f32 = ms.iter().map(|m| m.w).sum::<f32>().max(1e-3);
    let clusters = hue_clusters(ms);
    let chroma_w: f32 = clusters.iter().map(|c| c.1).sum();
    let sig: Vec<(f32, f32)> = clusters
        .iter()
        .copied()
        .filter(|c| c.1 >= 0.12 * total_w || c.1 >= 0.35 * chroma_w.max(1e-3))
        .collect();
    let name_of = |h: f32| -> &'static str {
        // Representative colour of the cluster: average lightness/chroma of its members.
        let (mut l, mut c, mut n) = (0.0, 0.0, 0.0);
        for m in ms {
            if m.color.colorfulness() > 0.3 && hue_diff(m.color.h, h) < 32.0 {
                l += m.color.l * m.w;
                c += m.color.c * m.w;
                n += m.w;
            }
        }
        let (l, c) = if n > 0.0 { (l / n, c / n) } else { (0.65, 0.1) };
        hue_name(Lab::from_lab(l, c * h.to_radians().cos(), c * h.to_radians().sin()))
    };
    let neutral_tone = || {
        let l = ms.iter().map(|m| m.color.l * m.w).sum::<f32>() / total_w;
        if l > 0.75 {
            "Light neutrals"
        } else if l < 0.42 {
            "Dark neutrals"
        } else {
            "Soft neutrals"
        }
    };
    match sig.len() {
        0 => (Scheme::Neutral, neutral_tone().to_string()),
        1 => {
            let name = name_of(sig[0].0);
            if sig[0].1 < 0.4 * total_w {
                (Scheme::NeutralAccent, format!("Neutrals with {} {name} accent", article(name)))
            } else {
                (Scheme::Monochrome, format!("Monochrome {}", plural(name)))
            }
        }
        2 => {
            let (a, b) = (name_of(sig[0].0), name_of(sig[1].0));
            let dh = hue_diff(sig[0].0, sig[1].0);
            let pair = if a == b { plural(a) } else { format!("{a} & {b}") };
            if dh < 60.0 {
                (Scheme::Analogous, format!("Analogous {pair}"))
            } else if dh > 155.0 {
                (Scheme::Complementary, format!("Complementary {pair}"))
            } else if dh > 125.0 {
                (Scheme::SplitComplementary, format!("Contrasting {pair}"))
            } else {
                (Scheme::Mixed, capitalize(&pair))
            }
        }
        3 => {
            let hs = [sig[0].0, sig[1].0, sig[2].0];
            let names: Vec<&str> = hs.iter().map(|&h| name_of(h)).collect();
            let spread = (0..3)
                .flat_map(|i| (0..3).map(move |j| (i, j)))
                .map(|(i, j)| hue_diff(hs[i], hs[j]))
                .fold(0.0f32, f32::max);
            let min_gap = [hue_diff(hs[0], hs[1]), hue_diff(hs[1], hs[2]), hue_diff(hs[0], hs[2])]
                .into_iter()
                .fold(180.0f32, f32::min);
            let list = format!("{}, {} & {}", names[0], names[1], names[2]);
            if spread < 95.0 {
                (Scheme::Analogous, format!("Analogous {list}"))
            } else if min_gap > 90.0 {
                (Scheme::Triadic, format!("Triadic {list}"))
            } else {
                (Scheme::Mixed, capitalize(&list))
            }
        }
        _ => (Scheme::Mixed, "Colourful mix".to_string()),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------- rules

/// Hard rules: combinations that clip or that Sky never shows together.
/// `outfit` holds everything already decided, locks included.
pub fn allowed(ix: &StyleIndex, id: usize, outfit: &Outfit) -> bool {
    let f = &ix.items[id];
    if f.none {
        return true;
    }
    let worn = |slot: OutfitSlot| -> Option<&ItemFeat> {
        outfit[slot_index(slot)]
            .and_then(|i| ix.items.get(i))
            .filter(|g| !g.none)
    };
    match f.slot {
        // Hair accessory and head accessory share the top of the head.
        OutfitSlot::Hat => {
            worn(OutfitSlot::Horn).is_none()
                && !worn(OutfitSlot::Hair).is_some_and(|h| h.headwear_hair)
        }
        OutfitSlot::Horn => worn(OutfitSlot::Hat).is_none(),
        // Hair that is a hat or hood can't take a hair accessory on top.
        OutfitSlot::Hair => !f.headwear_hair || worn(OutfitSlot::Hat).is_none(),
        _ => true,
    }
}

/// Soft rules: allowed, but usually look off.
fn soft_penalty(ix: &StyleIndex, f: &ItemFeat, outfit: &Outfit) -> f32 {
    let worn = |slot: OutfitSlot| -> Option<&ItemFeat> {
        outfit[slot_index(slot)]
            .and_then(|i| ix.items.get(i))
            .filter(|g| !g.none)
    };
    let mut p = 0.0;
    match f.slot {
        // Shoes on full-body outfits mostly vanish into the costume.
        OutfitSlot::Feet if worn(OutfitSlot::Body).is_some_and(|b| b.onesie) => p += 0.3,
        // A full-face elder mask over a themed mask doubles up.
        OutfitSlot::Face if f.covers_face && worn(OutfitSlot::Mask).is_some() => p += 0.15,
        _ => {}
    }
    p
}

// ---------------------------------------------------------------- scoring

fn dye_array(
    ix: &StyleIndex,
    outfit: &Outfit,
    dyes: Option<&HashMap<OutfitSlot, [f32; 3]>>,
) -> [Option<Lab>; SLOT_COUNT] {
    let mut out = [None; SLOT_COUNT];
    if let Some(d) = dyes {
        for slot in OutfitSlot::ALL {
            let si = slot_index(slot);
            let dyeable = outfit[si].and_then(|i| ix.items.get(i)).is_some_and(|f| f.dyeable_primary);
            if dyeable && let Some(rgb) = d.get(&slot) {
                out[si] = Some(Lab::from_rgb(*rgb));
            }
        }
    }
    out
}

/// Score a whole look. `mode` picks the weights; use [`SuggestMode::Mix`] for a neutral rating.
pub fn score_outfit(
    ix: &StyleIndex,
    outfit: &HashMap<OutfitSlot, usize>,
    primary_dyes: Option<&HashMap<OutfitSlot, [f32; 3]>>,
    mode: SuggestMode,
) -> OutfitScore {
    let arr = to_array(outfit);
    let dyes = dye_array(ix, &arr, primary_dyes);
    score_array(ix, &arr, &dyes, mode)
}

fn score_array(
    ix: &StyleIndex,
    outfit: &Outfit,
    dyes: &[Option<Lab>; SLOT_COUNT],
    mode: SuggestMode,
) -> OutfitScore {
    let ms = members(ix, outfit, dyes);
    let total_w: f32 = ms.iter().map(|m| m.w).sum::<f32>().max(1e-3);

    // Harmony.
    let (mut num, mut den) = (0.0f32, 0.0f32);
    let (mut lnum, mut lden) = (0.0f32, 0.0f32);
    for i in 0..ms.len() {
        for j in i + 1..ms.len() {
            let w = ms[i].w * ms[j].w;
            let wa = w * adjacency(ms[i].slot, ms[j].slot);
            num += wa * piece_pair(&ms[i], &ms[j]);
            den += wa;
            lnum += w * link(&ix.items[ms[i].id], &ix.items[ms[j].id]);
            lden += w;
        }
    }
    let mut harmony = if den > 0.0 { num / den } else { 0.8 };
    let clusters = hue_clusters(&ms);
    let busy = clusters.iter().filter(|c| c.1 >= 0.12 * total_w).count();
    if busy > 3 {
        harmony -= 0.07 * (busy - 3) as f32;
    }
    let harmony = harmony.clamp(0.0, 1.0);

    // Coherence: pair links plus how much of the look one set dresses.
    let mut set_w: Vec<(u16, f32, usize)> = Vec::new();
    for m in &ms {
        if let Some(s) = ix.items[m.id].set {
            match set_w.iter_mut().find(|e| e.0 == s) {
                Some(e) => {
                    e.1 += m.w;
                    e.2 += 1;
                }
                None => set_w.push((s, m.w, 1)),
            }
        }
    }
    set_w.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let best_set = set_w.first().copied().filter(|e| e.2 >= 2);
    let share = best_set.map(|e| e.1 / total_w).unwrap_or(0.0);
    let pair_link = if lden > 0.0 { lnum / lden } else { 0.0 };
    let coherence = (0.6 * pair_link + 0.4 * smoothstep(0.15, 0.65, share)).clamp(0.0, 1.0);

    // Balance.
    let n_acc = ms.iter().filter(|m| is_accessory(m.slot)).count() as f32;
    let (lo, hi) = if mode == SuggestMode::Minimal { (0.0, 1.0) } else { (1.0, 3.0) };
    let off = if n_acc < lo { lo - n_acc } else if n_acc > hi { n_acc - hi } else { 0.0 };
    let b_acc = (1.0 - 0.3 * off).max(0.0);
    let body = ms.iter().find(|m| m.slot == OutfitSlot::Body);
    let cape = ms.iter().find(|m| m.slot == OutfitSlot::Wing);
    let b_contrast = match (body, cape) {
        (Some(b), Some(c)) => {
            let d = (b.color.l - c.color.l).abs().max(0.6 * b.color.dist(c.color));
            0.5 + 0.5 * smoothstep(0.03, 0.14, d)
        }
        _ => 0.8,
    };
    let b_quiet = if mode == SuggestMode::Minimal {
        1.0 - 0.7 * ms.iter().map(|m| m.color.colorfulness() * m.w).sum::<f32>() / total_w
    } else {
        1.0
    };
    let balance = (b_acc + b_contrast + b_quiet) / 3.0;

    // Penalties.
    let mut penalty = 0.0;
    for m in &ms {
        let f = &ix.items[m.id];
        if !allowed(ix, m.id, outfit) {
            penalty += 0.12;
        }
        penalty += 0.15 * soft_penalty(ix, f, outfit);
    }

    let (wh, wc, wb) = mode.weights();
    let raw = wh * harmony + wc * coherence + wb * balance - penalty;
    let score = calibrate(raw, mode);

    let (scheme, palette_label) = classify_scheme(&ms);
    let set = best_set.map(|e| (e.0, e.2));
    let reason = reason_line(ix, &ms, mode, scheme, &palette_label, set, body, cape, harmony);
    OutfitScore {
        score,
        breakdown: ScoreBreakdown { harmony, coherence, balance, penalty },
        scheme,
        palette_label,
        set,
        reason,
    }
}

/// Raw weighted scores land in a narrow band; stretch it so a thrown-together look sits
/// around 40–55 and a careful one at 85+. Bounds measured on the real catalog
/// (see `report_suggestions` in tests).
fn calibrate(raw: f32, mode: SuggestMode) -> f32 {
    let (lo, hi) = match mode {
        SuggestMode::MatchingSet => (0.45, 0.92),
        SuggestMode::Minimal => (0.50, 0.95),
        SuggestMode::Harmony | SuggestMode::Mix | SuggestMode::Wild => (0.55, 0.92),
    };
    (100.0 * (raw - lo) / (hi - lo)).clamp(0.0, 100.0)
}

fn slot_noun(slot: OutfitSlot) -> &'static str {
    match slot {
        OutfitSlot::Body => "pants",
        OutfitSlot::Wing => "cape",
        OutfitSlot::Hair => "hair",
        OutfitSlot::Hat => "hair accessory",
        OutfitSlot::Mask => "mask",
        OutfitSlot::Face => "face accessory",
        OutfitSlot::Horn => "head accessory",
        OutfitSlot::Neck => "necklace",
        OutfitSlot::Feet => "shoes",
        OutfitSlot::Prop => "prop",
    }
}

#[allow(clippy::too_many_arguments)]
fn reason_line(
    ix: &StyleIndex,
    ms: &[Member],
    mode: SuggestMode,
    scheme: Scheme,
    palette_label: &str,
    set: Option<(u16, usize)>,
    body: Option<&Member>,
    cape: Option<&Member>,
    harmony: f32,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    // Harmony and minimal looks carry the palette in their title already.
    if matches!(mode, SuggestMode::Mix | SuggestMode::Wild) {
        parts.push(palette_label.to_string());
    }
    if let Some((s, n)) = set
        && (n >= 3 || mode == SuggestMode::MatchingSet)
    {
        let info = &ix.sets[s as usize];
        parts.push(format!("{n} {} pieces", info.short));
    }
    if mode == SuggestMode::MatchingSet {
        parts.push(palette_label.to_string());
    }
    // A spirit's own look: a rare name word shared by pieces of one set.
    let mut spirit: Option<(u32, usize)> = None;
    for m in ms {
        for &t in &ix.items[m.id].tokens {
            let n = ms
                .iter()
                .filter(|o| {
                    ix.items[o.id].tokens.contains(&t) && ix.items[o.id].set == ix.items[m.id].set
                })
                .count();
            if n >= 2 && spirit.is_none_or(|s| n > s.1) {
                spirit = Some((t, n));
            }
        }
    }
    if let Some((t, n)) = spirit
        && parts.len() < 3
    {
        parts.push(format!("{n} matching {} pieces", capitalize(&ix.token_names[t as usize])));
    }
    if parts.len() < 3 {
        let mut best: Option<(Theme, usize)> = None;
        for th in Theme::ALL {
            let n = ms.iter().filter(|m| ix.themes_of(m.id).contains(&th)).count();
            if n >= 3 && best.is_none_or(|b| n > b.1) {
                best = Some((th, n));
            }
        }
        if let Some((th, _)) = best {
            parts.push(format!("{} vibe", th.label()));
        }
    }
    if parts.len() < 3
        && let (Some(b), Some(c)) = (body, cape)
    {
        let dl = (b.color.l - c.color.l).abs();
        if dl > 0.18 && harmony > 0.75 {
            parts.push(if c.color.l > b.color.l {
                "light cape over dark pants".into()
            } else {
                "dark cape over light pants".into()
            });
        } else if dl < 0.05 && hue_diff(b.color.h, c.color.h) < 25.0 {
            parts.push("tonal cape & pants".into());
        }
    }
    if parts.is_empty() {
        parts.push(scheme.explain().to_string());
    }
    parts.dedup();
    parts.join(" · ")
}

// ---------------------------------------------------------------- planning

/// What colour one slot should be under a plan.
#[derive(Clone, Debug, Default)]
struct Role {
    /// Hues that fit; empty: no colour preference for this slot.
    hues: Vec<f32>,
    /// How much a colourful piece on one of `hues` is worth (`1` = fully on plan).
    hue_gain: f32,
    /// How well a neutral piece fits.
    neutral_fit: f32,
}

#[derive(Clone, Debug)]
struct Plan {
    mode: SuggestMode,
    /// Scheme the plan aims for (for variety between suggestions).
    scheme: Option<Scheme>,
    /// Per-slot colour roles: a complementary plan puts the second hue on the cape or the
    /// pants, not everywhere.
    roles: [Role; SLOT_COUNT],
    /// Most chromatic pieces the plan allows (neutral + accent keeps this low).
    max_chromatic: usize,
    /// Colour the user picked ("outfit from colour").
    target: Option<Lab>,
    target_set: Option<u16>,
    /// Utility per unit of colourfulness (negative: prefers quiet pieces).
    chroma_pref: f32,
    /// Chance to leave each slot empty.
    empty_p: [f32; SLOT_COUNT],
    top_k: usize,
    temperature: f32,
}

fn empty_chances(mode: SuggestMode) -> [f32; SLOT_COUNT] {
    let mut p = [0.0f32; SLOT_COUNT];
    let set = |p: &mut [f32; SLOT_COUNT], s: OutfitSlot, v: f32| p[slot_index(s)] = v;
    let table: &[(OutfitSlot, f32)] = match mode {
        SuggestMode::Minimal => &[
            (OutfitSlot::Hat, 0.75),
            (OutfitSlot::Horn, 0.9),
            (OutfitSlot::Face, 0.92),
            (OutfitSlot::Neck, 0.8),
            (OutfitSlot::Prop, 0.85),
            (OutfitSlot::Feet, 0.35),
            (OutfitSlot::Wing, 0.08),
        ],
        SuggestMode::Wild => &[
            (OutfitSlot::Hat, 0.28),
            (OutfitSlot::Horn, 0.4),
            (OutfitSlot::Face, 0.32),
            (OutfitSlot::Neck, 0.18),
            (OutfitSlot::Prop, 0.22),
            (OutfitSlot::Feet, 0.08),
        ],
        _ => &[
            (OutfitSlot::Hat, 0.4),
            (OutfitSlot::Horn, 0.5),
            (OutfitSlot::Face, 0.65),
            (OutfitSlot::Neck, 0.45),
            (OutfitSlot::Prop, 0.5),
            (OutfitSlot::Feet, 0.2),
            (OutfitSlot::Wing, 0.03),
        ],
    };
    for &(s, v) in table {
        set(&mut p, s, v);
    }
    p
}

fn base_plan(mode: SuggestMode) -> Plan {
    Plan {
        mode,
        scheme: None,
        roles: Default::default(),
        max_chromatic: SLOT_COUNT,
        target: None,
        target_set: None,
        chroma_pref: 0.0,
        empty_p: empty_chances(mode),
        top_k: 8,
        temperature: 0.05,
    }
}

/// The colour the look should be built around: the heaviest colourful locked piece,
/// else a random colourful cape or pants from the closet (so base hues follow what exists).
fn pick_base_hue(ix: &StyleIndex, fixed: &[Member], rng: &mut Rng, include_non_closet: bool) -> f32 {
    if let Some(m) = fixed
        .iter()
        .filter(|m| m.color.colorfulness() > 0.5)
        .max_by(|a, b| (a.w * a.color.c).total_cmp(&(b.w * b.color.c)))
    {
        return m.color.h;
    }
    let pool: Vec<f32> = [OutfitSlot::Wing, OutfitSlot::Body]
        .iter()
        .flat_map(|&s| ix.candidates(s, include_non_closet).iter())
        .map(|&id| ix.items[id].color)
        .filter(|c| c.colorfulness() > 0.6)
        .map(|c| c.h)
        .collect();
    if pool.is_empty() {
        rng.f32() * 360.0
    } else {
        pool[rng.below(pool.len())]
    }
}

const HARMONY_SCHEMES: [Scheme; 6] = [
    Scheme::Analogous,
    Scheme::Monochrome,
    Scheme::Complementary,
    Scheme::SplitComplementary,
    Scheme::Triadic,
    Scheme::NeutralAccent,
];

fn hues_at(base: f32, offsets: &[f32]) -> Vec<f32> {
    offsets.iter().map(|o| (base + o).rem_euclid(360.0)).collect()
}

fn role(hues: Vec<f32>, hue_gain: f32, neutral_fit: f32) -> Role {
    Role { hues, hue_gain, neutral_fit }
}

/// A colour-scheme plan around `base`. Contrast schemes hand the second (and third) hue to
/// specific slots so the look really has two or three colours.
fn harmony_plan(base: f32, scheme: Scheme, rng: &mut Rng, mode: SuggestMode) -> Plan {
    use OutfitSlot::*;
    let mut plan = base_plan(mode);
    plan.scheme = Some(scheme);
    let all = |plan: &mut Plan, r: Role| {
        for s in OutfitSlot::ALL {
            plan.roles[slot_index(s)] = r.clone();
        }
    };
    match scheme {
        Scheme::Monochrome => all(&mut plan, role(vec![base], 1.0, 0.8)),
        Scheme::Complementary | Scheme::SplitComplementary | Scheme::Triadic => {
            let main = role(vec![base], 1.0, 0.75);
            let second: Vec<f32> = match scheme {
                Scheme::Complementary => hues_at(base, &[180.0]),
                Scheme::SplitComplementary => hues_at(base, &[150.0, 210.0]),
                _ => hues_at(base, &[120.0]),
            };
            all(&mut plan, main);
            // The contrast colour goes on the cape or the pants, and on some accessories.
            let big = if rng.chance(0.5) { Wing } else { Body };
            plan.roles[slot_index(big)] = role(second.clone(), 1.0, 0.55);
            let third = if scheme == Scheme::Triadic { hues_at(base, &[240.0]) } else { second.clone() };
            for s in [Hat, Horn, Neck, Prop, Feet, Face] {
                if rng.chance(0.4) {
                    plan.roles[slot_index(s)] = role(third.clone(), 1.0, 0.7);
                }
            }
        }
        Scheme::NeutralAccent => {
            // Neutral big pieces, one colour on the small ones (or on the cape).
            all(&mut plan, role(vec![base], 0.35, 1.0));
            let accents: &[OutfitSlot] = if rng.chance(0.3) { &[Wing, Hat, Neck] } else { &[Hat, Horn, Neck, Prop, Mask, Feet] };
            for &s in accents {
                plan.roles[slot_index(s)] = role(vec![base], 1.0, 0.75);
            }
            plan.max_chromatic = 3;
        }
        _ => all(&mut plan, role(hues_at(base, &[-28.0, 0.0, 28.0]), 1.0, 0.72)),
    }
    plan
}

fn minimal_plan(base: f32, rng: &mut Rng) -> Plan {
    let mut plan = base_plan(SuggestMode::Minimal);
    let r = if rng.chance(0.5) { role(vec![base], 0.6, 1.0) } else { role(Vec::new(), 0.0, 1.0) };
    for s in OutfitSlot::ALL {
        plan.roles[slot_index(s)] = r.clone();
    }
    plan.scheme = Some(Scheme::Neutral);
    plan.max_chromatic = 1;
    plan.chroma_pref = -0.35;
    plan
}

/// Sets that can dress most of a kid, weighted so big seasons come up more but small
/// events still appear.
fn pick_set(ix: &StyleIndex, used: &[u16], rng: &mut Rng) -> Option<u16> {
    let weights: Vec<f32> = ix
        .sets
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let cov = s.coverage();
            let core = [OutfitSlot::Body, OutfitSlot::Wing, OutfitSlot::Hair]
                .iter()
                .filter(|&&sl| s.slot_counts[slot_index(sl)] > 0)
                .count();
            if used.contains(&(i as u16)) || cov < 1.4 || core < 2 {
                0.0
            } else {
                cov * cov
            }
        })
        .collect();
    if weights.iter().all(|w| *w <= 0.0) {
        return None;
    }
    Some(rng.weighted(&weights) as u16)
}

fn set_plan(target: Option<u16>) -> Plan {
    let mut plan = base_plan(SuggestMode::MatchingSet);
    plan.target_set = target;
    plan
}

// ---------------------------------------------------------------- construction

fn scheme_fit(plan: &Plan, slot: OutfitSlot, c: Lab) -> Option<f32> {
    let near_target = plan
        .target
        .map(|t| 1.0 - smoothstep(0.03, 0.22, c.dist(t)));
    let r = &plan.roles[slot_index(slot)];
    if r.hues.is_empty() {
        return near_target;
    }
    let k = c.colorfulness();
    let hue = r
        .hues
        .iter()
        .map(|&h| {
            let d = hue_diff(c.h, h) / 22.0;
            (-0.5 * d * d).exp()
        })
        .fold(0.0f32, f32::max);
    let fit = k * hue * r.hue_gain + (1.0 - k) * r.neutral_fit;
    Some(match near_target {
        Some(t) => fit.max(t),
        None => fit,
    })
}

/// How much the build likes `id` in `slot`, given the pieces already chosen.
fn utility(ix: &StyleIndex, plan: &Plan, id: usize, chosen: &[Member], outfit: &Outfit) -> f32 {
    let f = &ix.items[id];
    let me = Member { slot: f.slot, id, color: f.color, accent: f.accent, w: slot_weight(f.slot) };
    let (mut pn, mut pd, mut ln, mut ld) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut chromatic = 0usize;
    for m in chosen {
        let w = m.w * adjacency(m.slot, f.slot);
        pn += w * pair_harmony(me.color, m.color);
        pd += w;
        ln += m.w * link(f, &ix.items[m.id]);
        ld += m.w;
        if m.color.colorfulness() > 0.5 {
            chromatic += 1;
        }
    }
    let pair = if pd > 0.0 { Some(pn / pd) } else { None };
    let coh = if ld > 0.0 { ln / ld } else { 0.0 };
    let col = match (pair, scheme_fit(plan, f.slot, me.color)) {
        (Some(p), Some(s)) => 0.35 * p + 0.65 * s,
        (Some(p), None) => p,
        (None, Some(s)) => s,
        (None, None) => 0.75,
    };
    let mut u = match plan.mode {
        SuggestMode::MatchingSet => {
            let set_term = match plan.target_set {
                Some(t) if f.set == Some(t) => {
                    let shares = chosen.iter().any(|m| {
                        let g = &ix.items[m.id];
                        g.set == Some(t) && g.tokens.iter().any(|x| f.tokens.contains(x))
                    });
                    1.0 + if shares { 0.25 } else { 0.0 }
                }
                Some(t) => {
                    let fam = ix.sets[t as usize].family;
                    if fam.is_some() && f.family == fam { 0.45 } else { 0.0 }
                }
                None => 0.0,
            };
            0.6 * col + 0.9 * set_term + 0.2 * coh
        }
        _ => col + 0.25 * coh,
    };
    u += plan.chroma_pref * me.color.colorfulness();
    if f.bulky {
        u -= 0.3;
    }
    if chromatic >= plan.max_chromatic && me.color.colorfulness() > 0.5 {
        u -= 0.35;
    }
    u - soft_penalty(ix, f, outfit)
}

/// Picks one id from the best `top_k` by softmax over utility.
fn sample_top(rng: &mut Rng, scored: &mut Vec<(usize, f32)>, top_k: usize, temperature: f32) -> Option<usize> {
    if scored.is_empty() {
        return None;
    }
    let k = top_k.min(scored.len());
    if k < scored.len() {
        scored.select_nth_unstable_by(k - 1, |a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        scored.truncate(k);
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let best = scored[0].1;
    let weights: Vec<f32> = scored
        .iter()
        .map(|s| ((s.1 - best) / temperature.max(1e-3)).exp())
        .collect();
    Some(scored[rng.weighted(&weights)].0)
}

struct Fixed {
    outfit: Outfit,
    dyes: [Option<Lab>; SLOT_COUNT],
    locked: [bool; SLOT_COUNT],
}

fn fixed_from(ix: &StyleIndex, req: &SuggestRequest) -> Fixed {
    let mut outfit = [None; SLOT_COUNT];
    let mut locked = [false; SLOT_COUNT];
    for slot in OutfitSlot::ALL {
        if req.locked.contains(&slot)
            && let Some(&id) = req.equipped.get(&slot)
            && id < ix.items.len()
        {
            outfit[slot_index(slot)] = Some(id);
            locked[slot_index(slot)] = true;
        }
    }
    let dyes = dye_array(ix, &outfit, req.primary_dyes);
    Fixed { outfit, dyes, locked }
}

fn build(ix: &StyleIndex, plan: &Plan, fixed: &Fixed, include_non_closet: bool, rng: &mut Rng) -> Outfit {
    let mut outfit = fixed.outfit;
    let mut chosen = members(ix, &outfit, &fixed.dyes);
    // The cape is Sky's centrepiece: sometimes start from it instead of the pants.
    let mut order = FILL_ORDER;
    if rng.chance(0.4) {
        order.swap(0, 1);
    }
    let mut scored: Vec<(usize, f32)> = Vec::with_capacity(256);
    for slot in order {
        let si = slot_index(slot);
        if outfit[si].is_some() {
            continue;
        }
        let mut empty_p = plan.empty_p[si];
        if slot == OutfitSlot::Feet
            && outfit[slot_index(OutfitSlot::Body)].is_some_and(|b| ix.items[b].onesie)
        {
            empty_p = empty_p.max(0.8);
        }
        if let Some(t) = plan.target_set
            && ix.sets[t as usize].slot_counts[si] > 0
        {
            empty_p *= 0.4;
        }
        let none = ix.none_for(slot);
        if none.is_some() && rng.chance(empty_p) {
            outfit[si] = none;
            continue;
        }
        scored.clear();
        let cands = ix.candidates(slot, include_non_closet);
        if plan.mode == SuggestMode::Wild {
            let ok: Vec<usize> = cands.iter().copied().filter(|&id| allowed(ix, id, &outfit)).collect();
            if !ok.is_empty() {
                scored.push((ok[rng.below(ok.len())], 0.0));
            }
        } else {
            for &id in cands {
                if allowed(ix, id, &outfit) {
                    scored.push((id, utility(ix, plan, id, &chosen, &outfit)));
                }
            }
        }
        match sample_top(rng, &mut scored, plan.top_k, plan.temperature) {
            Some(id) => {
                outfit[si] = Some(id);
                let f = &ix.items[id];
                chosen.push(Member { slot, id, color: f.color, accent: f.accent, w: slot_weight(slot) });
            }
            None => outfit[si] = none,
        }
    }
    outfit
}

/// Dyes that pull a piece into the plan. Only kept when they clearly help.
fn choose_dyes(
    ix: &StyleIndex,
    plan: &Plan,
    outfit: &Outfit,
    fixed: &Fixed,
    rng: &mut Rng,
) -> [Option<usize>; SLOT_COUNT] {
    let mut picks = [None; SLOT_COUNT];
    if ix.dyes.is_empty() {
        return picks;
    }
    let dyes = fixed.dyes;
    let ms = members(ix, outfit, &dyes);
    if plan.mode == SuggestMode::Wild {
        for slot in [OutfitSlot::Wing, OutfitSlot::Body] {
            let si = slot_index(slot);
            let dyeable = outfit[si].is_some_and(|id| ix.items[id].dyeable_primary);
            if dyeable && !fixed.locked[si] && rng.chance(0.35) {
                picks[si] = Some(rng.below(ix.dyes.len()));
            }
        }
        return picks;
    }
    let fit_of = |m: &Member, c: Lab| -> f32 {
        let (mut n, mut d) = (0.0, 0.0);
        for o in &ms {
            if o.slot == m.slot {
                continue;
            }
            let w = o.w * adjacency(o.slot, m.slot);
            n += w * pair_harmony(c, o.color);
            d += w;
        }
        let pair = if d > 0.0 { n / d } else { 0.75 };
        let s = scheme_fit(plan, m.slot, c).unwrap_or(pair);
        0.5 * pair + 0.5 * s + plan.chroma_pref * c.colorfulness()
    };
    let mut applied = 0;
    for slot in [OutfitSlot::Wing, OutfitSlot::Body, OutfitSlot::Hair] {
        let si = slot_index(slot);
        let Some(m) = ms.iter().find(|m| m.slot == slot) else { continue };
        if fixed.locked[si] || !ix.items[m.id].dyeable_primary || applied >= 2 {
            continue;
        }
        let now = fit_of(m, m.color);
        let mut ranked: Vec<(usize, f32)> = ix
            .dyes
            .iter()
            .enumerate()
            .map(|(i, d)| (i, fit_of(m, m.color.mix(d.lab, DYE_COVER))))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let best = ranked[0].1;
        if best - now < 0.06 {
            continue;
        }
        let close: Vec<usize> = ranked
            .iter()
            .take_while(|r| best - r.1 < 0.02)
            .take(3)
            .map(|r| r.0)
            .collect();
        picks[si] = Some(close[rng.below(close.len())]);
        applied += 1;
    }
    picks
}

fn to_array(map: &HashMap<OutfitSlot, usize>) -> Outfit {
    let mut a = [None; SLOT_COUNT];
    for slot in OutfitSlot::ALL {
        a[slot_index(slot)] = map.get(&slot).copied();
    }
    a
}

fn to_map(a: &Outfit) -> HashMap<OutfitSlot, usize> {
    OutfitSlot::ALL
        .iter()
        .filter_map(|&s| a[slot_index(s)].map(|id| (s, id)))
        .collect()
}

/// Overlap of two looks in `[0, 1]`, weighted by what you see.
fn similarity(ix: &StyleIndex, a: &Outfit, b: &Outfit) -> f32 {
    let (mut same, mut total) = (0.0f32, 0.0f32);
    for slot in OutfitSlot::ALL {
        let si = slot_index(slot);
        let w = slot_weight(slot);
        let real = |x: Option<usize>| x.filter(|&id| !ix.items[id].none);
        match (real(a[si]), real(b[si])) {
            (None, None) => {}
            (Some(x), Some(y)) => {
                total += w;
                let (fx, fy) = (&ix.items[x], &ix.items[y]);
                if x == y {
                    same += w;
                } else if fx.variant == fy.variant {
                    same += 0.6 * w;
                } else if fx.set.is_some() && fx.set == fy.set {
                    same += 0.35 * w;
                } else if fx.color.dist(fy.color) < 0.04 {
                    same += 0.2 * w;
                }
            }
            _ => total += w,
        }
    }
    if total > 0.0 { same / total } else { 1.0 }
}

struct Candidate {
    outfit: Outfit,
    dyes: [Option<usize>; SLOT_COUNT],
    plan: Plan,
    score: OutfitScore,
}

/// Locked dyes with the picked ones on top.
fn merged_dyes(ix: &StyleIndex, fixed: &Fixed, picks: &[Option<usize>; SLOT_COUNT]) -> [Option<Lab>; SLOT_COUNT] {
    let mut out = fixed.dyes;
    for (slot, pick) in out.iter_mut().zip(picks) {
        if let Some(k) = pick {
            *slot = Some(ix.dyes[*k].lab);
        }
    }
    out
}

fn make_candidate(ix: &StyleIndex, plan: Plan, fixed: &Fixed, req: &SuggestRequest, rng: &mut Rng) -> Candidate {
    let outfit = build(ix, &plan, fixed, req.include_non_closet, rng);
    let dyes = choose_dyes(ix, &plan, &outfit, fixed, rng);
    let score = score_array(ix, &outfit, &merged_dyes(ix, fixed, &dyes), plan.mode);
    Candidate { outfit, dyes, plan, score }
}

#[allow(clippy::too_many_arguments)]
fn plan_for(
    ix: &StyleIndex,
    mode: SuggestMode,
    scheme: Option<Scheme>,
    fixed_members: &[Member],
    fixed_sets: &[u16],
    used_sets: &mut Vec<u16>,
    req: &SuggestRequest,
    rng: &mut Rng,
) -> Plan {
    match mode {
        SuggestMode::MatchingSet => {
            let target = fixed_sets
                .iter()
                .copied()
                .find(|s| !used_sets.contains(s))
                .or_else(|| fixed_sets.first().copied().filter(|_| rng.chance(0.5)))
                .or_else(|| pick_set(ix, used_sets, rng));
            if let Some(t) = target {
                used_sets.push(t);
            }
            set_plan(target)
        }
        SuggestMode::Minimal => {
            let base = pick_base_hue(ix, fixed_members, rng, req.include_non_closet);
            minimal_plan(base, rng)
        }
        SuggestMode::Wild => base_plan(SuggestMode::Wild),
        SuggestMode::Harmony | SuggestMode::Mix => {
            let base = pick_base_hue(ix, fixed_members, rng, req.include_non_closet);
            let scheme = scheme.unwrap_or_else(|| {
                HARMONY_SCHEMES[rng.weighted(&[0.26, 0.14, 0.22, 0.12, 0.08, 0.18])]
            });
            harmony_plan(base, scheme, rng, SuggestMode::Harmony)
        }
    }
}

fn finish(ix: &StyleIndex, c: &Candidate, fixed: &Fixed) -> OutfitSuggestion {
    let ms = members(ix, &c.outfit, &merged_dyes(ix, fixed, &c.dyes));
    let mut pal: Vec<&Member> = ms.iter().collect();
    pal.sort_by(|a, b| b.w.total_cmp(&a.w));
    let palette = pal.iter().take(5).map(|m| m.color.to_rgb()).collect();
    let title = match c.plan.mode {
        SuggestMode::MatchingSet => match c.score.set.or(c.plan.target_set.map(|t| (t, 0))) {
            Some((s, _)) => format!("{} set", ix.sets[s as usize].label),
            None => c.score.palette_label.clone(),
        },
        SuggestMode::Minimal => format!("Minimal · {}", c.score.palette_label.to_lowercase()),
        SuggestMode::Wild => "Wild card".to_string(),
        _ => c.score.palette_label.clone(),
    };
    let dyes = OutfitSlot::ALL
        .iter()
        .filter_map(|&s| {
            c.dyes[slot_index(s)].map(|k| DyePick {
                slot: s,
                rgb: ix.dyes[k].rgb,
                name: ix.dyes[k].name.clone(),
            })
        })
        .collect::<Vec<_>>();
    let mut subtitle = c.score.reason.clone();
    if let Some(d) = dyes.first() {
        subtitle = format!("{subtitle} · {} dye on {}", d.name, slot_noun(d.slot));
    }
    OutfitSuggestion {
        title,
        subtitle,
        score: c.score.score,
        mode: c.plan.mode,
        breakdown: c.score.breakdown,
        slots: to_map(&c.outfit),
        dyes,
        palette,
    }
}

/// Picks `want` looks from `pool` by maximal marginal relevance.
fn mmr_pick(ix: &StyleIndex, pool: &mut Vec<Candidate>, picked: &mut Vec<Candidate>, want: usize) {
    const LAMBDA: f32 = 0.45;
    for _ in 0..want {
        let mut best: Option<(usize, f32)> = None;
        for (i, c) in pool.iter().enumerate() {
            let sim = picked
                .iter()
                .map(|p| {
                    let mut s = similarity(ix, &c.outfit, &p.outfit);
                    if c.plan.target_set.is_some() && c.plan.target_set == p.plan.target_set {
                        s = s.max(0.5);
                    }
                    // Same kind of colour story reads as "more of the same".
                    if c.score.scheme == p.score.scheme {
                        s += 0.15;
                    }
                    s
                })
                .fold(0.0f32, f32::max);
            if sim > 0.9 {
                continue;
            }
            let v = c.score.score / 100.0 - LAMBDA * sim;
            if best.is_none_or(|b| v > b.1) {
                best = Some((i, v));
            }
        }
        match best {
            Some((i, _)) => picked.push(pool.swap_remove(i)),
            None => break,
        }
    }
}

/// Full looks for the Style panel. Deterministic for a given request.
pub fn suggest_outfits(ix: &StyleIndex, req: &SuggestRequest) -> Vec<OutfitSuggestion> {
    let fixed = fixed_from(ix, req);
    let fixed_members = members(ix, &fixed.outfit, &fixed.dyes);
    let mut fixed_sets: Vec<u16> = fixed_members.iter().filter_map(|m| ix.items[m.id].set).collect();
    fixed_sets.dedup();
    let quotas: Vec<(SuggestMode, usize)> = match req.mode {
        SuggestMode::Mix => {
            let n = req.count;
            let set = (n / 3).max(1);
            let minimal = usize::from(n >= 4);
            vec![
                (SuggestMode::Harmony, n.saturating_sub(set + minimal)),
                (SuggestMode::MatchingSet, set.min(n)),
                (SuggestMode::Minimal, minimal),
            ]
        }
        m => vec![(m, req.count)],
    };
    let mut rng = Rng::new(req.seed);
    let mut used_sets: Vec<u16> = Vec::new();
    let mut picked: Vec<Candidate> = Vec::new();
    for (mode, want) in quotas {
        if want == 0 {
            continue;
        }
        let tries = want * 3 + 1;
        let scheme_offset = rng.below(HARMONY_SCHEMES.len());
        let mut pool = Vec::with_capacity(tries);
        for k in 0..tries {
            let mut crng = Rng::new(derive_seed(rng.next_u64(), k as u64));
            // Cycle the colour schemes so one request shows several kinds of harmony.
            let scheme = HARMONY_SCHEMES[(scheme_offset + k) % HARMONY_SCHEMES.len()];
            let plan = plan_for(ix, mode, Some(scheme), &fixed_members, &fixed_sets, &mut used_sets, req, &mut crng);
            pool.push(make_candidate(ix, plan, &fixed, req, &mut crng));
        }
        mmr_pick(ix, &mut pool, &mut picked, want);
    }
    picked.sort_by(|a, b| b.score.score.total_cmp(&a.score.score));
    picked.iter().map(|c| finish(ix, c, &fixed)).collect()
}

/// One look for the dice button: a random mode (or the chosen one), best of a few builds.
pub fn random_outfit(ix: &StyleIndex, req: &SuggestRequest) -> OutfitSuggestion {
    let fixed = fixed_from(ix, req);
    let fixed_members = members(ix, &fixed.outfit, &fixed.dyes);
    let mut fixed_sets: Vec<u16> = fixed_members.iter().filter_map(|m| ix.items[m.id].set).collect();
    fixed_sets.dedup();
    let mut rng = Rng::new(derive_seed(req.seed, 0x7261_6E64));
    let mode = match req.mode {
        SuggestMode::Mix => [
            SuggestMode::Harmony,
            SuggestMode::MatchingSet,
            SuggestMode::Minimal,
            SuggestMode::Wild,
        ][rng.weighted(&[0.45, 0.35, 0.1, 0.1])],
        m => m,
    };
    let mut used = Vec::new();
    let tries = if mode == SuggestMode::Wild { 1 } else { 2 };
    let mut best: Option<Candidate> = None;
    for k in 0..tries {
        let mut crng = Rng::new(derive_seed(rng.next_u64(), k));
        let mut plan = plan_for(ix, mode, None, &fixed_members, &fixed_sets, &mut used, req, &mut crng);
        // The dice should surprise: wider pool, flatter odds.
        plan.top_k = 16;
        plan.temperature = 0.08;
        let c = make_candidate(ix, plan, &fixed, req, &mut crng);
        if best.as_ref().is_none_or(|b| c.score.score > b.score.score) {
            best = Some(c);
        }
    }
    finish(ix, best.as_ref().expect("at least one try"), &fixed)
}

/// Outfit built around a picked colour: pieces near it and in an analogous / tonal scheme.
pub fn outfit_for_color(ix: &StyleIndex, req: &SuggestRequest, rgb: [f32; 3]) -> OutfitSuggestion {
    let fixed = fixed_from(ix, req);
    let mut rng = Rng::new(derive_seed(req.seed, 0x636F_6C6F));
    let target = Lab::from_rgb(rgb);
    let mut best: Option<Candidate> = None;
    for k in 0..3u64 {
        let mut crng = Rng::new(derive_seed(rng.next_u64(), k));
        let mut plan = base_plan(SuggestMode::Harmony);
        plan.target = Some(target);
        let r = if target.colorfulness() > 0.3 {
            role(hues_at(target.h, &[-20.0, 0.0, 20.0]), 1.0, 0.6)
        } else {
            plan.chroma_pref = -0.3;
            role(Vec::new(), 0.0, 0.9)
        };
        for s in OutfitSlot::ALL {
            plan.roles[slot_index(s)] = r.clone();
        }
        plan.top_k = 10;
        let mut c = make_candidate(ix, plan, &fixed, req, &mut crng);
        // Dyes for the big pieces: the nearest dye to the picked colour.
        if let Some(near) = nearest_dye(ix, target) {
            for slot in [OutfitSlot::Body, OutfitSlot::Wing] {
                let si = slot_index(slot);
                if !fixed.locked[si] && c.outfit[si].is_some_and(|id| ix.items[id].dyeable_primary) {
                    c.dyes[si] = Some(near);
                }
            }
        }
        if best.as_ref().is_none_or(|b| c.score.score > b.score.score) {
            best = Some(c);
        }
    }
    let mut s = finish(ix, best.as_ref().expect("three tries"), &fixed);
    s.title = format!("Colour match · {}", hue_name(target));
    s
}

fn nearest_dye(ix: &StyleIndex, target: Lab) -> Option<usize> {
    ix.dyes
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.lab.dist(target).total_cmp(&b.1.lab.dist(target)))
        .map(|(i, _)| i)
}

/// The dyes nearest to a colour, nearest first.
pub fn dyes_near(ix: &StyleIndex, rgb: [f32; 3], limit: usize) -> Vec<[f32; 3]> {
    let t = Lab::from_rgb(rgb);
    let mut v: Vec<(f32, [f32; 3])> = ix.dyes.iter().map(|d| (d.lab.dist(t), d.rgb)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().take(limit).map(|x| x.1).collect()
}

/// Best pieces for one slot around the rest of the current look, varied (no five shades of
/// one cape), each with the reason it fits.
pub fn recommend_slot(
    ix: &StyleIndex,
    slot: OutfitSlot,
    equipped: &HashMap<OutfitSlot, usize>,
    primary_dyes: Option<&HashMap<OutfitSlot, [f32; 3]>>,
    include_non_closet: bool,
    limit: usize,
) -> Vec<SlotRecommendation> {
    let mut outfit = to_array(equipped);
    let si = slot_index(slot);
    let current = outfit[si];
    outfit[si] = None;
    let dyes = dye_array(ix, &outfit, primary_dyes);
    let others = members(ix, &outfit, &dyes);
    // An all-neutral look wants one piece of colour more than another grey.
    let others_w: f32 = others.iter().map(|m| m.w).sum::<f32>().max(1e-3);
    let others_chroma = others.iter().map(|m| m.w * m.color.colorfulness()).sum::<f32>() / others_w;
    let pop = 0.08 * (1.0 - smoothstep(0.15, 0.4, others_chroma));
    let mut scored: Vec<(usize, f32)> = ix
        .candidates(slot, include_non_closet)
        .iter()
        .copied()
        .filter(|&id| Some(id) != current && allowed(ix, id, &outfit))
        .map(|id| {
            let f = &ix.items[id];
            let me = Member { slot, id, color: f.color, accent: f.accent, w: slot_weight(slot) };
            let (mut pn, mut pd, mut ln, mut ld) = (0.0, 0.0, 0.0, 0.0);
            for m in &others {
                let w = m.w * adjacency(m.slot, slot);
                pn += w * piece_pair(&me, m);
                pd += w;
                ln += m.w * link(f, &ix.items[m.id]);
                ld += m.w;
            }
            let pair = if pd > 0.0 { pn / pd } else { 0.75 };
            let coh = if ld > 0.0 { ln / ld } else { 0.0 };
            let bulky = if f.bulky { 0.1 } else { 0.0 };
            let u = 0.75 * pair + 0.25 * coh + pop * f.color.colorfulness();
            (id, u - bulky - soft_penalty(ix, f, &outfit))
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.truncate(60);

    // Diversify: penalise same-garment colour variants and near-identical colours.
    let mut out: Vec<(usize, f32)> = Vec::new();
    while out.len() < limit && !scored.is_empty() {
        let (bi, _) = scored
            .iter()
            .enumerate()
            .map(|(i, &(id, s))| {
                let f = &ix.items[id];
                let sim = out
                    .iter()
                    .map(|&(o, _)| {
                        let g = &ix.items[o];
                        let v = if f.variant == g.variant { 0.6 } else { 0.0 };
                        v + 0.4 * (1.0 - smoothstep(0.02, 0.1, f.color.dist(g.color)))
                    })
                    .fold(0.0f32, f32::max);
                (i, s - 0.25 * sim)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .expect("non-empty");
        out.push(scored.remove(bi));
    }
    out.into_iter()
        .map(|(id, s)| SlotRecommendation {
            item_id: id,
            score: (100.0 * (s - 0.45) / 0.5).clamp(0.0, 100.0),
            reason: slot_reason(ix, id, &others),
        })
        .collect()
}

fn slot_reason(ix: &StyleIndex, id: usize, others: &[Member]) -> String {
    let f = &ix.items[id];
    // Same set beats colour talk.
    if let Some(m) = others
        .iter()
        .filter(|m| link(f, &ix.items[m.id]) >= 0.75)
        .max_by(|a, b| a.w.total_cmp(&b.w))
        && let Some(s) = f.set
    {
        return format!("Same {} set as your {}", ix.sets[s as usize].short, slot_noun(m.slot));
    }
    let partner = others
        .iter()
        .filter(|m| m.color.colorfulness() > 0.4)
        .max_by(|a, b| (a.w * adjacency(a.slot, f.slot)).total_cmp(&(b.w * adjacency(b.slot, f.slot))))
        .or_else(|| others.iter().max_by(|a, b| a.w.total_cmp(&b.w)));
    let Some(p) = partner else {
        return format!("{} piece", capitalize(hue_name(f.color)));
    };
    let pn = hue_name(p.color);
    let noun = slot_noun(p.slot);
    if f.color.colorfulness() < 0.4 {
        if p.color.colorfulness() > 0.4 {
            return format!("Quiet {} lets your {pn} {noun} lead", hue_name(f.color));
        }
        let dl = f.color.l - p.color.l;
        return if dl.abs() > 0.25 {
            let tone = if dl > 0.0 { "Light" } else { "Dark" };
            format!("{tone} {} contrasts with your {pn} {noun}", hue_name(f.color))
        } else {
            format!("Tonal {} with your {pn} {noun}", hue_name(f.color))
        };
    }
    if p.color.colorfulness() < 0.4 {
        return format!("{} pop against your {pn} {noun}", capitalize(hue_name(f.color)));
    }
    let dh = hue_diff(f.color.h, p.color.h);
    let mine = hue_name(f.color);
    if dh < 35.0 {
        format!("{} echoes your {pn} {noun}", capitalize(mine))
    } else if dh > 150.0 {
        format!("{} complements your {pn} {noun}", capitalize(mine))
    } else if (105.0..=135.0).contains(&dh) {
        format!("{} triad with your {pn} {noun}", capitalize(mine))
    } else {
        format!("{} with your {pn} {noun}", capitalize(mine))
    }
}

/// Dyes that suit one piece in the current look, varied, best first.
pub fn dyes_for_piece(
    ix: &StyleIndex,
    item_id: usize,
    equipped: &HashMap<OutfitSlot, usize>,
    limit: usize,
) -> Vec<usize> {
    let Some(f) = ix.items.get(item_id) else { return Vec::new() };
    let mut outfit = to_array(equipped);
    outfit[slot_index(f.slot)] = None;
    let others = members(ix, &outfit, &[None; SLOT_COUNT]);
    if others.is_empty() {
        return (0..ix.dyes.len().min(limit)).collect();
    }
    let mut ranked: Vec<(usize, f32)> = ix
        .dyes
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let c = f.color.mix(d.lab, DYE_COVER);
            let (mut n, mut den) = (0.0, 0.0);
            for m in &others {
                let w = m.w * adjacency(m.slot, f.slot);
                n += w * pair_harmony(c, m.color);
                den += w;
            }
            (i, n / den)
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut out: Vec<usize> = Vec::new();
    for (i, _) in ranked {
        if out.len() >= limit {
            break;
        }
        if out.iter().all(|&o| ix.dyes[o].lab.dist(ix.dyes[i].lab) > 0.06) {
            out.push(i);
        }
    }
    out
}

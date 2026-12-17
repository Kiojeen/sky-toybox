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

mod build;
mod piece;
mod plan;
mod score;

use super::color::{Lab, article, hue_diff, hue_name, mean_hue, pair_harmony, plural, smoothstep};
use super::index::{
    ItemFeat, SLOT_COUNT, StyleIndex, Theme, is_accessory, slot_index, slot_weight,
};
use data::kid::catalog::OutfitSlot;
use std::collections::{HashMap, HashSet};
use build::{Candidate, finish, fixed_from, make_candidate, mmr_pick, plan_for, to_array};
pub use piece::{dyes_for_piece, dyes_near, recommend_slot};
use piece::nearest_dye;
use plan::{HARMONY_SCHEMES, Plan, base_plan, harmony_plan, hues_at, minimal_plan, pick_base_hue, pick_set, role, set_plan};
pub use score::{allowed, score_outfit};
use score::{DYE_COVER, Member, adjacency, capitalize, dye_array, link, members, piece_pair, score_array, slot_noun, soft_penalty};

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
        ][rng.weighted(&[0.3, 0.25, 0.05, 0.4])],
        m => m,
};
    let mut used = Vec::new();
    // One build, not the best of several: choosing by score would make every roll alike.
    let tries = 1;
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

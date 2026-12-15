//! What a look is built towards: a colour scheme around a base hue, or a set.

use super::*;

/// What colour one slot should be under a plan.
#[derive(Clone, Debug, Default)]
pub(super) struct Role {
    /// Hues that fit; empty: no colour preference for this slot.
    pub(super) hues: Vec<f32>,
    /// How much a colourful piece on one of `hues` is worth (`1` = fully on plan).
    pub(super) hue_gain: f32,
    /// How well a neutral piece fits.
    pub(super) neutral_fit: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub(super) mode: SuggestMode,
    /// Scheme the plan aims for (for variety between suggestions).
    scheme: Option<Scheme>,
    /// Per-slot colour roles: a complementary plan puts the second hue on the cape or the
    /// pants, not everywhere.
    pub(super) roles: [Role; SLOT_COUNT],
    /// Most chromatic pieces the plan allows (neutral + accent keeps this low).
    pub(super) max_chromatic: usize,
    /// Colour the user picked ("outfit from colour").
    pub(super) target: Option<Lab>,
    pub(super) target_set: Option<u16>,
    /// Utility per unit of colourfulness (negative: prefers quiet pieces).
    pub(super) chroma_pref: f32,
    /// Chance to leave each slot empty.
    pub(super) empty_p: [f32; SLOT_COUNT],
    pub(super) top_k: usize,
    pub(super) temperature: f32,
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

pub(super) fn base_plan(mode: SuggestMode) -> Plan {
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
pub(super) fn pick_base_hue(ix: &StyleIndex, fixed: &[Member], rng: &mut Rng, include_non_closet: bool) -> f32 {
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

pub(super) const HARMONY_SCHEMES: [Scheme; 6] = [
    Scheme::Analogous,
    Scheme::Monochrome,
    Scheme::Complementary,
    Scheme::SplitComplementary,
    Scheme::Triadic,
    Scheme::NeutralAccent,
];

pub(super) fn hues_at(base: f32, offsets: &[f32]) -> Vec<f32> {
    offsets.iter().map(|o| (base + o).rem_euclid(360.0)).collect()
}

pub(super) fn role(hues: Vec<f32>, hue_gain: f32, neutral_fit: f32) -> Role {
    Role { hues, hue_gain, neutral_fit }
}

/// A colour-scheme plan around `base`. Contrast schemes hand the second (and third) hue to
/// specific slots so the look really has two or three colours.
pub(super) fn harmony_plan(base: f32, scheme: Scheme, rng: &mut Rng, mode: SuggestMode) -> Plan {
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

pub(super) fn minimal_plan(base: f32, rng: &mut Rng) -> Plan {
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
pub(super) fn pick_set(ix: &StyleIndex, used: &[u16], rng: &mut Rng) -> Option<u16> {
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

pub(super) fn set_plan(target: Option<u16>) -> Plan {
    let mut plan = base_plan(SuggestMode::MatchingSet);
    plan.target_set = target;
    plan
}

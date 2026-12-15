//! Filling the slots of a look one after another.

use super::*;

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
pub(super) fn utility(ix: &StyleIndex, plan: &Plan, id: usize, chosen: &[Member], outfit: &Outfit) -> f32 {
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

pub(super) struct Fixed {
    pub(super) outfit: Outfit,
    pub(super) dyes: [Option<Lab>; SLOT_COUNT],
    pub(super) locked: [bool; SLOT_COUNT],
}

pub(super) fn fixed_from(ix: &StyleIndex, req: &SuggestRequest) -> Fixed {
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

pub(super) fn build(ix: &StyleIndex, plan: &Plan, fixed: &Fixed, include_non_closet: bool, rng: &mut Rng) -> Outfit {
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

pub(super) fn to_array(map: &HashMap<OutfitSlot, usize>) -> Outfit {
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

pub(super) struct Candidate {
    pub(super) outfit: Outfit,
    pub(super) dyes: [Option<usize>; SLOT_COUNT],
    plan: Plan,
    pub(super) score: OutfitScore,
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

pub(super) fn make_candidate(ix: &StyleIndex, plan: Plan, fixed: &Fixed, req: &SuggestRequest, rng: &mut Rng) -> Candidate {
    let outfit = build(ix, &plan, fixed, req.include_non_closet, rng);
    let dyes = choose_dyes(ix, &plan, &outfit, fixed, rng);
    let score = score_array(ix, &outfit, &merged_dyes(ix, fixed, &dyes), plan.mode);
    Candidate { outfit, dyes, plan, score }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan_for(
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

pub(super) fn finish(ix: &StyleIndex, c: &Candidate, fixed: &Fixed) -> OutfitSuggestion {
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
pub(super) fn mmr_pick(ix: &StyleIndex, pool: &mut Vec<Candidate>, picked: &mut Vec<Candidate>, want: usize) {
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

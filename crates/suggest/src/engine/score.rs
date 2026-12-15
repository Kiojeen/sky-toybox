//! How well a look goes together, and the reason shown for it.

use super::*;

/// A piece as the scorer sees it: colours after dye, and its weight.
#[derive(Clone, Copy, Debug)]
pub(super) struct Member {
    pub(super) slot: OutfitSlot,
    pub(super) id: usize,
    pub(super) color: Lab,
    pub(super) accent: Lab,
    pub(super) w: f32,
}

/// How much a dye takes over a piece's look. Sky dyes the main fabric region.
pub(super) const DYE_COVER: f32 = 0.6;

pub(super) fn dyed(f: &ItemFeat, dye: Option<Lab>) -> (Lab, Lab) {
    match dye {
        Some(d) => (f.color.mix(d, DYE_COVER), f.accent.mix(d, DYE_COVER * 0.5)),
        None => (f.color, f.accent),
    }
}

pub(super) fn members(ix: &StyleIndex, outfit: &Outfit, dyes: &[Option<Lab>; SLOT_COUNT]) -> Vec<Member> {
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
pub(super) fn adjacency(a: OutfitSlot, b: OutfitSlot) -> f32 {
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

pub(super) fn piece_pair(a: &Member, b: &Member) -> f32 {
    0.85 * pair_harmony(a.color, b.color)
        + 0.075 * (pair_harmony(a.accent, b.color) + pair_harmony(a.color, b.accent))
}

/// Coherence link between two pieces in `[0, 1]`.
pub(super) fn link(a: &ItemFeat, b: &ItemFeat) -> f32 {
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

pub(super) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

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
pub(super) fn soft_penalty(ix: &StyleIndex, f: &ItemFeat, outfit: &Outfit) -> f32 {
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

pub(super) fn dye_array(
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

pub(super) fn score_array(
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

pub(super) fn slot_noun(slot: OutfitSlot) -> &'static str {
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

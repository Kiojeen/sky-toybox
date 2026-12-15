//! Suggestions for one slot or one colour.

use super::*;

pub(super) fn nearest_dye(ix: &StyleIndex, target: Lab) -> Option<usize> {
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

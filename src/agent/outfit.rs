//! What a kid wears, and what the suggestion engine and the dice make of it.

use super::cast::{colour, named};
use super::find::hex;
use super::rpc::Reply;
use super::{Director, Ref};
use crate::core::project::Kid;
use crate::sections::studio::closet;
use anyhow::{Context as _, Result, bail, ensure};
use data::kid::catalog::{AssetCatalog, OutfitSlot};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use suggest::{OutfitSuggestion, SuggestMode, SuggestRequest};

/// Most looks or pieces in one answer.
const MOST: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suggest {
    scene: Option<Ref>,
    kid: Ref,
    /// `looks` (the default), `pieces` for one slot, `colour` for a look around a colour, `dice`
    /// for a random look, or `score` for how well the kid's outfit goes together.
    by: Option<String>,
    /// As the app's modes: Mix, Colour harmony, Matching set, Minimal, Wild.
    mode: Option<String>,
    /// The same seed gives the same looks; 1 if left out. The dice takes one from the clock.
    seed: Option<u64>,
    count: Option<usize>,
    /// For `pieces`: the slot.
    slot: Option<String>,
    /// For `colour`: such as #3a7bc8.
    colour: Option<String>,
    /// Slots that stay as they are, as the lock of the app does.
    #[serde(default)]
    lock: Vec<String>,
    /// Also pieces the game does not offer in its closet.
    #[serde(default)]
    hidden: bool,
    /// Wear the look or piece of this number (from 1) of the answer. Nothing changes without it.
    wear: Option<usize>,
}

impl Director {
    /// The scene meant, or the only one.
    pub(super) fn scene_or_only(&self, r: Option<&Ref>) -> Result<u64> {
        match (r, &self.project.scenes[..]) {
            (Some(r), _) => self.scene_id(r),
            (None, [one]) => Ok(one.id),
            (None, []) => bail!("there is no scene yet; make one with set_scene (a studio backdrop needs only a name)"),
            (None, all) => bail!("name the scene, `scene`: there are {}", all.iter().map(|s| format!("{} ({})", s.name, s.id)).collect::<Vec<_>>().join(", ")),
        }
    }

    /// What a kid wears, a slot to a line, with the dyes and the cape's emblems.
    pub(super) fn outfit_text(c: &AssetCatalog, kid: &Kid) -> String {
        let worn = kid.outfit.indices(c);
        let mut out = String::new();
        for slot in OutfitSlot::ALL {
            let Some(&i) = worn.get(&slot) else { continue };
            let item = &c.items[i];
            let name = if slot.is_none_item(item) { "nothing".to_owned() } else { item.display_name.clone() };
            let dye = match (kid.outfit.primary.get(&slot), kid.outfit.secondary.get(&slot)) {
                (Some(a), Some(b)) => format!(", dyed {} and {}", hex(*a), hex(*b)),
                (Some(a), None) => format!(", dyed {}", hex(*a)),
                (None, Some(b)) => format!(", second dye {}", hex(*b)),
                _ => String::new(),
            };
            let _ = write!(out, "\n    {}: {name}{dye}", slot.label());
        }
        let _ = write!(out, "\n    Cape: {} diamonds, {} frames. Height {:.1}{}.", kid.cape.diamonds, kid.cape.frames, kid.height, if kid.chibi { ", chibi" } else { "" });
        out
    }

    fn slots_of(look: &OutfitSuggestion, c: &AssetCatalog) -> String {
        let parts: Vec<String> = OutfitSlot::ALL
            .iter()
            .filter_map(|s| {
                let item = &c.items[*look.slots.get(s)?];
                (!s.is_none_item(item)).then(|| match look.dyes.iter().find(|d| d.slot == *s) {
                    Some(d) => format!("{}: {} (dyed {})", s.label(), item.display_name, hex(d.rgb)),
                    None => format!("{}: {}", s.label(), item.display_name),
                })
            })
            .collect();
        parts.join("; ")
    }

    /// Puts a suggested look on a kid, but for the locked slots.
    fn put_on(kid: &mut Kid, c: &AssetCatalog, look: &OutfitSuggestion, locked: &HashSet<OutfitSlot>) {
        for (slot, &i) in &look.slots {
            if !locked.contains(slot) {
                closet::wear(kid, &c.items[i]);
            }
        }
        for d in look.dyes.iter().filter(|d| !locked.contains(&d.slot)) {
            kid.outfit.primary.insert(d.slot, d.rgb);
        }
    }

    pub fn suggest(&mut self, s: Suggest) -> Result<Reply> {
        let scene = self.scene_or_only(s.scene.as_ref())?;
        let id = self.kid_id(scene, &s.kid)?;
        let (c, ix) = (self.lib.outfits.clone().context("the closet is not there")?, self.lib.styles.clone().context("the colours of the clothes are not worked out yet; try again in a moment")?);
        let kid = self.scene(scene)?.kid(id).context("the kid is gone")?.clone();
        let mode = match &s.mode {
            Some(m) => named("mode", m, &SuggestMode::ALL, SuggestMode::label)?,
            None => SuggestMode::Mix,
        };
        let locked: HashSet<OutfitSlot> = s.lock.iter().map(|l| named("slot", l, &OutfitSlot::ALL, |s| s.label())).collect::<Result<_>>()?;
        let count = s.count.unwrap_or(4).clamp(1, MOST);
        let equipped = kid.outfit.indices(&c);
        let dyes: HashMap<OutfitSlot, [f32; 3]> = kid.outfit.primary.iter().map(|(s, d)| (*s, *d)).collect();
        let request = |mode, seed, count| SuggestRequest { equipped: &equipped, primary_dyes: Some(&dyes), locked: &locked, mode, seed, count, include_non_closet: s.hidden };
        let by = s.by.as_deref().unwrap_or("looks").to_lowercase();
        let mut out = format!("{} in the mode {}", kid.name, mode.label());
        if !locked.is_empty() {
            let _ = write!(out, ", keeping {}", s.lock.join(", "));
        }
        out.push_str(".\n");
        let mut worn_look: Option<OutfitSuggestion> = None;
        let mut worn_piece: Option<usize> = None;
        match by.as_str() {
            "looks" | "colour" | "color" | "dice" => {
                let seed = s.seed.unwrap_or(1);
                let looks = match by.as_str() {
                    "looks" => suggest::suggest_outfits(&ix, &request(mode, seed, count)),
                    "dice" => {
                        // As the app's dice: a seed of its own from the clock, which is told, so that the look can be had again.
                        let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
                        let seed = s.seed.unwrap_or(clock);
                        let _ = writeln!(out, "Seed {seed}; give it as `seed` for the same look again.");
                        vec![suggest::random_outfit(&ix, &request(mode, seed, 1))]
                    }
                    _ => {
                        let rgb = colour(s.colour.as_deref().context("`colour` needs a colour such as #3a7bc8")?)?;
                        let mut look = suggest::outfit_for_color(&ix, &request(SuggestMode::Harmony, seed, 1), rgb);
                        // Pieces that take dye still get the nearest one when the look asked for none.
                        if look.dyes.is_empty()
                            && let Some(dye) = suggest::dyes_near(&ix, rgb, 1).first()
                        {
                            for slot in [OutfitSlot::Body, OutfitSlot::Wing] {
                                let dyeable = look.slots.get(&slot).is_some_and(|&i| c.items[i].raw.dyeable_primary);
                                if dyeable && !locked.contains(&slot) {
                                    look.dyes.push(suggest::engine::DyePick { slot, rgb: *dye, name: String::new() });
                                }
                            }
                        }
                        vec![look]
                    }
                };
                for (n, l) in looks.iter().enumerate() {
                    let _ = writeln!(out, "{}. {} (score {:.0}): {}\n   {}", n + 1, l.title, l.score, l.subtitle, Self::slots_of(l, &c));
                }
                if let Some(w) = s.wear {
                    worn_look = Some(looks.get(w.wrapping_sub(1)).with_context(|| format!("there is no look {w}; the answer has {}", looks.len()))?.clone());
                } else {
                    out.push_str("Nothing was changed. Give `wear` with a number to put one on.");
                }
            }
            "pieces" => {
                let slot = named("slot", s.slot.as_deref().context("`pieces` needs `slot`")?, &OutfitSlot::ALL, |s| s.label())?;
                let found = suggest::recommend_slot(&ix, slot, &equipped, Some(&dyes), s.hidden, count);
                for (n, r) in found.iter().enumerate() {
                    let _ = writeln!(out, "{}. {} (score {:.0}): {}", n + 1, c.items[r.item_id].display_name, r.score, r.reason);
                }
                if found.is_empty() {
                    out.push_str("Nothing fits that slot.");
                }
                if let Some(w) = s.wear {
                    worn_piece = Some(found.get(w.wrapping_sub(1)).with_context(|| format!("there is no piece {w}; the answer has {}", found.len()))?.item_id);
                } else {
                    out.push_str("Nothing was changed. Give `wear` with a number to put one on.");
                }
            }
            "score" => {
                let r = suggest::score_outfit(&ix, &equipped, Some(&dyes), mode);
                let _ = write!(out, "Score {:.0} of 100: {}. {}: {}. Colours {:.0}, theme {:.0}, balance {:.0}{}.", r.score, r.reason, r.scheme.label(), r.scheme.explain(), r.breakdown.harmony * 100.0, r.breakdown.coherence * 100.0, r.breakdown.balance * 100.0, if r.breakdown.penalty > 0.0 { "; some pieces clash" } else { "" });
                ensure!(s.wear.is_none(), "`wear` goes with looks, pieces, colour and dice");
            }
            b => bail!("there is no way {b}; there are looks, pieces, colour, dice and score"),
        }
        if let Some(l) = worn_look {
            let kid = self.scene_mut(scene)?.kid_mut(id).context("the kid is gone")?;
            Self::put_on(kid, &c, &l, &locked);
            let _ = write!(out, "Wearing {} now:{}", l.title, Self::outfit_text(&c, kid));
        }
        if let Some(i) = worn_piece {
            let kid = self.scene_mut(scene)?.kid_mut(id).context("the kid is gone")?;
            closet::wear(kid, &c.items[i]);
            let _ = write!(out, "Wearing {} now:{}", c.items[i].display_name, Self::outfit_text(&c, kid));
        }
        Ok(out.trim_end().to_owned().into())
    }
}

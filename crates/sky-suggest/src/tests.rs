use std::collections::HashSet;
use super::engine::allowed;
use super::index::slot_index;
use super::*;
use std::sync::OnceLock;
use std::time::Instant;

/// Catalog with resolved swatches plus its index, loaded once for every test here.
fn fixture() -> Option<&'static (AssetCatalog, StyleIndex)> {
    static FIX: OnceLock<Option<(AssetCatalog, StyleIndex)>> = OnceLock::new();
    FIX.get_or_init(|| {
        let root = sky_data::testing::sky_root("suggest fixture")?;
        let mut catalog = AssetCatalog::load(&root).expect("catalog");
        let t = Instant::now();
        let s = closet_swatches(&catalog);
        apply_swatches(&mut catalog, &s);
        eprintln!("closet swatches resolved in {:?}", t.elapsed());
        let ix = StyleIndex::new(&catalog);
        Some((catalog, ix))
    })
    .as_ref()
}

fn req<'a>(
    equipped: &'a HashMap<OutfitSlot, usize>,
    locked: &'a HashSet<OutfitSlot>,
    mode: SuggestMode,
    seed: u64,
) -> SuggestRequest<'a> {
    SuggestRequest {
        equipped,
        primary_dyes: None,
        locked,
        mode,
        seed,
        count: 6,
        include_non_closet: false,
    }
}

fn worn(cat: &AssetCatalog, out: &HashMap<OutfitSlot, usize>, slot: OutfitSlot) -> bool {
    out.get(&slot).is_some_and(|&id| !slot.is_none_item(&cat.items[id]))
}

#[test]
fn same_seed_same_looks_new_seed_new_looks() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let none = HashSet::new();
    for mode in SuggestMode::ALL {
        let a = suggest_outfits(ix, &req(&eq, &none, mode, 42));
        let b = suggest_outfits(ix, &req(&eq, &none, mode, 42));
        assert_eq!(a.len(), 6, "{mode:?}");
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.slots, y.slots, "{mode:?}");
            assert_eq!(x.title, y.title);
            assert_eq!(x.score, y.score);
            assert_eq!(x.dyes, y.dyes);
        }
        let c = suggest_outfits(ix, &req(&eq, &none, mode, 43));
        assert!(a.iter().zip(&c).any(|(x, y)| x.slots != y.slots), "{mode:?} reroll changed nothing");
    }
    let r1 = random_outfit(ix, &req(&eq, &none, SuggestMode::Mix, 7));
    let r2 = random_outfit(ix, &req(&eq, &none, SuggestMode::Mix, 7));
    assert_eq!(r1.slots, r2.slots);
}

#[test]
fn locked_slots_are_kept_everywhere() {
    let Some((cat, ix)) = fixture() else { return };
    let mut eq = cat.default_equipped();
    let pick = |slot: OutfitSlot, n: usize| ix.candidates(slot, false)[n];
    eq.insert(OutfitSlot::Body, pick(OutfitSlot::Body, 17));
    eq.insert(OutfitSlot::Wing, pick(OutfitSlot::Wing, 40));
    eq.insert(OutfitSlot::Horn, pick(OutfitSlot::Horn, 3));
    let locked: HashSet<OutfitSlot> = [OutfitSlot::Body, OutfitSlot::Wing, OutfitSlot::Horn].into();
    let check = |slots: &HashMap<OutfitSlot, usize>| {
        for s in &locked {
            assert_eq!(slots.get(s), eq.get(s), "locked {s:?} changed");
        }
        // A worn head accessory means no hair accessory.
        assert!(!worn(cat, slots, OutfitSlot::Hat));
    };
    for seed in 0..8 {
        for mode in SuggestMode::ALL {
            for s in suggest_outfits(ix, &req(&eq, &locked, mode, seed)) {
                check(&s.slots);
                assert!(s.dyes.iter().all(|d| !locked.contains(&d.slot)), "dyed a locked piece");
            }
            check(&random_outfit(ix, &req(&eq, &locked, mode, seed)).slots);
        }
        check(&outfit_for_color(ix, &req(&eq, &locked, SuggestMode::Harmony, seed), [0.2, 0.4, 0.9]).slots);
    }
}

#[test]
fn looks_never_break_compatibility_rules() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let none = HashSet::new();
    let mut looks = 0;
    for seed in 0..25 {
        for mode in SuggestMode::ALL {
            let mut all = suggest_outfits(ix, &req(&eq, &none, mode, seed));
            all.push(random_outfit(ix, &req(&eq, &none, mode, seed)));
            for s in all {
                looks += 1;
                let mut arr = [None; index::SLOT_COUNT];
                for (&slot, &id) in &s.slots {
                    arr[slot_index(slot)] = Some(id);
                }
                assert!(!(worn(cat, &s.slots, OutfitSlot::Hat) && worn(cat, &s.slots, OutfitSlot::Horn)));
                for (&slot, &id) in &s.slots {
                    let f = &ix.items[id];
                    assert_eq!(f.slot, slot);
                    assert!(
                        f.none || ix.candidates(slot, false).contains(&id),
                        "{} is not suggestable",
                        cat.items[id].name
                    );
                    assert!(allowed(ix, id, &arr), "{} breaks a rule in {:?}", cat.items[id].name, s.title);
                    let season = &cat.items[id].raw.season;
                    assert!(!matches!(season.as_str(), "test" | "unused" | "furniture"));
                }
                for slot in [OutfitSlot::Body, OutfitSlot::Hair, OutfitSlot::Mask] {
                    assert!(worn(cat, &s.slots, slot), "{slot:?} left empty");
                }
                assert!((0.0..=100.0).contains(&s.score));
                assert!(!s.subtitle.is_empty());
            }
        }
    }
    assert!(looks > 500);
}

#[test]
fn suggestions_are_varied() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let none = HashSet::new();
    for seed in 0..6 {
        for mode in [SuggestMode::Mix, SuggestMode::Harmony, SuggestMode::MatchingSet] {
            let s = suggest_outfits(ix, &req(&eq, &none, mode, seed));
            let bodies: HashSet<_> = s.iter().map(|x| x.slots[&OutfitSlot::Body]).collect();
            let capes: HashSet<_> = s.iter().map(|x| x.slots.get(&OutfitSlot::Wing)).collect();
            assert!(bodies.len() >= 5, "{mode:?} seed {seed}: {} distinct pants", bodies.len());
            assert!(capes.len() >= 5, "{mode:?} seed {seed}: {} distinct capes", capes.len());
            for i in 0..s.len() {
                for j in i + 1..s.len() {
                    let shared = OutfitSlot::ALL
                        .iter()
                        .filter(|&&sl| worn(cat, &s[i].slots, sl) && s[i].slots.get(&sl) == s[j].slots.get(&sl))
                        .count();
                    assert!(shared <= 4, "{mode:?}: looks {i} and {j} share {shared} pieces");
                }
            }
            if mode == SuggestMode::MatchingSet {
                let titles: HashSet<_> = s.iter().map(|x| x.title.clone()).collect();
                assert!(titles.len() >= 5, "sets repeat: {titles:?}");
            }
        }
    }
    // Slot picks are not five shades of one garment.
    let recs = recommend_slot(ix, OutfitSlot::Wing, &eq, None, false, 6);
    assert_eq!(recs.len(), 6);
    let variants: HashSet<_> = recs.iter().map(|r| ix.items[r.item_id].variant).collect();
    assert!(variants.len() >= 5, "{:?}", recs.iter().map(|r| &cat.items[r.item_id].name).collect::<Vec<_>>());
}

#[test]
fn modes_do_what_they_say() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let none = HashSet::new();
    let (mut harmony, mut wild, mut n) = (0.0, 0.0, 0.0);
    let (mut harmony_score, mut wild_score) = (0.0, 0.0);
    for seed in 0..10 {
        for s in suggest_outfits(ix, &req(&eq, &none, SuggestMode::MatchingSet, seed)) {
            let mut counts: HashMap<&str, usize> = HashMap::new();
            for (&slot, &id) in &s.slots {
                if worn(cat, &s.slots, slot) && !cat.items[id].raw.season.is_empty() {
                    *counts.entry(cat.items[id].raw.season.as_str()).or_default() += 1;
                }
            }
            let best = counts.values().copied().max().unwrap_or(0);
            assert!(best >= 3, "{}: only {best} pieces from one set", s.title);
        }
        for s in suggest_outfits(ix, &req(&eq, &none, SuggestMode::Minimal, seed)) {
            let acc = [OutfitSlot::Hat, OutfitSlot::Horn, OutfitSlot::Face, OutfitSlot::Neck, OutfitSlot::Prop]
                .iter()
                .filter(|&&sl| worn(cat, &s.slots, sl))
                .count();
            assert!(acc <= 2, "{}: {acc} accessories", s.title);
        }
        // Rate both on the same neutral scale.
        for s in suggest_outfits(ix, &req(&eq, &none, SuggestMode::Harmony, seed)) {
            let r = score_outfit(ix, &s.slots, None, SuggestMode::Mix);
            harmony += r.breakdown.harmony;
            harmony_score += r.score;
            n += 1.0;
        }
        for s in suggest_outfits(ix, &req(&eq, &none, SuggestMode::Wild, seed)) {
            let r = score_outfit(ix, &s.slots, None, SuggestMode::Mix);
            wild += r.breakdown.harmony;
            wild_score += r.score;
        }
    }
    let (h, w) = (harmony / n, wild / n);
    assert!(h > w + 0.03, "colour harmony {h} vs wild {w}");
    let (hs, ws) = (harmony_score / n, wild_score / n);
    assert!(hs > ws + 15.0, "score {hs} vs wild {ws}");
}

#[test]
fn suggestions_are_fast() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let none = HashSet::new();
    let t = Instant::now();
    let built = StyleIndex::new(cat);
    let index_time = t.elapsed();
    assert_eq!(built.items.len(), cat.items.len());
    let mut worst = std::time::Duration::ZERO;
    for seed in 0..5 {
        for mode in SuggestMode::ALL {
            let t = Instant::now();
            let s = suggest_outfits(ix, &req(&eq, &none, mode, seed));
            let _ = recommend_slot(ix, OutfitSlot::Wing, &eq, None, false, 4);
            worst = worst.max(t.elapsed());
            assert_eq!(s.len(), 6);
        }
    }
    eprintln!("index build {index_time:?}, worst suggest+recommend {worst:?}");
    // Unoptimised test builds are ~10x slower than release.
    let bound = if cfg!(debug_assertions) { 1000 } else { 100 };
    assert!(worst.as_millis() < bound, "suggestions took {worst:?}");
}

#[test]
fn dye_picks_are_varied_and_fit() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let cape = eq[&OutfitSlot::Wing];
    let picks = dyes_for_piece(ix, cape, &eq, 8);
    assert_eq!(picks.len(), 8);
    for i in 0..picks.len() {
        for j in i + 1..picks.len() {
            assert!(ix.dyes[picks[i]].lab.dist(ix.dyes[picks[j]].lab) > 0.06);
        }
    }
    let near = dyes_near(ix, [0.85, 0.15, 0.12], 2);
    assert_eq!(near.len(), 2);
    assert!(color::Lab::from_rgb(near[0]).h < 60.0 || color::Lab::from_rgb(near[0]).h > 330.0);
}

/// Prints sample looks for eyeballing:
/// `cargo test --release report_suggestions -- --ignored --nocapture`
#[test]
#[ignore]
fn report_suggestions() {
    let Some((cat, ix)) = fixture() else { return };
    let eq = cat.default_equipped();
    let none = HashSet::new();
    let hex = |c: [f32; 3]| {
        format!("#{:02x}{:02x}{:02x}", (c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
    };
    let names = |out: &HashMap<OutfitSlot, usize>| {
        OutfitSlot::ALL
            .iter()
            .filter(|&&s| worn(cat, out, s))
            .map(|s| {
                let it = &cat.items[out[s]];
                format!("{}:{} [{}] {}", s.label(), it.display_name, it.season_label, hex(it.swatch_rgb))
            })
            .collect::<Vec<_>>()
            .join(" | ")
    };
    for mode in SuggestMode::ALL {
        eprintln!("=== {mode:?} ===");
        for seed in 1..=2 {
            let t = Instant::now();
            let s = suggest_outfits(ix, &req(&eq, &none, mode, seed));
            eprintln!("-- seed {seed} ({:?})", t.elapsed());
            for x in s {
                eprintln!(
                    "{:>3.0} {} — {}  [h{:.2} c{:.2} b{:.2}]\n     {}",
                    x.score, x.title, x.subtitle, x.breakdown.harmony, x.breakdown.coherence, x.breakdown.balance, names(&x.slots)
                );
            }
        }
    }
    eprintln!("=== random (dice) ===");
    for seed in 1..=12 {
        let x = random_outfit(ix, &req(&eq, &none, SuggestMode::Mix, seed));
        eprintln!("{:>3.0} {:?} {} — {} {:?}\n     {}", x.score, x.mode, x.title, x.subtitle, x.breakdown, names(&x.slots));
    }
    eprintln!("=== uniform random, scored ===");
    let mut rng = engine::Rng::new(9);
    let mut total = 0.0;
    for _ in 0..200 {
        let mut out = HashMap::new();
        for slot in OutfitSlot::ALL {
            let c = ix.candidates(slot, false);
            if !c.is_empty() {
                out.insert(slot, c[rng.below(c.len())]);
            }
        }
        total += score_outfit(ix, &out, None, SuggestMode::Mix).score;
    }
    eprintln!("mean score of uniform-random looks: {:.1}", total / 200.0);
    eprintln!("current default look: {:?}", score_outfit(ix, &eq, None, SuggestMode::Mix));
    for slot in [OutfitSlot::Wing, OutfitSlot::Hair, OutfitSlot::Hat] {
        eprintln!("=== best {slot:?} for default look ===");
        for r in recommend_slot(ix, slot, &eq, None, false, 5) {
            eprintln!("  {:>3.0} {} — {}", r.score, cat.items[r.item_id].display_name, r.reason);
        }
    }
    eprintln!("=== swatches of capes that used to read as flat grey ===");
    for name in ["Wing_AP16OrangeLove", "Wing_YetiFur", "Wing_FortuneHorse", "Wing_Tulip", "Wing_AP19Poncho", "Wing_AP20Abyss"] {
        if let Some(it) = cat.items.iter().find(|it| it.name.ends_with(name)) {
            eprintln!("  {} {} accent {}", it.display_name, hex(it.swatch_rgb), hex(it.accent_rgb));
        }
    }
    let c = outfit_for_color(ix, &req(&eq, &none, SuggestMode::Harmony, 3), [0.85, 0.2, 0.25]);
    eprintln!("colour red: {:.0} {} — {}\n     {}", c.score, c.title, c.subtitle, names(&c.slots));
}

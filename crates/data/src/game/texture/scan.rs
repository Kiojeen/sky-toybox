//! Looks at every texture of the install for the faults a wrong block size, row pitch or mip offset
//! leaves behind, with both decoders the app has: the browser's ([`Texture`]) and the renderers'
//! ([`crate::game::ktx`]).

use super::catalog::TextureCatalog;
use super::*;
use crate::game::ktx;

/// Mean absolute difference per channel between mip 1 and mip 0 averaged down two by two. The game's
/// tools cut every mip on its own, so the two only agree when both are read from the right place with
/// the right block layout: a wrong row pitch, block order or mip offset breaks the match at once.
/// Pictures come out within about 9 of 255; the two noise textures, whose mips are no average, 13.
fn mip_mismatch(top: &[u8], (w, h): (usize, usize), next: &[u8], (nw, nh): (usize, usize)) -> Option<f32> {
    if nw != w / 2 || nh != h / 2 || nw < 4 || nh < 4 {
        return None;
    }
    let mut sum = 0u64;
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..4 {
                let at = |dx: usize, dy: usize| top[((2 * y + dy) * w + 2 * x + dx) * 4 + c] as u32;
                let mean = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4;
                sum += (mean as i64 - next[(y * nw + x) * 4 + c] as i64).unsigned_abs();
            }
        }
    }
    Some(sum as f32 / (nw * nh * 4) as f32)
}

#[test]
fn both_decoders_agree_on_every_texture_and_its_mips_match() {
    let Some(root) = crate::testing::game_root("both_decoders_agree_on_every_texture_and_its_mips_match") else { return };
    let cat = TextureCatalog::open(&root).expect("catalog");
    let mut worst: Vec<(f32, String)> = Vec::new();
    let (mut compared, mut checked, mut odd_sizes) = (0, 0, 0);
    let mut failures = Vec::new();
    for e in &cat.entries {
        let Ok(t) = Texture::load(&e.path) else { continue };
        let Some(first) = t.decode(0, 0).ok().map(|i| i.to_rgba8()) else { continue };
        let (w, h) = (t.mips[0].width as usize, t.mips[0].height as usize);
        // What the renderers read.
        let img = match ktx::load(&e.path) {
            Ok(i) => i,
            Err(err) => {
                failures.push(format!("{}: renderer decoder: {err:#}", e.stem));
                continue;
            }
        };
        assert_eq!((img.width as usize, img.height as usize), (w, h), "{}", e.stem);
        if !w.is_multiple_of(4) || !h.is_multiple_of(4) {
            odd_sizes += 1;
        }
        let raw = match ktx::decode_rgba_raw(&img) {
            Ok(r) => r,
            Err(err) => {
                failures.push(format!("{}: renderer decode: {err:#}", e.stem));
                continue;
            }
        };
        assert_eq!(raw.len(), w * h * 4, "{}", e.stem);
        // Single channel data is the red channel only; the browser spreads it to grey.
        let channels = if t.format().is_single_channel() { 1 } else { 4 };
        let differ = (0..w * h).filter(|&p| (0..channels).any(|c| raw[p * 4 + c] != first[p * 4 + c])).count();
        if differ != 0 {
            failures.push(format!("{}: the two decoders disagree on {differ} of {} pixels", e.stem, w * h));
        }
        compared += 1;
        if t.header.layers <= 1 && t.header.faces == 1 && t.mips.len() > 1 && !t.format().is_float() && t.header.depth <= 1 {
            let (nw, nh) = (t.mips[1].width as usize, t.mips[1].height as usize);
            if let Some(next) = t.decode(1, 0).ok().map(|i| i.to_rgba8())
                && let Some(err) = mip_mismatch(&first, (w, h), &next, (nw, nh))
            {
                checked += 1;
                worst.push((err, format!("{} {w}x{h} {}", e.stem, t.header.format_label())));
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    eprintln!("{compared} textures compared, {checked} checked against their mips, {odd_sizes} not a multiple of 4 in size");
    for (r, name) in worst.iter().take(6) {
        eprintln!("  mip 1 is off by {r:.2} of 255  {name}");
    }
    assert!(compared > 100 && checked > 50);
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    let bad: Vec<_> = worst.iter().filter(|(r, _)| *r > 20.0).collect();
    assert!(bad.is_empty(), "a mip does not match the one above it: {bad:?}");
}

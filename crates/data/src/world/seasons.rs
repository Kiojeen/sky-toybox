//! Seasons and dated events in order, with their icon, accent colour and everything that came out
//! in them.

use super::constellations::Constellation;
use super::outfits::OutfitIndex;
use super::source::{sentence, words};
use super::spirits::{Role, Spirit};
use super::strings::{Strings, split_event};
use crate::game::install::assets_dir;
use crate::game::texture::{Pixels, Texture};
use std::path::Path;

/// `season` values that group items without dating them.
const UNDATED: &[&str] = &["", "furniture", "test", "old", "unused"];
/// The game numbers its seasons from 2; see `SeasonTemplate.json`.
const FIRST_SEASON: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Season {
    /// As in `OutfitDefs`: `season_07`, `mischief_25`.
    pub key: String,
    /// Season number; `None` for events.
    pub number: Option<u32>,
    /// Year of an event, where the key tells.
    pub year: Option<u32>,
    pub name: String,
    /// Image of the season's pendant. Events have none.
    pub icon: Option<String>,
    /// Single-colour candle icon (an atlas region), to tint with `accent`.
    pub candle_icon: Option<String>,
    /// Glow colour around the pendant, sRGB. The game stores no season colours, so this is measured.
    pub accent: Option<[u8; 3]>,
    /// Key into the constellation list.
    pub constellation: Option<String>,
    /// Outfit names that are not props.
    pub items: Vec<String>,
    /// Outfit names of props.
    pub props: Vec<String>,
    /// Spirit ids, the guide first.
    pub spirits: Vec<String>,
    /// Ids of the spirits that teach something.
    pub emotes: Vec<String>,
}

/// True for seasons and events, false for shelves such as `furniture`.
pub fn is_dated(key: &str) -> bool {
    !UNDATED.contains(&key)
}

fn number_of(key: &str) -> Option<u32> {
    key.strip_prefix("season_")?.parse().ok()
}

/// Seasons by number, then events by year and name.
pub fn build(outfits: &OutfitIndex, spirits: &[Spirit], maps: &[Constellation], strings: &Strings) -> Vec<Season> {
    let mut keys: Vec<String> = outfits.outfits.iter().map(|o| o.season.clone()).collect();
    keys.extend(spirits.iter().map(|s| s.season.clone()));
    keys.extend(maps.iter().filter_map(|m| m.season).map(|n| format!("season_{n:02}")));
    keys.retain(|k| is_dated(k) && number_of(k).is_none_or(|n| n >= FIRST_SEASON));
    keys.sort();
    keys.dedup();

    let mut seasons: Vec<Season> = keys
        .into_iter()
        .map(|key| {
            let number = number_of(&key);
            let (event, year) = if number.is_some() { (String::new(), None) } else { split_event(&key) };
            let name = strings.season_name(&key).unwrap_or_else(|| match (number, year) {
                (Some(n), _) => format!("Season {n}"),
                (None, Some(y)) => format!("{} {y}", sentence(&event)),
                (None, None) => sentence(&words(key.trim_matches('_'))),
            });
            let map = number.map(|n| format!("name_season_{n:02}"));
            Season {
                icon: number.map(|n| format!("UiOutfitPendantAP{n:02}")),
                // The fifth season reuses the art numbered 01.
                candle_icon: number.map(|n| format!("UiMenuSeasonCandleAP{:02}", if n == 5 { 1 } else { n })),
                constellation: map.filter(|k| maps.iter().any(|m| m.key == *k)),
                key,
                number,
                year,
                name,
                ..Season::default()
            }
        })
        .collect();
    seasons.sort_by(|a, b| {
        let order = |s: &Season| (s.number.is_none(), s.number, s.year.is_none(), s.year);
        order(a).cmp(&order(b)).then_with(|| a.name.cmp(&b.name))
    });

    for o in &outfits.outfits {
        if let Some(s) = seasons.iter_mut().find(|s| s.key == o.season) {
            if o.kind == "prop" { &mut s.props } else { &mut s.items }.push(o.name.clone());
        }
    }
    for spirit in spirits.iter().filter(|s| matches!(s.role, Role::Spirit | Role::Guide)) {
        let Some(s) = seasons.iter_mut().find(|s| s.key == spirit.season) else { continue };
        if spirit.role == Role::Guide {
            s.spirits.insert(0, spirit.id.clone());
        } else {
            s.spirits.push(spirit.id.clone());
        }
        if spirit.teaches.is_some() {
            s.emotes.push(spirit.id.clone());
        }
    }
    seasons
}

/// Reads the accent colour of season `number` from its pendant image.
pub fn load_accent(root: &Path, number: u32) -> Option<[u8; 3]> {
    let images = assets_dir(root).join("initial/Data/Images/Bin");
    let file = format!("UiOutfitPendantAP{number:02}.ktx");
    let path = [images.join("BC").join(&file), images.join("ETC2").join(&file), images.join(&file)].into_iter().find(|p| crate::files::is_file(&p))?;
    let texture = Texture::load(&path).ok()?;
    // A small mip is enough, where the file has one.
    let mip = texture.mips.iter().rposition(|m| m.width >= 64).unwrap_or(0);
    match texture.decode(mip, 0).ok()?.pixels {
        Pixels::Rgba8(px) => accent(&px),
        Pixels::RgbaF32(_) => None,
    }
}

/// Average colour of the soft rim: pixels neither clear nor solid, the vivid ones counting more.
/// The pendants themselves are nearly all gold; the glow behind them is what differs.
fn accent(rgba: &[u8]) -> Option<[u8; 3]> {
    let (mut sum, mut total) = ([0f64; 3], 0f64);
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| (24..=200).contains(&p[3])) {
        let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        let weight = f64::from(hi - lo) / 255.0;
        for c in 0..3 {
            sum[c] += f64::from(p[c]) * weight;
        }
        total += weight;
    }
    if total < 1.0 {
        return None;
    }
    // Lift to full brightness: the rim is stored dark because it is drawn as a glow.
    let mean = sum.map(|v| v / total);
    let peak = mean[0].max(mean[1]).max(mean[2]).max(1.0);
    Some(mean.map(|v| (v * 235.0 / peak).round().clamp(0.0, 255.0) as u8))
}

#[cfg(test)]
mod tests {
    use super::super::source::parse_list;
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn orders_and_fills_seasons() {
        let outfits = OutfitIndex::new(
            parse_list(
                br#"[{"name":"A","type":"hat","season":"mischief_24"},{"name":"B","type":"prop","season":"season_11"},
                {"name":"C","type":"hat","season":"season_03"},{"name":"D","type":"hat","season":"furniture"},
                {"name":"E","type":"hat","season":"love_22"},{"name":"F","type":"hat","season":"TwinRibbon"}]"#,
            )
            .unwrap(),
            Vec::new(),
        );
        let strings = [("name_season_03", "Season of Rain"), ("eventboard_name_love", "Days of Love")];
        let strings = strings.map(|(k, v)| (k.to_string(), v.to_string())).into();
        let strings = Strings::from_tables("Base", HashMap::new(), strings);
        let all = build(&outfits, &[], &[], &strings);
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Season of Rain", "Season 11", "Days of Love 2022", "Mischief 2024", "Twin ribbon"]);
        assert_eq!((all[1].props.len(), all[1].items.len()), (1, 0));
        assert_eq!(all[0].icon.as_deref(), Some("UiOutfitPendantAP03"));
        assert!(all[3].icon.is_none() && all[0].constellation.is_none());
    }

    #[test]
    fn accent_ignores_solid_and_clear_pixels() {
        let mut px = [255, 220, 90, 255].repeat(50);
        px.extend([0, 255, 0, 3].repeat(50));
        px.extend([20, 40, 160, 120].repeat(50));
        assert_eq!(accent(&px), Some([29, 59, 235]));
        assert_eq!(accent(&[90, 90, 90, 100]), None);
        assert_eq!(accent(&[]), None);
    }
}

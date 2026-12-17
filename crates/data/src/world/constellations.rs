//! `Constellations.json`: the star maps shown for each realm, season and friend page.
//!
//! Positions are whole numbers on a small grid, y up. Each star may name the star it hangs from,
//! which gives the lines.

use super::source::read_list;
use super::strings::Strings;
use anyhow::Result;
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Constellation {
    /// String key and id: `name_dawn`, `name_season_07`, `name_friend_00`.
    pub key: String,
    /// Season number for season maps.
    pub season: Option<u32>,
    /// Painted backdrop, for season maps. Not every season ships one; the game then uses
    /// `ConstellationImageAP`.
    pub image: Option<String>,
    pub stars: Vec<Star>,
    /// Pairs of indices into `stars`.
    pub links: Vec<[usize; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Star {
    /// Spirit the star belongs to (an `NpcDefs` name), or an id of its own for plain stars.
    pub item: String,
    pub kind: StarKind,
    /// Grid position, y up.
    pub pos: [f32; 2],
    /// String key for where to find the spirit.
    pub hint_key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarKind {
    /// Part of the figure only.
    Plain,
    /// A spirit of the main story that teaches an expression.
    Spirit,
    SeasonSpirit,
    /// The season's guide, the map's last star.
    Guide,
    Other,
}

impl StarKind {
    fn from_type(kind: &str) -> Self {
        match kind {
            "dummy" => Self::Plain,
            "emote" => Self::Spirit,
            "ad_spirit" => Self::SeasonSpirit,
            "finale" => Self::Guide,
            _ => Self::Other,
        }
    }
}

#[derive(Deserialize)]
struct RawStar {
    name: String,
    #[serde(default)]
    item_name: String,
    #[serde(default)]
    item_type: String,
    #[serde(default)]
    item_location_desc: String,
    #[serde(default)]
    seq: i32,
    #[serde(default)]
    x: f32,
    #[serde(default)]
    y: f32,
    #[serde(default)]
    unlockid: u32,
    #[serde(default)]
    dependency: u32,
}

pub fn load(resources: &Path) -> Result<Vec<Constellation>> {
    Ok(group(read_list(&resources.join("Constellations.json"))?))
}

fn group(rows: Vec<RawStar>) -> Vec<Constellation> {
    let mut keys: Vec<&str> = Vec::new();
    for r in &rows {
        if !keys.contains(&r.name.as_str()) {
            keys.push(&r.name);
        }
    }
    keys.into_iter().map(|key| build(key, rows.iter().filter(|r| r.name == key).collect())).collect()
}

fn build(key: &str, mut rows: Vec<&RawStar>) -> Constellation {
    rows.sort_by_key(|r| r.seq);
    let mut links = Vec::new();
    for (i, r) in rows.iter().enumerate().filter(|(_, r)| r.dependency != 0) {
        if let Some(from) = rows.iter().position(|p| p.unlockid == r.dependency).filter(|&p| p != i) {
            links.push([from, i]);
        }
    }
    let season = key.strip_prefix("name_season_").and_then(|n| n.parse().ok());
    Constellation {
        key: key.to_string(),
        season,
        image: season.map(|n: u32| format!("ConstellationImageAP{n:02}")),
        stars: rows
            .iter()
            .map(|r| Star {
                item: r.item_name.clone(),
                kind: StarKind::from_type(&r.item_type),
                pos: [r.x, r.y],
                hint_key: r.item_location_desc.clone(),
            })
            .collect(),
        links,
    }
}

impl Constellation {
    /// What the map is called: a realm, a season, or "Friend map 03" for the abstract ones the
    /// game leaves unnamed.
    pub fn title(&self, strings: &Strings) -> String {
        let named = strings.plain(&self.key).filter(|n| n.trim().len() > 1 && n != "None");
        named.unwrap_or_else(|| match self.key.strip_prefix("name_friend_") {
            Some(n) => format!("Friend map {n}"),
            None => self.key.strip_prefix("name_").unwrap_or(&self.key).to_string(),
        })
    }

    /// The stars that belong to a spirit or a guide, in the order they are unlocked.
    pub fn spirit_stars(&self) -> impl Iterator<Item = &Star> {
        self.stars.iter().filter(|s| matches!(s.kind, StarKind::Spirit | StarKind::SeasonSpirit | StarKind::Guide))
    }

    /// Star positions scaled into -1..1 around the centre, y up, keeping the proportions.
    pub fn normalised(&self) -> Vec<[f32; 2]> {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for s in &self.stars {
            for a in 0..2 {
                lo[a] = lo[a].min(s.pos[a]);
                hi[a] = hi[a].max(s.pos[a]);
            }
        }
        let half = ((hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.5).max(1e-3);
        let place = |s: &Star, a: usize| (s.pos[a] - (lo[a] + hi[a]) * 0.5) / half;
        self.stars.iter().map(|s| [place(s, 0), place(s, 1)]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_links_and_scales() {
        let rows = super::super::source::parse_list(
            br#"[
            {"name":"name_season_07","item_name":"b","item_type":"ad_spirit","seq":1,"x":4,"y":8,"unlockid":20,"dependency":10},
            {"name":"name_season_07","item_name":"a","item_type":"finale","seq":0,"x":0,"y":0,"unlockid":10,"dependency":0},
            {"name":"name_dusk","item_name":"c","item_type":"dummy","unlockid":30,"dependency":99}]"#,
        )
        .unwrap();
        let all = group(rows);
        assert_eq!(all.len(), 2);
        let s = &all[0];
        assert_eq!((s.season, s.image.as_deref()), (Some(7), Some("ConstellationImageAP07")));
        assert_eq!((s.stars[0].item.as_str(), s.stars[0].kind), ("a", StarKind::Guide));
        assert_eq!(s.links, [[0, 1]]);
        assert_eq!(s.normalised(), [[-0.5, -1.0], [0.5, 1.0]]);
        assert!(all[1].links.is_empty() && all[1].season.is_none());
        assert_eq!(all[1].normalised(), [[0.0, 0.0]]);
    }

    #[test]
    fn maps_are_named() {
        let strings = Strings::from_tables(
            "en",
            [("name_dawn", "Isle of Dawn"), ("name_friend_00", " "), ("name_friend_04", "None")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            Default::default(),
        );
        let map = |key: &str| Constellation { key: key.into(), season: None, image: None, stars: Vec::new(), links: Vec::new() };
        assert_eq!(map("name_dawn").title(&strings), "Isle of Dawn");
        assert_eq!(map("name_friend_00").title(&strings), "Friend map 00");
        assert_eq!(map("name_friend_04").title(&strings), "Friend map 04");
        assert_eq!(map("name_memorial").title(&strings), "memorial");
    }
}

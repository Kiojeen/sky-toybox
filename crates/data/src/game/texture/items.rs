//! Every texture and every atlas sprite of the catalog as one flat list of [`Item`]s, with
//! filtering, sorting and grouping.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use crate::game::install::{LevelInfo, REALM_ORDER};
use crate::game::texture::catalog::{Category, TextureCatalog, Usage, UsageIndex, UsageKind, categorize};
use crate::game::texture::channels::Content;
use crate::game::texture::uses::LevelUses;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Texture,
    Sprite,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    /// `tex:Stem` or `sprite:Name`; stable across runs (favourites, recent).
    pub key: String,
    /// File stem or sprite name.
    pub name: String,
    /// The texture entry (for sprites: the atlas).
    pub entry: usize,
    /// Sprite region index into the catalog's regions.
    pub region: Option<usize>,
    pub width: u32,
    pub height: u32,
    /// `BC7 sRGB`.
    pub format: String,
    /// `BC7` (filter key).
    pub format_kind: String,
    pub category: Category,
    pub pack: String,
    pub realms: Vec<&'static str>,
    pub mips: u32,
    pub surfaces: u32,
    pub file_size: u64,
    pub content: Content,
    pub single_channel: bool,
    /// Lower-case text searched by the filter box.
    pub search: String,
}

impl Item {
    pub fn is_sprite(&self) -> bool {
        self.kind == ItemKind::Sprite
    }
}

pub fn texture_key(stem: &str) -> String {
    format!("tex:{stem}")
}

pub fn sprite_key(name: &str) -> String {
    format!("sprite:{name}")
}

/// What the background analysis learns from the pixels.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct ItemMeta {
    pub has_alpha: bool,
    /// 0 colour, 1 normal map, 2 mask.
    pub content: u8,
}

impl ItemMeta {
    pub fn content(self) -> Content {
        match self.content {
            1 => Content::NormalMap,
            2 => Content::Mask,
            _ => Content::Color,
        }
    }

    pub fn content_code(c: Content) -> u8 {
        match c {
            Content::Color => 0,
            Content::NormalMap => 1,
            Content::Mask => 2,
        }
    }
}

pub struct Items {
    pub catalog: Arc<TextureCatalog>,
    /// Outfits, and levels once they have been read.
    pub usage: UsageIndex,
    pub items: Vec<Item>,
    by_key: HashMap<String, usize>,
    /// Format kinds present, sorted.
    pub formats: Vec<String>,
    pub packs: Vec<String>,
    pub realms: Vec<&'static str>,
}

impl Items {
    /// `uses` are the levels' textures, when they are known already.
    pub fn new(catalog: Arc<TextureCatalog>, uses: Option<(&LevelUses, &[LevelInfo])>) -> Self {
        let mut usage = catalog.usage.clone();
        if let Some((uses, levels)) = uses {
            for e in &catalog.entries {
                for u in uses.of(&e.stem) {
                    let Some(info) = levels.iter().find(|l| l.id == u.level) else { continue };
                    let role = u.roles.join(", ");
                    usage.add(&e.stem, Usage { kind: UsageKind::Level, owner: info.id.clone(), role, realm: Some(info.realm) });
                }
            }
        }
        let mut items = Vec::with_capacity(catalog.entries.len() + catalog.regions.len());
        for (i, e) in catalog.entries.iter().enumerate() {
            let h = e.header.as_ref();
            let format_kind = h.and_then(|h| h.format).map(|f| f.label().to_string()).unwrap_or_else(|| "?".into());
            let category = categorize(e, &usage);
            let mut search = format!("{} {} {} {} {}", e.stem, e.names.join(" "), category.label(), e.format_label(), e.section);
            search.make_ascii_lowercase();
            items.push(Item {
                kind: ItemKind::Texture,
                key: texture_key(&e.stem),
                name: e.stem.clone(),
                entry: i,
                region: None,
                width: e.width(),
                height: e.height(),
                format: e.format_label(),
                format_kind,
                category,
                pack: e.pack.clone(),
                realms: usage.realms(&e.stem),
                mips: h.map(|h| h.mip_count).unwrap_or(0),
                surfaces: h.map(|h| h.surfaces()).unwrap_or(0),
                file_size: e.file_size,
                content: e.content,
                single_channel: h.and_then(|h| h.format).is_some_and(|f| f.is_single_channel()),
                search,
            });
        }
        let mut seen = std::collections::HashSet::new();
        for (ri, r) in catalog.regions.iter().enumerate() {
            let Some(ei) = catalog.atlas_of(r) else { continue };
            // Persistent.lua and the UI atlases can share names; keep the first.
            if !seen.insert(r.name.clone()) {
                continue;
            }
            let atlas = &items[ei];
            let pr = r.pixel_rect(atlas.width.max(1), atlas.height.max(1));
            let category = if r.group == "Persistent" { Category::Effects } else { Category::UiAtlas };
            let mut search = format!("{} {} {} sprite {}", r.name, r.image, r.group, category.label());
            search.make_ascii_lowercase();
            items.push(Item {
                kind: ItemKind::Sprite,
                key: sprite_key(&r.name),
                name: r.name.clone(),
                entry: ei,
                region: Some(ri),
                width: pr.w,
                height: pr.h,
                format: atlas.format.clone(),
                format_kind: atlas.format_kind.clone(),
                category,
                pack: atlas.pack.clone(),
                realms: Vec::new(),
                mips: 1,
                surfaces: 1,
                file_size: 0,
                content: atlas.content,
                single_channel: atlas.single_channel,
                search,
            });
        }
        let by_key = items.iter().enumerate().map(|(i, it)| (it.key.clone(), i)).collect();
        let mut formats: Vec<String> = items.iter().map(|i| i.format_kind.clone()).collect();
        formats.sort();
        formats.dedup();
        let mut packs: Vec<String> = items.iter().map(|i| i.pack.clone()).collect();
        packs.sort();
        packs.dedup();
        let mut realms: Vec<&'static str> = items.iter().flat_map(|i| i.realms.iter().copied()).collect();
        realms.sort_by_key(|r| REALM_ORDER.iter().position(|x| x == r).unwrap_or(99));
        realms.dedup();
        Items { catalog, usage, items, by_key, formats, packs, realms }
    }

    pub fn index(&self, key: &str) -> Option<usize> {
        self.by_key.get(key).copied()
    }

    /// The texture item of an entry.
    pub fn texture_item(&self, entry: usize) -> Option<usize> {
        self.catalog.entries.get(entry).and_then(|e| self.index(&texture_key(&e.stem)))
    }

    /// Finds an item by file stem, logical image name or sprite name.
    pub fn find(&self, name: &str) -> Option<usize> {
        if let Some(i) = self.index(name) {
            return Some(i);
        }
        if let Some(ei) = self.catalog.index_of(name) {
            return self.texture_item(ei);
        }
        self.index(&sprite_key(name))
            .or_else(|| self.items.iter().position(|i| i.is_sprite() && i.name.eq_ignore_ascii_case(name)))
    }

    pub fn texture_count(&self) -> usize {
        self.items.iter().filter(|i| !i.is_sprite()).count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Favourites,
    Recent,
    /// Textures the project draws with a picture of its own.
    Repainted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Textures,
    Sprites,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeFilter {
    Any,
    Tiny,
    Small,
    Medium,
    Large,
}

impl SizeFilter {
    pub const ALL: [SizeFilter; 5] = [SizeFilter::Any, SizeFilter::Tiny, SizeFilter::Small, SizeFilter::Medium, SizeFilter::Large];
    pub fn label(self) -> &'static str {
        match self {
            SizeFilter::Any => "Any size",
            SizeFilter::Tiny => "Up to 64 px",
            SizeFilter::Small => "65 – 256 px",
            SizeFilter::Medium => "257 – 1024 px",
            SizeFilter::Large => "Over 1024 px",
        }
    }
    fn matches(self, edge: u32) -> bool {
        match self {
            SizeFilter::Any => true,
            SizeFilter::Tiny => edge <= 64,
            SizeFilter::Small => (65..=256).contains(&edge),
            SizeFilter::Medium => (257..=1024).contains(&edge),
            SizeFilter::Large => edge > 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaFilter {
    Any,
    With,
    Without,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Format,
    Category,
    FileSize,
}

impl SortKey {
    pub const ALL: [SortKey; 5] = [SortKey::Name, SortKey::Size, SortKey::Format, SortKey::Category, SortKey::FileSize];
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Size => "Dimensions",
            SortKey::Format => "Format",
            SortKey::Category => "Category",
            SortKey::FileSize => "File size",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    None,
    Category,
    Pack,
    Realm,
    Atlas,
}

impl GroupBy {
    pub const ALL: [GroupBy; 5] = [GroupBy::None, GroupBy::Category, GroupBy::Realm, GroupBy::Pack, GroupBy::Atlas];
    pub fn label(self) -> &'static str {
        match self {
            GroupBy::None => "No groups",
            GroupBy::Category => "Category",
            GroupBy::Pack => "Pack",
            GroupBy::Realm => "Realm",
            GroupBy::Atlas => "Atlas",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Filter {
    pub text: String,
    pub scope: Scope,
    pub kinds: KindFilter,
    pub category: Option<Category>,
    pub format: Option<String>,
    pub size: SizeFilter,
    pub alpha: AlphaFilter,
    pub content: Option<Content>,
    pub pack: Option<String>,
    pub realm: Option<&'static str>,
    pub sort: SortKey,
    pub descending: bool,
    pub group: GroupBy,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            text: String::new(),
            scope: Scope::All,
            kinds: KindFilter::Textures,
            category: None,
            format: None,
            size: SizeFilter::Any,
            alpha: AlphaFilter::Any,
            content: None,
            pack: None,
            realm: None,
            sort: SortKey::Name,
            descending: false,
            group: GroupBy::Category,
        }
    }
}

/// A titled run of item indices.
#[derive(Clone, Debug)]
pub struct Group {
    pub title: String,
    pub items: Vec<usize>,
}

/// Item keys the user picked out. `recent` is newest first.
#[derive(Clone, Copy, Default)]
pub struct Marks<'a> {
    pub favourites: &'a [String],
    pub recent: &'a [String],
    pub repainted: &'a [String],
}

impl Filter {
    /// Number of the "advanced" filters that are set.
    pub fn active_count(&self) -> usize {
        [
            self.format.is_some(),
            self.size != SizeFilter::Any,
            self.alpha != AlphaFilter::Any,
            self.content.is_some(),
            self.pack.is_some(),
            self.realm.is_some(),
        ]
        .iter()
        .filter(|&&b| b)
        .count()
    }

    pub fn clear_advanced(&mut self) {
        self.format = None;
        self.size = SizeFilter::Any;
        self.alpha = AlphaFilter::Any;
        self.content = None;
        self.pack = None;
        self.realm = None;
    }

    /// Everything but the texture/sprite switch.
    fn matches_rest(&self, item: &Item, meta: Option<&ItemMeta>, words: &[String]) -> bool {
        if self.category.is_some_and(|c| c != item.category) {
            return false;
        }
        if self.format.as_ref().is_some_and(|f| *f != item.format_kind) {
            return false;
        }
        if !self.size.matches(item.width.max(item.height)) {
            return false;
        }
        if self.pack.as_ref().is_some_and(|p| *p != item.pack) {
            return false;
        }
        if self.realm.is_some_and(|r| !item.realms.contains(&r)) {
            return false;
        }
        let content = meta.map(|m| m.content()).unwrap_or(item.content);
        if self.content.is_some_and(|c| c != content) {
            return false;
        }
        match (self.alpha, meta) {
            (AlphaFilter::With, Some(m)) if !m.has_alpha => return false,
            (AlphaFilter::Without, Some(m)) if m.has_alpha => return false,
            // Not analysed yet: only single-channel data is known to have no alpha.
            (AlphaFilter::With, None) if item.single_channel => return false,
            _ => {}
        }
        words.iter().all(|w| item.search.contains(w.as_str()))
    }

    /// Filters, sorts and groups the items.
    pub fn apply(&self, lib: &Items, meta: &HashMap<String, ItemMeta>, marks: Marks) -> Vec<Group> {
        let words: Vec<String> = self.text.to_lowercase().split_whitespace().map(str::to_string).collect();
        let candidates: Vec<usize> = match self.scope {
            Scope::All => (0..lib.items.len()).collect(),
            Scope::Favourites => marks.favourites.iter().filter_map(|k| lib.index(k)).collect(),
            Scope::Recent => marks.recent.iter().filter_map(|k| lib.index(k)).collect(),
            Scope::Repainted => marks.repainted.iter().filter_map(|k| lib.index(k)).collect(),
        };
        let mut hits: Vec<usize> = candidates
            .into_iter()
            .filter(|&i| {
                let it = &lib.items[i];
                // Favourites/recent show sprites and textures alike.
                let kinds_ok = self.scope != Scope::All || self.matches_kind(it);
                kinds_ok && self.matches_rest(it, meta.get(&it.key), &words)
            })
            .collect();
        if self.scope != Scope::Recent {
            let key = |i: usize| &lib.items[i];
            hits.sort_by(|&a, &b| {
                let (a, b) = (key(a), key(b));
                let ord = match self.sort {
                    SortKey::Name => natural_cmp(&a.name, &b.name),
                    SortKey::Size => (a.width as u64 * a.height as u64).cmp(&(b.width as u64 * b.height as u64)),
                    SortKey::Format => a.format.cmp(&b.format),
                    SortKey::Category => a.category.cmp(&b.category),
                    SortKey::FileSize => a.file_size.cmp(&b.file_size),
                };
                let ord = ord.then_with(|| natural_cmp(&a.name, &b.name));
                if self.descending { ord.reverse() } else { ord }
            });
        }
        let group_of = |it: &Item| -> (usize, String) {
            match self.group {
                GroupBy::None => (0, String::new()),
                GroupBy::Category => (it.category as usize, it.category.label().to_string()),
                GroupBy::Pack => (0, format!("Pack: {}", it.pack)),
                GroupBy::Realm => match it.realms.as_slice() {
                    [] => (100, "Not seen in a level".into()),
                    [one] => (REALM_ORDER.iter().position(|r| r == one).unwrap_or(50), one.to_string()),
                    _ => (60, "Several realms".into()),
                },
                GroupBy::Atlas => match it.kind {
                    ItemKind::Sprite => (0, lib.catalog.entries[it.entry].stem.clone()),
                    ItemKind::Texture => (1, "Textures".into()),
                },
            }
        };
        if self.group == GroupBy::None || self.scope == Scope::Recent {
            return vec![Group { title: String::new(), items: hits }];
        }
        let mut groups: Vec<((usize, String), Vec<usize>)> = Vec::new();
        let mut index: HashMap<(usize, String), usize> = HashMap::new();
        for i in hits {
            let g = group_of(&lib.items[i]);
            let gi = *index.entry(g.clone()).or_insert_with(|| {
                groups.push((g, Vec::new()));
                groups.len() - 1
            });
            groups[gi].1.push(i);
        }
        groups.sort_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| natural_cmp(&a.0.1, &b.0.1)));
        groups.into_iter().map(|((_, title), items)| Group { title, items }).collect()
    }

    fn matches_kind(&self, item: &Item) -> bool {
        !matches!((self.kinds, item.is_sprite()), (KindFilter::Textures, true) | (KindFilter::Sprites, false))
    }

}

/// Compares names with embedded numbers numerically (`Atlas2` < `Atlas10`).
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let nb = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let va: u64 = std::str::from_utf8(&a[..na]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                let vb: u64 = std::str::from_utf8(&b[..nb]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                match va.cmp(&vb) {
                    std::cmp::Ordering::Equal => {
                        a = &a[na..];
                        b = &b[nb..];
                    }
                    o => return o,
                }
            }
            (Some(x), Some(y)) => match x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase()) {
                std::cmp::Ordering::Equal => {
                    a = &a[1..];
                    b = &b[1..];
                }
                o => return o,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["Atlas10", "atlas2", "Atlas1", "B", "Atlas"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["Atlas", "Atlas1", "atlas2", "Atlas10", "B"]);
    }

    #[test]
    fn size_buckets() {
        assert!(SizeFilter::Tiny.matches(64));
        assert!(SizeFilter::Small.matches(256));
        assert!(SizeFilter::Large.matches(2048));
        assert!(!SizeFilter::Medium.matches(2048));
    }

    /// Filters over the real library when an install is present.
    #[test]
    fn filters_the_install_library() {
        let Some(root) = crate::testing::game_root("items") else { return };
        let cat = Arc::new(TextureCatalog::open(&root).unwrap());
        let lib = Items::new(cat, None);
        assert!(lib.texture_count() > 100);
        assert!(lib.items.iter().any(|i| i.is_sprite()));
        let meta = HashMap::new();
        let f = Filter { kinds: KindFilter::All, group: GroupBy::None, ..Filter::default() };
        let all = f.apply(&lib, &meta, Marks::default());
        assert_eq!(all[0].items.len(), lib.items.len());
        let f = Filter { text: "uimischeart".into(), kinds: KindFilter::Sprites, ..Filter::default() };
        let g = f.apply(&lib, &meta, Marks::default());
        assert!(g.iter().flat_map(|g| &g.items).any(|&i| lib.items[i].name == "UiMiscHeart"));
        let f = Filter { format: Some("BC4".into()), group: GroupBy::None, ..Filter::default() };
        let bc4 = f.apply(&lib, &meta, Marks::default());
        assert!(bc4[0].items.iter().all(|&i| lib.items[i].format_kind == "BC4"));
        let fav = vec![lib.items[3].key.clone()];
        let f = Filter { scope: Scope::Favourites, ..Filter::default() };
        assert_eq!(f.apply(&lib, &meta, Marks { favourites: &fav, ..Marks::default() })[0].items, vec![3]);
        assert!(lib.find("UiMiscHeart").is_some());
        assert!(lib.find("CliffSh").is_some());
    }
}

//! Every texture of an install in one place: file, pack, header, logical names,
//! category, atlas sprites and where outfits and levels use it.
//!
//! [`TextureCatalog::open`] only reads headers (64 bytes plus key/values per
//! file), `ImageDefs.lua`, the atlas lua files and `OutfitDefs.json`, so it is
//! quick. Level usage needs every `Objects.level.bin` parsed; call
//! [`TextureCatalog::scan_levels`] on a background thread when you want it.

use anyhow::{Result, bail};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::Header;
use super::atlas::{self, AtlasRegion};
use super::channels::{self, Content, NameHints};
use super::defs::{ImageDef, ImageDefs};
use crate::game::install::{self, LevelInfo};
use crate::game::progress::Progress;

/// Browsing groups. Assigned from the name, the `ImageDefs.lua` section and usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Characters,
    Environment,
    Terrain,
    Effects,
    Art,
    UiAtlas,
    Interface,
    Colors,
    NoiseMasks,
    Fonts,
    Logos,
    Other,
}

impl Category {
    /// In the order they are listed: what kids and levels are made of, then the game's menus.
    pub const ALL: [Category; 12] = [
        Category::Characters,
        Category::Environment,
        Category::Terrain,
        Category::Effects,
        Category::Art,
        Category::UiAtlas,
        Category::Interface,
        Category::Colors,
        Category::NoiseMasks,
        Category::Fonts,
        Category::Logos,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Interface => "Interface",
            Category::UiAtlas => "UI atlases",
            Category::Characters => "Characters & outfits",
            Category::Environment => "Environment",
            Category::Terrain => "Terrain & materials",
            Category::Effects => "Effects & particles",
            Category::Art => "Constellations & art",
            Category::Colors => "Colour swatches",
            Category::NoiseMasks => "Noise & masks",
            Category::Fonts => "Fonts",
            Category::Logos => "Logos",
            Category::Other => "Other",
        }
    }

    /// Stable id for settings files.
    pub fn id(self) -> &'static str {
        match self {
            Category::Interface => "ui",
            Category::UiAtlas => "ui-atlas",
            Category::Characters => "characters",
            Category::Environment => "environment",
            Category::Terrain => "terrain",
            Category::Effects => "effects",
            Category::Art => "art",
            Category::Colors => "colors",
            Category::NoiseMasks => "noise",
            Category::Fonts => "fonts",
            Category::Logos => "logos",
            Category::Other => "other",
        }
    }
}

/// Where a texture is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UsageKind {
    /// A `*Tex` field of an `OutfitDefs.json` entry.
    Outfit,
    /// An outfit's `icon` sprite lives in this atlas.
    OutfitIcon,
    /// A placed object's material in a level.
    Level,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Usage {
    pub kind: UsageKind,
    /// Outfit name or level title.
    pub owner: String,
    /// `diffuseTex`, `normal`, `icon: UiOutfitX`...
    pub role: String,
    /// For level usage: the level's realm.
    pub realm: Option<&'static str>,
}

/// Usage by lower-case file stem.
#[derive(Clone, Debug, Default)]
pub struct UsageIndex {
    map: HashMap<String, BTreeSet<Usage>>,
    pub levels_scanned: usize,
}

impl UsageIndex {
    pub fn get(&self, stem: &str) -> Vec<&Usage> {
        self.map.get(&stem.to_ascii_lowercase()).map(|s| s.iter().collect()).unwrap_or_default()
    }

    pub fn add(&mut self, stem: &str, usage: Usage) {
        self.map.entry(stem.to_ascii_lowercase()).or_default().insert(usage);
    }

    pub fn has(&self, stem: &str, kind: UsageKind) -> bool {
        self.map.get(&stem.to_ascii_lowercase()).is_some_and(|s| s.iter().any(|u| u.kind == kind))
    }

    /// Realms of the levels that use the texture, in [`install::REALM_ORDER`] order.
    pub fn realms(&self, stem: &str) -> Vec<&'static str> {
        let mut r: Vec<&'static str> = self
            .map
            .get(&stem.to_ascii_lowercase())
            .map(|s| s.iter().filter_map(|u| u.realm).collect())
            .unwrap_or_default();
        r.sort_by_key(|x| install::realm_index(x));
        r.dedup();
        r
    }

    /// Outfit texture fields and icons from `OutfitDefs.json`.
    pub fn add_outfits(&mut self, json: &str, defs: &ImageDefs, regions: &HashMap<String, usize>, all: &[AtlasRegion]) {
        let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        for item in items {
            let Some(obj) = item.as_object() else { continue };
            let owner = obj.get("name").and_then(|v| v.as_str()).unwrap_or("?").to_string();
            for (key, value) in obj {
                let Some(name) = value.as_str().filter(|s| !s.is_empty()) else { continue };
                if key.ends_with("Tex") {
                    let stem = defs.resolve(name).to_string();
                    self.add(&stem, Usage { kind: UsageKind::Outfit, owner: owner.clone(), role: key.clone(), realm: None });
                } else if key == "icon"
                    && let Some(&ri) = regions.get(name)
                    && let Some(region) = all.get(ri)
                {
                    let stem = defs.resolve(&region.image).to_string();
                    self.add(
                        &stem,
                        Usage { kind: UsageKind::OutfitIcon, owner: owner.clone(), role: format!("icon {name}"), realm: None },
                    );
                }
            }
        }
    }

    /// Material textures of every placed object in `levels`. Unreadable levels are skipped.
    pub fn add_levels(&mut self, levels: &[LevelInfo], defs: &ImageDefs, progress: Option<&Progress>) {
        if let Some(p) = progress {
            p.set_stage("Scanning levels", levels.len());
        }
        for info in levels {
            if progress.is_some_and(|p| p.is_cancelled()) {
                return;
            }
            if let Ok(level) = crate::game::level::Level::load(info) {
                for obj in &level.objects {
                    let p = &obj.params;
                    for (role, tex) in
                        [("diffuse", &p.diffuse1), ("diffuse 2", &p.diffuse2), ("normal", &p.normal), ("light", &p.light)]
                    {
                        if let Some(name) = tex.as_deref().filter(|s| !s.is_empty()) {
                            let stem = defs.resolve(name).to_string();
                            self.add(
                                &stem,
                                Usage {
                                    kind: UsageKind::Level,
                                    owner: info.title.clone(),
                                    role: role.to_string(),
                                    realm: Some(info.realm),
                                },
                            );
                        }
                    }
                }
                self.levels_scanned += 1;
            }
            if let Some(p) = progress {
                p.step();
            }
        }
    }
}

/// One `.ktx` file.
#[derive(Clone, Debug)]
pub struct TextureEntry {
    /// File name without `.ktx`.
    pub stem: String,
    pub path: PathBuf,
    /// The asset pack folder (`initial`, `images`, ...).
    pub pack: String,
    /// Folder inside `Data/Images`, e.g. `Bin/BC/UI`.
    pub folder: String,
    pub file_size: u64,
    pub header: Option<Header>,
    /// Why the header could not be read.
    pub error: Option<String>,
    /// Logical names from `ImageDefs.lua`.
    pub names: Vec<String>,
    /// `ImageDefs.lua` section of the first definition.
    pub section: String,
    pub category: Category,
    /// Content guess from name, format and definition (no pixels).
    pub content: Content,
    /// Number of atlas sprites cut from this texture.
    pub sprite_count: usize,
}

impl TextureEntry {
    pub fn width(&self) -> u32 {
        self.header.as_ref().map(|h| h.width).unwrap_or(0)
    }

    pub fn height(&self) -> u32 {
        self.header.as_ref().map(|h| h.height).unwrap_or(0)
    }

    pub fn format_label(&self) -> String {
        self.header.as_ref().map(Header::format_label).unwrap_or_else(|| "?".into())
    }
}

pub struct TextureCatalog {
    /// The `data/assets` folder.
    pub assets: PathBuf,
    pub entries: Vec<TextureEntry>,
    pub defs: ImageDefs,
    pub regions: Vec<AtlasRegion>,
    pub usage: UsageIndex,
    by_stem: HashMap<String, usize>,
    region_by_name: HashMap<String, usize>,
}

impl TextureCatalog {
    /// Indexes the install at `root` (install folder, `data` or `data/assets`).
    pub fn open(root: &Path) -> Result<Self> {
        let assets = install::assets_dir(root);
        if !assets.is_dir() {
            bail!("{} has no data/assets folder", root.display());
        }
        let resources = assets.join("initial/Data/Resources");
        let defs = ImageDefs::load(&resources.join("ImageDefs.lua"));
        let regions = atlas::load_regions(&resources);
        let mut region_by_name = HashMap::new();
        for (i, r) in regions.iter().enumerate() {
            region_by_name.entry(r.name.clone()).or_insert(i);
        }
        let mut usage = UsageIndex::default();
        if let Ok(json) = std::fs::read_to_string(resources.join("OutfitDefs.json")) {
            usage.add_outfits(&json, &defs, &region_by_name, &regions);
        }

        let mut files = Vec::new();
        collect_ktx(&assets, &mut files);
        files.sort();
        let mut entries = Vec::with_capacity(files.len());
        for path in files {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(str::to_string) else { continue };
            let rel = path.strip_prefix(&assets).unwrap_or(&path);
            let mut comps = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
            let pack = comps.next().unwrap_or_default();
            let mut rest: Vec<String> = comps.collect();
            rest.pop();
            let folder = match rest.iter().position(|c| c == "Images") {
                Some(i) => rest[i + 1..].join("/"),
                None => rest.join("/"),
            };
            let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let (header, error) = match Header::read(&path) {
                Ok(h) => (Some(h), None),
                Err(e) => (None, Some(format!("{e:#}"))),
            };
            entries.push(TextureEntry {
                stem,
                path,
                pack,
                folder,
                file_size,
                header,
                error,
                names: Vec::new(),
                section: String::new(),
                category: Category::Other,
                content: Content::Color,
                sprite_count: 0,
            });
        }
        let mut cat = TextureCatalog { assets, entries, defs, regions, usage, by_stem: HashMap::new(), region_by_name };
        cat.reindex();
        Ok(cat)
    }

    /// Rebuilds lookups, names, sprite counts and categories (after usage changes).
    pub fn reindex(&mut self) {
        self.by_stem.clear();
        for (i, e) in self.entries.iter().enumerate() {
            let key = e.stem.to_ascii_lowercase();
            // Files in `initial` win over other packs, as in the game.
            match self.by_stem.get(&key) {
                Some(&j) if self.entries[j].pack == "initial" => {}
                _ => {
                    self.by_stem.insert(key, i);
                }
            }
        }
        let mut sprite_counts: HashMap<String, usize> = HashMap::new();
        for r in &self.regions {
            *sprite_counts.entry(self.defs.resolve(&r.image).to_ascii_lowercase()).or_default() += 1;
        }
        for e in &mut self.entries {
            let defs: Vec<&ImageDef> = self.defs.for_file(&e.stem);
            e.names = defs.iter().map(|d| d.name.clone()).collect();
            e.names.dedup();
            e.section = defs.first().map(|d| d.section.clone()).unwrap_or_default();
            e.sprite_count = sprite_counts.get(&e.stem.to_ascii_lowercase()).copied().unwrap_or(0);
            let single = e.header.as_ref().and_then(|h| h.format).is_some_and(|f| f.is_single_channel());
            let def_normal = defs.iter().any(|d| d.is_normal()).then_some(true);
            e.content = channels::classify(&e.stem, single, def_normal, None);
            e.category = categorize(e, &self.usage);
        }
    }

    /// Adds level usage (slow: parses every level) and re-categorises.
    pub fn scan_levels(&mut self, levels: &[LevelInfo], progress: Option<&Progress>) {
        let mut usage = std::mem::take(&mut self.usage);
        usage.add_levels(levels, &self.defs, progress);
        self.usage = usage;
        self.reindex();
    }

    /// Replaces the usage index (e.g. one built on another thread) and re-categorises.
    pub fn set_usage(&mut self, usage: UsageIndex) {
        self.usage = usage;
        self.reindex();
    }

    /// A texture by file stem or logical name (case-insensitive).
    pub fn find(&self, name: &str) -> Option<&TextureEntry> {
        self.index_of(name).map(|i| &self.entries[i])
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        let key = name.strip_suffix(".ktx").unwrap_or(name);
        self.by_stem
            .get(&key.to_ascii_lowercase())
            .or_else(|| self.by_stem.get(&self.defs.resolve(key).to_ascii_lowercase()))
            .or_else(|| {
                let d = self.defs.defs.iter().find(|d| d.name.eq_ignore_ascii_case(key))?;
                self.by_stem.get(&d.file_stem.to_ascii_lowercase())
            })
            .copied()
    }

    /// A sprite by name and the index of its atlas texture.
    pub fn sprite(&self, name: &str) -> Option<(&AtlasRegion, Option<usize>)> {
        let r = self
            .region_by_name
            .get(name)
            .map(|&i| &self.regions[i])
            .or_else(|| self.regions.iter().find(|r| r.name.eq_ignore_ascii_case(name)))?;
        Some((r, self.atlas_of(r)))
    }

    /// The texture a sprite is cut from.
    pub fn atlas_of(&self, region: &AtlasRegion) -> Option<usize> {
        self.index_of(&region.image)
    }

    /// Sprites cut from the texture at `entry`.
    pub fn sprites_of(&self, entry: usize) -> Vec<&AtlasRegion> {
        let Some(e) = self.entries.get(entry) else { return Vec::new() };
        self.regions.iter().filter(|r| self.defs.resolve(&r.image).eq_ignore_ascii_case(&e.stem)).collect()
    }

    pub fn usage_of(&self, entry: &TextureEntry) -> Vec<&Usage> {
        self.usage.get(&entry.stem)
    }
}

fn collect_ktx(root: &Path, out: &mut Vec<PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ktx")) {
                out.push(p);
            }
        }
    }
}

const TERRAIN_WORDS: &[&str] =
    &["cliff", "soil", "sand", "snow", "rock", "grass", "glacier", "paintstroke", "brushstroke", "wall", "tile", "wood", "stone", "brick", "metal", "gold", "pebble", "crack"];
const EFFECT_WORDS: &[&str] = &[
    "particle", "fx", "ember", "aura", "glow", "bloom", "cloud", "caustic", "flame", "ray", "spark", "lightning",
    "waterfall", "foam", "heat", "shout", "rainbow", "portal", "starfield", "nebula", "smoke", "trail", "wisp",
];

/// Picks a [`Category`] for a texture.
pub fn categorize(e: &TextureEntry, usage: &UsageIndex) -> Category {
    let stem = e.stem.as_str();
    let l = stem.to_ascii_lowercase();
    let sec = e.section.to_ascii_lowercase();
    let has = |w: &str| l.contains(w);
    let starts_ui = l.starts_with("ui") || l.starts_with("social_");

    if sec == "fonts" || l.contains("font") {
        return Category::Fonts;
    }
    if has("logo") || sec == "logos" {
        return Category::Logos;
    }
    if has("atlas") {
        if starts_ui || has("emotes") {
            return Category::UiAtlas;
        }
        if has("spirit") {
            return Category::Characters;
        }
        return Category::Effects;
    }
    if sec == "colors" {
        return Category::Colors;
    }
    if has("constellationimage") || has("mural") || l.starts_with("story") || l.starts_with("go") && !has("gold") {
        return Category::Art;
    }
    if starts_ui || l.starts_with("handy") {
        return Category::Interface;
    }
    let outfit = usage.has(stem, UsageKind::Outfit);
    if outfit
        || l.starts_with("char")
        || l.starts_with("attrib")
        || l.starts_with("mask_")
        || l.starts_with("avatar")
        || l.starts_with("pattern_")
        || has("hair")
        || has("feather")
        || has("fabric")
    {
        return Category::Characters;
    }
    if sec == "materials normals" || TERRAIN_WORDS.iter().any(|w| has(w)) && NameHints::from_name(stem).normal {
        return Category::Terrain;
    }
    if matches!(sec.as_str(), "mask" | "noise" | "normal") || has("noise") {
        return Category::NoiseMasks;
    }
    if EFFECT_WORDS.iter().any(|w| has(w)) && !usage.has(stem, UsageKind::Level) {
        return Category::Effects;
    }
    if TERRAIN_WORDS.iter().any(|w| has(w)) {
        return Category::Terrain;
    }
    if usage.has(stem, UsageKind::Level) || sec == "levels" || l.starts_with("orbit") || has("storm") {
        return Category::Environment;
    }
    if EFFECT_WORDS.iter().any(|w| has(w)) || sec == "core" {
        return Category::Effects;
    }
    if has("mask") || has("sdf") {
        return Category::NoiseMasks;
    }
    Category::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(stem: &str, section: &str) -> TextureEntry {
        TextureEntry {
            stem: stem.into(),
            path: PathBuf::new(),
            pack: "initial".into(),
            folder: String::new(),
            file_size: 0,
            header: None,
            error: None,
            names: vec![],
            section: section.into(),
            category: Category::Other,
            content: Content::Color,
            sprite_count: 0,
        }
    }

    #[test]
    fn categories_from_names_and_sections() {
        let u = UsageIndex::default();
        assert_eq!(categorize(&entry("UIPackedAtlas3", ""), &u), Category::UiAtlas);
        assert_eq!(categorize(&entry("ParticleAtlas", ""), &u), Category::Effects);
        assert_eq!(categorize(&entry("Arial32", "FONTS"), &u), Category::Fonts);
        assert_eq!(categorize(&entry("CharRampS10", ""), &u), Category::Characters);
        assert_eq!(categorize(&entry("CliffSh", "MATERIALS NORMALS"), &u), Category::Terrain);
        assert_eq!(categorize(&entry("BlueD1", "COLORS"), &u), Category::Colors);
        assert_eq!(categorize(&entry("PerlinNoise2D", "Noise"), &u), Category::NoiseMasks);
        assert_eq!(categorize(&entry("ConstellationImageAP02", ""), &u), Category::Art);
        assert_eq!(categorize(&entry("UiMiscCircle", ""), &u), Category::Interface);
        assert_eq!(categorize(&entry("TGCLogoFlat", ""), &u), Category::Logos);
        assert_eq!(categorize(&entry("Mystery", ""), &u), Category::Other);
        let mut u = UsageIndex::default();
        u.add("Mystery", Usage { kind: UsageKind::Level, owner: "Dawn".into(), role: "diffuse".into(), realm: Some("Isle of Dawn") });
        assert_eq!(categorize(&entry("Mystery", ""), &u), Category::Environment);
        assert_eq!(u.realms("mystery"), vec!["Isle of Dawn"]);
    }

    #[test]
    fn outfit_usage() {
        let defs = ImageDefs::parse(r#"resourcedef "Image" "Ramp" { source = "CharRampX.png" }"#);
        let regions = vec![AtlasRegion { name: "UiIcon".into(), image: "UIPackedAtlas2".into(), uv: [0.0; 4], color: None, group: "g".into() }];
        let by_name: HashMap<String, usize> = [("UiIcon".to_string(), 0)].into();
        let mut u = UsageIndex::default();
        u.add_outfits(
            r#"[{"name":"Cape1","diffuseTex":"Ramp","maskTex":"","icon":"UiIcon"}, 5, {"name":"X","normTex":"FooSh"}]"#,
            &defs,
            &by_name,
            &regions,
        );
        assert_eq!(u.get("CharRampX").len(), 1);
        assert_eq!(u.get("charrampx")[0].role, "diffuseTex");
        assert!(u.has("UIPackedAtlas2", UsageKind::OutfitIcon));
        assert!(u.has("FooSh", UsageKind::Outfit));
        u.add_outfits("not json", &defs, &by_name, &regions);
    }
}

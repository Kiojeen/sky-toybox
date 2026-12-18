//! The items a player can place, from the install's own table.

use anyhow::{Result, ensure};
use data::scene::MapSurface;
use data::world::source::{read_list, resources_dir, words};
use data::world::strings::Strings;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Shelves of the item browser. The game sorts its items into 27 narrower ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shelf {
    Seats,
    Tables,
    Beds,
    Furniture,
    Lights,
    Soft,
    Walls,
    Plants,
    Plushies,
    Small,
    Large,
    Games,
}

impl Shelf {
    pub const ALL: [Shelf; 12] = [
        Self::Seats,
        Self::Tables,
        Self::Beds,
        Self::Furniture,
        Self::Lights,
        Self::Soft,
        Self::Walls,
        Self::Plants,
        Self::Plushies,
        Self::Small,
        Self::Large,
        Self::Games,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Seats => "Seats",
            Self::Tables => "Tables",
            Self::Beds => "Beds and baths",
            Self::Furniture => "Furniture",
            Self::Lights => "Lights and fires",
            Self::Soft => "Rugs and pillows",
            Self::Walls => "On walls",
            Self::Plants => "Plants",
            Self::Plushies => "Plushies",
            Self::Small => "Small things",
            Self::Large => "Large things",
            Self::Games => "Music and games",
        }
    }

    /// `None` for the shelf the game does not show.
    fn of(category: &str) -> Option<Self> {
        Some(match category {
            "Hidden" => return None,
            "Chairs" => Self::Seats,
            "Tables" | "Counters" => Self::Tables,
            "Beds" | "Bathing" => Self::Beds,
            "Storage" | "Furniture" | "Cooking" => Self::Furniture,
            "LightsLarge" | "LightsSmall" | "FlameLarge" | "FlameSmall" => Self::Lights,
            "Pillows" | "Rugs" => Self::Soft,
            "WallMounted" => Self::Walls,
            "Plants" => Self::Plants,
            "Plushies" => Self::Plushies,
            "MiscellaneousLarge" | "SpecialLarge" => Self::Large,
            "InstrumentLarge" | "ChallengeTool" | "ChallengeGoal" | "ChallengeGoalDependency" => Self::Games,
            // "SmallDecorations", "MiscellaneousSmall", "SpecialSmall" and whatever
            // a later version of the game adds.
            _ => Self::Small,
        })
    }
}

/// One placeable item.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// What layouts call it, e.g. `CharSkyKid_Prop_TeaTable`.
    pub id: String,
    /// What levels call it, e.g. `TeaTable`.
    pub def: String,
    pub title: String,
    pub shelf: Shelf,
    /// What one of it takes from a place's points.
    pub points: u32,
    /// How many of it fit in one place without and with upgrades of the item.
    pub copies: u32,
    pub most: u32,
    pub mesh: String,
    /// Size of the mesh in level units, by axis.
    pub scale: [f32; 3],
    pub texture: String,
    /// The texture that colours the first one, see `MapMeshPlacement::paint_tex`.
    pub paint: Option<String>,
    pub surface: MapSurface,
    /// How far above its spot the item is drawn, in level units.
    pub lift: f32,
    /// How far under its spot the item hangs, in level units.
    pub hangs: f32,
    /// The turn it starts with, degrees about X, Y and Z.
    pub turn: [f32; 3],
    /// May lean; the rest only turn about the vertical.
    pub leans: bool,
    /// Can be stretched: only the building blocks.
    pub stretches: bool,
    /// Has to stand in water.
    pub water: bool,
    /// Has to stand on the ground.
    pub floor: bool,
    /// Goes on a wall. Such items are modelled lying on their back, with the top edge towards +Z.
    pub wall: bool,
    /// Items face -Z before they are turned, and those who place them. These face away.
    pub away: bool,
    /// Can be dyed in the game.
    pub dyes: bool,
    /// Levels and realms whose shrines lend it to everyone.
    pub free_levels: Vec<String>,
    pub free_realms: Vec<String>,
}

impl Item {
    /// Stands for an item this copy of the game does not have.
    pub fn unknown() -> Self {
        Self {
            id: String::new(),
            def: String::new(),
            title: String::new(),
            shelf: Shelf::Small,
            points: 0,
            copies: 0,
            most: 0,
            mesh: String::new(),
            scale: [1.0; 3],
            texture: String::new(),
            paint: None,
            surface: MapSurface::Opaque,
            lift: 0.0,
            hangs: 0.0,
            turn: [0.0; 3],
            leans: true,
            stretches: true,
            water: false,
            floor: false,
            wall: false,
            away: false,
            dyes: false,
            free_levels: Vec::new(),
            free_realms: Vec::new(),
        }
    }

    /// The game's list has a few items that no place takes.
    pub fn can_place(&self) -> bool {
        self.most > 0
    }

    /// Whether the shrine in `level` lends it.
    pub fn is_free_in(&self, level: &str) -> bool {
        let realm = realm_of(level);
        self.free_levels.iter().any(|l| l == level) || self.free_realms.iter().any(|r| r.eq_ignore_ascii_case(realm))
    }
}

/// The realm word at the start of a level's name: `Rain_BaseCamp` is in `Rain`.
fn realm_of(level: &str) -> &str {
    let word = level.split('_').next().unwrap_or(level);
    ["Dawn", "Prairie", "Rain", "Sunset", "Dusk", "Night", "Storm"].into_iter().find(|r| word.starts_with(r)).unwrap_or(word)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Raw {
    name: String,
    outfit_name: String,
    mesh: String,
    scale: Vec<f32>,
    #[serde(rename = "diffuse1Tex")]
    diffuse: String,
    #[serde(rename = "diffuse2Tex")]
    paint: String,
    shader: String,
    category: String,
    volume: u32,
    shared_space_default_count: u32,
    shared_space_placement_count: u32,
    #[serde(rename = "yOffset")]
    lift: f32,
    hang_offset: f32,
    placement_rot_offset: Option<Vec<f32>>,
    allow_roll: Option<bool>,
    allow_scale: bool,
    requires_water: bool,
    force_floor: bool,
    face_down: Option<bool>,
    face_away: Option<bool>,
    dyeable_primary: bool,
    dyeable_secondary: bool,
    shared_space_free_in_levels: Option<Vec<String>>,
    shared_space_free_in_realms: Option<Vec<String>>,
}

/// Every placeable item, in the order of the shelves.
#[derive(Clone, Debug, Default)]
pub struct Items {
    list: Vec<Item>,
    by_id: HashMap<String, usize>,
    by_def: HashMap<String, usize>,
}

impl Items {
    pub fn load(root: &Path, strings: &Strings) -> Result<Self> {
        let raw: Vec<Raw> = read_list(&resources_dir(root).join("PlaceableDefs.json"))?;
        let out = Self::build(raw, |id| strings.prop_name(id));
        ensure!(!out.list.is_empty(), "the game's list of placeable items is empty");
        Ok(out)
    }

    fn build(raw: Vec<Raw>, named: impl Fn(&str) -> Option<String>) -> Self {
        let mut list: Vec<Item> = raw.into_iter().filter_map(|r| item(r, &named)).collect();
        // Two items of one name are told apart by a number.
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        for it in &list {
            *seen.entry(it.title.clone()).or_default() += 1;
        }
        let mut nth: BTreeMap<String, u32> = BTreeMap::new();
        for it in &mut list {
            if seen.get(&it.title).is_some_and(|n| *n > 1) {
                let n = nth.entry(it.title.clone()).or_default();
                *n += 1;
                it.title = format!("{} {n}", it.title);
            }
        }
        list.sort_by(|a, b| a.shelf.cmp(&b.shelf).then_with(|| a.title.cmp(&b.title)));
        let by_id = list.iter().enumerate().map(|(i, it)| (it.id.clone(), i)).collect();
        let by_def = list.iter().enumerate().map(|(i, it)| (it.def.clone(), i)).collect();
        Self { list, by_id, by_def }
    }

    /// Everything the list names, also items that can be carried but not placed.
    pub fn all(&self) -> &[Item] {
        &self.list
    }

    /// By the name layouts use.
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.by_id.get(id).map(|&i| &self.list[i])
    }

    /// By the name levels use.
    pub fn by_def(&self, def: &str) -> Option<&Item> {
        self.by_def.get(def).map(|&i| &self.list[i])
    }

    /// A list for tests, without the game: name, shelf word of the game, points and copies.
    pub fn sample(rows: &[(&str, &str, u32, u32)]) -> Self {
        let raw = rows
            .iter()
            .map(|(name, category, points, copies)| Raw {
                name: (*name).into(),
                outfit_name: format!("Item_{name}"),
                mesh: format!("Mesh_{name}"),
                category: (*category).into(),
                volume: *points,
                shared_space_default_count: *copies,
                shared_space_placement_count: *copies,
                ..Raw::default()
            })
            .collect();
        Self::build(raw, |_| None)
    }
}

fn item(r: Raw, named: &impl Fn(&str) -> Option<String>) -> Option<Item> {
    let shelf = Shelf::of(&r.category)?;
    if r.name.is_empty() || r.outfit_name.is_empty() || r.mesh.is_empty() {
        return None;
    }
    let scale = match r.scale[..] {
        [s] => [s; 3],
        [x, y, z] => [x, y, z],
        _ => [1.0; 3],
    };
    let sound = |v: f32| v.is_finite() && v > 0.0;
    let three = |v: &Option<Vec<f32>>| v.as_deref().and_then(|v| <[f32; 3]>::try_from(v).ok()).unwrap_or_default();
    let (a, b) = (r.shared_space_default_count, r.shared_space_placement_count);
    Some(Item {
        title: named(&r.outfit_name).unwrap_or_else(|| plain_title(&r.name)),
        id: r.outfit_name,
        def: r.name,
        shelf,
        points: r.volume,
        copies: a.min(b),
        most: a.max(b),
        mesh: r.mesh,
        scale: if scale.into_iter().all(sound) { scale } else { [1.0; 3] },
        surface: surface_of(&r.shader),
        texture: if r.diffuse.is_empty() { "White".into() } else { r.diffuse },
        paint: Some(r.paint).filter(|t| !t.is_empty() && t != "White"),
        lift: if r.lift.is_finite() { r.lift } else { 0.0 },
        hangs: if r.hang_offset.is_finite() { r.hang_offset } else { 0.0 },
        turn: three(&r.placement_rot_offset),
        leans: r.allow_roll.unwrap_or(true),
        stretches: r.allow_scale,
        water: r.requires_water,
        floor: r.force_floor,
        // The middle of the snowman has the mark too, and goes on its lower part.
        wall: shelf == Shelf::Walls || r.face_down.unwrap_or(false) && r.category != "SmallDecorations",
        away: r.face_away.unwrap_or(false),
        dyes: r.dyeable_primary || r.dyeable_secondary,
        free_levels: r.shared_space_free_in_levels.unwrap_or_default(),
        free_realms: r.shared_space_free_in_realms.unwrap_or_default(),
    })
}

/// Glass, cloth prints and cut-out paintings are drawn see-through.
fn surface_of(shader: &str) -> MapSurface {
    if shader.contains("AlphaTest") || shader.contains("AlphaDepth") {
        MapSurface::Cutout
    } else if shader.contains("Alpha") || shader.contains("Bubble") {
        MapSurface::Blended
    } else {
        MapSurface::Opaque
    }
}

/// `AP10Pillow_01` as a person would say it: "Pillow". The season number and the count say
/// nothing to a reader; equal names are numbered later.
fn plain_title(def: &str) -> String {
    let rest = match def.strip_prefix("AP") {
        Some(r) if r.len() > 2 && r.as_bytes()[..2].iter().all(u8::is_ascii_digit) => r.trim_start_matches(|c: char| c.is_ascii_digit()),
        _ => def,
    };
    let rest = rest.trim_start_matches('_');
    let cut = rest.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_');
    let mut out = String::new();
    for w in words(if cut.is_empty() { rest } else { cut }).split(' ') {
        // The season number again, in the middle of a name.
        if !out.is_empty() && w.strip_prefix("AP").is_some_and(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        if out.is_empty() {
            let mut c = w.chars();
            out.extend(c.next().into_iter().flat_map(char::to_uppercase));
            out.push_str(&c.as_str().to_lowercase());
        } else {
            out.push(' ');
            // A lone letter tells variants apart: "Pillow A".
            out.push_str(&if w.chars().count() == 1 { w.to_uppercase() } else { w.to_lowercase() });
        }
    }
    if out.is_empty() { def.to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_plain_and_unique() {
        assert_eq!(plain_title("AP10Pillow_01"), "Pillow");
        assert_eq!(plain_title("StoneDiningTable"), "Stone dining table");
        assert_eq!(plain_title("RugSmall_AP23Cellist"), "Rug small cellist");
        assert_eq!((plain_title("DecorPillowA").as_str(), plain_title("123").as_str()), ("Decor pillow A", "123"));
        let items = Items::sample(&[("AP10Pillow_01", "Pillows", 4, 3), ("AP10Pillow_02", "Pillows", 4, 3), ("Secret", "Hidden", 1, 1)]);
        let titles: Vec<&str> = items.all().iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Pillow 1", "Pillow 2"]);
        assert!(items.get("Item_AP10Pillow_02").is_some() && items.by_def("Secret").is_none());
    }

    #[test]
    fn shrines_lend_by_level_and_realm() {
        let mut it = Items::sample(&[("Tent", "SpecialLarge", 10, 1)]).all()[0].clone();
        it.free_realms = vec!["rain".into()];
        it.free_levels = vec!["DayHubCave".into()];
        assert!(it.is_free_in("Rain_BaseCamp") && it.is_free_in("DayHubCave") && !it.is_free_in("Skyway"));
        assert!(Items::sample(&[("Odd", "SomethingNew", 1, 1)]).all()[0].shelf == Shelf::Small);
    }

    #[test]
    fn the_install_has_its_items() {
        let Some(root) = data::testing::game_root("the_install_has_its_items") else { return };
        let strings = Strings::load(&root, "Base").unwrap();
        let items = Items::load(&root, &strings).unwrap();
        assert!(items.all().len() > 400);
        assert!(Shelf::ALL.iter().all(|s| items.all().iter().any(|i| i.shelf == *s)));
        assert!(items.all().iter().all(|i| i.points >= 1 && i.copies <= i.most && !i.title.is_empty()));
        let mut titles: Vec<&str> = items.all().iter().map(|i| i.title.as_str()).collect();
        titles.sort();
        let n = titles.len();
        titles.dedup();
        assert_eq!(titles.len(), n, "two items share a name");
        let table = items.by_def("StoneTableSmall").unwrap();
        assert_eq!((table.shelf, items.get(&table.id)), (Shelf::Tables, Some(table)));
        let on_wall = |def: &str| items.by_def(def).unwrap().wall;
        assert!(on_wall("HangingMask") && on_wall("StoneWallSconce") && !on_wall("SnowmanBodyMedium") && !table.wall);
        assert!(items.by_def("PianoUpright").unwrap().away && !table.away);
        assert!(items.all().iter().filter(|i| i.paint.is_some()).count() > 300, "most items have their colours in a second texture");
    }

    /// Every item is drawn with a mesh and textures that exist, and nearly all of those with a second
    /// texture have the fourth set of coordinates to read it at. Three meshes have none, and the game
    /// reads such a texture at its corner.
    #[test]
    fn every_item_has_what_it_is_drawn_with() {
        let Some(root) = data::testing::game_root("every_item_has_what_it_is_drawn_with") else { return };
        let strings = Strings::load(&root, "Base").unwrap();
        let items = Items::load(&root, &strings).unwrap();
        let catalog = data::kid::catalog::AssetCatalog::load(&root).unwrap();
        let (mut meshes, mut missing, mut corner) = (0, Vec::new(), Vec::new());
        for it in items.all() {
            let Some(mesh) = catalog.load_mesh(&it.mesh) else {
                missing.push(format!("{}: no mesh {}", it.title, it.mesh));
                continue;
            };
            let Ok(mesh) = mesh else {
                missing.push(format!("{}: mesh {} does not load", it.title, it.mesh));
                continue;
            };
            meshes += 1;
            for tex in std::iter::once(&it.texture).chain(&it.paint) {
                if tex != "White" && catalog.resolve_image_path(tex).is_none() {
                    missing.push(format!("{}: no texture {tex}", it.title));
                }
            }
            let fourth = mesh.uv3.len() == mesh.positions.len() && mesh.uv3.iter().any(|u| u.length_squared() > 1e-6);
            if it.paint.is_some() && !fourth {
                corner.push(it.title.clone());
            }
        }
        eprintln!("{meshes} of {} items have their mesh; {} problems: {missing:?}; read at the corner: {corner:?}", items.all().len(), missing.len());
        assert!(missing.len() < 3, "{} problems:\n{}", missing.len(), missing.join("\n"));
        assert!(corner.len() < 6, "{corner:?}");
    }
}

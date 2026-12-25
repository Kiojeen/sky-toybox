//! Finding a Sky install and indexing it: resolves mesh/image resource names to
//! files and lists the levels in the order players meet them.
//!
//! Folder layout of an install:
//! `<install>/data/assets/<pack>/...`, where `<pack>` is `initial`, `meshes`,
//! `images`, `dawn`, `prairie`, ... Each pack may hold `Data/Levels/<Level>/`
//! (`Objects.level.bin`, `BstBaked.meshes`) and `Data/Resources/*.lua`.
//! Users may point at the install root, its `data` folder or `data/assets`;
//! [`assets_dir`] accepts all three.

use anyhow::{Result, bail};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Steam's folder name for the game.
pub const STEAM_FOLDER: &str = "Sky Children of the Light";

/// Folders that sit under a Sky `data/assets` directory. At least four of these
/// plus `initial/Data` must exist for a folder to count as Sky's assets.
pub const ASSET_MARKERS: &[&str] = &[
    "initial", "images", "meshes", "audioExtra", "dawn", "dusk", "night", "prairie", "rain", "storm", "sunset",
];

/// Levels whose `Objects.level.bin` is smaller than this are empty stubs.
const STUB_LEVEL_BYTES: u64 = 8 * 1024;

/// Returns `<install>/data/assets` for an install root, a `data` folder or the
/// assets folder itself. Paths that match none of these get `<path>/data/assets`.
pub fn assets_dir(root: &Path) -> PathBuf {
    if crate::files::is_dir(root.join("initial")) {
        return root.to_path_buf();
    }
    let via_data = root.join("data").join("assets");
    if crate::files::is_dir(&via_data) {
        return via_data;
    }
    if crate::files::is_dir(root.join("assets").join("initial")) {
        return root.join("assets");
    }
    via_data
}

/// Same as [`assets_dir`]; the name Sky Kid Studio used.
pub fn resolve_assets_dir(root: &Path) -> PathBuf {
    assets_dir(root)
}

/// True when `root` (an install, its `data` folder or `data/assets`) holds Sky's assets.
pub fn looks_like_sky_assets(root: &Path) -> bool {
    let assets = assets_dir(root);
    let found = ASSET_MARKERS.iter().filter(|m| crate::files::is_dir(assets.join(m))).count();
    found >= 4 && crate::files::is_dir(assets.join("initial").join("Data"))
}

/// The install root for a folder the user picked: `.../data/assets` and `.../data`
/// map back to the folder that contains `data`. Anything else is returned as is.
pub fn resolve_install_root(chosen: &Path) -> PathBuf {
    if looks_like_sky_assets(chosen) {
        let name = |p: &Path| p.file_name().and_then(|s| s.to_str()).map(str::to_ascii_lowercase);
        if name(chosen).as_deref() == Some("assets")
            && let Some(data) = chosen.parent()
            && name(data).as_deref() == Some("data")
            && let Some(install) = data.parent()
        {
            return install.to_path_buf();
        }
        if name(chosen).as_deref() == Some("data")
            && crate::files::is_dir(chosen.join("assets"))
            && let Some(install) = chosen.parent()
        {
            return install.to_path_buf();
        }
    }
    chosen.to_path_buf()
}

/// Extra Steam library roots listed in `<steam>/steamapps/libraryfolders.vdf`.
pub fn steam_library_folders(steam_root: &Path) -> Vec<PathBuf> {
    let Ok(text) = crate::files::read_to_string(steam_root.join("steamapps/libraryfolders.vdf")) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('"').filter(|s| !s.trim().is_empty());
            (parts.next()?.trim() == "path").then(|| parts.next()).flatten()
        })
        .map(|p| PathBuf::from(p.replace("\\\\", "\\")))
        .collect()
}

/// Places a Sky install usually lives, most likely first: `$SKY_PATH`, Steam on
/// Linux (native, `~/.steam`, Flatpak) and every library its `libraryfolders.vdf`
/// lists, Steam on Windows and macOS, common Windows library drives and the
/// Microsoft Store package folder. Candidates are not checked for existence.
pub fn default_install_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let env = |key: &str| std::env::var_os(key).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());

    // Explicit override, mostly for tests and unusual installs.
    if let Some(p) = env("SKY_PATH") {
        // A folder with the packages of the Android version works as well.
        let packages = super::apk::packages_in(&p);
        let packed = if packages.is_empty() { None } else { super::apk::mount(&packages).inspect_err(|e| eprintln!("{e:#}")).ok() };
        out.push(packed.unwrap_or(p));
    }

    let mut steam_roots = Vec::new();
    if let Some(home) = env("HOME") {
        steam_roots.push(home.join(".local/share/Steam"));
        steam_roots.push(home.join(".steam/steam"));
        steam_roots.push(home.join(".steam/root"));
        steam_roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        steam_roots.push(home.join(".var/app/com.valvesoftware.Steam/data/Steam"));
        steam_roots.push(home.join("Library/Application Support/Steam"));
    }
    for key in ["ProgramFiles(x86)", "ProgramFiles", "PROGRAMFILES(X86)", "PROGRAMFILES"] {
        if let Some(root) = env(key) {
            steam_roots.push(root.join("Steam"));
        }
    }
    if let Some(local) = env("LOCALAPPDATA") {
        steam_roots.push(local.join("Steam"));
    }
    if let Some(user) = env("USERPROFILE") {
        steam_roots.push(user.join("AppData/Local/Steam"));
    }
    for steam in &steam_roots {
        out.push(steam.join("steamapps/common").join(STEAM_FOLDER));
        for lib in steam_library_folders(steam) {
            out.push(lib.join("steamapps/common").join(STEAM_FOLDER));
        }
    }

    if cfg!(windows) {
        for drive in ["C", "D", "E", "F"] {
            out.push(PathBuf::from(format!("{drive}:/SteamLibrary/steamapps/common")).join(STEAM_FOLDER));
        }
    }
    if let Some(user) = env("USERPROFILE") {
        // Microsoft Store layout.
        out.push(user.join("AppData/Local/Packages/thatgamecompany.Sky_9e6e8c5xh8z2e/LocalCache/Local/Sky"));
    }

    // Keep priority order (earlier entries win); only drop exact repeats.
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

/// The first usable install: `preferred` when it holds Sky's assets, otherwise
/// the first of [`default_install_candidates`] that does.
pub fn find_install(preferred: Option<&Path>) -> Option<PathBuf> {
    preferred
        .filter(|p| looks_like_sky_assets(p))
        .map(Path::to_path_buf)
        .or_else(|| default_install_candidates().into_iter().find(|p| looks_like_sky_assets(p)))
}

/// An indexed install: every `.mesh` and `.ktx` by name, plus the level list.
pub struct GameInstall {
    /// The `data/assets` folder.
    pub assets: PathBuf,
    meshes: HashMap<String, PathBuf>,
    images: HashMap<String, PathBuf>,
    mesh_sources: HashMap<String, String>,
    image_sources: HashMap<String, String>,
    pub levels: Vec<LevelInfo>,
    /// `ShaderDefs.lua`: what the shaders a level names do with their parameters.
    pub shaders: super::shaders::ShaderDefs,
}

#[derive(Clone, Debug)]
pub struct LevelInfo {
    /// Folder name, e.g. `CandleSpace`.
    pub id: String,
    /// Player-facing name, e.g. `Home`.
    pub title: String,
    /// One of [`REALM_ORDER`].
    pub realm: &'static str,
    /// The level folder (holds `Objects.level.bin` and usually `BstBaked.meshes`).
    pub dir: PathBuf,
}

impl LevelInfo {
    pub fn objects_path(&self) -> PathBuf {
        self.dir.join("Objects.level.bin")
    }

    /// `BstBaked.meshes`: terrain, clouds and baked light. Not every level has one.
    pub fn baked_path(&self) -> PathBuf {
        self.dir.join("BstBaked.meshes")
    }

    /// Position of the level's realm in [`REALM_ORDER`].
    pub fn realm_index(&self) -> usize {
        realm_index(self.realm)
    }
}

/// Realms in the order players meet them.
pub const REALM_ORDER: &[&str] = &[
    "Home",
    "Isle of Dawn",
    "Aviary Village",
    "Daylight Prairie",
    "Hidden Forest",
    "Valley of Triumph",
    "Golden Wasteland",
    "Vault of Knowledge",
    "Eye of Eden",
    "Events & Seasons",
];

pub fn realm_index(realm: &str) -> usize {
    REALM_ORDER.iter().position(|r| *r == realm).unwrap_or(REALM_ORDER.len())
}

impl GameInstall {
    /// Indexes the install at `root` (install folder, `data` or `data/assets`).
    pub fn open(root: &Path) -> Result<Self> {
        let assets = assets_dir(root);
        if !looks_like_sky_assets(&assets) {
            bail!("{} does not contain Sky's data/assets folder", root.display());
        }
        let mut meshes = HashMap::new();
        let mut images = HashMap::new();
        index_files(&assets, &mut meshes, &mut images);
        let resources = assets.join("initial/Data/Resources");
        let levels = discover_levels(&assets);
        if levels.is_empty() {
            bail!("no levels found under {}", assets.display());
        }
        Ok(Self {
            mesh_sources: lua_sources(&resources.join("MeshDefs.lua"), "Mesh"),
            image_sources: lua_sources(&resources.join("ImageDefs.lua"), "Image"),
            shaders: super::shaders::ShaderDefs::load(&resources.join("ShaderDefs.lua")),
            assets,
            meshes,
            images,
            levels,
        })
    }

    /// The `.mesh` file for a mesh resource name (a file stem, or a `MeshDefs.lua` name).
    pub fn mesh_path(&self, name: &str) -> Option<&Path> {
        if let Some(p) = self.meshes.get(name) {
            return Some(p);
        }
        let src = self.mesh_sources.get(name)?;
        self.meshes.get(src.strip_suffix(".fbx").unwrap_or(src)).map(PathBuf::as_path)
    }

    /// The `.ktx` file for an image resource name (a file stem, or an `ImageDefs.lua` name).
    pub fn image_path(&self, name: &str) -> Option<&Path> {
        if let Some(p) = self.images.get(name) {
            return Some(p);
        }
        let src = self.image_sources.get(name)?;
        let stem = src.strip_suffix(".png").or_else(|| src.strip_suffix(".tga")).unwrap_or(src);
        self.images.get(stem).map(PathBuf::as_path)
    }

    /// Every `.ktx` file by the name it is found under.
    pub fn images(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.images.iter().map(|(n, p)| (n.as_str(), p.as_path()))
    }

    pub fn level(&self, id: &str) -> Option<&LevelInfo> {
        self.levels.iter().find(|l| l.id.eq_ignore_ascii_case(id))
    }
}

/// Files under `/initial/` win over other packs (they are the shipped base).
fn prefer(existing: Option<&PathBuf>, candidate: &Path) -> bool {
    match existing {
        None => true,
        Some(e) => !in_initial(e) && in_initial(candidate),
    }
}

fn in_initial(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str() == "initial")
}

/// Strips the build-variant suffixes the game appends to mesh file names.
pub fn strip_mesh_suffixes(mut stem: &str) -> &str {
    const SUFFIXES: &[&str] = &[
        "_CopyFrameDelay", "_StripNorm", "_StripUv13", "_StripUv3", "_ZipUvs", "_ZipPos", "_CompOcc", "_StripAnim",
    ];
    while let Some(rest) = SUFFIXES.iter().find_map(|s| stem.strip_suffix(s)) {
        stem = rest;
    }
    stem
}

fn index_files(root: &Path, meshes: &mut HashMap<String, PathBuf>, images: &mut HashMap<String, PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = crate::files::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if crate::files::is_dir(&path) {
                stack.push(path);
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Some(stem) = name.strip_suffix(".mesh") {
                meshes.entry(stem.to_string()).or_insert_with(|| path.clone());
                let base = strip_mesh_suffixes(stem);
                if prefer(meshes.get(base), &path) {
                    meshes.insert(base.to_string(), path.clone());
                }
            } else if let Some(stem) = name.strip_suffix(".ktx")
                && prefer(images.get(stem), &path)
            {
                images.insert(stem.to_string(), path.clone());
            }
        }
    }
}

/// Reads `resource "<kind>" "Name" { source = "File.fbx", ... }` lines.
pub fn lua_sources(path: &Path, kind: &str) -> HashMap<String, String> {
    let Ok(text) = crate::files::read_to_string(path) else {
        return HashMap::new();
    };
    parse_lua_sources(&text, kind)
}

fn parse_lua_sources(text: &str, kind: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    // MeshDefs.lua writes `resource "Mesh" ...`, ImageDefs.lua writes `resourcedef "Image" ...`.
    let markers = [format!("resource \"{kind}\" \""), format!("resourcedef \"{kind}\" \"")];
    for line in text.lines() {
        let line = line.trim_start();
        let Some(rest) = markers.iter().find_map(|m| line.strip_prefix(m.as_str())) else {
            continue;
        };
        let Some((name, tail)) = rest.split_once('"') else {
            continue;
        };
        let Some(src) = tail.split_once("source").and_then(|(_, s)| s.split('"').nth(1)) else {
            continue;
        };
        map.entry(name.to_string()).or_insert_with(|| src.to_string());
    }
    map
}

/// Every playable level under `assets/*/Data/Levels`, sorted by realm then name.
pub fn discover_levels(assets: &Path) -> Vec<LevelInfo> {
    let mut levels = Vec::new();
    let Ok(packs) = crate::files::read_dir(assets) else {
        return levels;
    };
    for pack in packs.flatten() {
        let Ok(dirs) = crate::files::read_dir(pack.path().join("Data/Levels")) else {
            continue;
        };
        for dir in dirs.flatten() {
            let path = dir.path();
            let Some(id) = path.file_name().and_then(|s| s.to_str()).map(str::to_string) else {
                continue;
            };
            let bin = path.join("Objects.level.bin");
            let big_enough = crate::files::metadata(&bin).is_ok_and(|m| m.is_file() && m.len() > STUB_LEVEL_BYTES);
            if !big_enough || is_hidden_level(&id) {
                continue;
            }
            let (title, realm) = describe_level(&id);
            levels.push(LevelInfo { id, title, realm, dir: path });
        }
    }
    levels.sort_by(|a, b| {
        a.realm_index()
            .cmp(&b.realm_index())
            // The realm's main level first.
            .then_with(|| (a.title != a.realm).cmp(&(b.title != b.realm)))
            .then_with(|| a.title.cmp(&b.title))
    });
    levels.dedup_by(|a, b| a.id == b.id);
    levels
}

/// Editor, AR and test levels that are not worth listing.
pub fn is_hidden_level(id: &str) -> bool {
    id.starts_with("AR_") || id == "WorldEmpty" || id.contains("Test") || id == "Credits"
}

/// Stricter than [`is_hidden_level`]: also drops platform-only and office/void
/// spaces. Sky Kid Studio's stage list used this rule.
pub fn is_internal_level(id: &str) -> bool {
    let f = id.to_ascii_lowercase();
    is_hidden_level(id)
        || f.starts_with("ar_")
        || f.contains("test")
        || f.starts_with("nintendo_")
        || matches!(f.as_str(), "tgcoffice" | "undergroundoffice" | "credits" | "worldempty" | "voidsharedspace")
}

/// `Prairie_NestAndKeeper` -> `Prairie Nest and Keeper`, `TGCOffice` -> `TGC Office`.
pub fn humanize(id: &str) -> String {
    let mut words = String::new();
    let chars: Vec<char> = id.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch == '_' {
            words.push(' ');
            continue;
        }
        let prev = if i > 0 { chars[i - 1] } else { '_' };
        let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
        let begins = ch.is_ascii_uppercase() && (prev.is_ascii_lowercase() || prev.is_ascii_digit() || prev.is_ascii_uppercase() && next_lower);
        if begins {
            words.push(' ');
        }
        words.push(ch);
    }
    let small = |(i, w): (usize, &str)| match w {
        "Of" | "And" | "The" | "A" if i > 0 => w.to_ascii_lowercase(),
        _ => w.to_owned(),
    };
    words.split(' ').enumerate().map(small).collect::<Vec<_>>().join(" ")
}

/// Names players use for levels the main table does not cover (from Sky Kid
/// Studio's stage list). Names must not repeat one from [`describe_level`].
fn extra_level_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "MainStreet_ConcertHall" => "Harmony Hall",
        "MainStreet_Apartment" => "Nest (Apartment)",
        "MainStreetFlyingIntro" => "Aviary Flying Intro",
        "Day" => "Daylight Prairie",
        "Prairie_Island" => "Prairie Peaks",
        "Prairie_NestAndKeeper" => "Bird Nest",
        "RainForest" => "Forest Clearing",
        "RainMid" => "Forest Brook",
        "RainShelter" => "Forest Shelter",
        "Rain_BaseCamp" => "Forest Base Camp",
        "Rain_Cave" => "Forest Cave",
        "Rain_BlueBirdTheater" => "Bluebird Theater",
        "Skyway" => "Treehouse Skyway",
        "SunsetVillage_Feast" => "Village Feast",
        "SunsetVillage_MusicShop" => "Music Shop",
        "DuskStart" => "Wasteland Entrance",
        "Dusk_HiddenTemple" => "Hidden Temple",
        "Night2" => "Vault Upper Floors",
        "NightEnd" => "Vault Temple",
        "NightDesert_Planets" => "Planets",
        "StormStart" => "Eden Entrance",
        "StormEnd" => "Eden Statues",
        "CandleSpaceEnd" => "Heaven",
        "Event_Cinema" => "Cinema",
        "DayHubCave" => "Prairie Hub Cave",
        "DuskMid_Past" => "Battlefield Long Ago",
        "DuskMid_PastMarket" => "Market Long Ago",
        "DuskEnd_Past" => "Wasteland Temple Long Ago",
        "Event_DaysOfMischief_Escape" => "Days of Mischief: Escape",
        "Event_DaysOfMoonlight_HugeMoon" => "Days of Moonlight",
        "Event_Arr_EyesOfAChild" => "Aurora: Eyes of a Child",
        "Nest_Night_GO_Town" => "Nest (Van Gogh Town)",
        "Night_IPHallway" => "Visitors' Hallway",
        "Night_Shelter" => "Vault Shelter",
        "Nintendo_CandleSpace" => "Home (Nintendo)",
        "Season24Void1" => "Season 24 Void",
        _ => return None,
    })
}

/// Player-facing name and realm for a level folder. Unknown folders get a readable form of their id.
pub fn describe_level(id: &str) -> (String, &'static str) {
    let named = |s: &str, realm| (s.to_string(), realm);
    match id {
        "CandleSpace" => named("Home", "Home"),
        "Dawn" => named("Isle of Dawn", "Isle of Dawn"),
        "DawnCave" => named("Dawn Cave", "Isle of Dawn"),
        "Dawn_TrialsAir" => named("Trial of Air", "Isle of Dawn"),
        "Dawn_TrialsEarth" => named("Trial of Earth", "Isle of Dawn"),
        "Dawn_TrialsFire" => named("Trial of Fire", "Isle of Dawn"),
        "Dawn_TrialsWater" => named("Trial of Water", "Isle of Dawn"),
        "MainStreet" => named("Aviary Village", "Aviary Village"),
        "Prairie_ButterflyFields" => named("Butterfly Fields", "Daylight Prairie"),
        "Prairie_Village" => named("Prairie Village", "Daylight Prairie"),
        "Prairie_Cave" => named("Prairie Cave", "Daylight Prairie"),
        "Prairie_WildLifePark" => named("Sanctuary Islands", "Daylight Prairie"),
        "DayEnd" => named("Prairie Temple", "Daylight Prairie"),
        "Rain" => named("Hidden Forest", "Hidden Forest"),
        "RainEnd" => named("Forest Temple", "Hidden Forest"),
        "Sunset" => named("Valley of Triumph", "Valley of Triumph"),
        "SunsetColosseum" => named("Coliseum", "Valley of Triumph"),
        "SunsetVillage" => named("Village of Dreams", "Valley of Triumph"),
        "SunsetRace" => named("Sliding Race", "Valley of Triumph"),
        "Sunset_FlyRace" => named("Flight Race", "Valley of Triumph"),
        "Sunset_YetiPark" => named("Hermit Valley", "Valley of Triumph"),
        "Sunset_Citadel" => named("Citadel", "Valley of Triumph"),
        "Sunset_Theater" => named("Village Theatre", "Valley of Triumph"),
        "SunsetEnd" => named("Valley Temple", "Valley of Triumph"),
        "Dusk" => named("Golden Wasteland", "Golden Wasteland"),
        "DuskGraveyard" => named("Graveyard", "Golden Wasteland"),
        "Dusk_CrabField" => named("Crab Fields", "Golden Wasteland"),
        "DuskOasis" => named("Forgotten Ark", "Golden Wasteland"),
        "DuskMid" => named("Battlefield", "Golden Wasteland"),
        "DuskEnd" => named("Wasteland Temple", "Golden Wasteland"),
        "Dusk_PearlIsland" => named("Treasure Reef Island", "Golden Wasteland"),
        "Dusk_PearlSea" => named("Treasure Reef", "Golden Wasteland"),
        "Night" => named("Vault of Knowledge", "Vault of Knowledge"),
        "NightArchive" => named("Vault Archives", "Vault of Knowledge"),
        "NightDesert" => named("Starlight Desert", "Vault of Knowledge"),
        "NightDesert_Beach" => named("Starlight Desert Beach", "Vault of Knowledge"),
        "Night_JarCave" => named("Jellyfish Cove", "Vault of Knowledge"),
        "Storm" => named("Eye of Eden", "Eye of Eden"),
        "OrbitMid" => named("Orbit", "Eye of Eden"),
        "OrbitEnd" => named("Orbit (Ascension)", "Eye of Eden"),
        _ => {
            let realm = if id.starts_with("Event_") || id.starts_with("Season") || id.contains("Nintendo") {
                "Events & Seasons"
            } else if id.starts_with("MainStreet") {
                "Aviary Village"
            } else if id.starts_with("Dawn") || id == "Night_IPHallway" {
                "Isle of Dawn"
            } else if id.starts_with("Day") || id.starts_with("Prairie") {
                "Daylight Prairie"
            } else if id.starts_with("Rain") || id == "Skyway" {
                "Hidden Forest"
            } else if id.starts_with("Sunset") {
                "Valley of Triumph"
            } else if id.starts_with("Dusk") {
                "Golden Wasteland"
            } else if id.starts_with("Storm") || id.starts_with("Orbit") || id == "CandleSpaceEnd" {
                "Eye of Eden"
            } else if id.starts_with("Night") || id.contains("Office") || id.contains("Void") || id.starts_with("Nest") {
                "Vault of Knowledge"
            } else {
                "Events & Seasons"
            };
            if let Some(name) = extra_level_name(id) {
                return (name.to_string(), realm);
            }
            // Families of levels: the ones painted after Van Gogh, the songs of the Aurora concert.
            let families = [("MainStreet_", "Aviary "), ("Night_GO_", "Van Gogh: "), ("Event_Arr_", "Aurora: "), ("Night_", ""), ("Event_", "")];
            let title = families.iter().find_map(|(prefix, says)| Some(format!("{says}{}", humanize(id.strip_prefix(prefix)?))));
            (title.unwrap_or_else(|| humanize(id)), realm)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanizes_folder_names() {
        assert_eq!(humanize("Prairie_NestAndKeeper"), "Prairie Nest and Keeper");
        assert_eq!(humanize("TGCOffice"), "TGC Office");
        assert_eq!(describe_level("Night_GO_Town").0, "Van Gogh: Town");
        assert_eq!(describe_level("MainStreet_Cafe").0, "Aviary Cafe");
        assert_eq!(describe_level("CandleSpace"), ("Home".to_string(), "Home"));
        assert_eq!(describe_level("Prairie_NestAndKeeper"), ("Bird Nest".to_string(), "Daylight Prairie"));
        assert_eq!(describe_level("Season_Unknown").1, "Events & Seasons");
    }

    #[test]
    fn known_titles_are_unique() {
        let ids = [
            "CandleSpace", "Dawn", "DawnCave", "Dawn_TrialsAir", "Dawn_TrialsEarth", "Dawn_TrialsFire",
            "Dawn_TrialsWater", "MainStreet", "Prairie_ButterflyFields", "Prairie_Village", "Prairie_Cave",
            "Prairie_WildLifePark", "DayEnd", "Rain", "RainEnd", "Sunset", "SunsetColosseum", "SunsetVillage",
            "SunsetRace", "Sunset_FlyRace", "Sunset_YetiPark", "Sunset_Citadel", "Sunset_Theater", "SunsetEnd",
            "Dusk", "DuskGraveyard", "Dusk_CrabField", "DuskOasis", "DuskMid", "DuskEnd", "Dusk_PearlIsland",
            "Dusk_PearlSea", "Night", "NightArchive", "NightDesert", "NightDesert_Beach", "Night_JarCave", "Storm",
            "OrbitMid", "OrbitEnd", "MainStreet_ConcertHall", "MainStreet_Apartment", "MainStreetFlyingIntro",
            "Day", "DayHubCave", "Prairie_Island", "Prairie_NestAndKeeper", "RainForest", "RainMid", "RainShelter",
            "Rain_BaseCamp", "Rain_Cave", "Rain_BlueBirdTheater", "Skyway", "SunsetEnd2", "SunsetVillage_Feast",
            "SunsetVillage_MusicShop", "DuskStart", "Dusk_Triangle", "Dusk_TriangleEnd", "Dusk_HiddenTemple",
            "Night2", "NightEnd", "NightDesert_Planets", "StormStart", "StormEnd", "CandleSpaceEnd", "Event_Cinema",
        ];
        let mut seen = std::collections::HashMap::new();
        for id in ids {
            let (title, _) = describe_level(id);
            if let Some(other) = seen.insert(title.clone(), id) {
                panic!("{id} and {other} are both called {title}");
            }
        }
    }

    #[test]
    fn every_realm_is_in_the_order() {
        for id in ["CandleSpace", "Dawn", "MainStreet", "Day", "Rain", "Sunset", "Dusk", "Night", "Storm", "Event_X"] {
            assert!(realm_index(describe_level(id).1) < REALM_ORDER.len(), "{id}");
        }
    }

    #[test]
    fn internal_levels() {
        assert!(is_hidden_level("AR_Thing"));
        assert!(is_internal_level("Nintendo_Lobby"));
        assert!(is_internal_level("TGCOffice"));
        assert!(!is_internal_level("Dawn"));
    }

    #[test]
    fn lua_resource_lines() {
        let text = r#"
            resource "Mesh" "Rock01" { source = "Rock01_Hi.fbx", lod = 2 }
            resource "Image" "Ignored" { source = "x.png" }
            resource "Mesh" "Broken
        "#;
        let m = parse_lua_sources(text, "Mesh");
        assert_eq!(m.get("Rock01").map(String::as_str), Some("Rock01_Hi.fbx"));
        assert_eq!(m.len(), 1);
        // ImageDefs.lua spells it `resourcedef`.
        let text = r#"resourcedef "Image" "Arial32"		{ source = "Arial32.png", gammaCorrection = false }"#;
        let m = parse_lua_sources(text, "Image");
        assert_eq!(m.get("Arial32").map(String::as_str), Some("Arial32.png"));
    }

    #[test]
    fn mesh_suffixes_strip_repeatedly() {
        assert_eq!(strip_mesh_suffixes("Rock_StripNorm_ZipPos"), "Rock");
        assert_eq!(strip_mesh_suffixes("Rock"), "Rock");
    }

    #[test]
    fn assets_dir_accepts_install_data_and_assets() {
        let base = std::env::temp_dir().join(format!("toybox-install-test-{}", std::process::id()));
        let assets = base.join("Sky/data/assets");
        for m in ["initial/Data", "images", "meshes", "dawn", "dusk"] {
            std::fs::create_dir_all(assets.join(m)).unwrap();
        }
        let install = base.join("Sky");
        assert_eq!(assets_dir(&install), assets);
        assert_eq!(assets_dir(&install.join("data")), assets);
        assert_eq!(assets_dir(&assets), assets);
        assert!(looks_like_sky_assets(&install));
        assert_eq!(resolve_install_root(&assets), install);
        assert_eq!(resolve_install_root(&install.join("data")), install);
        assert_eq!(resolve_install_root(&install), install);
        assert!(!looks_like_sky_assets(&base));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn library_folders_vdf() {
        let base = std::env::temp_dir().join(format!("toybox-vdf-test-{}", std::process::id()));
        std::fs::create_dir_all(base.join("steamapps")).unwrap();
        std::fs::write(
            base.join("steamapps/libraryfolders.vdf"),
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/mnt/games/SteamLibrary\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Steam\"\n\t}\n}\n",
        )
        .unwrap();
        let libs = steam_library_folders(&base);
        assert_eq!(libs, vec![PathBuf::from("/mnt/games/SteamLibrary"), PathBuf::from("D:\\Steam")]);
        let _ = std::fs::remove_dir_all(&base);
    }
}

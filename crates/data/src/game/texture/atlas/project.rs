//! Opening and saving atlases: the game's own (read only), the user's images and
//! Lua files, project files, and the exports.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::game::Progress;
use crate::game::texture::Header;
use crate::game::texture::atlas::lua::{self, LuaIssue, RegionDef};
use crate::game::texture::atlas::pixels::AlphaKind;
use crate::game::texture::atlas::sheet::{Sheet, SpriteExport, render_sprite, sprite_file_names};
use crate::game::texture::atlas::pack::{self, PackImage, PackOptions};
use crate::game::texture::atlas::{LuaFile, ensure_outside_install, load_lua_files};
use crate::game::texture::catalog::TextureCatalog;
use crate::game::texture::export as png;

use super::doc::{ImageSource, Project, Region, SheetDoc};

/// Extension of project files.
pub const PROJECT_EXT: &str = "skyatlas";
/// Size assumed for an image that could not be found (what most game atlases have).
pub const ASSUMED_SIZE: (u32, u32) = (2048, 2048);
/// First line of the Lua files this app writes.
pub const LUA_COMMENT: &str = "Made with Sky Toybox.";


#[derive(Clone, Debug)]
pub struct GameAtlas {
    /// Texture file name without extension.
    pub stem: String,
    pub size: (u32, u32),
    pub sprites: usize,
}

/// Every texture of the game some Lua file cuts sprites from.
pub struct GameAtlases {
    pub catalog: Arc<TextureCatalog>,
    files: Vec<LuaFile>,
    /// Lower-case stem → (file, region) in file order.
    by_stem: HashMap<String, Vec<(usize, usize)>>,
    /// By name.
    pub list: Vec<GameAtlas>,
}

impl GameAtlases {
    pub fn new(catalog: Arc<TextureCatalog>) -> Self {
        let files = load_lua_files(&catalog.assets.join("initial/Data/Resources"));
        let mut by_stem: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for (f, file) in files.iter().enumerate() {
            for (r, region) in file.atlas.regions.iter().enumerate() {
                by_stem.entry(catalog.defs.resolve(&region.image).to_ascii_lowercase()).or_default().push((f, r));
            }
        }
        let mut list: Vec<GameAtlas> = catalog
            .entries
            .iter()
            .filter_map(|e| {
                let n = by_stem.get(&e.stem.to_ascii_lowercase())?.len();
                let h = e.header.as_ref()?;
                Some(GameAtlas { stem: e.stem.clone(), size: (h.width, h.height), sprites: n })
            })
            .collect();
        list.sort_by(|a, b| crate::game::texture::items::natural_cmp(&a.stem, &b.stem));
        Self { catalog, files, by_stem, list }
    }

    /// The crops the Lua files give a texture, in file order.
    pub fn regions(&self, stem: &str) -> impl Iterator<Item = &RegionDef> {
        self.by_stem.get(&stem.to_ascii_lowercase()).into_iter().flatten().map(|&(f, r)| &self.files[f].atlas.regions[r])
    }

    /// The texture an image name stands for, when the game has it.
    pub fn resolve(&self, image: &str) -> Option<String> {
        let stem = self.catalog.defs.resolve(image).to_string();
        self.catalog.index_of(&stem).map(|i| self.catalog.entries[i].stem.clone())
    }

    fn size_of(&self, stem: &str) -> Option<(u32, u32)> {
        let h = self.catalog.entries[self.catalog.index_of(stem)?].header.as_ref()?;
        Some((h.width, h.height))
    }

    /// A game texture with the regions the game's Lua files give it (maybe none).
    pub fn open(&self, stem: &str) -> Option<SheetDoc> {
        let i = self.catalog.index_of(stem)?;
        let entry = &self.catalog.entries[i];
        let mut image = None;
        let regions: Vec<Region> = self
            .by_stem
            .get(&entry.stem.to_ascii_lowercase())
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(|&(f, r)| {
                let file = &self.files[f];
                let def = file.atlas.regions[r].clone();
                image.get_or_insert_with(|| def.image.clone());
                Region::from_file(def, &file.path.display().to_string().into())
            })
            .collect();
        // The name the Lua uses, which ImageDefs may map to another file name.
        let name = image.unwrap_or_else(|| self.catalog.defs.for_file(&entry.stem).first().map(|d| d.name.clone()).unwrap_or_else(|| entry.stem.clone()));
        Some(SheetDoc::new(&name, ImageSource::Game(entry.stem.clone()), self.size_of(stem)?, regions))
    }

    pub fn load_image(&self, stem: &str, kind: Option<AlphaKind>) -> Result<Sheet> {
        let i = self.catalog.index_of(stem).with_context(|| format!("the game has no texture {stem}"))?;
        let entry = &self.catalog.entries[i];
        Sheet::load(&entry.path, self.catalog.defs.for_file(&entry.stem).first().copied(), kind)
    }

    /// The game's own atlas of this sprite.
    pub fn sprite_home(&self, name: &str) -> Option<String> {
        let (region, entry) = self.catalog.sprite(name)?;
        entry.and_then(|i| self.catalog.entries.get(i)).map(|e| e.stem.clone()).or_else(|| Some(region.image.clone()))
    }
}

/// Decodes the pixels a sheet's source names.
pub fn load_source(source: &ImageSource, name: &str, kind: Option<AlphaKind>, game: Option<&GameAtlases>) -> Result<Sheet> {
    let mut sheet = match source {
        ImageSource::Game(stem) => game.context("the game folder is not open")?.load_image(stem, kind)?,
        ImageSource::File(p) => Sheet::load(p, None, kind)?,
        ImageSource::Memory => bail!("this sheet has no file"),
        ImageSource::Missing => bail!("No image called {name} was found."),
    };
    sheet.name = name.to_string();
    Ok(sheet)
}

/// Width and height without decoding.
fn image_size(path: &Path) -> Result<(u32, u32)> {
    use std::io::Read;
    let mut head = Vec::new();
    crate::files::File::open(path).with_context(|| format!("cannot open {}", path.display()))?.take(4096).read_to_end(&mut head)?;
    if head.starts_with(b"\x89PNG") && head.len() >= 24 {
        let n = |i: usize| u32::from_be_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        return Ok((n(16), n(20)));
    }
    let h = Header::parse(&head).with_context(|| format!("{} is not a PNG or KTX image", path.display()))?;
    Ok((h.width, h.height))
}

pub fn is_image(p: &Path) -> bool {
    has_ext(p, "png") || has_ext(p, "ktx")
}

pub fn has_ext(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn stem(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}


/// Problems found in one Lua file.
#[derive(Clone, Debug)]
pub struct FileIssues {
    pub file: String,
    pub issues: Vec<LuaIssue>,
}

#[derive(Default)]
pub struct Opened {
    pub sheets: Vec<SheetDoc>,
    pub issues: Vec<FileIssues>,
    /// What could not be opened.
    pub errors: Vec<String>,
}

/// An image next to `lua`, or of the game, for a name used in the Lua.
fn find_image(name: &str, dir: Option<&Path>, game: Option<&GameAtlases>) -> (ImageSource, (u32, u32)) {
    // The parent of a bare file name is an empty path.
    if let Some(dir) = dir.map(|d| if d.as_os_str().is_empty() { Path::new(".") } else { d })
        && let Ok(list) = crate::files::read_dir(dir)
    {
        let mut found: Vec<PathBuf> =
            list.flatten().map(|e| e.path()).filter(|p| is_image(p) && stem(p).eq_ignore_ascii_case(name)).collect();
        // A PNG before a KTX of the same name.
        found.sort_by_key(|p| has_ext(p, "ktx"));
        for p in found {
            if let Ok(size) = image_size(&p) {
                return (ImageSource::File(p), size);
            }
        }
    }
    if let Some(g) = game
        && let Some(stem) = g.resolve(name)
        && let Some(size) = g.size_of(&stem)
    {
        return (ImageSource::Game(stem), size);
    }
    (ImageSource::Missing, ASSUMED_SIZE)
}

/// Opens images and Lua files together: each image of each Lua file becomes a
/// sheet, paired with a chosen image of the same name, else one next to the Lua,
/// else the game's. An image on its own takes the regions of a Lua file beside it.
pub fn open_files(paths: &[PathBuf], game: Option<&GameAtlases>) -> Opened {
    let mut out = Opened::default();
    let (luas, mut images): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(|p| has_ext(p, "lua"));
    images.retain(|p| {
        let ok = is_image(p);
        if !ok {
            out.errors.push(format!("{} is not a PNG, KTX or Lua file", p.display()));
        }
        ok
    });
    let mut taken = vec![false; images.len()];
    let read = |path: &Path, out: &mut Opened| -> Option<lua::LuaAtlas> {
        let text = match crate::files::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                out.errors.push(format!("cannot read {}: {e}", path.display()));
                return None;
            }
        };
        let atlas = lua::parse_lua(&text);
        if !atlas.issues.is_empty() {
            out.issues.push(FileIssues { file: path.display().to_string(), issues: atlas.issues.clone() });
        }
        Some(atlas)
    };
    for path in &luas {
        let Some(atlas) = read(path, &mut out) else { continue };
        if atlas.regions.is_empty() {
            out.errors.push(format!("{} has no sprites (ImageRegion entries)", path.display()));
            continue;
        }
        let file: Arc<str> = path.display().to_string().into();
        for name in &atlas.images {
            // One image and one name belong together whatever they are called.
            let only = luas.len() == 1 && images.len() == 1 && atlas.images.len() == 1;
            let chosen = (0..images.len()).find(|&i| !taken[i] && (only || stem(&images[i]).eq_ignore_ascii_case(name)));
            let (source, size) = match chosen.map(|i| (i, image_size(&images[i]))) {
                Some((i, Ok(size))) => {
                    taken[i] = true;
                    (ImageSource::File(images[i].clone()), size)
                }
                _ => find_image(name, path.parent(), game),
            };
            let regions = atlas.regions_of(name).map(|r| Region::from_file(r.clone(), &file)).collect();
            out.sheets.push(SheetDoc::new(name, source, size, regions));
        }
    }
    for (path, _) in images.iter().zip(&taken).filter(|(_, t)| !**t) {
        let size = match image_size(path) {
            Ok(s) => s,
            Err(e) => {
                out.errors.push(format!("{e:#}"));
                continue;
            }
        };
        let name = stem(path);
        let beside = path.with_extension("lua");
        let mut regions = Vec::new();
        if luas.is_empty()
            && crate::files::is_file(&beside)
            && let Some(atlas) = read(&beside, &mut out)
        {
            let file: Arc<str> = beside.display().to_string().into();
            let one = atlas.images.len() == 1;
            regions = atlas.regions.iter().filter(|r| one || r.image.eq_ignore_ascii_case(&name)).map(|r| Region::from_file(r.clone(), &file)).collect();
        }
        out.sheets.push(SheetDoc::new(&name, ImageSource::File(path.clone()), size, regions));
    }
    out
}

/// Reads images to pack; those that fail come back as messages.
pub fn read_pack_images(paths: &[PathBuf], progress: &Progress) -> (Vec<PackImage>, Vec<String>) {
    let mut files: Vec<PathBuf> = Vec::new();
    for p in paths {
        if crate::files::is_dir(p) {
            let mut inside: Vec<PathBuf> = crate::files::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_image(p)).collect();
            inside.sort_by(|a, b| crate::game::texture::items::natural_cmp(&stem(a), &stem(b)));
            files.extend(inside);
        } else {
            files.push(p.clone());
        }
    }
    progress.set_stage("Reading images", files.len());
    let (mut images, mut errors) = (Vec::new(), Vec::new());
    for f in files {
        if progress.is_cancelled() {
            break;
        }
        match Sheet::load(&f, None, None) {
            Ok(s) => images.push(PackImage { name: s.name, width: s.width, height: s.height, px: s.px }),
            Err(e) => errors.push(format!("{e:#}")),
        }
        progress.step();
    }
    (images, errors)
}


/// Packs images into sheets called `name` (or `name1`, `name2`... when there are
/// several), with sprites named after the images.
pub fn packed_docs(images: &[PackImage], opts: &PackOptions, name: &str) -> Result<Vec<SheetDoc>> {
    let sheets = pack::pack(images, opts)?;
    let many = sheets.len() > 1;
    let mut taken = std::collections::HashSet::new();
    let names: Vec<String> = images
        .iter()
        .map(|i| {
            let n = lua::unique_name(&clean_name(&i.name), |n| taken.contains(n));
            taken.insert(n.clone());
            n
        })
        .collect();
    sheets
        .into_iter()
        .enumerate()
        .map(|(n, s)| {
            let name = if many { format!("{name}{}", n + 1) } else { name.to_string() };
            let (w, h) = (s.plan.width, s.plan.height);
            let regions = s
                .plan
                .placements
                .iter()
                .map(|p| Region::new(RegionDef::from_pixels(&names[p.index], &name, p.rect, w, h)))
                .collect();
            let sheet = Sheet::new(&name, w, h, s.px)?;
            Ok(SheetDoc::from_pixels(sheet, regions))
        })
        .collect()
}

/// A file name as a sprite name.
pub fn clean_name(s: &str) -> String {
    let n: String = s.chars().filter(|c| !c.is_control()).map(|c| if matches!(c, '"' | '\\') { '_' } else { c }).collect();
    let n = n.trim();
    if n.is_empty() { "Sprite".into() } else { n.to_string() }
}


#[derive(Serialize, Deserialize)]
struct ProjectFile {
    /// Says what the file is when someone opens it in an editor.
    format: String,
    version: u32,
    #[serde(default)]
    active: usize,
    sheets: Vec<SheetFile>,
}

#[derive(Serialize, Deserialize)]
struct SheetFile {
    name: String,
    /// A texture of the game...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game: Option<String>,
    /// ...or an image file, relative to the project file when it is below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<PathBuf>,
    size: (u32, u32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alpha: Option<AlphaKind>,
    regions: Vec<RegionFile>,
}

#[derive(Serialize, Deserialize)]
struct RegionFile {
    #[serde(flatten)]
    def: RegionDef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
}

const FORMAT: &str = "Sky Toybox atlas project";

/// A project ready to be written by another thread.
pub struct SaveJob {
    path: PathBuf,
    file: ProjectFile,
    /// Images that only exist in the project: (sheet, its file, pixels).
    images: Vec<(usize, PathBuf, Arc<Sheet>)>,
    /// Sheet ids, as in `file.sheets`.
    uids: Vec<u64>,
    /// `revision` of each sheet when the job was made.
    revisions: Vec<u64>,
}

/// What [`SaveJob::run`] wrote.
pub struct SavedProject {
    pub path: PathBuf,
    /// (sheet id, revision saved, new image file).
    pub sheets: Vec<(u64, u64, Option<PathBuf>)>,
}

impl SaveJob {
    pub fn new(project: &Project, path: &Path) -> Result<Self> {
        let path = if has_ext(path, PROJECT_EXT) { path.to_path_buf() } else { append_ext(path, PROJECT_EXT) };
        ensure_outside_install(&path)?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut sheets = Vec::new();
        let mut images: Vec<(usize, PathBuf, Arc<Sheet>)> = Vec::new();
        let (mut uids, mut revisions, mut active) = (Vec::new(), Vec::new(), 0);
        // With nothing edited, "save" still keeps what is open.
        let any = project.kept().next().is_some();
        for (i, s) in project.sheets.iter().enumerate() {
            if any && !project.kept().any(|k| k.uid == s.uid) {
                continue;
            }
            if i == project.active {
                active = sheets.len();
            }
            let (mut game, mut file) = (None, None);
            if let Some(px) = s.painted() {
                let mut p = dir.join(format!("{}_{}.png", stem(&path), crate::game::texture::save::sanitize(&s.name)));
                let mut n = 2;
                while images.iter().any(|(_, q, _)| *q == p) {
                    p = dir.join(format!("{}_{}_{n}.png", stem(&path), crate::game::texture::save::sanitize(&s.name)));
                    n += 1;
                }
                images.push((sheets.len(), p.clone(), Arc::clone(px)));
                file = p.file_name().map(PathBuf::from);
            } else {
                match &s.source {
                    ImageSource::Game(g) => game = Some(g.clone()),
                    ImageSource::File(f) => file = Some(f.strip_prefix(&dir).map(Path::to_path_buf).unwrap_or_else(|_| f.clone())),
                    ImageSource::Memory | ImageSource::Missing => {}
                }
            }
            sheets.push(SheetFile {
                name: s.name.clone(),
                game,
                file,
                size: s.size,
                alpha: s.alpha,
                regions: s.regions().iter().map(|r| RegionFile { def: r.def.clone(), from: r.from.as_ref().map(|f| f.to_string()) }).collect(),
            });
            uids.push(s.uid);
            revisions.push(s.revision);
        }
        Ok(Self { path, file: ProjectFile { format: FORMAT.into(), version: 1, active, sheets }, images, uids, revisions })
    }

    pub fn run(self) -> Result<SavedProject> {
        for (_, path, px) in &self.images {
            write_sheet_png(path, px)?;
        }
        crate::paths::save_json(&self.path, &self.file)?;
        let sheets = self
            .uids
            .iter()
            .zip(&self.revisions)
            .enumerate()
            .map(|(i, (&u, &r))| (u, r, self.images.iter().find(|(k, ..)| *k == i).map(|(_, p, _)| p.clone())))
            .collect();
        Ok(SavedProject { path: self.path, sheets })
    }
}

/// `name.ext`, also when `name` itself has dots.
pub fn append_ext(path: &Path, ext: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(ext);
    path.with_file_name(name)
}

pub fn load_project(path: &Path, game: Option<&GameAtlases>) -> Result<Project> {
    let text = crate::files::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let file: ProjectFile = serde_json::from_str(&text).with_context(|| format!("{} is not an atlas project", path.display()))?;
    if file.format != FORMAT {
        bail!("{} is not an atlas project", path.display());
    }
    if file.version > 1 {
        bail!("{} was saved by a newer version of this app", path.display());
    }
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut project = Project { path: Some(path.to_path_buf()), active: file.active.min(file.sheets.len().saturating_sub(1)), sheets: Vec::new() };
    for s in file.sheets {
        let regions = s
            .regions
            .into_iter()
            .map(|r| match r.from {
                Some(f) => Region::from_file(r.def, &f.into()),
                None => Region::new(r.def),
            })
            .collect();
        let (source, size, known) = match (&s.game, &s.file) {
            (Some(g), _) => match game.and_then(|a| a.resolve(g)) {
                Some(stem) => {
                    let size = game.and_then(|a| a.size_of(&stem)).unwrap_or(s.size);
                    (ImageSource::Game(stem), size, true)
                }
                // The game folder may not be open yet: keep the name.
                None => (ImageSource::Game(g.clone()), s.size, true),
            },
            (None, Some(f)) => {
                let p = dir.join(f);
                match image_size(&p) {
                    Ok(size) => (ImageSource::File(p), size, true),
                    Err(_) => (ImageSource::File(p), s.size, false),
                }
            }
            (None, None) => (ImageSource::Missing, s.size, false),
        };
        let mut d = SheetDoc::new(&s.name, source, size, regions);
        (d.alpha, d.size_known, d.in_project) = (s.alpha, known, true);
        project.sheets.push(d);
    }
    Ok(project)
}


pub fn write_sheet_png(path: &Path, sheet: &Sheet) -> Result<()> {
    ensure_outside_install(path)?;
    png::write_rgba8(path, sheet.width, sheet.height, &sheet.px, true)
}

pub fn write_text(path: &Path, text: &str) -> Result<()> {
    ensure_outside_install(path)?;
    png::write_file(path, text.as_bytes())
}

/// Lua or JSON of some sheets, by the path's extension.
pub fn definitions(sheets: &[&SheetDoc], json: bool) -> String {
    let defs: Vec<Vec<RegionDef>> = sheets.iter().map(|s| defs_for_export(s)).collect();
    if json {
        let list: Vec<_> = sheets.iter().zip(&defs).map(|(s, d)| (s.name.as_str(), s.size_known.then_some(s.size), d.as_slice())).collect();
        lua::write_json(&list)
    } else {
        lua::write_lua(&defs.concat(), LUA_COMMENT)
    }
}

/// A sheet's regions under its current image name.
pub fn defs_for_export(s: &SheetDoc) -> Vec<RegionDef> {
    let mut defs = s.defs();
    for d in &mut defs {
        d.image = s.name.clone();
    }
    defs
}

/// Cuts sprites out of a sheet into PNG files. Returns the files and what failed.
pub fn export_sprites(sheet: &Sheet, defs: &[RegionDef], dir: &Path, opts: &SpriteExport, progress: &Progress) -> (Vec<PathBuf>, Vec<String>) {
    if let Err(e) = ensure_outside_install(dir) {
        return (Vec::new(), vec![format!("{e:#}")]);
    }
    let list: Vec<_> = defs.iter().map(|d| (d, d.pixel_rect(sheet.width, sheet.height))).collect();
    let names = sprite_file_names(&opts.pattern, &list);
    progress.set_stage("Exporting sprites", defs.len());
    let (mut files, mut errors) = (Vec::new(), Vec::new());
    for (d, name) in defs.iter().zip(names) {
        if progress.is_cancelled() {
            errors.push("cancelled".into());
            break;
        }
        let (w, h, px) = render_sprite(sheet, d, opts);
        let path = dir.join(format!("{name}.png"));
        match png::write_rgba8(&path, w, h, &px, true) {
            Ok(()) => files.push(path),
            Err(e) => errors.push(format!("{}: {e:#}", d.name)),
        }
        progress.step();
    }
    (files, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::texture::atlas::PixelRect;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("toybox-atlas-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sheet(name: &str, w: u32, h: u32) -> Sheet {
        let px = (0..w * h).flat_map(|i| [(i % w) as u8 * 3, (i / w) as u8 * 3, 90, 255]).collect();
        Sheet::new(name, w, h, px).unwrap()
    }

    fn line(name: &str, image: &str, uv: &str) -> String {
        format!("resource \"ImageRegion\" \"{name}\" {{ image = \"{image}\", uv = {{ {uv} }} }}\n")
    }

    #[test]
    fn lua_and_images_pair_up() {
        let dir = temp("open");
        write_sheet_png(&dir.join("One.png"), &sheet("One", 64, 32)).unwrap();
        write_sheet_png(&dir.join("Art final.png"), &sheet("Two", 16, 16)).unwrap();
        let lua = dir.join("mine.lua");
        std::fs::write(&lua, line("A", "One", "0, 0, 0.5, 1") + "resource \"ImageRegion\" \"Bad\" { uv = 3 }\n" + &line("B", "Two", "0, 0, 1, 1")).unwrap();
        // The Lua alone: One is found beside it, Two is not.
        let o = open_files(std::slice::from_ref(&lua), None);
        assert_eq!(o.sheets.len(), 2);
        assert_eq!((o.sheets[0].size, &o.sheets[0].source), ((64, 32), &ImageSource::File(dir.join("One.png"))));
        assert_eq!(o.sheets[1].source, ImageSource::Missing);
        assert!(!o.sheets[1].size_known);
        assert_eq!(o.issues[0].issues[0].line, 2);
        assert_eq!(o.sheets[0].regions()[0].from.as_deref(), lua.to_str());
        // One image and one Lua image name belong together.
        let solo = dir.join("solo.lua");
        std::fs::write(&solo, line("B", "Two", "0, 0, 1, 1")).unwrap();
        let o = open_files(&[solo.clone(), dir.join("Art final.png")], None);
        assert_eq!(o.sheets.len(), 1);
        assert_eq!((o.sheets[0].name.as_str(), o.sheets[0].size), ("Two", (16, 16)));
        // An image takes the Lua beside it.
        std::fs::write(dir.join("One.lua"), line("A", "One", "0, 0, 0.5, 1")).unwrap();
        let o = open_files(&[dir.join("One.png")], None);
        assert_eq!(o.sheets[0].regions().len(), 1);
        // Wrong files are named.
        std::fs::write(dir.join("x.txt"), "hi").unwrap();
        std::fs::write(dir.join("empty.lua"), "-- nothing").unwrap();
        let o = open_files(&[dir.join("x.txt"), dir.join("empty.lua")], None);
        assert_eq!(o.errors.len(), 2, "{:?}", o.errors);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn projects_round_trip_with_their_images() {
        let dir = temp("project");
        let mut p = Project::default();
        let mut def = RegionDef::from_pixels("Heart", "Pack", PixelRect { x: 3, y: 4, w: 5, h: 6 }, 32, 32);
        def.color = Some([1.0, 0.5, 0.0]);
        p.add(SheetDoc::from_pixels(sheet("Pack", 32, 32), vec![Region::new(def.clone())]));
        assert!(p.unsaved());
        let saved = SaveJob::new(&p, &dir.join("My icons")).unwrap().run().unwrap();
        assert_eq!(saved.path, dir.join("My icons.skyatlas"));
        assert_eq!(saved.sheets[0].2.as_deref(), Some(dir.join("My icons_Pack.png").as_path()));
        let back = load_project(&saved.path, None).unwrap();
        assert!(!back.unsaved());
        let s = &back.sheets[0];
        assert_eq!((s.name.as_str(), s.size), ("Pack", (32, 32)));
        assert_eq!(s.regions()[0].def, def);
        let img = load_source(&s.source, &s.name, None, None).unwrap();
        assert_eq!(img.px, p.sheets[0].pixels().unwrap().px);
        std::fs::write(dir.join("no.skyatlas"), "{}").unwrap();
        assert!(load_project(&dir.join("no.skyatlas"), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exports_sprites_and_definitions() {
        let dir = temp("export");
        let s = sheet("Pack", 32, 32);
        let rect = PixelRect { x: 2, y: 2, w: 4, h: 4 };
        let defs = [RegionDef::from_pixels("A", "Pack", rect, 32, 32), RegionDef::from_pixels("a", "Pack", rect, 32, 32)];
        let (files, errors) = export_sprites(&s, &defs, &dir, &SpriteExport { pattern: "{image}/{name}".into(), ..Default::default() }, &Progress::default());
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(files, [dir.join("Pack/A.png"), dir.join("Pack/a_2.png")]);
        let doc = SheetDoc::from_pixels(s, defs.iter().cloned().map(Region::new).collect());
        assert!(definitions(&[&doc], false).contains("resourceref \"Image\" \"Pack\""));
        assert!(definitions(&[&doc], true).contains("\"pixels\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The game's folder is never written to. Needs an install.
    #[test]
    fn game_atlases_open_with_lines_and_stay_read_only() {
        let Some(root) = crate::testing::game_root("atlas_project") else { return };
        let cat = Arc::new(TextureCatalog::open(&root).unwrap());
        let g = GameAtlases::new(Arc::clone(&cat));
        assert!(g.list.len() > 50, "{}", g.list.len());
        let s = g.open("UIPackedAtlas1").unwrap();
        let heart = s.regions().iter().find(|r| r.def.name == "UiMiscHeart").unwrap();
        assert!(heart.def.line.is_some() && heart.from.as_deref().unwrap().ends_with("UIPackedAtlas.lua"));
        assert_eq!(s.rect(heart), PixelRect { x: 384, y: 768, w: 256, h: 256 });
        // Entries written as `(0+422)/512` are there too.
        assert!(g.open("UIPremulAtlas1").unwrap().regions().iter().any(|r| r.def.name == "UiMenuSpinner"));
        assert!(g.open("UIFullLumAtlas1").unwrap().regions().len() > 80);
        assert_eq!(g.sprite_home("UiMiscHeart").as_deref(), Some("UIPackedAtlas1"));
        let mut p = Project::default();
        p.add(s);
        let inside = cat.assets.join("initial/Data/Resources/mine");
        assert!(SaveJob::new(&p, &inside).is_err());
        assert!(write_text(&inside.with_extension("lua"), "x").is_err());
        let img = sheet("x", 4, 4);
        assert!(write_sheet_png(&inside.with_extension("png"), &img).is_err());
        assert!(!export_sprites(&img, &[], &inside, &SpriteExport::default(), &Progress::default()).1.is_empty());
        assert!(!inside.with_extension("lua").exists());
    }
}

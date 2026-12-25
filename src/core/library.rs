//! The game's content, read from the user's install in the background.
//!
//! Every part arrives on its own as soon as it is ready, so the window is up at once and each
//! panel fills as its data lands. Tables that take long to work out are cached per install
//! state (see [`data::cache`]).

use super::DIRS;
use super::icons::Icons;
use super::project::Play;
use crate::stage::play::{Gait, Gaits};
use audio::bank::AudioIndex;
use data::cache::Cache;
use data::game::texture::catalog::TextureCatalog;
use data::game::{GameInstall, LevelInfo, Progress};
use data::kid::anim::{AnimEntryMeta, AnimLibrary, own_clip, own_id};
use data::kid::catalog::{AssetCatalog, OutfitSlot};
use data::kid::motion::{Motion, Rest};
use data::scene::StageMeshEntry;
use data::world::World;
use film::ClipRef;
use render::stage::maps;
use suggest::StyleIndex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Default)]
pub struct Library {
    pub root: Option<PathBuf>,
    pub install: Option<Arc<GameInstall>>,
    pub outfits: Option<Arc<AssetCatalog>>,
    /// Colours and style features of every piece, for suggestions.
    pub styles: Option<Arc<StyleIndex>>,
    pub anims: Option<AnimLibrary>,
    clips: HashMap<ClipRef, Arc<AnimEntryMeta>>,
    /// The user's animations as they were made into clips last.
    own: Vec<Motion>,
    /// Clips for standing, walking and flying.
    pub gaits: Gaits,
    /// Where in a walk and a run a foot comes down, from the game's clips.
    pub feet: crate::stage::play::Feet,
    pub stage_meshes: Arc<Vec<StageMeshEntry>>,
    /// Texture of each world mesh, as the levels use it.
    pub world_textures: Arc<HashMap<String, String>>,
    pub levels: Arc<Vec<LevelInfo>>,
    pub textures: Option<Arc<TextureCatalog>>,
    pub sounds: Option<Arc<AudioIndex>>,
    /// Names, seasons, spirits, creatures and camera spots.
    pub world: Option<Arc<World>>,
    pub icons: Icons,
    /// What can be placed in shared spaces.
    pub items: Option<Arc<spaces::Items>>,
    /// Where there are shared spaces.
    pub places: Arc<Vec<spaces::Place>>,
    /// Questions and themes of the game's shrines.
    pub prompts: Arc<Vec<spaces::message::Prompt>>,
    /// Why the install could not be read.
    pub error: Option<String>,
    rx: Option<Receiver<Piece>>,
    waiting: usize,
}

enum Piece {
    Install(GameInstall),
    Outfits(Arc<AssetCatalog>),
    Styles(Arc<AssetCatalog>, Arc<StyleIndex>),
    Anims(Box<AnimLibrary>),
    Levels(Vec<LevelInfo>),
    StageMeshes(Vec<StageMeshEntry>),
    WorldTextures(HashMap<String, String>),
    Textures(TextureCatalog),
    Sounds(AudioIndex),
    World(Box<World>),
    Items(Box<spaces::Items>, Vec<spaces::message::Prompt>),
    Places(Vec<spaces::Place>),
    Failed(String),
    Done,
}

impl Library {
    /// Starts reading the install at `root`.
    pub fn open(root: &Path, ctx: &egui::Context) -> Self {
        Self::open_with(root, ctx, Cache::open(DIRS.dir_name, root))
    }

    pub fn open_with(root: &Path, ctx: &egui::Context, cache: Cache) -> Self {
        let (tx, rx) = channel();
        let data = root.to_path_buf();
        let mut waiting = 0;
        let mut run = |work: Box<dyn FnOnce(&Sender<Piece>) + Send>| {
            waiting += 1;
            let (tx, ctx) = (tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                work(&tx);
                let _ = tx.send(Piece::Done);
                ctx.request_repaint();
            });
        };

        let (r, c, wake) = (root.to_path_buf(), cache.clone(), ctx.clone());
        run(Box::new(move |tx| {
            let mut catalog = match AssetCatalog::load(&r) {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Piece::Failed(format!("{e:#}")));
                    return;
                }
            };
            let colours = match c.get("swatches") {
                Some(s) => s,
                None => {
                    // First start with this game version: show the closet now, colours later.
                    let _ = tx.send(Piece::Outfits(Arc::new(catalog.clone())));
                    wake.request_repaint();
                    let s = suggest::closet_swatches(&catalog);
                    c.put("swatches", &s);
                    s
                }
            };
            suggest::apply_swatches(&mut catalog, &colours);
            let styles = Arc::new(StyleIndex::new(&catalog));
            let _ = tx.send(Piece::Styles(Arc::new(catalog), styles));
        }));

        let d = data.clone();
        run(Box::new(move |tx| match AnimLibrary::load(&d) {
            Ok(mut lib) => {
                // Sky's own cape and hair wind clips, shared by every render.
                let layers = data::kid::wind::WindLayers::from_library(&mut lib);
                data::kid::wind::install_layers(layers.map(Arc::new));
                let _ = tx.send(Piece::Anims(Box::new(lib)));
            }
            Err(e) => {
                let _ = tx.send(Piece::Failed(format!("Emotes could not be read: {e:#}")));
            }
        }));

        let (r, c) = (root.to_path_buf(), cache.clone());
        run(Box::new(move |tx| match GameInstall::open(&r) {
            Ok(i) => {
                let _ = tx.send(Piece::Levels(
                    i.levels.iter().filter(|l| !data::game::install::is_internal_level(&l.id)).cloned().collect(),
                ));
                let levels: Vec<LevelInfo> = i.levels.iter().filter(|l| !data::game::install::is_internal_level(&l.id)).cloned().collect();
                let _ = tx.send(Piece::Install(i));
                let _ = tx.send(Piece::Places(c.get_or("shared-spaces", || spaces::places::load(&levels))));
            }
            Err(e) => {
                let _ = tx.send(Piece::Failed(format!("{e:#}")));
            }
        }));

        run(Box::new(move |tx| {
            let _ = tx.send(Piece::StageMeshes(maps::discover_stage_meshes(&data)));
            let _ = tx.send(Piece::WorldTextures(
                cache.get_or("world-textures", || maps::build_world_mesh_texture_index(&data)),
            ));
        }));

        let r = root.to_path_buf();
        run(Box::new(move |tx| {
            let world = World::load(&r);
            let items = spaces::Items::load(&r, &world.strings);
            let prompts = spaces::message::load_prompts(&r, &world.strings).unwrap_or_default();
            let _ = tx.send(Piece::World(Box::new(world)));
            match items {
                Ok(i) => {
                    let _ = tx.send(Piece::Items(Box::new(i), prompts));
                }
                Err(e) => {
                    let _ = tx.send(Piece::Failed(format!("The items for shared spaces could not be read: {e:#}")));
                }
            }
        }));

        let r = root.to_path_buf();
        run(Box::new(move |tx| match TextureCatalog::open(&r) {
            Ok(c) => {
                let _ = tx.send(Piece::Textures(c));
            }
            Err(e) => {
                let _ = tx.send(Piece::Failed(format!("Textures could not be read: {e:#}")));
            }
        }));

        let assets = data::game::install::assets_dir(root);
        run(Box::new(move |tx| match AudioIndex::build(&assets, &Progress::default()) {
            Ok(i) => {
                let _ = tx.send(Piece::Sounds(i));
            }
            Err(e) => {
                let _ = tx.send(Piece::Failed(format!("Sounds could not be read: {e:#}")));
            }
        }));

        Self { root: Some(root.to_path_buf()), rx: Some(rx), waiting, ..Self::default() }
    }

    /// Takes in what has arrived. True when something did.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut pieces = Vec::new();
        while let Ok(p) = rx.try_recv() {
            pieces.push(p);
        }
        let any = !pieces.is_empty();
        for p in pieces {
            match p {
                Piece::Install(i) => self.install = Some(Arc::new(i)),
                Piece::Outfits(c) => self.set_outfits(c),
                Piece::Styles(c, s) => {
                    self.set_outfits(c);
                    self.styles = Some(s);
                }
                Piece::Anims(lib) => {
                    self.clips = lib
                        .all_entries
                        .iter()
                        .map(|e| (ClipRef { pack: e.pack_name.clone(), name: e.name.clone() }, Arc::new(e.clone())))
                        .collect();
                    self.gaits = Gaits::find(&lib.all_entries);
                    self.anims = Some(*lib);
                }
                Piece::Levels(l) => self.levels = Arc::new(l),
                Piece::StageMeshes(m) => self.stage_meshes = Arc::new(m),
                Piece::WorldTextures(t) => self.world_textures = Arc::new(t),
                Piece::Textures(t) => self.textures = Some(Arc::new(t)),
                Piece::Sounds(s) => self.sounds = Some(Arc::new(s)),
                Piece::World(w) => {
                    self.feet = crate::stage::play::Feet::find(&w.anim_packs);
                    self.world = Some(Arc::from(w));
                }
                Piece::Items(i, p) => {
                    self.items = Some(Arc::from(i));
                    self.prompts = Arc::new(p);
                }
                Piece::Places(p) => self.places = Arc::new(p),
                Piece::Failed(e) => {
                    eprintln!("{e}");
                    self.error.get_or_insert(e);
                }
                Piece::Done => self.waiting = self.waiting.saturating_sub(1),
            }
        }
        if self.waiting == 0 {
            self.rx = None;
        }
        any
    }

    /// Makes the project's animations clips that anything can play. Cheap when none changed.
    pub fn follow_animations(&mut self, motions: &[Motion]) {
        let Some(anims) = self.anims.as_mut() else { return };
        if anims.rest().is_none()
            && let Some(c) = &self.outfits
            && let Some(rest) = rest_of(c)
        {
            anims.set_rest(Arc::new(rest));
            self.own.clear();
        }
        if self.own == motions {
            return;
        }
        for gone in self.own.iter().filter(|m| !motions.iter().any(|n| n.id == m.id)) {
            anims.forget_own(gone.id);
        }
        self.clips.retain(|k, _| own_id(&k.pack).is_none_or(|id| motions.iter().any(|m| m.id == id)));
        for m in motions.iter().filter(|m| !self.own.contains(m)) {
            if let Some(e) = anims.set_own(m) {
                self.clips.insert(ClipRef { pack: e.pack_name.clone(), name: e.name.clone() }, Arc::new(e));
            }
        }
        self.own = motions.to_vec();
    }

    /// The user's animations: names and clips, in the order of the project.
    pub fn own(&self) -> impl Iterator<Item = (&str, ClipRef)> {
        self.own.iter().map(|m| {
            let c = own_clip(m.id);
            (m.name.as_str(), ClipRef { pack: c.pack, name: c.name })
        })
    }

    fn set_outfits(&mut self, c: Arc<AssetCatalog>) {
        self.icons.set_catalog(&c);
        self.outfits = Some(c);
    }

    /// Something is still being read.
    pub fn is_loading(&self) -> bool {
        self.waiting > 0
    }

    /// Waits for everything, for tests and command-line tools.
    pub fn wait(&mut self) {
        while let Some(rx) = &self.rx {
            if let Ok(p) = rx.recv() {
                let (tx, one) = channel();
                let rest = self.rx.replace(one);
                let _ = tx.send(p);
                self.poll();
                if self.waiting > 0 {
                    self.rx = rest;
                }
            } else {
                self.rx = None;
            }
        }
    }

    /// The clips a kid plays: its emote, or the game's idle stance when it has none.
    pub fn clips_of(&self, play: &Play) -> Vec<ClipRef> {
        if play.clips.is_empty() { self.gaits.clip(Gait::Idle).cloned().into_iter().collect() } else { play.clips.clone() }
    }

    /// The clip a project names. Files from older apps may lack the pack's name.
    pub fn clip(&self, r: &ClipRef) -> Option<&Arc<AnimEntryMeta>> {
        self.clips.get(r).or_else(|| self.clips.iter().find(|(k, _)| k.name == r.name).map(|(_, v)| v))
    }

    pub fn level(&self, id: &str) -> Option<&LevelInfo> {
        self.levels.iter().find(|l| l.id == id)
    }
}

/// The T-pose of the kid, from the body every outfit starts with.
fn rest_of(c: &AssetCatalog) -> Option<Rest> {
    let body = c.items.get(*c.default_equipped().get(&OutfitSlot::Body)?)?;
    let mesh = data::game::mesh::load_mesh_file(c.resolve_mesh_path(&body.raw.mesh)?).ok()?;
    Rest::new(mesh.bones)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_arrives() {
        let Some(root) = data::testing::game_root("every_part_arrives") else { return };
        let mut lib = Library::open_with(&root, &egui::Context::default(), Cache::none());
        lib.wait();
        assert_eq!(lib.error, None);
        assert!(!lib.is_loading());
        assert!(lib.install.is_some() && lib.styles.is_some() && lib.anims.is_some());
        assert!(lib.outfits.as_ref().unwrap().items.len() > 500);
        assert!(lib.levels.len() > 20 && !lib.stage_meshes.is_empty() && !lib.world_textures.is_empty());
        assert!(lib.world.is_some() && lib.textures.is_some() && lib.sounds.is_some());
        assert!(lib.items.as_ref().unwrap().all().len() > 300 && lib.places.iter().any(|p| p.nest) && !lib.prompts.is_empty());
        let clip = lib.anims.as_ref().unwrap().all_entries[0].clone();
        let r = ClipRef { pack: clip.pack_name.clone(), name: clip.name.clone() };
        assert_eq!(lib.clip(&r).unwrap().name, clip.name);
        assert!(lib.clip(&ClipRef { pack: String::new(), name: clip.name }).is_some());
    }

    #[test]
    fn a_wrong_folder_is_an_error_not_a_hang() {
        let mut lib = Library::open_with(&std::env::temp_dir(), &egui::Context::default(), Cache::none());
        lib.wait();
        assert!(lib.error.is_some());
    }
}

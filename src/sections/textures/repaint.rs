//! The user's own pictures in place of the game's: made here, kept in the project, drawn on
//! kids by the stage, and read again when an image editor saves them.

use super::Textures;
use super::load::decode_picture;
use crate::core::{Cx, Job, Pick, jobs, pick, pixels};
use anyhow::{Context, Result};
use data::game::texture::catalog::{TextureEntry, UsageKind};
use data::game::texture::decode::{self, TexCache};
use data::game::texture::edits::{self, Edits, ResizeFilter, Rgba};
use data::game::texture::items::{Items, texture_key};
use data::game::texture::{Texture, atlas, export, save};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// Every name the game asks for this texture by: its file and its entries in the image list.
pub fn names_of(e: &TextureEntry) -> impl Iterator<Item = &str> {
    std::iter::once(e.stem.as_str()).chain(e.names.iter().map(String::as_str).filter(|n| *n != e.stem))
}

pub fn picture_for<'a>(e: &TextureEntry, repaints: &'a BTreeMap<String, PathBuf>) -> Option<&'a PathBuf> {
    names_of(e).find_map(|n| repaints.get(n))
}

/// A picture ready to be used.
pub struct Painted {
    entry: usize,
    path: PathBuf,
    /// Show it in the system's image editor.
    open: bool,
    /// Made from the adjustments, which are part of it now.
    adjusted: bool,
    note: Option<String>,
}

#[derive(Default)]
pub struct Painting {
    pub(super) job: Option<Job<Painted>>,
    /// The texture a file is being chosen for.
    replace: Option<(usize, Option<Pick>)>,
}

impl Textures {
    /// The texture file behind the selection; a sprite has none of its own.
    pub(super) fn selected_texture(&self) -> Option<(Arc<Items>, usize)> {
        let items = self.items.clone()?;
        let it = items.items.get(self.selected?)?;
        let entry = it.entry;
        (!it.is_sprite()).then_some((items, entry))
    }

    /// The user's picture for the selected texture.
    pub(super) fn picture_of_selected(&self, cx: &Cx) -> Option<PathBuf> {
        let (items, entry) = self.selected_texture()?;
        picture_for(&items.catalog.entries[entry], &cx.session.project.repaints).cloned()
    }

    /// Opens the picture in the system's image editor, making a copy of the game's first.
    pub(super) fn edit_outside(&mut self, cx: &mut Cx) {
        if let Some(path) = self.picture_of_selected(cx) {
            if let Err(e) = open_outside(&path) {
                cx.notes.error(format!("No program opened the picture: {e:#}"));
            }
            return;
        }
        let Some((items, entry)) = self.selected_texture() else { return };
        self.paint(cx, "Making a copy to paint", move |dir| {
            let img = game_picture(&items, entry)?;
            let path = write(dir, &items.catalog.entries[entry].stem, &img)?;
            Ok(Painted { entry, path, open: true, adjusted: false, note: None })
        });
    }

    pub(super) fn ask_replace(&mut self, cx: &mut Cx) {
        let Some((_, entry)) = self.selected_texture() else { return };
        let pick = Pick::open(cx.ctx, &cx.prefs.exports(), "Use your own picture", Some(("Pictures", &["png", "ktx"])));
        self.painting.replace = Some((entry, Some(pick)));
    }

    /// Uses the file at `path` for a texture, in the game's size.
    pub(super) fn replace_with(&mut self, entry: usize, path: PathBuf, cx: &mut Cx) {
        let Some(items) = self.items.clone() else { return };
        self.paint(cx, "Reading your picture", move |dir| {
            let e = &items.catalog.entries[entry];
            let is_png = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("png"));
            let img = if is_png {
                let (w, h, px) = data::image::decode_png_rgba(&std::fs::read(&path)?).with_context(|| format!("{} is not a PNG the app can read", path.display()))?;
                Rgba::new(w, h, px)
            } else {
                let tex = Texture::load(&path)?;
                let single = tex.format().is_single_channel();
                let img = tex.decode(0, 0)?;
                let mut px = img.to_rgba8_signed();
                if single {
                    decode::expand_single(&mut px);
                }
                Rgba::new(img.width, img.height, px)
            };
            let (w, h) = (e.width().max(1), e.height().max(1));
            let fits = (img.width, img.height) == (w, h);
            if fits && is_png && atlas::ensure_outside_install(&path).is_ok() {
                return Ok(Painted { entry, path, open: false, adjusted: false, note: None });
            }
            let note = (!fits).then(|| format!("Resized from {} \u{d7} {} to the game's {w} \u{d7} {h}", img.width, img.height));
            let img = if fits { img } else { edits::resize(&img, w, h, ResizeFilter::Lanczos3) };
            Ok(Painted { entry, path: write(dir, &e.stem, &img)?, open: false, adjusted: false, note })
        });
    }

    /// Makes the adjustments permanent in a picture of the user's.
    pub(super) fn apply_adjustments(&mut self, cx: &mut Cx) {
        let Some((items, entry)) = self.selected_texture() else { return };
        let (edits, from) = (self.edits.clone(), self.picture_of_selected(cx).filter(|_| !self.view.before));
        self.paint(cx, "Painting your adjustments", move |dir| {
            let e = &items.catalog.entries[entry];
            let img = adjusted_picture(&items, entry, from.as_deref(), &edits)?;
            Ok(Painted { entry, path: write(dir, &e.stem, &img)?, open: false, adjusted: true, note: None })
        });
    }

    pub(super) fn put_back(&mut self, cx: &mut Cx) {
        let Some((items, entry)) = self.selected_texture() else { return };
        for n in names_of(&items.catalog.entries[entry]) {
            cx.session.project.repaints.remove(n);
        }
        cx.notes.info("The game's picture is back");
    }

    fn paint(&mut self, cx: &mut Cx, label: &str, work: impl FnOnce(&Path) -> Result<Painted> + Send + 'static) {
        if self.painting.job.is_some() {
            return;
        }
        let dir = cx.prefs.exports().join("Repaints");
        self.painting.job = Some(Job::start(cx.jobs, cx.ctx, label, move |_| work(&dir)));
    }

    /// Takes in finished pictures. Runs in every section.
    pub(super) fn poll_painting(&mut self, cx: &mut Cx) {
        if let Some((entry, slot)) = &mut self.painting.replace {
            let (entry, chosen) = (*entry, pick::chosen(slot));
            if slot.is_none() {
                self.painting.replace = None;
            }
            if let Some(path) = chosen {
                self.replace_with(entry, path, cx);
            }
        }
        let Some(done) = jobs::take(&mut self.painting.job) else { return };
        let (p, Some(items)) = (match done {
            Ok(p) => p,
            Err(e) => {
                cx.notes.error(format!("The texture was not repainted: {e:#}"));
                return;
            }
        }, self.items.clone()) else { return };
        let Some(e) = items.catalog.entries.get(p.entry) else { return };
        for n in names_of(e) {
            cx.session.project.repaints.insert(n.to_owned(), p.path.clone());
        }
        self.view.before = false;
        if p.adjusted {
            self.edits = Edits::default();
        }
        let name = p.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if p.open {
            match open_outside(&p.path) {
                Ok(()) => cx.notes.saved(format!("Paint over {name} and save it; the app follows"), p.path),
                Err(_) => cx.notes.saved(format!("Paint over {name} in any image editor; the app follows"), p.path),
            }
        } else {
            cx.notes.saved(p.note.unwrap_or_else(|| format!("{} uses {name} now", e.stem)), p.path);
        }
    }

    /// Follows the project's pictures after a change, an undo, or another program's save.
    /// Returns true when a file changed in place.
    pub(super) fn follow_repaints(&mut self, cx: &mut Cx, watching: bool) -> bool {
        let repaints = &cx.session.project.repaints;
        let files: std::collections::BTreeSet<&PathBuf> = repaints.values().collect();
        self.watch.set(cx.ctx, if watching { files.into_iter().cloned().collect() } else { Vec::new() });
        let saved = self.watch.take_changed();
        if let Some(items) = self.items.clone()
            && (self.followed.as_ref() != Some(repaints) || !saved.is_empty())
        {
            let by_item: HashMap<usize, PathBuf> = items
                .catalog
                .entries
                .iter()
                .filter_map(|e| Some((items.index(&texture_key(&e.stem))?, picture_for(e, repaints)?.clone())))
                .collect();
            let again: Vec<usize> = by_item.iter().filter(|(_, p)| saved.contains(p)).map(|(i, _)| *i).collect();
            let mut keys: Vec<String> = by_item.keys().map(|i| items.items[*i].key.clone()).collect();
            keys.sort();
            self.repainted = keys;
            self.dirty = true;
            let mine = self.selected.and_then(|i| by_item.get(&i).cloned());
            if let Some(t) = &mut self.thumbs {
                t.set_repaints(by_item);
                t.forget(&again);
            }
            if mine != self.shown_picture || mine.as_ref().is_some_and(|m| saved.contains(m)) {
                self.reload(cx);
            }
            self.followed = Some(cx.session.project.repaints.clone());
        }
        !saved.is_empty()
    }

    /// Who wears the selected texture: without anyone, a repaint is not seen on the stage.
    pub(super) fn worn(&self) -> bool {
        self.selected_texture().is_some_and(|(l, e)| l.usage.has(&l.catalog.entries[e].stem, UsageKind::Outfit))
    }
}

/// The largest mip as the stage sees it, one-channel data spread to grey.
fn game_picture(items: &Items, entry: usize) -> Result<Rgba> {
    let i = items.texture_item(entry).context("the texture is gone")?;
    Ok(save::prepare_rgba(&decode::decode_item(&TexCache::new(1), items, i, 0, 0)?, false, None))
}

/// The game's picture, or the user's at `from`, with `edits`, in the game's size.
fn adjusted_picture(items: &Items, entry: usize, from: Option<&Path>, edits: &Edits) -> Result<Rgba> {
    let i = items.texture_item(entry).context("the texture is gone")?;
    let d = match from {
        Some(p) => decode_picture(p)?,
        None => decode::decode_item(&TexCache::new(1), items, i, 0, 0)?,
    };
    let img = save::prepare_rgba(&d, false, Some(edits));
    let e = &items.catalog.entries[entry];
    let (w, h) = (e.width().max(1), e.height().max(1));
    Ok(if (img.width, img.height) == (w, h) { img } else { edits::resize(&img, w, h, ResizeFilter::Lanczos3) })
}

/// Writes a new file and never over an old one: undo goes back to the picture before.
fn write(dir: &Path, stem: &str, img: &Rgba) -> Result<PathBuf> {
    let path = dir.join(format!("{}.png", save::sanitize(stem)));
    atlas::ensure_outside_install(&path)?;
    let bytes = pixels::encode_png_bytes(img.width, img.height, &img.px)?;
    let path = save::free_path(&path, &bytes);
    export::write_file(&path, &bytes)?;
    Ok(path)
}

/// Opens a picture in whatever the system uses for pictures.
fn open_outside(path: &Path) -> Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    std::process::Command::new("explorer").arg(path).spawn()?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(path).spawn()?;
    #[cfg(any(target_os = "android", target_os = "ios"))]
    phone::share(path);
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    std::process::Command::new("xdg-open").arg(path).spawn()?;
    Ok(())
}

#[derive(Default)]
struct Watched {
    files: Vec<(PathBuf, Option<SystemTime>)>,
    changed: Vec<PathBuf>,
    stop: bool,
}

/// Looks at the files' times on its own thread, so the window can sleep until one changes.
#[derive(Default)]
pub struct Watch {
    shared: Arc<(Mutex<Watched>, Condvar)>,
    files: Vec<PathBuf>,
    running: bool,
}

fn time_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Watch {
    fn set(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        if files == self.files {
            return;
        }
        if !self.running {
            self.running = true;
            let (shared, ctx) = (self.shared.clone(), ctx.clone());
            std::thread::spawn(move || watch(&shared, &ctx));
        }
        let mut w = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        // A file that is watched again after a pause may have changed meanwhile: its old time
        // is kept in `files` and compared by the thread.
        let old = std::mem::take(&mut w.files);
        w.files = files.iter().map(|f| (f.clone(), old.iter().find(|(o, _)| o == f).map_or_else(|| time_of(f), |o| o.1))).collect();
        self.files = files;
        self.shared.1.notify_all();
    }

    fn take_changed(&mut self) -> Vec<PathBuf> {
        if !self.running {
            return Vec::new();
        }
        std::mem::take(&mut self.shared.0.lock().unwrap_or_else(PoisonError::into_inner).changed)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        self.shared.1.notify_all();
    }
}

fn watch(shared: &(Mutex<Watched>, Condvar), ctx: &egui::Context) {
    const EVERY: Duration = Duration::from_millis(700);
    // Changed, but perhaps still being written: reported once the time stands still.
    let mut unsettled: HashMap<PathBuf, Option<SystemTime>> = HashMap::new();
    let mut w = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        w = if w.files.is_empty() {
            shared.1.wait(w).unwrap_or_else(PoisonError::into_inner)
        } else {
            shared.1.wait_timeout(w, EVERY).unwrap_or_else(PoisonError::into_inner).0
        };
        if w.stop {
            return;
        }
        let files = w.files.clone();
        drop(w);
        let now: Vec<_> = files.iter().map(|(f, _)| time_of(f)).collect();
        w = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        for ((f, old), new) in files.into_iter().zip(now) {
            if new == old || new.is_none() {
                unsettled.remove(&f);
            } else if unsettled.insert(f.clone(), new) == Some(new) {
                unsettled.remove(&f);
                if let Some(slot) = w.files.iter_mut().find(|(g, _)| *g == f) {
                    slot.1 = new;
                }
                w.changed.push(f);
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_is_noticed_once() {
        let dir = std::env::temp_dir().join(format!("toybox-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.png");
        std::fs::write(&f, b"1").unwrap();
        let mut w = Watch::default();
        w.set(&egui::Context::default(), vec![f.clone()]);
        std::thread::sleep(Duration::from_millis(900));
        assert!(w.take_changed().is_empty());
        std::fs::write(&f, b"22").unwrap();
        let mut seen = Vec::new();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(50));
            seen.append(&mut w.take_changed());
        }
        assert_eq!(seen, vec![f]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The stage looks a repaint up by the exact name an outfit asks for.
    #[test]
    fn every_outfit_texture_is_covered_by_name() {
        let Some(root) = data::testing::game_root("repaint names") else { return };
        let textures = data::game::texture::catalog::TextureCatalog::open(&root).unwrap();
        let outfits = data::kid::catalog::AssetCatalog::load(&root).unwrap();
        let mut missed = Vec::new();
        for item in &outfits.items {
            for name in [&item.raw.diffuse_tex, &item.raw.paint_tex, &item.raw.attrib_tex, &item.raw.mask_tex, &item.raw.norm_tex] {
                if outfits.resolve_image_path(name).is_none() {
                    continue;
                }
                let found = textures.find(name).is_some_and(|e| names_of(e).any(|n| n == name));
                if !found && !missed.contains(name) {
                    missed.push(name.clone());
                }
            }
        }
        assert!(missed.is_empty(), "{} names are not covered: {:?}", missed.len(), &missed[..missed.len().min(12)]);
    }
}

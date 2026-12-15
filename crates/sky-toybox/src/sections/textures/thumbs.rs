//! Small pictures of textures and sprites, made on worker threads.
//!
//! The list asks for what it shows, every frame; whatever scrolled away before its turn is
//! dropped. Pictures are kept on disk, keyed by the texture file's size and time, and a
//! bounded number stays on the graphics card. While a filter needs to know about pixels
//! (alpha, normal maps), the workers also go through everything else.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sky_data::game::texture::channels::{self, ChannelStats};
use sky_data::game::texture::decode::TexCache;
use sky_data::game::texture::edits::{self, ResizeFilter, Rgba};
use sky_data::game::texture::export as png_out;
use sky_data::game::texture::items::{ItemKind, ItemMeta, Items};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Longest edge of a picture, in pixels.
const EDGE: u32 = 192;
const INDEX: &str = "index.json";
/// Pictures kept on the graphics card: more than a large window shows at the smallest size.
const ON_CARD: usize = 640;
const UPLOADS_PER_FRAME: usize = 24;

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    stamp: String,
    meta: ItemMeta,
}

struct Done {
    generation: u64,
    item: usize,
    /// `None` when only the facts were wanted.
    image: Option<egui::ColorImage>,
    /// `None` when the texture could not be read.
    meta: Option<ItemMeta>,
}

#[derive(Default)]
struct Queue {
    items: Option<Arc<Items>>,
    generation: u64,
    /// What the list shows and does not have yet, in reading order.
    wanted: VecDeque<usize>,
    /// Being worked on, so the next frame does not ask again.
    busy: HashSet<usize>,
    /// Everything else, while a filter needs it.
    rest: VecDeque<usize>,
    /// The user's pictures by texture item.
    repaints: HashMap<usize, PathBuf>,
    stop: bool,
}

/// A decoded atlas (entry, width, height, RGBA8), kept for cutting its sprites.
type Atlas = (usize, u32, u32, Arc<Vec<u8>>);

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    cache: TexCache,
    atlases: Mutex<VecDeque<Atlas>>,
    dir: Option<PathBuf>,
    index: Mutex<HashMap<String, Record>>,
    dirty: AtomicBool,
    ctx: egui::Context,
}

/// The data behind a lock is plain, so a worker that died does not make it useless.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct Thumbs {
    shared: Arc<Shared>,
    rx: Receiver<Done>,
    threads: Vec<std::thread::JoinHandle<()>>,
    pictures: HashMap<usize, (egui::TextureHandle, u64)>,
    failed: HashSet<usize>,
    /// What is known about the pixels, by item key.
    pub meta: HashMap<String, ItemMeta>,
    asked: Vec<usize>,
    sent: Vec<usize>,
    frame: u64,
    generation: u64,
    /// Items whose facts are known, and all of them, while going through everything.
    survey: Option<(usize, usize)>,
}

impl Thumbs {
    /// `dir` is where pictures are kept; `None` keeps none.
    pub fn new(ctx: &egui::Context, dir: Option<PathBuf>) -> Self {
        let index = dir.as_ref().and_then(|d| serde_json::from_slice(&std::fs::read(d.join(INDEX)).ok()?).ok()).unwrap_or_default();
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            cache: TexCache::new(12),
            atlases: Mutex::default(),
            dir,
            index: Mutex::new(index),
            dirty: AtomicBool::new(false),
            ctx: ctx.clone(),
        });
        let (tx, rx) = channel();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 6);
        let threads = (0..threads).filter_map(|n| {
            let (s, tx) = (shared.clone(), tx.clone());
            std::thread::Builder::new().name(format!("texture-tiles-{n}")).spawn(move || worker(&s, &tx)).ok()
        });
        Self {
            rx,
            threads: threads.collect(),
            shared,
            pictures: HashMap::new(),
            failed: HashSet::new(),
            meta: HashMap::new(),
            asked: Vec::new(),
            sent: Vec::new(),
            frame: 0,
            generation: 0,
            survey: None,
        }
    }

    /// Starts over with another install's textures.
    pub fn set_items(&mut self, items: Arc<Items>) {
        {
            let index = lock(&self.shared.index);
            self.meta = items.items.iter().filter_map(|it| Some((it.key.clone(), index.get(&it.key)?.meta))).collect();
        }
        self.pictures.clear();
        self.failed.clear();
        self.sent.clear();
        self.survey = None;
        self.generation += 1;
        self.shared.cache.clear();
        lock(&self.shared.atlases).clear();
        let mut q = lock(&self.shared.queue);
        *q = Queue { items: Some(items), generation: self.generation, stop: q.stop, ..Queue::default() };
    }

    /// The user's pictures by texture item. Tiles whose picture changed are made again.
    pub fn set_repaints(&mut self, repaints: HashMap<usize, PathBuf>) {
        let mut q = lock(&self.shared.queue);
        let changed: Vec<usize> =
            q.repaints.keys().chain(repaints.keys()).copied().filter(|i| q.repaints.get(i) != repaints.get(i)).collect();
        q.repaints = repaints;
        drop(q);
        self.forget(&changed);
    }

    /// Drops the tiles of `items`, so they are made again.
    pub fn forget(&mut self, items: &[usize]) {
        for i in items {
            self.pictures.remove(i);
            self.failed.remove(i);
        }
        self.sent.clear();
    }

    /// The picture of `item`, or a request for it.
    pub fn get(&mut self, item: usize) -> Option<&egui::TextureHandle> {
        if !self.pictures.contains_key(&item) {
            if !self.failed.contains(&item) {
                self.asked.push(item);
            }
            return None;
        }
        let (t, seen) = self.pictures.get_mut(&item)?;
        *seen = self.frame;
        Some(t)
    }

    pub fn failed(&self, item: usize) -> bool {
        self.failed.contains(&item)
    }

    /// Takes in finished work. True when facts about pixels arrived.
    pub fn poll(&mut self) -> bool {
        self.frame += 1;
        let (mut news, mut uploads) = (false, 0);
        while uploads < UPLOADS_PER_FRAME {
            let Ok(d) = self.rx.try_recv() else { break };
            if d.generation != self.generation {
                continue;
            }
            let Some(meta) = d.meta else {
                self.failed.insert(d.item);
                continue;
            };
            let key = lock(&self.shared.queue).items.as_ref().map(|l| l.items[d.item].key.clone());
            if let Some(key) = key {
                news |= self.meta.insert(key, meta) != Some(meta);
            }
            if let Some(image) = d.image {
                let t = self.shared.ctx.load_texture("texture-tile", image, egui::TextureOptions::LINEAR);
                self.pictures.insert(d.item, (t, self.frame));
                uploads += 1;
            }
        }
        if uploads == UPLOADS_PER_FRAME {
            self.shared.ctx.request_repaint();
        }
        if let Some((done, total)) = &mut self.survey {
            *done = self.meta.len().min(*total);
        }
        if self.pictures.len() > ON_CARD {
            let mut ages: Vec<(u64, usize)> = self.pictures.iter().map(|(&i, (_, f))| (*f, i)).collect();
            ages.sort_unstable();
            for (_, i) in ages.into_iter().take(ON_CARD / 4) {
                self.pictures.remove(&i);
            }
        }
        news
    }

    /// Hands what this frame asked for to the workers, in place of what they had not begun.
    pub fn flush(&mut self) {
        if self.asked != self.sent {
            let mut q = lock(&self.shared.queue);
            q.wanted = self.asked.iter().copied().filter(|i| !q.busy.contains(i)).collect();
            drop(q);
            self.shared.wake.notify_all();
            std::mem::swap(&mut self.sent, &mut self.asked);
        }
        self.asked.clear();
    }

    /// Looks at every texture (or stops doing so), for filters on alpha and content.
    pub fn survey(&mut self, on: bool) {
        if on == self.survey.is_some() {
            return;
        }
        let mut q = lock(&self.shared.queue);
        let Some(items) = q.items.clone() else { return };
        if on {
            // Sprites after textures and by atlas, so each atlas is decoded once.
            let mut order: Vec<usize> = (0..items.items.len()).filter(|&i| !self.meta.contains_key(&items.items[i].key)).collect();
            order.sort_by_key(|&i| (items.items[i].is_sprite(), items.items[i].entry, i));
            q.rest = order.into();
            self.survey = Some((self.meta.len(), items.items.len()));
        } else {
            q.rest.clear();
            self.survey = None;
        }
        drop(q);
        self.shared.wake.notify_all();
    }

    /// Looked at, and all, while a survey is under way.
    pub fn surveying(&self) -> Option<(usize, usize)> {
        let q = lock(&self.shared.queue);
        self.survey.filter(|_| !q.rest.is_empty())
    }

    /// Nothing asked for is missing and nothing is being made.
    #[cfg(test)]
    pub fn idle(&self) -> bool {
        let q = lock(&self.shared.queue);
        q.wanted.is_empty() && q.busy.is_empty() && q.rest.is_empty() && self.sent.iter().all(|i| self.pictures.contains_key(i) || self.failed.contains(i))
    }

    pub fn save_index(&self) {
        save_index(&self.shared);
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        lock(&self.shared.queue).stop = true;
        self.shared.wake.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        save_index(&self.shared);
    }
}

fn save_index(s: &Shared) {
    let Some(dir) = &s.dir else { return };
    if !s.dirty.swap(false, Ordering::Relaxed) {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(&*lock(&s.index)) else { return };
    let tmp = dir.join("index.tmp");
    // Losing the index only costs time at the next start.
    let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&tmp, bytes)).and_then(|()| std::fs::rename(&tmp, dir.join(INDEX)));
}

fn worker(s: &Shared, tx: &Sender<Done>) {
    let mut q = lock(&s.queue);
    loop {
        if q.stop {
            return;
        }
        let next = q.wanted.pop_front().map(|i| (i, true)).or_else(|| q.rest.pop_front().map(|i| (i, false)));
        let (Some((item, picture)), Some(items)) = (next, q.items.clone()) else {
            q = s.wake.wait(q).unwrap_or_else(std::sync::PoisonError::into_inner);
            continue;
        };
        q.busy.insert(item);
        let (generation, repaint) = (q.generation, q.repaints.get(&item).cloned());
        drop(q);
        // A texture that trips the decoder must not take the worker with it.
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match repaint {
            Some(p) if picture => painted(&p),
            _ => process(s, &items, item, picture),
        }));
        let (image, meta) = match made {
            Ok(Ok((image, meta))) => (image, Some(meta)),
            _ => (None, None),
        };
        let _ = tx.send(Done { generation, item, image, meta });
        s.ctx.request_repaint();
        q = lock(&s.queue);
        if q.generation == generation {
            q.busy.remove(&item);
        }
    }
}

fn stamp(path: &Path, region: Option<[f32; 4]>) -> String {
    let m = std::fs::metadata(path).ok();
    let len = m.as_ref().map_or(0, std::fs::Metadata::len);
    let at = m.and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    match region {
        Some(uv) => format!("{len}-{at}-{uv:?}"),
        None => format!("{len}-{at}"),
    }
}

fn file_of(dir: &Path, key: &str) -> PathBuf {
    // FNV-1a: short, and the same from run to run.
    let h = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    dir.join(format!("{h:016x}.png"))
}

fn to_egui(img: &Rgba) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.px)
}

fn small(img: Rgba) -> Rgba {
    let edge = img.width.max(img.height);
    if edge <= EDGE {
        return img;
    }
    let side = |v: u32| ((u64::from(v) * u64::from(EDGE) + u64::from(edge) / 2) / u64::from(edge)).max(1) as u32;
    edits::resize(&img, side(img.width), side(img.height), ResizeFilter::Bilinear)
}

type Made = (Option<egui::ColorImage>, ItemMeta);

/// The user's own picture. It changes while they paint, so it is not kept on disk.
fn painted(path: &Path) -> Result<Made> {
    let (w, h, px) = sky_data::image::decode_png_rgba(&std::fs::read(path)?)?;
    let meta = ItemMeta { has_alpha: ChannelStats::compute(&px).has_alpha(), content: 0 };
    Ok((Some(to_egui(&small(Rgba::new(w, h, px)))), meta))
}

fn process(s: &Shared, items: &Items, index: usize, picture: bool) -> Result<Made> {
    let item = items.items.get(index).context("no such item")?;
    let entry = items.catalog.entries.get(item.entry).context("no such texture")?;
    let stamp = stamp(&entry.path, item.region.and_then(|r| items.catalog.regions.get(r)).map(|r| r.uv));
    let file = s.dir.as_ref().map(|d| file_of(d, &item.key));
    let known = lock(&s.index).get(&item.key).filter(|r| r.stamp == stamp).map(|r| r.meta);
    if let Some(meta) = known {
        if !picture {
            return Ok((None, meta));
        }
        if let Some((w, h, px)) = file.as_ref().and_then(|f| sky_data::image::decode_png_rgba(&std::fs::read(f).ok()?).ok()) {
            return Ok((Some(to_egui(&Rgba::new(w, h, px))), meta));
        }
    }
    let (img, meta) = make(s, items, index)?;
    if let (Some(f), Ok(bytes)) = (&file, png_out::encode_rgba8(img.width, img.height, &img.px, false)) {
        let _ = png_out::write_file(f, &bytes);
    }
    lock(&s.index).insert(item.key.clone(), Record { stamp, meta });
    s.dirty.store(true, Ordering::Relaxed);
    Ok((picture.then(|| to_egui(&img)), meta))
}

fn make(s: &Shared, items: &Items, index: usize) -> Result<(Rgba, ItemMeta)> {
    let item = &items.items[index];
    let entry = &items.catalog.entries[item.entry];
    let single = item.single_channel;
    let (w, h, mut px) = match item.kind {
        ItemKind::Texture => {
            let tex = s.cache.texture(items, item.entry)?;
            // The smallest stored mip that is still large enough.
            let mip = tex.mips.iter().rposition(|m| m.width.max(m.height) >= EDGE).unwrap_or(0);
            let img = tex.decode(mip, 0)?;
            (img.width, img.height, img.to_rgba8_signed())
        }
        ItemKind::Sprite => {
            let region = item.region.and_then(|r| items.catalog.regions.get(r)).context("no such sprite")?;
            let (w, h, atlas) = atlas(s, items, item.entry)?;
            region.crop(&atlas, w, h)
        }
    };
    let stats = ChannelStats::compute(&px);
    let normal = items.catalog.defs.for_file(&entry.stem).iter().any(|d| d.is_normal()).then_some(true);
    let content = channels::classify(&entry.stem, single, normal, Some(&stats));
    // One-channel icons are shapes: white where the value is high.
    let shape = single && (item.is_sprite() || entry.sprite_count > 0);
    if single {
        for p in px.as_chunks_mut::<4>().0 {
            *p = if shape { [255, 255, 255, p[0]] } else { [p[0], p[0], p[0], 255] };
        }
    }
    let has_alpha = if single { shape } else { stats.has_alpha() };
    Ok((small(Rgba::new(w, h, px)), ItemMeta { has_alpha, content: ItemMeta::content_code(content) }))
}

fn atlas(s: &Shared, items: &Items, entry: usize) -> Result<(u32, u32, Arc<Vec<u8>>)> {
    if let Some(hit) = lock(&s.atlases).iter().find(|a| a.0 == entry) {
        return Ok((hit.1, hit.2, hit.3.clone()));
    }
    let img = s.cache.texture(items, entry)?.decode(0, 0)?;
    let px = Arc::new(img.to_rgba8_signed());
    let mut kept = lock(&s.atlases);
    kept.push_back((entry, img.width, img.height, px.clone()));
    if kept.len() > 6 {
        kept.pop_front();
    }
    Ok((img.width, img.height, px))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_data::game::texture::catalog::TextureCatalog;

    #[test]
    fn pictures_come_for_what_is_asked_and_are_kept() {
        let Some(root) = sky_data::testing::sky_root("texture tiles") else { return };
        let items = Arc::new(Items::new(Arc::new(TextureCatalog::open(&root).unwrap()), None));
        let dir = std::env::temp_dir().join(format!("toybox-tiles-{}", std::process::id()));
        let heart = items.find("UiMiscHeart").unwrap();
        for _ in 0..2 {
            let mut t = Thumbs::new(&egui::Context::default(), Some(dir.clone()));
            t.set_items(items.clone());
            for _ in 0..1500 {
                t.poll();
                t.get(heart);
                t.get(0);
                t.flush();
                if t.idle() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            assert!(t.get(heart).is_some() && (t.get(0).is_some() || t.failed(0)));
            assert!(t.meta[&items.items[heart].key].has_alpha);
            drop(t);
            assert!(dir.join(INDEX).exists() && file_of(&dir, &items.items[heart].key).exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Turns captured frames into a world the app can draw.
//!
//! A frame is a list of draws. Each is one of three things:
//!
//! * A placed object of the level the game has open. The app has that object itself, with its
//!   textures and baked light, so only its number is noted ([`level`]).
//! * The level's ground, clouds and water, which the app has too.
//! * Anything else: other players, creatures, effects, seasonal things. For these the vertices
//!   are fetched and run through the game's own shader, which says where they are ([`shape`]).
//!
//! What a draw reads is fetched over several answers: the indices say which vertices are needed,
//! a few texels say which texture it is. So the world fills in over the first second or so, and
//! after that only what changes is fetched again.

pub mod eye;
pub mod level;
mod material;
pub mod shape;
mod store;
pub mod who;

pub use eye::{Camera, Frame, Light};
pub use level::{LevelIndex, Placed};
pub use shape::Shape;

use capture::{BufferSlice, Content, Draw, ImageAsk, ImageInfo, Resource, Scene};
use data::game::ktx::KtxImage;
use data::game::level::{MaterialParams, ShaderFamily};
use glam::Mat4;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::pictures::{Pictures, picture};
use crate::session::Level;
use crate::shaders::{Library, Role};
use crate::spirv::Where;
use eye::Place;
use material::{Effect, Kind, block};
use shape::Source;
use store::Store;

/// A texture of a guest.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Picture {
    #[default]
    None,
    /// One of the install's, by name.
    File(Arc<str>),
    /// Only the game has it; see [`Moment::pictures`].
    Own(u64),
}

/// Something in the world that is not part of the level.
#[derive(Clone, Debug)]
pub struct Guest {
    /// The same as long as nothing about it changes.
    pub key: u64,
    pub shape: Arc<Shape>,
    /// The game's name for how it is drawn.
    pub shader: Arc<str>,
    pub family: ShaderFamily,
    pub params: MaterialParams,
    /// Two colours, surface, light.
    pub pictures: [Picture; 4],
    /// It has stayed as it is for a while.
    pub still: bool,
    /// The game drew it in this frame. Still ones are remembered while the game looks elsewhere.
    pub drawn: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// Draws of the world in this frame.
    pub draws: usize,
    /// How many of them are the level's own.
    pub level: usize,
    /// Triangles of the guests.
    pub triangles: usize,
    /// Guests whose data is still on its way.
    pub waiting: usize,
    /// Draws that could not be read.
    pub unread: usize,
}

/// The world as it was in one frame.
#[derive(Clone, Default)]
pub struct Moment {
    pub frame: u64,
    pub view: Option<Frame>,
    /// Objects of the level that the game drew, by the app's numbers.
    pub drawn: Vec<usize>,
    /// Those of them that stand elsewhere now.
    pub moved: Vec<(usize, Mat4)>,
    pub guests: Vec<Guest>,
    /// Textures only the game has, by the numbers in [`Picture::Own`].
    pub pictures: HashMap<u64, Arc<KtxImage>>,
    pub counts: Counts,
}

/// What is known of a captured texture.
enum Image {
    /// Its probe, or the whole of it, has been asked for.
    Asked,
    File(Arc<str>),
    Wanted,
    Own(Arc<KtxImage>),
    /// Drawn by the game itself, or in a format the app does not read.
    Unreadable,
}

/// A guest's geometry once it has been worked out.
enum Made {
    /// With the level's objects that were found in it.
    Shape(Option<Arc<Shape>>, Vec<usize>),
    /// It cannot be read; not tried again.
    Failed,
}

struct Entry {
    made: Made,
    /// See [`alike`].
    alike: u64,
    /// The answer it was last drawn in, and in how many it was.
    last: u32,
    seen: u32,
    /// Answers in a row in which the game should have drawn it but did not.
    missed: u32,
    guest: Option<Guest>,
}

/// Answers in which something has to stay the same to count as still.
const STILL: u32 = 3;
/// Answers without it, while the game looks its way, before it is forgotten.
const GONE: u32 = 4;
/// Answers for which something unused is remembered, to spare the game sending it again.
const KEPT: u32 = 200;
/// Answers for which draws that do not fit the level are put down to a change of level.
const PUZZLED: u32 = 5;
/// Vertices worked out per answer; the rest follows with the next.
const PER_ANSWER: usize = 600_000;
/// Triangles of all guests.
const MOST_TRIANGLES: usize = 3_000_000;
/// Longest side of a texture that has to be fetched from the game.
const SIDE: u32 = 512;
/// Threads that run shaders. The game needs the others.
const THREADS: usize = 3;

/// Vertex shader, fragment shader, and the constants set in the first.
type Shaders = (u64, u64, Vec<(u32, u32)>);

/// Keeps what is known between answers.
pub struct Reader {
    library: Arc<Library>,
    pictures: Arc<Pictures>,
    level: Level,
    /// Answers in a row that hardly fit the level the app shows.
    strange: u32,
    kinds: HashMap<Shaders, Option<Arc<Kind>>>,
    store: Store,
    /// With the answer each was last needed in.
    images: HashMap<u64, (Image, u32)>,
    entries: HashMap<u64, Entry>,
    answer: u32,
}

/// FNV-1a over eight bytes at a time.
#[derive(Clone, Copy)]
struct Hash(u64);

impl Hash {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, v: u64) {
        self.0 = (self.0 ^ v).wrapping_mul(0x0000_0100_0000_01b3);
        self.0 ^= self.0 >> 29;
    }

    fn bytes(&mut self, b: &[u8]) {
        let (words, rest) = b.as_chunks::<8>();
        words.iter().for_each(|w| self.add(u64::from_le_bytes(*w)));
        rest.iter().for_each(|b| self.add(u64::from(*b)));
        self.add(b.len() as u64);
    }
}

/// A part of a draw's data: in the scene itself, or fetched.
#[derive(Clone)]
enum Bytes {
    Block(u32),
    Stored(Arc<Vec<u8>>),
}

impl Bytes {
    fn of<'a>(&'a self, scene: &'a Scene) -> &'a [u8] {
        match self {
            Self::Block(b) => &scene.blocks[*b as usize].0,
            Self::Stored(b) => b,
        }
    }
}

/// A draw that is not known to be the level's.
struct Candidate {
    key: u64,
    /// See [`alike`].
    alike: u64,
    /// Its number in the scene.
    draw: usize,
    kind: Arc<Kind>,
    model: Option<Mat4>,
}

/// A guest to work out.
struct Job {
    key: u64,
    draw: usize,
    kind: Arc<Kind>,
    triangles: Vec<u32>,
    vertices: Vec<(u32, Bytes, u64)>,
    blocks: Vec<Bytes>,
}

/// Why a draw is not a job.
enum Not {
    /// Something is on its way.
    Yet,
    /// Never.
    Ever,
}

impl Reader {
    pub fn new(library: Arc<Library>, pictures: Arc<Pictures>) -> Self {
        Self {
            library,
            pictures,
            level: Level::Loading,
            strange: 0,
            kinds: HashMap::new(),
            store: Store::default(),
            images: HashMap::new(),
            entries: HashMap::new(),
            answer: 0,
        }
    }

    /// The level the app shows, to leave out what it has itself. Everything seen so far is
    /// forgotten, as the game has gone elsewhere.
    pub fn set_level(&mut self, level: Level) {
        self.level = level;
        self.strange = 0;
        self.entries.clear();
    }

    /// Forgets all that came from a program that has ended.
    pub fn forget(&mut self) {
        self.entries.clear();
        self.images.clear();
        self.store = Store::default();
    }

    fn known(&self) -> Option<&Arc<LevelIndex>> {
        match &self.level {
            Level::Known(l) => Some(l),
            _ => None,
        }
    }

    /// What to ask for next: parts of buffers, and textures.
    pub fn wants(&self) -> (Vec<(u64, u64, u64)>, Vec<ImageAsk>) {
        let images = self.images.iter().filter(|i| i.1.1 == self.answer).filter_map(|(image, i)| match i.0 {
            Image::Asked => Some(ImageAsk { image: *image, side: 0 }),
            Image::Wanted => Some(ImageAsk { image: *image, side: SIDE }),
            _ => None,
        });
        (self.store.asked().to_vec(), images.collect())
    }

    fn kind(&mut self, scene: &Scene, draw: &Draw) -> Option<Arc<Kind>> {
        let p = &scene.pipelines[draw.pipeline as usize];
        let key = (p.vertex, p.fragment, p.constants.clone());
        let library = &self.library;
        self.kinds.entry(key).or_insert_with(|| library.find(p.vertex, p.fragment).map(|k| Arc::new(Kind::new(k, p)))).clone()
    }

    /// Reads one answer.
    pub fn take(&mut self, scene: &Scene, mut contents: Vec<Content>) -> Moment {
        self.answer += 1;
        self.store.take(scene, &mut contents, self.answer);
        self.take_images(scene, contents);

        let mut out = Moment { frame: scene.frame, ..Default::default() };
        let kinds: Vec<Option<Arc<Kind>>> = scene.draws.iter().map(|d| self.kind(scene, d).filter(|k| k.role != Role::Other && k.family != ShaderFamily::Hidden)).collect();
        let Some((frame, matrix)) = camera(scene, &kinds) else { return out };
        out.view = Some(frame);
        let Some(place) = Place::new(&matrix) else { return out };

        let mut seen = HashSet::new();
        let mut candidates = Vec::new();
        for (i, (d, kind)) in scene.draws.iter().zip(&kinds).enumerate() {
            let Some(kind) = kind else { continue };
            let pass = &scene.passes[d.pass as usize];
            let shared = kind.vertex(scene, d, "u_viewProj").and_then(|v| v.matrix("u_viewProj"));
            let mirrored = kind.vertex(scene, d, "u_reflected").and_then(|v| v.float("u_reflected")).is_some_and(|r| r != 0.0);
            if pass.colour.is_empty() || shared != Some(matrix) || mirrored || d.count == 0 || d.instances == 0 {
                continue;
            }
            let key = key(scene, d, kind);
            if !seen.insert(key) {
                continue;
            }
            out.counts.draws += 1;
            let known = self.known();
            if known.is_some() && (kind.plant || kind.skirt || kind.role != Role::Object) {
                out.counts.level += 1;
                continue;
            }
            if kind.role == Role::Water || kind.plant || kind.skirt {
                // Without the level there is nothing to draw them with.
                continue;
            }
            let model = kind.vertex(scene, d, "u_model").and_then(|v| v.matrix("u_model"));
            let found = known.zip(model).filter(|_| d.instances == 1).and_then(|(l, m)| Some(l.get(l.at(&m, d.count)?).object));
            match found {
                Some(object) => {
                    out.counts.level += 1;
                    out.drawn.push(object);
                }
                None => candidates.push(Candidate { key, alike: alike(scene, d), draw: i, kind: kind.clone(), model }),
            }
        }
        // While the game changes levels, the app's level and the game's differ for a moment. All of
        // the new one would be fetched for nothing.
        let strange = matches!(self.level, Level::Known(_)) && candidates.len() > 60 && candidates.len() > out.drawn.len() * 2;
        self.strange = if strange { self.strange + 1 } else { 0 };
        if matches!(self.level, Level::Loading) {
            out.counts.waiting = candidates.len();
            (out.drawn, out.counts.level) = (Vec::new(), 0);
            return out;
        }
        if strange && self.strange < PUZZLED {
            // People are people in any level.
            candidates.retain(|c| c.kind.effect == Some(Effect::Kid));
            (out.drawn, out.counts.level) = (Vec::new(), 0);
        }
        self.find_moved(scene, &mut candidates, &mut out);
        let made = self.make(scene, &place, &candidates, &mut out.counts);
        for (key, shape) in made {
            let alike = candidates.iter().find(|c| c.key == key).map_or(0, |c| c.alike);
            let entry = Entry { alike, made: self.without_level(scene, &candidates, key, shape), last: 0, seen: 0, missed: 0, guest: None };
            self.entries.insert(key, entry);
        }
        self.gather(scene, &frame.camera, &candidates, &mut out);
        out
    }

    /// Objects of the level that have been moved, so the app moves its own.
    fn find_moved(&self, scene: &Scene, candidates: &mut Vec<Candidate>, out: &mut Moment) {
        let Some(level) = self.known() else { return };
        let mut taken: HashSet<usize> = out.drawn.iter().copied().collect();
        candidates.retain(|Candidate { draw, kind, model, .. }| {
            let d = &scene.draws[*draw];
            // What the game writes anew each frame changes its shape, not only its place.
            let soft = d.vertices.iter().any(|v| v.slice.block.is_some());
            let Some(model) = model.filter(|_| d.instances == 1 && !soft && !kind.name.starts_with("Avatar")) else { return true };
            let Some(n) = level.moved(&model, d.count, &|n| taken.contains(&level.get(n).object)) else { return true };
            let object = level.get(n).object;
            taken.insert(object);
            out.drawn.push(object);
            out.moved.push((object, model));
            out.counts.level += 1;
            false
        });
    }

    /// Works out the geometry of guests that are new or have changed.
    fn make(&mut self, scene: &Scene, place: &Place, candidates: &[Candidate], counts: &mut Counts) -> Vec<(u64, Option<Shape>)> {
        let mut jobs = Vec::new();
        let mut room = PER_ANSWER;
        let mut failed = Vec::new();
        for c in candidates.iter().filter(|c| !self.entries.contains_key(&c.key)).collect::<Vec<_>>() {
            match self.job(scene, c) {
                Ok(job) => {
                    let size = job.triangles.len() * scene.draws[c.draw].instances as usize;
                    if size > room && !jobs.is_empty() {
                        counts.waiting += 1;
                        continue;
                    }
                    room = room.saturating_sub(size);
                    jobs.push(job);
                }
                Err(Not::Yet) => counts.waiting += 1,
                Err(Not::Ever) => failed.push((c.key, None)),
            }
        }
        let run = |j: &Job| {
            let draw = &scene.draws[j.draw];
            let vertices: Vec<(u32, &[u8], u64)> = j.vertices.iter().map(|(slot, b, from)| (*slot, b.of(scene), *from)).collect();
            let blocks: Vec<&[u8]> = j.blocks.iter().map(|b| b.of(scene)).collect();
            let source = Source {
                pipeline: &scene.pipelines[draw.pipeline as usize],
                draw,
                shader: j.kind.shader.as_ref()?,
                about: &j.kind.about,
                triangles: &j.triangles,
                vertices: &vertices,
                blocks: &blocks,
                place,
                sparks: j.kind.effect == Some(Effect::Ember),
            };
            source.shape().ok()
        };
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut made: Vec<(u64, Option<Shape>)> = std::thread::scope(|s| {
            let (jobs, next, run) = (&jobs, &next, &run);
            let work = move || {
                let mut mine = Vec::new();
                while let Some(j) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    mine.push((j.key, run(j)));
                }
                mine
            };
            let threads: Vec<_> = (1..THREADS.min(jobs.len())).map(|_| s.spawn(work)).collect();
            let mine = work();
            mine.into_iter().chain(threads.into_iter().flat_map(|t| t.join().unwrap_or_default())).collect()
        });
        made.extend(failed);
        made
    }

    /// Everything one draw needs, or what is missing.
    fn job(&mut self, scene: &Scene, Candidate { key, draw, kind, .. }: &Candidate) -> Result<Job, Not> {
        let d = &scene.draws[*draw];
        let p = &scene.pipelines[d.pipeline as usize];
        let shader = kind.shader.as_ref().ok_or(Not::Ever)?;
        let answer = self.answer;
        let mut fetch = |s: &BufferSlice, from: u64, size: u64| {
            if let Some(b) = s.block.filter(|b| from == 0 && scene.blocks[*b as usize].0.len() as u64 >= size) {
                return Ok((Bytes::Block(b), 0));
            }
            if let Some(b) = s.block.filter(|b| scene.blocks[*b as usize].0.len() as u64 >= from + size) {
                return Ok((Bytes::Block(b), from));
            }
            self.store.get(s, from, size, answer).map(|b| (Bytes::Stored(b), 0)).ok_or(Not::Yet)
        };
        let triangles = match &d.indices {
            None => shape::triangles(p.topology, None, d.count),
            Some((slice, wide)) => {
                let size = u64::from(d.count) * if *wide { 4 } else { 2 };
                if size > slice.size {
                    return Err(Not::Ever);
                }
                let (bytes, _) = fetch(slice, 0, size)?;
                shape::triangles(p.topology, Some((bytes.of(scene), *wide)), d.count)
            }
        };
        let triangles = triangles.map_err(|_| Not::Ever)?;
        let mut vertices = Vec::new();
        let mut waiting = false;
        for (slot, span) in shape::spans(p, d, &triangles) {
            let Some(v) = d.vertices.iter().find(|v| v.slot == slot) else { continue };
            match fetch(&v.slice, span.from, span.size) {
                // A block starts at the slice's start, what was fetched at the span's.
                Ok((b @ Bytes::Block(_), _)) => vertices.push((slot, b, 0)),
                Ok((b, _)) => vertices.push((slot, b, span.from)),
                Err(_) => waiting = true,
            }
        }
        let mut blocks = Vec::new();
        for w in shader.blocks() {
            let found = match w {
                Where::Push => d.push.map(Bytes::Block),
                Where::Bound { set, binding } => {
                    let b = d.bound.iter().find(|b| u32::from(b.set) == *set && u32::from(b.binding) == *binding);
                    match b.map(|b| b.what) {
                        Some(Resource::Slice(s)) => match fetch(&s, 0, s.size) {
                            Ok((b, _)) => Some(b),
                            Err(_) => {
                                waiting = true;
                                None
                            }
                        },
                        _ => None,
                    }
                }
            };
            // A block the draw does not have reads as zeros.
            blocks.push(found.unwrap_or_else(|| Bytes::Stored(Arc::default())));
        }
        if waiting {
            return Err(Not::Yet);
        }
        Ok(Job { key: *key, draw: *draw, kind: kind.clone(), triangles, vertices, blocks })
    }

    /// A new shape without the parts that turn out to be the level's own.
    fn without_level(&self, scene: &Scene, candidates: &[Candidate], key: u64, shape: Option<Shape>) -> Made {
        let Some(shape) = shape else { return Made::Failed };
        let Some(level) = self.known() else { return Made::Shape(Some(Arc::new(shape)), Vec::new()) };
        let count = candidates.iter().find(|c| c.key == key).map_or(0, |c| scene.draws[c.draw].count);
        let found: Vec<Option<usize>> = shape.copies.iter().map(|c| level.filling(c.min, c.max, count)).collect();
        let objects: Vec<usize> = found.iter().flatten().map(|n| level.get(*n).object).collect();
        if objects.is_empty() {
            return Made::Shape(Some(Arc::new(shape)), objects);
        }
        Made::Shape(shape.without(&|i| found[i].is_some()).map(Arc::new), objects)
    }

    /// Puts the guests together: those just drawn, and the still ones seen before.
    fn gather(&mut self, scene: &Scene, camera: &Camera, candidates: &[Candidate], out: &mut Moment) {
        let answer = self.answer;
        let coming: HashSet<u64> = candidates.iter().filter(|c| !self.entries.contains_key(&c.key)).map(|c| c.alike).collect();
        for Candidate { key, draw, kind, .. } in candidates {
            let d = &scene.draws[*draw];
            let pictures = self.pictures_of(&kind.images(scene, d));
            let Some(e) = self.entries.get_mut(key) else { continue };
            (e.last, e.missed) = (answer, 0);
            e.seen += 1;
            match &e.made {
                Made::Failed => out.counts.unread += 1,
                Made::Shape(shape, level) => {
                    out.counts.level += usize::from(shape.is_none());
                    out.drawn.extend(level);
                    let there = pictures.each_ref().map(|p| *p != Picture::None);
                    e.guest = shape.as_ref().filter(|_| kind.shows(there[0])).map(|shape| Guest {
                        key: *key,
                        shape: shape.clone(),
                        shader: kind.name.clone(),
                        family: kind.family,
                        params: kind.params(scene, d, &shape.mesh, there),
                        pictures,
                        still: e.seen >= STILL,
                        drawn: true,
                    });
                }
            }
        }
        self.entries.retain(|_, e| {
            if e.last == answer {
                return true;
            }
            // What moved on leaves at once, what was still stays until the game looks there and
            // does not draw it.
            let Some(g) = &mut e.guest else { return answer - e.last < KEPT };
            if coming.contains(&e.alike) && answer - e.last < GONE {
                // The same thing a moment later is on its way: better late than gone.
                return true;
            }
            g.drawn = false;
            let m = &g.shape.mesh;
            if camera.sees((m.bbox_min + m.bbox_max) * 0.5) {
                e.missed += 1;
            }
            g.still && e.missed < GONE
        });
        let mut guests: Vec<Guest> = self.entries.values().filter_map(|e| e.guest.clone()).collect();
        // Nearest first, so that what does not fit is what is seen least.
        let far = |g: &Guest| ((g.shape.mesh.bbox_min + g.shape.mesh.bbox_max) * 0.5).distance_squared(camera.eye);
        guests.sort_by(|a, b| far(a).total_cmp(&far(b)).then(a.key.cmp(&b.key)));
        let mut left = MOST_TRIANGLES;
        guests.retain(|g| {
            let n = g.shape.mesh.indices.len() / 3;
            let fits = n <= left;
            left -= if fits { n } else { 0 };
            fits
        });
        out.counts.triangles = MOST_TRIANGLES - left;
        for id in guests.iter().flat_map(|g| &g.pictures).filter_map(|p| if let Picture::Own(id) = p { Some(*id) } else { None }) {
            if let Some((Image::Own(p), last)) = self.images.get_mut(&id) {
                *last = answer;
                out.pictures.insert(id, p.clone());
            }
        }
        // Names cost nothing to keep; texels do.
        self.images.retain(|_, (i, last)| !matches!(i, Image::Own(_)) || answer - *last < KEPT);
        out.guests = guests;
        out.drawn.sort_unstable();
        out.drawn.dedup();
    }

    fn pictures_of(&mut self, images: &[Option<ImageInfo>; 4]) -> [Picture; 4] {
        std::array::from_fn(|i| {
            let Some(about) = &images[i] else { return Picture::None };
            let (image, last) = self.images.entry(about.image).or_insert_with(|| {
                let reads = about.readable && capture::probe::block(about.format).is_some() && about.size[0].min(about.size[1]) > 0;
                (if reads { Image::Asked } else { Image::Unreadable }, 0)
            });
            *last = self.answer;
            match image {
                Image::File(name) => Picture::File(name.clone()),
                Image::Own(_) => Picture::Own(about.image),
                _ => Picture::None,
            }
        })
    }

    fn take_images(&mut self, scene: &Scene, contents: Vec<Content>) {
        for c in contents {
            let Content::Image { image, probe, first_mip, mips } = c else { continue };
            let Some(about) = scene.images.iter().find(|i| i.image == image) else { continue };
            let new = if probe {
                let found = mips.first().and_then(|b| self.pictures.find(about, b));
                found.map_or(Image::Wanted, |n| Image::File(n.into()))
            } else {
                picture(about, first_mip, mips).map_or(Image::Unreadable, |p| Image::Own(Arc::new(p)))
            };
            self.images.insert(image, (new, self.answer));
        }
    }

    /// Memory held, for tests and the curious.
    pub fn held(&self) -> usize {
        let shape = |s: &Shape| s.mesh.positions.len() * 60 + s.mesh.indices.len() * 4 + s.light.len() * 12;
        let shapes = self.entries.values().map(|e| if let Made::Shape(Some(s), _) = &e.made { shape(s) } else { 0 });
        self.store.size() + shapes.sum::<usize>()
    }
}

/// The game's camera: the one most draws of the largest pictures share.
fn camera(scene: &Scene, kinds: &[Option<Arc<Kind>>]) -> Option<(Frame, Mat4)> {
    let drawn = || scene.draws.iter().zip(kinds).filter_map(|(d, k)| Some((d, k.as_ref()?, &scene.passes[d.pass as usize])));
    let large = drawn().filter(|(_, _, p)| !p.colour.is_empty() && p.depth != 0).map(|(_, _, p)| p.size).max_by_key(|s| u64::from(s[0]) * u64::from(s[1]))?;
    let mut found: Vec<(Mat4, usize, &Draw, &Kind)> = Vec::new();
    for (d, k, p) in drawn() {
        if p.colour.is_empty() || u64::from(p.size[0]) * 10 < u64::from(large[0]) * 9 || u64::from(p.size[1]) * 10 < u64::from(large[1]) * 9 {
            continue;
        }
        let Some(m) = k.vertex(scene, d, "u_viewProj").and_then(|v| v.matrix("u_viewProj")) else { continue };
        if let Some(f) = found.iter_mut().find(|f| f.0 == m) {
            f.1 += 1;
        } else if found.len() < 64 && Place::new(&m).is_some() {
            found.push((m, 1, d, k));
        }
    }
    let (m, _, d, k) = found.into_iter().max_by_key(|f| f.1)?;
    Some((Frame::read(&k.vertex(scene, d, "u_viewProj")?)?, m))
}

/// Names a draw by its mesh and shaders alone: the same for a thing however it moves.
fn alike(scene: &Scene, d: &Draw) -> u64 {
    let p = &scene.pipelines[d.pipeline as usize];
    let mut h = Hash::new();
    for v in [p.vertex, p.fragment, u64::from(d.count), u64::from(d.first), d.vertex_offset as u64] {
        h.add(v);
    }
    d.indices.iter().for_each(|(s, _)| [s.buffer, s.offset].iter().for_each(|v| h.add(*v)));
    d.bound.iter().for_each(|b| if let Resource::Image(i) = &b.what { h.add(scene.images[*i as usize].image) });
    h.0
}

/// Names a draw by everything that decides what it looks like in the world, but not by the
/// camera.
fn key(scene: &Scene, d: &Draw, kind: &Kind) -> u64 {
    let p = &scene.pipelines[d.pipeline as usize];
    let mut h = Hash::new();
    let slice = |h: &mut Hash, s: &BufferSlice| match s.block.map(|b| &scene.blocks[b as usize].0).filter(|b| !b.is_empty()) {
        Some(b) => h.bytes(b),
        None => [s.buffer, s.offset, s.serial].iter().for_each(|v| h.add(*v)),
    };
    for v in [p.vertex, p.fragment, u64::from(d.count), u64::from(d.first), d.vertex_offset as u64, u64::from(d.instances), u64::from(d.first_instance)] {
        h.add(v);
    }
    p.constants.iter().for_each(|(a, b)| h.add(u64::from(*a) << 32 | u64::from(*b)));
    d.vertices.iter().for_each(|v| slice(&mut h, &v.slice));
    d.indices.iter().for_each(|i| slice(&mut h, &i.0));
    for b in &d.bound {
        let binding = u32::from(b.binding);
        match &b.what {
            Resource::Image(i) => h.add(scene.images[*i as usize].image),
            // Only what the vertex shader reads moves anything.
            Resource::Slice(s) if b.set == 0 && !kind.shared.contains(&Some(binding)) => match block(scene, d, 0, binding).filter(|_| b.element == 0) {
                Some(bytes) => kind.steady(binding, bytes).iter().for_each(|b| h.bytes(b)),
                None => slice(&mut h, s),
            },
            Resource::Slice(_) => {}
        }
    }
    d.push.iter().for_each(|p| h.bytes(&scene.blocks[*p as usize].0));
    h.0
}

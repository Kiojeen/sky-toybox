//! The connection to the running game, on a thread of its own.
//!
//! The thread waits for the layer, asks it for a frame as often as it is told to, and leaves the
//! newest [`Moment`] where the app can pick it up. Nothing is asked for while nobody looks.

use capture::channel::{Door, Link};
use capture::{Ask, Content, Done, Hello, Message, Which};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::pictures::Pictures;
use crate::shaders::Library;
use crate::world::{LevelIndex, Moment, Reader};

/// How it stands with the game.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    /// Reading the install's shaders and textures.
    #[default]
    Starting,
    /// Nothing has knocked yet.
    Waiting,
    /// Another copy of the app is listening.
    Taken,
    /// The layer is there.
    Connected(Connected),
    /// It cannot work; says why.
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connected {
    pub program: String,
    pub card: String,
    /// The game has shown no frame for a while: it is loading, minimised or paused.
    pub idle: bool,
    /// Frames looked at since the connection.
    pub looks: u32,
    /// What the last look cost the game's own threads.
    pub cost: Duration,
    /// Bytes its graphics card copied for it.
    pub copied: u64,
}

/// What to look at beside the level's own objects.
#[derive(Clone, Default)]
pub enum Level {
    /// The app is still loading it. Until then only the camera is followed.
    #[default]
    Loading,
    /// The app does not have it, so everything is taken from the game.
    Unknown,
    Known(Arc<LevelIndex>),
}

struct Orders {
    /// Time from one look to the next; `None` to look only when told.
    every: Option<Duration>,
    once: bool,
    level: Option<Level>,
}

#[derive(Default)]
struct News {
    status: Status,
    moment: Option<Arc<Moment>>,
    /// Counts moments, so the app can tell a new one.
    number: u64,
}

struct Shared {
    stop: AtomicBool,
    orders: Mutex<Orders>,
    change: Condvar,
    news: Mutex<News>,
    wake: Box<dyn Fn() + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Listens for as long as it lives.
pub struct Session {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Bytes to fetch with one look, at most.
const BUDGET: u64 = 16 << 20;
/// Between looks while something is still on its way.
const HURRY: Duration = Duration::from_millis(60);
/// As many looks in a row may hurry before the pace is kept again, whatever is missing.
const HURRIED: u32 = 60;

impl Session {
    /// `read` gives the install's shaders and textures; it is called on the session's thread.
    /// `wake` is called from there whenever there is something new.
    pub fn start(read: impl FnOnce() -> anyhow::Result<(Arc<Library>, Arc<Pictures>)> + Send + 'static, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            orders: Mutex::new(Orders { every: None, once: false, level: None }),
            change: Condvar::new(),
            news: Mutex::default(),
            wake: Box::new(wake),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("live".into()).spawn(move || match read() {
            Ok((library, pictures)) => s.run(&library, &pictures),
            Err(e) => s.say(Status::Failed(format!("{e:#}"))),
        });
        Self { shared, thread: thread.ok() }
    }

    /// How often to look; `None` to stop looking, which costs the game nothing.
    pub fn pace(&self, every: Option<Duration>) {
        let mut o = lock(&self.shared.orders);
        if o.every != every {
            o.every = every;
            self.shared.change.notify_all();
        }
    }

    /// Looks once, now.
    pub fn look(&self) {
        lock(&self.shared.orders).once = true;
        self.shared.change.notify_all();
    }

    pub fn set_level(&self, level: Level) {
        lock(&self.shared.orders).level = Some(level);
        self.shared.change.notify_all();
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.news).status.clone()
    }

    /// The newest moment, if it is not the one numbered `known`.
    pub fn moment(&self, known: u64) -> Option<(u64, Arc<Moment>)> {
        let n = lock(&self.shared.news);
        n.moment.clone().filter(|_| n.number != known).map(|m| (n.number, m))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.change.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn say(&self, status: Status) {
        let mut n = lock(&self.news);
        if n.status != status {
            n.status = status;
            drop(n);
            (self.wake)();
        }
    }

    /// Sleeps, but hears when the session ends.
    fn rest(&self, time: Duration) {
        let o = lock(&self.orders);
        if !self.stopped() {
            drop(self.change.wait_timeout(o, time));
        }
    }

    fn run(&self, library: &Arc<Library>, pictures: &Arc<Pictures>) {
        let mut reader = Reader::new(library.clone(), pictures.clone());
        while !self.stopped() {
            let mut door = match Door::open() {
                Ok(d) => d,
                Err(e) => {
                    self.say(if e.kind() == io::ErrorKind::AddrInUse { Status::Taken } else { Status::Failed(e.to_string()) });
                    self.rest(Duration::from_secs(2));
                    continue;
                }
            };
            while !self.stopped() {
                self.say(Status::Waiting);
                match door.answer() {
                    Ok(None) => {}
                    Ok(Some(link)) => {
                        // It ends when the game does; the next one may knock again.
                        let _ = self.serve(link, library, &mut reader);
                        reader.forget();
                    }
                    Err(_) => {
                        self.rest(Duration::from_secs(1));
                        break;
                    }
                }
            }
        }
    }

    /// Waits until the next look is due. Says no when the session ends.
    fn due(&self, last: Instant, hurry: bool, reader: &mut Reader) -> bool {
        let mut o = lock(&self.orders);
        loop {
            if self.stopped() {
                return false;
            }
            if let Some(level) = o.level.take() {
                drop(o);
                reader.set_level(level);
                o = lock(&self.orders);
                continue;
            }
            if std::mem::take(&mut o.once) {
                return true;
            }
            let wait = match o.every {
                Some(e) => e.min(if hurry { HURRY } else { e }).saturating_sub(last.elapsed()),
                None => Duration::from_secs(1),
            };
            if wait.is_zero() {
                return true;
            }
            o = match self.change.wait_timeout(o, wait) {
                Ok((o, _)) => o,
                Err(e) => e.into_inner().0,
            };
        }
    }

    fn serve(&self, mut link: Link, library: &Library, reader: &mut Reader) -> io::Result<()> {
        let go_on = || !self.stopped();
        let gone = || io::Error::new(io::ErrorKind::UnexpectedEof, "the game has gone");
        let Some(Message::Hello(Hello { program, device, .. })) = link.receive(&go_on)? else { return Err(gone()) };
        let mut now = Connected { program, card: device, ..Default::default() };
        self.say(Status::Connected(now.clone()));
        let mut draws = Which::Only(library.world());
        let (mut id, mut hurried) = (0, 0);
        let mut last = Instant::now() - Duration::from_secs(60);
        while self.due(last, hurried > 0 && hurried < HURRIED, reader) {
            last = Instant::now();
            id += 1;
            let (slices, images) = reader.wants();
            let wanted = !slices.is_empty() || !images.is_empty();
            let ask = Ask { id, draws: std::mem::take(&mut draws), slices, images, shaders: Vec::new(), budget: BUDGET };
            link.send(&Message::Ask(ask))?;
            let (mut scene, mut contents): (_, Vec<Content>) = (None, Vec::new());
            let done: Done = loop {
                match link.receive(&go_on)?.ok_or_else(gone)? {
                    Message::Scene(s) => scene = Some(s),
                    Message::Content(c) => contents.push(c),
                    Message::Done(d) => break d,
                    _ => {}
                }
            };
            now.idle = done.idle || scene.is_none();
            if let Some(scene) = scene.filter(|_| !done.idle) {
                (now.looks, now.cost, now.copied) = (now.looks + 1, Duration::from_micros(done.cost_us.into()), done.copied);
                let moment = reader.take(&scene, contents);
                hurried = if moment.counts.waiting > 0 || wanted { hurried + 1 } else { 0 };
                // A frame without a world, as while loading, leaves the last one in place.
                if moment.view.is_some() {
                    let mut n = lock(&self.news);
                    (n.moment, n.number) = (Some(Arc::new(moment)), n.number + 1);
                }
                (self.wake)();
            }
            self.say(Status::Connected(now.clone()));
        }
        Ok(())
    }
}

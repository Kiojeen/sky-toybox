//! MIDI keyboards: which are there, which one is connected, and what its keys play.
//!
//! A thread of its own ([`Keyboard`]) looks for devices once a second and holds the connection,
//! so plugging and unplugging never holds up the window. Notes go straight from the system's MIDI
//! thread to the engine through [`Hands`]; the window hears of them afterwards, with the time
//! they came, to draw and record them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};
use audio::Player;
use serde::{Deserialize, Serialize};

use crate::engine::Hands;
use crate::pad::{KEYS, SCALE};
use crate::sheet::FULL;

/// How often the devices are looked for.
const LOOK: Duration = Duration::from_secs(1);
/// Events kept for a window that does not come for them.
const QUEUE: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    On { note: u8, loud: u8 },
    Off { note: u8 },
    Pedal(bool),
    /// Every key up.
    AllOff,
}

/// What a message means here, on whatever channel.
pub fn message(bytes: &[u8]) -> Option<Message> {
    let (status, rest) = bytes.split_first()?;
    let at = |i: usize| rest.get(i).map(|b| b & 0x7f);
    match status & 0xf0 {
        0x90 if at(1)? > 0 => Some(Message::On { note: at(0)?, loud: at(1)? }),
        0x80 | 0x90 => Some(Message::Off { note: at(0)? }),
        0xb0 if at(0)? == 64 => Some(Message::Pedal(at(1)? >= 64)),
        0xb0 if matches!(at(0)?, 120 | 123) => Some(Message::AllOff),
        _ => None,
    }
}

/// Which pad key a note plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Keys {
    /// The white keys are the pad's keys in order, whatever the musical key.
    #[default]
    White,
    /// Every key sounds its own pitch; those outside the musical key are silent.
    Pitch,
    /// Neighbouring keys, black ones too, are neighbours on the pad. For boards with drum pads.
    Row,
    /// What the player set.
    Learned,
}

/// The settings of a keyboard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Map {
    pub keys: Keys,
    /// The note for the pad's lowest key. With none it goes along by octaves to where somebody
    /// plays, from middle C.
    pub low: Option<u8>,
    /// For [`Keys::Learned`]: note and pad key.
    pub learned: Vec<(u8, u8)>,
    /// How hard a key is struck matters.
    pub velocity: bool,
    pub pedal: bool,
}

impl Default for Map {
    fn default() -> Self {
        Self { keys: Keys::White, low: None, learned: Vec::new(), velocity: true, pedal: true }
    }
}

impl Map {
    /// Gives a note to a pad key. Both had at most one partner before and have after.
    pub fn learn(&mut self, note: u8, key: u8) {
        self.learned.retain(|l| l.0 != note && l.1 != key);
        self.learned.push((note, key));
        self.learned.sort_unstable();
    }
}

/// Turns notes into pad keys and remembers what is held.
#[derive(Debug)]
struct Mapper {
    map: Map,
    /// Musical key, for [`Keys::Pitch`].
    tonic: u8,
    /// Keys of the instrument.
    size: u8,
    /// The lowest key's C while the map has none.
    base: i32,
    held: [Option<u8>; 128],
}

impl Default for Mapper {
    fn default() -> Self {
        Self { map: Map::default(), tonic: 0, size: KEYS as u8, base: 60, held: [None; 128] }
    }
}

/// White keys from C to a note, or none for a black one.
fn white(above: i32) -> Option<i32> {
    SCALE[..7].iter().position(|s| i32::from(*s) == above.rem_euclid(12)).map(|k| above.div_euclid(12) * 7 + k as i32)
}

impl Mapper {
    fn key(&mut self, note: u8) -> Option<u8> {
        let size = i32::from(self.size);
        let n = i32::from(note);
        let fits = |k: i32| (0..size).contains(&k).then_some(k as u8);
        match self.map.keys {
            Keys::Learned => self.map.learned.iter().find(|l| l.0 == note).map(|l| l.1).filter(|k| *k < self.size),
            Keys::Row => {
                let low = self.map.low.map_or(self.base, i32::from);
                if self.map.low.is_none() && fits(n - low).is_none() {
                    // To the lowest multiple of four at or below it: boards count from 36.
                    self.base = n / 4 * 4;
                    return fits(n - self.base);
                }
                fits(n - low)
            }
            Keys::White | Keys::Pitch => {
                // Instruments without a scale have no pitches to match.
                let by_pitch = self.map.keys == Keys::Pitch && usize::from(self.size) == KEYS;
                let shift = if by_pitch { i32::from(self.tonic) } else { 0 };
                let key = |low: i32| white(n - low - shift);
                if let Some(low) = self.map.low {
                    return key(i32::from(low)).and_then(fits);
                }
                let k = key(self.base)?;
                if fits(k).is_none() {
                    let octaves = if k < 0 { k.div_euclid(7) } else { (k - size + 7).div_euclid(7) };
                    self.base += octaves * 12;
                }
                key(self.base).and_then(fits)
            }
        }
    }
}

/// Something that happened on the keyboard. `note` is always the MIDI note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// `key` is none for a note that plays nothing.
    Press { note: u8, key: Option<u8>, loud: u8 },
    Release { note: u8, key: Option<u8> },
    Pedal(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// [`Player::now`] when it came.
    pub when: u64,
    pub what: What,
}

/// A device, or a port of one that has several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    /// The system's name for the connection; changes when it is plugged in again.
    pub id: String,
    pub name: String,
}

impl Port {
    /// A port that only leads from one program to another, as ALSA has.
    pub fn is_loop(&self) -> bool {
        self.name.to_ascii_lowercase().contains("midi through")
    }
}

/// Something that stays connected for as long as it is kept.
pub trait Connection {}

pub type Sink = Box<dyn FnMut(&[u8]) + Send>;

/// The system's MIDI inputs.
pub trait Ports {
    fn list(&mut self) -> Result<Vec<Port>>;
    fn open(&mut self, port: &Port, sink: Sink) -> Result<Box<dyn Connection>>;
}

/// Which device to use.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wanted {
    /// Whatever is plugged in.
    #[default]
    Any,
    None,
    /// By name, since that is what stays the same.
    Named(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub ports: Vec<Port>,
    /// Name of the connected one.
    pub connected: Option<String>,
    /// Why there is none, when something went wrong.
    pub error: Option<String>,
}

struct Shared {
    mapper: Mutex<Mapper>,
    events: Mutex<VecDeque<Event>>,
    status: Mutex<Status>,
    /// [`Player::now`] of the last message of any kind.
    heard: AtomicU64,
    active: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
    hands: Hands,
    player: Player,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn take(&self, bytes: &[u8]) {
        let when = self.player.now();
        self.heard.store(when, Ordering::Relaxed);
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        let Some(message) = message(bytes) else { return };
        let mut out = Vec::new();
        {
            let mut m = lock(&self.mapper);
            match message {
                Message::On { note, loud } => {
                    self.release(&mut m, note, &mut out);
                    let key = m.key(note);
                    // The whole range of a keyboard is wider than what sounds good on its own:
                    // the softest is still a third.
                    let loud = if m.map.velocity { 30 + u32::from(loud) * 70 / 110 } else { u32::from(FULL) }.min(u32::from(FULL)) as u8;
                    if let Some(k) = key {
                        self.hands.press(k, loud);
                    }
                    m.held[usize::from(note)] = key;
                    out.push(What::Press { note, key, loud });
                }
                Message::Off { note } => {
                    self.release(&mut m, note, &mut out);
                    if out.is_empty() {
                        out.push(What::Release { note, key: None });
                    }
                }
                Message::Pedal(down) if m.map.pedal => {
                    self.hands.pedal(down);
                    out.push(What::Pedal(down));
                }
                Message::Pedal(_) => {}
                Message::AllOff => self.lift(&mut m, &mut out),
            }
        }
        self.tell(when, out);
    }

    fn release(&self, m: &mut Mapper, note: u8, out: &mut Vec<What>) {
        if let Some(key) = m.held[usize::from(note)].take() {
            // Two notes can play one key.
            if !m.held.contains(&Some(key)) {
                self.hands.release(key);
                out.push(What::Release { note, key: Some(key) });
            }
        }
    }

    fn lift(&self, m: &mut Mapper, out: &mut Vec<What>) {
        for note in 0..128 {
            self.release(m, note, out);
        }
        self.hands.pedal(false);
        out.push(What::Pedal(false));
    }

    fn lift_now(&self) {
        let mut out = Vec::new();
        self.lift(&mut lock(&self.mapper), &mut out);
        self.tell(self.player.now(), out);
    }

    fn tell(&self, when: u64, all: Vec<What>) {
        {
            let mut q = lock(&self.events);
            for what in all {
                if q.len() == QUEUE {
                    q.pop_front();
                }
                q.push_back(Event { when, what });
            }
        }
        (self.wake)();
    }
}

enum Order {
    Want(Wanted),
    Look,
}

/// The connection to a MIDI keyboard.
pub struct Keyboard {
    shared: Arc<Shared>,
    orders: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
}

impl Keyboard {
    /// Starts looking for devices. `ports` is called on the thread that does. `wake` is called
    /// from other threads when there is something new.
    pub fn new(ports: impl FnOnce() -> Result<Box<dyn Ports>> + Send + 'static, hands: Hands, player: Player, wanted: Wanted, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            mapper: Mutex::default(),
            events: Mutex::default(),
            status: Mutex::default(),
            heard: AtomicU64::new(0),
            active: AtomicBool::new(true),
            wake: Box::new(wake),
            hands,
            player,
        });
        let (tx, rx) = channel();
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new().name("midi".into()).spawn(move || match ports() {
            Ok(p) => watch(p, &theirs, &rx, wanted),
            Err(e) => {
                lock(&theirs.status).error = Some(format!("{e:#}"));
                (theirs.wake)();
            }
        });
        Self { shared, orders: Some(tx), thread: thread.ok() }
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    /// What happened since the last call, in order.
    pub fn events(&self) -> Vec<Event> {
        lock(&self.shared.events).drain(..).collect()
    }

    /// Seconds since anything came from the device.
    pub fn quiet(&self) -> Option<f32> {
        let at = self.shared.heard.load(Ordering::Relaxed);
        (at > 0).then(|| self.shared.player.now().saturating_sub(at) as f32 * 1e-9)
    }

    pub fn want(&self, wanted: Wanted) {
        self.send(Order::Want(wanted));
    }

    /// Looks for devices now.
    pub fn look(&self) {
        self.send(Order::Look);
    }

    fn send(&self, o: Order) {
        if let Some(tx) = &self.orders {
            let _ = tx.send(o);
        }
    }

    /// Whether notes play. Nothing sounds on when it is switched off.
    pub fn set_active(&self, active: bool) {
        if self.shared.active.swap(active, Ordering::Relaxed) && !active {
            self.shared.lift_now();
        }
    }

    /// The settings, the musical key and how many keys the instrument has. Held notes end on the
    /// keys they began with.
    pub fn set_map(&self, map: &Map, tonic: u8, size: usize) {
        let mut m = lock(&self.shared.mapper);
        if m.map != *map {
            // Where somebody played before may not be where they play now.
            if m.map.keys != map.keys || m.map.low != map.low {
                m.base = if map.keys == Keys::Row { 36 } else { 60 };
            }
            m.map = map.clone();
        }
        m.tonic = tonic % 12;
        m.size = size.min(KEYS) as u8;
    }

    /// The MIDI note that plays the pad's lowest key now.
    pub fn low(&self) -> u8 {
        let m = lock(&self.shared.mapper);
        let shift = if m.map.keys == Keys::Pitch { i32::from(m.tonic) } else { 0 };
        (m.map.low.map_or(m.base, i32::from) + shift).clamp(0, 127) as u8
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn watch(mut ports: Box<dyn Ports>, shared: &Arc<Shared>, orders: &Receiver<Order>, mut wanted: Wanted) {
    let mut open: Option<(Port, Box<dyn Connection>)> = None;
    // A device that could not be opened, so that it is not tried every second.
    let mut failed: Option<Port> = None;
    loop {
        let (found, mut error) = match ports.list() {
            Ok(p) => (p, None),
            Err(e) => (Vec::new(), Some(format!("{e:#}"))),
        };
        let pick = match &wanted {
            Wanted::None => None,
            Wanted::Named(n) => found.iter().find(|p| p.name == *n),
            // The one that is connected stays.
            Wanted::Any => found.iter().filter(|p| !p.is_loop()).find(|p| open.as_ref().is_none_or(|o| o.0 == **p)).or_else(|| found.iter().find(|p| !p.is_loop())),
        };
        if open.as_ref().map(|o| &o.0) != pick {
            if open.take().is_some() {
                shared.lift_now();
            }
            if let Some(p) = pick.filter(|p| failed.as_ref() != Some(p)) {
                let theirs = Arc::clone(shared);
                match ports.open(p, Box::new(move |bytes| theirs.take(bytes))) {
                    Ok(c) => {
                        open = Some((p.clone(), c));
                        failed = None;
                    }
                    Err(e) => {
                        error = Some(format!("{} could not be opened: {e:#}", p.name));
                        failed = Some(p.clone());
                    }
                }
            }
        }
        let now = {
            let mut s = lock(&shared.status);
            if pick.is_some() && pick == failed.as_ref() && error.is_none() {
                error.clone_from(&s.error);
            }
            let now = Status { ports: found, connected: open.as_ref().map(|o| o.0.name.clone()), error };
            let new = *s != now;
            *s = now;
            new
        };
        if now {
            (shared.wake)();
        }
        match orders.recv_timeout(LOOK) {
            Ok(Order::Want(w)) => {
                wanted = w;
                failed = None;
            }
            Ok(Order::Look) => failed = None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// The system's own MIDI inputs: ALSA, Core MIDI or Windows.
pub struct System {
    /// The name other programs see.
    client: String,
    /// Kept for looking; every connection takes one of its own.
    looker: midir::MidiInput,
}

impl Connection for midir::MidiInputConnection<()> {}

impl System {
    pub fn ports(client: &str) -> Result<Box<dyn Ports>> {
        let looker = midir::MidiInput::new(client).context("MIDI is not available on this system")?;
        Ok(Box::new(Self { client: client.to_owned(), looker }))
    }
}

/// ALSA calls a port `Device:Device MIDI 1 24:0`; the numbers change and the device is there
/// twice.
fn tidy(name: &str) -> String {
    let s = name.trim();
    let numbers = |w: &str| w.split_once(':').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && (a.to_owned() + b).bytes().all(|c| c.is_ascii_digit()));
    let s = s.rsplit_once(' ').filter(|(_, end)| numbers(end)).map_or(s, |(s, _)| s);
    let s = match s.split_once(':') {
        Some((device, port)) if port.starts_with(device) => port,
        _ => s,
    };
    s.trim().to_owned()
}

impl Ports for System {
    fn list(&mut self) -> Result<Vec<Port>> {
        let mut out: Vec<Port> = Vec::new();
        for p in self.looker.ports() {
            // One that is gone by now has no name.
            let Ok(name) = self.looker.port_name(&p) else { continue };
            let name = tidy(&name);
            if name.starts_with(&self.client) {
                continue;
            }
            // Two of the same kind.
            let twins = out.iter().filter(|o| o.name == name || o.name.strip_prefix(&name).is_some_and(|r| r.starts_with(" ("))).count();
            let name = if twins > 0 { format!("{name} ({})", twins + 1) } else { name };
            out.push(Port { id: p.id(), name });
        }
        Ok(out)
    }

    fn open(&mut self, port: &Port, mut sink: Sink) -> Result<Box<dyn Connection>> {
        let mut input = midir::MidiInput::new(&self.client)?;
        input.ignore(midir::Ignore::All);
        let p = self.looker.ports().into_iter().find(|p| p.id() == port.id).context("it is gone")?;
        let c = input.connect(&p, "keyboard", move |_, bytes, ()| sink(bytes), ()).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Box::new(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Band;
    use std::time::Instant;

    #[test]
    fn messages() {
        assert_eq!(message(&[0x93, 60, 100]), Some(Message::On { note: 60, loud: 100 }));
        assert_eq!(message(&[0x93, 60, 0]), Some(Message::Off { note: 60 }));
        assert_eq!(message(&[0x80, 60, 64]), Some(Message::Off { note: 60 }));
        assert_eq!((message(&[0xb0, 64, 127]), message(&[0xb0, 64, 3])), (Some(Message::Pedal(true)), Some(Message::Pedal(false))));
        assert_eq!((message(&[0xb0, 123, 0]), message(&[0xf8]), message(&[]), message(&[0x90, 1])), (Some(Message::AllOff), None, None, None));
    }

    fn keys(map: Map, tonic: u8, size: u8, notes: &[u8]) -> Vec<Option<u8>> {
        let mut m = Mapper { map, tonic, size, ..Mapper::default() };
        notes.iter().map(|n| m.key(*n)).collect()
    }

    #[test]
    fn white_keys_are_the_scale() {
        let fixed = Map { low: Some(60), ..Map::default() };
        assert_eq!(keys(fixed.clone(), 5, 15, &[60, 62, 61, 71, 84, 85, 86, 59]), [Some(0), Some(1), None, Some(6), Some(14), None, None, None]);
        assert_eq!(keys(fixed, 0, 8, &[60, 72, 74]), [Some(0), Some(7), None]);
        // Without a fixed place it goes along: down to a small keyboard's C3 and up again.
        assert_eq!(keys(Map::default(), 0, 15, &[60, 48, 72, 74, 60, 36, 84]), [Some(0), Some(0), Some(14), Some(8), Some(0), Some(0), Some(14)]);
    }

    #[test]
    fn other_maps() {
        let map = |keys| Map { keys, low: Some(60), ..Map::default() };
        // In D: D E F# G, and F is not in it.
        assert_eq!(keys(map(Keys::Pitch), 2, 15, &[62, 64, 66, 67, 65, 60, 86]), [Some(0), Some(1), Some(2), Some(3), None, None, Some(14)]);
        assert_eq!(keys(map(Keys::Row), 2, 8, &[60, 61, 67, 68]), [Some(0), Some(1), Some(7), None]);
        assert_eq!(keys(Map { keys: Keys::Row, ..Map::default() }, 0, 8, &[38, 36, 43, 44]), [Some(2), Some(0), Some(7), Some(0)]);
        let mut m = map(Keys::Learned);
        m.learn(40, 3);
        m.learn(41, 4);
        m.learn(40, 4);
        assert_eq!(m.learned, [(40, 4)]);
        assert_eq!(keys(m, 0, 15, &[40, 41]), [Some(4), None]);
    }

    /// Devices of a test: what is plugged in, and the line into whoever opened one.
    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<(Vec<Port>, Option<Sink>)>>);
    struct Plug(Fake);
    impl Connection for Plug {}
    impl Drop for Plug {
        fn drop(&mut self) {
            lock(&self.0.0).1 = None;
        }
    }
    impl Ports for Fake {
        fn list(&mut self) -> Result<Vec<Port>> {
            Ok(lock(&self.0).0.clone())
        }
        fn open(&mut self, port: &Port, sink: Sink) -> Result<Box<dyn Connection>> {
            anyhow::ensure!(port.name != "Broken", "it is in use");
            lock(&self.0).1 = Some(sink);
            Ok(Box::new(Plug(self.clone())))
        }
    }
    impl Fake {
        fn plug(&self, names: &[&str]) {
            lock(&self.0).0 = names.iter().map(|n| Port { id: (*n).into(), name: (*n).into() }).collect();
        }
        fn play(&self, bytes: &[u8]) {
            if let Some(s) = &mut lock(&self.0).1 {
                s(bytes);
            }
        }
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let began = Instant::now();
        while !f() {
            assert!(began.elapsed() < Duration::from_secs(10), "waited for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn plugging_playing_and_unplugging() {
        let player = Player::silent();
        let band = Band::new(&player);
        let fake = Fake::default();
        let theirs = fake.clone();
        let k = Keyboard::new(move || Ok(Box::new(theirs)), band.hands().clone(), player, Wanted::Any, || {});
        until("nothing", || k.status() == Status::default());
        fake.plug(&["Midi Through Port-0", "Keys", "Broken"]);
        k.look();
        until("the first real device", || k.status().connected.as_deref() == Some("Keys"));
        assert!(k.quiet().is_none());
        fake.play(&[0x90, 60, 127]);
        fake.play(&[0x90, 61, 127]);
        fake.play(&[0x90, 48, 1]);
        assert!(k.quiet().unwrap() < 5.0);
        let what = |k: &Keyboard| k.events().into_iter().map(|e| e.what).collect::<Vec<_>>();
        assert_eq!(
            what(&k),
            [What::Press { note: 60, key: Some(0), loud: 100 }, What::Press { note: 61, key: None, loud: 100 }, What::Press { note: 48, key: Some(0), loud: 30 }]
        );
        assert_eq!(k.low(), 48);
        // The key is down twice, and goes up with the second.
        fake.play(&[0x80, 60, 0]);
        fake.play(&[0x80, 48, 0]);
        assert_eq!(what(&k), [What::Release { note: 60, key: None }, What::Release { note: 48, key: Some(0) }]);
        // Pulled out with a key down.
        fake.play(&[0x90, 50, 127]);
        fake.plug(&["Broken"]);
        k.look();
        until("an error", || k.status().error.is_some());
        assert!(k.status().error.unwrap().contains("in use") && k.status().connected.is_none());
        assert_eq!(what(&k)[1..], [What::Release { note: 50, key: Some(1) }, What::Pedal(false)]);
        // Choosing another, and none.
        fake.plug(&["Broken", "Keys", "Pads"]);
        k.want(Wanted::Named("Pads".into()));
        until("the chosen one", || k.status().connected.as_deref() == Some("Pads") && k.status().error.is_none());
        k.set_active(false);
        fake.play(&[0x90, 60, 127]);
        assert!(!what(&k).iter().any(|w| matches!(w, What::Press { .. })));
        k.want(Wanted::None);
        until("none", || k.status().connected.is_none());
    }

    #[test]
    fn names_are_tidied() {
        assert_eq!(tidy("Launchkey Mini:Launchkey Mini MIDI 1 24:0"), "Launchkey Mini MIDI 1");
        assert_eq!(tidy("Synth:Output 129:0"), "Synth:Output");
        assert_eq!((tidy("Digital Piano"), tidy("loopMIDI Port")), ("Digital Piano".into(), "loopMIDI Port".into()));
    }

    /// Through the real thing, where the system has it: a port of our own that nothing else
    /// listens to.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_virtual_keyboard_through_the_system() {
        use midir::os::unix::VirtualOutput;
        let Some(mut out) = midir::MidiOutput::new("Test keys").ok().and_then(|o| o.create_virtual("Out").ok()) else {
            eprintln!("skipped: no MIDI on this system");
            return;
        };
        let player = Player::silent();
        let band = Band::new(&player);
        let k = Keyboard::new(|| System::ports("Toybox test"), band.hands().clone(), player, Wanted::Named("Test keys:Out".into()), || {});
        until("the port", || k.status().connected.is_some() || k.status().error.is_some());
        assert_eq!(k.status().error, None);
        out.send(&[0x90, 64, 90]).unwrap();
        out.send(&[0x80, 64, 0]).unwrap();
        let mut got = Vec::new();
        let began = Instant::now();
        while got.len() < 2 && began.elapsed() < Duration::from_secs(5) {
            got.extend(k.events());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(got.iter().map(|e| e.what).collect::<Vec<_>>(), [What::Press { note: 64, key: Some(2), loud: 87 }, What::Release { note: 64, key: Some(2) }]);
        drop(out);
        k.look();
        until("it to go", || k.status().connected.is_none());
    }
}

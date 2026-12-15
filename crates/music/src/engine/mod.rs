//! Plays a sheet and the player's hands.
//!
//! [`Engine`] makes the sound. It runs in the audio callback, so it has a fixed number of voices
//! and neither allocates, locks nor frees. [`Band`] is what the app holds: it sends the engine
//! what to do and knows where it is. [`render`] runs the same engine into memory, so a file is
//! what was heard.

mod limit;
mod render;
mod run;
#[cfg(test)]
mod tests;

pub use render::{file_rate, render};

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::Duration;

use audio::Player;
use audio::player::Clock;

use crate::instrument::Loaded;
use crate::sheet::{FULL, MOST_LAYERS, Sheet};
use run::{Ask, Engine};

/// The place of the instrument under the player's hands, after those of the layers.
pub const HANDS: usize = MOST_LAYERS;
const SLOTS: usize = MOST_LAYERS + 1;
/// Orders that fit in the queue: more than anybody plays between two blocks.
const QUEUE: usize = 1024;

/// A note of the sheet as the engine takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    tick: u32,
    end: u32,
    slot: u8,
    key: u8,
    loud: u8,
}

/// A sheet made ready to be played.
#[derive(Clone, Debug, PartialEq)]
struct Score {
    /// In order of their ticks.
    hits: Vec<Hit>,
    bpm: f64,
    tonic: usize,
    beats_per_bar: i64,
    /// 0 for a layer that is not heard.
    levels: [f32; MOST_LAYERS],
    /// Where playing stops.
    end: f64,
}

impl Score {
    /// `by_hand` is a layer that the player plays, so the engine does not.
    fn of(sheet: &Sheet, by_hand: Option<usize>) -> Self {
        let mut levels = [0.0; MOST_LAYERS];
        let mut hits = Vec::with_capacity(sheet.count());
        for (i, l) in sheet.layers.iter().enumerate().take(MOST_LAYERS) {
            if sheet.heard(i) && by_hand != Some(i) {
                levels[i] = l.volume;
            }
            if by_hand != Some(i) {
                hits.extend(l.notes.iter().map(|n| Hit { tick: n.start, end: n.end(), slot: i as u8, key: n.key, loud: n.loud }));
            }
        }
        hits.sort_by_key(|h| (h.tick, h.slot, h.key));
        Self { hits, bpm: f64::from(sheet.bpm), tonic: usize::from(sheet.tonic), beats_per_bar: i64::from(sheet.beats_per_bar.max(1)), levels, end: f64::from(sheet.whole()) }
    }
}

/// What the engine tells, without locks.
#[derive(Default)]
struct News {
    clock: Clock,
    /// The order to play that came to its end.
    ended: AtomicU32,
}

/// Plays single keys from any thread, such as that of a MIDI keyboard.
#[derive(Clone)]
pub struct Hands {
    tx: SyncSender<Ask>,
    player: Player,
}

impl Hands {
    /// `loud` is 1 to [`FULL`]. Never waits; a key is lost when the engine is a thousand behind.
    pub fn press(&self, key: u8, loud: u8) {
        self.send(Ask::Press { key, loud: loud.clamp(1, FULL) });
    }

    pub fn release(&self, key: u8) {
        self.send(Ask::Release { key });
    }

    /// While it is down, notes sound on after their keys go up.
    pub fn pedal(&self, down: bool) {
        self.send(Ask::Pedal(down));
    }

    /// Lets go of every key and the pedal.
    pub fn lift(&self) {
        self.send(Ask::Lift);
    }

    fn send(&self, ask: Ask) {
        let _ = self.tx.try_send(ask);
        self.player.wake();
    }
}

/// What was last asked of the transport, so that the window shows it at once.
#[derive(Clone, Copy, Debug, Default)]
struct Wish {
    serial: u32,
    playing: bool,
    pos: f64,
}

/// The app's side of the engine. Positions are ticks of the sheet; below 0 is a count-in at its
/// start.
pub struct Band {
    hands: Hands,
    news: Arc<News>,
    wish: Wish,
    /// One handle of everything the engine may have, so that nothing is freed where it plays.
    kits: Vec<Arc<Loaded>>,
    scores: Vec<Arc<Score>>,
    slots: [Option<Arc<Loaded>>; SLOTS],
}

impl Band {
    /// Puts an engine into the player.
    pub fn new(player: &Player) -> Self {
        let (engine, tx, news) = Engine::new(player.now());
        player.set_live(Box::new(engine));
        Self {
            hands: Hands { tx, player: player.clone() },
            news,
            wish: Wish::default(),
            kits: Vec::new(),
            scores: Vec::new(),
            slots: std::array::from_fn(|_| None),
        }
    }

    pub fn hands(&self) -> &Hands {
        &self.hands
    }

    /// Orders that must arrive. The queue is emptied many times a second, or by the player's own
    /// thread when nothing is playing.
    fn send(&self, ask: Ask) {
        let mut ask = ask;
        for _ in 0..200 {
            match self.hands.tx.try_send(ask) {
                Err(TrySendError::Full(back)) => ask = back,
                _ => break,
            }
            self.hands.player.wake();
            std::thread::sleep(Duration::from_millis(1));
        }
        self.hands.player.wake();
    }

    /// Gives a layer, or [`HANDS`], its instrument. Notes that sound go on in the old one.
    pub fn set_kit(&mut self, slot: usize, kit: Option<&Arc<Loaded>>) {
        let same = |a: &Option<Arc<Loaded>>| match (a, kit) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if slot >= SLOTS || same(&self.slots[slot]) {
            return;
        }
        self.slots[slot] = kit.cloned();
        if let Some(k) = kit
            && !self.kits.iter().any(|o| Arc::ptr_eq(o, k))
        {
            self.kits.push(Arc::clone(k));
        }
        self.send(Ask::Kit(slot, kit.cloned()));
        self.kits.retain(|k| Arc::strong_count(k) > 1);
    }

    /// Takes over an edited sheet. While playing, it goes on from where it is.
    pub fn set_sheet(&mut self, sheet: &Sheet, by_hand: Option<usize>) {
        let score = Score::of(sheet, by_hand);
        if self.scores.last().is_some_and(|s| **s == score) {
            return;
        }
        let score = Arc::new(score);
        self.scores.push(Arc::clone(&score));
        self.send(Ask::Score(score));
        self.scores.retain(|s| Arc::strong_count(s) > 1);
    }

    /// The musical key of what is played by hand.
    pub fn set_tonic(&self, tonic: u8) {
        self.send(Ask::Tonic(usize::from(tonic)));
    }

    pub fn set_hands_level(&self, level: f32) {
        self.send(Ask::HandsLevel(level.clamp(0.0, 1.5)));
    }

    /// 1 is the sheet's own tempo.
    pub fn set_speed(&self, speed: f32) {
        self.send(Ask::Speed(f64::from(speed.clamp(0.1, 4.0))));
    }

    /// Goes round these ticks once it gets there.
    pub fn set_loop(&self, ticks: Option<(u32, u32)>) {
        self.send(Ask::Loop(ticks.filter(|(a, b)| a < b).map(|(a, b)| (f64::from(a), f64::from(b)))));
    }

    pub fn set_click(&self, on: bool) {
        self.send(Ask::Click(on));
    }

    /// Waits when it gets to this tick, until the gate is moved on.
    pub fn set_gate(&self, tick: Option<u32>) {
        self.send(Ask::Gate(tick.map(f64::from)));
    }

    /// Plays from a tick after counting in for `lead` ticks. With `on` it does not stop at the
    /// sheet's end, so that more can be recorded.
    pub fn play(&mut self, from: f64, lead: f64, on: bool) {
        let serial = self.wish.serial.wrapping_add(1).max(1);
        self.wish = Wish { serial, playing: true, pos: from - lead };
        self.send(Ask::Play { from, lead, on, serial });
    }

    /// Stops and stays at a tick, or where it is.
    pub fn stop(&mut self, at: Option<f64>) {
        let pos = at.unwrap_or_else(|| self.position()).max(0.0);
        let serial = self.wish.serial.wrapping_add(1).max(1);
        self.wish = Wish { serial, playing: false, pos };
        self.send(Ask::Stop { at: pos, serial });
    }

    /// Goes to a tick and plays on if it was playing.
    pub fn seek(&mut self, to: f64) {
        if self.is_playing() { self.play(to, 0.0, false) } else { self.stop(Some(to)) }
    }

    /// Ends every sound.
    pub fn hush(&self) {
        self.send(Ask::Hush);
    }

    pub fn is_playing(&self) -> bool {
        self.wish.playing && self.news.ended.load(Ordering::Acquire) != self.wish.serial
    }

    /// The tick that is heard now.
    pub fn position(&self) -> f64 {
        self.position_at(self.hands.player.now())
    }

    /// The tick that is heard at a moment of [`Player::now`]: what somebody who presses a key
    /// then presses it to.
    pub fn position_at(&self, when: u64) -> f64 {
        let m = self.news.clock.read();
        if m.serial == self.wish.serial { m.at(when) } else { self.wish.pos }
    }
}

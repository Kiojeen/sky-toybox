//! What runs inside the audio callback: the single sound with live effects, the mix, and the
//! hand-over between them. Nothing here allocates, locks, waits or frees once it is playing.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};

use crate::bank::Pcm;
use crate::dsp::{Engine, FxSettings};
use crate::mix::{BLOCK, Mix, RATE, Reader};
use crate::resample::Kernel;

use super::bed::Bed;
use super::live::Live;
use super::shared::{Mark, Shared};

/// Seconds of fade around anything that would click: a seek, a pause, another source.
const RAMP_S: f32 = 0.005;
/// Frames over which an edited mix takes over from the one before.
const BLEND: usize = 480;
/// Room for resampling a mix to the device's rate.
const SCRATCH: usize = 4096;

pub(super) enum Cmd {
    /// The sound and its peak level.
    Load(Option<Arc<Pcm>>, f32, u32),
    Replace(Arc<Pcm>, f32),
    Fx(FxSettings),
    Bypass(bool),
    Region(Option<(f64, f64)>),
    Loop(Option<(f64, f64)>),
    Play(u32),
    Pause(f64, u32),
    Stop(u32),
    Seek(f64, u32),
    Mix(Arc<Mix>),
    /// First and last frame at [`RATE`].
    MixPlay(i64, i64, u32),
    MixPause(i64, u32),
    Live(Box<dyn Live>),
    /// A second live source, which does not take the place of the instrument.
    Extra(Box<dyn Live>),
    /// The background track, silent and at its start.
    BedLoad(Option<Arc<Pcm>>),
    /// Play or pause it, fading over this many seconds.
    BedPlay(bool, f32),
    BedLevel(f32),
    BedDuck(bool),
    BedSeek(f64),
}

impl Cmd {
    /// Breaks the sound off, so it has to be faded out first.
    fn cuts(&self) -> bool {
        match self {
            Self::Load(..) | Self::Replace(..) | Self::Bypass(_) | Self::Pause(..) | Self::Stop(_) | Self::Seek(..) | Self::MixPlay(..) | Self::MixPause(..) => true,
            Self::Fx(_) | Self::Region(_) | Self::Loop(_) | Self::Play(_) | Self::Mix(_) | Self::Live(_) | Self::Extra(_) => false,
            Self::BedLoad(_) | Self::BedPlay(..) | Self::BedLevel(_) | Self::BedDuck(_) | Self::BedSeek(_) => false,
        }
    }
}

/// What the callback has finished with. Freed by the control thread.
pub(super) enum Old {
    Pcm(#[allow(dead_code)] Arc<Pcm>),
    Mix(#[allow(dead_code)] Arc<Mix>),
    Live(#[allow(dead_code)] Box<dyn Live>),
}

struct MixDeck {
    mix: Arc<Mix>,
    reader: Reader,
    /// The mix before an edit, and how many frames it still sounds.
    last: Option<(Arc<Mix>, usize)>,
    last_reader: Reader,
    /// Playing started at this frame, `played` device frames ago.
    from: i64,
    played: i64,
    to: i64,
    playing: bool,
    /// The device's rate, and the way there when it is not [`RATE`].
    rate: u32,
    kernel: Option<Arc<Kernel>>,
    scratch: Vec<[f32; 2]>,
}

impl MixDeck {
    fn new() -> Self {
        Self {
            mix: Arc::new(Mix::default()),
            reader: Reader::new(),
            last: None,
            last_reader: Reader::new(),
            from: 0,
            played: 0,
            to: 0,
            playing: false,
            rate: RATE,
            kernel: None,
            scratch: vec![[0.0; 2]; SCRATCH],
        }
    }

    /// Frame at [`RATE`], with its fraction.
    fn position(&self) -> f64 {
        self.from as f64 + self.played as f64 * f64::from(RATE) / f64::from(self.rate)
    }

    fn set_rate(&mut self, rate: u32) {
        if rate != self.rate {
            self.from = self.position().round() as i64;
            self.played = 0;
            self.rate = rate;
            self.kernel = (rate != RATE).then(|| Kernel::get(RATE, rate));
        }
    }

    fn place(&mut self, at: i64) {
        (self.from, self.played) = (at, 0);
        self.reader.reset();
    }

    /// Fills `out` and returns false when the end was reached on the way.
    fn render(&mut self, out: &mut [[f32; 2]]) -> bool {
        // Device frames until the end.
        let left = ((self.to - self.from) as f64 * f64::from(self.rate) / f64::from(RATE)).ceil() as i64 - self.played;
        let n = left.clamp(0, out.len() as i64) as usize;
        let (sound, rest) = out.split_at_mut(n);
        rest.fill([0.0; 2]);
        for part in sound.chunks_mut(BLOCK) {
            let at = (self.from, self.played);
            let way = self.kernel.as_deref().map(|k| (k, self.rate));
            read(&self.mix, &mut self.reader, way, at, &mut self.scratch, part);
            if let Some((last, left)) = &mut self.last {
                let mut before = [[0.0f32; 2]; BLOCK];
                let before = &mut before[..part.len()];
                read(last, &mut self.last_reader, way, at, &mut self.scratch, before);
                for (f, b) in part.iter_mut().zip(before) {
                    let t = *left as f32 / BLEND as f32;
                    f[0] += (b[0] - f[0]) * t;
                    f[1] += (b[1] - f[1]) * t;
                    *left = left.saturating_sub(1);
                }
            }
            self.played += part.len() as i64;
        }
        left > out.len() as i64
    }
}

/// Reads device frames starting `at.1` after mix frame `at.0`.
fn read(mix: &Mix, reader: &mut Reader, way: Option<(&Kernel, u32)>, at: (i64, i64), scratch: &mut [[f32; 2]], out: &mut [[f32; 2]]) {
    let Some((kernel, rate)) = way else {
        reader.read(mix, at.0 + at.1, out);
        return;
    };
    let (to, from, half) = (i64::from(rate), i64::from(RATE), kernel.half() as i64);
    let place = |k: i64| (at.0 + k * from / to, (k * from % to) as f64 / to as f64);
    let piece = ((scratch.len() as i64 - 2 * half - 2) * to / from).clamp(1, BLOCK as i64) as usize;
    for (n, part) in out.chunks_mut(piece).enumerate() {
        let k0 = at.1 + (n * piece) as i64;
        let lo = place(k0).0 + 1 - half;
        let hi = place(k0 + part.len() as i64 - 1).0 + half;
        let around = &mut scratch[..(hi - lo + 1) as usize];
        reader.read(mix, lo, around);
        for (m, o) in part.iter_mut().enumerate() {
            let (i, f) = place(k0 + m as i64);
            let a = (i + 1 - half - lo) as usize;
            *o = kernel.read(f, &around[a..a + 2 * half as usize]);
        }
    }
}

pub(super) struct Desk {
    shared: Arc<Shared>,
    rx: Receiver<Cmd>,
    trash: SyncSender<Old>,
    /// Waiting for room in the trash. No command is taken while something is here.
    old: [Option<Old>; 3],
    /// A command that waits for the fade to end.
    held: Option<Cmd>,
    sound: Engine,
    sound_serial: u32,
    /// Where the sound's position last jumped to.
    sound_from: f64,
    bypass: bool,
    mix: MixDeck,
    mix_serial: u32,
    live: Option<Box<dyn Live>>,
    extra: Option<Box<dyn Live>>,
    bed: Bed,
    rate: f32,
    /// For the decks: 0 silent, 1 open.
    gate: f32,
    volume: f32,
}

impl Desk {
    pub fn new(shared: Arc<Shared>, rx: Receiver<Cmd>, trash: SyncSender<Old>) -> Self {
        Self {
            rx,
            trash,
            old: [None, None, None],
            held: None,
            sound: Engine::new(RATE as f32),
            sound_serial: 0,
            sound_from: 0.0,
            bypass: false,
            mix: MixDeck::new(),
            mix_serial: 0,
            live: None,
            extra: None,
            bed: Bed::new(),
            rate: RATE as f32,
            gate: 0.0,
            volume: shared.volume(),
            shared,
        }
    }

    /// Fits everything to the device's rate. Allocates; call it before the stream starts.
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
        self.sound.set_rate(rate as f32);
        self.mix.set_rate(rate);
        self.bed.set_rate(rate);
        for l in self.live.iter_mut().chain(&mut self.extra) {
            l.set_rate(rate);
        }
        self.volume = self.shared.volume();
    }

    /// Anything to be heard, or about to be.
    pub fn sounding(&self) -> bool {
        self.decks() || self.bed.sounding() || self.live.iter().chain(&self.extra).any(|l| l.sounding())
    }

    /// One of the decks is playing.
    fn decks(&self) -> bool {
        self.sound.is_playing() || self.mix.playing
    }

    /// Takes the waiting commands while no stream is open.
    pub fn settle(&mut self) {
        self.gate = 0.0;
        self.commands();
        for l in self.live.iter_mut().chain(&mut self.extra) {
            l.settle();
        }
        self.tell(self.shared.now(), false);
    }

    /// Hands finished sounds to the control thread. False while there is no room for them.
    fn flush(&mut self) -> bool {
        for slot in &mut self.old {
            if let Some(old) = slot.take()
                && let Err(TrySendError::Full(back) | TrySendError::Disconnected(back)) = self.trash.try_send(old)
            {
                *slot = Some(back);
                return false;
            }
        }
        true
    }

    fn retire(&mut self, old: Option<Old>) {
        if let Some(old) = old
            && let Some(slot) = self.old.iter_mut().find(|s| s.is_none())
        {
            *slot = Some(old);
        }
    }

    fn commands(&mut self) {
        loop {
            if self.mix.last.as_ref().is_some_and(|(_, left)| *left == 0) && self.flush() {
                let done = self.mix.last.take();
                self.retire(done.map(|(m, _)| Old::Mix(m)));
            }
            if !self.flush() {
                return;
            }
            let Some(cmd) = self.held.take().or_else(|| self.rx.try_recv().ok()) else { return };
            if self.decks() && self.gate > 0.0 && (cmd.cuts() || matches!(cmd, Cmd::Play(_)) && self.mix.playing) {
                self.held = Some(cmd);
                return;
            }
            self.apply(cmd);
        }
    }

    fn apply(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Load(pcm, peak, serial) => {
                let old = self.sound.set_source(pcm, peak);
                self.retire(old.map(Old::Pcm));
                self.sound_at(serial);
            }
            Cmd::Replace(pcm, peak) => {
                let old = self.sound.replace_source(pcm, peak);
                self.retire(old.map(Old::Pcm));
                self.sound_from = self.sound.position();
            }
            Cmd::Fx(s) => self.sound.set_settings(&s),
            Cmd::Bypass(on) => {
                self.bypass = on;
                self.sound.set_bypass(on);
            }
            Cmd::Region(r) => self.sound.set_region(r),
            Cmd::Loop(r) => self.sound.set_loop(r),
            Cmd::Play(serial) => {
                if self.mix.playing {
                    self.mix.playing = false;
                    self.shared.mix.ended.store(self.mix_serial, Ordering::Release);
                }
                let before = (self.sound.is_playing(), self.sound.position());
                self.sound.play();
                if !before.0 {
                    // A sound that starts at its beginning keeps its first hit; anywhere else
                    // it fades in.
                    let (a, b) = self.sound.span();
                    let p = self.sound.position();
                    self.gate = if p <= a || p >= b - 1.0 { 1.0 } else { 0.0 };
                }
                if self.sound.is_playing() {
                    self.sound_at(serial);
                } else {
                    // Nothing is loaded.
                    self.sound_serial = serial;
                    self.shared.sound.ended.store(serial, Ordering::Release);
                }
            }
            Cmd::Pause(at, serial) => {
                self.sound.pause();
                self.sound.seek(at);
                self.sound_at(serial);
            }
            Cmd::Stop(serial) => {
                self.sound.stop();
                self.sound_at(serial);
            }
            Cmd::Seek(at, serial) => {
                self.sound.seek(at);
                self.sound_at(serial);
            }
            Cmd::Mix(mix) => {
                let old = std::mem::replace(&mut self.mix.mix, mix);
                if self.mix.playing {
                    let older = self.mix.last.replace((old, BLEND));
                    self.retire(older.map(|(m, _)| Old::Mix(m)));
                    std::mem::swap(&mut self.mix.reader, &mut self.mix.last_reader);
                } else {
                    self.retire(Some(Old::Mix(old)));
                }
                self.mix.reader.reset();
            }
            Cmd::MixPlay(from, to, serial) => {
                if self.sound.is_playing() {
                    self.sound.pause();
                    self.shared.sound.ended.store(self.sound_serial, Ordering::Release);
                }
                self.mix.place(from);
                self.mix.to = to;
                self.mix.playing = from < to;
                self.mix_serial = serial;
                if !self.mix.playing {
                    self.shared.mix.ended.store(serial, Ordering::Release);
                }
                self.gate = if from <= 0 { 1.0 } else { 0.0 };
                self.drop_last();
            }
            Cmd::MixPause(at, serial) => {
                self.mix.place(at);
                self.mix.playing = false;
                self.mix_serial = serial;
                self.drop_last();
            }
            Cmd::Live(mut live) => {
                live.set_rate(self.rate as u32);
                let old = self.live.replace(live);
                self.retire(old.map(Old::Live));
            }
            Cmd::Extra(mut live) => {
                live.set_rate(self.rate as u32);
                let old = self.extra.replace(live);
                self.retire(old.map(Old::Live));
            }
            Cmd::BedLoad(pcm) => {
                let old = self.bed.load(pcm);
                self.retire(old.map(Old::Pcm));
            }
            Cmd::BedPlay(on, fade) => self.bed.play(on, fade),
            Cmd::BedLevel(level) => self.bed.set_level(level),
            Cmd::BedDuck(on) => self.bed.duck(on),
            Cmd::BedSeek(secs) => self.bed.seek(secs),
        }
    }

    /// After a jump there is nothing to blend from.
    fn drop_last(&mut self) {
        let last = self.mix.last.take();
        self.retire(last.map(|(m, _)| Old::Mix(m)));
    }

    fn sound_at(&mut self, serial: u32) {
        self.sound_serial = serial;
        self.sound_from = self.sound.position();
    }

    /// Publishes both positions: the next frame rendered is heard at `heard`.
    fn tell(&mut self, heard: u64, moving: bool) {
        let pos = self.sound.position();
        let speed = if moving { self.sound.velocity() } else { 0.0 };
        let (mut lo, mut hi) = self.sound.span();
        if speed < 0.0 {
            self.sound_from = if self.sound_from < pos { hi } else { self.sound_from };
            hi = self.sound_from;
        } else {
            self.sound_from = if self.sound_from > pos { lo } else { self.sound_from };
            lo = self.sound_from;
        }
        self.shared.sound.clock.write(Mark { serial: self.sound_serial, pos, heard, speed, lo: lo.min(pos), hi: hi.max(pos) });
        let secs = |f: f64| f / f64::from(RATE);
        self.shared.bed.store(self.bed.seconds().to_bits(), Ordering::Relaxed);
        let m = &self.mix;
        self.shared.mix.clock.write(Mark {
            serial: self.mix_serial,
            pos: secs(m.position()),
            heard,
            speed: if moving && m.playing { 1.0 } else { 0.0 },
            lo: secs(m.from as f64),
            hi: secs((m.to.max(m.from)) as f64).max(secs(m.position())),
        });
    }

    /// The next stereo frames, the first of which is heard at `heard`.
    pub fn fill(&mut self, out: &mut [[f32; 2]], heard: u64) {
        self.commands();
        self.tell(heard, true);
        let step = 1.0 / (RAMP_S * self.rate);
        let target = self.shared.volume();
        let mut peak = [0.0f32; 2];
        let mut done = 0;
        while done < out.len() {
            if self.held.is_some() && self.gate == 0.0 {
                self.commands();
                self.tell(heard + (done as f64 / f64::from(self.rate) * 1e9) as u64, true);
            }
            let shut = self.held.is_some();
            let most = if shut { (self.gate / step).ceil().max(1.0) as usize } else { BLOCK };
            let end = out.len().min(done + most.min(BLOCK));
            let part = &mut out[done..end];
            if self.mix.playing {
                if !self.mix.render(part) {
                    self.mix.playing = false;
                    self.shared.mix.ended.store(self.mix_serial, Ordering::Release);
                }
            } else {
                let was = self.sound.is_playing();
                self.sound.render(part);
                if was && !self.sound.is_playing() {
                    self.shared.sound.ended.store(self.sound_serial, Ordering::Release);
                }
            }
            // What is played live is on top, and no seek or pause of a deck cuts into it.
            let mut live = [[0.0f32; 2]; BLOCK];
            for l in self.live.iter_mut().chain(&mut self.extra) {
                l.add(&mut live[..part.len()], heard + (done as f64 / f64::from(self.rate) * 1e9) as u64);
            }
            // The background track is under the decks' own volume, but not under their gate: a
            // seek or a pause of a deck does not stop it.
            self.bed.add(&mut live[..part.len()]);
            for (f, l) in part.iter_mut().zip(live) {
                self.gate = if shut { (self.gate - step).max(0.0) } else { (self.gate + step).min(1.0) };
                // Volume changes glide over a few milliseconds.
                self.volume += (target - self.volume) * 0.002;
                for c in 0..2 {
                    let v = (f[c] * self.gate + l[c]) * self.volume;
                    peak[c] = peak[c].max(v.abs());
                    f[c] = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
                }
                self.shared.scope.push((f[0] + f[1]) * 0.5);
            }
            if !self.decks() && self.held.is_some() {
                self.gate = 0.0;
            }
            done = end;
        }
        for (c, p) in peak.into_iter().enumerate() {
            self.shared.meet(c, p);
        }
        self.shared.busy.store(self.sounding() || self.held.is_some(), Ordering::Relaxed);
    }
}

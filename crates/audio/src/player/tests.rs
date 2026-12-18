//! The callback's side driven by hand, and the whole player without a device.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use super::desk::{Cmd, Desk, Old};
use super::shared::Shared;
use super::*;
use crate::dsp::builtin_presets;
use crate::mix::Clip;

thread_local! { static WATCHED: Cell<Option<u32>> = const { Cell::new(None) }; }

/// Counts what a watched thread allocates and frees.
struct Watch;

fn note() {
    let _ = WATCHED.try_with(|w| w.set(w.get().map(|n| n + 1)));
}

// SAFETY: hands everything to the system allocator.
unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static WATCH: Watch = Watch;

/// What `f` allocated and freed.
fn watched(f: impl FnOnce()) -> u32 {
    WATCHED.set(Some(0));
    f();
    WATCHED.take().unwrap()
}

fn flat(secs: f32, v: f32) -> Arc<Pcm> {
    Arc::new(Pcm::new(48_000, 1, vec![v; (secs * 48_000.0) as usize]))
}

fn hum(secs: f32) -> Arc<Pcm> {
    Arc::new(Pcm::new(48_000, 1, (0..(secs * 48_000.0) as usize).map(|i| (i as f32 * 0.01).sin() * 0.5).collect()))
}

struct Bench {
    desk: Desk,
    tx: SyncSender<Cmd>,
    trash: Receiver<Old>,
    shared: Arc<Shared>,
    heard: u64,
}

impl Bench {
    fn new() -> Self {
        let shared = Arc::new(Shared::default());
        shared.volume.store(1.0f32.to_bits(), Ordering::Relaxed);
        let (tx, rx) = sync_channel(64);
        let (t, trash) = sync_channel(8);
        Self { desk: Desk::new(Arc::clone(&shared), rx, t), tx, trash, shared, heard: 0 }
    }

    fn send(&self, cmds: impl IntoIterator<Item = Cmd>) {
        cmds.into_iter().for_each(|c| self.tx.try_send(c).ok().unwrap());
    }

    fn run(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![[0.0; 2]; frames];
        for b in out.chunks_mut(512) {
            self.desk.fill(b, self.heard);
            self.heard += (b.len() as f64 / 48_000.0 * 1e9) as u64;
        }
        out.iter().map(|f| f[0]).collect()
    }
}

fn steepest(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn nothing_clicks_and_the_first_hit_stays() {
    let mut b = Bench::new();
    b.send([Cmd::Load(Some(flat(2.0, 0.5)), 0.5, 1), Cmd::Play(2)]);
    let out = b.run(2_000);
    assert_eq!(out[0], 0.5, "a sound that starts at its beginning is not faded in");
    // Seeks, pauses and edits ramp over 5 ms: 240 frames, so 0.5 / 240 a step.
    for cmd in [Cmd::Seek(50_000.0, 3), Cmd::Replace(flat(2.0, 0.4), 0.4), Cmd::Bypass(true), Cmd::Pause(50_500.0, 4), Cmd::Play(5), Cmd::Stop(6)] {
        b.send([cmd]);
        let out = b.run(2_000);
        assert!(steepest(&out) < 0.004, "{}", steepest(&out));
    }
    assert!(b.run(512).iter().all(|v| *v == 0.0));
    assert_eq!(b.shared.sound.clock.read().serial, 6);
}

#[test]
fn one_source_at_a_time() {
    let mut b = Bench::new();
    let mix = Arc::new(Mix::new([Clip::new(flat(2.0, 0.25), 0.0)]));
    b.send([Cmd::Load(Some(hum(2.0)), 0.5, 1), Cmd::Play(2), Cmd::Mix(mix)]);
    b.run(1_000);
    b.send([Cmd::MixPlay(4_800, 48_000, 7)]);
    let out = b.run(2_000);
    assert!(steepest(&out) < 0.01);
    assert_eq!(out[1_999], 0.25);
    assert_eq!(b.shared.sound.ended.load(Ordering::Relaxed), 2, "the sound knows it was stopped");
    let m = b.shared.mix.clock.read();
    assert_eq!((m.serial, m.speed, m.lo), (7, 1.0, 0.1));
    // The sound goes on from where it was.
    let at = b.desk_pos();
    b.send([Cmd::Play(3)]);
    b.run(2_000);
    assert!(at > 900.0 && b.desk_pos() > at);
    assert_eq!(b.shared.mix.ended.load(Ordering::Relaxed), 7);
}

impl Bench {
    fn desk_pos(&self) -> f64 {
        self.shared.sound.clock.read().pos
    }
}

#[test]
fn a_mix_plays_what_is_exported_and_ends_on_its_frame() {
    let clip = |pcm: Arc<Pcm>, start| Clip::new(pcm, start);
    let sound = Arc::new(Pcm::new(44_100, 2, hum(1.0).samples.clone()));
    let mix = Arc::new(Mix::new([clip(Arc::clone(&sound), 0.0), clip(hum(0.7), 0.2)]));
    let mut want = vec![[0.0; 2]; 9_000];
    mix.render(0, &mut want);
    let mut b = Bench::new();
    b.send([Cmd::Mix(Arc::clone(&mix)), Cmd::MixPlay(0, 9_000, 1)]);
    let out = b.run(10_000);
    let off = out.iter().zip(&want).map(|(a, w)| (a - w[0]).abs()).fold(0.0, f32::max);
    assert!(off < 1e-6, "{off}");
    assert!(out[9_000..].iter().all(|v| *v == 0.0));
    assert_eq!(b.shared.mix.ended.load(Ordering::Relaxed), 1);

    // On a 44.1 kHz device the same film takes the same time.
    let mut b = Bench::new();
    b.desk.set_rate(44_100);
    b.send([Cmd::Mix(Arc::new(Mix::new([clip(flat(1.0, 0.3), 0.5)]))), Cmd::MixPlay(0, 48_000, 1)]);
    let out = b.run(44_100);
    let first = out.iter().position(|v| *v > 0.15).unwrap();
    assert!((first as i64 - 22_050).abs() <= 1, "{first}");
    assert!((out[40_000] - 0.3).abs() < 1e-4);
}

#[test]
fn edits_blend_while_playing() {
    let mut b = Bench::new();
    let of = |v| Arc::new(Mix::new([Clip::new(flat(2.0, v), 0.0)]));
    b.send([Cmd::Mix(of(0.2)), Cmd::MixPlay(0, 96_000, 1)]);
    b.run(1_000);
    b.send([Cmd::Mix(of(0.6))]);
    let out = b.run(2_000);
    assert!(steepest(&out) < 0.002 && (out[1_999] - 0.6).abs() < 1e-6, "{}", steepest(&out));
    // Faster edits than blends: nothing is lost and everything is handed back.
    for i in 0..50 {
        b.send([Cmd::Mix(of(0.01 * i as f32))]);
        b.run(100);
        while b.trash.try_recv().is_ok() {}
    }
    let out = b.run(2_000);
    assert!((out[1_999] - 0.49).abs() < 1e-6);
}

#[test]
fn the_background_track_plays_under_the_decks_and_is_never_cut_by_them() {
    let mut b = Bench::new();
    b.send([Cmd::BedLoad(Some(flat(30.0, 0.2))), Cmd::BedPlay(true, 0.0)]);
    let alone = b.run(2_000);
    assert!((alone[1_999] - 0.2).abs() < 1e-3, "{}", alone[1_999]);
    assert!(b.desk.sounding());
    // A deck plays over it, stops, and the track goes on.
    b.send([Cmd::Load(Some(flat(2.0, 0.3)), 0.3, 1), Cmd::Play(2)]);
    let over = b.run(2_000);
    assert!((over[1_999] - 0.5).abs() < 1e-3, "{}", over[1_999]);
    b.send([Cmd::Stop(3)]);
    let after = b.run(4_000);
    assert!((after[3_999] - 0.2).abs() < 1e-3);
    assert!(b.shared.bed.load(Ordering::Relaxed) != 0, "its position is told");
    // Ducked, then paused: nothing is left to play, and the output may close.
    b.send([Cmd::BedDuck(true)]);
    b.run(48_000);
    assert!(!b.desk.sounding());
    // Only the bed is under a count of allocations that must stay zero, even with a swap.
    let mut out = [[0.0f32; 2]; 700];
    b.send([Cmd::BedDuck(false), Cmd::BedLevel(0.5)]);
    assert_eq!(watched(|| (0..40).for_each(|_| b.desk.fill(&mut out, 0))), 0);
    let new = flat(20.0, 0.1);
    b.send([Cmd::BedLoad(Some(new)), Cmd::BedSeek(3.0), Cmd::BedPlay(false, 0.2)]);
    assert_eq!(watched(|| (0..40).for_each(|_| b.desk.fill(&mut out, 0))), 0);
    assert!(b.trash.try_recv().is_ok(), "the old track is freed elsewhere");
}

#[test]
fn the_callback_never_allocates_or_frees() {
    let mut b = Bench::new();
    let sounds: Vec<_> = (0..4).map(|_| hum(0.3)).collect();
    let mixes: Vec<_> = (0..4)
        .map(|i| Arc::new(Mix::new([Clip::new(hum(0.5), 0.01 * f64::from(i)), Clip::new(Arc::new(Pcm::new(44_100, 2, hum(0.8).samples.clone())), 0.0)])))
        .collect();
    let presets = builtin_presets();
    let mut out = [[0.0f32; 2]; 700];
    for (i, sound) in sounds.into_iter().enumerate() {
        // The test gives away its only copy, so freeing it in the callback would show.
        b.send([Cmd::Load(Some(sound), 0.5, 1), Cmd::Loop(Some((100.0, 5_000.0))), Cmd::Play(2)]);
        for p in &presets[i * 4..i * 4 + 4] {
            b.send([Cmd::Fx(p.settings)]);
            let n = watched(|| (0..30).for_each(|_| b.desk.fill(&mut out, 0)));
            assert_eq!(n, 0, "{}", p.name);
        }
        b.send([Cmd::Seek(50.0, 3), Cmd::Bypass(true), Cmd::Region(Some((0.0, 9_000.0)))]);
        assert_eq!(watched(|| (0..4).for_each(|_| b.desk.fill(&mut out, 0))), 0);
    }
    for m in mixes {
        b.send([Cmd::Mix(m), Cmd::MixPlay(0, 48_000, 9)]);
        assert_eq!(watched(|| (0..8).for_each(|_| b.desk.fill(&mut out, 0))), 0);
    }
    b.send([Cmd::MixPause(5, 10), Cmd::Load(None, 1.0, 11)]);
    assert_eq!(watched(|| (0..8).for_each(|_| b.desk.fill(&mut out, 0))), 0);
}

#[test]
fn a_full_trash_waits_instead_of_freeing() {
    let mut b = Bench::new();
    let last = hum(0.1);
    for i in 0..20 {
        b.send([Cmd::Load(Some(hum(0.1)), 0.5, i)]);
    }
    b.send([Cmd::Load(Some(Arc::clone(&last)), 0.5, 99), Cmd::Play(100)]);
    let mut out = [[0.0f32; 2]; 64];
    assert_eq!(watched(|| (0..10).for_each(|_| b.desk.fill(&mut out, 0))), 0);
    assert!(!b.desk.sounding(), "still waiting for room");
    for _ in 0..10 {
        while b.trash.try_recv().is_ok() {}
        b.desk.fill(&mut out, 0);
    }
    assert!(b.desk.sounding());
}

fn until(what: &str, secs: f32, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed().as_secs_f32() < secs, "waited {secs} s for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_whole_player_keeps_time_without_a_device() {
    let p = Player::silent();
    assert!(!p.is_playing() && p.status() == Status::default());
    p.sound.load(Some(hum(0.4)));
    p.sound.play();
    assert!(p.sound.is_playing(), "at once, before any thread has run");
    let t = Instant::now();
    until("the position to move", 2.0, || p.sound.position() > 4_800.0);
    until("the end", 3.0, || !p.sound.is_playing());
    assert!(t.elapsed().as_secs_f32() > 0.25, "{:?}", t.elapsed());
    assert!((p.sound.position() - 19_200.0).abs() < 2.0, "{}", p.sound.position());
    assert!(p.take_peaks()[0] > 0.2);

    p.sound.seek(1_000.0);
    assert_eq!(p.sound.position(), 1_000.0);
    p.mix.set(Arc::new(Mix::default()));
    p.sound.play();
    p.mix.play(3.0, 60.0);
    until("the mix to take over", 2.0, || !p.sound.is_playing() && p.mix.position() > 3.05);
    // Positions never step back while playing.
    let mut last = p.mix.position();
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(1));
        let now = p.mix.position();
        assert!(now >= last - 1e-3, "{now} after {last}");
        last = now;
    }
    let before = Instant::now();
    let at = p.mix.position();
    std::thread::sleep(Duration::from_millis(300));
    let drift = (p.mix.position() - at - before.elapsed().as_secs_f64()).abs();
    assert!(drift < 0.05, "{drift}");
    p.mix.pause();
    let rest = p.mix.position();
    assert!(!p.is_playing());
    std::thread::sleep(Duration::from_millis(60));
    assert!((p.mix.position() - rest).abs() < 1e-4, "{} {rest}", p.mix.position());
    p.mix.play(1.0, 1.1);
    until("the film's end", 2.0, || !p.mix.is_playing());
    assert!((p.mix.position() - 1.1).abs() < 1e-6);
    p.sound.load(None);
    p.sound.play();
    until("playing nothing to stop", 2.0, || !p.sound.is_playing());
}

/// Clicks once for every number sent to it: 1.0 at that frame of its next block.
struct Clicker {
    rx: Receiver<usize>,
    next: Option<usize>,
    made: Arc<AtomicU32>,
}

impl Live for Clicker {
    fn set_rate(&mut self, _: u32) {}
    fn settle(&mut self) {
        self.next = self.next.or_else(|| self.rx.try_recv().ok());
    }
    fn add(&mut self, out: &mut [[f32; 2]], _: u64) {
        self.settle();
        if let Some(n) = self.next.take() {
            out[n] = [out[n][0] + 1.0, out[n][1] + 1.0];
            self.made.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn sounding(&self) -> bool {
        self.next.is_some()
    }
}

fn clicker() -> (Box<Clicker>, SyncSender<usize>, Arc<AtomicU32>) {
    let (tx, rx) = sync_channel(8);
    let made = Arc::new(AtomicU32::new(0));
    (Box::new(Clicker { rx, next: None, made: Arc::clone(&made) }), tx, made)
}

#[test]
fn an_instrument_is_heard_at_once_on_top_of_the_decks() {
    let mut b = Bench::new();
    let (live, keys, _) = clicker();
    b.shared.volume.store(0.5f32.to_bits(), Ordering::Relaxed);
    b.desk.set_rate(48_000);
    b.send([Cmd::Live(live)]);
    b.run(512);
    assert!(!b.desk.sounding());
    keys.send(7).unwrap();
    // The very next block has it, on its frame, at the app's volume.
    let mut out = [[0.0f32; 2]; 256];
    assert_eq!(watched(|| b.desk.fill(&mut out, 0)), 0);
    assert_eq!(out.iter().map(|f| f[0]).collect::<Vec<_>>(), (0..256).map(|i| if i == 7 { 0.5 } else { 0.0 }).collect::<Vec<_>>());
    // A deck that is being faded for a seek does not fade it, and it keeps the deck playing.
    b.send([Cmd::Load(Some(flat(1.0, 0.25)), 0.25, 1), Cmd::Play(2)]);
    b.run(1_000);
    b.send([Cmd::Pause(1_000.0, 3)]);
    b.run(1_000);
    keys.send(0).unwrap();
    assert_eq!(b.run(256)[0], 0.5);
    // The one before is handed back, not freed here.
    let (other, ..) = clicker();
    b.send([Cmd::Live(other)]);
    assert_eq!(watched(|| b.desk.fill(&mut out, 0)), 0);
    assert!(b.trash.try_iter().any(|o| matches!(o, Old::Live(_))));
}

#[test]
fn waking_the_player_plays_the_instrument() {
    let p = Player::silent();
    let (live, keys, made) = clicker();
    p.set_live(live);
    p.hold(true);
    for n in 1..4 {
        keys.send(3).unwrap();
        p.wake();
        until("a key to be heard", 1.0, || made.load(Ordering::Relaxed) == n);
    }
    assert!(p.delay().is_none(), "there is no device");
}

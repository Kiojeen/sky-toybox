use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use audio::Player;
use audio::bank::Pcm;
use audio::player::Live;

use super::limit::AHEAD;
use super::run::{Ask, Engine};
use super::*;
use crate::instrument::tests::kit;
use crate::sheet::{BEAT, Layer, Note};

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

/// A sound that is loud from its first frame and dies away in `secs`.
fn pluck(secs: f32) -> Pcm {
    let n = (secs * 48_000.0) as usize;
    Pcm::new(48_000, 1, (0..n).map(|i| (1.0 - i as f32 / n as f32).powi(2) * 0.25 * (i as f32 * 0.02).cos()).collect())
}

fn hum() -> Pcm {
    Pcm::new(48_000, 1, (0..48_000).map(|i| (i as f32 * 0.02).sin() * 0.2).collect())
}

struct Bench {
    engine: Engine,
    tx: SyncSender<Ask>,
    news: Arc<News>,
    keep: Vec<Arc<Score>>,
    block: usize,
}

impl Bench {
    fn new() -> Self {
        let (mut engine, tx, news) = Engine::new(0);
        engine.set_rate(48_000);
        Self { engine, tx, news, keep: Vec::new(), block: 256 }
    }

    fn ask(&self, a: Ask) {
        self.tx.try_send(a).ok().unwrap();
    }

    fn sheet(&mut self, s: &Sheet, by_hand: Option<usize>) {
        let score = Arc::new(Score::of(s, by_hand));
        self.keep.push(Arc::clone(&score));
        self.ask(Ask::Score(score));
    }

    fn play(&self, from: f64, lead: f64) {
        self.ask(Ask::Play { from, lead, on: false, serial: 1 });
    }

    /// What is heard, without the limiter's delay.
    fn run(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![[0.0f32; 2]; frames];
        for b in out.chunks_mut(self.block) {
            self.engine.add(b, 0);
        }
        out.iter().map(|f| f[0]).collect()
    }
}

/// Frames at which a sound starts after silence of some length.
fn onsets(x: &[f32], quiet: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut since = quiet;
    for (i, v) in x.iter().enumerate() {
        if v.abs() > 0.01 {
            if since >= quiet {
                out.push(i - AHEAD);
            }
            since = 0;
        } else {
            since += 1;
        }
    }
    out
}

fn steepest(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// 120 beats a minute: a beat is 24 000 frames.
fn sheet(notes: &[(u32, u8, u32)]) -> Sheet {
    let notes = notes.iter().map(|&(s, k, l)| Note::new(s, k, l)).collect();
    Sheet { layers: vec![Layer { notes, ..Layer::default() }], ..Sheet::default() }
}

#[test]
fn a_key_is_heard_in_the_block_that_follows_it() {
    let mut b = Bench::new();
    let k = kit(&[pluck(0.1)], false, false);
    b.ask(Ask::Kit(HANDS, Some(Arc::clone(&k))));
    assert!(b.run(512).iter().all(|v| *v == 0.0) && !b.engine.sounding());
    b.ask(Ask::Press { key: 0, loud: 100 });
    let out = b.run(48_000);
    assert_eq!(onsets(&out, 100), [0], "the limiter's 1.3 ms are all there is in between");
    assert!(!b.engine.sounding(), "and it is silent again");
    // Half as loud is quieter, and a key the pad does not have is nothing.
    b.ask(Ask::Press { key: 0, loud: 50 });
    b.ask(Ask::Press { key: 99, loud: 100 });
    let soft = b.run(48_000);
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!((0.25..0.5).contains(&(peak(&soft) / peak(&out))), "{} {}", peak(&soft), peak(&out));
}

#[test]
fn notes_fall_on_their_frames_however_the_blocks_are_cut() {
    let s = sheet(&[(0, 0, 10), (BEAT, 7, 10), (BEAT + BEAT / 3, 2, 10), (2 * BEAT, 4, 10), (2 * BEAT, 6, 10)]);
    let whole = |block: usize| {
        let mut b = Bench::new();
        b.block = block;
        b.ask(Ask::Kit(0, Some(kit(&[pluck(0.1)], false, false))));
        b.sheet(&s, None);
        b.play(0.0, 0.0);
        b.run(110_000)
    };
    let out = whole(256);
    assert_eq!(onsets(&out, 100), [0, 24_000, 32_000, 48_000]);
    for block in [1, 64, 333, 5_000] {
        assert!(whole(block) == out, "blocks of {block}");
    }
}

#[test]
fn it_counts_in_and_clicks() {
    let mut b = Bench::new();
    b.ask(Ask::Kit(0, Some(kit(&[pluck(0.1)], false, false))));
    b.sheet(&sheet(&[(0, 0, 10), (960, 0, 10)]), None);
    // From the second beat, with two beats before: the first beat's note is not heard.
    b.play(960.0, 1_920.0);
    let out = b.run(24_000 * 4);
    let hits = onsets(&out, 4_000);
    assert_eq!(hits.len(), 3, "{hits:?}");
    assert!(hits[0] < 60 && hits[1] - 24_000 < 60 && hits[2] == 48_000, "{hits:?}");
    // With the metronome on, every beat until the end.
    b.ask(Ask::Click(true));
    b.play(0.0, 0.0);
    let out = b.run(24_000 * 5);
    assert_eq!(onsets(&out, 4_000).len(), 4);
    assert!(!b.engine.sounding());
    assert_eq!(b.news.ended.load(Ordering::Relaxed), 1);
}

#[test]
fn a_region_goes_round() {
    let mut b = Bench::new();
    b.ask(Ask::Kit(0, Some(kit(&[pluck(0.05)], false, false))));
    b.sheet(&sheet(&[(0, 0, 10), (960, 0, 10), (1_920, 0, 10), (2_880, 0, 10)]), None);
    b.ask(Ask::Loop(Some((960.0, 2_400.0))));
    b.play(0.0, 0.0);
    let out = b.run(24_000 * 6);
    // Beats 1, 2, 3, and 1.5 beats later from the region's start again.
    assert_eq!(onsets(&out, 1_000), [0, 24_000, 48_000, 60_000, 84_000, 96_000, 120_000, 132_000]);
    // Started behind the region, it is left alone.
    b.play(2_880.0, 0.0);
    let out = b.run(48_000);
    assert_eq!(onsets(&out, 1_000).len(), 1);
    assert!(!b.engine.sounding());
}

#[test]
fn it_waits_at_the_gate() {
    let mut b = Bench::new();
    b.ask(Ask::Kit(0, Some(kit(&[pluck(0.05)], false, false))));
    b.sheet(&sheet(&[(0, 0, 10), (960, 0, 10), (1_920, 0, 10)]), None);
    b.ask(Ask::Gate(Some(960.0)));
    b.play(0.0, 0.0);
    assert_eq!(onsets(&b.run(100_000), 1_000), [0]);
    let m = b.news.clock.read();
    assert_eq!((m.pos, m.speed), (960.0, 0.0));
    b.ask(Ask::Gate(None));
    assert_eq!(onsets(&b.run(100_000), 1_000), [0, 24_000]);
}

#[test]
fn edits_while_playing_neither_lose_nor_double_a_note() {
    let s = sheet(&(0..40).map(|i| (i * 120, (i % 15) as u8, 60)).collect::<Vec<_>>());
    let mut b = Bench::new();
    b.block = 100;
    b.ask(Ask::Kit(0, Some(kit(&[pluck(0.02)], false, false))));
    b.sheet(&s, None);
    b.play(0.0, 0.0);
    let mut out = Vec::new();
    // A new score every block, each a little different so that it is another one.
    for n in 0..1_400 {
        out.extend(b.run(100));
        let mut s = s.clone();
        s.layers[0].volume = 1.0 - (n % 2) as f32 * 0.01;
        b.sheet(&s, None);
    }
    assert_eq!(onsets(&out, 500), (0..40).map(|i| i * 3_000).collect::<Vec<_>>());
}

#[test]
fn sustained_notes_last_as_long_as_written_and_others_ring() {
    let s = sheet(&[(0, 0, 480)]);
    let end = |k| {
        let mut b = Bench::new();
        b.ask(Ask::Kit(0, Some(k)));
        b.sheet(&s, None);
        b.play(0.0, 0.0);
        let out = b.run(96_000);
        assert!(steepest(&out) < 0.02, "{}", steepest(&out));
        out.iter().rposition(|v| v.abs() > 1e-4).unwrap() - AHEAD
    };
    // Half a beat and the release of 100 ms.
    let held = end(kit(&[hum()], true, true));
    assert!((16_000..=16_800).contains(&held), "{held}");
    let rings = end(kit(&[hum()], false, false));
    assert!(rings > 47_900, "{rings}");
}

#[test]
fn the_pedal_holds_and_keys_fade_when_struck_again() {
    let mut b = Bench::new();
    b.ask(Ask::Kit(HANDS, Some(kit(&[hum()], true, true))));
    b.ask(Ask::Pedal(true));
    b.ask(Ask::Press { key: 0, loud: 100 });
    b.run(1_000);
    b.ask(Ask::Release { key: 0 });
    b.run(100_000);
    assert!(b.engine.sounding());
    b.ask(Ask::Pedal(false));
    b.run(6_000);
    assert!(!b.engine.sounding());
    // Forty quick strikes of one key do not pile up: five of them at most are left.
    b.ask(Ask::Kit(HANDS, Some(kit(&[hum()], false, false))));
    let mut peak = 0.0f32;
    for _ in 0..40 {
        b.ask(Ask::Press { key: 0, loud: 100 });
        peak = b.run(2_400).iter().fold(peak, |m, v| m.max(v.abs()));
    }
    assert!(peak < 0.2 * 4.0, "{peak}");
}

#[test]
fn stopping_is_quick_and_soft() {
    let mut b = Bench::new();
    b.ask(Ask::Kit(0, Some(kit(&[hum()], false, false))));
    b.sheet(&sheet(&[(0, 0, 10), (100, 7, 10), (3_000, 3, 10)]), None);
    b.play(0.0, 0.0);
    b.run(20_000);
    b.ask(Ask::Stop { at: 500.0, serial: 2 });
    let out = b.run(6_000);
    assert!(steepest(&out) < 0.03 && out[3_200..].iter().all(|v| *v == 0.0));
    let m = b.news.clock.read();
    assert_eq!((m.serial, m.pos, m.speed), (2, 500.0, 0.0));
}

#[test]
fn the_callback_never_allocates_or_frees_and_never_clips() {
    let mut b = Bench::new();
    let kits: Vec<_> = (0..3).map(|i| kit(&[hum(), pluck(0.4)], i == 0, i == 0)).collect();
    for (i, k) in kits.iter().enumerate() {
        b.ask(Ask::Kit(i, Some(Arc::clone(k))));
        b.ask(Ask::Kit(HANDS, Some(Arc::clone(k))));
    }
    // Everything at once, all the time: more than there are voices.
    let notes: Vec<_> = (0..64).flat_map(|i| (0..15).map(move |k| (i * 60, k, 400))).collect();
    let mut s = sheet(&notes);
    s.layers.push(s.layers[0].clone());
    s.layers.push(s.layers[0].clone());
    b.sheet(&s, None);
    b.ask(Ask::Click(true));
    b.ask(Ask::Loop(Some((0.0, 3_000.0))));
    b.play(0.0, 0.0);
    let mut peak = 0.0f32;
    let mut out = [[0.0f32; 2]; 512];
    for round in 0..300 {
        out.fill([0.0; 2]);
        for key in 0..15 {
            b.ask(if round % 2 == 0 { Ask::Press { key, loud: 90 } } else { Ask::Release { key } });
        }
        if round % 50 == 0 {
            b.sheet(&Sheet { tonic: (round / 50) as u8, ..s.clone() }, None);
            b.ask(Ask::Kit(HANDS, Some(Arc::clone(&kits[round / 50 % 3]))));
        }
        WATCHED.set(Some(0));
        b.engine.add(&mut out, 0);
        let n = WATCHED.take().unwrap();
        assert_eq!(n, 0, "round {round}");
        peak = out.iter().fold(peak, |m, f| m.max(f[0].abs()).max(f[1].abs()));
    }
    assert!(peak > 0.5 && peak < 1.0, "{peak}");
}

#[test]
fn a_file_is_what_is_heard() {
    let s = sheet(&[(0, 0, 10), (960, 5, 10), (2_000, 0, 10)]);
    let k = kit(&[pluck(0.3)], false, false);
    let kits = HashMap::from([("Piano".to_owned(), Arc::clone(&k))]);
    let pcm = render(&s, &kits, None, &Default::default()).unwrap();
    assert_eq!((pcm.sample_rate, pcm.channels, pcm.frames()), (48_000, 2, 96_000));
    let mut b = Bench::new();
    b.ask(Ask::Kit(0, Some(k)));
    b.sheet(&s, None);
    b.play(0.0, 0.0);
    let heard = b.run(96_000 + AHEAD);
    assert!(pcm.samples.chunks(2).zip(&heard[AHEAD..]).all(|(a, h)| a[0] == *h));
    // A part starts at its first bar's beginning and lets the last note ring.
    let part = render(&s, &kits, Some((960, 2_400)), &Default::default()).unwrap();
    assert_eq!(onsets_of(&part), [0, 26_000]);
    assert!((40_000..=40_400).contains(&part.frames()), "{}", part.frames());
    assert!(render(&Sheet::default(), &kits, None, &Default::default()).is_err());
}

fn onsets_of(p: &Pcm) -> Vec<usize> {
    let x: Vec<f32> = std::iter::repeat_n(0.0, AHEAD).chain(p.samples.chunks(2).map(|f| f[0])).collect();
    onsets(&x, 1_000)
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(4), "waited for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_band_keeps_time() {
    let player = Player::silent();
    let mut band = Band::new(&player);
    let k = kit(&[pluck(0.05)], false, false);
    band.set_kit(0, Some(&k));
    band.set_kit(HANDS, Some(&k));
    band.set_sheet(&Sheet { bpm: 240.0, ..sheet(&[(0, 0, 10), (960, 0, 10)]) }, None);
    assert!(!band.is_playing());
    band.play(0.0, 960.0, false);
    assert!(band.is_playing() && band.position() <= -900.0, "at once: {}", band.position());
    until("the count-in to end", || band.position() > 0.0);
    let (t, at) = (Instant::now(), band.position());
    std::thread::sleep(Duration::from_millis(300));
    let want = at + t.elapsed().as_secs_f64() * 4.0 * 960.0;
    assert!((band.position() - want).abs() < 150.0, "{} {want}", band.position());
    until("the end", || !band.is_playing());
    assert_eq!(band.position(), 3_840.0);
    band.seek(960.0);
    assert!((band.position(), band.is_playing()) == (960.0, false));
    // Keys from another thread.
    let hands = band.hands().clone();
    player.take_peaks();
    std::thread::spawn(move || hands.press(3, 100)).join().unwrap();
    until("the key to be heard", || player.take_peaks()[0] > 0.1);
    // Instruments and sheets that are no longer used are let go, but not by the engine.
    let other = kit(&[pluck(0.05)], false, false);
    band.set_kit(0, Some(&other));
    band.set_kit(HANDS, Some(&other));
    let gone = Arc::downgrade(&k);
    drop(k);
    until("the first instrument to be free", || {
        band.hush();
        band.set_kit(1, Some(&other));
        band.set_kit(1, None);
        gone.strong_count() == 0
    });
}

/// Every instrument of the install: each key at its pitch, without delay, at a sensible level.
#[test]
fn the_games_instruments_sound_right() {
    use crate::instrument::tests::{heard_pitch, installed};
    let Some(all) = installed("the_games_instruments_sound_right") else { return };
    for i in &all.list {
        let kit = all.load(&i.id, &Default::default()).unwrap();
        let mut line = format!("{:16} {:5.1} MB", i.id, kit.bytes() as f64 / 1e6);
        let (mut quiet, mut loud, mut late) = (f32::MAX, 0.0f32, 0usize);
        for tonic in [0usize, 5, 11] {
            for key in [0, i.pad.keys() / 2, i.pad.keys() - 1] {
                let mut b = Bench::new();
                b.ask(Ask::Kit(HANDS, Some(Arc::clone(&kit))));
                b.ask(Ask::Tonic(tonic));
                b.ask(Ask::Press { key: key as u8, loud: 100 });
                let out = b.run(36_000);
                let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                (quiet, loud) = (quiet.min(peak), loud.max(peak));
                assert!(peak > 0.02 && peak < 1.0, "{} key {key}: {peak}", i.id);
                assert!(i.looks.is_empty() || steepest(&out) < peak, "{} clicks", i.id);
                late = late.max(out.iter().position(|v| v.abs() > peak * 0.1).unwrap() - AHEAD);
                if let Some(note) = i.note(key, tonic).filter(|_| !i.looks.is_empty()) {
                    let from = late + 6_000;
                    let heard = heard_pitch(&out[from..from + 9_000], 48_000.0, note as f32);
                    assert!((heard - note as f32).abs() < 0.45, "{} key {key} in {tonic}: {heard:.2} instead of {note}", i.id);
                    if tonic == 0 {
                        line += &format!("  {note} {:+.2}", heard - note as f32);
                    }
                }
            }
        }
        println!("{line}  peaks {quiet:.2} to {loud:.2}, at most {:.0} ms until a tenth of it", late as f32 / 48.0);
    }
}

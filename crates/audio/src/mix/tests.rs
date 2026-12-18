//! The promises the film timeline and the encoder build on.

use std::f64::consts::TAU;

use super::limiter::CEILING;
use super::*;
use crate::dsp::FxSettings;
use crate::dsp::settings::{Delay, Speed, Tremolo, builtin_presets};
use data::game::Progress;

fn tone(rate: u32, channels: u16, secs: f64, hz: f64, amp: f64) -> Arc<Pcm> {
    let n = (secs * f64::from(rate)) as usize;
    let s = (0..n).flat_map(|i| std::iter::repeat_n(((TAU * hz * i as f64 / f64::from(rate)).sin() * amp) as f32, usize::from(channels)));
    Arc::new(Pcm::new(rate, channels, s.collect()))
}

fn whole(mix: &Mix, from: i64, n: usize) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; n];
    mix.render(from, &mut out);
    out
}

/// Repeatable numbers below `n`.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

fn busy_mix() -> Mix {
    Mix::new([
        Clip { gain: 0.9, fade_in: 0.1, fade_out: 0.2, ..Clip::new(tone(44_100, 2, 1.5, 220.0, 0.8), 0.0) },
        Clip { secs: 2.0, looping: true, loop_points: Some((1000, 9000)), ..Clip::new(tone(32_000, 1, 0.4, 440.0, 0.9), 0.31) },
        Clip { trim: 0.123, secs: 0.8, gain: 1.6, ..Clip::new(tone(48_000, 2, 1.0, 90.0, 0.9), 0.777) },
        Clip { secs: 1.2, looping: true, ..Clip::new(tone(96_000, 6, 0.2, 1000.0, 0.4), 1.1) },
    ])
}

#[test]
fn any_cut_into_blocks_gives_the_same_samples() {
    let mix = busy_mix();
    let n = (mix.secs() * 48_000.0) as usize + 5000;
    let all = whole(&mix, -2000, n);
    assert!(all.iter().any(|f| f[0].abs() > 0.8), "loud enough to reach the limiter");
    for block in [1usize, 7, 64, 511, 512, 513, 4096] {
        let mut r = Reader::new();
        let mut out = vec![[0.0; 2]; n];
        for (i, b) in out.chunks_mut(block).enumerate() {
            r.read(&mix, -2000 + (i * block) as i64, b);
        }
        assert!(out == all, "blocks of {block}");
    }
    // Jumping about, with one reader that keeps its context and fresh ones.
    let mut dice = Dice(5);
    let mut r = Reader::new();
    for k in 0..300 {
        let at = dice.roll(n as u64 - 1300) as usize;
        let len = dice.roll(1300) as usize;
        let mut out = vec![[9.0; 2]; len];
        if k % 2 == 0 { r.read(&mix, at as i64 - 2000, &mut out) } else { mix.render(at as i64 - 2000, &mut out) }
        assert!(out == all[at..at + len], "{len} frames from {at}");
    }
}

#[test]
fn clips_start_on_their_frame() {
    let mut s = vec![0.0f32; 400];
    s[0] = 0.5;
    s[399] = -0.25;
    let click = Arc::new(Pcm::new(48_000, 1, s));
    for start in [0.0, 0.5, 1.0 / 3.0, 2.000_01] {
        let at = (start * 48_000.0f64).round() as i64;
        let out = whole(&Mix::new([Clip::new(Arc::clone(&click), start)]), at - 10, 500);
        for (i, f) in out.iter().enumerate() {
            let want = match i {
                10 => 0.5,
                409 => -0.25,
                _ => 0.0,
            };
            assert_eq!(*f, [want; 2], "start {start}, frame {i}");
        }
    }
    // A resampled click peaks on the same frame, and trimming moves it by exact source frames.
    let mut s = vec![0.0f32; 44_100];
    s[22_050] = 0.5;
    let late = Arc::new(Pcm::new(44_100, 1, s));
    let top = |c: Clip| {
        let out = whole(&Mix::new([c]), 0, 60_000);
        out.iter().enumerate().max_by(|a, b| a.1[0].total_cmp(&b.1[0])).unwrap().0
    };
    assert_eq!(top(Clip::new(Arc::clone(&late), 0.0)), 24_000);
    assert_eq!(top(Clip { trim: 0.25, ..Clip::new(Arc::clone(&late), 0.1) }), 24_000 - 12_000 + 4_800);
    // Nothing before the start or after the end, even though the filter reads ahead.
    let mix = Mix::new([Clip { trim: 0.5, secs: 0.1, ..Clip::new(late, 0.2) }]);
    let out = whole(&mix, 0, 20_000);
    assert!(out[..9_600].iter().chain(&out[14_400..]).all(|f| *f == [0.0; 2]));
    assert!(out[9_600][0] > 0.4);
}

#[test]
fn fades_are_equal_power_and_exact() {
    let flat = Arc::new(Pcm::new(48_000, 1, vec![0.5; 48_000]));
    let mix = Mix::new([Clip { gain: 1.2, fade_in: 0.25, fade_out: 0.5, ..Clip::new(flat, 0.0) }]);
    let out = whole(&mix, 0, 48_000);
    assert_eq!(out[0][0], 0.0);
    for (i, want) in [(6_000, 0.6 * 0.5f64.sqrt()), (12_000, 0.6), (20_000, 0.6), (36_000, 0.6 * 0.5f64.sqrt())] {
        assert!((f64::from(out[i][0]) - want).abs() < 1e-6, "{i}: {} {want}", out[i][0]);
    }
    assert!(out[47_999][0] < 1e-4);
}

/// Largest difference from a pure tone, relative to its level, in dB.
fn error_db(out: &[[f32; 2]], first: usize, hz: f64, amp: f64) -> f64 {
    let worst = out.iter().enumerate().map(|(i, f)| (f64::from(f[0]) - (TAU * hz * (first + i) as f64 / 48_000.0).sin() * amp).abs()).fold(0.0, f64::max);
    20.0 * (worst / amp).max(1e-12).log10()
}

#[test]
fn resampling_keeps_a_sine_clean() {
    for (rate, hz) in [(44_100, 1000.0), (44_100, 15_000.0), (32_000, 5000.0), (22_050, 3000.0), (8_000, 440.0), (96_000, 1000.0), (96_000, 15_000.0), (11_025, 997.0), (47_999, 1000.0), (192_000, 10_000.0)] {
        let mix = Mix::new([Clip::new(tone(rate, 1, 1.0, hz, 0.5), 0.0)]);
        // The ends hold the filter's run-in.
        let db = error_db(&whole(&mix, 4_000, 38_000), 4_000, hz, 0.5);
        assert!(db < -80.0, "{rate} Hz sound, {hz} Hz tone: {db:.1} dB");
    }
    // What 48 kHz cannot hold is taken out instead of folding back.
    let mix = Mix::new([Clip::new(tone(96_000, 1, 0.5, 30_000.0, 0.5), 0.0)]);
    let left = whole(&mix, 4_000, 16_000).iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
    assert!(left < 0.5e-4, "{left}");
}

#[test]
fn loops_have_no_seam() {
    // 100 periods of 441 Hz are 10,000 frames at 44.1 kHz; the way in is 2,500 frames.
    let sound = tone(44_100, 1, 12_500.0 / 44_100.0 + 1e-9, 441.0, 0.5);
    assert_eq!(sound.frames(), 12_500);
    let mix = Mix::new([Clip { secs: 3.0, looping: true, loop_points: Some((2_500, 12_500)), ..Clip::new(sound, 0.0) }]);
    let db = error_db(&whole(&mix, 4_000, 138_000), 4_000, 441.0, 0.5);
    assert!(db < -80.0, "{db:.1} dB over ten rounds");
    // At 48 kHz the rounds are bit for bit the source.
    let steps = Arc::new(Pcm::new(48_000, 1, (0..100).map(|i| i as f32 * 0.005).collect()));
    let out = whole(&Mix::new([Clip { secs: 0.01, trim: 50.0 / 48_000.0, looping: true, ..Clip::new(steps, 0.0) }]), 0, 480);
    for (i, f) in out.iter().enumerate() {
        assert_eq!(f[0], ((i + 50) % 100) as f32 * 0.005);
    }
}

#[test]
fn the_limiter_only_touches_loud_parts() {
    let quiet = || Clip { gain: 0.5, ..Clip::new(tone(48_000, 2, 2.0, 300.0, 1.0), 0.0) };
    let loud = Clip { gain: 4.0, ..Clip::new(tone(48_000, 2, 0.2, 100.0, 1.0), 1.0) };
    let plain = whole(&Mix::new([quiet()]), 0, 96_000);
    for (i, f) in plain.iter().enumerate() {
        assert_eq!(f[0], (TAU * 300.0 * i as f64 / 48_000.0).sin() as f32 * 0.5);
    }
    let both = whole(&Mix::new([quiet(), loud]), 0, 96_000);
    let top = both.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
    assert!(top <= CEILING && top > 0.9, "{top}");
    // Untouched further than 40 ms and a cell away.
    let far = 48_000 - 2_000;
    assert!(both[..far] == plain[..far] && both[57_600 + 2_000..] == plain[57_600 + 2_000..]);
    // Any number of clips at any level stays inside.
    let wall = Mix::new((0..40).map(|i| Clip { gain: 3.0, ..Clip::new(tone(44_100, 2, 0.5, 80.0 + 37.0 * f64::from(i), 1.0), f64::from(i) * 0.01) }));
    let top = whole(&wall, 0, 48_000).iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(top <= CEILING, "{top:.9} over {CEILING:.9}");
}

#[test]
fn channels_fold_down_and_odd_clips_do_no_harm() {
    let mut s = vec![0.0f32; 6 * 480];
    s.iter_mut().skip(2).step_by(6).for_each(|v| *v = 0.5);
    let centre = Arc::new(Pcm::new(48_000, 6, s));
    let out = whole(&Mix::new([Clip::new(centre, 0.0)]), 0, 480);
    assert!(out.iter().all(|f| (f[0] - 0.5 * 0.5f32.sqrt()).abs() < 1e-6 && f[0] == f[1]));

    let p = tone(44_100, 2, 0.1, 100.0, 0.5);
    let odd = [
        Clip { secs: 0.0, ..Clip::new(Arc::clone(&p), 0.0) },
        Clip { secs: f64::NAN, ..Clip::new(Arc::clone(&p), 0.0) },
        Clip { gain: f32::NAN, ..Clip::new(Arc::clone(&p), 0.0) },
        Clip { gain: -1.0, ..Clip::new(Arc::clone(&p), 0.0) },
        Clip::new(Arc::new(Pcm::default()), 0.0),
        Clip::new(Arc::new(Pcm::new(u32::MAX, 1, vec![0.5; 10])), 0.0),
    ];
    assert!(Mix::new(odd).is_empty());
    let survivors = [
        Clip { start: f64::INFINITY, trim: 1e30, ..Clip::new(Arc::clone(&p), 0.0) },
        Clip { looping: true, loop_points: Some((9, 9)), secs: 0.5, ..Clip::new(Arc::clone(&p), 0.0) },
        Clip { looping: true, loop_points: Some((1, u32::MAX)), fade_in: -3.0, fade_out: 90.0, trim: -1.0, ..Clip::new(Arc::clone(&p), -0.05) },
        Clip { secs: 1e30, ..Clip::new(Arc::new(Pcm::new(384_000, 1, vec![0.1; 4000])), 0.0) },
    ];
    assert!(whole(&Mix::new(survivors), -5_000, 40_000).iter().all(|f| f[0].is_finite()));
    assert_eq!(Mix::new([Clip::new(p, 1.0)]).render_secs(1.0, 1.05).len(), 4_800);
    assert_eq!(Mix::default().render_secs(0.0, 0.01), vec![0.0; 960]);
}

#[test]
fn effects_ring_out_once_and_go_round_in_a_loop() {
    let p = Progress::default();
    let pcm = tone(48_000, 1, 0.5, 440.0, 0.5);
    let mut fx = FxSettings::default();
    let same = processed(&pcm, Some((1, 5)), &fx, true, &p).unwrap();
    assert!(Arc::ptr_eq(&same.pcm, &pcm) && same.loop_points == Some((1, 5)));

    fx.delay = Delay { on: true, time_ms: 200.0, feedback: 0.5, mix: 0.5, ..Delay::default() };
    let once = processed(&pcm, None, &fx, false, &p).unwrap();
    assert!(once.pcm.duration_secs() > 1.0 && once.loop_points.is_none());

    // Once settled, a round of a whole number of periods is the same tone, only louder or
    // softer, so nothing may stick out at the seam.
    let round = processed(&pcm, None, &fx, true, &p).unwrap();
    let (a, b) = round.loop_points.unwrap();
    assert_eq!(b - a, 24_000);
    let mix = Mix::new([Clip { secs: 12.0, looping: true, loop_points: Some((a, b)), ..Clip::new(Arc::clone(&round.pcm), 0.0) }]);
    let jump = |from: usize, to: usize| whole(&mix, from as i64, to - from).windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0f32, f32::max);
    let (inside, seam) = (jump(a as usize + 2_000, a as usize + 20_000), jump(b as usize - 1_000, b as usize + 1_000));
    assert!(seam <= inside * 1.05, "{seam} against {inside}");

    // A tremolo out of step with the loop leans over instead of clicking.
    let fx = FxSettings { tremolo: Tremolo { on: true, rate_hz: 3.3, depth: 1.0, square: false }, ..FxSettings::default() };
    let r = processed(&pcm, None, &fx, true, &p).unwrap();
    let (a, b) = r.loop_points.unwrap();
    let mix = Mix::new([Clip { secs: 3.0, looping: true, loop_points: r.loop_points, ..Clip::new(r.pcm, 0.0) }]);
    let x = whole(&mix, i64::from(a), (b - a) as usize * 2);
    assert!(x.windows(2).all(|w| (w[1][0] - w[0][0]).abs() < 0.04));

    p.request_cancel();
    assert!(processed(&pcm, None, &fx, true, &p).is_err() && processed(&pcm, None, &fx, false, &p).is_err());
}

#[test]
fn every_preset_loops_at_whole_frames() {
    let pcm = tone(22_050, 2, 0.3, 441.0, 0.4);
    for preset in builtin_presets() {
        let r = processed(&pcm, Some((441, 6_000)), &preset.settings, true, &Progress::default()).unwrap();
        let (a, b) = r.loop_points.unwrap();
        assert!(a < b && b as usize <= r.pcm.frames(), "{}", preset.name);
        assert!(r.pcm.samples.iter().all(|v| v.is_finite()), "{}", preset.name);
    }
}

#[test]
fn a_region_lands_where_the_effects_put_it() {
    let pcm = tone(48_000, 1, 2.0, 100.0, 0.5);
    let mut fx = FxSettings::default();
    assert_eq!(span_after(&pcm, 24_000, 72_000, &fx), (0.5, 1.0));
    fx.speed = Speed { on: true, rate: 0.5, reverse: false };
    assert_eq!(span_after(&pcm, 24_000, 72_000, &fx), (1.0, 2.0));
    fx.speed = Speed { on: true, rate: 2.0, reverse: true };
    assert_eq!(span_after(&pcm, 0, 24_000, &fx), (0.75, 0.25));
    assert_eq!(span_after(&pcm, 500_000, 3, &fx).1, 0.0);
}

#[test]
fn a_dip_turns_a_clip_down_and_back_up() {
    let flat = Arc::new(Pcm::new(48_000, 1, vec![0.5; 48_000 * 6]));
    let dip = Dip { from: 2.0, to: 3.0, gain: 0.25, attack: 0.5, release: 1.0 };
    assert_eq!((dip.at(1.0), dip.at(2.0), dip.at(2.5), dip.at(3.0)), (1.0, 0.25, 0.25, 0.25));
    assert!(dip.at(1.75) < 1.0 && dip.at(1.75) > 0.25, "easing in");
    assert!(dip.at(3.5) > 0.25 && dip.at(3.5) < 1.0, "easing out");
    assert_eq!(dip.at(4.5), 1.0);
    let mix = Mix::new([Clip { dips: vec![dip], ..Clip::new(flat.clone(), 0.0) }]);
    let level = |t: f64| whole(&mix, (t * 48_000.0) as i64, 1)[0][0];
    assert!((level(0.5) - 0.5).abs() < 1e-4);
    assert!((level(2.5) - 0.125).abs() < 1e-4);
    assert!((level(5.5) - 0.5).abs() < 1e-4);
    // Sounds that are not dipped keep their loudness beside it.
    let both = Mix::new([Clip { dips: vec![dip], ..Clip::new(flat.clone(), 0.0) }, Clip::new(flat, 0.0)]);
    assert!((whole(&both, 120_000, 1)[0][0] - 0.625).abs() < 1e-3);
}

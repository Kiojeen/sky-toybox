//! Each effect on test tones: does what it says, stays finite and bounded.
#![allow(clippy::field_reassign_with_default)]

use std::f32::consts::PI;
use std::sync::Arc;

use crate::bank::Pcm;

use super::analysis::dominant_frequency;
use super::chain::Chain;
use super::engine::{Engine, render_offline};
use super::settings::*;

const SR: f32 = 48000.0;

fn sine(freq: f32, secs: f32, amp: f32) -> Vec<[f32; 2]> {
    (0..(SR * secs) as usize).map(|i| [(2.0 * PI * freq * i as f32 / SR).sin() * amp; 2]).collect()
}

fn rms(x: &[[f32; 2]]) -> f32 {
    (x.iter().map(|f| f[0] * f[0]).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Runs a chain with `f` applied to default settings; skips the first 0.1 s (settling).
fn run(input: &[[f32; 2]], f: impl Fn(&mut FxSettings)) -> Vec<[f32; 2]> {
    let mut s = FxSettings::default();
    f(&mut s);
    let mut c = Chain::new(SR);
    c.set(&s);
    let mut buf = input.to_vec();
    for block in buf.chunks_mut(512) {
        c.process(block);
    }
    assert!(buf.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
    buf[(SR * 0.1) as usize..].to_vec()
}

fn left(x: &[[f32; 2]]) -> Vec<f32> {
    x.iter().map(|f| f[0]).collect()
}

#[test]
fn low_pass_cuts_highs_high_pass_cuts_lows() {
    let lp = |s: &mut FxSettings| s.filter = Filter { on: true, kind: FilterKind::LowPass, cutoff: 1000.0, resonance: 0.707, steep: true };
    assert!(rms(&run(&sine(200.0, 0.5, 0.5), lp)) > 0.33);
    assert!(rms(&run(&sine(8000.0, 0.5, 0.5), lp)) < 0.01);
    let hp = |s: &mut FxSettings| s.filter = Filter { on: true, kind: FilterKind::HighPass, cutoff: 1000.0, resonance: 0.707, steep: false };
    assert!(rms(&run(&sine(100.0, 0.5, 0.5), hp)) < 0.01);
    assert!(rms(&run(&sine(8000.0, 0.5, 0.5), hp)) > 0.33);
    let bp = |s: &mut FxSettings| s.filter = Filter { on: true, kind: FilterKind::BandPass, cutoff: 1000.0, resonance: 2.0, steep: false };
    let mid = rms(&run(&sine(1000.0, 0.5, 0.5), bp));
    assert!(mid > 0.3 && mid > 10.0 * rms(&run(&sine(100.0, 0.5, 0.5), bp)));
    // Resonance boosts the cutoff frequency.
    let res = |q: f32| move |s: &mut FxSettings| s.filter = Filter { on: true, kind: FilterKind::LowPass, cutoff: 1000.0, resonance: q, steep: false };
    assert!(rms(&run(&sine(1000.0, 0.5, 0.2), res(8.0))) > 4.0 * rms(&run(&sine(1000.0, 0.5, 0.2), res(0.707))));
}

#[test]
fn eq_bands_boost_and_cut() {
    let tone = sine(1500.0, 0.5, 0.25);
    let base = rms(&tone[(SR * 0.1) as usize..]);
    let boosted = rms(&run(&tone, |s| {
        s.eq.on = true;
        s.eq.mids[1] = Band { freq: 1500.0, gain_db: 12.0, q: 1.0 };
    }));
    assert!((boosted / base - 3.98).abs() < 0.3, "{}", boosted / base);
    let low = sine(50.0, 0.5, 0.25);
    let cut = rms(&run(&low, |s| {
        s.eq.on = true;
        s.eq.low = Band { freq: 200.0, gain_db: -12.0, q: 0.707 };
    }));
    assert!(cut < 0.35 * rms(&low));
}

#[test]
fn pitch_shift_moves_a_sine_but_not_its_length() {
    let tone = sine(440.0, 1.0, 0.5);
    for (semis, want) in [(12.0, 880.0), (-12.0, 220.0), (7.0, 440.0 * 1.4983)] {
        let out = run(&tone, |s| s.pitch = Pitch { on: true, semitones: semis, grain_ms: 60.0, mix: 1.0 });
        assert_eq!(out.len(), tone.len() - (SR * 0.1) as usize);
        let f = dominant_frequency(&left(&out), SR);
        assert!((f / want - 1.0).abs() < 0.03, "{semis} semitones: {f} Hz, want {want}");
    }
}

#[test]
fn speed_resamples_and_reverse_flips() {
    let pcm = Arc::new(Pcm::new(32000, 1, (0..32000).map(|i| (2.0 * PI * 500.0 * i as f32 / 32000.0).sin() * 0.5).collect()));
    let mut s = FxSettings::default();
    s.speed = Speed { on: true, rate: 2.0, reverse: false };
    let fast = render_offline(&pcm, &s, None, false);
    assert!((fast.frames() as i64 - 16000).abs() <= 2, "{}", fast.frames());
    let f = dominant_frequency(&fast.channel(0), 32000.0);
    assert!((f - 1000.0).abs() < 10.0, "{f}");
    // Reverse plays a ramp backwards.
    let ramp = Arc::new(Pcm::new(8000, 1, (0..800).map(|i| i as f32 / 800.0).collect()));
    s.speed = Speed { on: true, rate: 1.0, reverse: true };
    let back = render_offline(&ramp, &s, None, false);
    let l = back.channel(0);
    assert!(l.len() >= 798 && l[0] > 0.99 && l[l.len() - 1] < 0.01, "{} {} {}", l.len(), l[0], l[l.len() - 1]);
    // Clean settings reproduce the source.
    let same = render_offline(&ramp, &FxSettings::default(), None, true);
    assert_eq!(same.frames(), 800);
    assert!(same.channel(0).iter().zip(&ramp.samples).all(|(a, b)| (a - b).abs() < 1e-5));
}

#[test]
fn echo_repeats_an_impulse_at_the_delay_time() {
    let mut x = vec![[0.0f32; 2]; SR as usize];
    x[0] = [1.0, 1.0];
    let mut s = FxSettings::default();
    s.delay = Delay { on: true, time_ms: 250.0, feedback: 0.5, mix: 1.0, ping_pong: false, damp_hz: 20000.0 };
    let mut c = Chain::new(SR);
    c.set(&s);
    c.process(&mut x);
    let at = (SR * 0.25) as usize;
    let near = |i: usize| x[i - 3..i + 3].iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
    assert!(near(at) > 0.8, "{}", near(at));
    assert!((near(2 * at) / near(at) - 0.5).abs() < 0.1);
    assert!(x[at / 2][0].abs() < 1e-3);
}

#[test]
fn reverb_rings_and_decays() {
    let mut s = FxSettings::default();
    s.reverb = Reverb { on: true, room: 0.8, damping: 0.3, width: 1.0, mix: 0.5, predelay_ms: 10.0 };
    let mut x = vec![[0.0f32; 2]; (SR * 3.0) as usize];
    x[0] = [1.0, 1.0];
    let mut c = Chain::new(SR);
    c.set(&s);
    c.process(&mut x);
    let window = |t: f32| rms(&x[(SR * t) as usize..(SR * (t + 0.1)) as usize]);
    assert!(window(0.2) > 1e-3, "tail {}", window(0.2));
    assert!(window(2.5) < window(0.2) / 10.0);
    // Stereo: the two channels differ.
    assert!(x[(SR * 0.3) as usize..].iter().take(1000).any(|f| (f[0] - f[1]).abs() > 1e-4));
    // Offline rendering keeps the tail.
    let pcm = Arc::new(Pcm::new(48000, 1, vec![0.5; 4800]));
    let out = render_offline(&pcm, &s, None, true);
    assert!(out.frames() > 4800 + 4800, "{}", out.frames());
    let cut = render_offline(&pcm, &s, None, false);
    assert_eq!(cut.frames(), 4800);
}

#[test]
fn distortion_adds_harmonics_crusher_quantises() {
    let tone = sine(300.0, 0.5, 0.8);
    let out = run(&tone, |s| s.distortion = Distortion { on: true, mode: DistMode::Hard, drive_db: 20.0, tone: 20000.0, mix: 1.0 });
    assert!(out.iter().all(|f| f[0].abs() <= 1.01));
    let n = 8192;
    let spec_in = super::analysis::magnitude_spectrum(&left(&tone)[..n], &super::analysis::hann(n));
    let spec_out = super::analysis::magnitude_spectrum(&left(&out)[..n], &super::analysis::hann(n));
    let bin = |f: f32| (f / SR * n as f32).round() as usize;
    let third = |s: &[f32]| s[bin(900.0) - 2..bin(900.0) + 3].iter().fold(0.0f32, |a, &b| a.max(b));
    assert!(third(&spec_out) > 20.0 * third(&spec_in).max(1e-6));
    for mode in DistMode::ALL {
        let o = run(&tone, |s| s.distortion = Distortion { on: true, mode, drive_db: 30.0, tone: 8000.0, mix: 1.0 });
        assert!(o.iter().all(|f| f[0].abs() <= 1.5), "{mode:?}");
    }
    let crushed = run(&tone, |s| s.crusher = Crusher { on: true, bits: 3.0, downsample: 1.0, mix: 1.0 });
    let mut levels: Vec<i32> = crushed.iter().map(|f| (f[0] * 1000.0).round() as i32).collect();
    levels.sort_unstable();
    levels.dedup();
    assert!(levels.len() <= 9, "{} levels", levels.len());
}

#[test]
fn chorus_tremolo_stereo_and_level() {
    let tone = sine(440.0, 1.0, 0.5);
    let ch = run(&tone, |s| s.chorus = Chorus { on: true, ..Chorus::default() });
    assert!(ch.iter().all(|f| f[0].abs() < 1.5));
    assert!(ch.iter().zip(&tone[(SR * 0.1) as usize..]).any(|(a, b)| (a[0] - b[0]).abs() > 0.05));
    let fl = run(&tone, |s| s.chorus = Chorus { on: true, flanger: true, feedback: 0.8, delay_ms: 2.0, ..Chorus::default() });
    assert!(fl.iter().all(|f| f[0].abs() < 4.0));

    // Tremolo at 2 Hz: loud and quiet 1/16 s windows alternate.
    let tr = run(&tone, |s| s.tremolo = Tremolo { on: true, rate_hz: 2.0, depth: 1.0, square: false });
    let w = (SR / 16.0) as usize;
    let levels: Vec<f32> = tr.chunks(w).map(rms).collect();
    let (lo, hi) = levels.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
    assert!(hi > 3.0 * lo, "{lo} {hi}");

    let wide: Vec<[f32; 2]> = (0..4800).map(|i| [((i as f32) * 0.05).sin() * 0.5, ((i as f32) * 0.07).sin() * 0.5]).collect();
    let mono = run(&[wide.clone(), wide.clone()].concat(), |s| s.stereo = Stereo { on: true, width: 0.0, pan: 0.0 });
    assert!(mono.iter().all(|f| (f[0] - f[1]).abs() < 1e-6));
    let right = run(&[wide.clone(), wide.clone()].concat(), |s| s.stereo = Stereo { on: true, width: 1.0, pan: 1.0 });
    assert!(right.iter().all(|f| f[0].abs() < 1e-6));

    // Normalise to -1 dBFS and fade in from silence.
    let quiet = Arc::new(Pcm::new(48000, 1, (0..48000).map(|i| (i as f32 * 0.03).sin() * 0.1).collect()));
    let mut s = FxSettings::default();
    s.level = Level { on: true, normalize: true, fade_in_s: 0.5, fade_out_s: 0.0, gain_db: 0.0 };
    let out = render_offline(&quiet, &s, None, false);
    assert!((out.peak() - 0.891).abs() < 0.01, "{}", out.peak());
    assert!(out.samples[..200].iter().all(|v| v.abs() < 0.01));
}

#[test]
fn presets_stay_finite_and_bounded() {
    let pcm = Arc::new(Pcm::new(32000, 2, (0..64000).map(|i| ((i / 2) as f32 * 0.07).sin() * 0.7).collect()));
    for p in builtin_presets() {
        let out = render_offline(&pcm, &p.settings, Some((1000, 20000)), true);
        assert!(out.frames() > 1000, "{}", p.name);
        assert!(out.samples.iter().all(|v| v.is_finite()), "{}", p.name);
        assert!(out.peak() < 4.0, "{}: peak {}", p.name, out.peak());
    }
}

#[test]
fn engine_loops_seeks_and_bypasses() {
    let pcm = Arc::new(Pcm::new(48000, 1, (0..4800).map(|i| i as f32 / 4800.0).collect()));
    let mut e = Engine::new(48000.0);
    e.set_source(Some(Arc::clone(&pcm)), 1.0);
    e.set_loop(Some((1000.0, 2000.0)));
    e.seek(1500.0);
    e.play();
    let mut out = vec![[0.0f32; 2]; 3000];
    assert_eq!(e.render(&mut out), None);
    assert!(e.is_playing());
    let pos = e.position();
    assert!((1000.0..2000.0).contains(&pos), "{pos}");
    // Bypass ignores the effects (here: a heavy low-pass) entirely.
    let mut s = FxSettings::default();
    s.filter = Filter { on: true, kind: FilterKind::LowPass, cutoff: 50.0, resonance: 0.7, steep: true };
    e.set_settings(&s);
    e.set_loop(None);
    e.seek(0.0);
    e.set_bypass(true);
    let mut out = vec![[0.0f32; 2]; 100];
    e.render(&mut out);
    assert!((out[50][0] - 50.0 / 4800.0).abs() < 1e-5);
    // Plays to the end, then stops and restarts from the top.
    let mut long = vec![[0.0f32; 2]; 10_000];
    let ended = e.render(&mut long);
    assert_eq!(ended, Some(4700));
    assert!(!e.is_playing());
    e.play();
    e.render(&mut out);
    assert!(out[0][0] < 0.01);
}

/// Real game sounds (FADPCM from several banks) through every preset and back
/// through a WAV file. Skipped when no Sky install is found.
#[test]
fn real_sounds_through_presets_and_wav() {
    use crate::bank::wav::{self, WavFormat};
    use crate::bank::{AudioIndex, Codec};
    use sky_data::game::Progress;
    let Some(root) = sky_data::testing::sky_root("real_sounds_through_presets_and_wav") else { return };
    let index = AudioIndex::build(&sky_data::game::install::assets_dir(&root), &Progress::default()).expect("index");
    let mut banks = 0;
    for bank in ["SFX_Instrument", "SFX_Common", "SFX_Prairie", "SFX_Rain", "Music_Sheets"] {
        let Some(i) = (0..index.sounds.len()).find(|&i| {
            let s = &index.sounds[i];
            index.groups[s.group].name == bank && s.codec == Codec::Fadpcm && s.playable() && (0.3..4.0).contains(&s.info.duration_secs())
        }) else {
            continue;
        };
        let pcm = Arc::new(index.decode(i).expect("decodes"));
        assert!(pcm.frames() > 0 && pcm.peak() > 0.001, "{bank}: silent");
        for preset in builtin_presets() {
            let out = render_offline(&pcm, &preset.settings, None, true);
            assert!(out.samples.iter().all(|v| v.is_finite() && v.abs() <= 4.0), "{bank} {}: out of range", preset.name);
            if preset.name == "Clean" {
                assert_eq!(out.frames(), pcm.frames());
            }
        }
        for fmt in [WavFormat::Pcm16, WavFormat::Float32] {
            let lp = Some((0, pcm.frames() as u32 / 2));
            let (back, back_lp) = wav::from_bytes(&wav::to_bytes(&pcm, fmt, lp)).expect("reads back");
            assert_eq!((back.sample_rate, back.channels, back.frames(), back_lp), (pcm.sample_rate, pcm.channels, pcm.frames(), lp));
            let err = back.samples.iter().zip(&pcm.samples).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(err <= 1.0 / 16000.0, "{bank}: round trip error {err}");
        }
        banks += 1;
    }
    assert!(banks >= 4, "only {banks} banks had short FADPCM sounds");
}

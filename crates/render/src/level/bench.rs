//! Measures loading and drawing on a real install. Not run by default:
//!
//! `cargo test --profile quick -p render -- --ignored --nocapture level_load_timings`
//!
//! `TOYBOX_LEVELS=Dawn,Skyway` picks the levels.

use super::tests::{Eye, Rig, draw};
use super::*;
use data::game::Progress;
use std::collections::BTreeMap;
use std::time::Instant;

/// Two well-known levels, then the biggest ones of the game.
const LEVELS: &str = "Prairie_ButterflyFields,Dawn,DayHubCave,DuskMid_Past,Dusk_PearlIsland,Dusk_PearlSea,NightDesert,MainStreet";

/// Peak resident memory of this process in MB (Linux; 0 elsewhere).
fn peak_rss_mb() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:")).unwrap_or("0");
    line.trim().trim_end_matches("kB").trim().parse::<usize>().unwrap_or(0) / 1024
}

fn levels() -> Vec<String> {
    std::env::var("TOYBOX_LEVELS").unwrap_or_else(|_| LEVELS.into()).split(',').map(String::from).collect()
}

#[test]
#[ignore = "a measurement"]
fn level_load_timings() {
    let Some(rig) = Rig::new("level_load_timings") else {
        return;
    };
    let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
    let wait = || {
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    };
    let t = Instant::now();
    let mut renderer = LevelRenderer::new(device, rig.packed);
    eprintln!("adapter {:?}, {:?}, pipelines {:.0} ms", rig.gpu.adapter.get_info().name, rig.packed, t.elapsed().as_secs_f64() * 1e3);
    eprintln!("{:<26} {:>8} {:>8} {:>8} {:>6} {:>6} {:>8} {:>8}", "level", "load ms", "up ms", "total", "objs", "texs", "tex MB", "peak MB");
    for name in levels() {
        let Some(info) = rig.install.level(&name) else {
            eprintln!("{name}: not found");
            continue;
        };
        let mut best = (f64::MAX, f64::MAX);
        let mut scene = None;
        for _ in 0..3 {
            drop(scene.take());
            renderer.clear_scene();
            wait();
            let t = Instant::now();
            let s = scene::load(&rig.install, info, rig.packed, &Progress::default()).expect("level loads");
            let load = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            renderer.upload_scene(device, queue, &s).expect("uploads");
            wait();
            best = (best.0.min(load), best.1.min(t.elapsed().as_secs_f64() * 1e3));
            scene = Some(s);
        }
        let Some(scene) = scene else {
            continue;
        };
        eprintln!(
            "{:<26} {:>8.0} {:>8.0} {:>8.0} {:>6} {:>6} {:>8.1} {:>8}",
            info.id,
            best.0,
            best.1,
            best.0 + best.1,
            scene.objects.len(),
            scene.textures.len(),
            scene.texture_bytes() as f64 / 1e6,
            peak_rss_mb()
        );
        let mut formats: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for t in &scene.textures {
            let f = formats.entry(format!("{:?}", t.upload.format)).or_default();
            f.0 += 1;
            f.1 += t.upload.levels.iter().map(Vec::len).sum::<usize>();
        }
        let list: Vec<String> = formats.iter().map(|(k, (n, b))| format!("{k} {n} ({:.1} MB)", *b as f64 / 1e6)).collect();
        eprintln!("    {}", list.join(", "));
    }
}

#[test]
#[ignore = "a measurement"]
fn level_frame_timings() {
    let Some(rig) = Rig::new("level_frame_timings") else {
        return;
    };
    eprintln!("{:<26} {:>10} {:>10}  (1920x1080, 60 live frames, CPU encode and GPU+CPU, ms per frame)", "level", "encode", "total");
    for name in levels() {
        if rig.install.level(&name).is_none() {
            continue;
        }
        let scene = rig.load(&name);
        let mut r = rig.renderer(&scene, (1920, 1080));
        for (view, eye) in [("spawn", Eye::spawn(&scene)), ("overview", Eye::overview(&scene))] {
            let wait = || {
                let _ = rig.gpu.device.poll(wgpu::PollType::wait_indefinitely());
            };
            draw(&rig, &mut r, &scene, eye, |_| {});
            wait();
            let (start, mut encode) = (Instant::now(), 0.0);
            let before = crate::timing::allocated();
            for _ in 0..60 {
                let t = Instant::now();
                draw(&rig, &mut r, &scene, eye, |_| {});
                encode += t.elapsed().as_secs_f64();
                wait();
            }
            let total = start.elapsed().as_secs_f64();
            let after = crate::timing::allocated();
            eprintln!(
                "{:<26} {:>10.2} {:>10.2}  {:>6} allocations, {:>6.1} KB a frame",
                format!("{name} {view}"),
                encode / 60.0 * 1e3,
                total / 60.0 * 1e3,
                (after.0 - before.0) / 60,
                (after.1 - before.1) as f64 / 60.0 / 1e3
            );
        }
    }
}

/// Where a frame's GPU time goes, pass by pass (labels that repeat are added up).
///
/// `cargo test --profile quick -p render -- --ignored --nocapture level_pass_timings`
#[test]
#[ignore = "a measurement"]
fn level_pass_timings() {
    let Some(rig) = Rig::new("level_pass_timings") else {
        return;
    };
    if !crate::timing::start(&rig.gpu.device, &rig.gpu.queue) {
        eprintln!("this device cannot time passes");
        return;
    }
    let size = std::env::var("TOYBOX_SIZE").ok().and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap_or(1920), h.parse().unwrap_or(1080)))).unwrap_or((1920, 1080));
    eprintln!("{}x{}, ms of GPU time per frame, least of six batches of 10 frames", size.0, size.1);
    for name in levels() {
        if rig.install.level(&name).is_none() {
            continue;
        }
        let scene = rig.load(&name);
        let mut r = rig.renderer(&scene, size);
        for (view, eye) in [("spawn", Eye::spawn(&scene)), ("overview", Eye::overview(&scene))] {
            for _ in 0..6 {
                draw(&rig, &mut r, &scene, eye, |_| {});
                crate::timing::read(&rig.gpu.device);
            }
            // The quietest of three batches: the GPU shares its clock and memory with the rest.
            let mut sums: Vec<(String, f64)> = Vec::new();
            let mut least = f64::MAX;
            for _ in 0..6 {
                let mut batch: Vec<(String, f64)> = Vec::new();
                for _ in 0..10 {
                    draw(&rig, &mut r, &scene, eye, |_| {});
                    for (label, ms) in crate::timing::read(&rig.gpu.device) {
                        match batch.iter_mut().find(|s| s.0 == label) {
                            Some(s) => s.1 += ms / 10.0,
                            None => batch.push((label, ms / 10.0)),
                        }
                    }
                }
                let total: f64 = batch.iter().map(|s| s.1).sum();
                if total < least {
                    (least, sums) = (total, batch);
                }
            }
            let total: f64 = sums.iter().map(|s| s.1).sum();
            sums.sort_by(|a, b| b.1.total_cmp(&a.1));
            let list: Vec<String> = sums.iter().take(8).map(|(l, ms)| format!("{l} {ms:.2}")).collect();
            eprintln!("{:<32} {:>6.2}  {}", format!("{name} {view}"), total, list.join(", "));
        }
    }
}

/// What the scene pass pays for, by switching parts of the level off one at a time.
#[test]
#[ignore = "a measurement"]
fn level_scene_breakdown() {
    let Some(rig) = Rig::new("level_scene_breakdown") else {
        return;
    };
    if !crate::timing::start(&rig.gpu.device, &rig.gpu.queue) {
        return;
    }
    type Change = fn(&mut FrameInput);
    let variants: [(&str, Change); 7] = [
        ("everything", |_| {}),
        ("no plants", |i| i.show_plants = false),
        ("no water", |i| i.show_water = false),
        ("no clouds", |i| i.show_clouds = false),
        ("no terrain", |i| i.show_terrain = false),
        ("no plants, water, clouds", |i| (i.show_plants, i.show_water, i.show_clouds) = (false, false, false)),
        ("nothing", |i| (i.show_plants, i.show_water, i.show_clouds, i.show_terrain) = (false, false, false, false)),
    ];
    for name in levels() {
        if rig.install.level(&name).is_none() {
            continue;
        }
        let scene = rig.load(&name);
        let mut r = rig.renderer(&scene, (1920, 1080));
        let eye = Eye::spawn(&scene);
        for (what, change) in variants {
            for _ in 0..6 {
                draw(&rig, &mut r, &scene, eye, change);
                crate::timing::read(&rig.gpu.device);
            }
            let mut best: Option<(f64, f64, f64)> = None;
            for _ in 0..6 {
                let (mut scene_ms, mut total) = (0.0, 0.0);
                for _ in 0..10 {
                    draw(&rig, &mut r, &scene, eye, change);
                    for (label, ms) in crate::timing::read(&rig.gpu.device) {
                        total += ms / 10.0;
                        if label == "scene" {
                            scene_ms += ms / 10.0;
                        }
                    }
                }
                if best.is_none_or(|b| total < b.0) {
                    best = Some((total, scene_ms, 0.0));
                }
            }
            let (total, scene_ms, _) = best.unwrap_or_default();
            eprintln!("{name:<24} {what:<28} frame {total:>6.2}  scene pass {scene_ms:>6.2}");
        }
    }
}

/// How long the parts of a level load take when run alone (they overlap in a real load).
#[test]
#[ignore = "a measurement"]
fn level_load_phases() {
    let Some(rig) = Rig::new("level_load_phases") else {
        return;
    };
    eprintln!("{:<26} {:>10} {:>10} {:>10}", "level", "baked ms", "clouds ms", "all ms");
    for name in levels() {
        let Some(info) = rig.install.level(&name) else {
            continue;
        };
        let progress = Progress::default();
        let t = Instant::now();
        let baked = data::game::baked::load_level(info).ok().flatten();
        let baked_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        if let Some(terrain) = baked.as_ref().and_then(|b| b.terrain.as_ref()) {
            let _ = clouds::build(&terrain.vertices, &terrain.clouds, &progress, &|| {});
        }
        let clouds_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let _ = scene::load(&rig.install, info, rig.packed, &Progress::default());
        eprintln!("{:<26} {:>10.0} {:>10.0} {:>10.0}", info.id, baked_ms, clouds_ms, t.elapsed().as_secs_f64() * 1e3);
    }
}

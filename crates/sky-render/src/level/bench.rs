//! Measures loading and drawing on a real install. Not run by default:
//!
//! `cargo test --profile quick -p sky-render -- --ignored --nocapture level_load_timings`
//!
//! `SKY_LEVELS=Dawn,Skyway` picks the levels.

use super::tests::{Eye, Rig, draw};
use super::*;
use sky_data::game::Progress;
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
    std::env::var("SKY_LEVELS").unwrap_or_else(|_| LEVELS.into()).split(',').map(String::from).collect()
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
    let mut renderer = LevelRenderer::new(device, rig.bc);
    eprintln!("adapter {:?}, BC {}, pipelines {:.0} ms", rig.gpu.adapter.get_info().name, rig.bc, t.elapsed().as_secs_f64() * 1e3);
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
            let s = scene::load(&rig.install, info, rig.bc, &Progress::default()).expect("level loads");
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
            for _ in 0..60 {
                let t = Instant::now();
                draw(&rig, &mut r, &scene, eye, |_| {});
                encode += t.elapsed().as_secs_f64();
                wait();
            }
            let total = start.elapsed().as_secs_f64();
            eprintln!("{:<26} {:>10.2} {:>10.2}", format!("{name} {view}"), encode / 60.0 * 1e3, total / 60.0 * 1e3);
        }
    }
}

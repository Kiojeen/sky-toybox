//! Measures the stage on a real install. Not run by default:
//!
//! `cargo test --profile quick -p render -- --ignored --nocapture stage_frame_timings`
//!
//! `TOYBOX_SIZE=1280x800` sets the viewport, `TOYBOX_STYLES=0,1,5` the styles.

use super::*;
use std::time::Instant;

fn size() -> [u32; 2] {
    std::env::var("TOYBOX_SIZE")
        .ok()
        .and_then(|s| s.split_once('x').map(|(w, h)| [w.parse().unwrap_or(1280), h.parse().unwrap_or(800)]))
        .unwrap_or([1280, 800])
}

#[test]
#[ignore = "a measurement"]
fn stage_frame_timings() {
    let Some(root) = data::testing::game_root("stage_frame_timings") else {
        return;
    };
    let Some(gpu) = crate::headless::gpu() else {
        return;
    };
    let timed = crate::timing::start(&gpu.device, &gpu.queue);
    let wait = || {
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    };
    let t = Instant::now();
    let catalog = AssetCatalog::load(&root).expect("catalog");
    eprintln!("catalog {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, size());
    wait();
    eprintln!("renderer {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    let equipped = catalog.default_equipped();
    let t = Instant::now();
    state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
    wait();
    eprintln!("outfit {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut anim_lib = AnimLibrary::load(&root.join("data")).ok();
    let entry = anim_lib.as_ref().and_then(|lib| lib.all_entries.iter().find(|e| e.name == "idleStand").cloned());
    let camera = OrbitCamera::default();
    let styles: Vec<RenderStyle> = match std::env::var("TOYBOX_STYLES") {
        Ok(list) => list.split(',').filter_map(|v| v.trim().parse::<u32>().ok()).filter_map(|id| RenderStyle::ALL.into_iter().find(|s| s.id() == id)).collect(),
        Err(_) => vec![RenderStyle::Original, RenderStyle::CelToon, RenderStyle::Watercolor, RenderStyle::OilPaint, RenderStyle::Sketch],
    };
    eprintln!("{:<14} {:>9} {:>9}  passes (ms)", "style", "cpu ms", "total ms");
    for style in styles {
        let mut frame = |i: u32| {
            state.render(
                &gpu.device,
                &gpu.queue,
                &camera,
                LightingPreset::StudioNeutral,
                style,
                &preset.atmosphere,
                AvatarPose::RelaxedIdle,
                anim_lib.as_mut(),
                entry.as_ref(),
                1.3 + i as f32 / 60.0,
                false,
                0.0,
                true,
                0.5,
                true,
                1.3 + i as f32 / 60.0,
                AvatarSceneTransform::default(),
                &CustomPoseState::default(),
                AvatarSize::default(),
                0.0,
                1.0,
                false,
            );
        };
        for i in 0..5 {
            frame(i);
            crate::timing::read(&gpu.device);
        }
        wait();
        let (start, mut cpu) = (Instant::now(), 0.0);
        let before = crate::timing::allocated();
        let mut sums: Vec<(String, f64)> = Vec::new();
        for i in 0..30 {
            let t = Instant::now();
            frame(i + 5);
            cpu += t.elapsed().as_secs_f64();
            wait();
            for (label, ms) in crate::timing::read(&gpu.device) {
                match sums.iter_mut().find(|s| s.0 == label) {
                    Some(s) => s.1 += ms / 30.0,
                    None => sums.push((label, ms / 30.0)),
                }
            }
        }
        let total = start.elapsed().as_secs_f64();
        let passes: Vec<String> = sums.iter().map(|(l, ms)| format!("{l} {ms:.2}")).collect();
        let after = crate::timing::allocated();
        eprintln!(
            "{:<14} {:>9.2} {:>9.2}  {} allocations, {:.1} KB a frame; {}{}",
            style.label(),
            cpu / 30.0 * 1e3,
            total / 30.0 * 1e3,
            (after.0 - before.0) / 30,
            (after.1 - before.1) as f64 / 30.0 / 1e3,
            passes.join(", "),
            if timed { "" } else { "(no timestamps)" }
        );
    }
}

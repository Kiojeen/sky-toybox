//! The kid through one loop of wind.
use std::collections::HashMap;
use std::sync::Arc;

/// Renders the kid from the side through one wind loop. Set `SKY_WIND_SHOTS` to a folder to keep
/// the frames (`SKY_WIND_PRESET` picks the preset, `SKY_WIND_FRAMES` the count, `SKY_WIND_ITEMS`
/// extra items, `SKY_WIND_YAW` the camera yaw). Frame N (one loop later) must match frame 0.
#[test]
fn wind_loop_renders_headless() {
    use crate::camera::OrbitCamera;
    use crate::stage::AvatarRenderState;
    use sky_data::kid::wind::*;
    use sky_data::look::{LightingPreset, RenderStyle};
    let Some(dir) = std::env::var("SKY_WIND_SHOTS").ok().filter(|v| !v.is_empty()) else {
        return;
    };
    let Some(root) = sky_data::testing::sky_root("wind_loop_renders_headless") else {
        return;
    };
    let Some(gpu) = crate::headless::gpu() else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let catalog = sky_data::kid::catalog::AssetCatalog::load(&root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, [480, 600]);
    let mut equipped = catalog.default_equipped();
    for name in env("SKY_WIND_ITEMS").unwrap_or_default().split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let (id, item) = catalog.items.iter().enumerate().find(|(_, it)| it.name == name).expect("item");
        equipped.insert(item.slot, id);
    }
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
    let mut lib = sky_data::kid::anim::AnimLibrary::load(&root.join("data")).ok();
    install_layers(lib.as_mut().and_then(WindLayers::from_library).map(Arc::new));
    let idle = lib.as_ref().and_then(|l| l.all_entries.iter().find(|e| e.name == "idleStand").cloned());
    let wind_preset = match env("SKY_WIND_PRESET").as_deref() {
        Some("calm") => WindPreset::Calm,
        Some("windy") => WindPreset::Windy,
        Some("storm") => WindPreset::Storm,
        _ => WindPreset::Breeze,
    };
    let mut s = WindSettings::default();
    s.set_preset(wind_preset);
    let mut rt = WindRuntime::default();
    rt.snap(&s);
    let frame = rt.frame(&s, 0.0, false, true);
    let period = frame.params.period;
    let n: usize = env("SKY_WIND_FRAMES").and_then(|v| v.parse().ok()).unwrap_or(24);
    let camera = OrbitCamera {
        yaw: env("SKY_WIND_YAW").and_then(|v| v.parse().ok()).unwrap_or(std::f32::consts::FRAC_PI_2),
        pitch: 0.08,
        distance: 26.0,
        ..OrbitCamera::default()
    };
    let t0 = 5.0;
    let mut shots = Vec::new();
    for k in 0..=n {
        let t = t0 + k as f32 * period / n as f32;
        set_frame(Some(frame));
        state.render(
            &gpu.device,
            &gpu.queue,
            &camera,
            LightingPreset::StudioNeutral,
            RenderStyle::SkyOriginal,
            &preset.atmosphere,
            sky_data::kid::pose::AvatarPose::RelaxedIdle,
            lib.as_mut(),
            idle.as_ref(),
            0.0,
            true,
            0.0,
            true,
            1.0,
            false,
            t,
            sky_data::scene::AvatarSceneTransform::default(),
            &sky_data::kid::pose::CustomPoseState::default(),
            sky_data::kid::pose::AvatarSize::default(),
            frame.params.strength.max(0.01),
            1.0,
            false,
        );
        set_frame(None);
        let path = dir.join(format!("frame_{k:03}.png"));
        state.save_screenshot_png(&gpu.device, &gpu.queue, &path, false).unwrap();
        shots.push(std::fs::read(&path).unwrap());
    }
    // One loop later the picture is the same (up to float rounding in the skinning:
    // a stray channel off by one or two, while neighbouring frames differ in ~1000 pixels).
    let decode = |bytes: &[u8]| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        buf
    };
    let (a, b) = (decode(&shots[0]), decode(&shots[n]));
    assert_eq!(a.len(), b.len());
    let off = a.iter().zip(&b).filter(|(x, y)| x.abs_diff(**y) > 2).count();
    assert!(
        off <= a.len() / 10_000,
        "frame 0 and frame {n} (one loop later) differ in {off} of {} channel values",
        a.len()
    );
    std::fs::remove_file(dir.join(format!("frame_{n:03}.png"))).ok();
}

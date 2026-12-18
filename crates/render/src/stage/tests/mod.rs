mod bench;
mod clothes;
mod overlays;
mod props;
mod stowed;

use super::*;
use data::look::RenderStyleGroup;

/// Renders the kid through the real pipeline, which also compiles `avatar.wgsl`.
///
/// Set `TOYBOX_SHOT` to a PNG path to keep the frame. `TOYBOX_SHOT_ITEMS` (comma-separated item
/// names), `TOYBOX_SHOT_STYLE` (style id), `TOYBOX_SHOT_SIZE` (`chibi` or a height),
/// `TOYBOX_SHOT_BREEZE`, `TOYBOX_SHOT_CAM` (`yaw,pitch,distance[,target_y]`), `TOYBOX_SHOT_FILL`,
/// `TOYBOX_SHOT_GHOST` (an item name), `TOYBOX_SHOT_ANIM` (a clip name), `TOYBOX_SHOT_FRAMES` and `TOYBOX_SHOT_HELD` (hold
/// the umbrella open) shape it.
#[test]
fn viewport_renders_headless() {
    let Some(root) = data::testing::game_root("viewport_renders_headless") else {
        return;
};
    let root = root.as_path();
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping the headless render");
        return;
};
    let catalog = AssetCatalog::load(root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, [720, 900]);

    let env = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    let mut equipped = catalog.default_equipped();
    for name in env("TOYBOX_SHOT_ITEMS").unwrap_or_default().split(',') {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let (id, item) = catalog
            .items
            .iter()
            .enumerate()
            .find(|(_, it)| it.name == name)
            .unwrap_or_else(|| panic!("missing item {name}"));
        equipped.insert(item.slot, id);
    }
    let style = env("TOYBOX_SHOT_STYLE")
        .and_then(|v| v.parse::<u32>().ok())
        .and_then(|id| RenderStyle::ALL.into_iter().find(|s| *s as u32 == id))
        .unwrap_or(RenderStyle::Original);
    let size = match env("TOYBOX_SHOT_SIZE").as_deref() {
        Some("chibi") => AvatarSize::chibi(),
        Some(h) => AvatarSize {
            height: h.parse().expect("height"),
            build: 0.0,
        },
        None => AvatarSize::default(),
};
    let breeze = env("TOYBOX_SHOT_BREEZE")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(0.0);
    let mut camera = OrbitCamera::default();
    if let Some(cam) = env("TOYBOX_SHOT_CAM") {
        let v: Vec<f32> = cam.split(',').filter_map(|p| p.trim().parse().ok()).collect();
        if v.len() >= 3 {
            camera.yaw = v[0];
            camera.pitch = v[1];
            camera.distance = v[2];
        }
        if let Some(y) = v.get(3) {
            camera.target.y = *y;
        }
    }
    if let Some(fill) = env("TOYBOX_SHOT_FILL").and_then(|v| v.parse::<f32>().ok()) {
        state.light_rig.fill = fill;
    }
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    if let Some(ghost) = env("TOYBOX_SHOT_GHOST") {
        let placement = MapMeshPlacement {
            mesh_name: format!("outfit:{ghost}"),
            custom_path: None,
            target_height: None,
            offset: [7.0, 0.0, 0.0],
            tint: [1.0, 1.0, 1.0],
            ..Default::default()
};
        state.set_drag_ghost(&gpu.device, &gpu.queue, &catalog, Some(&placement));
        // Moving the same item only rewrites its transform.
        let moved = MapMeshPlacement {
            offset: [6.0, 0.0, 1.0],
            ..placement
};
        state.set_drag_ghost(&gpu.device, &gpu.queue, &catalog, Some(&moved));
        let (_, part, _) = state.ghost_part.as_ref().expect("ghost part");
        assert!((part.world_model.w_axis.x - 6.0).abs() < 4.0);
    }
    state.sync_outfit(
        &gpu.device,
        &gpu.queue,
        &catalog,
        &equipped,
        &HashMap::new(),
        &HashMap::new(),
    );
    let mut anim_lib = AnimLibrary::load(&root.join("data")).ok();
    let anim_name = env("TOYBOX_SHOT_ANIM").unwrap_or_else(|| "idleStand".to_string());
    let anim_entry = anim_lib
        .as_ref()
        .and_then(|lib| lib.all_entries.iter().find(|e| e.name == anim_name).cloned());
    // Particles build up over time, so `TOYBOX_SHOT_FRAMES` steps the clip that many frames at 30 fps.
    let frames = env("TOYBOX_SHOT_FRAMES").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).max(1);
    for frame in 0..frames {
        state.render(
            &gpu.device,
            &gpu.queue,
            &camera,
            LightingPreset::StudioNeutral,
            style,
            &preset.atmosphere,
            AvatarPose::RelaxedIdle,
            anim_lib.as_mut(),
            anim_entry.as_ref(),
            1.3 + frame as f32 / 30.0,
            false,
            0.0,
            true,
            0.5,
            true,
            1.3 + frame as f32 / 30.0,
            AvatarSceneTransform::default(),
            &CustomPoseState {
                prop_in_hand: env("TOYBOX_SHOT_HELD").is_some(),
                ..Default::default()
            },
            size,
            breeze,
            1.0,
            false,
        );
    }
    let path = env("TOYBOX_SHOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/viewport.png")));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    state
        .save_screenshot_png(&gpu.device, &gpu.queue, &path, false)
        .expect("read back the frame");
    let bytes = std::fs::read(&path).expect("png written");
    assert!(bytes.len() > 20_000, "the frame should not be blank, got {} bytes", bytes.len());
}

#[test]
fn render_style_names_from_older_versions_load_as_the_nearest_style() {
    let load = |json: &str| serde_json::from_str::<RenderStyle>(json).unwrap();
    for style in RenderStyle::ALL {
        let json = serde_json::to_string(&style).unwrap();
        assert_eq!(load(&json), style, "{json}");
        assert_eq!(RenderStyle::from_name(style.label()), Some(style));
    }
    assert_eq!(RenderStyle::ALL.len(), 26);
    let ids: std::collections::HashSet<u32> = RenderStyle::ALL.iter().map(|s| s.id()).collect();
    assert_eq!(ids.len(), RenderStyle::ALL.len(), "ids are unique");
    // The 23 original styles: numeric ids, Debug names and labels all load as themselves.
    let originals = [
        ("Original", "Original"),
        ("CelToon", "Cel / Toon"),
        ("SoftPastel", "Soft Pastel"),
        ("StudioPbr", "Studio PBR"),
        ("GoldenRim", "Golden Rim"),
        ("SpiritGlow", "Spirit Glow"),
        ("ClaySculpt", "Clay Sculpt"),
        ("FortniteHero", "Fortnite Hero"),
        ("ArcanePainterly", "Arcane Painterly"),
        ("SpiderVerseComic", "Spider-Verse Ink"),
        ("AnimeCel", "Anime / Genshin"),
        ("GhibliGouache", "Ghibli Gouache"),
        ("Cartoon2D", "Cartoon 2D"),
        ("Sketch", "Sketch"),
        ("SketchColor", "Sketch Color"),
        ("Noir", "Noir"),
        ("NeonPop", "Neon Pop"),
        ("Watercolor", "Watercolor"),
        ("PixelArt", "Pixel Art"),
        ("OilPaint", "Oil Paint"),
        ("InkWash", "Ink Wash"),
        ("RetroCrt", "Retro CRT"),
        ("VanGogh", "Van Gogh"),
    ];
    for (id, (debug, label)) in originals.iter().enumerate() {
        let style = load(&id.to_string());
        assert_eq!(style.id(), id as u32);
        assert_eq!(style.name(), *debug);
        assert_eq!(style.label(), *label);
        assert_eq!(load(&format!("\"{debug}\"")), style);
        assert_eq!(load(&format!("\"{label}\"")), style);
        assert_eq!(load(&format!("\"{id}\"")), style);
    }
    // The short-lived ten-style list: names and labels.
    for (old, want) in [
        ("Original", RenderStyle::Original),
        ("Sky (Original)", RenderStyle::Original),
        ("SoftStudio", RenderStyle::SoftStudio),
        ("CelShaded", RenderStyle::CelToon),
        ("Cel Shaded", RenderStyle::CelToon),
        ("InkOutline", RenderStyle::InkOutline),
        ("Watercolor Wash", RenderStyle::Watercolor),
        ("PencilSketch", RenderStyle::Sketch),
        ("Pencil Sketch", RenderStyle::Sketch),
        ("Pixel", RenderStyle::PixelArt),
        ("Noir", RenderStyle::Noir),
        ("DreamyGlow", RenderStyle::DreamyGlow),
        ("Dreamy Glow", RenderStyle::DreamyGlow),
        ("Clay", RenderStyle::ClaySculpt),
    ] {
        assert_eq!(load(&format!("\"{old}\"")), want, "{old}");
    }
    assert!(RenderStyle::ALL.iter().all(|s| RenderStyleGroup::ALL.contains(&s.group())));
    // Unknown values fall back instead of failing the whole file.
    assert_eq!(load("\"SomethingNew\""), RenderStyle::Original);
    assert_eq!(load("null"), RenderStyle::Original);
    assert_eq!(LightingPreset::from_name("Studio Neutral"), Some(LightingPreset::StudioNeutral));
    let rig: LightRig = serde_json::from_str(r#"{"key": 2.0}"#).unwrap();
    assert_eq!(rig.key, 2.0);
    assert_eq!(rig.rim, 1.0);
    let bg = BackgroundMode::Gradient { top: [1.0, 0.0, 0.0], bottom: [0.0, 0.0, 1.0] };
    let json = serde_json::to_string(&bg).unwrap();
    assert_eq!(serde_json::from_str::<BackgroundMode>(&json).unwrap(), bg);
}

/// A state with the default outfit synced, for the capture tests.
fn studio_state(gpu: &egui_wgpu::RenderState, catalog: &AssetCatalog) -> AvatarRenderState {
    let mut state = AvatarRenderState::new(gpu);
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, catalog, &preset, &[]);
    state.sync_outfit(
        &gpu.device,
        &gpu.queue,
        catalog,
        &catalog.default_equipped(),
        &HashMap::new(),
        &HashMap::new(),
    );
    state
}

fn render_kid(
    state: &mut AvatarRenderState,
    gpu: &egui_wgpu::RenderState,
    style: RenderStyle,
    lighting: LightingPreset,
    camera: &OrbitCamera,
    pedestal: bool,
) {
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.render(
        &gpu.device,
        &gpu.queue,
        camera,
        lighting,
        style,
        &preset.atmosphere,
        AvatarPose::RelaxedIdle,
        None,
        None,
        0.0,
        true,
        0.0,
        true,
        1.0,
        pedestal,
        0.0,
        AvatarSceneTransform::default(),
        &CustomPoseState::default(),
        AvatarSize::default(),
        0.0,
        1.0,
        false,
    );
}

fn px(img: &CapturedImage, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * img.width + x) * 4) as usize;
    [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
}

/// Offscreen captures come back at the exact size asked for (any aspect, with or without
/// supersampling), with the backdrop colours exact and real alpha when transparent.
#[test]
fn captures_have_exact_size_and_background_modes() {
    let Some(root) = data::testing::game_root("captures_have_exact_size_and_background_modes") else {
        return;
};
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
};
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut state = studio_state(&gpu, &catalog);
    state.ensure_size(&gpu, [640, 480]);
    let camera = OrbitCamera::default();
    let viewport_before = state.viewport_size;

    for (w, h, ss) in [(1080, 1920, 2), (333, 211, 1), (1280, 720, 4)] {
        // Every style keeps a solid backdrop exact; the big frames check a few.
        let styles: &[RenderStyle] = if w == 333 {
            &RenderStyle::ALL
        } else {
            &[RenderStyle::Original, RenderStyle::SpiderVerseComic, RenderStyle::PixelArt, RenderStyle::RetroCrt]
};
        for &style in styles {
            let solid = [0.1, 0.8, 0.25];
            let req = CaptureRequest {
                width: w,
                height: h,
                supersample: ss,
                background: Some(BackgroundMode::Solid { color: solid }),
};
            let img = state
                .capture_with(&gpu, req, |s| {
                    render_kid(s, &gpu, style, LightingPreset::StudioNeutral, &camera, false)
                })
                .expect("capture");
            assert_eq!((img.width, img.height), (w, h));
            assert_eq!(img.rgba.len(), (w * h * 4) as usize);
            // Corners are backdrop: exactly the solid colour.
            let want = solid.map(|c| (c * 255.0f32).round() as u8);
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                let p = px(&img, x, y);
                for k in 0..3 {
                    assert!((p[k] as i32 - want[k] as i32).abs() <= 1, "{style:?} {w}x{h} corner {p:?} vs {want:?}");
                }
                assert_eq!(p[3], 255);
            }
            // The kid is in the middle and is not the backdrop colour.
            let c = px(&img, w / 2, h * 2 / 5);
            assert!(c[..3] != want[..], "{style:?}: the kid should cover the centre");
        }
    }
    assert_eq!(state.viewport_size, viewport_before, "the viewport targets come back");

    // Gradient: top and bottom rows take the two colours.
    let img = state
        .capture_with(
            &gpu,
            CaptureRequest {
                width: 200,
                height: 300,
                supersample: 1,
                background: Some(BackgroundMode::Gradient { top: [1.0, 0.0, 0.0], bottom: [0.0, 0.0, 1.0] }),
            },
            |s| render_kid(s, &gpu, RenderStyle::SoftStudio, LightingPreset::StudioNeutral, &camera, false),
        )
        .unwrap();
    let top = px(&img, 2, 0);
    let bottom = px(&img, 2, 299);
    assert!(top[0] > 245 && top[2] < 10, "top {top:?}");
    assert!(bottom[2] > 245 && bottom[0] < 10, "bottom {bottom:?}");

    // Transparent: clear corners, an opaque kid, straight alpha.
    for style in RenderStyle::ALL {
        let img = state
            .capture_with(
                &gpu,
                CaptureRequest {
                    width: 300,
                    height: 400,
                    supersample: 2,
                    background: Some(BackgroundMode::Transparent),
                },
                |s| render_kid(s, &gpu, style, LightingPreset::StudioNeutral, &camera, false),
            )
            .unwrap();
        assert_eq!(px(&img, 0, 0)[3], 0, "{style:?}");
        assert_eq!(px(&img, 299, 399)[3], 0, "{style:?}");
        assert_eq!(px(&img, 150, 160)[3], 255, "{style:?}: kid opaque");
    }
    assert_eq!(state.background, BackgroundMode::Environment, "override is per capture");

    // Too large for the GPU: an error, not a panic.
    let max = AvatarRenderState::max_capture_dimension(&gpu.device);
    assert!(state.begin_capture(&gpu, CaptureRequest::new(max + 1, 10)).is_err());
    assert!(state.capture.is_none());
}

/// Renders every style under a few lighting presets into one sheet. Set
/// `TOYBOX_SHEET_DIR` to keep it (and each frame); otherwise it only checks the styles differ.
#[test]
fn style_contact_sheet() {
    let Some(root) = data::testing::game_root("style_contact_sheet") else {
        return;
};
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
};
    let out_dir = std::env::var("TOYBOX_SHEET_DIR").ok().map(std::path::PathBuf::from);
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut state = studio_state(&gpu, &catalog);
    let mut anim_lib = AnimLibrary::load(&root.join("data")).ok();
    let anim_entry = anim_lib
        .as_ref()
        .and_then(|lib| lib.all_entries.iter().find(|e| e.name == "idleStand").cloned());
    let mut camera = OrbitCamera::default();
    camera.apply_preset(crate::camera::CameraPreset::ThreeQuarter);
    let presets: Vec<LightingPreset> = match std::env::var("TOYBOX_SHEET_LIGHTS").ok() {
        Some(v) => v.split(',').filter_map(LightingPreset::from_name).collect(),
        None => vec![LightingPreset::StudioNeutral, LightingPreset::AutoFromMap, LightingPreset::GoldenSunset],
};
    let (cw, ch) = (300u32, 400u32);
    let cols = RenderStyle::ALL.len() as u32;
    let rows = presets.len() as u32;
    let mut sheet = vec![0u8; (cw * cols * ch * rows * 4) as usize];
    let map = crate::stage::maps::builtin_map_presets().remove(0);
    let mut means = Vec::new();
    for (ri, lighting) in presets.iter().enumerate() {
        for (ci, style) in RenderStyle::ALL.into_iter().enumerate() {
            let img = state
                .capture_with(
                    &gpu,
                    CaptureRequest {
                        width: cw,
                        height: ch,
                        supersample: 2,
                        background: None,
                    },
                    |s| {
                        s.render(
                            &gpu.device,
                            &gpu.queue,
                            &camera,
                            *lighting,
                            style,
                            &map.atmosphere,
                            AvatarPose::RelaxedIdle,
                            anim_lib.as_mut(),
                            anim_entry.as_ref(),
                            1.3,
                            true,
                            0.3,
                            true,
                            1.0,
                            true,
                            0.0,
                            AvatarSceneTransform::default(),
                            &CustomPoseState::default(),
                            AvatarSize::default(),
                            0.0,
                            1.0,
                            false,
                        )
                    },
                )
                .expect("capture");
            if ri == 0 {
                let mean: Vec<f32> = img
                    .rgba
                    .chunks(4)
                    .step_by(7)
                    .map(|p| (p[0] as f32 + p[1] as f32 * 2.0 + p[2] as f32) / 4.0)
                    .collect();
                means.push((style, mean));
            }
            for y in 0..ch {
                let src = (y * cw * 4) as usize;
                let dst = (((ri as u32 * ch + y) * cw * cols + ci as u32 * cw) * 4) as usize;
                sheet[dst..dst + (cw * 4) as usize].copy_from_slice(&img.rgba[src..src + (cw * 4) as usize]);
            }
            if let Some(dir) = &out_dir {
                img.save_png(&dir.join(format!("{}_{}.png", lighting.name(), style.name())))
                    .unwrap();
            }
        }
    }
    // Every pair of styles differs visibly on average.
    for (i, (sa, a)) in means.iter().enumerate() {
        for (sb, b) in &means[i + 1..] {
            let diff: f32 = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32;
            assert!(diff > 2.0, "{sa:?} and {sb:?} look the same (mean diff {diff:.2})");
        }
    }
    if let Some(dir) = &out_dir {
        CapturedImage {
            width: cw * cols,
            height: ch * rows,
            rgba: sheet,
        }
        .save_png(&dir.join("styles_sheet.png"))
        .unwrap();
    }
}

#[test]
fn anim_and_outfit_particles_and_lights_are_discovered() {
    let Some(root) = data::testing::game_root("anim_and_outfit_particles_and_lights_are_discovered") else {
        return;
};
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let mut anim_lib = AnimLibrary::load(&root.join("data")).expect("anims");
    let sparkler = anim_lib
        .curated_entries
        .iter()
        .find(|e| e.name == "sparklerLoopLv1")
        .cloned()
        .expect("sparklerLoopLv1");
    assert!(
        !sparkler.particle_events.is_empty(),
        "sparklerLoopLv1 must expose ev2 particle events"
    );

    let antler = catalog
        .items
        .iter()
        .find(|it| it.raw.name == "CharSkyKid_Face_AP28AntlerHelm")
        .expect("AntlerHelm");
    let antler_mesh =
        load_mesh_file(catalog.resolve_mesh_path(&antler.raw.mesh).expect("mesh")).expect("load");
    let cape = catalog
        .items
        .iter()
        .find(|it| it.raw.name == "CharSkyKid_Wing_AP21Deer")
        .expect("AP21Deer");
    let cape_mesh =
        load_mesh_file(catalog.resolve_mesh_path(&cape.raw.mesh).expect("mesh")).expect("load");

    let star = crate::particles::StarShape { points: vec![[0.0, 0.5], [0.4, 0.0], [-0.4, 0.0]], indices: vec![0, 1, 2] };
    let mut fx = extract_outfit_fx(OutfitSlot::Face, antler, &antler_mesh, true, &[]);
    fx.extend(extract_outfit_fx(OutfitSlot::Wing, cape, &cape_mesh, true, &[star]));
    assert!(
        fx.iter().any(|f| matches!(f, OutfitFxKind::HeadOrb { .. })),
        "AntlerHelm should produce HeadOrb FX"
    );
    assert!(
        fx.iter().any(|f| matches!(f, OutfitFxKind::CapeStars { .. })),
        "Classic cape should produce CapeStars FX"
    );

    let (_, posed_world, local_f) = anim_lib
        .sample_pose_and_frame(&cape_mesh.bones, &sparkler, 0.2, false, 0.0, true, 1.0)
        .expect("sample");
    let mut sim = ParticleSim::new();
    let mut total_add = 0usize;
    let mut pt_col = [0.0f32; 4];
    for step in 0..4 {
        let (_, _, _, add_i, _, col) = sim.step_and_build(
            step as f32 * 0.05 + 0.05,
            Vec3::X,
            Vec3::Y,
            Some(&cape_mesh.bones),
            &posed_world,
            Some(&sparkler),
            local_f,
            &fx,
        );
        total_add += add_i.len();
        pt_col = col;
    }
    assert!(total_add > 0, "expected additive particle/star quads");
    // The emblems on the cape follow the level the user sets.
    let cloth = Cloth { positions: &cape_mesh.positions, bones: &cape_mesh.bone_indices, weights: &cape_mesh.bone_weights, indices: &cape_mesh.indices };
    let emblems = Emblems::attach(&fx, Mat4::IDENTITY, &cloth);
    let drawn = |cape| {
        let (mut v, mut i) = (Vec::new(), Vec::new());
        emblems.append(cape, &[], &Mat4::IDENTITY, &mut v, &mut i);
        i.len()
    };
    let all = drawn(data::kid::pose::CapeLevel::default());
    let some = drawn(data::kid::pose::CapeLevel { level: 2 });
    let none = drawn(data::kid::pose::CapeLevel { level: 0 });
    assert!(none < some && some < all, "{none} {some} {all}");
    assert!(pt_col[3] > 0.5, "expected active point light intensity, got {}", pt_col[3]);
}

/// Moving a placed prop only rewrites its model matrix; custom-path meshes go through the
/// mesh cache; a mirrored placement exports with flipped winding and no textures when asked.
#[test]
fn map_parts_reuse_on_transform_and_mirror_export() {
    let Some(root) = data::testing::game_root("map_parts_reuse_on_transform") else {
        return;
};
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
};
    let catalog = AssetCatalog::load(root.as_path()).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    let body = catalog
        .items
        .iter()
        .find(|it| it.slot == OutfitSlot::Body)
        .expect("body item");
    let path = catalog.resolve_mesh_path(&body.raw.mesh).expect("mesh path").to_path_buf();
    let mut preset = crate::stage::maps::builtin_map_presets().remove(0);
    preset.meshes.clear();
    let placed = MapMeshPlacement {
        mesh_name: body.raw.mesh.clone(),
        custom_path: Some(path.clone()),
        target_height: None,
        offset: [0.0; 3],
        ..Default::default()
};
    let (dev, q) = (&gpu.device, &gpu.queue);
    state.sync_map(dev, q, &catalog, &preset, std::slice::from_ref(&placed));
    assert_eq!(state.map_parts.len(), 1);
    assert!(state.mesh_cache.contains_key(&format!("path:{}", path.display())));
    let first_ib = state.map_parts[0].gpu.as_ref().unwrap().index_buffer.clone();
    let indices = state.map_parts[0].mesh.indices.clone();

    // Transform-only change: same buffers, new model.
    let mirrored = MapMeshPlacement {
        offset: [3.0, 0.0, 0.0],
        world_matrix: Some(Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)).to_cols_array()),
        ..placed.clone()
};
    state.sync_map(dev, q, &catalog, &preset, std::slice::from_ref(&mirrored));
    assert_eq!(state.map_parts.len(), 1);
    assert!(state.map_parts[0].gpu.as_ref().unwrap().index_buffer == first_ib, "transform change rebuilt the part");
    assert!((state.map_parts[0].world_model.w_axis.x - 3.0).abs() < 1e-4);
    assert!(state.map_parts[0].world_model.determinant() < 0.0);

    // A geometry change (tint) rebuilds it.
    let tinted = MapMeshPlacement {
        tint: [0.2, 0.4, 0.6],
        ..mirrored.clone()
};
    state.sync_map(dev, q, &catalog, &preset, std::slice::from_ref(&tinted));
    assert!(state.map_parts[0].gpu.as_ref().unwrap().index_buffer != first_ib, "tint change must rebuild");

    let scene = state.build_export_scene_opts(
        &catalog,
        true,
        false,
        &OrbitCamera::default(),
        RenderStyle::Original,
        LightingPreset::StudioNeutral,
        &preset.atmosphere,
        false,
    );
    let mesh = scene.meshes.iter().find(|m| m.name.starts_with("Scene_")).expect("scene mesh");
    assert!(mesh.diffuse_rgba.is_none(), "textures must not be decoded when excluded");
    assert_eq!(mesh.indices[0], indices[0]);
    assert_eq!(mesh.indices[1], indices[2]);
    assert_eq!(mesh.indices[2], indices[1]);
}

/// Built-in maps never put a statue, tree or candle inside the kids' stage area; the
/// floor slab under the pedestal stays where it is.
#[test]
fn builtin_set_pieces_keep_clear_of_the_kids() {
    let Some(root) = data::testing::game_root("builtin_set_pieces_keep_clear_of_the_kids") else {
        return;
};
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
};
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    for preset in crate::stage::maps::builtin_map_presets() {
        state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
        for part in &state.map_parts {
            let nearest = part
                .mesh
                .positions
                .iter()
                .map(|v| part.world_model.transform_point3(*v))
                .filter(|w| w.y >= STAGE_CLEAR_Y.0 && w.y <= STAGE_CLEAR_Y.1)
                .map(|w| Vec2::new(w.x, w.z).length())
                .fold(f32::INFINITY, f32::min);
            assert!(
                nearest >= STAGE_CLEAR_RADIUS - 0.05,
                "{} / {} comes within {nearest:.2} of the kid",
                preset.id,
                part.name
            );
        }
    }
    // A piece the user places keeps its exact position, even right next to the kid.
    let mut preset = crate::stage::maps::builtin_map_presets().remove(1);
    let mut custom = preset.meshes[1].clone();
    custom.offset = [2.0, 0.0, 2.0];
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, std::slice::from_ref(&custom));
    let placed = state.map_parts.last().unwrap();
    assert_eq!(placed.world_model, map_placement_model(&placed.mesh, &custom));
    // Moving a built-in piece re-applies the clearance.
    preset.meshes[1].offset = [3.0, -0.3, 3.0];
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    let statue = &state.map_parts[1];
    assert_ne!(statue.world_model, map_placement_model(&statue.mesh, &preset.meshes[1]));
}

/// The finishing pass: a dissolve lands between its two pictures, a dip covers them, the lens
/// blurs what is out of focus and leaves the kid sharp, a neutral finish changes nothing.
#[test]
fn finish_pass_mixes_dips_and_blurs() {
    let Some(gpu) = crate::headless::gpu() else { return };
    let Some(root) = data::testing::game_root("finish_pass") else { return };
    let catalog = AssetCatalog::load(&root).unwrap();
    let mut state = studio_state(&gpu, &catalog);
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    let camera = OrbitCamera::default();
    let pose = CustomPoseState::default();
    let shot = |state: &mut AvatarRenderState, style: RenderStyle, finishes: &[Finish]| {
        let kid = AvatarRenderInput {
            visible: true,
            rest: AvatarPose::RelaxedIdle,
            clip: None,
            layers: Vec::new(),
            fade: None,
            avatar_xf: AvatarSceneTransform::default(),
            custom_pose: &pose,
            size: AvatarSize::default(),
            wind: None,
            cape: Default::default(),
};
        let mut frame = SceneFrame {
            camera: &camera,
            lighting: LightingPreset::StudioNeutral,
            style,
            atmosphere: &preset.atmosphere,
            kids: &[kid],
            active: 0,
            pedestal: true,
            time: 0.0,
            transparent: false,
            finish: Finish::default(),
};
        state
            .capture_with(&gpu, CaptureRequest { width: 320, height: 320, supersample: 1, background: None }, |s| {
                for f in finishes {
                    frame.finish = *f;
                    s.render_scene(&gpu.device, &gpu.queue, None, &frame);
                }
            })
            .unwrap()
};
    let plain = shot(&mut state, RenderStyle::Original, &[Finish::default()]);
    let mean = |i: &CapturedImage| i.rgba.iter().map(|b| *b as f64).sum::<f64>() / i.rgba.len() as f64;
    let diff = |a: &CapturedImage, b: &CapturedImage| {
        a.rgba.iter().zip(&b.rgba).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.rgba.len() as f64
};
    // Kept, then nothing of the new picture laid over it: the kept one, unchanged.
    let kept = shot(
        &mut state,
        RenderStyle::Original,
        &[Finish { keep: true, ..Finish::default() }, Finish { over: Some(0.0), exposure: 1.5, ..Finish::default() }],
    );
    assert!(diff(&plain, &kept) < 0.5, "kept picture changed by {}", diff(&plain, &kept));
    let white = shot(&mut state, RenderStyle::Original, &[Finish { dip: Some((1.0, 1.0)), ..Finish::default() }]);
    assert!(white.rgba.iter().all(|b| *b >= 254));
    let half = shot(&mut state, RenderStyle::Original, &[Finish { dip: Some((0.0, 0.5)), ..Finish::default() }]);
    assert!(mean(&half) < mean(&plain) && mean(&half) > 60.0);
    // Focus far behind the kid blurs the kid; focus on the kid does not.
    let lens = |focus| Finish { lens: Some(Lens { f_stop: 1.4, focus }), ..Finish::default() };
    let sharp = diff(&plain, &shot(&mut state, RenderStyle::Original, &[lens(camera.distance)]));
    let soft = diff(&plain, &shot(&mut state, RenderStyle::Original, &[lens(4000.0)]));
    assert!(soft > sharp * 3.0, "in focus {sharp}, out of focus {soft}");
    if let Some(dir) = std::env::var_os("TOYBOX_SHOT_DIR").map(std::path::PathBuf::from) {
        for (name, style, f) in [
            ("plain", RenderStyle::Original, Finish::default()),
            ("soft", RenderStyle::Original, lens(4000.0)),
            ("graded", RenderStyle::Original, Finish { contrast: 0.5, warmth: 0.5, vignette: 0.8, grain: 0.6, ..Finish::default() }),
            ("strokes", RenderStyle::VanGogh, Finish::default()),
        ] {
            shot(&mut state, style, &[f]).save_png(&dir.join(format!("{name}.png"))).unwrap();
        }
    }
}

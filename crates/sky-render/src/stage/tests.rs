use super::*;
use sky_data::look::RenderStyleGroup;

/// Renders the kid through the real pipeline, which also compiles `avatar.wgsl`.
///
/// Set `SKY_SHOT` to a PNG path to keep the frame. `SKY_SHOT_ITEMS` (comma-separated item
/// names), `SKY_SHOT_STYLE` (style id), `SKY_SHOT_SIZE` (`chibi` or a height),
/// `SKY_SHOT_BREEZE`, `SKY_SHOT_CAM` (`yaw,pitch,distance[,target_y]`), `SKY_SHOT_FILL`,
/// `SKY_SHOT_GHOST` (an item name), `SKY_SHOT_ANIM` (a clip name) and `SKY_SHOT_HELD` (hold
/// the umbrella open) shape it.
#[test]
fn viewport_renders_headless() {
    let Some(root) = sky_data::testing::sky_root("viewport_renders_headless") else {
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
    for name in env("SKY_SHOT_ITEMS").unwrap_or_default().split(',') {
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
    let style = env("SKY_SHOT_STYLE")
        .and_then(|v| v.parse::<u32>().ok())
        .and_then(|id| RenderStyle::ALL.into_iter().find(|s| *s as u32 == id))
        .unwrap_or(RenderStyle::SkyOriginal);
    let size = match env("SKY_SHOT_SIZE").as_deref() {
        Some("chibi") => AvatarSize::chibi(),
        Some(h) => AvatarSize {
            height: h.parse().expect("height"),
            build: 0.0,
        },
        None => AvatarSize::default(),
    };
    let breeze = env("SKY_SHOT_BREEZE")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(0.0);
    let mut camera = OrbitCamera::default();
    if let Some(cam) = env("SKY_SHOT_CAM") {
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
    if let Some(fill) = env("SKY_SHOT_FILL").and_then(|v| v.parse::<f32>().ok()) {
        state.light_rig.fill = fill;
    }
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    if let Some(ghost) = env("SKY_SHOT_GHOST") {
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
    let anim_name = env("SKY_SHOT_ANIM").unwrap_or_else(|| "idleStand".to_string());
    let anim_entry = anim_lib
        .as_ref()
        .and_then(|lib| lib.all_entries.iter().find(|e| e.name == anim_name).cloned());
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
        1.3,
        false,
        0.0,
        true,
        0.5,
        true,
        1.3,
        AvatarSceneTransform::default(),
        &CustomPoseState {
            prop_in_hand: env("SKY_SHOT_HELD").is_some(),
            ..Default::default()
        },
        size,
        breeze,
        1.0,
        false,
    );
    let path = env("SKY_SHOT")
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
        ("SkyOriginal", "Sky Original"),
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
        ("SkyOriginal", RenderStyle::SkyOriginal),
        ("Sky (Original)", RenderStyle::SkyOriginal),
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
    assert_eq!(load("\"SomethingNew\""), RenderStyle::SkyOriginal);
    assert_eq!(load("null"), RenderStyle::SkyOriginal);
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
    let Some(root) = sky_data::testing::sky_root("captures_have_exact_size_and_background_modes") else {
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
            &[RenderStyle::SkyOriginal, RenderStyle::SpiderVerseComic, RenderStyle::PixelArt, RenderStyle::RetroCrt]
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
/// `SKY_SHEET_DIR` to keep it (and each frame); otherwise it only checks the styles differ.
#[test]
fn style_contact_sheet() {
    let Some(root) = sky_data::testing::sky_root("style_contact_sheet") else {
        return;
    };
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
    };
    let out_dir = std::env::var("SKY_SHEET_DIR").ok().map(std::path::PathBuf::from);
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut state = studio_state(&gpu, &catalog);
    let mut anim_lib = AnimLibrary::load(&root.join("data")).ok();
    let anim_entry = anim_lib
        .as_ref()
        .and_then(|lib| lib.all_entries.iter().find(|e| e.name == "idleStand").cloned());
    let mut camera = OrbitCamera::default();
    camera.apply_preset(crate::camera::CameraPreset::ThreeQuarter);
    let presets: Vec<LightingPreset> = match std::env::var("SKY_SHEET_LIGHTS").ok() {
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
fn mask_offset_seats_the_mesh_on_the_face() {
    let Some(root) = sky_data::testing::sky_root("mask_offset_seats_the_mesh_on_the_face") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    // Worn SkyKid masks already sit at face coordinates in their bind .mesh and should not
    // be doubly shifted up/deep by their hanging maskOffset fields.
    for item_name in [
        "CharSkyKid_Mask_Bandana",
        "CharSkyKid_Mask_FortuneSnake",
        "CharSkyKid_Mask_AP08Turtle",
        "CharSkyKid_Mask_ElderDawn",
        "CharSkyKid_Mask_ChildrenWhiteEyelash",
    ] {
        let item = catalog
            .items
            .iter()
            .find(|it| it.name == item_name)
            .unwrap_or_else(|| panic!("missing {item_name}"));
        let combine = OutfitCombine::from_items(&[(OutfitSlot::Mask, item)]);
        assert!(
            face_fit_from_items(OutfitSlot::Mask, &combine).is_none(),
            "{item_name} on SkyKid body should keep natural face .mesh coordinates"
        );
    }

    // Tall NPC bodies still apply spatial body mask_offset + mask_scale in bone-local space.
    let npc_body = catalog
        .items
        .iter()
        .find(|it| it.name == "NPC_CivilianMaleBody")
        .expect("NPC_CivilianMaleBody");
    let snake = catalog
        .items
        .iter()
        .find(|it| it.raw.mesh == "Mask_FortuneSnake")
        .expect("snake");
    let npc_combine =
        OutfitCombine::from_items(&[(OutfitSlot::Body, npc_body), (OutfitSlot::Mask, snake)]);
    let npc_fit = face_fit_from_items(OutfitSlot::Mask, &npc_combine).expect("npc fit");
    assert!(npc_fit.scale.x < 0.8);

    let glasses = catalog
        .items
        .iter()
        .find(|item| item.raw.mesh == "Face_BlueSunglasses")
        .expect("glasses");
    let glasses_only = OutfitCombine::from_items(&[(OutfitSlot::Face, glasses)]);
    assert!(
        face_fit_from_items(OutfitSlot::Face, &glasses_only).is_none(),
        "the shared [1, 1, 0] face offset is a per-axis weight for the mask's offset"
    );
    // A mask with its own offset carries the glasses with it.
    let pushed_mask = catalog
        .items
        .iter()
        .find(|it| {
            it.slot == OutfitSlot::Mask
                && it.raw.mask_offset.is_some_and(|o| Vec3::from(o).truncate().length() > 0.2)
        })
        .expect("mask with maskOffset");
    let both = OutfitCombine::from_items(&[
        (OutfitSlot::Mask, pushed_mask),
        (OutfitSlot::Face, glasses),
    ]);
    assert!(face_fit_from_items(OutfitSlot::Mask, &both).is_none());
    let carried = face_fit_from_items(OutfitSlot::Face, &both).expect("glasses follow mask");
    assert!(carried.offset.length() > 0.2);
}

#[test]
fn masks_and_face_items_follow_head_on_tilted_stances() {
    let Some(root) = sky_data::testing::sky_root("masks_and_face_items_follow_head_on_tilted_stances") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let mut anim_lib = AnimLibrary::load(&root.join("data")).expect("anims");
    let peek = anim_lib
        .curated_entries
        .iter()
        .find(|e| e.name == "peekEmoteLoopLv1")
        .cloned()
        .expect("peekEmoteLoopLv1");

    for (slot, item_name) in [
        (OutfitSlot::Mask, "CharSkyKid_Mask_Dragon"),
        (OutfitSlot::Face, "CharSkyKid_Face_AviatorMoth"),
    ] {
        let item = catalog
            .items
            .iter()
            .find(|it| it.raw.name == item_name)
            .expect("item");
        let mesh = load_mesh_file(catalog.resolve_mesh_path(&item.raw.mesh).expect("mesh"))
            .expect("load mesh");
        let combine = OutfitCombine::from_items(&[(slot, item)]);
        let fit = face_fit_from_items(slot, &combine);
        let (bind_pos, bind_norm) = compute_bind_adjusted_geometry(
            slot,
            item,
            &combine,
            &mesh,
            None,
            fit,
            is_character_rig(&mesh) && mesh_has_vertex_weights(&mesh),
        );
        let (skin, _) = anim_lib
            .sample_pose_matrices(&mesh.bones, &peek, 0.3, true, 0.3, true, 1.0)
            .expect("pose");
        let (posed, _) = skin_custom_vertices(&mesh, &bind_pos, &bind_norm, &skin);

        let head_i = find_head_driver_idx(&mesh.bones).expect("head bone");
        let chest_i = mesh
            .bones
            .iter()
            .position(|b| b.name == "M_chest")
            .expect("chest");
        let bind_center =
            bind_pos.iter().copied().sum::<Vec3>() / bind_pos.len().max(1) as f32;
        let posed_center = posed.iter().copied().sum::<Vec3>() / posed.len().max(1) as f32;
        let expected_head_center = skin[head_i].transform_point3(bind_center);
        let bad_chest_center = skin[chest_i].transform_point3(bind_center);

        assert!(
            posed_center.distance(expected_head_center) < 0.05,
            "{item_name} should follow M_head ({posed_center:?} vs {expected_head_center:?})"
        );
        assert!(
            posed_center.distance(bad_chest_center) > 1.0,
            "{item_name} stayed anchored to M_chest! ({posed_center:?} vs {bad_chest_center:?})"
        );
    }
}

#[test]
fn hat_clipping_params_transform_to_head_world_space() {
    let Some(root) = sky_data::testing::sky_root("hat_clipping_params_transform_to_head_world_space") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let mut anim_lib = AnimLibrary::load(&root.join("data")).expect("anims");
    let hat = catalog
        .items
        .iter()
        .find(|it| it.raw.name == "CharSkyKid_Horn_AP13AcornHat_01")
        .expect("acorn hat");
    let drv = hat
        .raw
        .clipping_params
        .as_ref()
        .expect("clippingParams")
        .driver_params
        .clone();
    assert!(has_nonzero_clip_driver(&drv));

    let hat_mesh =
        load_mesh_file(catalog.resolve_mesh_path(&hat.raw.mesh).expect("mesh")).expect("mesh");
    let idle = anim_lib
        .curated_entries
        .iter()
        .find(|e| e.name == "idleStand")
        .cloned()
        .expect("idleStand");
    let (_, posed_world) = anim_lib
        .sample_pose_matrices(&hat_mesh.bones, &idle, 0.0, false, 0.0, true, 1.0)
        .expect("pose");
    let cu = compute_clip_uniforms(&drv, &hat_mesh.bones, &posed_world, (1.0, Vec3::ZERO));
    assert!(cu.params[2] > 0.5, "clipping should be enabled");

    // A hat lifted and enlarged by a tall hair carries its clip planes with it.
    let lifted = compute_clip_uniforms(
        &drv,
        &hat_mesh.bones,
        &posed_world,
        (1.2, Vec3::new(2.0, 0.0, 0.0)),
    );
    assert!(lifted.origin_a[1] > cu.origin_a[1] + 1.5, "plane rises with the hat");
    assert!((lifted.origin_a[3] - cu.origin_a[3] * 1.44).abs() < 1e-3, "radius grows with the hat");

    let oa = Vec3::new(cu.origin_a[0], cu.origin_a[1], cu.origin_a[2]);
    let na = Vec3::new(cu.normal_a[0], cu.normal_a[1], cu.normal_a[2]);
    // In Sky world space, the acorn hat clip normal points roughly downward (-Y) so points ABOVE the plane (dot < 0) are clipped.
    let top_of_head = oa + Vec3::new(0.0, 1.0, 0.0);
    let below_brim = oa + Vec3::new(0.0, -1.0, 0.0);
    assert!(na.dot(top_of_head - oa) < 0.0, "crown inside hat must clip");
    assert!(na.dot(below_brim - oa) > 0.0, "hair below brim must survive");
}

#[test]
fn classic_pants_arms_and_spine_are_intact_in_idle_stand() {
    let Some(root) = sky_data::testing::sky_root("classic_pants_arms_and_spine_are_intact_in_idle_stand") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let mut anim_lib = AnimLibrary::load(&root.join("data")).expect("anims");
    let idle = anim_lib
        .curated_entries
        .iter()
        .find(|e| e.name == "idleStand")
        .cloned()
        .expect("idleStand");
    let body = catalog
        .items
        .iter()
        .find(|it| it.raw.name == "CharSkyKid_Body_ClassicShortPants")
        .expect("ClassicShortPants");
    let mesh = load_mesh_file(catalog.resolve_mesh_path(&body.raw.mesh).expect("mesh"))
        .expect("load mesh");
    let (skin, posed_world) = anim_lib
        .sample_pose_matrices(&mesh.bones, &idle, 0.0, false, 0.0, true, 1.0)
        .expect("pose");
    let (posed, _) = skin_custom_vertices(&mesh, &mesh.positions, &mesh.normals, &skin);

    // Verify upper-arm sleeve vertices did not collapse to a 0.001 point
    let arm_pts: Vec<Vec3> = mesh
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| p.x < -2.2 && p.x > -3.2 && p.y > 9.8)
        .map(|(i, _)| posed[i])
        .collect();
    assert!(!arm_pts.is_empty());
    let min_x = arm_pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let max_x = arm_pts.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_x - min_x > 0.4,
        "left upper arm collapsed! span x=[{min_x:.3}, {max_x:.3}]"
    );

    // Verify spine -> chest stays aligned along its upward bone axis (x_axis) without twist
    let spine_i = mesh.bones.iter().position(|b| b.name == "M_spine").unwrap();
    let chest_i = mesh.bones.iter().position(|b| b.name == "M_chest").unwrap();
    let spine_up = posed_world[spine_i].x_axis.truncate().normalize();
    let chest_up = posed_world[chest_i].x_axis.truncate().normalize();
    assert!(
        spine_up.dot(chest_up) > 0.95,
        "spine and chest should stay aligned, dot={}",
        spine_up.dot(chest_up)
    );
    // Chest skinning delta in idleStand should have small twist (X axis stays near +X)
    assert!(
        skin[chest_i].x_axis.x > 0.95,
        "chest should not be twisted in idleStand: {:?}",
        skin[chest_i].x_axis
    );
}

#[test]
fn anim_and_outfit_particles_and_lights_are_discovered() {
    let Some(root) = sky_data::testing::sky_root("anim_and_outfit_particles_and_lights_are_discovered") else {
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

    let mut fx = extract_outfit_fx(OutfitSlot::Face, antler, &antler_mesh, true);
    fx.extend(extract_outfit_fx(OutfitSlot::Wing, cape, &cape_mesh, true));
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
    assert!(pt_col[3] > 0.5, "expected active point light intensity, got {}", pt_col[3]);
}

#[test]
fn blended_wing_sorts_back_to_front_for_sheer_layers() {
    let Some(root) = sky_data::testing::sky_root("blended_wing_sorts_back_to_front_for_sheer_layers") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let mesh = load_mesh_file(
        catalog
            .resolve_mesh_path("Wing_AP30SpiritBird")
            .expect("Wing_AP30SpiritBird"),
    )
    .expect("mesh");
    let eye = Vec3::new(0.0, 9.0, 22.0);
    let mut sorted = Vec::new();
    sort_blended_indices(&mesh.positions, &mesh.indices, eye, &mut sorted);
    assert_eq!(sorted.len(), mesh.indices.len());
    let mut prev_dist = f32::INFINITY;
    for tri in sorted.as_chunks::<3>().0 {
        let c = (mesh.positions[tri[0] as usize]
            + mesh.positions[tri[1] as usize]
            + mesh.positions[tri[2] as usize])
            * (1.0 / 3.0);
        let d = c.distance_squared(eye);
        assert!(d <= prev_dist + 1e-4, "triangles must stay ordered back-to-front");
        prev_dist = d;
    }
}

/// World-space bounds of a worn prop with the default outfit on the bind-pose cape bone.
fn worn_prop_bounds(catalog: &AssetCatalog, bone: Mat4, prop_name: &str) -> (Vec3, Vec3, Mat4) {
    let item = catalog
        .items
        .iter()
        .find(|it| it.name == prop_name)
        .unwrap_or_else(|| panic!("missing {prop_name}"));
    let mesh = load_mesh_file(
        catalog
            .resolve_mesh_path(&item.raw.mesh)
            .unwrap_or_else(|| panic!("mesh of {prop_name}")),
    )
    .expect("prop mesh");
    let combine = OutfitCombine::from_items(&[(OutfitSlot::Prop, item)]);
    let xf = prop_world_matrix(bone, &combine);
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for &p in &mesh.positions {
        let wp = xf.transform_point3(p);
        lo = lo.min(wp);
        hi = hi.max(wp);
    }
    (lo, hi, xf)
}

#[test]
fn worn_props_follow_the_game_attachment() {
    let Some(root) = sky_data::testing::sky_root("worn_props_follow_the_game_attachment") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let wing = load_mesh_file(
        catalog
            .resolve_mesh_path("Wing_AP11GreenCoat")
            .expect("wing"),
    )
    .expect("wing mesh");
    let mount = measure_cape_mount(Some(&wing));
    let bone = mount.bone_bind;
    assert!(
        (bone.w_axis.truncate() - default_cape_bone().w_axis.truncate()).length() < 0.2,
        "fallback cape bone should match the rig"
    );

    // The chair preset has no rotation: seat up along the back, backrest out behind the cape.
    let (lo, hi, xf) = worn_prop_bounds(&catalog, bone, "CharSkyKid_Prop_Table");
    let up = xf.transform_vector3(Vec3::Y);
    let out = xf.transform_vector3(Vec3::Z);
    assert!(up.y > 0.9 && out.z > 0.9, "chair axes up {up:?} out {out:?}");
    assert!(lo.z > -0.5, "chair stays behind the body, lo {lo:?}");
    assert!(hi.y < 14.5 && lo.y > 4.0, "chair hangs on the back, lo {lo:?} hi {hi:?}");

    // Every back prop in the closet lands near the back, at a size a kid can carry.
    let mut checked = 0;
    for item in catalog.items.iter().filter(|it| {
        it.slot == OutfitSlot::Prop && it.raw.in_closet && it.raw.shows_on_back()
    }) {
        let Some(path) = catalog.resolve_mesh_path(&item.raw.mesh) else {
            continue;
        };
        let Ok(mesh) = load_mesh_file(path) else {
            continue;
        };
        if mesh.positions.is_empty() || (is_character_rig(&mesh) && mesh_has_vertex_weights(&mesh)) {
            continue;
        }
        let (lo, hi, _) = worn_prop_bounds(&catalog, bone, &item.name);
        let center = (lo + hi) * 0.5;
        let size = (hi - lo).max_element();
        if std::env::var("SKY_DEBUG_PROPS").is_ok() {
            eprintln!(
                "{:<44} mesh {:<34} size {:>6.2} center ({:>6.2},{:>6.2},{:>6.2})",
                item.name, item.raw.mesh, size, center.x, center.y, center.z
            );
        }
        checked += 1;
    }
    assert!(checked > 100, "expected many back props, got {checked}");

    // Placeable props are drawn with their placeable mesh, not the placeholder sack.
    let brazier = catalog
        .items
        .iter()
        .find(|it| it.name == "CharSkyKid_Prop_AP05Brazier_01")
        .expect("brazier");
    assert_eq!(brazier.raw.mesh, "Prop_Brazier2");
    let (b_lo, b_hi, _) = worn_prop_bounds(&catalog, bone, "CharSkyKid_Prop_AP05Brazier_01");
    let b_size = (b_hi - b_lo).max_element();
    assert!(b_size > 0.5 && b_size < 9.0, "brazier on the back, size {b_size}");

    // Body, cape, hair and necklace presets add to the prop's own offset.
    let prop = catalog
        .items
        .iter()
        .find(|it| it.name == "CharSkyKid_Prop_Table")
        .expect("chair");
    let cape_with_offset = catalog
        .items
        .iter()
        .find(|it| it.slot == OutfitSlot::Wing && it.raw.prop_offset.is_some())
        .expect("cape with propOffset");
    let alone = OutfitCombine::from_items(&[(OutfitSlot::Prop, prop)]);
    let with_cape = OutfitCombine::from_items(&[
        (OutfitSlot::Wing, cape_with_offset),
        (OutfitSlot::Prop, prop),
    ]);
    let shift = with_cape.prop_offset - alone.prop_offset;
    assert!(
        (shift - Vec3::from(cape_with_offset.raw.prop_offset.unwrap())).length() < 1e-4,
        "cape propOffset adds to the prop"
    );

    // The prop rides the posed cape root bone.
    let (_, mut posed_world) = compute_pose_matrices(&wing.bones, AvatarPose::RelaxedIdle, 0.0);
    let cape_i = wing
        .bones
        .iter()
        .position(|b| b.name == "M_WingBRoot")
        .expect("M_WingBRoot");
    let rest = prop_world_matrix(posed_world[cape_i], &alone).w_axis.truncate();
    let mut custom = CustomPoseState::default();
    custom.enabled = true;
    custom.bone_euler_deg.insert("M_WingBRoot".into(), [35.0, 0.0, 0.0]);
    apply_custom_bone_overrides(&wing.bones, &mut posed_world, &custom);
    let swung = prop_world_matrix(posed_world[cape_i], &alone).w_axis.truncate();
    assert!((swung - rest).length() > 0.35, "cape bone rotation should move the prop");
}

#[test]
fn umbrellas_hang_folded_on_the_back() {
    let Some(root) = sky_data::testing::sky_root("umbrellas_hang_folded_on_the_back") else {
        return;
    };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let width = |pts: &[Vec3]| {
        let (lo, hi) = pts
            .iter()
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), &p| (l.min(p), h.max(p)));
        (hi.x - lo.x).max(hi.z - lo.z)
    };
    let mut checked = 0;
    for item in catalog.items.iter().filter(|it| {
        it.slot == OutfitSlot::Prop && it.raw.in_closet && it.raw.shows_on_back() && it.raw.stays_closed_on_back()
    }) {
        let Some(path) = catalog.resolve_mesh_path(&item.raw.mesh) else { continue };
        let mesh = load_mesh_file(path).expect("umbrella mesh");
        let combine = OutfitCombine::from_items(&[(OutfitSlot::Prop, item)]);
        let (pos, _) =
            compute_bind_adjusted_geometry(OutfitSlot::Prop, item, &combine, &mesh, None, None, false);
        assert!(width(&pos) < 6.0, "{} hangs open, {:.1} wide", item.name, width(&pos));
        checked += 1;
    }
    assert!(checked >= 8, "expected the closet umbrellas, got {checked}");
    // The Fortune umbrella's mesh stores the canopy open.
    let fortune = load_mesh_file(catalog.resolve_mesh_path("Prop_FortuneUmbrella").unwrap()).unwrap();
    assert!(width(&fortune.positions) > 15.0);
}

#[test]
fn umbrellas_ride_behind_the_back_and_open_above_the_head() {
    let Some(root) = sky_data::testing::sky_root("umbrellas_ride_behind_the_back_and_open_above_the_head")
    else {
        return;
    };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut lib = AnimLibrary::load(&root.join("data")).expect("anims");
    let mesh_of = |name: &str| load_mesh_file(catalog.resolve_mesh_path(name).expect(name)).expect(name);
    let bounds = |pts: &[Vec3]| {
        pts.iter()
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), &p| (l.min(p), h.max(p)))
    };

    // The clip marks come from AnimationList.dat, 0-based.
    let umbrella = catalog.items.iter().find(|it| it.raw.mesh == "Prop_Umbrella" && it.raw.in_closet);
    let marks = umbrella.and_then(|it| it.prop_clip).expect("Prop_Umbrella clip marks");
    assert_eq!((marks.open_hold, marks.closed_hold), (Some(29), Some(48)));

    let body_item = catalog
        .items
        .iter()
        .find(|it| it.name == "CharSkyKid_Body_ClassicShortPants")
        .expect("body");
    let body = mesh_of(&body_item.raw.mesh);
    let wing = mesh_of("Wing_AP11GreenCoat");
    let (_, body_world) = compute_pose_matrices(&body.bones, AvatarPose::RelaxedIdle, 0.0);
    let (_, wing_world) = compute_pose_matrices(&wing.bones, AvatarPose::RelaxedIdle, 0.0);
    let bone_pos = |name: &str| {
        let i = body.bones.iter().position(|b| b.name == name).expect(name);
        body_world[i].w_axis.truncate()
    };
    let head = bone_pos("M_head");
    let chest = bone_pos("M_chest");
    let cape = wing_world[wing.bones.iter().position(|b| b.name == "M_WingBRoot").unwrap()];

    // The hold stance: both fists on the shaft in front of the chest.
    let hold = lib
        .all_entries
        .iter()
        .find(|e| e.name == "umbrellaHoldPose")
        .cloned()
        .expect("umbrellaHoldPose");
    let (_, hold_world, _) = lib
        .sample_pose_and_frame(&body.bones, &hold, 0.0, true, 0.0, false, 1.0)
        .expect("hold pose");
    let hand_i = body.bones.iter().position(|b| b.name == HELD_PROP_BONES[0]).expect("R_handAUX");
    let hand = hold_world[hand_i];

    let mut checked = 0;
    for item in catalog.items.iter().filter(|it| {
        it.slot == OutfitSlot::Prop && it.raw.in_closet && it.raw.shows_on_back() && it.raw.stays_closed_on_back()
    }) {
        let mesh = mesh_of(&item.raw.mesh);
        let combine = OutfitCombine::from_items(&[(OutfitSlot::Prop, item)]);
        // Folded with the clip's held close (`umbrellaCloseHold`).
        assert_eq!(item.folded_frame(), 48, "{}", item.name);
        let skin = folded_prop_skin(OutfitSlot::Prop, item, &mesh).expect("folded skin");
        let (folded, _) = skin_custom_vertices(&mesh, &mesh.positions, &mesh.normals, &skin);

        // Stowed: on the back, clear of the head, nothing poking out in front of the chest.
        let xf = folded_prop_world_matrix(cape, &combine);
        let world: Vec<Vec3> = folded.iter().map(|&p| xf.transform_point3(p)).collect();
        let (lo, hi) = bounds(&world);
        let mean = world.iter().copied().sum::<Vec3>() / world.len() as f32;
        let in_head = world.iter().filter(|p| p.distance(head) < 1.6).count();
        eprintln!(
            "{:<40} lo {:>6.2?} hi {:>6.2?} mean {:>6.2?} head {} / {}",
            item.name, lo, hi, mean, in_head, world.len()
        );
        assert!(mean.z > chest.z + 0.8, "{} not behind the back: mean {mean:?}", item.name);
        assert!(lo.z > chest.z - 1.0, "{} pokes through the chest: lo {lo:?}", item.name);
        assert!(in_head * 50 < world.len(), "{} runs through the head", item.name);
        assert!((mean.x - chest.x).abs() < 3.0 && mean.y < head.y, "{} off the back: {mean:?}", item.name);

        // Held open: a wide canopy above the head, centred over the fist.
        let held = held_prop_geometry(item, &mesh).expect("umbrellas can be held open");
        assert_eq!(held.hold_anim.as_deref().map(|s| s.contains("HoldPose")), Some(true));
        let xf = held_prop_world_matrix(hand, &combine);
        let world: Vec<Vec3> = held.positions.iter().map(|&p| xf.transform_point3(p)).collect();
        let (lo, hi) = bounds(&world);
        let canopy: Vec<Vec3> = world.iter().copied().filter(|p| p.y > head.y + 1.0).collect();
        let (clo, chi) = bounds(&canopy);
        let centre = (clo + chi) * 0.5;
        let grip = hand.w_axis.truncate();
        eprintln!(
            "{:<40} held lo {:>6.2?} hi {:>6.2?} canopy {} centre {:>6.2?} hand {:>6.2?}",
            item.name, lo, hi, canopy.len(), centre, grip
        );
        assert!((chi.x - clo.x).min(chi.z - clo.z) > 8.0, "{} canopy not open", item.name);
        assert!(hi.y > head.y + 4.0, "{} canopy not above the head", item.name);
        assert!(
            glam::Vec2::new(centre.x - grip.x, centre.z - grip.z).length() < 3.0,
            "{} canopy not over the hand",
            item.name
        );
        assert!(lo.y < grip.y + 1.0, "{} handle not in the fist", item.name);
        checked += 1;
    }
    assert!(checked >= 8, "expected the closet umbrellas, got {checked}");

    // The hold stance only replaces the arms, re-rooted on the current chest.
    let mut posed = body_world.clone();
    graft_hold_arms(&body.bones, &mut posed, &hold_world);
    for (i, b) in body.bones.iter().enumerate() {
        if matches!(b.name.as_str(), "M_head" | "M_chest" | "L_hip" | "R_hip") {
            assert_eq!(posed[i], body_world[i], "{} moved", b.name);
        }
    }
    let rel = |w: &[Mat4], i: usize| w[body.bones[i].parent.unwrap()].inverse() * w[i];
    assert!(rel(&posed, hand_i).abs_diff_eq(rel(&hold_world, hand_i), 1e-3));
}

/// An umbrella held open while a clip swings the arm (a wave, a cheer) stays like the game's:
/// handle in the fist, shaft near upright, canopy above the hand, no jumps between frames.
#[test]
fn held_umbrella_stays_upright_while_the_arm_moves() {
    let Some(root) = sky_data::testing::sky_root("held_umbrella_stays_upright_while_the_arm_moves") else {
        return;
    };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut lib = AnimLibrary::load(&root.join("data")).expect("anims");
    let item = catalog
        .items
        .iter()
        .find(|it| it.raw.mesh == "Prop_Umbrella" && it.raw.in_closet)
        .expect("Prop_Umbrella");
    let mesh = load_mesh_file(catalog.resolve_mesh_path(&item.raw.mesh).unwrap()).unwrap();
    let held = held_prop_geometry(item, &mesh).expect("umbrellas can be held open");
    let combine = OutfitCombine::from_items(&[(OutfitSlot::Prop, item)]);
    let body_item = catalog
        .items
        .iter()
        .find(|it| it.name == "CharSkyKid_Body_ClassicShortPants")
        .expect("body");
    let body = load_mesh_file(catalog.resolve_mesh_path(&body_item.raw.mesh).unwrap()).unwrap();
    let hand_i = body.bones.iter().position(|b| b.name == HELD_PROP_BONES[0]).expect("R_handAUX");
    let head_i = body.bones.iter().position(|b| b.name == "M_head").expect("M_head");
    // The canopy: the far end of the shaft, in prop space.
    let tip_y = held.positions.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    let canopy: Vec<Vec3> = held.positions.iter().copied().filter(|p| p.y > tip_y * 0.6).collect();
    assert!(!canopy.is_empty());

    let mut checked = Vec::new();
    for name in ["armWaveEmoteLoopLv1", "cheerEmote_2", "waveLarge", "wave"] {
        let Some(entry) = lib.all_entries.iter().find(|e| e.name == name).cloned() else {
            continue;
        };
        let frames = 48;
        let mut prev_shaft: Option<Vec3> = None;
        let mut prev_grip: Option<Vec3> = None;
        let mut raised = false;
        let mut grip_off_max = 0.0f32;
        for f in 0..=frames {
            let t = f as f32 / frames as f32;
            let (_, world, _) = lib
                .sample_pose_and_frame(&body.bones, &entry, 0.0, true, t, entry.is_loop, 1.0)
                .expect("pose");
            let hand = world[hand_i];
            let grip_pos = hand.w_axis.truncate();
            raised |= grip_pos.y > world[head_i].w_axis.y;
            let grip = (bone_axes(hand) * Mat3::from_rotation_x(-std::f32::consts::FRAC_PI_2) * Vec3::Y).normalize();
            grip_off_max = grip_off_max.max(grip.angle_between(Vec3::Y).to_degrees());

            let xf = held_prop_world_matrix(hand, &combine);
            // The handle's root stays in the fist.
            assert!(xf.transform_point3(Vec3::ZERO).distance(grip_pos) < 1e-3, "{name} t={t}: handle left the fist");
            let shaft = xf.transform_vector3(Vec3::Y).normalize();
            let tilt = shaft.angle_between(Vec3::Y).to_degrees();
            assert!(tilt <= HELD_PROP_MAX_TILT_DEG + 0.1, "{name} t={t}: shaft {tilt:.1}° off vertical");
            let centre = canopy.iter().map(|&p| xf.transform_point3(p)).sum::<Vec3>() / canopy.len() as f32;
            assert!(centre.y > grip_pos.y + tip_y * 0.5, "{name} t={t}: canopy not above the hand ({centre:?} vs {grip_pos:?})");
            // No popping: the shaft turns no faster than the hand does (plus a little).
            if let (Some(ps), Some(pg)) = (prev_shaft, prev_grip) {
                let ds = shaft.angle_between(ps).to_degrees();
                let dg = grip.angle_between(pg).to_degrees();
                assert!(ds <= dg + 0.5, "{name} t={t}: shaft jumped {ds:.1}° while the grip turned {dg:.1}°");
            }
            prev_shaft = Some(shaft);
            prev_grip = Some(grip);
        }
        eprintln!("{name}: hand above head {raised}, grip up to {grip_off_max:.0}° off vertical");
        if raised && grip_off_max > 45.0 {
            checked.push(name);
        }
    }
    assert!(checked.len() >= 2, "expected two arm-raising emotes that swing the grip, got {checked:?}");

    // The lean is smooth and bounded for every grip direction, including straight down.
    let mut prev = held_shaft_direction(Vec3::Y);
    for i in 1..=720 {
        let a = (i as f32 * 0.25).to_radians();
        let grip = Vec3::new(a.sin() * 0.8, a.cos(), a.sin() * 0.6).normalize();
        let shaft = held_shaft_direction(grip);
        assert!(shaft.angle_between(Vec3::Y).to_degrees() <= HELD_PROP_MAX_TILT_DEG + 1e-3);
        assert!(shaft.angle_between(prev).to_degrees() < 1.0, "lean jumped at {i}");
        prev = shaft;
    }
}

#[test]
fn placeholder_bones_fall_back_to_the_body_rig() {
    let Some(root) = sky_data::testing::sky_root("placeholder_bones_fall_back_to_the_body_rig") else {
        return;
    };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let load = |name: &str| {
        let it = catalog.items.iter().find(|it| it.name == name).expect(name);
        (it, load_mesh_file(catalog.resolve_mesh_path(&it.raw.mesh).unwrap()).unwrap())
    };
    let (_, body) = load("CharSkyKid_Body_ClassicShortPants");
    let (mic, mic_mesh) = load("CharSkyKid_Horn_TuneBandMic_White");
    // The mic skins to M_hairCenterAUX only; its M_neckTop is an identity placeholder.
    let neck = mic_mesh.bones.iter().find(|b| b.name == "M_neckTop").unwrap();
    assert!(neck.bind_world().is_none());
    let body_neck = body.bones.iter().find(|b| b.name == "M_neckTop").unwrap().inv_bind.inverse();
    assert_eq!(bind_of(&["M_neckTop"], &mic_mesh, Some(&body)), Some(body_neck));

    // A hair offset from the outfit moves the mic along the neck's axes, not the world's.
    let mut combine = OutfitCombine::from_items(&[(OutfitSlot::Horn, mic)]);
    combine.hair_offset = Vec3::new(1.0, 0.0, 0.0);
    let (pos, _) =
        compute_bind_adjusted_geometry(OutfitSlot::Horn, mic, &combine, &mic_mesh, Some(&body), None, true);
    let shift = pos[0] - mic_mesh.positions[0];
    let want = Quat::from_mat4(&body_neck).normalize() * Vec3::X;
    assert!(shift.distance(want) < 1e-3, "shift {shift:?} vs neck-local {want:?}");
}

#[test]
fn hats_take_the_hair_preset_and_hair_ignores_its_own() {
    let Some(root) = sky_data::testing::sky_root("hats_take_the_hair_preset_and_hair_ignores_its_own") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let hair = catalog
        .items
        .iter()
        .find(|it| {
            it.slot == OutfitSlot::Hair
                && it.raw.hair_scale.is_some_and(|s| (s.as_vec3()[0] - 1.0).abs() > 0.05)
        })
        .expect("hair with hairScale");
    let hat = catalog
        .items
        .iter()
        .find(|it| it.slot == OutfitSlot::Hat && it.raw.hair_offset == Some([1.0, 1.0, 0.0]))
        .expect("hat with weights");
    let c = OutfitCombine::from_items(&[(OutfitSlot::Hair, hair), (OutfitSlot::Hat, hat)]);
    assert_eq!(c.hair_scale, 1.0, "hair keeps its authored size");
    assert_eq!(c.hair_offset, Vec3::ZERO);
    let hair_scale = hair.raw.hair_scale.unwrap().as_vec3()[0];
    assert!((c.hat_scale - hair_scale).abs() < 1e-5, "hat takes the hair's scale");
    let own = Vec3::from(hair.raw.hair_offset.unwrap_or([0.0; 3]));
    assert!((c.hat_offset - own * Vec3::new(1.0, 1.0, 0.0)).length() < 1e-5);

    let hair_mesh =
        load_mesh_file(catalog.resolve_mesh_path(&hair.raw.mesh).expect("hair mesh")).expect("m");
    let (pos, _) =
        compute_bind_adjusted_geometry(OutfitSlot::Hair, hair, &c, &hair_mesh, None, None, true);
    assert_eq!(pos, hair_mesh.positions, "hair vertices stay where the mesh puts them");
}

#[test]
fn size_values_follow_sky_scaling() {
    use sky_data::kid::pose::{AvatarSize, apply_body_build};
    let Some(root) = sky_data::testing::sky_root("size_values_follow_sky_scaling") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let body = &catalog.items[catalog.default_equipped()[&OutfitSlot::Body]];
    let mesh = load_mesh_file(catalog.resolve_mesh_path(&body.raw.mesh).expect("body")).expect("m");
    assert!((AvatarSize { height: 2.0, build: 0.0 }.uniform_scale() - 1.36).abs() < 1e-5);
    assert!((AvatarSize::chibi().uniform_scale() - 0.64).abs() < 1e-5);

    let head_i = mesh.bones.iter().position(|b| b.name == "M_head").expect("M_head");
    let foot_i = mesh.bones.iter().position(|b| b.name == "L_foot").expect("L_foot");
    let (_, base) = compute_pose_matrices(&mesh.bones, AvatarPose::TPose, 0.0);
    let mut chibi = base.clone();
    let skin = apply_body_build(&mesh.bones, &mut chibi, AvatarSize::chibi().build);
    assert_eq!(skin.len(), mesh.bones.len());
    let base_head = base[head_i].w_axis.y;
    let chibi_head = chibi[head_i].w_axis.y;
    assert!(
        chibi_head < base_head * 0.85 && chibi_head > base_head * 0.55,
        "chibi build shortens the kid, head {base_head} -> {chibi_head}"
    );
    assert!(
        (chibi[foot_i].w_axis.y - base[foot_i].w_axis.y).abs() < 0.9,
        "feet stay near the ground: {} -> {}",
        base[foot_i].w_axis.y,
        chibi[foot_i].w_axis.y
    );
    let mut tall = base.clone();
    apply_body_build(&mesh.bones, &mut tall, 2.0);
    assert!(tall[head_i].w_axis.y > base_head * 1.1);
    if std::env::var("SKY_DEBUG_PROPS").is_ok() {
        for (i, b) in mesh.bones.iter().enumerate() {
            eprintln!("bone {i:>3} {:<22} parent {:?}", b.name, b.parent);
        }
    }
}

#[test]
fn custom_pose_overrides_cascade_down_skeleton() {
    let Some(root) = sky_data::testing::sky_root("custom_pose_overrides_cascade_down_skeleton") else {
        return;
    };
    let root = root.as_path();
    let catalog = AssetCatalog::load(root).expect("catalog");
    let body = &catalog.items[catalog.default_equipped()[&OutfitSlot::Body]];
    let mesh = load_mesh_file(catalog.resolve_mesh_path(&body.raw.mesh).expect("body")).expect("m");

    let (_, mut base_world) = compute_pose_matrices(&mesh.bones, AvatarPose::RelaxedIdle, 0.0);
    let wrist_i = mesh.bones.iter().position(|b| b.name == "L_hand").expect("L_hand");
    let arm_i = mesh.bones.iter().position(|b| b.name == "L_armRoot").expect("L_armRoot");
    let before_wrist = base_world[wrist_i].w_axis.truncate();
    let before_arm = base_world[arm_i].w_axis.truncate();

    let mut custom = CustomPoseState::default();
    custom.enabled = true;
    custom.bone_euler_deg.insert("L_armRoot".into(), [45.0, 20.0, -30.0]);
    custom.hip_offset = [1.5, 0.4, -0.5];
    let skin = apply_custom_bone_overrides(&mesh.bones, &mut base_world, &custom);
    assert_eq!(skin.len(), mesh.bones.len());
    let after_arm = base_world[arm_i].w_axis.truncate();
    let after_wrist = base_world[wrist_i].w_axis.truncate();
    assert!((after_arm - before_arm).length() > 1.0, "hip offset shifts arm origin");
    assert!((after_wrist - before_wrist).length() > 1.5, "arm rotation cascades to wrist");
}

/// Moving a placed prop only rewrites its model matrix; custom-path meshes go through the
/// mesh cache; a mirrored placement exports with flipped winding and no textures when asked.
#[test]
fn map_parts_reuse_on_transform_and_mirror_export() {
    let Some(root) = sky_data::testing::sky_root("map_parts_reuse_on_transform") else {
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
        RenderStyle::SkyOriginal,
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
    let Some(root) = sky_data::testing::sky_root("builtin_set_pieces_keep_clear_of_the_kids") else {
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
    let Some(root) = sky_data::testing::sky_root("finish_pass") else { return };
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
            fade: None,
            avatar_xf: AvatarSceneTransform::default(),
            custom_pose: &pose,
            size: AvatarSize::default(),
            wind: None,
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
    let plain = shot(&mut state, RenderStyle::SkyOriginal, &[Finish::default()]);
    let mean = |i: &CapturedImage| i.rgba.iter().map(|b| *b as f64).sum::<f64>() / i.rgba.len() as f64;
    let diff = |a: &CapturedImage, b: &CapturedImage| {
        a.rgba.iter().zip(&b.rgba).map(|(x, y)| (*x as f64 - *y as f64).abs()).sum::<f64>() / a.rgba.len() as f64
    };
    // Kept, then nothing of the new picture laid over it: the kept one, unchanged.
    let kept = shot(
        &mut state,
        RenderStyle::SkyOriginal,
        &[Finish { keep: true, ..Finish::default() }, Finish { over: Some(0.0), exposure: 1.5, ..Finish::default() }],
    );
    assert!(diff(&plain, &kept) < 0.5, "kept picture changed by {}", diff(&plain, &kept));
    let white = shot(&mut state, RenderStyle::SkyOriginal, &[Finish { dip: Some((1.0, 1.0)), ..Finish::default() }]);
    assert!(white.rgba.iter().all(|b| *b >= 254));
    let half = shot(&mut state, RenderStyle::SkyOriginal, &[Finish { dip: Some((0.0, 0.5)), ..Finish::default() }]);
    assert!(mean(&half) < mean(&plain) && mean(&half) > 60.0);
    // Focus far behind the kid blurs the kid; focus on the kid does not.
    let lens = |focus| Finish { lens: Some(Lens { f_stop: 1.4, focus }), ..Finish::default() };
    let sharp = diff(&plain, &shot(&mut state, RenderStyle::SkyOriginal, &[lens(camera.distance)]));
    let soft = diff(&plain, &shot(&mut state, RenderStyle::SkyOriginal, &[lens(4000.0)]));
    assert!(soft > sharp * 3.0, "in focus {sharp}, out of focus {soft}");
    if let Some(dir) = std::env::var_os("SKY_SHOT_DIR").map(std::path::PathBuf::from) {
        for (name, style, f) in [
            ("plain", RenderStyle::SkyOriginal, Finish::default()),
            ("soft", RenderStyle::SkyOriginal, lens(4000.0)),
            ("graded", RenderStyle::SkyOriginal, Finish { contrast: 0.5, warmth: 0.5, vignette: 0.8, grain: 0.6, ..Finish::default() }),
            ("strokes", RenderStyle::VanGogh, Finish::default()),
        ] {
            shot(&mut state, style, &[f]).save_png(&dir.join(format!("{name}.png"))).unwrap();
        }
    }
}

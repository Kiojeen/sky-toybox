//! Items that the game draws with a second piece: the strokes of the Starry scarf and mask, the ears of two hairs.

use super::*;

/// Blue pixels of the frame: the brush strokes are cyan and ultramarine, nothing else in the studio is.
fn blue_pixels(path: &std::path::Path) -> usize {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("frame")));
    let mut reader = decoder.read_info().expect("png");
    let mut buf = vec![0; reader.output_buffer_size().expect("size")];
    reader.next_frame(&mut buf).expect("pixels");
    buf.chunks(4).filter(|p| p[2] > 150 && p[0] < 90 && p[2] as i32 - p[1] as i32 > 20).count()
}

#[test]
fn starry_pieces_bring_their_strokes_and_hairs_their_ears() {
    let Some(root) = data::testing::game_root("starry_pieces_bring_their_strokes_and_hairs_their_ears") else {
        return;
    };
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping the headless render");
        return;
    };
    let catalog = AssetCatalog::load(root.as_path()).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, [360, 450]);
    let find = |name: &str| catalog.items.iter().find(|it| it.name == name).unwrap_or_else(|| panic!("missing {name}"));
    let mut anim_lib = AnimLibrary::load(&root.join("data")).ok();
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);

    let mut camera = OrbitCamera::default();
    let mut blue_with = |state: &mut AvatarRenderState, name: Option<&str>, cam: [f32; 4]| {
        let mut equipped = catalog.default_equipped();
        if let Some(item) = name.map(find) {
            equipped.insert(item.slot, item.id);
        }
        // The dye of the item must not reach its strokes.
        let primary = HashMap::from([(OutfitSlot::Neck, [1.0, 0.0, 0.0])]);
        state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &primary, &HashMap::new());
        (camera.yaw, camera.pitch, camera.distance, camera.target.y) = (cam[0], cam[1], cam[2], cam[3]);
        state.render(
            &gpu.device, &gpu.queue, &camera, LightingPreset::StudioNeutral, RenderStyle::Original, &preset.atmosphere,
            AvatarPose::RelaxedIdle, anim_lib.as_mut(), None, 1.3, false, 0.0, true, 0.5, true, 1.3,
            AvatarSceneTransform::default(), &CustomPoseState::default(), AvatarSize::default(), 0.0, 1.0, false,
        );
        let path = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tests/overlay.png"));
        state.save_screenshot_png(&gpu.device, &gpu.queue, &path, false).expect("frame");
        blue_pixels(&path)
    };

    let body = [0.5, 0.3, 25.0, 9.0];
    let plain = blue_with(&mut state, None, body);
    let scarf = blue_with(&mut state, Some("CharSkyKid_Neck_AP31Starry"), body);
    assert!(plain < 50, "{plain} blue pixels on the plain kid");
    assert!(scarf > plain + 800, "the scarf shows {scarf} blue pixels, the plain kid {plain}");
    let names: Vec<_> = state.avatars[0].parts.iter().map(|p| p.item_name.as_str()).collect();
    let at = names.iter().position(|n| *n == "CharSkyKid_Neck_AP31Starry").expect("scarf");
    assert_eq!(names[at + 1], "CharSkyKid_Neck_AP31StarryStrokes", "the strokes follow the scarf");
    let strokes = &state.avatars[0].parts[at + 1];
    assert_eq!(strokes.primary_dye[3], 0.0, "the strokes keep their own colours");

    let face = [0.2, 0.0, 8.0, 13.2];
    let plain_face = blue_with(&mut state, None, face);
    let mask = blue_with(&mut state, Some("CharSkyKid_Mask_AP31Starry"), face);
    assert!(mask > plain_face + 300, "the mask shows {mask} blue pixels, the plain face {plain_face}");

    for (hair, ears) in [("CharSkyKid_Hair_MischiefCat", "CharSkyKid_Hair_MischiefCatEars"), ("CharSkyKid_Hair_IvoryHat", "CharSkyKid_Hair_IvoryHatEars")] {
        let mut equipped = catalog.default_equipped();
        equipped.insert(OutfitSlot::Hair, find(hair).id);
        state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
        let names: Vec<_> = state.avatars[0].parts.iter().filter(|p| p.slot == OutfitSlot::Hair).map(|p| p.item_name.as_str()).collect();
        assert_eq!(names, [hair, ears]);
    }
}

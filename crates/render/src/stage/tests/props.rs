//! Props worn as placeables are coloured the way the game colours them: the first texture at the
//! first set of texture coordinates, the second at the fourth, one times the other.

use super::*;

/// The frame of `item` on the back of the default kid, seen from behind.
fn behind(gpu: &egui_wgpu::RenderState, catalog: &AssetCatalog, item: Option<usize>) -> CapturedImage {
    let mut state = AvatarRenderState::new(gpu);
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, catalog, &preset, &[]);
    let mut equipped = catalog.default_equipped();
    if let Some(id) = item {
        equipped.insert(OutfitSlot::Prop, id);
    }
    state.sync_outfit(&gpu.device, &gpu.queue, catalog, &equipped, &HashMap::new(), &HashMap::new());
    let camera = OrbitCamera { yaw: 3.14, pitch: 0.3, distance: 30.0, target: Vec3::new(0.0, 12.0, 0.0), ..Default::default() };
    let req = CaptureRequest { width: 400, height: 500, supersample: 1, background: Some(BackgroundMode::Solid { color: [0.2, 0.2, 0.2] }) };
    state
        .capture_with(gpu, req, |s| render_kid(s, gpu, RenderStyle::Original, LightingPreset::StudioNeutral, &camera, false))
        .expect("capture")
}

/// How rough the prop looks: the mean step in brightness between neighbouring pixels that both
/// belong to it (they differ from the same kid without it), and how much of it is strongly orange.
/// A flat-lit surface steps little; a ramp strip stretched over the mesh in stripes steps a lot.
fn roughness(with: &CapturedImage, without: &CapturedImage) -> (f32, f32) {
    let on = |i: usize| (0..3).any(|c| with.rgba[i * 4 + c].abs_diff(without.rgba[i * 4 + c]) > 24);
    let luma = |i: usize| 0.3 * with.rgba[i * 4] as f32 + 0.59 * with.rgba[i * 4 + 1] as f32 + 0.11 * with.rgba[i * 4 + 2] as f32;
    let (w, h) = (with.width as usize, with.height as usize);
    let (mut step, mut pairs, mut orange, mut covered) = (0.0f64, 0u64, 0u64, 0u64);
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            let i = y * w + x;
            if !on(i) {
                continue;
            }
            covered += 1;
            let p = [with.rgba[i * 4], with.rgba[i * 4 + 1], with.rgba[i * 4 + 2]];
            if p[0] > 150 && p[0] as f32 > 1.8 * p[2] as f32 && p[1] > 60 {
                orange += 1;
            }
            for j in [i + 1, i + w] {
                if on(j) {
                    step += (luma(i) - luma(j)).abs() as f64;
                    pairs += 1;
                }
            }
        }
    }
    assert!(covered > 300, "the prop covers {covered} pixels");
    ((step / pairs.max(1) as f64) as f32, orange as f32 / covered as f32)
}

/// The prop the way it looked before the second texture was kept apart: that texture alone, at the
/// first set of coordinates.
fn as_before(catalog: &mut AssetCatalog, id: usize) {
    let raw = &mut catalog.items[id].raw;
    raw.diffuse_tex = std::mem::take(&mut raw.paint_tex);
}

#[test]
fn worn_placeables_are_not_striped_with_their_colour_ramp() {
    let Some(root) = data::testing::game_root("worn_placeables_are_not_striped_with_their_colour_ramp") else { return };
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
    };
    let mut catalog = AssetCatalog::load(&root).expect("catalog");
    let none = behind(&gpu, &catalog, None);
    let dir = std::env::var("TOYBOX_SHOT_DIR").ok().map(std::path::PathBuf::from);
    // The two that show it plainest: the pipe came out in stripes, the first brazier in orange lines.
    // Both are measured again the way they came out before, to show that the measure tells.
    for (name, striped, orange) in [("PipeBroken_01", true, false), ("AP05Brazier_01", false, true)] {
        let full = format!("CharSkyKid_Prop_{name}");
        let id = *catalog.by_name.get(&full).unwrap_or_else(|| panic!("no {full}"));
        let now = behind(&gpu, &catalog, Some(id));
        let kept = catalog.items[id].raw.clone();
        as_before(&mut catalog, id);
        let before = behind(&gpu, &catalog, Some(id));
        catalog.items[id].raw = kept;
        let (rough_now, orange_now) = roughness(&now, &none);
        let (rough_before, orange_before) = roughness(&before, &none);
        eprintln!("{name}: roughness {rough_now:.2} now, {rough_before:.2} before; orange {orange_now:.3} now, {orange_before:.3} before");
        if let Some(dir) = &dir {
            let _ = std::fs::create_dir_all(dir);
            now.save_png(&dir.join(format!("prop_{name}.png"))).ok();
            before.save_png(&dir.join(format!("prop_{name}_before.png"))).ok();
        }
        // A brazier is all edges, so only the pipe is judged by its roughness.
        assert!(!striped || rough_now < 4.0, "{name} is striped: roughness {rough_now}");
        assert!(orange_now < 0.002, "{name} is orange: {orange_now}");
        assert!(!striped || rough_before > 6.0, "{name} before: roughness {rough_before}");
        assert!(!orange || orange_before > 0.01, "{name} before: orange {orange_before}");
    }
}

/// Every prop of the closet that is a placeable carries its second texture on the part: a part
/// that is white but for it says so, one with a grain under it says that, and the mesh keeps the
/// coordinates of it where the shader looks.
#[test]
fn every_worn_placeable_hands_its_second_texture_to_the_shader() {
    let Some(root) = data::testing::game_root("every_worn_placeable_hands_its_second_texture_to_the_shader") else { return };
    let Some(gpu) = crate::headless::gpu() else {
        eprintln!("no GPU adapter, skipping");
        return;
    };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    let (mut checked, mut white, mut grain) = (0, 0, 0);
    for (id, item) in catalog.items.iter().enumerate() {
        if item.slot != OutfitSlot::Prop || !item.raw.use_placeable_mesh || !item.raw.shows_on_back() {
            continue;
        }
        let mut equipped = catalog.default_equipped();
        equipped.insert(OutfitSlot::Prop, id);
        state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
        let part = state.avatars[0].parts.iter().find(|p| p.slot == OutfitSlot::Prop).unwrap_or_else(|| panic!("{} has no part", item.name));
        checked += 1;
        let Some(paint) = item.raw.paint() else {
            assert!(part.flags[0] < 1.5, "{}: nothing paints it", item.name);
            continue;
        };
        let want = if item.raw.diffuse_tex == "White" { 2.0 } else { 3.0 };
        assert_eq!(part.flags[0], want, "{} ({} under {paint})", item.name, item.raw.diffuse_tex);
        assert_eq!(part.diffuse_tex_name, item.raw.diffuse_tex);
        let mesh = catalog.load_mesh(&item.raw.mesh).unwrap().unwrap();
        assert_eq!(part.mesh.uv1.len(), mesh.positions.len());
        assert!(part.mesh.uv1.iter().zip(&mesh.uv3).all(|(a, b)| a == b), "{}: the second texture is read at the fourth set", item.name);
        if want == 2.0 { white += 1 } else { grain += 1 }
    }
    eprintln!("{checked} worn placeables, {white} coloured by their second texture alone, {grain} with a grain under it");
    assert!(checked > 150 && white > 30 && grain > 80);
}

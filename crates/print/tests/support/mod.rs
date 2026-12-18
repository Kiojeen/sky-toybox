//! Real kids for tests and for the `print_check` example, posed by the stage renderer.
#![allow(dead_code)]

pub mod measure;
pub mod raster;
pub mod shapes;

use glam::Vec3;
use data::kid::anim::AnimLibrary;
use data::kid::catalog::AssetCatalog;
use data::kid::pose::{AvatarPose, AvatarSize, CustomPoseState};
use data::look::{LightingPreset, RenderStyle};
use data::scene::AvatarSceneTransform;
use exchange::scene::ExportSceneData;
use render::camera::OrbitCamera;
use render::stage::AvatarRenderState;
use std::collections::HashMap;

/// What to dress and how to stand.
#[derive(Clone, Copy, Default)]
pub struct Kid<'a> {
    /// Catalog item names over the default outfit.
    pub items: &'a [&'a str],
    /// Animation clip; `idleStand` when empty.
    pub clip: &'a str,
    pub time: f32,
    pub prop_in_hand: bool,
}

/// The kid as the app hands it to the print section; `None` without a game install or a GPU.
pub fn kid_scene(test: &str, kid: Kid) -> Option<ExportSceneData> {
    let root = data::testing::game_root(test)?;
    let Some(gpu) = render::headless::gpu() else {
        eprintln!("SKIPPED {test}: no GPU adapter");
        return None;
    };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, [64, 64]);
    let preset = render::stage::maps::builtin_map_presets().remove(0);
    let mut equipped = catalog.default_equipped();
    for name in kid.items {
        let (id, item) = catalog
            .items
            .iter()
            .enumerate()
            .find(|(_, it)| it.name == *name)
            .unwrap_or_else(|| panic!("missing item {name}"));
        equipped.insert(item.slot, id);
    }
    state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
    let mut anims = AnimLibrary::load(&root.join("data")).ok();
    let clip = if kid.clip.is_empty() { "idleStand" } else { kid.clip };
    let entry = anims.as_ref().and_then(|lib| lib.all_entries.iter().find(|e| e.name == clip).cloned());
    let camera = OrbitCamera::default();
    state.render(
        &gpu.device,
        &gpu.queue,
        &camera,
        LightingPreset::StudioNeutral,
        RenderStyle::Original,
        &preset.atmosphere,
        AvatarPose::RelaxedIdle,
        anims.as_mut(),
        entry.as_ref(),
        kid.time,
        false,
        0.0,
        true,
        0.5,
        false,
        kid.time,
        AvatarSceneTransform::default(),
        &CustomPoseState { prop_in_hand: kid.prop_in_hand, ..Default::default() },
        AvatarSize::default(),
        0.0,
        1.0,
        false,
    );
    Some(state.build_export_scene_opts(
        &catalog,
        false,
        true,
        &camera,
        RenderStyle::Original,
        LightingPreset::StudioNeutral,
        &preset.atmosphere,
        true,
    ))
}

/// Lowest and highest corner of everything in the scene.
pub fn scene_bounds(scene: &ExportSceneData) -> (Vec3, Vec3) {
    scene
        .meshes
        .iter()
        .flat_map(|m| &m.positions)
        .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(Vec3::from(*p)), hi.max(Vec3::from(*p))))
}

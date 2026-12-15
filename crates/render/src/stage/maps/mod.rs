//! Built-in backdrops and loading a Sky level as the set.

mod presets;
mod textures;

use glam::{Mat4, Vec3};
use data::game::install::{self, GameInstall, LevelInfo};
use data::game::level::{Level, ShaderFamily};
use data::game::mesh::GameMesh;
use data::game::progress::Progress;
use data::game::terrain::{self, TerrainKind};
use data::kid::catalog::AssetCatalog;
use data::look::MapAtmosphere;
use data::scene::{LevelPiece, MapMeshPlacement, MapStagePreset, MapSurface, StageMeshEntry, level_to_studio};
use crate::level::scene::{self as level_scene, SceneData};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
pub use presets::builtin_map_presets;
pub use textures::{build_world_mesh_texture_index, infer_world_mesh_texture};
use textures::is_solid_tint_tex;

/// Discover environment/stage `.mesh` files in Sky's data folder so users can load custom maps.
pub fn discover_stage_meshes(game_data_root: &Path) -> Vec<StageMeshEntry> {
    let mut list = Vec::new();
    let assets_root = install::assets_dir(game_data_root);
    collect_stage_meshes(&assets_root, &mut list);
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list.dedup_by(|a, b| a.name == b.name);
    list
}

fn clean_mesh_stem(stem: &str) -> String {
    let mut s = stem;
    for tag in [
        "_StripAnim",
        "_CompOcc",
        "_ZipPos",
        "_ZipUvs",
        "_StripUv13",
        "_StripNorm",
        "_CopyFrameDelay",
    ] {
        if let Some(idx) = s.find(tag) {
            s = &s[..idx];
        }
    }
    s.to_string()
}

fn collect_stage_meshes(dir: &Path, out: &mut Vec<StageMeshEntry>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
};
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_stage_meshes(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("mesh")
            && let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                let clean = clean_mesh_stem(stem);
                if !clean.starts_with("CharSky")
                    && !clean.starts_with("NPC_")
                    && !clean.starts_with("Outfit_")
                    && !clean.starts_with("Body_")
                    && !clean.starts_with("Wing_")
                    && !clean.starts_with("Hair_")
                    && !clean.starts_with("Mask_")
                {
                    out.push(StageMeshEntry {
                        name: clean,
                        path: p,
                    });
                }
            }
    }
}

/// The levels worth loading as a set (`data/assets/*/Data/Levels/*`), without internal, test
/// and platform-only ones, sorted by realm then name.
pub fn discover_sky_levels(game_data_root: &Path) -> Vec<LevelInfo> {
    install::discover_levels(&install::assets_dir(game_data_root))
        .into_iter()
        .filter(|l| !install::is_internal_level(&l.id))
        .collect()
}

/// Which point of the level's world becomes the studio's origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LevelOrigin {
    /// The game's own spawn point; the old hub guess for levels without one.
    Spawn,
    /// The hub guess earlier builds centred every level on (scenes saved by them).
    LegacyHub,
    /// A world point saved with a scene.
    At([f32; 3]),
}

/// A Sky level made ready for the studio: what the level renderer draws, plus one placement
/// per piece for the outliner, floor queries and export.
pub struct LoadedLevel {
    /// Terrain layers first, then the cloud banks, then the placed objects, in studio space
    /// (see [`level_to_studio`]); each has its `level_piece`.
    pub placements: Vec<MapMeshPlacement>,
    /// Meshes built from the level's baked terrain (level space), keyed by the placements'
    /// `mesh_name`.
    pub generated: Vec<(String, Arc<GameMesh>)>,
    /// The world point at the studio's origin.
    pub origin: [f32; 3],
    /// The game's spawn point in studio space, if the level has one.
    pub spawn: Option<[f32; 3]>,
    /// The whole level for the level renderer.
    pub scene: SceneData,
}

/// Linear colour (the game's) -> the sRGB tint `MapMeshPlacement` stores.
fn linear_to_srgb_tint(c: glam::Vec3) -> [f32; 3] {
    c.to_array().map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

/// Loads a level the way the game draws it (`SceneData` for the level renderer) and its
/// pieces as map placements around `origin`, in studio units.
pub fn load_sky_level(
    install: &GameInstall,
    info: &LevelInfo,
    catalog: &AssetCatalog,
    tex_index: &HashMap<String, String>,
    origin: LevelOrigin,
    bc_supported: bool,
    progress: &Progress,
) -> anyhow::Result<LoadedLevel> {
    let scene = level_scene::load(install, info, bc_supported, progress)?;
    let level = &scene.level;

    // Placed objects, the ones the renderer draws, in world space for now.
    let mut objects = Vec::new();
    for (oi, od) in scene.objects.iter().enumerate() {
        let o = &level.objects[od.object];
        if !o.enabled {
            continue;
        }
        let Some(path) = install.mesh_path(&o.mesh) else {
            continue;
};
        // Texture and tint for export (the renderer uses the level's own materials).
        let given = o.params.diffuse1.as_deref().unwrap_or("");
        let diffuse_tex = if !is_solid_tint_tex(given) && catalog.resolve_image_path(given).is_some() {
            given.to_string()
        } else {
            let inferred = infer_world_mesh_texture(&o.mesh, tex_index);
            if (is_solid_tint_tex(&inferred) || catalog.resolve_image_path(&inferred).is_none())
                && catalog.resolve_image_path(given).is_some()
            {
                given.to_string()
            } else {
                inferred
            }
};
        let tint = match o.params.color {
            Some(c) if c.truncate().max_element() > 0.0 => linear_to_srgb_tint(c.truncate()),
            _ => match given {
                "Gray" | "GrayD1" => [0.80, 0.80, 0.83],
                "Black" => [0.42, 0.42, 0.46],
                "RedL2" => [0.92, 0.62, 0.56],
                "BlueL2" => [0.68, 0.78, 0.94],
                _ => [0.96, 0.96, 0.96],
            },
};
        let surface = if o.is_cloud {
            MapSurface::Blended
        } else {
            match o.family {
                ShaderFamily::Cutout => MapSurface::Cutout,
                ShaderFamily::Translucent | ShaderFamily::Spirit | ShaderFamily::Glow => MapSurface::Blended,
                _ => MapSurface::Opaque,
            }
};
        let m = o.transform.to_cols_array();
        objects.push(MapMeshPlacement {
            mesh_name: o.mesh.clone(),
            custom_path: Some(path.to_path_buf()),
            diffuse_tex,
            tint,
            target_height: None,
            offset: [m[12], m[13], m[14]],
            world_matrix: Some(m),
            surface: Some(surface),
            level_piece: Some(LevelPiece::Object(oi)),
            ..Default::default()
        });
    }

    let spawn_world = level.spawns.first().map(|s| s.position);
    let origin = match origin {
        LevelOrigin::At(p) => Vec3::from(p),
        LevelOrigin::Spawn => spawn_world.unwrap_or_else(|| legacy_hub(&objects)),
        LevelOrigin::LegacyHub => legacy_hub(&objects),
};
    let to_studio = level_to_studio(origin);
    let studio = to_studio.to_cols_array();

    // Terrain: one solid part per terrain material, so the kid can stand on the ground.
    let mut placements = Vec::new();
    let mut generated = Vec::new();
    let level_part = |mesh_name: String, label: String, tint: [f32; 3], surface, piece| MapMeshPlacement {
        mesh_name,
        custom_path: None,
        diffuse_tex: "White".to_string(),
        tint,
        target_height: None,
        offset: [studio[12], studio[13], studio[14]],
        world_matrix: Some(studio),
        label: Some(label),
        surface: Some(surface),
        level_piece: Some(piece),
        ..Default::default()
};
    if let Some(t) = &scene.terrain {
        let mut cloud_indices = t.cloud_indices.clone();
        for (li, layer) in t.layers.iter().enumerate() {
            let def = &layer.def;
            if def.kind == TerrainKind::Cloud {
                cloud_indices.extend_from_slice(&layer.indices);
                continue;
            }
            let mesh: GameMesh = t.extract_mesh(&layer.indices, def.uv_scale).into();
            if mesh.indices.is_empty() {
                continue;
            }
            let name = format!("terrain:{}:{}", info.id, layer.material);
            let kind = match def.kind {
                TerrainKind::Rock => "Rock",
                TerrainKind::Sand => "Sand",
                TerrainKind::Snow => "Snow",
                TerrainKind::Grass => "Grass",
                TerrainKind::Cloud => "Cloud",
};
            placements.push(level_part(
                name.clone(),
                format!("Terrain · {kind} {}", layer.material),
                linear_to_srgb_tint(def.color),
                MapSurface::Opaque,
                LevelPiece::Terrain(li),
            ));
            generated.push((name, Arc::new(mesh)));
        }
        if !cloud_indices.is_empty() {
            let mesh: GameMesh = t.extract_mesh(&cloud_indices, 1.0 / 64.0).into();
            if !mesh.indices.is_empty() {
                let name = format!("clouds:{}", info.id);
                placements.push(level_part(
                    name.clone(),
                    "Cloud banks".to_string(),
                    linear_to_srgb_tint(terrain::builtin(80).color),
                    MapSurface::Blended,
                    LevelPiece::Clouds,
                ));
                generated.push((name, Arc::new(mesh)));
            }
        }
    }
    for mut p in objects {
        let wm = to_studio * Mat4::from_cols_array(&p.world_matrix.unwrap_or_default());
        let m = wm.to_cols_array();
        p.offset = [m[12], m[13], m[14]];
        p.world_matrix = Some(m);
        placements.push(p);
    }
    Ok(LoadedLevel {
        placements,
        generated,
        origin: origin.to_array(),
        spawn: spawn_world.map(|s| to_studio.transform_point3(s).to_array()),
        scene,
    })
}

/// The playable hub earlier builds centred levels on: the pier, else platform/gate anchors near
/// the middle of the objects, else the middle at a low floor height. World-space `offset`s.
fn legacy_hub(objects: &[MapMeshPlacement]) -> Vec3 {
    if objects.is_empty() {
        return Vec3::ZERO;
    }
    let median = |mut v: Vec<f32>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
};
    let med_x = median(objects.iter().map(|p| p.offset[0]).collect());
    let med_z = median(objects.iter().map(|p| p.offset[2]).collect());
    if let Some(pier) = objects.iter().find(|p| p.mesh_name.starts_with("PierBase")) {
        return Vec3::from(pier.offset);
    }
    let anchors: Vec<[f32; 3]> = objects
        .iter()
        .filter(|p| {
            let n = p.mesh_name.as_str();
            (n.contains("PierBase")
                || n.contains("CandlePlatform")
                || n.contains("StatuePlatform")
                || n.contains("IntroGate")
                || n.contains("Portal")
                || n.contains("Shrine"))
                && (p.offset[0] - med_x).abs() < 260.0
                && (p.offset[2] - med_z).abs() < 260.0
        })
        .map(|p| p.offset)
        .collect();
    if !anchors.is_empty() {
        let lowest = anchors.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        return Vec3::new(
            median(anchors.iter().map(|p| p[0]).collect()),
            lowest,
            median(anchors.iter().map(|p| p[2]).collect()),
        );
    }
    let mut ys: Vec<f32> = objects
        .iter()
        .filter(|p| (p.offset[0] - med_x).abs() < 160.0 && (p.offset[2] - med_z).abs() < 160.0)
        .map(|p| p.offset[1])
        .collect();
    if ys.is_empty() {
        ys = objects.iter().map(|p| p.offset[1]).collect();
    }
    ys.sort_by(|a, b| a.total_cmp(b));
    let floor_idx = (ys.len() / 6).min(ys.len().saturating_sub(1));
    Vec3::new(med_x, ys[floor_idx], med_z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use data::scene::{LEVEL_SCALE, SceneFile};
    
    #[test]
    fn levels_load_with_terrain_around_the_spawn_point() {
        let Some(root) = data::testing::game_root("levels_load_with_terrain_around_the_spawn_point") else {
            return;
};
        let catalog = AssetCatalog::load(&root).expect("catalog");
        let install = GameInstall::open(&catalog.root).expect("install");
        let levels = discover_sky_levels(&catalog.root);
        assert!(levels.len() >= 10, "expected real Sky levels, found {}", levels.len());
        assert!(levels.iter().all(|l| !install::is_internal_level(&l.id)));
        let tex_index = HashMap::new();
        for id in ["Dawn", "Prairie_ButterflyFields", "CandleSpace"] {
            let info = levels.iter().find(|l| l.id == id).expect(id);
            let lvl = load_sky_level(&install, info, &catalog, &tex_index, LevelOrigin::Spawn, false, &Progress::default()).expect(id);
            let terrain_parts = lvl.placements.iter().take_while(|p| p.mesh_name.starts_with("terrain:")).count();
            assert!(terrain_parts > 0, "{id} has terrain");
            assert_eq!(lvl.spawn, Some([0.0; 3]), "{id} is centred on its spawn point");
            assert!(lvl.placements.len() > terrain_parts + 10, "{id}: {} pieces", lvl.placements.len());
            // Every generated mesh belongs to a placement, and terrain comes first.
            for (name, mesh) in &lvl.generated {
                assert!(!mesh.indices.is_empty());
                assert!(lvl.placements.iter().any(|p| &p.mesh_name == name && p.custom_path.is_none()));
            }
            assert!(lvl.placements[..terrain_parts].iter().all(|p| p.surface == Some(MapSurface::Opaque)));
            // Every piece is one the level renderer draws, each once.
            let pieces: std::collections::HashSet<_> = lvl.placements.iter().map(|p| p.level_piece.expect("level piece")).collect();
            assert_eq!(pieces.len(), lvl.placements.len());
            for p in &lvl.placements {
                if let Some(LevelPiece::Object(i)) = p.level_piece {
                    let o = &lvl.scene.level.objects[lvl.scene.objects[i].object];
                    assert_eq!(o.mesh, p.mesh_name);
                    // Placed objects keep their exact transforms, in studio space.
                    let want = level_to_studio(Vec3::from(lvl.origin)) * o.transform;
                    assert!(Mat4::from_cols_array(&p.world_matrix.unwrap()).abs_diff_eq(want, 1e-2));
                }
            }
            // The ground lies just under the spawn marker somewhere on the terrain.
            let to_studio = Mat4::from_cols_array(&lvl.placements[0].world_matrix.unwrap());
            let near_ground = lvl.generated.iter().filter(|(n, _)| n.starts_with("terrain:")).any(|(_, m)| {
                m.positions.iter().any(|p| {
                    let p = to_studio.transform_point3(*p);
                    p.x.abs() < 60.0 && p.z.abs() < 60.0 && p.y < 10.0 && p.y > -80.0
                })
            });
            assert!(near_ground, "{id}: terrain under the spawn point");
            // A scene saved with this origin loads the level in the same place.
            let again =
                load_sky_level(&install, info, &catalog, &tex_index, LevelOrigin::At(lvl.origin), false, &Progress::default()).expect(id);
            assert_eq!(again.placements, lvl.placements);
        }
        let home = levels.iter().find(|l| l.id == "CandleSpace").unwrap();
        let legacy = load_sky_level(&install, home, &catalog, &tex_index, LevelOrigin::LegacyHub, false, &Progress::default()).unwrap();
        assert!(legacy.placements.len() > 120);
    }

    /// The evidence for [`LEVEL_SCALE`]: a kid in a level is as big as the game makes it.
    #[test]
    fn kid_scale_matches_the_game() {
        let Some(root) = data::testing::game_root("kid_scale_matches_the_game") else {
            return;
};
        let catalog = AssetCatalog::load(&root).expect("catalog");
        let mesh = |name: &str| {
            data::game::mesh::load_mesh_file(catalog.resolve_mesh_path(name).expect(name)).expect(name)
};
        let body = mesh("Body_ShortPants");
        let kid_height = body.bbox_max.y - body.bbox_min.y;
        assert!((14.0..16.0).contains(&kid_height), "kid units: {kid_height}");

        // Seats placed at world scale 1 put the kid's seat this far above the ground, and the
        // seat's sit clip puts the kid's lowest point this far (kid units) below the seat.
        let defs: Vec<serde_json::Value> = serde_json::from_str(
            &std::fs::read_to_string(root.join("data/assets/initial/Data/Resources/PlaceableDefs.json")).unwrap(),
        )
        .unwrap();
        let mut lib = data::kid::anim::AnimLibrary::load(&root.join("data")).expect("animations");
        let mut ratios = Vec::new();
        for state in ["sitStoneStoolState", "sitMovieSeatState"] {
            let entry = lib.all_entries.iter().find(|e| e.name == state).cloned().expect(state);
            let (skin, _) = lib.sample_pose_matrices(&body.bones, &entry, 0.0, true, 0.5, true, 1.0).expect(state);
            let lowest = body
                .positions
                .iter()
                .enumerate()
                .map(|(vi, p)| {
                    (0..4)
                        .filter(|&k| body.bone_indices[vi][k] != 255)
                        .map(|k| skin[body.bone_indices[vi][k] as usize].transform_point3(*p) * body.bone_weights[vi][k])
                        .sum::<Vec3>()
                        .y
                })
                .fold(f32::INFINITY, f32::min);
            let seats = defs.iter().filter(|d| {
                d["on_tap_play_anim_params"]["sitStateAnimName"] == state && d["scale"] == serde_json::json!([1.0])
            });
            for d in seats {
                for m in d["marker_params"].as_array().into_iter().flatten() {
                    let offset = m["offset"].as_str().unwrap_or("");
                    let y: f32 = offset.trim_matches(['(', ')']).split(',').nth(1).unwrap().trim().parse().unwrap();
                    ratios.push(y / -lowest);
                }
            }
        }
        assert!(ratios.len() >= 8, "{ratios:?}");
        assert!(ratios.iter().all(|r| (0.07..0.14).contains(r)), "world units per kid unit: {ratios:?}");
        let mean = ratios.iter().sum::<f32>() / ratios.len() as f32;
        assert!((mean * LEVEL_SCALE - 1.0).abs() < 0.15, "world units per kid unit: {mean}");

        // Props authored in kid units are placed at a tenth.
        let tenth = defs.iter().filter(|d| d["scale"] == serde_json::json!([0.1])).count();
        assert!(tenth >= 20, "{tenth} placeables at scale 0.1");

        // In the level, the kid stands about a fifth of Isle of Dawn's temple door.
        let door = mesh("DawnDoorL_01");
        let door_height = door.bbox_max.y - door.bbox_min.y;
        let kids_per_door = door_height / (kid_height / LEVEL_SCALE);
        assert!((4.0..6.0).contains(&kids_per_door), "door {door_height}, {kids_per_door} kids tall");
    }

    #[test]
    fn old_scene_files_load_with_defaults() {
        let json = r#"{"name":"Old","map_id":"studio","avatar":{"offset":[0,0,0],"yaw_deg":0,"scale":1},
            "layers":[],"avatars":[{"name":"Kid","equipped_names":{},"transform":{"offset":[1,0,0],"yaw_deg":5,"scale":1}}]}"#;
        let sf: SceneFile = serde_json::from_str(json).expect("old scene");
        assert_eq!(sf.avatars[0].anim_speed, 1.0);
        assert!(sf.avatars[0].anim_loop);
        assert!(sf.camera.is_none() && sf.camera_shots.is_empty() && sf.sky_level.is_none());
        // A level scene from the old loader: no origin stored.
        let json = r#"{"name":"Lvl","map_id":"studio","avatar":{"offset":[0,0,0],"yaw_deg":0,"scale":1},
            "layers":[],"sky_level":"Dawn","hidden_level_meshes":[3,4]}"#;
        let sf: SceneFile = serde_json::from_str(json).expect("level scene");
        assert_eq!(sf.sky_level.as_deref(), Some("Dawn"));
        assert!(sf.level_origin.is_none());
    }

    #[test]
    fn level_scenes_from_1_to_1_builds_keep_the_kid_in_its_spot() {
        let json = r#"{"name":"Lvl","map_id":"studio","avatar":{"offset":[2,1,3],"yaw_deg":0,"scale":1},
            "layers":[{"mesh_name":"outfit:CharSkyKid_Prop_Table","custom_path":null,"diffuse_tex":"",
                "tint":[1,1,1],"target_height":null,"offset":[2.5,1,3]}],
            "avatars":[{"name":"A","equipped_names":{},"transform":{"offset":[0,0,0],"yaw_deg":0,"scale":1}},
                       {"name":"B","equipped_names":{},"transform":{"offset":[2,1,3],"yaw_deg":0,"scale":1}}],
            "active_avatar":1,"camera":{"yaw":0,"pitch":0,"distance":30,"target":[2,8,3]},
            "sky_level":"Dawn","hidden_level_meshes":[3],"level_origin":[10,0,10]}"#;
        let mut sf: SceneFile = serde_json::from_str(json).expect("level scene");
        sf.upgrade_level_scale();
        assert_eq!(sf.level_scale, Some(LEVEL_SCALE));
        // The active kid stands where it stood in the level, the rest keeps its arrangement.
        assert_eq!(sf.avatars[1].transform.offset, [20.0, 10.0, 30.0]);
        assert_eq!(sf.avatars[0].transform.offset, [18.0, 9.0, 27.0]);
        assert_eq!(sf.layers[0].offset, [20.5, 10.0, 30.0]);
        assert_eq!(sf.camera.unwrap().target, [20.0, 17.0, 30.0]);
        assert_eq!(sf.camera.unwrap().distance, 30.0);
        assert!(sf.hidden_level_meshes.is_empty());
        // Upgraded (or new) scenes are left alone.
        let again = sf.clone();
        sf.upgrade_level_scale();
        assert_eq!(sf.avatars[1].transform.offset, again.avatars[1].transform.offset);
    }
}

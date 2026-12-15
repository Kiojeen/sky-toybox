//! Clips, loops and the list of them.

use super::*;

mod browser_seq_tests {
    use super::*;

    #[test]
    fn browser_groups_dance_pose_huge() {
        let Some(root) = crate::testing::game_root("browser_groups_dance_pose_huge") else {
            return;
        };
        let sky = &root.join("data");
        let lib = AnimLibrary::load(sky).expect("load anims");
        let huge: Vec<_> = lib
            .browser_items
            .iter()
            .filter(|i| i.display_name().to_ascii_lowercase().contains("dance pose huge"))
            .collect();
        assert!(!huge.is_empty(), "expected dance pose huge tiles");
        assert!(
            huge.iter().all(|i| i.is_sequence()),
            "dance pose huge should be sequences, got: {:?}",
            huge.iter().map(|i| i.display_name()).collect::<Vec<_>>()
        );
        // No lone intro singles for dancePoseHugeIntro*
        let lone_intro = lib.browser_items.iter().any(|i| match i {
            AnimBrowserItem::Single(e) => e.name.to_ascii_lowercase().contains("danceposehugeintro"),
            _ => false,
        });
        assert!(!lone_intro, "intro clips must not appear as singles");

        let loop_dance = lib.browser_items.iter().find(|i| {
            i.is_sequence() && i.display_name().to_ascii_lowercase().contains("loop dance")
        });
        assert!(loop_dance.is_some(), "loop dance should be a sequence");
    }
}

mod diag_tests {
    use super::*;
    use crate::game::mesh::load_mesh_file;

    /// Worn pieces whose skeleton starts at `M_hip` (no `M_root`) must pose exactly like the body.
    #[test]
    fn partial_skeletons_pose_like_the_body() {
        let Some(root) = crate::testing::game_root("partial_skeletons_pose_like_the_body") else {
            return;
        };
        let catalog = crate::kid::catalog::AssetCatalog::load(&root).unwrap();
        let mut lib = AnimLibrary::load(&root.join("data")).unwrap();
        let load = |item: &str| {
            let it = catalog.items.iter().find(|it| it.name == item).unwrap();
            load_mesh_file(catalog.resolve_mesh_path(&it.raw.mesh).unwrap()).unwrap()
        };
        let body = load("CharSkyKid_Body_ClassicShortPants");
        for clip in ["idleStand", "peekEmoteLoopLv1"] {
            let entry = lib.all_entries.iter().find(|e| e.name == clip).unwrap().clone();
            let (_, body_world) = lib
                .sample_pose_matrices(&body.bones, &entry, 0.0, true, 0.4, true, 1.0)
                .unwrap();
            for (item, bone) in [
                ("CharSkyKid_Horn_TuneBandMic_White", "M_hairCenterAUX"),
                ("CharSkyKid_Horn_BirthdayHat_01", "M_hairCenterAUX"),
                ("CharSkyKid_Neck_PresentBodyA", "M_chest"),
            ] {
                let mesh = load(item);
                assert_ne!(mesh.bones[0].name, "M_root", "{item} should still be a partial rig");
                let (_, world) = lib
                    .sample_pose_matrices(&mesh.bones, &entry, 0.0, true, 0.4, true, 1.0)
                    .unwrap();
                let at = |bones: &[Bone], w: &[Mat4]| {
                    w[bones.iter().position(|b| b.name == bone).unwrap()].w_axis.truncate()
                };
                let (got, want) = (at(&mesh.bones, &world), at(&body.bones, &body_world));
                assert!(got.distance(want) < 1e-3, "{item} {bone} in {clip}: {got:?} vs body {want:?}");
            }
        }
    }

    #[test]
    fn diag_idle_stand_arm_bones() {
        let Some(root) = crate::testing::game_root("diag_idle_stand_arm_bones") else {
            return;
        };
        let data = &root.join("data");
        let mut lib = AnimLibrary::load(data).unwrap();
        let mesh_path = data.join("assets/initial/Data/Meshes/Bin/Body_FortuneDragonRobe_StripAnim_CompOcc_ZipPos_ZipUvs_StripNorm.mesh");
        let mesh = load_mesh_file(&mesh_path).unwrap();
        let entry = lib.curated_entries.iter().find(|e| e.name == "idleStand").unwrap().clone();
        let skin = lib
            .sample_skin_matrices(&mesh.bones, &entry, 0.0, false, 0.0, true, 1.0)
            .unwrap();
        let (pos, _) = crate::kid::pose::skin_mesh_vertices(&mesh, &skin);
        let max_arm_x = pos
            .iter()
            .enumerate()
            .filter(|(vi, _)| mesh.positions[*vi].y > 9.5)
            .map(|(_, p)| p.x.abs())
            .fold(0.0f32, f32::max);
        let max_arm_z = pos
            .iter()
            .enumerate()
            .filter(|(vi, _)| mesh.positions[*vi].x.abs() > 4.0)
            .map(|(_, p)| p.z.abs())
            .fold(0.0f32, f32::max);
        println!("idleStand arm bounds: max |x| = {max_arm_x:.2}, max |z| = {max_arm_z:.2}");
        assert!(max_arm_x <= 3.0, "arm spike in X: {max_arm_x}");
        assert!(max_arm_z <= 2.4, "arm spike in Z: {max_arm_z}");
    }
}

mod loop_tests {
    use super::super::seam::SeamKind;
    use super::*;

    fn bone(x: f32) -> Vec<LocalTransform> {
        vec![
            LocalTransform::default(),
            LocalTransform { rot: Quat::from_rotation_x(x), ..LocalTransform::default() },
        ]
    }

    /// The test bone's angle `at` frames into playing a clip with these key angles.
    fn play(seam: &LoopSeam, keys: &[f32], at: f32) -> f32 {
        let l = seam.sample(seam.wrap(at), false, |k| keys.get(k as usize).map(|x| bone(*x))).unwrap();
        2.0 * l[1].rot.x.atan2(l[1].rot.w)
    }

    fn seam_of(keys: &[f32]) -> LoopSeam {
        LoopSeam::measure(keys.len() as u32, 30.0, |k| keys.get(k as usize).map(|x| bone(*x)))
    }

    #[test]
    fn repeats_neither_hold_nor_jump() {
        let wave = |n: usize, of: f32| -> Vec<f32> { (0..n).map(|k| 0.5 * (std::f32::consts::TAU * k as f32 / of).sin()).collect() };
        // 13 keys with the first repeated, 12 without it: both are the same 12-frame wave.
        for keys in [wave(13, 12.0), wave(12, 12.0)] {
            let seam = seam_of(&keys);
            assert_eq!(seam.period(), 12.0, "{seam:?}");
            for k in 0..240 {
                let t = k as f32 * 0.1;
                let want = 0.5 * (std::f32::consts::TAU * t / 12.0).sin();
                assert!((play(&seam, &keys, t) - want).abs() < 0.02, "{seam:?} at {t}");
            }
        }
        // A one-shot that ends elsewhere eases back instead of snapping.
        let keys: Vec<f32> = (0..30).map(|k| (k as f32 / 29.0).powi(2)).collect();
        let seam = seam_of(&keys);
        assert!(matches!(seam.kind, SeamKind::Eased(_)), "{seam:?}");
        let h = 0.1;
        let worst = (0..800).map(|k| (play(&seam, &keys, (k + 1) as f32 * h) - play(&seam, &keys, k as f32 * h)).abs()).fold(0.0, f32::max);
        assert!(worst < 0.04, "largest step {worst}");
    }

    /// Every looping game clip moves through its repeat at about the pace it has elsewhere.
    #[test]
    fn game_clips_repeat_smoothly() {
        let Some(root) = crate::testing::game_root("game_clips_repeat_smoothly") else {
            return;
        };
        let mut lib = AnimLibrary::load(&root.join("data")).unwrap();
        let clips: Vec<_> = lib.all_entries.iter().filter(|e| e.is_animated() && e.frame_count() > 3).cloned().collect();
        let mut kinds = [0usize; 3];
        let mut bad = Vec::new();
        for e in clips {
            if lib.ensure_pack(&e.pack_name).is_none() {
                continue;
            }
            let seam = lib.loop_seam(&e);
            kinds[match seam.kind {
                SeamKind::Closed => 0,
                SeamKind::Open => 1,
                _ => 2,
            }] += 1;
            let pack = &lib.loaded_packs[&e.pack_name];
            let at = |t: f32| {
                seam.sample(seam.wrap(t), true, |k| pack.sample_frame(e.start_frame, e.end_frame, e.start_frame + k)).unwrap()
            };
            let dist = |a: &[LocalTransform], b: &[LocalTransform]| {
                a.iter().zip(b).skip(1).map(|(x, y)| x.rot.angle_between(y.rot).powi(2) + (x.pos - y.pos).length_squared()).sum::<f32>().sqrt()
            };
            let (n, h) = (e.frame_count() as f32, 0.25);
            let walk = |from: f32, to: f32| {
                let steps = ((to - from) / h).ceil() as usize;
                let mut prev = at(from);
                let mut worst = 0f32;
                for k in 1..=steps {
                    let now = at(from + k as f32 * h);
                    assert!(now.iter().all(|l| l.rot.is_finite() && l.pos.is_finite()), "{}", e.name);
                    worst = worst.max(dist(&prev, &now));
                    prev = now;
                }
                worst
            };
            let inside = walk(0.0, n - 1.0);
            let across = walk(n - 2.0, seam.period() + 1.0);
            if across > 2.5 * inside.max(0.03) {
                bad.push(format!("{} {} {seam:?}: {across:.3} vs {inside:.3}", e.pack_name, e.name));
            }
        }
        eprintln!("closed {} open {} eased {}; {} rough", kinds[0], kinds[1], kinds[2], bad.len());
        assert!(bad.len() < 20, "{}", bad.join("\n"));
    }
}

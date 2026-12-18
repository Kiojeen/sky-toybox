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

mod own_tests {
    use super::*;
    use crate::game::mesh::load_mesh_file;
    use crate::kid::motion::{Base, BaseKind, ClipName, Motion, Pose, Rest, Track};
    use crate::kid::pose::{CustomPoseState, apply_custom_bone_overrides};

    fn library(name: &str) -> Option<(AnimLibrary, Vec<Bone>)> {
        let root = crate::testing::game_root(name)?;
        let catalog = crate::kid::catalog::AssetCatalog::load(&root).unwrap();
        let mut lib = AnimLibrary::load(&root.join("data")).unwrap();
        let it = catalog.items.iter().find(|it| it.name == "CharSkyKid_Body_ClassicShortPants").unwrap();
        let body = load_mesh_file(catalog.resolve_mesh_path(&it.raw.mesh).unwrap()).unwrap();
        lib.set_rest(Arc::new(Rest::new(body.bones.clone()).unwrap()));
        Some((lib, body.bones))
    }

    fn at(lib: &mut AnimLibrary, bones: &[Bone], entry: &AnimEntryMeta, secs: f32) -> Vec<Mat4> {
        let clip = ClipSample { entry, secs, looping: entry.is_loop, held: None, effects: true };
        lib.sample_clip(bones, &clip, None).unwrap().1
    }

    fn close(a: &[Mat4], b: &[Mat4], bones: &[Bone], far: f32, why: &str) {
        for ((a, b), bone) in a.iter().zip(b).zip(bones) {
            let d = a.w_axis.distance(b.w_axis);
            assert!(d < far, "{why}: {} is {d} off", bone.name);
        }
    }

    fn emote(lib: &AnimLibrary, name: &str) -> (AnimEntryMeta, BaseKind) {
        let e = lib.all_entries.iter().find(|e| e.name == name).unwrap().clone();
        let clips = vec![ClipName { pack: e.pack_name.clone(), name: e.name.clone() }];
        (e, BaseKind::Emote { label: name.into(), clips })
    }

    #[test]
    fn an_animation_without_keys_is_the_emote_underneath() {
        let Some((mut lib, bones)) = library("an_animation_without_keys") else { return };
        let (mut e, kind) = emote(&lib, "peekEmoteLoopLv1");
        e.is_loop = true;
        let m = Motion { id: 7, frames: 90, base: Base { kind, ..Base::default() }, ..Motion::default() };
        let own = lib.set_own(&m).unwrap();
        assert_eq!(own_id(&own.pack_name), Some(7));
        assert!((lib.pass_secs(&own, false) - 3.0 * CLIP_RATE).abs() < 1e-3);
        for s in [0.0, 0.3, 0.71, 1.2] {
            let (a, b) = (at(&mut lib, &bones, &own, s), at(&mut lib, &bones, &e, s));
            close(&a, &b, &bones, 0.06, "over the emote");
        }
    }

    #[test]
    fn keys_bend_a_kid_as_the_posing_panel_does() {
        let Some((mut lib, bones)) = library("keys_bend_a_kid") else { return };
        let mut custom = CustomPoseState { enabled: true, hip_offset: [4.0, -1.0, 0.5], ..Default::default() };
        for (b, e) in [("M_hip", [10.0, 40.0, 5.0]), ("M_chest", [20.0, 0.0, 0.0]), ("L_armRoot", [0.0, -30.0, 50.0]), ("L_elbow", [0.0, 60.0, 0.0])] {
            custom.bone_euler_deg.insert(b.into(), e);
        }
        let mut m = Motion { id: 1, ..Motion::default() };
        m.set_key(0, Pose { turns: custom.bone_euler_deg.clone().into_iter().collect(), shift: custom.hip_offset });
        let own = lib.set_own(&m).unwrap();
        let got = at(&mut lib, &bones, &own, 0.4);
        let stand = lib.all_entries.iter().find(|e| e.name == "idleStand").unwrap().clone();
        let mut want = at(&mut lib, &bones, &stand, 0.0);
        apply_custom_bone_overrides(&bones, &mut want, &custom);
        close(&got, &want, &bones, 2e-2, "by hand");
        // Changing it changes the clip at once.
        m.keys.clear();
        lib.set_own(&m).unwrap();
        let plain = at(&mut lib, &bones, &stand, 0.0);
        close(&at(&mut lib, &bones, &own, 0.4), &plain, &bones, 1e-3, "without keys");
    }

    #[test]
    fn the_head_turns_in_one_piece() {
        let Some((mut lib, bones)) = library("the_head_turns") else { return };
        let mut m = Motion { id: 3, ..Motion::default() };
        let own = lib.set_own(&m).unwrap();
        let was = at(&mut lib, &bones, &own, 0.0);
        let turn = [25.0, 40.0, 0.0];
        m.set_key(0, Pose { turns: [("M_head".to_owned(), turn)].into(), ..Pose::default() });
        lib.set_own(&m).unwrap();
        let now = at(&mut lib, &bones, &own, 0.0);
        let mut posed = was.clone();
        let mut custom = CustomPoseState { enabled: true, ..Default::default() };
        custom.bone_euler_deg.insert("M_head".into(), turn);
        apply_custom_bone_overrides(&bones, &mut posed, &custom);
        let i = |b: &str| bones.iter().position(|x| x.name == b).unwrap();
        let eyes = i("M_head");
        assert!(now[eyes].w_axis.distance(was[eyes].w_axis) > 0.3);
        for w in [&now, &posed] {
            for part in ["M_headAUX", "M_hairCenter"] {
                let (a, b) = (was[eyes].inverse() * was[i(part)], w[eyes].inverse() * w[i(part)]);
                assert!(a.abs_diff_eq(b, 1e-2), "{part} came off the head");
            }
        }
    }

    #[test]
    fn the_t_pose_and_a_track_put_joints_where_they_say() {
        let Some((mut lib, bones)) = library("the_t_pose_and_a_track") else { return };
        let rest = lib.rest().unwrap().clone();
        let mut m = Motion { id: 2, base: Base { kind: BaseKind::TPose, ..Base::default() }, ..Motion::default() };
        let own = lib.set_own(&m).unwrap();
        let t = at(&mut lib, &bones, &own, 0.0);
        let place = |w: &[Mat4], b: &str| w[rest.index(b).unwrap()].w_axis.truncate();
        for b in ["M_hip", "L_hand", "R_hand", "L_foot", "M_head"] {
            let d = place(&t, b).distance(rest.place(b).unwrap());
            assert!(d < 0.35, "{b} is {d} from the T-pose");
        }
        // One arm straight up.
        let mut track = Track::new(2);
        for b in ["M_hip", "M_spine", "M_chest", "L_shoulder", "M_neckRoot", "M_neckTop"] {
            track.set_turns(b, &[Quat::IDENTITY; 2]);
        }
        let up = Quat::from_rotation_z(-90f32.to_radians());
        for b in ["L_armRoot", "L_elbow", "L_hand"] {
            track.set_turns(b, &[up; 2]);
        }
        track.set_hips(&[Vec3::ZERO, Vec3::Y * 0.1]);
        m.base.kind = BaseKind::Track(Arc::new(track));
        let own = lib.set_own(&m).unwrap();
        let w = at(&mut lib, &bones, &own, 1.0);
        let arm = place(&w, "L_hand") - place(&w, "L_armRoot");
        assert!(arm.normalize().y > 0.99, "{arm:?}");
        let hip = place(&w, "M_hip").y - rest.hip_height();
        assert!((hip - 0.1 * rest.hip_height()).abs() < 0.02, "{hip}");
    }

    /// `cargo test --profile quick -p data sampling_costs -- --ignored --nocapture`: what posing
    /// one kid costs per frame, alone and with a clip faded in. Prints a checksum of the matrices
    /// so a change that is meant to be exact can be shown to be.
    #[test]
    #[ignore = "a measurement"]
    fn sampling_costs() {
        let Some((mut lib, bones)) = library("sampling_costs") else { return };
        let entries: Vec<_> = lib.all_entries.iter().filter(|e| e.frame_count() > 8).take(6).cloned().collect();
        let calls = 3000;
        // The packs are read on first use; that is not what a frame pays.
        for e in &entries {
            let clip = ClipSample { entry: e, secs: 0.0, looping: true, held: None, effects: true };
            lib.sample_layers(&bones, &clip, &[]).unwrap();
        }
        for with_fade in [false, true] {
            let mut sum = 0u64;
            let start = std::time::Instant::now();
            for i in 0..calls {
                let clip = ClipSample { entry: &entries[i % 6], secs: i as f32 * 0.0137, looping: true, held: None, effects: true };
                let fade = ClipSample { entry: &entries[(i + 1) % 6], secs: i as f32 * 0.011, looping: true, held: None, effects: true };
                let layers = [(&fade, 0.3)];
                let (skin, world, _) = lib.sample_layers(&bones, &clip, if with_fade { &layers } else { &[] }).unwrap();
                for m in skin.iter().chain(&world) {
                    sum = m.to_cols_array().iter().fold(sum, |s, v| s.wrapping_mul(31).wrapping_add(v.to_bits() as u64));
                }
            }
            let each = start.elapsed().as_secs_f64() * 1e6 / calls as f64;
            eprintln!("{} clip: {each:.1} us a pose, checksum {sum}", if with_fade { "crossfaded" } else { "plain" });
        }
    }
}

mod size_tests {
    use super::*;
    use crate::game::mesh::load_mesh_file;

    /// The bones whose length from their parent says how big the kid is. Shoulders, spine and neck
    /// are left out: the clips slide them about on purpose (a shrug lifts the shoulders).
    const LIMBS: [&str; 10] = ["L_legRoot", "R_legRoot", "L_knee", "R_knee", "L_foot", "R_foot", "L_elbow", "R_elbow", "L_hand", "R_hand"];

    #[test]
    fn the_core_of_the_body_keeps_its_size() {
        assert!(["M_head", "M_spine", "M_hip", "M_neckTop"].iter().all(|n| is_core_bone(n)));
        assert!(!["L_hand", "M_WingBTip", "M_capFTip", "M_headAUX"].iter().any(|n| is_core_bone(n)));
    }

    /// Dozing off squashed the head to a third of it and a belly scratch doubled the spine. No
    /// emote of the game may change how big the kid is: every limb stays as long as it is at
    /// rest, and the body's core is never scaled.
    #[test]
    fn no_emote_makes_the_kid_smaller_or_bigger() {
        let Some(root) = crate::testing::game_root("no_emote_makes_the_kid_smaller_or_bigger") else { return };
        let catalog = crate::kid::catalog::AssetCatalog::load(&root).unwrap();
        let mut lib = AnimLibrary::load(&root.join("data")).unwrap();
        let item = catalog.items.iter().find(|it| it.name == "CharSkyKid_Body_ClassicShortPants").unwrap();
        let body = load_mesh_file(catalog.resolve_mesh_path(&item.raw.mesh).unwrap()).unwrap();
        let at = |name: &str| body.bones.iter().position(|b| b.name == name).unwrap_or_else(|| panic!("no bone {name}"));
        let rest: Vec<(usize, usize, f32)> = LIMBS
            .iter()
            .map(|n| {
                let (i, p) = (at(n), body.bones[at(n)].parent.unwrap());
                (i, p, body.bones[i].inv_bind.inverse().w_axis.truncate().distance(body.bones[p].inv_bind.inverse().w_axis.truncate()))
            })
            .collect();
        let entries: Vec<AnimEntryMeta> = lib.all_entries.iter().filter(|e| e.category == AnimCategory::Emote && e.is_animated()).cloned().collect();
        assert!(entries.len() > 300, "{} emote clips", entries.len());
        let mut worst = (0.0f32, String::new());
        let mut played = 0;
        for e in &entries {
            for k in 0..=8 {
                let Some((_, world)) = lib.sample_pose_matrices(&body.bones, e, 0.0, true, k as f32 / 8.0, false, 1.0) else { continue };
                played += 1;
                for &(i, p, length) in &rest {
                    let now = world[i].w_axis.truncate().distance(world[p].w_axis.truncate());
                    let off = (now / length.max(1e-3) - 1.0).abs();
                    if off > worst.0 {
                        worst = (off, format!("{} at {}/8: {} is {now:.2} from its parent, {length:.2} at rest", e.name, k, body.bones[i].name));
                    }
                }
                for name in ["M_hip", "M_spine", "M_chest", "M_neckTop", "M_head"] {
                    let m = world[at(name)];
                    let scale = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate().length());
                    assert!(scale.iter().all(|s| (s - 1.0).abs() < 0.02), "{} at {k}/8 scales {name} by {scale:?}", e.name);
                }
            }
        }
        eprintln!("{} clips, {played} poses; the biggest change of a limb is {:.1}%: {}", entries.len(), worst.0 * 100.0, worst.1);
        assert!(worst.0 < 0.05, "{}", worst.1);
    }
}

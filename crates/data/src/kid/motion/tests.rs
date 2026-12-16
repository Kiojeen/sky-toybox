use super::*;

fn nod(deg: f32) -> Pose {
    let mut p = Pose::default();
    p.set("M_head", [deg, 0.0, 0.0]);
    p
}

fn head(m: &Motion, f: f32) -> f32 {
    m.bend(f).turns.first().map_or(0.0, |(_, q)| degrees_of(*q)[0])
}

#[test]
fn poses_pass_through_their_keys() {
    for ease in Ease::ALL {
        for looping in [false, true] {
            let mut m = Motion { looping, ..Motion::default() };
            for (f, d) in [(0, 0.0), (20, 40.0), (40, -30.0)] {
                m.set_key(f, nod(d));
            }
            m.keys.iter_mut().for_each(|k| k.ease = ease);
            for (f, d) in [(0.0, 0.0), (20.0, 40.0), (40.0, -30.0)] {
                assert!((head(&m, f) - d).abs() < 0.05, "{ease:?} {f}");
                if ease != Ease::Hold {
                    assert!((head(&m, (f - 0.001f32).max(0.0)) - d).abs() < 0.1, "{ease:?} {f} from before");
                }
            }
            let end = if looping { 0.0 } else { -30.0 };
            if ease != Ease::Hold {
                assert!((head(&m, 60.0) - end).abs() < 0.1, "{ease:?} {looping}: {}", head(&m, 60.0));
            }
        }
    }
}

#[test]
fn flowing_keys_have_no_jolt() {
    let mut m = Motion::default();
    for (f, d) in [(5, 10.0), (20, 50.0), (33, -20.0), (50, 0.0)] {
        m.set_key(f, nod(d));
    }
    let at = |f: f32| head(&m, f.rem_euclid(60.0));
    for k in 0..600 {
        let f = k as f32 * 0.1;
        let (a, b, c) = (at(f - 0.1), at(f), at(f + 0.1));
        assert!(((c - b) - (b - a)).abs() < 0.12, "at {f}: {a} {b} {c}");
    }
    // Keys that all agree stay put.
    let mut still = Motion::default();
    still.set_key(0, nod(25.0));
    still.set_key(30, nod(25.0));
    assert!((0..60).all(|f| (head(&still, f as f32) - 25.0).abs() < 0.01));
}

#[test]
fn keys_are_set_moved_and_stretched() {
    let mut m = Motion::default();
    m.set_key(10, nod(10.0));
    m.set_key(30, nod(30.0));
    m.set_key(10, nod(12.0));
    assert_eq!(m.keys.len(), 2);
    assert_eq!(m.pose(10), nod(12.0));
    let between = m.pose(20);
    m.set_key(20, between.clone());
    assert_eq!(m.pose(20), between, "a key set from what is shown changes nothing there");
    assert_eq!(m.move_keys(&[20, 30], 500), [50, 60]);
    assert_eq!(m.move_keys(&[50], -40), [10]);
    assert_eq!(m.keys.iter().map(|k| k.frame).collect::<Vec<_>>(), [10, 60], "it takes the place of the one there");
    m.set_frames(20, false);
    assert_eq!(m.frames, 60, "no key is cut off");
    m.set_frames(120, true);
    assert_eq!((m.frames, m.keys[0].frame, m.keys[1].frame, m.base.speed), (120, 20, 120, 0.5));
}

#[test]
fn a_pose_mirrors_there_and_back() {
    let mut p = Pose { shift: [1.0, 2.0, 3.0], ..Pose::default() };
    p.set("L_armRoot", [10.0, 20.0, 30.0]);
    p.set("M_head", [5.0, 6.0, 7.0]);
    let m = p.mirrored();
    assert_eq!(m.turns["R_armRoot"], [10.0, -20.0, -30.0]);
    assert_eq!(m.mirrored(), p);
}

#[test]
fn files_come_back_and_bad_ones_are_refused() {
    let mut t = Track::new(3);
    t.set_turns("M_head", &[Quat::IDENTITY, Quat::from_rotation_x(0.5), Quat::from_rotation_x(1.0)]);
    t.set_turns("M_chest", &[Quat::IDENTITY; 3]);
    t.set_hips(&[Vec3::ZERO, Vec3::X * 0.1, Vec3::X * 0.2]);
    let mut m = Motion { name: "Wave".into(), base: Base { kind: BaseKind::Track(Arc::new(t)), ..Base::default() }, ..Motion::default() };
    m.set_key(7, nod(30.0));
    let back = Motion::from_file(&m.to_file().unwrap()).unwrap();
    assert_eq!(back, m);
    let BaseKind::Track(t) = &back.base.kind else { panic!() };
    assert!((t.turn("M_head", 1.5).unwrap().angle_between(Quat::IDENTITY) - 0.75).abs() < 1e-3);
    assert!((t.hips(9.0).x - 0.2).abs() < 1e-3);

    for bad in ["", "{}", "[1]", r#"{"kind":"else","version":1,"animation":{}}"#, r#"{"kind":"sky-toybox-animation","version":9,"animation":{}}"#] {
        assert!(Motion::from_file(bad).is_err(), "{bad}");
    }
    let odd = r#"{"kind":"sky-toybox-animation","version":1,"animation":{"frames":0,"base":{"kind":{"track":{"frames":50,"turns":{"M_head":[1,2,3]}}}},
        "keys":[{"frame":0,"pose":{"turns":{"nobody":[1,2,3],"M_head":[999,0,0]},"shift":[1e9,0,0]}},{"frame":90}]}}"#;
    let m = Motion::from_file(odd).unwrap();
    assert_eq!((m.frames, m.keys.len(), &m.base.kind), (1, 1, &BaseKind::Standing));
    assert_eq!((m.keys[0].pose.turns.len(), m.keys[0].pose.turns["M_head"][0], m.keys[0].pose.shift[0]), (1, 180.0, MAX_SHIFT));
}

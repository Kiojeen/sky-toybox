use super::runtime::wrap_pi;
use super::*;
use crate::game::mesh::Bone;
use glam::{Mat4, Quat, Vec3};

/// A kid-like rig in model space (facing -Z): a cape chain hanging behind the chest and a hair
/// chain behind the head. Bones point along their +Y axis, so the chains point down.
fn rig() -> (Vec<Bone>, Vec<Mat4>) {
    let down = Quat::from_rotation_z(std::f32::consts::PI);
    let spec: [(&str, Option<usize>, Vec3, Quat); 9] = [
        ("M_root", None, Vec3::ZERO, Quat::IDENTITY),
        ("M_chest", Some(0), Vec3::new(0.0, 9.5, -0.8), Quat::IDENTITY),
        ("M_capBRoot", Some(1), Vec3::new(0.0, 9.3, 0.4), down),
        ("M_capBMid", Some(2), Vec3::new(0.0, 7.9, 0.7), down),
        ("M_capBTip", Some(3), Vec3::new(0.0, 6.5, 1.0), down),
        ("M_head", Some(1), Vec3::new(0.0, 14.0, -0.8), Quat::IDENTITY),
        ("M_hairBRoot", Some(5), Vec3::new(0.0, 13.5, 0.3), down),
        ("M_hairBMid", Some(6), Vec3::new(0.0, 12.6, 0.5), down),
        ("M_hairBTip", Some(7), Vec3::new(0.0, 11.7, 0.7), down),
    ];
    let world: Vec<Mat4> = spec.iter().map(|(_, _, p, r)| Mat4::from_rotation_translation(*r, *p)).collect();
    let bones = spec
        .iter()
        .zip(&world)
        .map(|((name, parent, _, _), w)| Bone { name: name.to_string(), parent: *parent, inv_bind: w.inverse() })
        .collect();
    (bones, world)
}

/// World matrices after the wind at `t`.
fn posed(bones: &[Bone], rest: &[Mat4], t: f32, frame: &WindFrame, layers: Option<&WindLayers>) -> Vec<Mat4> {
    let mut w = rest.to_vec();
    apply_wind(bones, &mut w, t, frame, layers, [Vec3::ZERO; 2]);
    w
}

/// Where the cloth at the end of bone `i` is (a point 1.4 units down the bone).
fn end_of(w: &[Mat4], i: usize) -> Vec3 {
    w[i].transform_point3(Vec3::Y * 1.4)
}

fn max_diff(a: &[Mat4], b: &[Mat4]) -> f32 {
    a.iter()
        .zip(b)
        .flat_map(|(x, y)| x.to_cols_array().into_iter().zip(y.to_cols_array()).map(|(p, q)| (p - q).abs()))
        .fold(0.0, f32::max)
}

fn frame_for(preset: WindPreset) -> WindFrame {
    let mut s = WindSettings::default();
    s.set_preset(preset);
    WindFrame { avatar_yaw: 0.4, ..WindFrame::still(s.params()) }
}

#[test]
fn pose_repeats_after_one_loop_for_every_bone() {
    let (bones, rest) = rig();
    for preset in WindPreset::ALL {
        let frame = frame_for(preset);
        let p = frame.params.period;
        for k in 0..23 {
            let t = 3.0 + k as f32 * p / 23.0;
            let a = posed(&bones, &rest, t, &frame, None);
            let b = posed(&bones, &rest, t + p, &frame, None);
            let c = posed(&bones, &rest, t + 4.0 * p, &frame, None);
            assert!(max_diff(&a, &b) < 2e-4, "{preset:?} t={t}: {}", max_diff(&a, &b));
            assert!(max_diff(&a, &c) < 5e-4, "{preset:?} t={t}+4P: {}", max_diff(&a, &c));
        }
    }
}

/// One-sided velocities either side of `t` differ by how much.
fn kink(f: &dyn Fn(f32) -> Vec3, t: f32, h: f32) -> f32 {
    let (a, b, c) = (f(t - h), f(t), f(t + h));
    ((c - b) / h - (b - a) / h).length()
}

#[test]
fn motion_is_smooth_across_the_loop_seam_and_between_keys() {
    let (bones, rest) = rig();
    let frame = frame_for(WindPreset::Windy);
    let p = frame.params.period;
    let tip = |t: f32| end_of(&posed(&bones, &rest, t, &frame, None), 4);
    let h = 0.004;
    // A smooth curve's one-sided velocities differ by about accel·h everywhere; a seam would
    // stand out against the ordinary points.
    let ordinary = (1..40).map(|k| kink(&tip, 10.0 + k as f32 * p / 41.3, h)).fold(0.0f32, f32::max);
    for seam in [10.0 * p, 11.0 * p, 12.0 * p] {
        let at = kink(&tip, seam, h);
        assert!(at <= ordinary * 1.5 + 1e-3, "kink at the loop seam: {at} vs {ordinary}");
    }
    // Velocity at t and t + P agree.
    let vel = |t: f32| (tip(t + h) - tip(t - h)) / (2.0 * h);
    assert!((vel(20.3) - vel(20.3 + p)).length() < 0.02);

    // The clip interpolation is C1 at every key and at the wrap.
    let keys: Vec<Quat> = (0..6)
        .map(|k| Quat::from_euler(glam::EulerRot::XYZ, 0.3 * (k as f32).sin(), 0.2 * (k as f32 * 1.7).cos(), 0.1 * k as f32))
        .collect();
    let comp = |ph: f32| Vec4::from(sample_loop(&keys, ph)).truncate();
    for k in 0..=6 {
        let u = k as f32 / 6.0;
        let hh = 1e-3;
        let d = ((comp(u + hh) - comp(u)) / hh - (comp(u) - comp(u - hh)) / hh).length();
        assert!(d < 0.05, "key {k}: derivative jumps by {d}");
    }
    for k in 0..6 {
        assert!(sample_loop(&keys, k as f32 / 6.0).angle_between(keys[k]) < 1e-4, "passes through key {k}");
    }
}

/// Phase (radians) of the `n`th harmonic of a series sampled evenly over one loop.
fn harmonic_phase(xs: &[f32], n: u32) -> f32 {
    let (mut re, mut im) = (0.0f32, 0.0f32);
    for (k, x) in xs.iter().enumerate() {
        let a = TAU * n as f32 * k as f32 / xs.len() as f32;
        re += x * a.cos();
        im -= x * a.sin();
    }
    im.atan2(re)
}

fn amplitude(xs: &[f32]) -> f32 {
    let mean = xs.iter().sum::<f32>() / xs.len() as f32;
    xs.iter().map(|x| (x - mean).abs()).fold(0.0, f32::max)
}

#[test]
fn the_wave_runs_down_each_chain_and_grows_toward_the_tip() {
    let (bones, rest) = rig();
    let frame = frame_for(WindPreset::Breeze);
    let p = frame.params.period;
    let n = 480;
    for (root, mid, tip) in [(2, 3, 4), (6, 7, 8)] {
        let mut series = [vec![], vec![], vec![]];
        for k in 0..n {
            let w = posed(&bones, &rest, k as f32 * p / n as f32, &frame, None);
            for (s, i) in series.iter_mut().zip([root, mid, tip]) {
                // Displacement from rest along the downwind side, where the flutter shows.
                s.push((end_of(&w, i) - end_of(&rest, i)).length());
            }
        }
        let amps: Vec<f32> = series.iter().map(|s| amplitude(s)).collect();
        assert!(amps[0] < amps[1] && amps[1] < amps[2], "amplitude should grow root → tip: {amps:?}");
        let c = frame.params.cycles;
        let lag = |a: &[f32], b: &[f32]| wrap_pi(harmonic_phase(a, c) - harmonic_phase(b, c));
        let root_to_tip = lag(&series[0], &series[2]);
        assert!(root_to_tip > 0.05 && root_to_tip < 2.5, "the tip should trail the root: {root_to_tip} rad");
    }
    // Hair moves less than the cape.
    let mut cape = vec![];
    let mut hair = vec![];
    for k in 0..n {
        let w = posed(&bones, &rest, k as f32 * p / n as f32, &frame, None);
        cape.push((end_of(&w, 4) - end_of(&rest, 4)).length());
        hair.push((end_of(&w, 8) - end_of(&rest, 8)).length());
    }
    assert!(amplitude(&hair) < amplitude(&cape));
}

#[test]
fn nothing_goes_nan_or_past_its_limit_even_in_a_violent_storm() {
    let (bones, rest) = rig();
    let mut s = WindSettings::default();
    s.set_preset(WindPreset::Storm);
    s.strength = 3.0;
    s.gustiness = 1.0;
    let frame = WindFrame {
        avatar_velocity: Vec3::new(40.0, -10.0, -90.0),
        kid: 0,
        avatar_yaw_rate: 12.0,
        ..WindFrame::still(s.params())
    };
    for k in 0..200 {
        let t = k as f32 * 0.037;
        let mut w = rest.clone();
        let trail = [Vec3::new(1.5, 0.0, -1.5), Vec3::new(-1.6, 0.0, 0.2)];
        let skin = apply_wind(&bones, &mut w, t, &frame, None, trail);
        assert!(skin.iter().chain(&w).all(|m| m.is_finite()), "NaN at t={t}");
        for i in 0..bones.len() {
            let Some(p) = bones[i].parent else { continue };
            let before = (rest[p].inverse() * rest[i]).to_scale_rotation_translation().1;
            let after = (w[p].inverse() * w[i]).to_scale_rotation_translation().1;
            let limit = max_angle(&bones[i].name) + 1e-3;
            assert!(after.angle_between(before) <= limit, "{} turned {} > {limit}", bones[i].name, after.angle_between(before));
        }
    }
    // A degenerate bone (zero matrix) is skipped, not poisoned.
    let mut w = rest.clone();
    w[3] = Mat4::ZERO;
    let skin = apply_wind(&bones, &mut w, 1.0, &frame, None, [Vec3::ZERO; 2]);
    assert!(skin[2].is_finite() && skin[0].is_finite());
}

#[test]
fn wind_is_fixed_in_the_world_not_to_the_kid() {
    let (bones, rest) = rig();
    let mut s = WindSettings::default();
    s.direction_deg = 10.0;
    let a = WindFrame { avatar_yaw: 0.0, ..WindFrame::still(s.params()) };
    s.direction_deg = 100.0;
    let b = WindFrame { avatar_yaw: 90f32.to_radians(), ..WindFrame::still(s.params()) };
    for t in [0.3, 2.7, 5.1] {
        assert!(max_diff(&posed(&bones, &rest, t, &a, None), &posed(&bones, &rest, t, &b, None)) < 1e-4);
    }
    // Turning the kid alone changes how the cape is blown.
    let c = WindFrame { avatar_yaw: 0.0, ..b };
    assert!(max_diff(&posed(&bones, &rest, 2.7, &b, None), &posed(&bones, &rest, 2.7, &c, None)) > 0.05);
}

/// Largest per-frame jump of the cape and hair tips while `settings` changes at `switch`.
fn worst_step(mut rt: WindRuntime, from: WindSettings, to: WindSettings, frames: usize) -> f32 {
    let (bones, rest) = rig();
    let dt = 1.0 / 60.0;
    let mut prev: Option<[Vec3; 2]> = None;
    let mut worst = 0.0f32;
    for k in 0..frames {
        let s = if k < frames / 3 { from } else { to };
        rt.step(dt, &s);
        let frame = rt.frame(&s, 0.0, false, false);
        let w = posed(&bones, &rest, k as f32 * dt, &frame, None);
        let tips = [end_of(&w, 4), end_of(&w, 8)];
        if let Some(p) = prev {
            worst = worst.max((tips[0] - p[0]).length()).max((tips[1] - p[1]).length());
        }
        prev = Some(tips);
    }
    worst
}

#[test]
fn toggling_and_changing_presets_blend_without_popping() {
    let on = WindSettings::default();
    let off = WindSettings { enabled: false, ..on };
    let mut stormy = on;
    stormy.set_preset(WindPreset::Storm);
    let warm = |s: &WindSettings| {
        let mut rt = WindRuntime::default();
        rt.snap(s);
        rt
    };
    // Steady motion sets the scale: a frame of ordinary wind moves the tip this much.
    let steady = worst_step(warm(&stormy), stormy, stormy, 600);
    for (name, from, to) in [
        ("switch on", off, on),
        ("switch off", on, off),
        ("breeze → storm", on, stormy),
        ("storm → calm", stormy, { let mut c = on; c.set_preset(WindPreset::Calm); c }),
        ("turn the wind", on, WindSettings { direction_deg: on.direction_deg + 150.0, ..on }),
        ("faster loop", on, WindSettings { speed: 2.0, ..on }),
    ] {
        let worst = worst_step(warm(&from), from, to, 600);
        assert!(worst <= steady * 1.1 + 1e-3, "{name}: a {worst} jump in one frame (steady wind moves {steady})");
    }
    // Without easing, switching on would jump.
    let (bones, rest) = rig();
    let mut rt = warm(&off);
    let quiet = posed(&bones, &rest, 1.0, &rt.frame(&off, 0.0, false, false), None);
    rt.snap(&on);
    let loud = posed(&bones, &rest, 1.0 + 1.0 / 60.0, &rt.frame(&on, 0.0, false, false), None);
    let steady_on = worst_step(warm(&on), on, on, 600);
    assert!((end_of(&quiet, 4) - end_of(&loud, 4)).length() > steady_on * 2.0);
}

#[test]
fn the_cape_trails_a_moving_kid_then_settles() {
    let (bones, rest) = rig();
    let calm = WindParams { strength: 0.0, ..WindSettings::default().params() };
    let mut springs = PartSprings::default();
    let dt = 1.0 / 60.0;
    // Running forward (the kid faces -Z).
    let run = WindFrame { avatar_velocity: Vec3::new(0.0, 0.0, -12.0), ..WindFrame::still(calm) };
    let mut trail = [Vec3::ZERO; 2];
    for k in 0..120 {
        trail = springs.update(&bones, &rest, k as f32 * dt, &run);
    }
    assert!(trail[0].z > 0.6, "the cape should stream back: {:?}", trail[0]);
    let w = {
        let mut w = rest.clone();
        apply_wind(&bones, &mut w, 2.0, &run, None, trail);
        w
    };
    assert!(end_of(&w, 4).z > end_of(&rest, 4).z + 0.3, "the cape tip moves back");
    // Stopping: it swings past rest a little, then settles.
    let stop = WindFrame::still(calm);
    let mut overshoot = 0.0f32;
    for k in 120..480 {
        trail = springs.update(&bones, &rest, k as f32 * dt, &stop);
        overshoot = overshoot.max(-trail[0].z);
    }
    assert!(overshoot > 0.01 && overshoot < 0.5, "a soft overshoot: {overshoot}");
    assert!(trail[0].length() < 0.02, "settled: {:?}", trail[0]);
    // Turning swings it out to the side.
    let mut springs = PartSprings::default();
    let spin = WindFrame { avatar_yaw_rate: 3.0, ..WindFrame::still(calm) };
    for k in 0..60 {
        trail = springs.update(&bones, &rest, k as f32 * dt, &spin);
    }
    assert!(trail[0].x.abs() > 0.1, "turning swings the cape: {:?}", trail[0]);
    // Repeating a moment (tiled captures) does not step the spring again.
    let again = springs.update(&bones, &rest, 59.0 * dt, &spin);
    assert_eq!(again, trail);
}

#[test]
fn captures_span_whole_wind_loops() {
    // A 36-frame turntable at 24 fps (1.5 s) against an 8 s loop: the loop is squeezed to fit.
    let fit = fit_capture(36, 24, 8.0, true);
    assert_eq!(fit.frames, 36);
    assert!((fit.period - 1.5).abs() < 1e-5);
    // A 10 s turntable grows to one 8 s loop... and a 13 s one to two.
    let fit = fit_capture(240, 24, 8.0, true);
    assert_eq!(fit.frames, 192);
    assert!((fit.period - 8.0).abs() < 1e-5);
    let fit = fit_capture(13 * 24, 24, 8.0, true);
    assert_eq!(fit.frames, 384);
    // Emotes keep their length; the loop stretches to a whole number of loops in it.
    let fit = fit_capture(150, 24, 4.0, false);
    assert_eq!(fit.frames, 150);
    let loops = 150.0 / 24.0 / fit.period;
    assert!((loops - loops.round()).abs() < 1e-4 && loops >= 1.0);
    // The squeezed loop keeps about the same flutter rate.
    let p = WindSettings::default().params();
    let q = p.with_period(fit.period);
    let rate = |p: WindParams| p.cycles as f32 / p.period;
    assert!((rate(q) / rate(p) - 1.0).abs() < 0.35);
}

#[test]
fn scenes_without_presets_pick_the_nearest() {
    assert_eq!(WindPreset::nearest(0.3), WindPreset::Calm);
    assert_eq!(WindPreset::nearest(1.0), WindPreset::Breeze);
    assert_eq!(WindPreset::nearest(1.5), WindPreset::Windy);
    assert_eq!(WindPreset::nearest(2.4), WindPreset::Storm);
    for p in WindPreset::ALL {
        assert_eq!(WindPreset::nearest(p.strength()), p);
        let s: WindPreset = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(s, p);
    }
}

/// Sky's own clips: the layers load, loop, and lean the cape the way their names say.
#[test]
fn sky_wind_clips_loop_and_lean_the_cape() {
    let Some(root) = crate::testing::game_root("sky_wind_clips_loop_and_lean_the_cape") else {
        return;
    };
    let data = root.join("data");
    let mut lib = crate::kid::anim::AnimLibrary::load(&data).unwrap();
    let layers = WindLayers::from_library(&mut lib).expect("CharKidAnimAdd wind clips");
    for b in ["M_WingBRoot", "M_WingBTip", "L_WingFTip", "M_capBTip", "M_hairBTip", "L_hairSMid"] {
        assert!(layers.bones.contains_key(b), "missing {b}");
    }
    assert!(!layers.bones.keys().any(|k| k.ends_with("AUX") || k.contains("arm") || k.contains("knee")));

    let bin = data.join("assets/initial/Data/Meshes/Bin");
    let path = crate::files::read_dir(&bin)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("Wing_Classic_")))
        .expect("Wing_Classic mesh");
    let mesh = crate::game::mesh::load_mesh_file(&path).unwrap();
    let idle = lib.all_entries.iter().find(|e| e.name == "idleStand").unwrap().clone();
    let (_, rest) = lib.sample_pose_matrices(&mesh.bones, &idle, 0.0, false, 0.0, true, 1.0).unwrap();
    let idx = |n: &str| mesh.bones.iter().position(|b| b.name == n).unwrap();

    // Loops exactly, every bone.
    let frame = frame_for(WindPreset::Windy);
    let p = frame.params.period;
    for k in 0..9 {
        let t = 1.0 + k as f32 * p / 9.0;
        let a = posed(&mesh.bones, &rest, t, &frame, Some(&layers));
        let b = posed(&mesh.bones, &rest, t + p, &frame, Some(&layers));
        assert!(a.iter().all(|m| m.is_finite()));
        assert!(max_diff(&a, &b) < 5e-4, "t={t}: {}", max_diff(&a, &b));
    }

    // Wind toward +Z (the kid's back) streams the cape back; toward -X, to the kid's left.
    let tip = idx("M_WingBTip");
    let mean_tip = |direction_deg: f32| {
        let mut s = WindSettings::default();
        s.set_preset(WindPreset::Storm);
        s.direction_deg = direction_deg;
        s.gustiness = 0.0;
        let f = WindFrame::still(s.params());
        let n = 48;
        (0..n).map(|k| end_of(&posed(&mesh.bones, &rest, k as f32 * f.params.period / n as f32, &f, Some(&layers)), tip)).sum::<Vec3>()
            / n as f32
            - end_of(&rest, tip)
    };
    let back = mean_tip(0.0);
    let left = mean_tip(-90.0);
    assert!(back.z > 0.3, "blown back: {back:?}");
    assert!(left.x < -0.3, "blown to the kid's left: {left:?}");

    // Tips swing further than roots and trail them.
    let frame = frame_for(WindPreset::Breeze);
    let n = 240;
    let (mut r, mut t) = (vec![], vec![]);
    for k in 0..n {
        let w = posed(&mesh.bones, &rest, k as f32 * frame.params.period / n as f32, &frame, Some(&layers));
        r.push((end_of(&w, idx("L_WingBRoot")) - end_of(&rest, idx("L_WingBRoot"))).x);
        t.push((end_of(&w, idx("L_WingBTip")) - end_of(&rest, idx("L_WingBTip"))).x);
    }
    assert!(amplitude(&t) > amplitude(&r) * 1.3, "tip {} vs root {}", amplitude(&t), amplitude(&r));
}

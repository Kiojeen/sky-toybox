//! Home's gates, drawn from several sides, and the count of what reaches the scene.

use super::tests::{Eye, Rig, draw, target_dir, write_png};
use glam::Vec3;

/// An eye at `from` looking at `to`.
fn look(from: Vec3, to: Vec3) -> Eye {
    let f = (to - from).normalize();
    Eye { at: from, yaw: (-f.x).atan2(-f.z), pitch: f.y.asin() }
}

/// Pictures of Home's gates under `target/shots`, for looking at: `TOYBOX_SHOT_TAG` names the set.
#[test]
fn home_gates_from_several_sides() {
    let Some(rig) = Rig::new("home_gates_from_several_sides") else { return };
    let scene = rig.load("CandleSpace");
    let tag = std::env::var("TOYBOX_SHOT_TAG").unwrap_or_else(|_| "now".into());
    let dir = target_dir("shots");
    let views = [
        ("front", Vec3::new(0.5, 2.3, -3.0), Vec3::new(0.0, 2.5, 6.0)),
        ("day", Vec3::new(8.9, 2.0, -1.5), Vec3::new(8.9, 2.5, 4.5)),
        ("rain_side", Vec3::new(12.5, 1.8, 9.5), Vec3::new(5.1, 2.4, 7.7)),
        ("behind", Vec3::new(1.0, 3.0, 15.0), Vec3::new(1.0, 2.0, 4.0)),
        ("night", Vec3::new(-8.5, 2.0, -3.5), Vec3::new(-8.5, 2.2, 0.6)),
        ("storm", Vec3::new(-18.5, 5.0, 6.0), Vec3::new(-18.5, 5.0, -12.7)),
        ("dawn", Vec3::new(11.2, 2.0, -5.0), Vec3::new(11.2, 2.4, 1.0)),
    ];
    let mut r = rig.renderer(&scene, (960, 540));
    for (name, from, to) in views {
        for _ in 0..12 {
            draw(&rig, &mut r, &scene, look(from, to), |_| {});
        }
        write_png(&dir.join(format!("home_{name}_{tag}.png")), 960, 540, &rig.capture(&r));
    }
}

/// Each arch of Home's gates has its base of rocks in the scene, shown, and nothing that can be drawn
/// is lost between the level and the scene.
#[test]
fn home_gates_have_their_rocks_in_the_scene() {
    let Some(rig) = Rig::new("home_gates_have_their_rocks_in_the_scene") else { return };
    let scene = rig.load("CandleSpace");
    assert_eq!(scene.missing_meshes, 0, "every mesh the level names is found");
    let drawn = |mesh: &str| -> Vec<Vec3> {
        scene
            .objects
            .iter()
            .map(|o| &scene.level.objects[o.object])
            .filter(|o| o.mesh == mesh && o.enabled)
            .map(|o| o.transform.w_axis.truncate())
            .collect()
    };
    let arches: Vec<_> = scene.level.objects.iter().filter(|o| o.mesh.starts_with("LevelGates") && o.mesh.ends_with("_02a")).collect();
    assert!(arches.len() >= 5);
    for arch in arches {
        let base = arch.mesh.replace("_02a", "_02b");
        let at = arch.transform.w_axis.truncate();
        assert!(drawn(&base).iter().any(|p| p.distance(at) < 0.1), "{base} is drawn under {}", arch.mesh);
    }
    let shown = scene.level.objects.iter().filter(|o| o.family != data::game::level::ShaderFamily::Hidden).count();
    assert_eq!(scene.objects.len(), shown, "every object that can be seen is in the scene");
}

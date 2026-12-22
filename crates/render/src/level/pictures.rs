//! Pictures of levels for judging their colours by eye, before and after a change. They show the
//! game's content, so they stay under `target/` and are never committed.

use super::tests::{Eye, Rig, draw, target_dir, write_png};
use glam::Vec3;

/// `TOYBOX_TAG` names the folder under `target/level-looks`; `TOYBOX_LEVELS` picks the levels;
/// `TOYBOX_BY_NAME` draws the materials as before the game's list of shaders was read, with the
/// renderer guessing from the shaders' names; `TOYBOX_WITHOUT` turns one switch off everywhere
/// (`colour`, `self_lit`, `no_uv` or `dazzle`), to see what it changes.
#[test]
#[ignore = "for looking at"]
fn level_looks() {
    let Some(rig) = Rig::new("level_looks") else { return };
    let tag = std::env::var("TOYBOX_TAG").unwrap_or_else(|_| "now".into());
    let dir = target_dir(&format!("level-looks/{tag}"));
    let levels = std::env::var("TOYBOX_LEVELS")
        .unwrap_or_else(|_| "CandleSpace,Dawn,Prairie_ButterflyFields,Rain,Sunset,SunsetVillage,Dusk,NightDesert,Night,MainStreet,Storm".into());
    for name in levels.split(',') {
        if rig.install.level(name).is_none() {
            eprintln!("{name}: not in this install");
            continue;
        }
        let mut scene = rig.load(name);
        if std::env::var("TOYBOX_BY_NAME").is_ok() {
            for o in &mut scene.level.objects {
                o.params.defines = None;
            }
        }
        if let Ok(without) = std::env::var("TOYBOX_WITHOUT") {
            for d in scene.level.objects.iter_mut().filter_map(|o| o.params.defines.as_mut()) {
                match without.as_str() {
                    "colour" => d.colour = false,
                    "self_lit" => d.self_lit = false,
                    "no_uv" => d.no_uv = false,
                    "dazzle" => d.dazzle = false,
                    other => panic!("TOYBOX_WITHOUT: no switch called {other}"),
                }
            }
        }
        let mut r = rig.renderer(&scene, (960, 540));
        let spawn = Eye::spawn(&scene);
        let views = [("a", spawn), ("b", Eye { yaw: 2.2, ..spawn }), ("c", Eye { yaw: 3.7, ..spawn }), ("d", Eye { yaw: 5.2, ..spawn }), ("top", Eye::overview(&scene))];
        for (view, eye) in views {
            // A little above the kid's eyes and looking slightly down, to see the ground too.
            let eye = if view == "top" { eye } else { Eye { at: eye.at + Vec3::Y * 2.0, pitch: -0.15, ..eye } };
            for i in 0..16 {
                draw(&rig, &mut r, &scene, eye, |f| {
                    f.dt = if i == 0 { 0.0 } else { 1.0 };
                    f.show_disabled = false;
                });
            }
            write_png(&dir.join(format!("{name}-{view}.png")), 960, 540, &rig.capture(&r));
        }
        eprintln!("{name}: done");
    }
}

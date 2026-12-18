//! Made-up scenes with known answers. No game, no GPU.

use glam::{Vec3, vec3};
use data::game::Progress;
use print::*;
use std::sync::Arc;

mod support;
use support::shapes::*;


fn assert_solid(f: &Figure) {
    for m in f.pieces.iter().map(|p| &p.mesh).chain([&*f.assembled]) {
        let t = m.topology();
        assert!(t.is_manifold(), "{t:?}");
        let (lo, _) = m.bounds();
        assert!(lo.z.abs() < 1e-4, "base at {}", lo.z);
        assert!(m.volume_and_centre().0 > 0.0);
        assert_eq!(m.colors.len(), m.triangles.len());
        // On the bed with a face, not a point.
        let flat: f32 = (0..m.triangles.len())
            .filter(|&t| m.corners(t).iter().all(|p| p.z < 1e-4))
            .map(|t| m.cross(t).length() / 2.0)
            .sum();
        assert!(flat > 1.0, "only {flat} mm² on the bed");
    }
}

fn volume(f: &Figure) -> f32 {
    f.assembled.volume_and_centre().0 as f32
}

fn close(a: f32, b: f32, part: f32) {
    assert!((a / b - 1.0).abs() < part, "{a} is not close to {b}");
}

#[test]
fn intersecting_cubes_become_one_solid() {
    let s = scene(vec![
        cuboid("A", Vec3::ZERO, Vec3::splat(2.0), false),
        cuboid("B", Vec3::splat(1.0), Vec3::splat(3.0), false),
    ]);
    let f = solidify(&s, &plain(30.0), &Progress::default()).unwrap();
    assert_solid(&f);
    assert_eq!(f.assembled.topology().shells, 1);
    close(volume(&f), 15_000.0, 0.02);
}

#[test]
fn an_inner_cavity_is_filled() {
    let s = scene(vec![
        cuboid("Outside", Vec3::ZERO, Vec3::splat(3.0), false),
        cuboid("Inside", Vec3::splat(1.0), Vec3::splat(2.0), true),
    ]);
    let f = solidify(&s, &plain(30.0), &Progress::default()).unwrap();
    assert_solid(&f);
    assert_eq!(f.assembled.topology().shells, 1);
    close(volume(&f), 27_000.0, 0.02);
}

#[test]
fn an_open_sheet_gets_the_smallest_wall() {
    // Upright, one-sided, with no thickness at all.
    let sheet = mesh(
        "Sheet",
        vec![Vec3::ZERO, vec3(2.0, 0.0, 0.0), vec3(2.0, 3.0, 0.0), vec3(0.0, 3.0, 0.0)],
        vec![0, 1, 2, 0, 2, 3],
        [1.0; 4],
    );
    let mut p = plain(30.0);
    p.min_wall = 1.2;
    let f = solidify(&scene(vec![sheet]), &p, &Progress::default()).unwrap();
    assert_solid(&f);
    let r = check(&f, &CheckSettings { min_wall: 1.0, ..Default::default() }, &Progress::default()).unwrap();
    close(volume(&f), 30.0 * 20.0 * 1.2, 0.12);
    let mut walls = r.pieces[0].thickness.clone();
    walls.sort_by(f32::total_cmp);
    close(walls[walls.len() / 2], 1.2, 0.1);
}

#[test]
fn a_ball_keeps_its_volume_and_stands_on_every_stand() {
    let s = scene(vec![sphere(1.0)]);
    let mut p = plain(40.0);
    let f = solidify(&s, &p, &Progress::default()).unwrap();
    close(volume(&f), 4.0 / 3.0 * std::f32::consts::PI * 8000.0, 0.02);
    p.stand = StandSettings::default();
    p.text.text = "B&8".into();
    let mut printer = Printer::default();
    let ball = printer.build(&s, &PrintSettings { text: Default::default(), ..p.clone() }, &Progress::default()).unwrap();
    for shape in StandShape::ALL {
        for place in [TextPlace::Rim, TextPlace::Top] {
            for style in [TextStyle::Embossed, TextStyle::Engraved] {
                p.stand.shape = shape;
                p.text.place = place;
                p.text.style = style;
                // The flat cut without a stand belongs to the body, everything else is quick.
                assert!(shape == StandShape::None || !printer.needs_body(&s, &p));
                let f = printer.build(&s, &p, &Progress::default()).unwrap();
                assert_solid(&f);
                if shape != StandShape::None {
                    assert!(f.notes.iter().all(|n| !matches!(n, Note::TextLeftOut { .. })), "{shape:?} {place:?}: {:?}", f.notes);
                    assert!(f.assembled.regions.contains(&Region::Text));
                    // Embossed letters add, engraved ones take away; the holes in B, & and 8 stay.
                    assert_ne!(volume(&f), volume(&ball));
                    let r = check(&f, &CheckSettings { quick: true, ..Default::default() }, &Progress::default()).unwrap();
                    assert!(r.watertight() && r.stands(), "{shape:?} {:?}", r.balance);
                } else {
                    break;
                }
            }
        }
        if shape == StandShape::None {
            // Back to the body with a sunk foot.
            p.stand.shape = StandShape::Round;
            printer.build(&s, &p, &Progress::default()).unwrap();
        }
    }
}

#[test]
fn loose_parts_are_tied_on_or_dropped_and_said_so() {
    let s = scene(vec![
        cuboid("Body", Vec3::ZERO, vec3(2.0, 3.0, 2.0), false),
        cuboid("Bead", vec3(2.3, 2.0, 0.8), vec3(2.7, 2.4, 1.2), false),
    ]);
    let mut p = plain(30.0);
    let f = solidify(&s, &p, &Progress::default()).unwrap();
    assert_solid(&f);
    assert_eq!(f.assembled.topology().shells, 1);
    assert!(matches!(&f.notes[..], [Note::Connected { name, count: 1, .. }] if name == "Bead"), "{:?}", f.notes);
    p.loose = LoosePieces::Remove;
    let f = solidify(&s, &p, &Progress::default()).unwrap();
    assert_solid(&f);
    assert!(matches!(&f.notes[..], [Note::Removed { name, count: 1, .. }] if name == "Bead"), "{:?}", f.notes);
}

#[test]
fn hollowing_saves_material_and_opens_to_the_outside() {
    let s = scene(vec![cuboid("Block", Vec3::ZERO, vec3(2.0, 3.0, 2.0), false)]);
    let mut p = plain(45.0);
    p.hollow = HollowSettings { enabled: true, wall: 2.0, drain_height: 6.0, ..Default::default() };
    let f = solidify(&s, &p, &Progress::default()).unwrap();
    assert_solid(&f);
    // One shell: the inside and the outside meet in the drain holes.
    assert_eq!(f.assembled.topology().shells, 1, "{:?}", f.notes);
    close(volume(&f), 30.0 * 30.0 * 45.0 - 26.0 * 26.0 * 41.0, 0.12);
}

#[test]
fn split_pieces_plug_together() {
    let s = scene(vec![cuboid("Block", Vec3::ZERO, vec3(2.0, 4.0, 2.0), false)]);
    let mut p = plain(40.0);
    p.split.enabled = true;
    p.split.cuts = vec![CutAt::Height(25.0), CutAt::Plane { point: [0.0, 0.0, 10.0], normal: [0.3, 0.0, 1.0] }];
    let f = solidify(&s, &p, &Progress::default()).unwrap();
    assert_solid(&f);
    assert_eq!(f.pieces.len(), 3, "{:?}", f.notes);
    let whole = volume(&f);
    let parts: f32 = f.pieces.iter().map(|p| p.mesh.volume_and_centre().0 as f32).sum();
    // Pegs add what the sockets take, less the play around them.
    close(parts, whole, 0.01);
    assert!(parts < whole + 1.0);
    // Put back with their transforms they fill the same box.
    let (lo, hi) = f
        .pieces
        .iter()
        .flat_map(|p| p.mesh.positions.iter().map(|v| p.place.transform_point3(*v)))
        .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let (a, b) = f.assembled.bounds();
    assert!((lo - a).length() < 0.05 && (hi - b).length() < 0.05, "{lo} {hi} {a} {b}");
}

#[test]
fn a_palette_leaves_only_its_colours() {
    let mut ball = sphere(1.0);
    // Four shades in a texture, one per quarter of the width.
    let px: Vec<u8> = [[250, 10, 10, 255], [240, 20, 10, 255], [10, 10, 240, 255], [10, 20, 250, 255u8]].concat();
    ball.diffuse_rgba = Some(Arc::new((4, 1, px)));
    ball.base_color_rgba = [1.0; 4];
    ball.uvs = ball.positions.iter().map(|p| [(p[0] + 1.0) / 2.0 * 0.98 + 0.01, 0.5]).collect();
    let mut p = plain(30.0);
    p.palette = Some(2);
    let f = solidify(&scene(vec![ball]), &p, &Progress::default()).unwrap();
    let palette = f.palette.as_ref().unwrap();
    assert_eq!(palette.colors.len(), 2);
    assert!(f.assembled.colors.iter().all(|c| palette.colors.contains(c)));
    assert!(palette.colors.iter().any(|c| c[0] > 200) && palette.colors.iter().any(|c| c[2] > 200));
}

#[test]
fn cancelling_stops_and_bad_scenes_are_errors() {
    let s = scene(vec![sphere(1.0)]);
    let progress = Progress::default();
    progress.request_cancel();
    assert!(solidify(&s, &plain(30.0), &progress).is_err());
    let ok = Progress::default();
    assert!(solidify(&scene(vec![]), &plain(30.0), &ok).is_err());
    let broken = mesh("Broken", vec![Vec3::NAN, Vec3::ONE, Vec3::X], vec![0, 1, 2, 9, 9, 9, 1], [1.0; 4]);
    assert!(solidify(&scene(vec![broken]), &plain(30.0), &ok).is_err());
}

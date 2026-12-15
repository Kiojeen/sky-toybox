//! Real kids from the user's install. Every test returns early without one.

mod support;

use sky_data::game::Progress;
use sky_print::*;
use support::{Kid, kid_scene};

fn draft() -> PrintSettings {
    let mut s = PrintSettings { detail: Detail::Draft, ..Default::default() };
    s.text.text = "Juno".into();
    s
}

fn assert_printable(f: &Figure) -> Report {
    let r = check(f, &CheckSettings::default(), &Progress::default()).unwrap();
    for (p, m) in r.pieces.iter().zip(&f.pieces) {
        assert!(p.topology.is_manifold(), "{}: {:?}", p.name, p.topology);
        assert!(p.volume_mm3 > 0.0);
        assert!(m.mesh.bounds().0.z.abs() < 1e-4);
        assert_eq!(p.overhang.len(), m.mesh.positions.len());
        assert_eq!(p.thickness.len(), m.mesh.positions.len());
    }
    r
}

#[test]
fn default_kid_stands_is_split_and_exported() {
    let Some(scene) = kid_scene("default_kid", Kid::default()) else { return };
    let mut printer = Printer::default();
    let mut s = draft();
    let f = printer.build(&scene, &s, &Progress::default()).unwrap();
    let r = assert_printable(&f);
    assert!(r.stands());
    assert_eq!(r.pieces[0].topology.shells, 1);
    assert!((r.pieces[0].size.z - s.height - s.stand.height).abs() < 2.0, "{}", r.pieces[0].size);
    assert!(f.contact_mm2 > 7.0);
    assert!(f.notes.iter().all(|n| !matches!(n, Note::PostAdded | Note::TextLeftOut { .. })), "{:?}", f.notes);

    s.split.enabled = true;
    s.split.cuts = vec![CutAt::Waist, CutAt::Neck];
    s.palette = Some(4);
    assert!(!printer.needs_body(&scene, &s));
    let f = printer.build(&scene, &s, &Progress::default()).unwrap();
    assert_printable(&f);
    assert!(f.pieces.len() >= 3);

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    for format in Format::ALL {
        let files = write(&f, &dir.join("kid"), &ExportSettings { format, ..Default::default() }).unwrap();
        assert!(std::fs::metadata(&files[0]).unwrap().len() > 100_000);
        std::fs::remove_file(&files[0]).unwrap();
    }
}

#[test]
fn big_hair_cape_and_a_held_umbrella() {
    let items = ["CharSkyKid_Hair_MeteorPigtails", "CharSkyKid_Wing_AP15Krill_01", "CharSkyKid_Prop_Umbrella"];
    let Some(scene) = kid_scene("big_outfit", Kid { items: &items, prop_in_hand: true, ..Default::default() }) else { return };
    let f = solidify(&scene, &draft(), &Progress::default()).unwrap();
    let r = assert_printable(&f);
    // The canopy is there: far wider than the kid.
    assert!(r.pieces[0].size.x > 60.0, "{}", r.pieces[0].size);
    // Its lining swaps sides with the top; that must not tear it into crumbs.
    let lost: usize = f.notes.iter().map(|n| if let Note::Removed { count, .. } = n { *count } else { 0 }).sum();
    assert!(lost < 10, "{:?}", f.notes);
}

#[test]
fn a_flying_kid_gets_a_post_and_a_sane_size() {
    let Some(scene) = kid_scene("flying_kid", Kid { clip: "Fly0", time: 1.0, ..Default::default() }) else { return };
    let mut s = draft();
    s.post.mode = PostMode::On;
    let f = solidify(&scene, &s, &Progress::default()).unwrap();
    let r = assert_printable(&f);
    assert!(f.notes.contains(&Note::PostAdded));
    assert!(r.stands());
    assert!(r.pieces[0].size.max_element() < s.height * 1.6, "{}", r.pieces[0].size);
}

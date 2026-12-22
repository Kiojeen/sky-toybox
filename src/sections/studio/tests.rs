//! The panels of the avatar section, driven as a person would, against the game's own data.

use crate::core::{Action, Section};
use crate::dev::{SIZES, Window};

fn avatar(name: &str) -> Option<Window> {
    let mut w = Window::open(name, SIZES[1].1)?;
    w.settle();
    w.app.actions.push(Action::Go(Section::Avatar));
    w.frames(4);
    w.settle();
    Some(w)
}

#[test]
fn a_held_prop_brings_its_own_movements() {
    let Some(mut w) = avatar("studio-held-prop") else { return };
    w.app.actions.push(Action::Wear("CharSkyKid_Prop_Harp".into()));
    w.frames(4);
    w.tab("Outfit");
    w.settle();
    for step in ["Take out", "Hold", "Play", "Put away"] {
        assert!(w.find(step).is_some(), "no button {step}");
    }
    w.hit("Take out");
    w.frames(4);
    let clips: Vec<String> = w.app.session.project.kid().unwrap().play.clips.iter().map(|c| c.name.clone()).collect();
    assert_eq!(clips, ["harpTakeOut", "harpIdlePose"]);
    w.hit("Play");
    w.frames(4);
    assert_eq!(w.app.session.project.kid().unwrap().play.clips[0].name, "harpFastPlayLoop");
    // A prop without such movements has no buttons.
    w.app.actions.push(Action::Wear("CharSkyKid_Prop_Table".into()));
    w.frames(4);
    assert!(w.find("Take out").is_none());
}

#[test]
fn a_star_leads_to_its_spirit() {
    let Some(mut w) = avatar("studio-stars") else { return };
    w.tab("Looks");
    w.settle();
    w.tab("Star maps");
    w.frames(4);
    let world = w.app.lib.world.clone().unwrap();
    let c = w.app.lib.outfits.clone().unwrap();
    let wearable = super::dressed(&world, &c);
    let map = world.constellations.iter().find(|m| m.spirit_stars().next().is_some()).unwrap();
    assert!(w.find(&map.title(&world.strings)).is_some(), "the map is not named on screen");
    // The first star of the first map whose spirit can be worn whole.
    let (n, star) = map.spirit_stars().enumerate().find(|(_, s)| wearable.iter().any(|&i| world.spirits[i].id == s.item)).unwrap();
    let spirit = world.spirit(&star.item).unwrap();
    let name = world.strings.spirit_name(&star.item).unwrap_or_else(|| data::world::source::sentence(&star.item));
    w.hit(&format!("{}. {name}", n + 1));
    w.frames(4);
    let kid = w.app.session.project.kid().unwrap();
    for (slot, piece) in &spirit.outfit {
        assert_eq!(kid.outfit.items.get(slot), Some(piece), "{slot:?}");
    }
}

#[test]
fn the_pieces_of_a_level_come_in_groups_and_can_be_gone_to_moved_and_hidden() {
    use crate::stage::Selection;
    let Some(mut w) = Window::open("studio-pieces", SIZES[1].1) else { return };
    w.settle();
    w.app.actions.push(Action::Go(Section::World));
    w.frames(2);
    w.settle();
    w.app.actions.push(Action::UseLevel("Prairie_ButterflyFields".into()));
    let start = std::time::Instant::now();
    while !w.app.stage.set().is_ready() {
        w.frame();
        assert!(start.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    w.settle();
    w.tab("Scene");
    w.settle();
    let pieces = w.app.stage.set().pieces().to_vec();
    let n = pieces.len();
    let title = w.app.lib.level("Prairie_ButterflyFields").unwrap().title.clone();
    let head = format!("{title} ({n} pieces)");
    w.hit(&head);
    w.frames(3);
    // The ground comes first, and things of one kind are one row that opens.
    let mut groups: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (i, p) in pieces.iter().enumerate() {
        groups.entry(super::pieces::group_of(p)).or_default().push(i);
    }
    assert!(groups.len() < n / 2, "{} groups for {n} pieces", groups.len());
    assert!(w.find(&format!("Terrain ({})", groups["Terrain"].len())).is_some());
    w.shot("pieces-list");

    // A piece picked on the stage opens its group and is shown in the list.
    // The first group after the ground, so that its row is near the top of the list.
    let mut order: Vec<(&String, &Vec<usize>)> = groups.iter().filter(|(k, m)| m.len() > 2 && *k != "Terrain" && crate::stage::level::movable(&pieces[m[0]])).collect();
    order.sort_by_key(|(k, _)| k.to_lowercase());
    let (key, members) = order[0];
    let i = members[members.len() / 2];
    w.app.stage.selection = Selection::Piece(i);
    w.frames(4);
    let name = pieces[i].label.clone().unwrap_or_else(|| crate::stage::place::pretty_name(&pieces[i].mesh_name));
    let k = members.iter().position(|m| *m == i).unwrap() + 1;
    assert!(w.find(&name).or_else(|| w.find(&format!("{name} {k}"))).is_some(), "{name} is not shown");
    assert!(w.find(&format!("{key} ({})", members.len())).is_some(), "no row for {key}");
    w.shot("pieces-revealed");

    // Hiding the whole group with its eye, and showing it again.
    w.hit(&format!("Show {key} ({})", members.len()));
    w.frames(2);
    let hidden = |w: &Window| w.app.session.project.scene().level.as_ref().unwrap().hidden.clone();
    assert!(members.iter().all(|m| hidden(&w).contains(m)));
    w.hit(&format!("Show {key} ({})", members.len()));
    w.frames(2);
    assert!(hidden(&w).is_empty());

    // The selected piece: taken to, moved and put back.
    w.tab("Selected");
    w.settle();
    w.shot("pieces-selected");
    let kid = w.app.session.project.kid().unwrap().at.offset;
    w.hit("Take the kid there");
    w.frames(3);
    assert_ne!(w.app.session.project.kid().unwrap().at.offset, kid);
    let (lo, hi) = w.app.stage.pieces_box(&[i]).unwrap();
    let at = glam::Vec3::from(w.app.session.project.kid().unwrap().at.offset);
    assert!(glam::Vec2::new(at.x - (lo.x + hi.x) * 0.5, at.z - (lo.z + hi.z) * 0.5).length() < (hi - lo).length() + 8.0);
    w.app.session.project.scene_mut().level.as_mut().unwrap().moved.insert(i, crate::core::project::PieceMove { by: [10.0, 0.0, 0.0], ..Default::default() });
    w.frames(3);
    assert!(w.find("Put back").is_some());
    w.shot("pieces-moved");
    w.hit("Put back");
    w.frames(2);
    assert!(w.app.session.project.scene().level.as_ref().unwrap().moved.is_empty());
    w.hit("Hide");
    w.frames(2);
    assert!(hidden(&w).contains(&i));
    assert!(w.find("Show").is_some());
}

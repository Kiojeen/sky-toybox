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

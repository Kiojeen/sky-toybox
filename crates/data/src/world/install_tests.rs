//! Checks against a real install. Skipped where there is none.

use super::camera_spots::SpotKind;
use super::spirits::{LessonKind, Role, Spirit};
use super::*;
use crate::game::mesh::load_mesh_file;
use crate::kid::anim::embedded_frame_skin;
use crate::kid::catalog::AssetCatalog;
use crate::testing::game_root;
use std::sync::OnceLock;

/// The world is loaded once for all tests here.
fn world(test: &str) -> Option<&'static World> {
    static WORLD: OnceLock<World> = OnceLock::new();
    let root = game_root(test)?;
    Some(WORLD.get_or_init(|| World::load(&root)))
}

fn teachers(w: &World, kind: LessonKind) -> Vec<(&Spirit, &spirits::Lesson)> {
    let all = w.spirits.iter().filter(|s| s.named).filter_map(|s| Some((s, s.teaches.as_ref()?)));
    all.filter(|(_, l)| l.kind == kind).collect()
}

/// Prints the sizes and the share of things that have names, for `--nocapture`.
#[test]
fn every_part_loads() {
    let Some(w) = world("world::every_part_loads") else { return };
    let o = &w.outfits;
    eprintln!("world loaded in {:.1} ms", w.load_time.as_secs_f64() * 1000.0);
    eprintln!(
        "{} strings, {} landmarks, {} outfits, {} props",
        w.strings.len(),
        w.landmarks.len(),
        o.outfits.len(),
        o.props.len()
    );
    eprintln!("{} seasons, {} characters, {} creatures", w.seasons.len(), w.spirits.len(), w.creatures.len());
    eprintln!(
        "{} maps, {} camera spots, {} sounds",
        w.constellations.len(),
        w.camera_spots.len(),
        w.sounds.sounds.len()
    );
    assert_eq!(w.warnings, Vec::<String>::new());
    assert!(w.strings.len() > 10_000 && w.landmarks.len() >= 60);
    assert!(o.outfits.len() > 1_500 && o.props.len() > 400);
    assert!(w.constellations.len() >= 45 && w.camera_spots.len() > 5_000);
    assert!(w.sounds.sounds.len() > 5_000 && w.anim_packs.len() > 400);
    assert!(w.creatures.len() >= 60 && w.spirits.len() > 500);
}

#[test]
fn closet_items_can_be_described() {
    let Some(w) = world("world::closet_items_can_be_described") else { return };
    let closet: Vec<&str> = w.outfits.outfits.iter().filter(|o| o.in_closet).map(|o| o.name.as_str()).collect();
    let named = closet.iter().filter(|o| w.strings.item_name(o).is_some()).count();
    let worn = closet.iter().filter(|o| !w.worn_by(o).is_empty()).count();
    let dated = w.outfits.outfits.iter().filter(|o| o.in_closet && w.strings.season_name(&o.season).is_some()).count();
    let any = closet.iter().filter(|o| w.strings.item_name(o).is_some() || !w.worn_by(o).is_empty()).count();
    let props = w.outfits.props.iter().filter(|p| w.strings.prop_name(&p.name).is_some()).count();
    eprintln!("closet {}: {named} named, {worn} worn by a spirit, {any} either, {dated} dated", closet.len());
    eprintln!("props {}: {props} named", w.outfits.props.len());
    assert!(named >= 40 && worn >= 450 && dated >= 900);
}

#[test]
fn seasons_are_in_order() {
    let Some(w) = world("world::seasons_are_in_order") else { return };
    let numbers: Vec<u32> = w.seasons.iter().filter_map(|s| s.number).collect();
    assert!(numbers.len() >= 31);
    assert_eq!(numbers, (2..2 + numbers.len() as u32).collect::<Vec<_>>());
    for s in w.seasons.iter().filter(|s| s.number.is_some()) {
        assert!(w.strings.season_name(&s.key).is_some(), "{}", s.key);
        assert!(s.constellation.is_some() && !s.items.is_empty() && !s.spirits.is_empty(), "{}", s.key);
    }
    assert_eq!(w.season("season_07").map(|s| s.name.as_str()), Some("Season of Sanctuary"));
    let full = |s: &&seasons::Season| s.accent.is_some() && s.spirits.len() >= 4;
    assert!(w.seasons.iter().filter(|s| s.number.is_some()).filter(full).count() >= 31);
    assert!(w.seasons.iter().filter(|s| s.number.is_none()).count() > 60);
}

#[test]
fn spirits_dress_from_the_catalogue() {
    let Some(w) = world("world::spirits_dress_from_the_catalogue") else { return };
    let catalog = AssetCatalog::load(&game_root("catalogue").unwrap()).unwrap();
    let known: std::collections::HashSet<&str> = catalog.items.iter().map(|i| i.name.as_str()).collect();
    let (mut pieces, mut found, mut unknown) = (0, 0, 0);
    for s in &w.spirits {
        unknown += s.unknown_pieces;
        pieces += s.outfit.len();
        found += s.outfit.iter().filter(|(_, name)| known.contains(name.as_str())).count();
    }
    eprintln!("{pieces} pieces resolved, {unknown} unknown, {found} in the catalogue");
    assert!(unknown * 100 < pieces);
    assert!(found * 100 >= pieces * 95);
    let mut roles: HashMap<Role, usize> = HashMap::new();
    for s in &w.spirits {
        *roles.entry(s.role).or_default() += 1;
    }
    let named = w.spirits.iter().filter(|s| s.named).count();
    let bare: Vec<&str> =
        w.spirits.iter().filter(|s| s.role == Role::Spirit && s.outfit.is_empty()).map(|s| s.id.as_str()).collect();
    eprintln!("{roles:?}, {named} named; spirits without an outfit {bare:?}");
    let taught = w.spirits.iter().filter(|s| s.role == Role::Spirit);
    assert!(taught.clone().count() >= 140);
    for s in taught {
        assert!(s.named && (s.teaches.is_some() || !s.season.is_empty()), "{}", s.id);
    }
}

#[test]
fn lessons_lead_to_clips_and_sounds() {
    let Some(w) = world("world::lessons_lead_to_clips_and_sounds") else { return };
    for (kind, clips_at_least, sounds_at_least) in [
        (LessonKind::Emote, 98, 90),
        (LessonKind::Action, 100, 80),
        (LessonKind::Stance, 100, 0),
        (LessonKind::Call, 0, 100),
    ] {
        let all = teachers(w, kind);
        let silent: Vec<&str> =
            all.iter().filter(|(_, l)| w.sounds_of(l).is_empty()).map(|(s, _)| s.id.as_str()).collect();
        let still: Vec<&str> =
            all.iter().filter(|(_, l)| w.clips_of(l).is_empty()).map(|(s, _)| s.id.as_str()).collect();
        let named = all.iter().filter(|(s, _)| w.strings.emote_name(&s.id).is_some()).count();
        eprintln!("{kind:?}: {} taught, {named} named, without clips {still:?}, without sounds {silent:?}", all.len());
        assert!(!all.is_empty());
        assert!((all.len() - still.len()) * 100 >= all.len() * clips_at_least);
        assert!((all.len() - silent.len()) * 100 >= all.len() * sounds_at_least);
    }
}

#[test]
fn creatures_load_and_move() {
    let Some(w) = world("world::creatures_load_and_move") else { return };
    for c in &w.creatures {
        let body = c.load_body().unwrap();
        let size = body.size * c.scale;
        eprintln!(
            "{:30} {:24} {:6.2} {:6.2} {:6.2} m, {} bones, idle {:?}, travel {:?}",
            c.mesh,
            c.label,
            size.x,
            size.y,
            size.z,
            body.bones.len(),
            c.idle_clip().map(|c| c.name.as_str()),
            c.travel_clip().map(|c| c.name.as_str())
        );
        assert!(size.is_finite() && size.max_element() > 0.05 && size.max_element() < 250.0, "{}", c.mesh);
        assert_eq!(body.animated, !body.bones.is_empty(), "{}", c.mesh);
        // Either a timeline or a formula moves it.
        assert!(body.animated || c.motion.is_some(), "{}", c.mesh);
        assert!(c.material.is_some() && !c.levels.is_empty(), "{}", c.mesh);
    }
}

#[test]
fn a_named_range_moves_the_creature() {
    let Some(w) = world("world::a_named_range_moves_the_creature") else { return };
    for mesh in ["CharSkyRayCAnim", "CharSkyLighthornAdultAnim", "CharCrabBAnim", "AP21_Deer"] {
        let c = w.creature(mesh).unwrap();
        let clip = c.travel_clip().or(c.idle_clip()).unwrap();
        let body = load_mesh_file(&c.path).unwrap();
        let (a, b) = (clip.first_key(), clip.first_key() + (clip.last - clip.first) / 2);
        let (a, b) = (embedded_frame_skin(&body, a).unwrap(), embedded_frame_skin(&body, b).unwrap());
        assert!(a.iter().zip(&b).any(|(a, b)| !a.abs_diff_eq(*b, 1e-4)), "{mesh} {}", clip.name);
    }
}

#[test]
fn camera_spots_are_usable() {
    let Some(w) = world("world::camera_spots_are_usable") else { return };
    let mut kinds: HashMap<SpotKind, usize> = HashMap::new();
    for s in &w.camera_spots {
        *kinds.entry(s.kind).or_default() += 1;
        assert!(s.pos.is_finite() && s.look.is_normalized() && s.up.is_normalized(), "{s:?}");
        assert!(s.look.dot(s.up).abs() < 1e-3 && (5.0..=120.0).contains(&s.fov), "{s:?}");
        assert!(!s.label.is_empty());
    }
    eprintln!("{kinds:?}");
    assert!(kinds[&SpotKind::Shrine] >= 50 && kinds[&SpotKind::Spirit] >= 250 && kinds[&SpotKind::Meditation] >= 80);
    assert!(w.spots_in("sunsetcolosseum").count() > 3);
}

#[test]
fn maps_are_connected() {
    let Some(w) = world("world::maps_are_connected") else { return };
    for map in &w.constellations {
        assert!(!map.stars.is_empty(), "{}", map.key);
        assert!(map.links.iter().all(|&[a, b]| a < map.stars.len() && b < map.stars.len() && a != b), "{}", map.key);
        assert!(map.normalised().iter().flatten().all(|v| (-1.001..=1.001).contains(v)), "{}", map.key);
    }
}

#[test]
fn sounds_resolve() {
    let Some(w) = world("world::sounds_resolve") else { return };
    let events: Vec<&str> =
        w.anim_packs.iter().flat_map(|p| &p.clips).flat_map(|c| &c.sounds).map(|s| s.event.as_str()).collect();
    let found = events.iter().filter(|e| w.sounds.find(e).is_some()).count();
    eprintln!("{found} of {} clip sounds resolve", events.len());
    assert!(events.len() > 5_000 && found * 100 >= events.len() * 99);

    let levels = discover_levels(&assets_dir(&game_root("levels").unwrap()));
    let used: Vec<&str> = levels.iter().flat_map(|l| w.sounds.in_level(&l.id)).map(|s| s.event.as_str()).collect();
    let found = used.iter().filter(|e| w.sounds.find(e).is_some()).count();
    let named = levels.iter().filter(|l| w.strings.level_name(&l.id).is_some()).count();
    eprintln!("{found} of {} level sounds resolve; {named} of {} levels named", used.len(), levels.len());
    assert!(found * 100 >= used.len() * 97);
    assert!(named >= 55);
}

#[test]
fn levels_have_music() {
    let Some(w) = world("world::levels_have_music") else { return };
    let levels = discover_levels(&assets_dir(&game_root("levels").unwrap()));
    let (mut themed, mut automatic, mut none) = (0, 0, Vec::new());
    for l in &levels {
        let tracks = w.sounds.level_music(&l.id);
        match tracks.first() {
            Some(t) if t.is_ambient() => themed += 1,
            _ => none.push(l.id.as_str()),
        }
        automatic += tracks.first().is_some_and(|t| t.auto) as usize;
    }
    eprintln!("{themed} of {} levels have a theme, {automatic} start one by themselves; none for {none:?}", levels.len());
    assert!(themed >= 80 && automatic >= 25);
    let prairie = w.sounds.level_music("Prairie_Cave");
    assert!(prairie[0].auto && prairie[0].path.ends_with("/dayhub"), "{:?}", prairie.first());
}

#[test]
fn other_languages_load() {
    let Some(root) = game_root("world::other_languages_load") else { return };
    let all = strings::languages(&root);
    assert!(all.len() >= 10 && all.iter().any(|l| l == strings::ENGLISH));
    for language in all.iter().filter(|l| *l != strings::ENGLISH) {
        let s = strings::Strings::load(&root, language).unwrap();
        assert!(s.season_name("season_07").is_some(), "{language}");
        assert_ne!(strings::language_label(language), language);
    }
}

#[test]
fn a_missing_install_is_empty_but_explained() {
    let w = World::load(Path::new("/nonexistent/sky"));
    assert!(w.spirits.is_empty() && w.seasons.is_empty() && w.creatures.is_empty() && w.camera_spots.is_empty());
    assert!(w.sounds.sounds.is_empty() && w.strings.is_empty());
    assert!(w.warnings.len() >= 6, "{:?}", w.warnings);
}

/// Every emote sits in one of the game's groups, and its clips come in sets 1 and 2 (3 for the
/// one that goes to level 6).
#[test]
fn emotes_have_groups_and_two_levels_of_clips() {
    let Some(w) = world("world::emotes_have_groups_and_two_levels_of_clips") else { return };
    let emotes = teachers(w, LessonKind::Emote);
    let mut groups = std::collections::BTreeMap::<&str, usize>::new();
    let mut levels = std::collections::BTreeSet::new();
    for (_, l) in &emotes {
        *groups.entry(l.category.as_str()).or_default() += 1;
        levels.extend(w.clips_of(l).iter().filter_map(|(_, c)| crate::kid::anim::level_of_name(&c.name)));
    }
    eprintln!("{} emotes by group {groups:?}, clip levels {levels:?}", emotes.len());
    for key in groups.keys().filter(|k| !k.is_empty()) {
        assert!(w.strings.emote_category(key).is_some(), "no heading for {key}");
    }
    assert!(groups.len() >= 6 && emotes.len() >= 100);
    assert!(levels.iter().copied().eq([1, 2, 3]), "{levels:?}");
}

/// Emote levels are two to a clip set: the clips are the odd levels and the even ones add effects.
#[test]
fn emote_families_have_their_levels() {
    use crate::kid::anim::{AnimLibrary, group_emotes};
    use super::spirits::Lesson;
    let Some(w) = world("world::emote_families_have_their_levels") else { return };
    let lib = AnimLibrary::load(&game_root("emote_families_have_their_levels").unwrap().join("data")).unwrap();
    let lessons: Vec<&Lesson> = w.emote_lessons();
    let families = group_emotes(&lib.browser_items, &lessons);
    let count = |n: usize| families.iter().filter(|f| f.levels().len() == n).count();
    eprintln!("{} emote families with levels: {} with 2, {} with 4, {} with 6", families.len(), count(2), count(4), count(6));
    for f in &families {
        let numbers: Vec<u8> = f.levels().iter().map(|l| l.number).collect();
        eprintln!("{:16} max {} levels {numbers:?}", f.id, f.max_level);
        assert!(f.levels().iter().all(|l| l.enhanced == (l.number % 2 == 0) && u32::from(l.number) <= f.max_level));
    }
    let level = |id: &str| families.iter().find(|f| f.id == id).map(|f| f.levels().iter().map(|l| l.number).collect::<Vec<_>>());
    assert_eq!(level("shrug"), Some(vec![1, 2, 3, 4]));
    assert_eq!(level("cry"), Some(vec![3, 4, 5, 6]));
    assert_eq!(level("sparkler"), Some(vec![1, 2]));
    assert!(families.len() > 80);
}

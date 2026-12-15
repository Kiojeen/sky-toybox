//! Between a scene, which the stage shows in its own units, and layouts and designs, which count
//! in the game's level units.

use super::prefs::{SpacesPrefs, key};
use crate::core::project::{LevelRef, Project, Scene, Space};
use crate::stage::build::{new_group, placeable, turn_of};
use crate::stage::level::group_shown;
use anyhow::{Context, Result};
use data::scene::{LEVEL_SCALE, MapMeshPlacement, SpaceItem};
use glam::{Quat, Vec3};
use serde_json::{Map, Value};
use spaces::limits::{Piece, Tally};
use spaces::{Design, DesignItem, Items, Layout, Origin, Place, Placed};
use std::collections::BTreeMap;

/// The level point at the scene's origin.
pub fn middle(scene: &Scene) -> Vec3 {
    let set = scene.level.as_ref().and_then(|l| l.origin).map(Vec3::from);
    set.or(scene.space.as_ref().map(|s| s.place.middle())).unwrap_or_default()
}

/// A point of the game's building grid in the scene's units.
pub fn grid(scene: &Scene) -> Vec3 {
    let m = middle(scene);
    (spaces::snap(m) - m) * LEVEL_SCALE
}

fn at_of(mid: Vec3, p: &MapMeshPlacement) -> Vec3 {
    mid + Vec3::from(p.offset) / LEVEL_SCALE
}

fn is_hidden(scene: &Scene, p: &MapMeshPlacement) -> bool {
    !p.visible || !group_shown(scene, p.group_id.as_deref())
}

fn is_resized(p: &MapMeshPlacement) -> bool {
    (p.scale - 1.0).abs() > 1e-3
}

pub fn tally(scene: &Scene, space: &Space, items: &Items) -> Tally {
    let mid = middle(scene);
    let pieces: Vec<Piece> = scene
        .props
        .iter()
        .enumerate()
        .map(|(index, p)| Piece {
            index,
            item: p.item.as_ref().map(|i| i.name.clone()),
            at: at_of(mid, p),
            turn: turn_of(p),
            resized: is_resized(p),
            hidden: is_hidden(scene, p),
        })
        .collect();
    spaces::limits::tally(&pieces, items, &space.place, space.limit)
}

/// Adds an empty design for `place` to the project and opens it.
pub fn add_scene(project: &mut Project, place: &Place, name: &str, prefs: &SpacesPrefs) -> u64 {
    let id = project.new_id();
    let mut kid = project.new_kid("Kid 1");
    if let Some(k) = project.kid() {
        kid.outfit = k.outfit.clone();
        (kid.height, kid.chibi) = (k.height, k.chibi);
    }
    project.scenes.push(Scene {
        id,
        name: free_name(project, name),
        active: kid.id,
        kids: vec![kid],
        level: Some(LevelRef { origin: Some(place.middle().to_array()), ..LevelRef::new(&place.level) }),
        pedestal: false,
        space: Some(Space {
            place: place.clone(),
            limit: prefs.limits.get(&key(place)).copied(),
            origin: prefs.origins.get(&key(place)).copied(),
            from_game: false,
            notes: String::new(),
        }),
        ..Scene::default()
    });
    project.open = id;
    id
}

/// `name`, or with the first free number after it.
pub fn free_name(project: &Project, name: &str) -> String {
    let taken = |n: &str| project.scenes.iter().any(|s| s.name == n);
    if !taken(name) {
        return name.to_owned();
    }
    (2..).map(|n| format!("{name} {n}")).find(|n| !taken(n)).unwrap_or_default()
}

/// An item of the install, or a stand-in with no shape for one this copy of the game lacks.
fn placed(items: &Items, at: Vec3, turn: Quat, kept: SpaceItem) -> MapMeshPlacement {
    match items.get(&kept.name) {
        Some(i) => placeable(i, at, turn, kept),
        None => {
            let unknown = spaces::Item { title: kept.name.clone(), ..spaces::Item::unknown() };
            placeable(&unknown, at, turn, kept)
        }
    }
}

// ---- designs, our own files ----

/// The open design as a file. Scenery and models that are not items of the game stay behind;
/// their number is returned.
pub fn design_of(scene: &Scene, items: &Items) -> Option<(Design, usize)> {
    let space = scene.space.as_ref()?;
    let (mid, from) = (middle(scene), space.place.middle());
    let mut d = Design::new(&scene.name);
    d.notes = space.notes.clone();
    d.level = space.place.level.clone();
    d.space = space.place.stage.clone();
    // Groups are told apart by name in a file.
    let mut names: BTreeMap<&str, String> = BTreeMap::new();
    for g in &scene.groups {
        let mut name = g.name.clone();
        for n in 2.. {
            if !names.values().any(|x| *x == name) {
                break;
            }
            name = format!("{} {n}", g.name);
        }
        names.insert(&g.id, name);
    }
    for p in &scene.props {
        let Some(i) = &p.item else { continue };
        let title = items.get(&i.name).map(|i| i.title.as_str());
        d.items.push(DesignItem {
            item: i.name.clone(),
            at: round((at_of(mid, p) - from).to_array()),
            turn: round(turn_of(p).to_array()),
            stretch: i.stretch.map(|s| s * p.scale),
            name: p.label.clone().filter(|l| Some(l.as_str()) != title).unwrap_or_default(),
            group: p.group_id.as_deref().and_then(|g| names.get(g)).cloned().unwrap_or_default(),
            locked: p.locked,
            hidden: !p.visible,
        });
    }
    let left = scene.props.len() - d.items.len();
    Some((d, left))
}

fn round<const N: usize>(v: [f32; N]) -> [f32; N] {
    v.map(|v| (v * 10_000.0).round() / 10_000.0 + 0.0)
}

/// The memory of a scene as a file.
pub fn memory_design(scene: &Scene) -> Option<Design> {
    let m = scene.memory.as_ref()?;
    let mut d = Design::new(&scene.name);
    if let Some(l) = &scene.level {
        d.level = l.id.clone();
        d.from = l.origin;
    }
    d.memory = Some(m.clone());
    Some(d)
}

/// Opens a memory from a file as a new scene.
pub fn add_memory(project: &mut Project, d: Design) -> Option<u64> {
    let memory = d.memory?;
    let title = if d.title.trim().is_empty() { "Memory" } else { d.title.trim() };
    let id = super::places::add_memory(project, d.level, title);
    let scene = project.scene_mut();
    if let Some(l) = &mut scene.level {
        l.origin = d.from;
    }
    if let (Some(s), Some(k)) = (memory.steps.first(), scene.kids.first_mut()) {
        (k.at.offset, k.at.yaw_deg) = (s.at, s.yaw);
    }
    scene.memory = Some(memory);
    Some(id)
}

/// Opens a design for a space as a new scene.
pub fn add_design(project: &mut Project, d: &Design, places: &[Place], items: &Items, prefs: &SpacesPrefs) -> Result<u64> {
    let place = places.iter().find(|p| p.level == d.level && (p.stage == d.space || d.space.is_empty()));
    let place = place.with_context(|| format!("It is made for {}, where this copy of the game has no shared space", d.level))?;
    let title = if d.title.trim().is_empty() { "Design" } else { d.title.trim() };
    let id = add_scene(project, place, title, prefs);
    let scene = project.scene_mut();
    if let Some(s) = &mut scene.space {
        s.notes = d.notes.clone();
    }
    let mut groups: BTreeMap<&str, String> = BTreeMap::new();
    for it in &d.items {
        let kept = SpaceItem { stretch: it.stretch, ..SpaceItem::new(&it.item) };
        let mut p = placed(items, Vec3::from(it.at) * LEVEL_SCALE, Quat::from_array(it.turn), kept);
        if !it.name.is_empty() {
            p.label = Some(it.name.clone());
        }
        if !it.group.is_empty() {
            let group = groups.entry(&it.group).or_insert_with(|| new_group(scene, &it.group));
            p.group_id = Some(group.clone());
        }
        (p.locked, p.visible) = (it.locked, !it.hidden);
        scene.props.push(p);
    }
    Ok(id)
}

// ---- layouts, the game's form ----

/// The visible items as the game takes them, measured from `origin`.
pub fn layout_of(scene: &Scene, origin: Origin) -> Option<Layout> {
    let space = scene.space.as_ref()?;
    let (mid, frame) = (middle(scene), space.place.frame(origin));
    let props = scene
        .props
        .iter()
        .filter(|p| !is_hidden(scene, p))
        .filter_map(|p| {
            let i = p.item.as_ref()?;
            let (pos, turn) = frame.from_level(at_of(mid, p), turn_of(p));
            let mut kept = i.kept.clone();
            let mut take = |k: &str| kept.remove(k);
            let kind = take("type").and_then(|v| v.as_str().map(str::to_owned));
            let flag = take("userDataBool").and_then(|v| v.as_bool());
            let version = take("version").and_then(|v| v.as_i64());
            let mut out = Placed::new(&i.name, pos, turn);
            out.stretch = Vec3::from(i.stretch) * p.scale;
            out.kind = kind.unwrap_or(out.kind);
            (out.flag, out.version) = (flag.unwrap_or(false), version.unwrap_or(0));
            out.extra = kept;
            Some(out)
        })
        .collect();
    Some(Layout { level: space.place.level.clone(), stage: space.place.stage.clone(), props })
}

/// Opens a layout of the game's as a new scene. What its positions are measured from may only
/// show once the level stands; see [`measure`].
pub fn add_layout(project: &mut Project, l: &Layout, place: &Place, items: &Items, name: &str, prefs: &SpacesPrefs) -> u64 {
    let id = add_scene(project, place, name, prefs);
    let scene = project.scene_mut();
    let origin = scene.space.as_ref().and_then(|s| s.origin).unwrap_or_else(|| first_origin(place));
    let (mid, frame) = (middle(scene), place.frame(origin));
    for p in &l.props {
        let mut kept: Map<String, Value> = p.extra.clone();
        // Only what differs from a new item.
        if p.kind != "unlock" {
            kept.insert("type".into(), p.kind.clone().into());
        }
        if p.flag {
            kept.insert("userDataBool".into(), true.into());
        }
        if p.version != 0 {
            kept.insert("version".into(), p.version.into());
        }
        let (at, turn) = frame.to_level(p.pos, p.turn);
        let kept = SpaceItem { name: p.name.clone(), stretch: p.stretch.to_array(), kept };
        scene.props.push(placed(items, (at - mid) * LEVEL_SCALE, turn, kept));
    }
    if let Some(s) = &mut scene.space {
        s.from_game = true;
        if place.origins().len() == 1 {
            s.origin = Some(origin);
        }
    }
    id
}

fn first_origin(place: &Place) -> Origin {
    place.origins().first().copied().unwrap_or_default()
}

/// Reads a layout from the game again with its positions measured from `to`.
pub fn measure(scene: &mut Scene, to: Origin) {
    let mid = middle(scene);
    let Some(space) = &mut scene.space else { return };
    let from = space.origin.unwrap_or_else(|| first_origin(&space.place));
    space.origin = Some(to);
    if from == to {
        return;
    }
    let (a, b) = (space.place.frame(from), space.place.frame(to));
    for p in scene.props.iter_mut().filter(|p| p.item.is_some()) {
        let (pos, turn) = a.from_level(at_of(mid, p), turn_of(p));
        let (at, turn) = b.to_level(pos, turn);
        p.offset = ((at - mid) * LEVEL_SCALE).to_array();
        crate::stage::build::set_turn(p, turn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spaces::Area;

    fn place(area: bool) -> Place {
        Place {
            level: "Some_Level".into(),
            stage: "spot".into(),
            points: 100,
            nest: !area,
            open: true,
            shrine: [40.0, 5.0, -20.0],
            area: area.then_some(Area { centre: [12.35, 3.0, -7.7], turn: [0.0, 0.0, 0.0, 1.0], size: [12.0, 6.0, 12.0] }),
            lends: Vec::new(),
        }
    }

    fn items() -> Items {
        Items::sample(&[("Chair", "Chairs", 5, 4), ("Table", "Tables", 15, 2)])
    }

    const FROM_GAME: &str = r#"{"level_id":"Some_Level","stage_id":"spot","props":[
        {"name":"Item_Chair","pos":"(1.5,-2.46,-4.333)","ori":"(0,0.383,0,0.924)","scale":"(1,1,1)","type":"unlock","userDataBool":true,"version":0,"later":7},
        {"name":"Item_New","pos":"(0,0,0)","ori":"(0,0,0,1)","scale":"(1,1,1)","type":"lend","userDataBool":false,"version":2}]}"#;

    #[test]
    fn a_layout_goes_through_a_scene_unchanged() {
        for area in [true, false] {
            let l = Layout::parse(FROM_GAME).unwrap().unwrap();
            let mut p = Project::starter();
            let pl = place(area);
            add_layout(&mut p, &l, &pl, &items(), "Mine", &SpacesPrefs::default());
            let scene = p.scene();
            assert_eq!((scene.name.as_str(), scene.props.len()), ("Mine", 2));
            assert_eq!(scene.space.as_ref().unwrap().origin, area.then_some(Origin::Area), "a nest does not tell yet");
            let back = layout_of(scene, first_origin(&pl)).unwrap();
            assert!(spaces::compare::changes(&l, &back).is_empty(), "{back:?}");
            assert_eq!(back.to_json()["props"], l.to_json()["props"]);
        }
    }

    #[test]
    fn measuring_from_elsewhere_moves_a_layout() {
        let l = Layout::parse(FROM_GAME).unwrap().unwrap();
        let mut p = Project::starter();
        add_layout(&mut p, &l, &place(false), &items(), "Nest", &SpacesPrefs::default());
        let before = p.scene().props[0].offset;
        measure(p.scene_mut(), Origin::Level);
        let after = p.scene().props[0].offset;
        assert!((before[0] - after[0] - 400.0).abs() < 0.01, "{before:?} {after:?}");
        // What would be sent stays the same.
        let back = layout_of(p.scene(), Origin::Level).unwrap();
        assert!(spaces::compare::changes(&l, &back).is_empty());
    }

    #[test]
    fn a_design_goes_through_a_file_unchanged() {
        let (items, prefs, pl) = (items(), SpacesPrefs::default(), place(true));
        let mut p = Project::starter();
        add_scene(&mut p, &pl, "Café", &prefs);
        let s = p.scene_mut();
        let (a, b) = (new_group(s, "Corner"), new_group(s, "Corner"));
        for (i, (g, x)) in [(Some(a), 3.0), (Some(b), -20.0), (None, 7.5)].into_iter().enumerate() {
            let mut q = placed(&items, Vec3::new(x, 0.0, 1.0), Quat::from_rotation_y(0.5 * i as f32), SpaceItem::new("Item_Chair"));
            (q.group_id, q.locked, q.visible) = (g, i == 1, i != 2);
            s.props.push(q);
        }
        s.props.push(MapMeshPlacement::default());
        s.space.as_mut().unwrap().notes = "Mind the step".into();
        let (d, left) = design_of(p.scene(), &items).unwrap();
        assert_eq!((left, d.items.len()), (1, 3));
        assert_eq!((d.items[0].group.as_str(), d.items[1].group.as_str()), ("Corner", "Corner 2"));
        let d = Design::parse(&d.to_text()).unwrap();
        add_design(&mut p, &d, &[pl], &items, &prefs).unwrap();
        assert_eq!((p.scenes.len(), p.scene().name.as_str(), p.scene().props.len()), (3, "Café 2", 3));
        let (again, _) = design_of(p.scene(), &items).unwrap();
        let again = Design::parse(&Design { title: "Café".into(), ..again }.to_text()).unwrap();
        assert_eq!(again, d);
        assert!(add_design(&mut p, &d, &[], &items, &prefs).is_err());
    }

    #[test]
    fn a_memory_goes_through_a_file_unchanged() {
        let mut p = Project::starter();
        super::super::places::add_memory(&mut p, "Dawn".into(), "Hello");
        let s = p.scene_mut();
        s.level.as_mut().unwrap().origin = Some([1.0, 2.0, 3.0]);
        s.memory.as_mut().unwrap().steps = vec![spaces::Step { at: [5.0, 0.0, 1.0], yaw: 30.0, say: "Hi".into(), ..Default::default() }];
        let text = memory_design(s).unwrap().to_text();
        let id = add_memory(&mut p, Design::parse(&text).unwrap()).unwrap();
        let s = p.scene_by_id(id).unwrap();
        assert_eq!((s.name.as_str(), s.kids[0].at.offset, s.level.as_ref().unwrap().origin), ("Hello 2", [5.0, 0.0, 1.0], Some([1.0, 2.0, 3.0])));
        assert_eq!(s.memory, p.scenes[1].memory);
    }

    #[test]
    fn hidden_and_foreign_things_are_not_sent() {
        let (items, pl) = (items(), place(true));
        let mut p = Project::starter();
        add_scene(&mut p, &pl, "A", &SpacesPrefs::default());
        let s = p.scene_mut();
        for x in [0.0, 5.0] {
            s.props.push(placed(&items, Vec3::X * x, Quat::IDENTITY, SpaceItem::new("Item_Table")));
        }
        s.props[1].visible = false;
        s.props.push(MapMeshPlacement::default());
        assert_eq!(layout_of(s, Origin::Area).unwrap().props.len(), 1);
        let t = tally(s, s.space.as_ref().unwrap(), &items);
        assert_eq!((t.used, t.limit, t.fits()), (15, 100, false));
    }
}

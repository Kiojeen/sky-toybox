//! Props stowed on the back lie on it, the way the game carries them.
//!
//! The game puts a prop at `propOffset` in the frame of the cape root bone, turned by `propRot`
//! and then by a fixed axis swap that makes the mesh's +Z point away from the back. A prop with
//! a skeleton of its own is also posed by its own clip: a piano's mesh is stored with its lid
//! open and folds at the start of its take-out clip.

use super::*;

/// How far a stowed prop reaches behind the cape root, and how far its nearest part lies behind
/// it (negative: inside the body), along the direction the back faces. `folded` poses props as
/// the app does; without it the mesh is placed as stored.
fn depth_range(item: &OutfitItem, mesh: &GameMesh, folded: bool) -> (f32, f32) {
    let combine = OutfitCombine::from_items(&[(OutfitSlot::Prop, item)]);
    let cape = default_cape_bone();
    let (pos, _) = if folded {
        compute_bind_adjusted_geometry(OutfitSlot::Prop, item, &combine, mesh, None, None, false)
    } else {
        (mesh.positions.clone(), mesh.normals.clone())
    };
    let seated = folded && item.raw.stays_closed_on_back() && folded_prop_skin(OutfitSlot::Prop, item, mesh).is_some();
    let xf = if seated { folded_prop_world_matrix(cape, &combine) } else { prop_world_matrix(cape, &combine) };
    let back = -bone_axes(cape).z_axis;
    let depths = pos.iter().map(|&p| (xf.transform_point3(p) - cape.w_axis.truncate()).dot(back));
    (depths.clone().fold(f32::MAX, f32::min), depths.fold(f32::MIN, f32::max))
}

/// The blue piano is stored open, standing 6 units off the back, and folds flat at the start of
/// its take-out clip. The yellow one is the same model with another skin that does not fold:
/// it is carried as drawn, in the first pose of the clip, standing against the back.
#[test]
fn a_stowed_piano_lies_flat_on_the_back() {
    let Some(root) = data::testing::game_root("a_stowed_piano_lies_flat_on_the_back") else { return };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    for (name, folds, depth) in [("CharSkyKid_Prop_APPiano_01", true, 2.6), ("CharSkyKid_Prop_APPiano_02", false, 3.0)] {
        let item = &catalog.items[catalog.by_name[name]];
        let mesh = catalog.load_mesh(&item.raw.mesh).expect("path").expect("mesh");
        assert!(item.folds_on_back(), "{name} has a clip that folds it");
        assert_eq!(item.folded_frame(), 1, "{name} folds at the start of its take-out clip");
        assert!(folded_prop_skin(OutfitSlot::Prop, item, &mesh).is_some(), "{name} has a clip in its skeleton");
        let own_fold = embedded_frame_skin(&mesh, item.folded_frame()).expect("clip");
        assert_eq!(fold_stretch(&mesh, &own_fold) <= MAX_FOLD_STRETCH, folds, "{name}: its own skin {} fold", if folds { "should" } else { "must not" });
        let (lo_open, hi_open) = depth_range(item, &mesh, false);
        let (lo, hi) = depth_range(item, &mesh, true);
        eprintln!("{name}: open {lo_open:.1}..{hi_open:.1}, stowed {lo:.1}..{hi:.1}");
        assert!(hi_open > 3.3, "{name} stored open reaches {hi_open:.1} behind the back");
        assert!(hi < depth, "{name} stowed still reaches {hi:.1} behind the back");
        assert!(lo > -0.5, "{name} stowed sinks {lo:.1} into the body");
    }
}

/// The stowed pose of an instrument keeps the model whole: no edge stretches to more than twice
/// its length (the yellow piano folded by the blue one's clip stretches some 7 times), and the
/// piano keeps the size of a piano, not a heap of shards or a flat sheet.
#[test]
fn a_stowed_piano_is_not_torn() {
    let Some(root) = data::testing::game_root("a_stowed_piano_is_not_torn") else { return };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    // Size of the pose each piano is carried in, with a hand's breadth of room.
    for (name, size) in [("CharSkyKid_Prop_APPiano_01", Vec3::new(4.6, 3.2, 2.2)), ("CharSkyKid_Prop_APPiano_02", Vec3::new(5.0, 6.5, 2.7))] {
        let item = &catalog.items[catalog.by_name[name]];
        let mesh = catalog.load_mesh(&item.raw.mesh).expect("path").expect("mesh");
        let skin = folded_prop_skin(OutfitSlot::Prop, item, &mesh).expect("a stowed pose");
        let stretch = fold_stretch(&mesh, &skin);
        assert!(stretch <= MAX_FOLD_STRETCH, "{name} is torn: an edge stretches {stretch:.1} times");
        let (posed, _) = skin_custom_vertices(&mesh, &mesh.positions, &mesh.normals, &skin);
        let (lo, hi) = posed.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), &v| (l.min(v), h.max(v)));
        let got = hi - lo;
        assert!(((got - size).abs().max_element()) < 0.5, "{name} is {got:.1} across, not about {size:.1}");
    }
}

/// Every instrument and tool of the closet that rides on the back stays within a hand's breadth
/// of it: a cello is the deepest at 3.5 units and nothing sticks out like an open piano.
#[test]
fn every_stowed_instrument_stays_close_to_the_back() {
    let Some(root) = data::testing::game_root("every_stowed_instrument_stays_close_to_the_back") else { return };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut checked = 0;
    for item in catalog.items.iter().filter(|i| i.slot == OutfitSlot::Prop && i.raw.in_closet && i.raw.shows_on_back()) {
        if !matches!(item.raw.prop_use(), Some(data::kid::catalog::PropUse::Instrument { .. })) {
            continue;
        }
        let Some(Ok(mesh)) = catalog.load_mesh(&item.raw.mesh) else { continue };
        let (lo, hi) = depth_range(item, &mesh, true);
        assert!(hi < 4.0, "{} reaches {hi:.1} behind the back", item.name);
        assert!(lo > -1.5, "{} sinks {lo:.1} into the body", item.name);
        checked += 1;
    }
    assert!(checked >= 30, "only {checked} instruments checked");
}

/// No folding prop that is not an umbrella is stowed in a torn pose, so a re-skinned copy of a
/// folding model that the clip does not fit cannot get past unseen.
#[test]
fn no_folding_prop_is_stowed_torn() {
    let Some(root) = data::testing::game_root("no_folding_prop_is_stowed_torn") else { return };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    let mut checked = 0;
    for item in catalog.items.iter().filter(|i| i.folds_on_back() && !i.raw.stays_closed_on_back()) {
        let Some(Ok(mesh)) = catalog.load_mesh(&item.raw.mesh) else { continue };
        let Some(skin) = folded_prop_skin(OutfitSlot::Prop, item, &mesh) else { continue };
        let stretch = fold_stretch(&mesh, &skin);
        assert!(stretch <= MAX_FOLD_STRETCH, "{} is stowed torn: an edge stretches {stretch:.1} times", item.name);
        checked += 1;
    }
    assert!(checked >= 3, "only {checked} folding props checked");
}

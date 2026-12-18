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

/// The pianos with a skeleton of their own are stored open, standing 4 to 6 units off the back,
/// and fold flat at the start of their take-out clip.
#[test]
fn a_stowed_piano_lies_flat_on_the_back() {
    let Some(root) = data::testing::game_root("a_stowed_piano_lies_flat_on_the_back") else { return };
    let catalog = AssetCatalog::load(&root).expect("catalog");
    for name in ["CharSkyKid_Prop_APPiano_01", "CharSkyKid_Prop_APPiano_02"] {
        let item = &catalog.items[catalog.by_name[name]];
        let mesh = catalog.load_mesh(&item.raw.mesh).expect("path").expect("mesh");
        assert!(item.folds_on_back(), "{name} has a clip that folds it");
        assert_eq!(item.folded_frame(), 1, "{name} folds at the start of its take-out clip");
        assert!(folded_prop_skin(OutfitSlot::Prop, item, &mesh).is_some(), "{name} has a clip in its skeleton");
        let (lo_open, hi_open) = depth_range(item, &mesh, false);
        let (lo, hi) = depth_range(item, &mesh, true);
        eprintln!("{name}: open {lo_open:.1}..{hi_open:.1}, folded {lo:.1}..{hi:.1}");
        assert!(hi_open > 3.3, "{name} stored open reaches {hi_open:.1} behind the back");
        assert!(hi < 2.6, "{name} folded still reaches {hi:.1} behind the back");
        assert!(lo > -0.5, "{name} folded sinks {lo:.1} into the body");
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

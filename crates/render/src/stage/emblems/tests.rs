use super::*;
use crate::particles::StarShape;
use data::look::{LightingPreset, RenderStyle};

/// A cape cloth: a flat grid across x and y facing along z, 8 by 8 squares of one unit, carried by
/// two bones that share it out smoothly from the top (bone 0) to the bottom (bone 1).
struct Grid {
    positions: Vec<Vec3>,
    bones: Vec<[u8; 4]>,
    weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Grid {
    fn new() -> Self {
        let mut grid = Self { positions: Vec::new(), bones: Vec::new(), weights: Vec::new(), indices: Vec::new() };
        for j in 0..=8 {
            for i in 0..=8 {
                let y = j as f32 - 4.0;
                grid.positions.push(Vec3::new(i as f32 - 4.0, y, 0.0));
                let low = ((4.0 - y) / 8.0).clamp(0.0, 1.0);
                grid.bones.push([0, 1, 0, 0]);
                grid.weights.push([1.0 - low, low, 0.0, 0.0]);
            }
        }
        for j in 0..8u32 {
            for i in 0..8u32 {
                let a = j * 9 + i;
                grid.indices.extend([a, a + 1, a + 9, a + 1, a + 10, a + 9]);
            }
        }
        grid
    }

    fn cloth(&self) -> Cloth<'_> {
        Cloth { positions: &self.positions, bones: &self.bones, weights: &self.weights, indices: &self.indices }
    }

    /// The cloth posed by the bones: the vertices as `skin_custom_vertices` makes them.
    fn posed(&self, skin: &[Mat4]) -> Vec<Vec3> {
        (0..self.positions.len())
            .map(|v| {
                Pin { at: self.positions[v], bones: self.bones[v], weights: self.weights[v] }.posed(skin)
            })
            .collect()
    }
}

fn diamond() -> StarShape {
    StarShape { points: vec![[0.0, 0.5], [0.5, 0.0], [0.0, -0.5], [-0.5, 0.0]], indices: vec![0, 1, 2, 0, 2, 3] }
}

fn fx(place: Mat4) -> Vec<OutfitFxKind> {
    vec![OutfitFxKind::CapeStars { places: vec![place], shapes: vec![diamond(), diamond()] }]
}

/// Weights of `a`, `b` and `c` for the point of their triangle that is nearest to `p`.
fn closest_weights(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let den = 1.0 / (va + vb + vc);
    let (v, w) = (vb * den, vc * den);
    [1.0 - v - w, v, w]
}

/// The distance from `p` to the nearest triangle of the cloth, and how far it is out along the
/// side of that triangle that faces back in the bind pose (negative when the point is inside it),
/// among the triangles of the back of the cape.
pub(super) fn gap(p: Vec3, positions: &[Vec3], bind: &[Vec3], indices: &[u32]) -> (f32, f32) {
    indices
        .chunks_exact(3)
        .filter_map(|t| {
            let corner = |v: &[Vec3]| [t[0], t[1], t[2]].map(|i| v[i as usize]);
            let [a, b, c] = corner(positions);
            let [ba, bb, bc] = corner(bind);
            // Only the back of the cape: an emblem is not on a rim or a fold's far side.
            let facing = (bb - ba).cross(bc - ba).normalize_or_zero().z;
            if facing.abs() < BACK_FACING {
                return None;
            }
            let w = closest_weights(p, a, b, c);
            let at = a * w[0] + b * w[1] + c * w[2];
            let n = (b - a).cross(c - a).normalize_or_zero() * facing.signum();
            Some(((p - at).length(), (p - at).dot(n)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

#[test]
fn an_emblem_lies_a_lift_over_the_cloth_it_was_placed_on() {
    let grid = Grid::new();
    let place = Mat4::from_translation(Vec3::new(0.3, 0.2, 0.3));
    let emblems = Emblems::attach(&fx(place), Mat4::IDENTITY, &grid.cloth());
    let (mut v, mut i) = (Vec::new(), Vec::new());
    emblems.append(CapeLevel::default(), &[Mat4::IDENTITY; 2], &Mat4::IDENTITY, &mut v, &mut i);
    assert_eq!(v.len(), 8, "the emblem and its frame");
    assert_eq!(i.len(), 12);
    // The place floated over the cloth; the emblem was brought down to it.
    let on = |k: usize| Vec3::from(v[k].pos);
    assert!(on(0).abs_diff_eq(Vec3::new(0.3, 0.7, LIFT), 1e-4), "{:?}", on(0));
    assert!(on(1).abs_diff_eq(Vec3::new(0.8, 0.2, LIFT), 1e-4));
}

#[test]
fn an_emblem_follows_the_cloth_when_it_moves_and_bends() {
    let grid = Grid::new();
    let place = Mat4::from_translation(Vec3::new(0.3, 0.2, 0.0));
    let emblems = Emblems::attach(&fx(place), Mat4::IDENTITY, &grid.cloth());
    // The cloth below swings out and the whole cape is turned and moved.
    let skin = [Mat4::IDENTITY, Mat4::from_rotation_x(0.9)];
    let posed = grid.posed(&skin);
    let to_world = Mat4::from_translation(Vec3::new(5.0, 2.0, -1.0)) * Mat4::from_rotation_y(1.1);
    let (mut v, mut i) = (Vec::new(), Vec::new());
    emblems.append(CapeLevel::default(), &skin, &to_world, &mut v, &mut i);
    let inverse = to_world.inverse();
    for vertex in &v {
        let local = inverse.transform_point3(Vec3::from(vertex.pos));
        let (distance, out) = gap(local, &posed, &grid.positions, &grid.indices);
        assert!(distance < 0.15 && out > 0.0, "{distance} {out}");
    }
}

#[test]
fn a_cape_with_no_weights_or_no_pose_keeps_its_emblems_where_they_were_put() {
    let grid = Grid::new();
    let (mut v, mut i) = (Vec::new(), Vec::new());
    // No pose yet.
    let emblems = Emblems::attach(&fx(Mat4::IDENTITY), Mat4::IDENTITY, &grid.cloth());
    emblems.append(CapeLevel::default(), &[], &Mat4::IDENTITY, &mut v, &mut i);
    assert_eq!(v.len(), 8);
    assert!(v.iter().all(|p| Vec3::from(p.pos).z.abs() < 0.1));
    // A cape with no skinning.
    let (bones, weights) = (vec![[0; 4]; 81], vec![[0.0; 4]; 81]);
    let cloth = Cloth { positions: &grid.positions, bones: &bones, weights: &weights, indices: &grid.indices };
    v.clear();
    Emblems::attach(&fx(Mat4::IDENTITY), Mat4::IDENTITY, &cloth).append(CapeLevel::default(), &[Mat4::IDENTITY], &Mat4::IDENTITY, &mut v, &mut i);
    assert_eq!(v.len(), 8);
    // A cape with no emblem place is not an error either.
    v.clear();
    Emblems::attach(&[], Mat4::IDENTITY, &grid.cloth()).append(CapeLevel::default(), &[], &Mat4::IDENTITY, &mut v, &mut i);
    assert!(v.is_empty());
}

/// The most an emblem may be off the cloth in any pose, model units: the lift and what the cloth
/// does between the points that follow it. An emblem that stays behind is a unit off it.
const TOLERANCE: f32 = 0.3;
/// How much deeper than at rest an emblem may go into the cloth where the cape folds on itself, as
/// in a bow, where the cloth under it and the cloth beside it come together: a little more than it
/// floats. (At rest a cape made of overlapping pieces may already have an emblem behind a piece.)
const SINK: f32 = LIFT * 1.5;
/// The same where the cape is crumpled on itself and the nearest cloth may be another fold.
const CRUMPLED: f32 = 0.15;

/// With the strongest breeze, standing, flying, walking and in emotes, every point of every emblem
/// of the kid's cape stays a hair above the cloth as it is posed, and so does the middle of every
/// triangle between them: nothing is left behind it and nothing sinks into it.
#[test]
fn emblems_stay_on_the_cape_in_wind_and_motion() {
    let Some(root) = data::testing::game_root("emblems_stay_on_the_cape_in_wind_and_motion") else {
        return;
    };
    let Some(gpu) = crate::headless::gpu() else {
        return;
    };
    let catalog = data::kid::catalog::AssetCatalog::load(&root).expect("catalog");
    let mut state = AvatarRenderState::new(&gpu);
    state.ensure_size(&gpu, [64, 64]);
    let preset = crate::stage::maps::builtin_map_presets().remove(0);
    state.sync_map(&gpu.device, &gpu.queue, &catalog, &preset, &[]);
    // A cape that has levels, each of the capes with a star of their own among them.
    let capes: Vec<usize> = catalog
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.slot == OutfitSlot::Wing && !OutfitSlot::Wing.is_none_item(it))
        .map(|(id, _)| id)
        .step_by(7)
        .collect();
    let mut lib = data::kid::anim::AnimLibrary::load(&root.join("data")).expect("animations");
    let mut clips: Vec<data::kid::anim::AnimEntryMeta> = Vec::new();
    for key in ["idlestand", "walk", "run", "fly", "glide", "wave", "dance", "bow", "sit"] {
        clips.extend(lib.all_entries.iter().find(|e| e.name.to_ascii_lowercase().contains(key)).cloned());
    }
    for category in [AnimCategory::Emote, AnimCategory::Flight, AnimCategory::Action] {
        clips.extend(lib.all_entries.iter().filter(|e| e.category == category).nth(3).cloned());
    }
    eprintln!("clips: {:?}", clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>());
    let (mut moved, mut checked, mut left_behind) = (0.0f32, 0, 0.0f32);
    for &cape in &capes {
        let mut equipped = catalog.default_equipped();
        equipped.insert(OutfitSlot::Wing, cape);
        state.sync_outfit(&gpu.device, &gpu.queue, &catalog, &equipped, &HashMap::new(), &HashMap::new());
        let name = state.avatars[0].parts.iter().find(|p| p.slot == OutfitSlot::Wing).expect("cape").item_name.clone();
        // How far off the cloth the points of the emblems and the middles of their triangles are,
        // nearest and farthest, and how far out of the cloth, least.
        let reach = |state: &AvatarRenderState, positions: &[Vec3], skin: &[Mat4]| {
            let slot = &state.avatars[0];
            let part = slot.parts.iter().find(|p| p.slot == OutfitSlot::Wing).expect("cape");
            let (mut v, mut i) = (Vec::new(), Vec::new());
            slot.emblems.append(CapeLevel::default(), skin, &Mat4::IDENTITY, &mut v, &mut i);
            assert!(!v.is_empty(), "{name} has no emblems");
            let at = |k: u32| Vec3::from(v[k as usize].pos);
            let middles = i.chunks_exact(3).map(|t| (at(t[0]) + at(t[1]) + at(t[2])) / 3.0);
            let (mut most, mut out) = (0.0f32, f32::MAX);
            for p in v.iter().map(|p| Vec3::from(p.pos)).chain(middles) {
                let (r, o) = gap(p, positions, &part.bind_positions, &part.mesh.indices);
                (most, out) = (most.max(r), out.min(o));
            }
            (most, out)
        };
        let bind = {
            let part = state.avatars[0].parts.iter().find(|p| p.slot == OutfitSlot::Wing).expect("cape");
            reach(&state, &part.bind_positions, &[])
        };
        // A cape with no cloth under its emblems at rest, a scarf or a towel, has nothing to stay on.
        if bind.0 > 0.12 {
            eprintln!("skipped {name}: {bind:?} at rest");
            continue;
        }
        checked += 1;
        let (mut most, mut out) = bind;
        for clip in &clips {
            for t in [0.4f32, 1.7] {
                state.render(
                    &gpu.device,
                    &gpu.queue,
                    &crate::camera::OrbitCamera::default(),
                    LightingPreset::StudioNeutral,
                    RenderStyle::Original,
                    &preset.atmosphere,
                    AvatarPose::RelaxedIdle,
                    Some(&mut lib),
                    Some(clip),
                    t,
                    false,
                    0.0,
                    true,
                    0.5,
                    true,
                    t,
                    AvatarSceneTransform::default(),
                    &CustomPoseState::default(),
                    AvatarSize::default(),
                    1.0,
                    1.0,
                    false,
                );
                let part = state.avatars[0].parts.iter().find(|p| p.slot == OutfitSlot::Wing).expect("cape");
                moved = moved.max(part.posed_positions.iter().zip(&part.bind_positions).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max));
                let (m, o) = reach(&state, &part.posed_positions, &part.last_skin);
                // The cape wave lays the kid on the floor with the cape crumpled under them.
                let sink = if clip.name.starts_with("capeWave") { CRUMPLED } else { SINK };
                assert!(m <= TOLERANCE, "{name} in {} at {t}: an emblem is {m} off the cloth", clip.name);
                assert!(o >= bind.1.min(0.0) - sink, "{name} in {} at {t}: an emblem is {} into the cloth, {} at rest", clip.name, -o, -bind.1);
                (most, out) = (most.max(m), out.min(o));
                // Where the emblems would be if they stayed behind as they did.
                left_behind = left_behind.max(reach(&state, &part.posed_positions, &[]).0);
            }
        }
        eprintln!("{name}: up to {most:.3} off the cloth, down to {out:.3} out of it");
    }
    eprintln!("{checked} of {} capes checked, cloth moved up to {moved:.2}, left behind {left_behind:.2}", capes.len());
    assert!(checked >= 10, "only {checked} capes carry their emblems on the cloth at rest");
    // The poses move the cape a long way, so that an emblem left where it was would be off it.
    assert!(moved > 0.5 && left_behind > 0.5, "the poses did not move the cape ({moved}, {left_behind})");
}

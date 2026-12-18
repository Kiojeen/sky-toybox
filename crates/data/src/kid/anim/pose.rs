//! From bone turns to the matrices meshes are drawn with.

use super::*;

/// Convert local `(scale, rot, pos)` transforms for a character skeleton into final skinning matrices.
pub fn build_skin_matrices_from_locals(
    bones: &[Bone],
    anim_bone_names: &[String],
    anim_bone_parents: &[Option<usize>],
    locals: &[LocalTransform],
) -> Vec<Mat4> {
    build_pose_matrices_from_locals(bones, anim_bone_names, anim_bone_parents, locals).0
}

/// Skinning matrices for `frame` (0-based, clamped) of the clip a rigged prop carries in its own
/// skeleton tail. An umbrella's mesh stores the canopy half open; its clip holds it folded
/// (`umbrellaCloseHold`) or open (`umbrellatakeoutPropHold`). `None` when the mesh has no clip.
pub fn embedded_frame_skin(mesh: &crate::game::mesh::GameMesh, frame: u32) -> Option<Vec<Mat4>> {
    if mesh.bones.is_empty() || mesh.skeleton_tail.is_empty() {
        return None;
    }
    let pack = parse_animpack_bytes(&mesh.name, &mesh.skeleton_tail).ok()?;
    let clip = pack.clips.first()?;
    let locals = pack.sample_frame(clip.f0, clip.f1, frame.clamp(clip.f0, clip.f1))?;
    Some(build_pose_matrices_from_locals(&mesh.bones, &pack.bone_names, &pack.bone_parents, &locals).0)
}

/// Local matrix of an animation root bone. The character stays anchored at the origin facing -Z
/// even on clips with root drift.
fn anchored_root(t: LocalTransform) -> Mat4 {
    Mat4::from_scale_rotation_translation(t.scale, t.rot, Vec3::new(0.0, t.pos.y.clamp(-1.5, 4.0), 0.0))
}

/// World pose of every animation bone, chained along the clip's own hierarchy.
fn anim_world_matrices(parents: &[Option<usize>], locals: &[LocalTransform]) -> Option<Vec<Mat4>> {
    let n = locals.len();
    if parents.len() != n {
        return None;
    }
    let mut world: Vec<Option<Mat4>> = vec![None; n];
    // Parents normally come first; extra passes cover any that don't, and a cycle gives up.
    for _ in 0..n {
        let mut pending = false;
        for ai in 0..n {
            if world[ai].is_some() {
                continue;
            }
            let t = locals[ai];
            world[ai] = match parents[ai] {
                None => Some(anchored_root(t)),
                Some(p) => world[p].map(|pw| pw * Mat4::from_scale_rotation_translation(t.scale, t.rot, t.pos)),
            };
            pending |= world[ai].is_none();
        }
        if !pending {
            return Some(world.into_iter().map(|w| w.unwrap_or(Mat4::IDENTITY)).collect());
        }
    }
    None
}

/// Convert local `(scale, rot, pos)` transforms into `(skin_matrices, posed_world_matrices)`.
///
/// Bones the clip animates take their world pose from the clip's own hierarchy, matched by name.
/// Worn pieces often ship a partial skeleton (hats, mics and gift boxes whose tail starts at
/// `M_hip`, without `M_root`), so chaining the clip's locals through the mesh's parents would
/// drop the transforms of the missing ancestors and treat `M_hip` as the anchored root.
pub fn build_pose_matrices_from_locals(
    bones: &[Bone],
    anim_bone_names: &[String],
    anim_bone_parents: &[Option<usize>],
    locals: &[LocalTransform],
) -> (Vec<Mat4>, Vec<Mat4>) {
    pose_matrices(bones, anim_bone_names, anim_bone_parents, locals, true)
}

/// The same; without `stay`, hips that were moved far on purpose are left there.
pub(super) fn pose_matrices(
    bones: &[Bone],
    anim_bone_names: &[String],
    anim_bone_parents: &[Option<usize>],
    locals: &[LocalTransform],
    stay: bool,
) -> (Vec<Mat4>, Vec<Mat4>) {
    let n = bones.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }

    // Map animation bones by name when valid names are available so subset rigs align cleanly.
    let valid_names = anim_bone_names.iter().filter(|s| !s.is_empty()).count() * 2 >= anim_bone_names.len().max(1);
    let mut name_map: HashMap<&str, usize> = HashMap::with_capacity(if valid_names { anim_bone_names.len() } else { 0 });
    if valid_names {
        for (ai, aname) in anim_bone_names.iter().enumerate() {
            if !aname.is_empty() {
                name_map.entry(aname.as_str()).or_insert(ai);
            }
        }
    }
    let anim_world = if valid_names {
        anim_world_matrices(anim_bone_parents, locals)
    } else {
        None
    };

    let mut posed_world = vec![Mat4::IDENTITY; n];
    for i in 0..n {
        let mapped_idx = if valid_names {
            name_map.get(bones[i].name.as_str()).copied()
        } else if i < locals.len() {
            Some(i)
        } else {
            None
        }
        .filter(|&idx| idx < locals.len());

        let parent_mat = match bones[i].parent {
            Some(p) if p < n => posed_world[p],
            _ => Mat4::IDENTITY,
        };
        posed_world[i] = match (mapped_idx, anim_world.as_deref()) {
            (Some(ai), Some(world)) => world[ai],
            (Some(ai), None) => {
                let t = locals[ai];
                if ai == 0 || bones[i].name == "M_root" {
                    anchored_root(t)
                } else {
                    parent_mat * Mat4::from_scale_rotation_translation(t.scale, t.rot, t.pos)
                }
            }
            // A bone the clip does not move stays as it is bound; only these need the inverse.
            (None, _) => match bones[i].parent {
                Some(p) if p < n => parent_mat * bones[p].inv_bind * bones[i].inv_bind.inverse(),
                _ => bones[i].inv_bind.inverse(),
            },
        };
    }

    // Re-center horizontally by M_hip / M_pelvis if animation drifted far in XZ. The clip's own
    // pelvis is used when known, so every worn piece shifts with the body even without a hip bone.
    let is_pelvis = |name: &str| name == "M_hip" || name == "M_pelvis";
    let pelvis = anim_world
        .as_deref()
        .and_then(|world| {
            anim_bone_names
                .iter()
                .position(|nm| is_pelvis(nm))
                .and_then(|ai| world.get(ai))
                .copied()
        })
        .or_else(|| bones.iter().position(|b| is_pelvis(&b.name)).map(|i| posed_world[i]));
    let mut pelvis_xz = Vec3::ZERO;
    if let Some(pelvis) = pelvis.filter(|_| stay) {
        let p = pelvis.w_axis;
        if p.x.abs() > WANDER || p.z.abs() > WANDER {
            pelvis_xz = Vec3::new(p.x, 0.0, p.z);
        }
    }

    let mut skin = Vec::with_capacity(n);
    for i in 0..n {
        if pelvis_xz != Vec3::ZERO {
            posed_world[i].w_axis.x -= pelvis_xz.x;
            posed_world[i].w_axis.z -= pelvis_xz.z;
        }
        skin.push(posed_world[i] * bones[i].inv_bind);
    }

    (skin, posed_world)
}

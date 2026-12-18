//! Seating worn pieces on the kid: bones, clipping, masks, hats, held props.
use super::*;

pub(super) fn is_character_rig(mesh: &GameMesh) -> bool {
    !mesh.bones.is_empty()
        && mesh.bones.iter().any(|b| {
            b.name == "M_hip"
                || b.name == "M_chest"
                || b.name == "M_head"
                || b.name == "M_hairCenter"
                || b.name == "M_hairCenterAUX"
        })
}

pub(super) fn mesh_has_vertex_weights(mesh: &GameMesh) -> bool {
    !mesh.bones.is_empty()
        && mesh
            .bone_weights
            .iter()
            .any(|bw| bw[0] + bw[1] + bw[2] + bw[3] > 1e-4)
}

pub(super) fn find_head_driver_idx(bones: &[Bone]) -> Option<usize> {
    ["M_head", "M_hairCenter", "M_neckTop"]
        .iter()
        .find_map(|name| bones.iter().position(|b| b.name == *name))
}

pub(super) fn has_nonzero_clip_driver(drv: &ClipDriverParams) -> bool {
    [&drv.plane_a, &drv.plane_b, &drv.plane_c]
        .iter()
        .any(|p| Vec3::from(p.normal).length_squared() > 1e-6)
}

pub(super) fn transform_clip_plane(
    plane: &ClipPlaneDef,
    bones: &[Bone],
    posed_world: &[Mat4],
    fit: (f32, Vec3),
) -> ([f32; 4], [f32; 4]) {
    let local_n = Vec3::from(plane.normal);
    if local_n.length_squared() < 1e-6 {
        return ([0.0; 4], [0.0; 4]);
    }
    let bone_idx = if !plane.parent.is_empty() {
        bones.iter().position(|b| b.name == plane.parent)
    } else {
        None
    }
    .or_else(|| {
        ["M_hairCenterAUX", "M_hairCenter", "M_head"]
            .iter()
            .find_map(|n| bones.iter().position(|b| b.name == *n))
    });

    let bone_world = bone_idx
        .and_then(|i| posed_world.get(i).copied())
        .or_else(|| bone_idx.and_then(|i| bones[i].bind_world()))
        .unwrap_or_else(|| Mat4::from_translation(Vec3::new(0.0, 13.68, -0.49)));

    // The planes ride the hat bone, so they take the same scale and offset the hat mesh got.
    let (fit_scale, fit_offset) = fit;
    let origin_w = bone_world.transform_point3(fit_offset + Vec3::from(plane.origin) * fit_scale);
    let normal_w = bone_world.transform_vector3(local_n).normalize_or_zero();
    (
        [origin_w.x, origin_w.y, origin_w.z, plane.radius_sq * fit_scale * fit_scale],
        [normal_w.x, normal_w.y, normal_w.z, 0.0],
    )
}

pub(super) fn compute_clip_uniforms(
    drv: &ClipDriverParams,
    bones: &[Bone],
    posed_world: &[Mat4],
    fit: (f32, Vec3),
) -> GpuClipUniforms {
    let (origin_a, normal_a) = transform_clip_plane(&drv.plane_a, bones, posed_world, fit);
    let (origin_b, normal_b) = transform_clip_plane(&drv.plane_b, bones, posed_world, fit);
    let (origin_c, normal_c) = transform_clip_plane(&drv.plane_c, bones, posed_world, fit);
    GpuClipUniforms {
        origin_a,
        normal_a,
        origin_b,
        normal_b,
        origin_c,
        normal_c,
        params: [drv.inv_falloff, drv.ao_factor, 1.0, 0.0],
    }
}

/// Correction that parents a mask to `M_head` so it stays on the face through a pose.
#[derive(Clone, Copy, Debug)]
pub(super) struct FaceFit {
    pub(super) offset: Vec3,
    pub(super) scale: Vec3,
    pub(super) tilt_rad: f32,
    pub(super) pushout: f32,
}

pub(super) fn face_fit_from_items(slot: OutfitSlot, combine: &OutfitCombine) -> Option<FaceFit> {
    // Sky.exe (0x1416bde2c, 0x1416be160): a worn mask sits at its bind-pose face coordinates and
    // only takes the body's mask offset and scale. Its own `maskOffset` moves the face accessory
    // on top of it, per axis, by the accessory's `maskOffset` weights. `hanging_mask_tilt` and
    // `hanging_mask_pushout` are for the chest-hanging anchor.
    let offset = match slot {
        OutfitSlot::Mask => combine.mask_offset,
        OutfitSlot::Face if combine.face_follows_mask => combine.face_offset + combine.mask_offset,
        OutfitSlot::Face => combine.mask_offset,
        _ => return None,
    };
    let fit = FaceFit {
        offset,
        scale: Vec3::splat(sane_scale_axis(combine.mask_scale)),
        tilt_rad: 0.0,
        pushout: 0.0,
    };
    if fit.offset.length_squared() < 1e-8 && (fit.scale - Vec3::ONE).length_squared() < 1e-8 {
        None
    } else {
        Some(fit)
    }
}

pub(super) fn sane_scale_axis(v: f32) -> f32 {
    if v.abs() < 0.05 { 1.0 } else { v }
}

/// Sky's `OutfitDef` offsets (`maskOffset`, `hairOffset`, `neckOffset`) are stored in bone-local
/// space, where Sky's head/hair/neck bones orient local axes `(X=up, Y=back, Z=right)` -> model `(Z, X, Y)`.
pub(super) fn bone_bind_rot(mesh: &GameMesh, names: &[&str]) -> Quat {
    for &name in names {
        if let Some(bind) = mesh.bones.iter().find(|b| b.name == name).and_then(Bone::bind_world) {
            return Quat::from_mat4(&bind).normalize();
        }
    }
    Quat::from_mat3(&glam::Mat3::from_cols(Vec3::Y, Vec3::Z, Vec3::X))
}

pub(super) fn sort_blended_indices(
    positions: &[Vec3],
    base_indices: &[u32],
    local_eye: Vec3,
    out: &mut Vec<u32>,
) {
    let mut tris: Vec<(f32, [u32; 3])> = base_indices
        .as_chunks::<3>().0.iter()
        .filter_map(|tri| {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let centroid = (*positions.get(i0)? + *positions.get(i1)? + *positions.get(i2)?)
                * (1.0 / 3.0);
            Some((centroid.distance_squared(local_eye), [tri[0], tri[1], tri[2]]))
        })
        .collect();
    tris.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    out.clear();
    out.reserve(tris.len() * 3);
    for (_, tri) in tris {
        out.extend_from_slice(&tri);
    }
}

/// `skin` is empty for a bind-pose mesh. Positive pushout moves the mask toward the snout (−Z).
pub(super) fn apply_face_fit(mesh: &GameMesh, positions: &mut [Vec3], normals: &mut [Vec3], skin: &[Mat4], fit: FaceFit) {
    let (origin, delta) = head_delta(mesh, skin);
    let head_rot = bone_bind_rot(mesh, &["M_headAUX", "M_head"]);
    let tilt = Quat::from_rotation_x(fit.tilt_rad);
    let extra = head_rot * fit.offset + Vec3::new(0.0, 0.0, -fit.pushout);
    let inv_scale = Vec3::new(
        1.0 / fit.scale.x.max(1e-3),
        1.0 / fit.scale.y.max(1e-3),
        1.0 / fit.scale.z.max(1e-3),
    );
    let delta_inv = delta.inverse();
    for i in 0..positions.len() {
        let local = delta_inv * (positions[i] - origin);
        positions[i] = origin + delta * (tilt * (fit.scale * local) + extra);
        if let Some(n) = normals.get_mut(i) {
            let local_n = delta_inv * *n;
            let scaled = tilt * (local_n * inv_scale);
            *n = (delta * scaled).normalize_or(*n);
        }
    }
}

pub(super) fn head_delta(mesh: &GameMesh, skin: &[Mat4]) -> (Vec3, Quat) {
    let Some(i) = mesh.bones.iter().position(|b| b.name == "M_head") else {
        return (Vec3::new(0.0, 14.16, -0.74), Quat::IDENTITY);
    };
    let bind = mesh.bones[i].inv_bind.inverse();
    let bind_pos = bind.transform_point3(Vec3::ZERO);
    let bind_rot = Quat::from_mat4(&bind);
    let Some(skin_m) = skin.get(i).copied() else {
        return (bind_pos, Quat::IDENTITY);
    };
    let posed = skin_m * bind;
    let posed_rot = Quat::from_mat4(&posed);
    (posed.transform_point3(Vec3::ZERO), posed_rot * bind_rot.inverse())
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CapeMountSurface {
    /// Bind pose of the bone worn props hang from (`M_capBRoot`).
    pub(super) bone_bind: Mat4,
}

/// Worn props hang from the cape root. `propOffset` in OutfitDefs is measured from that bone.
pub(super) fn measure_cape_mount(wing_mesh: Option<&GameMesh>) -> CapeMountSurface {
    let fallback = Mat4::from_translation(Vec3::new(0.0, 11.35, 0.47));
    let Some(m) = wing_mesh else {
        return CapeMountSurface { bone_bind: fallback };
    };
    let bone_bind = m
        .bones
        .iter()
        .find(|b| b.name == "M_WingBRoot")
        .or_else(|| m.bones.iter().find(|b| b.name == "M_capBRoot"))
        .and_then(Bone::bind_world)
        .unwrap_or(fallback);
    CapeMountSurface { bone_bind }
}

/// Outfit-wide attachment values. Sky.exe folds the equipped items together at `0x1416bdc94`:
/// an item never moves itself, it moves the pieces that sit on top of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct OutfitCombine {
    /// Hair bone scale and offset from every item except the hair and the hat.
    pub(super) hair_scale: f32,
    pub(super) hair_offset: Vec3,
    /// Hat scale is the hair's `hairScale`; the offset is the hair's `hairOffset` weighted per
    /// axis by the hat's `hairOffset`.
    pub(super) hat_scale: f32,
    pub(super) hat_offset: Vec3,
    /// Mask bone scale and offset from every item except the mask and the face accessory.
    pub(super) mask_scale: f32,
    pub(super) mask_offset: Vec3,
    /// The mask's `maskOffset` weighted per axis by the face accessory's `maskOffset`.
    pub(super) face_offset: Vec3,
    pub(super) face_follows_mask: bool,
    /// Neck scale from every other item; the offset is their sum weighted by the necklace.
    pub(super) neck_scale: f32,
    pub(super) neck_offset: Vec3,
    pub(super) wing_scale: Vec3,
    /// `propOffset`, `propRot` (degrees) and `propScale` add up over every equipped item.
    pub(super) prop_offset: Vec3,
    pub(super) prop_rot_deg: Vec3,
    pub(super) prop_scale: f32,
}

impl Default for OutfitCombine {
    fn default() -> Self {
        Self {
            hair_scale: 1.0,
            hair_offset: Vec3::ZERO,
            hat_scale: 1.0,
            hat_offset: Vec3::ZERO,
            mask_scale: 1.0,
            mask_offset: Vec3::ZERO,
            face_offset: Vec3::ZERO,
            face_follows_mask: false,
            neck_scale: 1.0,
            neck_offset: Vec3::ZERO,
            wing_scale: Vec3::ONE,
            prop_offset: Vec3::ZERO,
            prop_rot_deg: Vec3::ZERO,
            prop_scale: 1.0,
        }
    }
}

impl OutfitCombine {
    pub(super) fn from_items(items: &[(OutfitSlot, &OutfitItem)]) -> Self {
        let scalar = |s: Option<data::kid::catalog::ScaleSpec>| -> f32 {
            s.map(|v| sane_scale_axis(v.as_vec3()[0])).unwrap_or(1.0)
        };
        let vec = |v: Option<[f32; 3]>| v.map(Vec3::from).unwrap_or(Vec3::ZERO);
        let mut c = Self::default();
        let mut hair_own = Vec3::ZERO;
        let mut hat_weight = Vec3::ZERO;
        let mut mask_own = Vec3::ZERO;
        let mut face_weight = Vec3::ZERO;
        let mut neck_sum = Vec3::ZERO;
        let mut neck_weight = Vec3::ZERO;
        for &(slot, item) in items {
            let raw = &item.raw;
            match slot {
                OutfitSlot::Hair => {
                    c.hat_scale = scalar(raw.hair_scale);
                    hair_own = vec(raw.hair_offset);
                }
                OutfitSlot::Hat => hat_weight = vec(raw.hair_offset),
                _ => {
                    c.hair_scale *= scalar(raw.hair_scale);
                    c.hair_offset += vec(raw.hair_offset);
                }
            }
            match slot {
                OutfitSlot::Mask => mask_own = vec(raw.mask_offset),
                OutfitSlot::Face => face_weight = vec(raw.mask_offset),
                _ => {
                    c.mask_scale *= scalar(raw.mask_scale);
                    c.mask_offset += vec(raw.mask_offset);
                }
            }
            if slot == OutfitSlot::Neck {
                neck_weight = vec(raw.neck_offset);
            } else {
                c.neck_scale *= scalar(raw.neck_scale);
                neck_sum += vec(raw.neck_offset);
            }
            if !matches!(slot, OutfitSlot::Wing | OutfitSlot::Neck)
                && let Some(ws) = raw.wing_scale {
                    let v = ws.as_vec3();
                    c.wing_scale *= Vec3::new(
                        sane_scale_axis(v[0]),
                        sane_scale_axis(v[1]),
                        sane_scale_axis(v[2]),
                    );
                }
            c.prop_offset += vec(raw.prop_offset);
            c.prop_rot_deg += vec(raw.prop_rot);
            c.prop_scale *= scalar(raw.prop_scale);
        }
        c.hat_offset = hair_own * hat_weight;
        c.face_offset = mask_own * face_weight;
        c.face_follows_mask = face_weight.length_squared() > 1e-8;
        c.neck_offset = neck_sum * neck_weight;
        c
    }
}

/// Bind pose of `M_WingBRoot` on the standard kid rig, for outfits with no cape mesh.
pub(super) fn default_cape_bone() -> Mat4 {
    Mat4::from_cols(
        Vec3::new(0.0, -0.951, 0.309).extend(0.0),
        Vec3::new(-1.0, 0.0, 0.0).extend(0.0),
        Vec3::new(0.0, -0.309, -0.951).extend(0.0),
        Vec3::new(0.0, 11.379, 0.416).extend(1.0),
    )
}

/// World matrix of a prop worn on the back, as Sky.exe builds it at `0x14168f838`:
/// the origin is `propOffset` in the cape root bone's frame, the orientation is
/// `bone * Rz * Ry * Rx` followed by a fixed axis swap, and `propScale` is uniform.
pub(super) fn prop_world_matrix(bone: Mat4, combine: &OutfitCombine) -> Mat4 {
    let origin = bone.transform_point3(combine.prop_offset);
    let rot = Quat::from_euler(
        EulerRot::ZYX,
        combine.prop_rot_deg.z.to_radians(),
        combine.prop_rot_deg.y.to_radians(),
        combine.prop_rot_deg.x.to_radians(),
    );
    let bone_rot = bone_axes(bone);
    let axis_swap = Mat3::from_cols(
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -1.0),
    );
    let basis = bone_rot * Mat3::from_quat(rot) * axis_swap;
    Mat4::from_translation(origin)
        * Mat4::from_mat3(basis)
        * Mat4::from_scale(Vec3::splat(combine.prop_scale))
}

/// Unit axes of a bone matrix, dropping any scale the pose carries.
pub(super) fn bone_axes(bone: Mat4) -> Mat3 {
    Mat3::from_cols(
        bone.x_axis.truncate().normalize_or(Vec3::X),
        bone.y_axis.truncate().normalize_or(Vec3::Y),
        bone.z_axis.truncate().normalize_or(Vec3::Z),
    )
}

/// World matrix of a back prop folded by its own skeleton (the closet umbrellas). Their
/// `propOffset` and `propRot` only make sense in the cape root bone's own frame, rotated
/// `Rx * Ry * Rz`: with the static-mesh axis swap of `prop_world_matrix` an umbrella stands up
/// through the kid's head and the Lily and Sunflower canopies end up in front of the face. In the
/// bone frame the hook rests on the right shoulder with the canopy slung across the back, and the
/// Lily pad and Sunflower sit centred on the back.
pub(super) fn folded_prop_world_matrix(bone: Mat4, combine: &OutfitCombine) -> Mat4 {
    let r = combine.prop_rot_deg;
    let rot = Quat::from_rotation_x(r.x.to_radians())
        * Quat::from_rotation_y(r.y.to_radians())
        * Quat::from_rotation_z(r.z.to_radians());
    Mat4::from_translation(bone.transform_point3(combine.prop_offset))
        * Mat4::from_mat3(bone_axes(bone) * Mat3::from_quat(rot))
        * Mat4::from_scale(Vec3::splat(combine.prop_scale))
}

/// Bones a held prop is gripped by, best first. In `umbrellaHoldPose` the -Z axis of `R_handAUX`
/// runs straight up through both fists, along the umbrella shaft.
pub(super) const HELD_PROP_BONES: [&str; 2] = ["R_handAUX", "R_hand"];

/// Most a held-open prop's shaft leans away from straight up, however the hand turns.
pub(super) const HELD_PROP_MAX_TILT_DEG: f32 = 22.0;

/// World matrix of a prop held open in the right hand, the way the game holds an umbrella: the
/// handle's root stays in the fist and the prop's +Y (the shaft, handle to tip) stays close to
/// world up, leaning toward the grip only a little. In the hold stance the grip (-Z of
/// `R_handAUX`) runs straight up; when a clip swings the arm (a wave, a raised arm) the grip turns
/// with the hand but the canopy stays over the kid instead of tipping sideways.
///
/// The lean saturates smoothly (`tanh`) and fades out as the grip points straight down, where its
/// direction is undefined, so the shaft never pops between frames; the twist about the shaft
/// still follows the hand.
pub(super) fn held_prop_world_matrix(hand: Mat4, combine: &OutfitCombine) -> Mat4 {
    let hand_rot = bone_axes(hand);
    let grip_rot = hand_rot * Mat3::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let grip = (grip_rot * Vec3::Y).normalize_or(Vec3::Y);
    let shaft = held_shaft_direction(grip);
    let rot = Mat3::from_quat(Quat::from_rotation_arc(grip, shaft)) * grip_rot;
    Mat4::from_translation(hand.w_axis.truncate())
        * Mat4::from_mat3(rot)
        * Mat4::from_scale(Vec3::splat(combine.prop_scale))
}

/// Shaft direction for a grip pointing along `grip`: world up leaned toward the grip by at most
/// [`HELD_PROP_MAX_TILT_DEG`].
pub(super) fn held_shaft_direction(grip: Vec3) -> Vec3 {
    let horiz = Vec3::new(grip.x, 0.0, grip.z);
    let h = horiz.length();
    if h < 1e-5 {
        return Vec3::Y;
    }
    let angle = h.atan2(grip.y);
    let max_tilt = HELD_PROP_MAX_TILT_DEG.to_radians();
    // Grips past horizontal fade the lean out, reaching none when pointing straight down.
    let fade = if grip.y < 0.0 { h } else { 1.0 };
    let tilt = max_tilt * (angle / max_tilt).tanh() * fade;
    let dir = horiz / h;
    Vec3::Y * tilt.cos() + dir * tilt.sin()
}

/// Pose both arms from `hold_world` (the prop's hold stance) on top of the current body pose:
/// every bone under the shoulders keeps its parent-relative transform from the stance, so the arms
/// stay attached to the chest of whatever pose or clip is playing. Returns the new skin matrices.
pub(super) fn graft_hold_arms(bones: &[Bone], posed_world: &mut [Mat4], hold_world: &[Mat4]) -> Vec<Mat4> {
    let n = bones.len().min(posed_world.len()).min(hold_world.len());
    let mut in_arm = vec![false; n];
    for i in 0..n {
        let parent_in_arm = bones[i].parent.is_some_and(|p| p < i && in_arm[p]);
        in_arm[i] = parent_in_arm || matches!(bones[i].name.as_str(), "L_shoulder" | "R_shoulder");
        if !in_arm[i] {
            continue;
        }
        if let Some(p) = bones[i].parent.filter(|&p| p < i) {
            posed_world[i] = posed_world[p] * hold_world[p].inverse() * hold_world[i];
        }
    }
    posed_world.iter().zip(bones).map(|(w, b)| *w * b.inv_bind).collect()
}

/// Bind matrix of the first named bone found on the piece, then on the body rig.
pub(super) fn bind_of(names: &[&str], mesh: &GameMesh, rig: Option<&GameMesh>) -> Option<Mat4> {
    for src in std::iter::once(mesh).chain(rig) {
        for &name in names {
            if let Some(bind) = src.bones.iter().find(|b| b.name == name).and_then(Bone::bind_world) {
                return Some(bind);
            }
        }
    }
    None
}

/// Scale and bone-local offset a head piece takes from the rest of the outfit. Hats also take the
/// hair's preset, so a beret sits on top of a tall afro.
pub(super) fn head_piece_fit(slot: OutfitSlot, combine: &OutfitCombine) -> (f32, Vec3) {
    match slot {
        OutfitSlot::Hat => {
            let hat_scale = combine.hat_scale.max(1e-3);
            (
                hat_scale * combine.hair_scale,
                combine.hat_offset / hat_scale + combine.hair_offset,
            )
        }
        OutfitSlot::Hair | OutfitSlot::Horn => (combine.hair_scale, combine.hair_offset),
        _ => (1.0, Vec3::ZERO),
    }
}

/// Scale a piece about a bone origin and shift it along that bone's axes: `bone * T * S * bone⁻¹`.
pub(super) fn bone_local_fit(bone: Mat4, scale: f32, offset: Vec3) -> Mat4 {
    if (scale - 1.0).abs() < 1e-6 && offset.length_squared() < 1e-10 {
        return Mat4::IDENTITY;
    }
    let origin = bone.w_axis.truncate();
    let rot = Quat::from_mat4(&bone).normalize();
    Mat4::from_translation(origin + rot * offset)
        * Mat4::from_scale(Vec3::splat(scale))
        * Mat4::from_translation(-origin)
}

/// Apply per-slot offsets, scales, and face-fit in bind space before CPU skinning so all
/// transformed vertices rotate and translate accurately around posed skeleton bones.
pub(super) fn compute_bind_adjusted_geometry(
    slot: OutfitSlot,
    item: &OutfitItem,
    combine: &OutfitCombine,
    mesh: &GameMesh,
    rig: Option<&GameMesh>,
    face_fit: Option<FaceFit>,
    is_rigged: bool,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let (mut positions, mut normals) = match folded_prop_skin(slot, item, mesh) {
        Some(skin) => skin_custom_vertices(mesh, &mesh.positions, &mesh.normals, &skin),
        None => (mesh.positions.clone(), mesh.normals.clone()),
    };

    if let Some(fit) = face_fit {
        apply_face_fit(mesh, &mut positions, &mut normals, &[], fit);
    }

    let head_fallback = Mat4::from_translation(Vec3::new(0.0, 13.8, -0.6));
    let xform = match slot {
        OutfitSlot::Hair | OutfitSlot::Horn => {
            // The hair bone takes the scale and offset the body asks for. The hair's own
            // `hairScale` and `hairOffset` are for the hat that sits on it.
            let center = bind_of(&["M_hairCenter", "M_head"], mesh, rig).unwrap_or(head_fallback);
            let parent = bind_of(&["M_neckTop", "M_head"], mesh, rig).unwrap_or(center);
            let frame = Mat4::from_rotation_translation(
                Quat::from_mat4(&parent).normalize(),
                center.w_axis.truncate(),
            );
            bone_local_fit(frame, combine.hair_scale, combine.hair_offset)
        }
        OutfitSlot::Hat => {
            let bone = bind_of(&["M_hairCenterAUX", "M_hairCenter", "M_head"], mesh, rig)
                .unwrap_or(head_fallback);
            let (scale, offset) = head_piece_fit(slot, combine);
            bone_local_fit(bone, scale, offset)
        }
        OutfitSlot::Neck => {
            let bone = bind_of(&["M_neckRoot", "M_neckTop", "M_chest"], mesh, rig)
                .unwrap_or(Mat4::from_translation(Vec3::new(0.0, 11.7, -0.45)));
            let scale = combine.neck_scale.max(1e-3);
            bone_local_fit(bone, scale, combine.neck_offset / scale)
        }
        OutfitSlot::Wing if is_rigged => wing_fit(combine),
        OutfitSlot::Feet if is_rigged => {
            let dy = item.raw.foot_y_offset.unwrap_or(0.0).clamp(-0.2, 0.4);
            Mat4::from_translation(Vec3::new(0.0, dy, 0.0))
        }
        _ => Mat4::IDENTITY,
    };

    if xform != Mat4::IDENTITY {
        for i in 0..positions.len() {
            positions[i] = xform.transform_point3(positions[i]);
            let n = xform.transform_vector3(normals[i]);
            if n.length_squared() > 1e-6 {
                normals[i] = n.normalize();
            }
        }
    }

    (positions, normals)
}

/// A worn umbrella hangs folded. Its mesh stores the canopy half open, so pose it with the held
/// frame of `UmbrellaStayClosed` (`umbrellaCloseHold`) from the clip in its own skeleton.
///
/// An instrument whose skin the clip tears keeps the first frame of the clip instead: the whole
/// piano as drawn, in the pose the clip starts from. The yellow piano is one: its lid, lever and
/// stand are welded to the body bone, so folding it leaves most of it standing and shreds the rest.
pub(super) fn folded_prop_skin(slot: OutfitSlot, item: &OutfitItem, mesh: &GameMesh) -> Option<Vec<Mat4>> {
    if slot != OutfitSlot::Prop || !item.folds_on_back() {
        return None;
    }
    let folded = embedded_frame_skin(mesh, item.folded_frame())?;
    if item.raw.stays_closed_on_back() || fold_stretch(mesh, &folded) <= MAX_FOLD_STRETCH {
        return Some(folded);
    }
    embedded_frame_skin(mesh, 0)
}

/// The open canopy (`umbrellatakeoutPropHold`) for a prop the kid can hold open in hand.
pub(super) fn held_prop_geometry(item: &OutfitItem, mesh: &GameMesh) -> Option<HeldPropGeometry> {
    if !item.can_hold_open() {
        return None;
    }
    let frame = item.prop_clip?.open_hold?;
    let skin = embedded_frame_skin(mesh, frame)?;
    let (positions, normals) = skin_custom_vertices(mesh, &mesh.positions, &mesh.normals, &skin);
    Some(HeldPropGeometry {
        positions,
        normals,
        hold_anim: item.raw.idle_anim.clone(),
    })
}

/// What a rigged cape's mesh is put through before it is posed: expanded slightly outward around
/// the chest bind centre (zero Z push) so bulky tunic shoulders clear the cape shell.
pub(super) fn wing_fit(combine: &OutfitCombine) -> Mat4 {
    scale_about_pivot(Vec3::new(0.0, 10.6, -0.45), combine.wing_scale * Vec3::splat(1.018), Vec3::ZERO)
}

pub(super) fn scale_about_pivot(pivot: Vec3, scale: Vec3, offset: Vec3) -> Mat4 {
    if scale == Vec3::ONE && offset == Vec3::ZERO {
        return Mat4::IDENTITY;
    }
    Mat4::from_translation(pivot + offset)
        * Mat4::from_scale(scale)
        * Mat4::from_translation(-pivot)
}

/// The mesh with the coordinates of its second colour texture, the fourth set, where the shaders
/// look for the dye mask's, the second. A mesh without a fourth set reads that texture at its corner,
/// as the game's shader does with the zeros it gets.
pub(super) fn paint_on_second_uvs(mesh: &GameMesh) -> GameMesh {
    let mut out = mesh.clone();
    out.uv1 = if out.uv3.len() == out.positions.len() { out.uv3.clone() } else { vec![Vec2::ZERO; out.positions.len()] };
    out
}

pub(super) fn build_gpu_vertices(mesh: &GameMesh, positions: &[Vec3], normals: &[Vec3]) -> Vec<VertexGpu> {
    let n = positions.len();
    // On StripUv13 meshes, uv1/uv2 are empty/zeroed; fall back to uv0 so Mask/Attrib still map cleanly.
    let has_uv1 = mesh.uv1.iter().any(|u| u.length_squared() > 1e-6);
    let has_uv2 = mesh.uv2.iter().any(|u| u.length_squared() > 1e-6);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let uv0 = mesh.uv0[i].to_array();
        let uv1 = if has_uv1 {
            mesh.uv1[i].to_array()
        } else {
            uv0
        };
        let uv2 = if has_uv2 {
            mesh.uv2[i].to_array()
        } else {
            uv0
        };
        out.push(VertexGpu {
            pos: positions[i].to_array(),
            normal: normals[i].to_array(),
            uv0,
            uv1,
            uv2,
            ao: mesh.ao[i],
        });
    }
    out
}


//! Posing one kid: skinning, hair clipping, props in hand, translucent sorting, particles.
use super::*;

/// What every kid in a frame shares.
pub(super) struct PoseCx<'a> {
    pub(super) queue: &'a wgpu::Queue,
    pub(super) time: f32,
    pub(super) eye: Vec3,
    /// The camera's right and up, for particles that face it.
    pub(super) right: Vec3,
    pub(super) up: Vec3,
}

/// What posing a kid leaves for the frame around it.
pub(super) struct Posed {
    /// World matrices of the rig in `AvatarSlotGpu::ref_mesh`.
    pub(super) joints: Vec<Mat4>,
    pub(super) alpha: (Vec<ParticleVertexGpu>, Vec<u32>),
    pub(super) add: (Vec<ParticleVertexGpu>, Vec<u32>),
    /// The strongest light the outfit gives off; `color[3]` is its strength.
    pub(super) light_pos: [f32; 4],
    pub(super) light_color: [f32; 4],
}

impl AvatarSlotGpu {
    pub(super) fn pose(&mut self, av_in: &AvatarRenderInput, mut anim_lib: Option<&mut AnimLibrary>, cx: &PoseCx) -> Posed {
        let PoseCx { queue, time: time_sec, eye: eye_pos, right: cam_right, up: cam_up } = *cx;
            let avatar_scale = av_in.avatar_xf.scale.clamp(0.1, 4.0);
            let tilt_pivot = Vec3::new(0.0, 7.2, 0.0);
            let tilt = Quat::from_euler(
                EulerRot::YXZ,
                av_in.avatar_xf.yaw_deg.to_radians(),
                av_in.avatar_xf.pitch_deg.to_radians(),
                av_in.avatar_xf.roll_deg.to_radians(),
            );
            let avatar_world = Mat4::from_translation(Vec3::from(av_in.avatar_xf.offset))
                * Mat4::from_translation(tilt_pivot)
                * Mat4::from_quat(tilt)
                * Mat4::from_translation(-tilt_pivot)
                * Mat4::from_scale(Vec3::splat(avatar_scale));
            let custom_pose = av_in.custom_pose;
            let clip = av_in.clip;

            let combine = self.combine;
            let size = av_in.size;
            // The cloth solver reads the wind from its own thread-local frame.
            data::kid::wind::set_frame(av_in.wind);
            let avatar_world = avatar_world * Mat4::from_scale(Vec3::splat(size.uniform_scale()));
            let mut cape_world: Option<Mat4> = None;
            let mut chest_delta = Mat4::IDENTITY;
            let mut cape_delta = Mat4::IDENTITY;
            let mut has_wing = false;
            let mut head_skin = Mat4::IDENTITY;
            let mut ref_mesh: Option<Arc<GameMesh>> = None;
            let mut ref_posed_world: Vec<Mat4> = Vec::new();
            let mut clip_local_frame = 0.0f32;

            // An umbrella held open in hand: the kid's arms take the prop's hold stance while no
            // clip, or only a standing or sitting stance, drives them. Other clips keep their arms
            // and the umbrella follows the right hand.
            let held_anim = if custom_pose.prop_in_hand {
                self.parts.iter().find_map(|p| p.held.as_ref()).map(|h| h.hold_anim.clone())
            } else {
                None
            };
            let holding = held_anim.is_some();
            let hold_entry = held_anim
                .flatten()
                .filter(|_| clip.is_none_or(|c| c.entry.category == AnimCategory::Stance))
                .and_then(|name| {
                    let lib = anim_lib.as_deref()?;
                    lib.all_entries.iter().find(|e| e.name == name).cloned()
                });

            // First pass: skin character-rigged parts (prop-only / zero-weight rigs attach rigidly to chest/cape/head).
            for part in &mut self.parts {
            if part.slot == OutfitSlot::Wing {
                has_wing = true;
            }
            if is_character_rig(&part.mesh) && part.has_vertex_weights && !part.is_back_prop {
                let stance = match custom_pose.base_mode {
                    CustomPoseBase::TPose if custom_pose.enabled => Some(AvatarPose::TPose),
                    CustomPoseBase::RelaxedStand if custom_pose.enabled => Some(AvatarPose::RelaxedIdle),
                    _ => None,
                };
                let sampled = match (stance, clip, anim_lib.as_deref_mut()) {
                    (None, Some(c), Some(lib)) => {
                        let over: Vec<(&ClipSample, f32)> =
                            av_in.fade.iter().chain(&av_in.layers).map(|(c, w)| (c, *w)).collect();
                        lib.sample_layers(&part.mesh.bones, &c, &over)
                    }
                    _ => None,
                };
                let (mut skin, mut posed_world) = match sampled {
                    Some((s, w, key)) => {
                        clip_local_frame = key;
                        (s, w)
                    }
                    None => compute_pose_matrices(&part.mesh.bones, stance.unwrap_or(av_in.rest), time_sec),
                };

                if let (Some(entry), Some(lib)) = (hold_entry.as_ref(), anim_lib.as_deref_mut())
                    && let Some((_, hold_world, _)) =
                        lib.sample_pose_and_frame(&part.mesh.bones, entry, 0.0, true, 0.0, false, 1.0)
                {
                    skin = graft_hold_arms(&part.mesh.bones, &mut posed_world, &hold_world);
                }
                if custom_pose.enabled {
                    skin = apply_custom_bone_overrides(
                        &part.mesh.bones,
                        &mut posed_world,
                        custom_pose,
                    );
                }
                if av_in.wind.is_some() && mesh_has_breeze_bones(&part.mesh.bones) {
                    // Skip body/mask/prop meshes with no cloth bones — that was the lag source.
                    skin = apply_breeze(
                        &part.mesh.bones,
                        &mut posed_world,
                        time_sec,
                        1.0,
                        1.0,
                    );
                }
                if size.build.abs() > 1e-4 {
                    skin = apply_body_build(&part.mesh.bones, &mut posed_world, size.build);
                }

                if (part.slot == OutfitSlot::Body || chest_delta == Mat4::IDENTITY)
                    && let Some(chest_i) = part
                        .mesh
                        .bones
                        .iter()
                        .position(|b| b.name == "M_chest" || b.name == "M_spine3")
                        && let Some(&delta) = skin.get(chest_i) {
                            chest_delta = delta;
                        }
                if (part.slot == OutfitSlot::Wing || (cape_delta == Mat4::IDENTITY && part.slot == OutfitSlot::Body))
                    && let Some(ci) = part
                        .mesh
                        .bones
                        .iter()
                        .position(|b| b.name == "M_WingBRoot")
                        .or_else(|| {
                            part.mesh
                                .bones
                                .iter()
                                .position(|b| b.name == "M_capBRoot")
                        })
                    {
                        if let Some(&delta) = skin.get(ci) {
                            cape_delta = delta;
                        }
                        if let Some(&w) = posed_world.get(ci) {
                            cape_world = Some(w);
                        }
                    }
                if part.slot == OutfitSlot::Body
                    || (head_skin == Mat4::IDENTITY && part.mesh.bones.len() >= 50)
                {
                    if let Some(hi) = find_head_driver_idx(&part.mesh.bones)
                        && let Some(&h_delta) = skin.get(hi) {
                            head_skin = h_delta;
                        }
                    ref_mesh = Some(part.mesh.clone());
                    ref_posed_world.clone_from(&posed_world);
                }

                part.posed_world = posed_world;
                // A paused clip or a held custom pose gives the same matrices every frame:
                // keep the vertices already on the GPU.
                if skin != part.last_skin || part.posed_positions.is_empty() {
                    let (pos, norm) = skin_custom_vertices(
                        &part.mesh,
                        &part.bind_positions,
                        &part.bind_normals,
                        &skin,
                    );
                    let verts = build_gpu_vertices(&part.mesh, &pos, &norm);
                    queue.write_buffer(&part.vertex_buffer, 0, bytemuck::cast_slice(&verts));
                    part.posed_positions = pos;
                    part.posed_normals = norm;
                    part.last_skin = skin;
                    part.sorted_eye = None;
                }
            }
        }

        self.avatar_world = avatar_world;
        self.ref_mesh = ref_mesh.clone();
        let ref_bones: Option<&[Bone]> = ref_mesh.as_deref().map(|m| m.bones.as_slice());

        let active_clip = self
            .parts
            .iter()
            .find_map(|p| {
                p.clip_driver.as_ref().map(|drv| {
                    let clip_u = compute_clip_uniforms(
                        drv,
                        ref_bones.unwrap_or(&p.mesh.bones),
                        &ref_posed_world,
                        head_piece_fit(p.slot, &combine),
                    );
                    (p.item_name.clone(), clip_u)
                })
            });

        let wing_bind = self.parts.iter().find(|p| p.slot == OutfitSlot::Wing).and_then(|p| {
            p.mesh
                .bones
                .iter()
                .find(|b| b.name == "M_WingBRoot")
                .or_else(|| p.mesh.bones.iter().find(|b| b.name == "M_capBRoot"))
                .and_then(Bone::bind_world)
        });

        let held_hand = if holding {
            ref_bones.and_then(|bones| {
                HELD_PROP_BONES
                    .iter()
                    .find_map(|name| bones.iter().position(|b| b.name == *name))
                    .and_then(|i| ref_posed_world.get(i).copied())
            })
        } else {
            None
        };

        // Update material matrices, per-hat hair clipping planes, and back-to-front triangle order for translucent capes
        for part in &mut self.parts {
            let want_held = held_hand.is_some() && part.held.is_some();
            if part.showing_held != want_held
                && let Some(held) = part.held.as_ref()
            {
                let (pos, norm) = if want_held {
                    (held.positions.clone(), held.normals.clone())
                } else {
                    (part.bind_positions.clone(), part.bind_normals.clone())
                };
                let verts = build_gpu_vertices(&part.mesh, &pos, &norm);
                queue.write_buffer(&part.vertex_buffer, 0, bytemuck::cast_slice(&verts));
                part.posed_positions = pos;
                part.posed_normals = norm;
                part.showing_held = want_held;
                part.sorted_eye = None;
            }
            let is_rigged =
                !part.is_back_prop && is_character_rig(&part.mesh) && part.has_vertex_weights;
            let local_model = if !is_rigged {
                match part.slot {
                    OutfitSlot::Prop => {
                        if let (true, Some(hand)) = (want_held, held_hand) {
                            held_prop_world_matrix(hand, &combine)
                        } else if part.is_back_prop {
                            let bone = cape_world.unwrap_or_else(|| match wing_bind {
                                Some(bind) if has_wing => cape_delta * bind,
                                _ => cape_delta * default_cape_bone(),
                            });
                            if part.seat_in_bone_frame {
                                folded_prop_world_matrix(bone, &combine)
                            } else {
                                prop_world_matrix(bone, &combine)
                            }
                        } else {
                            part.model_matrix
                        }
                    }
                    OutfitSlot::Neck => chest_delta * part.model_matrix,
                    OutfitSlot::Hair
                    | OutfitSlot::Hat
                    | OutfitSlot::Mask
                    | OutfitSlot::Face
                    | OutfitSlot::Horn => head_skin * part.model_matrix,
                    _ => part.model_matrix,
                }
            } else {
                part.model_matrix
            };
            let model = avatar_world * local_model;
            part.world_model = model;
            let clip_u = match (&active_clip, &part.clip_receiver) {
                (Some((driver_name, cu)), Some(recv))
                    if recv.clip_accept_types.contains(&9)
                        && !recv.clip_exclude.iter().any(|ex| ex == driver_name) =>
                {
                    *cu
                }
                _ => GpuClipUniforms::default(),
            };
            let mat_u = MaterialUniforms {
                model: model.to_cols_array_2d(),
                tint_color: part.tint_color,
                primary_dye: part.primary_dye,
                secondary_dye: part.secondary_dye,
                flags: part.flags,
                clip_origin_a: clip_u.origin_a,
                clip_normal_a: clip_u.normal_a,
                clip_origin_b: clip_u.origin_b,
                clip_normal_b: clip_u.normal_b,
                clip_origin_c: clip_u.origin_c,
                clip_normal_c: clip_u.normal_c,
                clip_params: [
                    clip_u.params[0],
                    clip_u.params[1],
                    clip_u.params[2],
                    // Nothing is pulled toward the eye: a pull of fixed length let things that
                    // sit in hair show through it from one side and hide in it from the other.
                    0.0,
                ],
                fx_params: part.fx_params,
            };
            queue.write_buffer(&part.material_buffer, 0, bytemuck::bytes_of(&mat_u));

            if let Some((cutout_buf, _)) = &part.cutout_material {
                let mut cutout_u = mat_u;
                cutout_u.tint_color[3] = 3.0;
                queue.write_buffer(cutout_buf, 0, bytemuck::bytes_of(&cutout_u));
            }
            if part.alpha_mode == ShaderAlphaMode::Blended && !part.posed_positions.is_empty() {
                let local_eye = if model == Mat4::IDENTITY {
                    eye_pos
                } else {
                    model.inverse().transform_point3(eye_pos)
                };
                // Re-sort only when the cape moved or the eye did (by more than a hair).
                let stale = part
                    .sorted_eye
                    .is_none_or(|e| e.distance_squared(local_eye) > 1e-6);
                if stale {
                    sort_blended_indices(
                        &part.posed_positions,
                        &part.mesh.indices,
                        local_eye,
                        &mut part.sorted_indices,
                    );
                    queue.write_buffer(
                        &part.index_buffer,
                        0,
                        bytemuck::cast_slice(&part.sorted_indices),
                    );
                    part.sorted_eye = Some(local_eye);
                }
            }
        }

        // Update particles, outfit lights, cape wing stars, and frame point light
        let ref_posed_world_xf: Vec<Mat4> =
            ref_posed_world.iter().map(|&m| avatar_world * m).collect();
        let (av_apv, av_api, mut av_xpv, mut av_xpi, av_pos, av_col) = self.particle_sim.step_and_build(
            time_sec,
            cam_right,
            cam_up,
            ref_bones,
            &ref_posed_world_xf,
            clip.filter(|c| c.effects).map(|c| c.entry),
            clip_local_frame,
            &self.outfit_fx,
        );
        // The emblems go where the cape cloth is in this frame, not where its bones are.
        if let Some(cape) = self.parts.iter().find(|p| p.slot == OutfitSlot::Wing) {
            self.emblems.append(av_in.cape, &cape.last_skin, &cape.world_model, &mut av_xpv, &mut av_xpi);
        }
        data::kid::wind::set_frame(None);
        Posed {
            joints: ref_posed_world_xf,
            alpha: (av_apv, av_api),
            add: (av_xpv, av_xpi),
            light_pos: av_pos,
            light_color: av_col,
        }
    }
}

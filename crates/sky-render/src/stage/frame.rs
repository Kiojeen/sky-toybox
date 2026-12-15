//! Drawing one frame: pose, skin, sort, draw, post.
use super::*;

impl AvatarRenderState {
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &OrbitCamera,
        lighting: LightingPreset,
        render_style: RenderStyle,
        map_atmo: &MapAtmosphere,
        fallback_pose: AvatarPose,
        anim_lib: Option<&mut AnimLibrary>,
        anim_entry: Option<&AnimEntryMeta>,
        anim_elapsed_sec: f32,
        anim_paused: bool,
        anim_norm_t: f32,
        anim_loop: bool,
        anim_speed: f32,
        show_pedestal: bool,
        time_sec: f32,
        avatar_xf: AvatarSceneTransform,
        custom_pose: &CustomPoseState,
        size: AvatarSize,
        breeze: f32,
        breeze_speed: f32,
        transparent_bg: bool,
    ) {
        let single = [AvatarRenderInput {
            fallback_pose,
            anim_entry,
            anim_elapsed_sec,
            anim_paused,
            anim_norm_t,
            anim_loop,
            anim_speed,
            avatar_xf,
            custom_pose,
            size,
            breeze,
            breeze_speed,
        }];
        self.render_scene(
            device,
            queue,
            camera,
            lighting,
            render_style,
            map_atmo,
            anim_lib,
            &single,
            0,
            show_pedestal,
            time_sec,
            transparent_bg,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &OrbitCamera,
        lighting: LightingPreset,
        render_style: RenderStyle,
        map_atmo: &MapAtmosphere,
        anim_lib: Option<&mut AnimLibrary>,
        avatar_inputs: &[AvatarRenderInput<'_>],
        active_avatar_idx: usize,
        show_pedestal: bool,
        time_sec: f32,
        transparent_bg: bool,
    ) {
        let aspect = self.viewport_size[0] as f32 / self.viewport_size[1].max(1) as f32;
        let vp = camera.view_proj(aspect);
        let eye = camera.eye();
        let level_atmo = self.level_atmosphere(lighting, camera);
        let setup = lighting.setup(level_atmo.as_ref().unwrap_or(map_atmo));
        let rig = self.light_rig;
        let key_dir = if rig.custom_direction {
            rig.direction()
        } else {
            Vec3::from(setup.key_dir).normalize_or_zero()
        };
        let sun = srgb_to_linear3(rig.key_color.unwrap_or(setup.key_color))
            .map(|c| c * rig.key.clamp(0.0, 4.0));
        let sky_top = srgb_to_linear3(setup.sky_top);
        let sky_hor = srgb_to_linear3(setup.sky_horizon);
        let ground = srgb_to_linear3(setup.ground);
        let rim_strength = setup.rim * rig.rim.clamp(0.0, 4.0);
        let rim = srgb_to_linear3(rig.rim_color.unwrap_or(setup.rim_color)).map(|c| c * rim_strength);
        // The rim light sits behind the subject as seen from the camera, high and on the side
        // away from the key, so it outlines the silhouette from any orbit angle.
        let (cam_right, _, to_cam) = camera.basis();
        let away = Vec3::new(-to_cam.x, 0.0, -to_cam.z).normalize_or(Vec3::Z);
        let side = if key_dir.dot(cam_right) > 0.0 { -1.0 } else { 1.0 };
        let rim_dir = (away + Vec3::Y * 0.55 + cam_right * side * 0.55).normalize();
        let bg_mode = if transparent_bg {
            BackgroundMode::Transparent
        } else {
            self.background
        };
        let capturing = self.capture.is_some();
        let (bg_top, bg_bottom) = bg_mode.colors();
        // Per 1/1000 of the whole image's height (a tile of a tiled capture is only part of it).
        let px_scale = self.viewport_size[1] as f32 / (1000.0 * self.screen_window[3].clamp(1e-3, 1.0));

        let mut frame = FrameUniforms {
            view_proj: vp.to_cols_array_2d(),
            eye_pos: [eye.x, eye.y, eye.z, 1.0],
            sun_dir: key_dir.extend(0.0).to_array(),
            // The spare w channels carry the viewport light rig: exposure and fill.
            sun_color: [sun[0], sun[1], sun[2], (rig.exposure * setup.exposure).clamp(0.1, 4.0)],
            // sky_top.w / bg_bottom.w: height and top of this frame within the whole image.
            sky_top: [sky_top[0], sky_top[1], sky_top[2], self.screen_window[3]],
            sky_horizon: [sky_hor[0], sky_hor[1], sky_hor[2], 1.0],
            ground_color: [ground[0], ground[1], ground[2], rig.fill.clamp(0.0, 4.0)],
            style_params: [render_style.id() as f32, time_sec, 65.0, 320.0],
            point_light_pos: [0.0; 4],
            point_light_color: [0.0; 4],
            rim_dir: [rim_dir.x, rim_dir.y, rim_dir.z, px_scale],
            rim_color: [rim[0], rim[1], rim[2], bg_mode.id()],
            bg_top: [bg_top[0], bg_top[1], bg_top[2], if capturing { 1.0 } else { 0.0 }],
            bg_bottom: [bg_bottom[0], bg_bottom[1], bg_bottom[2], self.screen_window[1]],
        };

        let ped_xf = avatar_inputs
            .get(active_avatar_idx)
            .or_else(|| avatar_inputs.first())
            .map(|a| a.avatar_xf)
            .unwrap_or_default();
        let ped_scale = ped_xf.scale.clamp(0.1, 4.0);
        let ped_world = Mat4::from_translation(Vec3::from(ped_xf.offset))
            * Mat4::from_rotation_y(ped_xf.yaw_deg.to_radians())
            * Mat4::from_scale(Vec3::splat(ped_scale));
        let ped_mat = MaterialUniforms {
            model: ped_world.to_cols_array_2d(),
            // Soft studio slate; alpha mode 2 keeps the blended pedestal pass.
            tint_color: [0.58, 0.60, 0.64, 2.0],
            primary_dye: [0.0; 4],
            secondary_dye: [0.0; 4],
            flags: [0.0, 0.0, 1.0, 0.0],
            clip_origin_a: [0.0; 4],
            clip_normal_a: [0.0; 4],
            clip_origin_b: [0.0; 4],
            clip_normal_b: [0.0; 4],
            clip_origin_c: [0.0; 4],
            clip_normal_c: [0.0; 4],
            clip_params: [0.0; 4],
            fx_params: [0.0; 4],
        };
        queue.write_buffer(&self.pedestal_mat_buf, 0, bytemuck::bytes_of(&ped_mat));

        let mut anim_lib = anim_lib;

        let (cam_right, cam_up, _) = camera.basis();
        let eye_pos = camera.eye();
        let mut alpha_pv = Vec::<ParticleVertexGpu>::new();
        let mut alpha_pi = Vec::<u32>::new();
        let mut add_pv = Vec::<ParticleVertexGpu>::new();
        let mut add_pi = Vec::<u32>::new();
        let mut pt_pos = [0.0f32; 4];
        let mut pt_col = [0.0f32; 4];

        for (slot_idx, av_in) in avatar_inputs.iter().enumerate() {
            let Some(av_slot) = self.avatars.get_mut(slot_idx) else {
                continue;
            };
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
            let fallback_pose = av_in.fallback_pose;
            let anim_entry = av_in.anim_entry;
            let anim_elapsed_sec = av_in.anim_elapsed_sec;
            let anim_paused = av_in.anim_paused;
            let anim_norm_t = av_in.anim_norm_t;
            let anim_loop = av_in.anim_loop;
            let anim_speed = av_in.anim_speed;

            let combine = av_slot.combine;
            let size = av_in.size;
            let breeze = av_in.breeze.clamp(0.0, 3.0);
            let breeze_speed = av_in.breeze_speed.clamp(0.15, 3.0);
            let avatar_world = avatar_world * Mat4::from_scale(Vec3::splat(size.uniform_scale()));
            let mut cape_world: Option<Mat4> = None;
            let mut chest_delta = Mat4::IDENTITY;
            let mut cape_delta = Mat4::IDENTITY;
            let mut has_wing = false;
            let mut head_skin = Mat4::IDENTITY;
            let mut ref_mesh: Option<Arc<SkyMesh>> = None;
            let mut ref_posed_world: Vec<Mat4> = Vec::new();
            let mut clip_local_frame = 0.0f32;

            // An umbrella held open in hand: the kid's arms take the prop's hold stance while no
            // clip, or only a standing or sitting stance, drives them. Other clips keep their arms
            // and the umbrella follows the right hand.
            let held_anim = if custom_pose.prop_in_hand {
                av_slot.parts.iter().find_map(|p| p.held.as_ref()).map(|h| h.hold_anim.clone())
            } else {
                None
            };
            let holding = held_anim.is_some();
            let hold_entry = held_anim
                .flatten()
                .filter(|_| anim_entry.is_none_or(|e| e.category == AnimCategory::Stance))
                .and_then(|name| {
                    let lib = anim_lib.as_deref()?;
                    lib.all_entries.iter().find(|e| e.name == name).cloned()
                });

            // First pass: skin character-rigged parts (prop-only / zero-weight rigs attach rigidly to chest/cape/head).
            for part in &mut av_slot.parts {
            if part.slot == OutfitSlot::Wing {
                has_wing = true;
            }
            if is_character_rig(&part.mesh) && part.has_vertex_weights && !part.is_back_prop {
                let (mut skin, mut posed_world) = if custom_pose.enabled {
                    match custom_pose.base_mode {
                        CustomPoseBase::TPose => {
                            compute_pose_matrices(&part.mesh.bones, AvatarPose::TPose, time_sec)
                        }
                        CustomPoseBase::RelaxedStand => compute_pose_matrices(
                            &part.mesh.bones,
                            AvatarPose::RelaxedIdle,
                            time_sec,
                        ),
                        CustomPoseBase::CurrentAnim => {
                            if let (Some(lib), Some(entry)) =
                                (anim_lib.as_deref_mut(), anim_entry)
                            {
                                if let Some((s, w, lf)) = lib.sample_pose_and_frame(
                                    &part.mesh.bones,
                                    entry,
                                    anim_elapsed_sec,
                                    anim_paused,
                                    anim_norm_t,
                                    anim_loop,
                                    anim_speed,
                                ) {
                                    clip_local_frame = lf;
                                    (s, w)
                                } else {
                                    compute_pose_matrices(&part.mesh.bones, fallback_pose, time_sec)
                                }
                            } else {
                                compute_pose_matrices(&part.mesh.bones, fallback_pose, time_sec)
                            }
                        }
                    }
                } else if let (Some(lib), Some(entry)) = (anim_lib.as_deref_mut(), anim_entry) {
                    if let Some((s, w, lf)) = lib.sample_pose_and_frame(
                        &part.mesh.bones,
                        entry,
                        anim_elapsed_sec,
                        anim_paused,
                        anim_norm_t,
                        anim_loop,
                        anim_speed,
                    ) {
                        clip_local_frame = lf;
                        (s, w)
                    } else {
                        compute_pose_matrices(&part.mesh.bones, fallback_pose, time_sec)
                    }
                } else {
                    compute_pose_matrices(&part.mesh.bones, fallback_pose, time_sec)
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
                if breeze > 1e-3 && mesh_has_breeze_bones(&part.mesh.bones) {
                    // Skip body/mask/prop meshes with no cloth bones — that was the lag source.
                    skin = apply_breeze(
                        &part.mesh.bones,
                        &mut posed_world,
                        time_sec,
                        breeze,
                        breeze_speed,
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

        av_slot.avatar_world = avatar_world;
        if slot_idx == active_avatar_idx {
            let same_rig = match (&self.posed_joints_src, &ref_mesh) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same_rig {
                self.posed_joints.clear();
                self.posed_joints_src = ref_mesh.clone();
            }
            if let Some(mesh) = ref_mesh.as_deref() {
                for (b, &m) in mesh.bones.iter().zip(&ref_posed_world) {
                    let p = (avatar_world * m).w_axis.truncate();
                    match self.posed_joints.get_mut(&b.name) {
                        Some(v) => *v = p,
                        None => {
                            self.posed_joints.insert(b.name.clone(), p);
                        }
                    }
                }
            }
        }
        av_slot.ref_mesh = ref_mesh.clone();
        let ref_bones: Option<&[Bone]> = ref_mesh.as_deref().map(|m| m.bones.as_slice());

        let active_clip = av_slot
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

        let wing_bind = av_slot.parts.iter().find(|p| p.slot == OutfitSlot::Wing).and_then(|p| {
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
        for part in &mut av_slot.parts {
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
                    part.depth_bias,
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
        let (av_apv, av_api, av_xpv, av_xpi, av_pos, av_col) = av_slot.particle_sim.step_and_build(
            time_sec,
            cam_right,
            cam_up,
            ref_bones,
            &ref_posed_world_xf,
            anim_entry,
            clip_local_frame,
            &av_slot.outfit_fx,
        );
        let a_base = alpha_pv.len() as u32;
        alpha_pv.extend(av_apv);
        alpha_pi.extend(av_api.into_iter().map(|idx| idx + a_base));
        let x_base = add_pv.len() as u32;
        add_pv.extend(av_xpv);
        add_pi.extend(av_xpi.into_iter().map(|idx| idx + x_base));
        if av_col[3] > pt_col[3] {
            pt_pos = av_pos;
            pt_col = av_col;
        }
        }
        frame.point_light_pos = pt_pos;
        frame.point_light_color = pt_col;
        queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame));

        let alpha_idx_count = alpha_pi.len() as u32;
        let add_idx_count = add_pi.len() as u32;
        let total_pv = alpha_pv.len() + add_pv.len();
        let total_pi = alpha_pi.len() + add_pi.len();
        if total_pi > 0 {
            let add_v_base = alpha_pv.len() as u32;
            let mut combined_v = alpha_pv;
            combined_v.extend(add_pv);
            let mut combined_i = alpha_pi;
            combined_i.extend(add_pi.into_iter().map(|idx| idx + add_v_base));

            if total_pv > self.particle_vb_cap {
                self.particle_vb_cap = total_pv.next_power_of_two().max(64);
                self.particle_vb = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("particle_vb"),
                    size: (self.particle_vb_cap * std::mem::size_of::<ParticleVertexGpu>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if total_pi > self.particle_ib_cap {
                self.particle_ib_cap = total_pi.next_power_of_two().max(128);
                self.particle_ib = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("particle_ib"),
                    size: (self.particle_ib_cap * std::mem::size_of::<u32>()) as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let (Some(vb), Some(ib)) = (&self.particle_vb, &self.particle_ib) {
                queue.write_buffer(vb, 0, bytemuck::cast_slice(&combined_v));
                queue.write_buffer(ib, 0, bytemuck::cast_slice(&combined_i));
            }
        }

        let pl = if self.targets.samples > 1 {
            &self.pipelines
        } else {
            self.pipelines_single.as_ref().unwrap_or(&self.pipelines)
        };
        let t = &self.targets;
        let post = render_style.needs_post();
        if post {
            let [w, h] = t.size;
            let pu = PostUniforms {
                size: [w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32],
                params: [render_style.id() as f32, time_sec, px_scale, bg_mode.id()],
                depth: [CAM_NEAR, CAM_FAR, self.screen_window[2], self.screen_window[3]],
                extra: [
                    if capturing { 1.0 } else { 0.0 },
                    self.screen_window[0],
                    self.screen_window[1],
                    if self.level.is_loaded() { 1.0 } else { 0.0 },
                ],
            };
            queue.write_buffer(&self.post_buffer, 0, bytemuck::bytes_of(&pu));
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("avatar_render_encoder"),
        });

        let transparent = bg_mode == BackgroundMode::Transparent;
        // A loaded level fills the colour and depth targets first (see `level_layer`).
        let level_drawn = {
            let scene_target = if post { &t.scene_view } else { &t.output_view };
            self.level.render(
                device,
                queue,
                &mut encoder,
                &LevelTarget {
                    color: t.msaa_view.as_ref().unwrap_or(scene_target),
                    format: SCENE_FORMAT,
                    depth: &t.depth_view,
                    depth_format: wgpu::TextureFormat::Depth32Float,
                    samples: t.samples,
                    size: t.size,
                },
                &LevelFrame {
                    camera,
                    aspect,
                    time: time_sec,
                    frozen: capturing,
                    transparent_sky: transparent,
                    exposure: rig.exposure.clamp(0.1, 4.0),
                },
            )
        };
        let clear_color = if transparent {
            wgpu::Color::TRANSPARENT
        } else {
            wgpu::Color::BLACK
        };
        // With a post pass the scene lands in `scene_view` and the pass writes `output`.
        let scene_target = if post { &t.scene_view } else { &t.output_view };
        let (color_view, resolve_target, color_store) = match &t.msaa_view {
            Some(msaa) => (msaa, Some(scene_target), wgpu::StoreOp::Discard),
            None => (scene_target, None, wgpu::StoreOp::Store),
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("avatar_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: if level_drawn { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(clear_color) },
                        store: color_store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: if level_drawn { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) },
                        store: if post {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // 1. Backdrop. A transparent capture (or the legacy transparent screenshot) keeps
            // the cleared alpha; the viewport shows a checkerboard instead. A level brings its
            // own sky; the checkerboard still shows through a transparent one (the backdrop's
            // depth test keeps it behind the level).
            if !(transparent && (capturing || transparent_bg)) && (!level_drawn || transparent) {
                pass.set_pipeline(&pl.bg);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }

            // 2. Opaque & alpha-tested real map meshes + outfit meshes (clean depth writes)
            pass.set_pipeline(&pl.opaque);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);

            for mp in self
                .map_parts
                .iter()
                .chain(self.ghost_part.iter().map(|(_, part, _)| part))
            {
                let Some(g) = mp.gpu.as_ref().filter(|_| !mp.blended) else {
                    continue;
                };
                pass.set_bind_group(1, &g.bind_group, &[]);
                pass.set_vertex_buffer(0, g.vertex_buffer.slice(..));
                pass.set_index_buffer(g.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.index_count, 0, 0..1);
            }

            for av_slot in &self.avatars {
                let mut opaque: Vec<&GpuPart> = av_slot
                    .parts
                    .iter()
                    .filter(|p| p.alpha_mode != ShaderAlphaMode::Blended)
                    .collect();
                // Hair under hats and horns: draw accessories last so depth bias can win ties.
                opaque.sort_by_key(|p| match p.slot {
                    OutfitSlot::Body | OutfitSlot::Feet => 0,
                    OutfitSlot::Wing | OutfitSlot::Neck => 1,
                    OutfitSlot::Prop => 2,
                    OutfitSlot::Hair => 3,
                    OutfitSlot::Mask => 4,
                    OutfitSlot::Face => 5,
                    OutfitSlot::Hat => 6,
                    OutfitSlot::Horn => 7,
                });
                for part in opaque {
                    pass.set_bind_group(1, &part.bind_group, &[]);
                    pass.set_vertex_buffer(0, part.vertex_buffer.slice(..));
                    pass.set_index_buffer(part.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..part.index_count, 0, 0..1);
                }
                for part in &av_slot.parts {
                    if part.alpha_mode == ShaderAlphaMode::Blended
                        && let Some((_, cutout_bg)) = &part.cutout_material {
                            // Draw opaque trim/collars/feathers of Blended capes into depth first.
                            pass.set_bind_group(1, cutout_bg, &[]);
                            pass.set_vertex_buffer(0, part.vertex_buffer.slice(..));
                            pass.set_index_buffer(
                                part.index_buffer.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            pass.draw_indexed(0..part.index_count, 0, 0..1);
                        }
                }
            }

            // 3. Soft blended pass: studio pedestal & true translucent items
            pass.set_pipeline(&pl.blend);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);

            for mp in self
                .map_parts
                .iter()
                .chain(self.ghost_part.iter().map(|(_, part, _)| part))
            {
                let Some(g) = mp.gpu.as_ref().filter(|_| mp.blended) else {
                    continue;
                };
                pass.set_bind_group(1, &g.bind_group, &[]);
                pass.set_vertex_buffer(0, g.vertex_buffer.slice(..));
                pass.set_index_buffer(g.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.index_count, 0, 0..1);
            }

            if show_pedestal {
                pass.set_bind_group(1, &self.pedestal_bg, &[]);
                pass.set_vertex_buffer(0, self.pedestal_vb.slice(..));
                pass.set_index_buffer(self.pedestal_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.pedestal_ic, 0, 0..1);
            }

            for av_slot in &self.avatars {
                for part in &av_slot.parts {
                    if part.alpha_mode == ShaderAlphaMode::Blended {
                        pass.set_bind_group(1, &part.bind_group, &[]);
                        pass.set_vertex_buffer(0, part.vertex_buffer.slice(..));
                        pass.set_index_buffer(part.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..part.index_count, 0, 0..1);
                    }
                }
            }

            // 4. Particles, cape wing stars, and outfit light/glow sprites
            if total_pi > 0
                && let (Some(vb), Some(ib)) = (&self.particle_vb, &self.particle_ib) {
                    pass.set_bind_group(0, &self.frame_bind_group, &[]);
                    pass.set_bind_group(1, &self.particle_bg, &[]);
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    if alpha_idx_count > 0 {
                        pass.set_pipeline(&pl.particle_alpha);
                        pass.draw_indexed(0..alpha_idx_count, 0, 0..1);
                    }
                    if add_idx_count > 0 {
                        pass.set_pipeline(&pl.particle_add);
                        pass.draw_indexed(alpha_idx_count..alpha_idx_count + add_idx_count, 0, 0..1);
                    }
                }
        }

        if post {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.output_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pl.post);
            pass.set_bind_group(0, &t.post_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        queue.submit(std::iter::once(encoder.finish()));
    }

}

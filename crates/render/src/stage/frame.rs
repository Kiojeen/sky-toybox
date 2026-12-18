//! Drawing one frame: pose, draw, style, finish.
use super::*;
use data::kid::wind;

impl AvatarRenderState {
    /// One kid, for tools and tests. Seconds count at the clip's stored pace times `anim_speed`.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &OrbitCamera,
        lighting: LightingPreset,
        style: RenderStyle,
        atmosphere: &MapAtmosphere,
        rest: AvatarPose,
        anim_lib: Option<&mut AnimLibrary>,
        anim_entry: Option<&data::kid::anim::AnimEntryMeta>,
        secs: f32,
        paused: bool,
        at: f32,
        looping: bool,
        anim_speed: f32,
        pedestal: bool,
        time: f32,
        avatar_xf: AvatarSceneTransform,
        custom_pose: &CustomPoseState,
        size: AvatarSize,
        breeze: f32,
        breeze_speed: f32,
        transparent: bool,
    ) {
        let clip = anim_entry.map(|entry| ClipSample { entry, secs: secs * anim_speed, looping, held: paused.then_some(at), effects: true });
        let wind = (breeze > 1e-3).then(|| {
            wind::current_frame().unwrap_or_else(|| wind::WindFrame::still(wind::WindParams::from_strength(breeze, breeze_speed)))
        });
        let kid = AvatarRenderInput { visible: true, rest, clip, fade: None, layers: Vec::new(), avatar_xf, custom_pose, size, wind, cape: Default::default() };
        let frame =
            SceneFrame { camera, lighting, style, atmosphere, kids: &[kid], active: 0, pedestal, time, transparent, finish: Finish::default() };
        self.render_scene(device, queue, anim_lib, &frame);
    }

    /// Draws a frame into the viewport, or into the capture that is open.
    pub fn render_scene(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mut anim_lib: Option<&mut AnimLibrary>, scene: &SceneFrame) {
        let SceneFrame { camera, lighting, style: render_style, atmosphere: map_atmo, kids, active, pedestal, time: time_sec, transparent: transparent_bg, finish } =
            *scene;
        let aspect = self.viewport_size[0] as f32 / self.viewport_size[1].max(1) as f32;
        let vp = camera.view_proj(aspect);
        let eye = camera.eye();
        let level_atmo = self.level_atmosphere(lighting, camera);
        let setup = lighting.setup(level_atmo.as_ref().unwrap_or(map_atmo));
        let rig = self.light_rig;
        let in_level = level_atmo.is_some() && self.level.is_shown();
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
            // In a level its own picture has both already.
            sun_color: [sun[0], sun[1], sun[2], (if in_level { 1.0 } else { rig.exposure } * setup.exposure).clamp(0.1, 4.0)],
            // sky_top.w / bg_bottom.w: height and top of this frame within the whole image.
            sky_top: [sky_top[0], sky_top[1], sky_top[2], self.screen_window[3]],
            sky_horizon: [sky_hor[0], sky_hor[1], sky_hor[2], 1.0],
            ground_color: [ground[0], ground[1], ground[2], if in_level { 1.0 } else { rig.fill.clamp(0.0, 4.0) }],
            style_params: [render_style.id() as f32, time_sec, 65.0, 320.0],
            point_light_pos: [0.0; 4],
            point_light_color: [0.0; 4],
            rim_dir: [rim_dir.x, rim_dir.y, rim_dir.z, px_scale],
            rim_color: [rim[0], rim[1], rim[2], bg_mode.id()],
            bg_top: [bg_top[0], bg_top[1], bg_top[2], if capturing { 1.0 } else { 0.0 }],
            bg_bottom: [bg_bottom[0], bg_bottom[1], bg_bottom[2], self.screen_window[1]],
        };

        let ped_xf = kids
            .get(active)
            .or_else(|| kids.first())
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

        let (cam_right, cam_up, _) = camera.basis();
        let pose_cx = PoseCx { queue, time: time_sec, eye, right: cam_right, up: cam_up };
        let mut alpha_pv = Vec::<ParticleVertexGpu>::new();
        let mut alpha_pi = Vec::<u32>::new();
        let mut add_pv = Vec::<ParticleVertexGpu>::new();
        let mut add_pi = Vec::<u32>::new();
        let to_level = self.level.to_level();
        let mut casters = Vec::new();
        let mut hearts = vec![glam::Vec4::ZERO; self.avatars.len()];
        let mut pt_pos = [0.0f32; 4];
        let mut pt_col = [0.0f32; 4];

        for (i, (slot, kid)) in self.avatars.iter_mut().zip(kids).enumerate() {
            slot.visible = kid.visible;
            if !kid.visible {
                continue;
            }
            let posed = slot.pose(kid, anim_lib.as_deref_mut(), &pose_cx);
            for ((pv, pi), (v, ix)) in [(&mut alpha_pv, &mut alpha_pi), (&mut add_pv, &mut add_pi)].into_iter().zip([posed.alpha, posed.add]) {
                let base = pv.len() as u32;
                pv.extend(v);
                pi.extend(ix.into_iter().map(|i| i + base));
            }
            if let Some(rig) = slot.ref_mesh.as_ref().filter(|_| self.level.is_shown()) {
                let cape = slot.parts.iter().any(|p| p.slot == OutfitSlot::Wing);
                let caster = in_level::caster_of(&rig.bones, &posed.joints, cape, to_level);
                hearts[i] = caster.map_or(glam::Vec4::ZERO, |c| c.heart());
                casters.extend(caster);
            }
            if posed.light_color[3] > pt_col[3] {
                (pt_pos, pt_col) = (posed.light_pos, posed.light_color);
            }
            if i != active {
                continue;
            }
            let same_rig = match (&self.posed_joints_src, &slot.ref_mesh) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same_rig {
                self.posed_joints.clear();
                self.posed_joints_src = slot.ref_mesh.clone();
            }
            for (b, m) in slot.ref_mesh.iter().flat_map(|m| &m.bones).zip(&posed.joints) {
                let p = m.w_axis.truncate();
                match self.posed_joints.get_mut(&b.name) {
                    Some(v) => *v = p,
                    None => {
                        self.posed_joints.insert(b.name.clone(), p);
                    }
                }
            }
        }
        {
            let (v, i, xv, xi) = self.movement.build(time_sec, eye, cam_right, cam_up, &self.posed_joints);
            for ((pv, pi), (v, ix)) in [(&mut alpha_pv, &mut alpha_pi), (&mut add_pv, &mut add_pi)].into_iter().zip([(v, i), (xv, xi)]) {
                let base = pv.len() as u32;
                pv.extend(v);
                pi.extend(ix.into_iter().map(|i| i + base));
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

        let places = self.bind_places(device, queue, kids, &hearts, in_level);
        let painted = render_style.painted_in_strokes();
        if painted {
            self.prepare_strokes(device, queue);
        }
        let mut painter = painted
            .then(|| self.strokes.iter().position(|p| p.samples() == self.targets.samples))
            .flatten()
            .map(|i| self.strokes.swap_remove(i));
        if finish.is_needed() {
            self.prepare_finish(device, queue, camera, finish, time_sec, px_scale);
        }
        let pl = if self.targets.samples > 1 {
            &self.pipelines
        } else {
            self.pipelines_single.as_ref().unwrap_or(&self.pipelines)
        };
        let t = &self.targets;
        let post = render_style.needs_post();
        // Where the styled picture goes: the finishing pass takes it from its own texture.
        let styled = match &self.finish {
            Some(f) if finish.is_needed() => f.input(),
            _ => &t.output_view,
        };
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
            let scene_target = if post { &t.scene_view } else { styled };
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
                    casters: &casters,
                },
            )
        };
        let clear_color = if transparent {
            wgpu::Color::TRANSPARENT
        } else {
            wgpu::Color::BLACK
        };
        // With a post pass the scene lands in `scene_view` and the pass writes `output`.
        let scene_target = if post { &t.scene_view } else { styled };
        let (color_view, resolve_target, color_store) = match &t.msaa_view {
            Some(msaa) => (msaa, Some(scene_target), wgpu::StoreOp::Discard),
            None => (scene_target, None, wgpu::StoreOp::Store),
        };
        // Everything behind the kids, drawn first: the backdrop and the opaque set pieces.
        let draw_backdrop = |pass: &mut wgpu::RenderPass<'_>| {
            // A transparent capture (or the legacy transparent screenshot) keeps the cleared
            // alpha; the viewport shows a checkerboard instead. A level brings its own sky; the
            // checkerboard still shows through a transparent one (the backdrop's depth test
            // keeps it behind the level).
            if !(transparent && (capturing || transparent_bg)) && (!level_drawn || transparent) {
                pass.set_pipeline(&pl.bg);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            pass.set_pipeline(&pl.opaque);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            for (i, mp) in self
                .map_parts
                .iter()
                .chain(self.ghost_part.iter().map(|(_, part, _)| part))
                .enumerate()
            {
                let Some(g) = mp.gpu.as_ref().filter(|_| !mp.blended) else {
                    continue;
                };
                places.prop(pass, i);
                pass.set_bind_group(1, &g.bind_group, &[]);
                pass.set_vertex_buffer(0, g.vertex_buffer.slice(..));
                pass.set_index_buffer(g.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.index_count, 0, 0..1);
            }
        };
        let draw_pedestal = |pass: &mut wgpu::RenderPass<'_>| {
            match active < self.avatars.len() {
                true => places.kid(pass, active),
                false => places.studio(pass),
            }
            pass.set_bind_group(1, &self.pedestal_bg, &[]);
            pass.set_vertex_buffer(0, self.pedestal_vb.slice(..));
            pass.set_index_buffer(self.pedestal_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.pedestal_ic, 0, 0..1);
        };
        // A painted frame needs the finished set before the kids, to take its colours from.
        let scene_first = painter.is_some();
        if let Some(painter) = painter.as_mut() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("set_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: if level_drawn { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(clear_color) },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: if level_drawn { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: crate::pass_times("set_pass"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            draw_backdrop(&mut pass);
            if pedestal {
                // Solid here, so the floor has a depth to paint on.
                draw_pedestal(&mut pass);
            }
            drop(pass);
            painter.paint_scene(
                device,
                queue,
                &mut encoder,
                &self.frame_bind_group,
                &SetFrame {
                    color: color_view,
                    scene: &t.scene,
                    depth: &t.depth_view,
                    size: t.size,
                    view_proj: vp,
                    px_scale,
                    // Solid, gradient and transparent backdrops stay clean.
                    paint_sky: bg_mode == BackgroundMode::Environment || (level_drawn && !transparent),
                },
            );
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("avatar_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: if level_drawn || scene_first { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(clear_color) },
                        store: color_store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: if level_drawn || scene_first { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) },
                        store: if post || finish.is_needed() {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: crate::pass_times("avatar_pass"),
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // 1. The set, unless it is already there under its paint.
            if !scene_first {
                draw_backdrop(&mut pass);
            }

            // 2. Opaque & alpha-tested outfit meshes (clean depth writes)
            pass.set_pipeline(&pl.opaque);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);

            for (i, av_slot) in self.avatars.iter().enumerate().filter(|(_, a)| a.visible) {
                places.kid(&mut pass, i);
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

            for (i, mp) in self
                .map_parts
                .iter()
                .chain(self.ghost_part.iter().map(|(_, part, _)| part))
                .enumerate()
            {
                let Some(g) = mp.gpu.as_ref().filter(|_| mp.blended) else {
                    continue;
                };
                places.prop(&mut pass, i);
                pass.set_bind_group(1, &g.bind_group, &[]);
                pass.set_vertex_buffer(0, g.vertex_buffer.slice(..));
                pass.set_index_buffer(g.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.index_count, 0, 0..1);
            }

            if pedestal && !scene_first {
                draw_pedestal(&mut pass);
            }

            for (i, av_slot) in self.avatars.iter().enumerate().filter(|(_, a)| a.visible) {
                places.kid(&mut pass, i);
                for part in &av_slot.parts {
                    if part.alpha_mode == ShaderAlphaMode::Blended {
                        pass.set_bind_group(1, &part.bind_group, &[]);
                        pass.set_vertex_buffer(0, part.vertex_buffer.slice(..));
                        pass.set_index_buffer(part.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..part.index_count, 0, 0..1);
                    }
                }
            }

            // The paint itself goes over the kids as drawn, which fill any gap between strokes.
            if let Some(painter) = &painter {
                for part in self.avatars.iter().filter(|a| a.visible).flat_map(|a| &a.parts) {
                    if let Some(field) = &part.strokes {
                        painter.paint_kid(&mut pass, &self.frame_bind_group, &part.bind_group, field);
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
                    view: styled,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: crate::pass_times("post_pass"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pl.post);
            pass.set_bind_group(0, &t.post_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        if let Some(f) = self.finish.as_ref().filter(|_| finish.is_needed()) {
            f.run(&mut encoder, &finish, &t.output_view);
        }
        #[cfg(test)]
        crate::timing::resolve(&mut encoder);
        queue.submit(std::iter::once(encoder.finish()));
        self.strokes.extend(painter);
    }

    /// Builds what a stroke-painted frame needs and moves every kid's strokes to their pose.
    fn prepare_strokes(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let samples = self.targets.samples;
        if !self.strokes.iter().any(|p| p.samples() == samples) {
            self.strokes.push(StrokePainter::new(
                device,
                queue,
                &self.frame_bgl,
                &self.material_bgl,
                SCENE_FORMAT,
                samples,
                &self.brush_images,
            ));
        }
        let paint = |part: &mut GpuPart| {
            let field = part.strokes.get_or_insert_with(|| {
                StrokeField::new(
                    device,
                    &PartSurface {
                        slot: part.slot,
                        indices: &part.mesh.indices,
                        positions: &part.bind_positions,
                        normals: &part.bind_normals,
                        uv0: &part.mesh.uv0,
                        uv1: &part.mesh.uv1,
                        uv2: &part.mesh.uv2,
                        ao: &part.mesh.ao,
                    },
                )
            });
            let positions = if part.posed_positions.is_empty() { &part.bind_positions } else { &part.posed_positions };
            let normals = if part.posed_normals.is_empty() { &part.bind_normals } else { &part.posed_normals };
            field.pose(queue, positions, normals);
        };
        // Thousands of strokes a part: share the parts between a few threads.
        let parts = std::sync::Mutex::new(self.avatars.iter_mut().filter(|a| a.visible).flat_map(|a| &mut a.parts));
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(6));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let next = parts.lock().expect("no painter panicked").next();
                        let Some(part) = next else { break };
                        paint(part);
                    }
                });
            }
        });
    }
}

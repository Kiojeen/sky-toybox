//! Turning the kids' outfits into GPU parts.
use super::*;

impl AvatarRenderState {
    pub fn sync_outfit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        equipped: &HashMap<OutfitSlot, usize>,
        primary_dyes: &HashMap<OutfitSlot, [f32; 3]>,
        secondary_dyes: &HashMap<OutfitSlot, [f32; 3]>,
    ) {
        let cfg = AvatarSyncInput {
            equipped,
            primary_dyes,
            secondary_dyes,
        };
        self.sync_avatars(device, queue, catalog, &[cfg]);
    }

    pub fn sync_avatars(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        configs: &[AvatarSyncInput<'_>],
    ) {
        if self.brush_images.is_empty() {
            self.brush_images = ["BrushstrokeMask", "BrushstrokeSh"]
                .iter()
                .filter_map(|n| Some((n.to_string(), catalog.resolve_image_path(n)?.clone())))
                .collect();
        }
        let target_len = configs.len().max(1);
        while self.avatars.len() < target_len {
            self.avatars.push(AvatarSlotGpu::default());
        }
        self.avatars.truncate(target_len);
        if configs.is_empty() {
            // The one place that is always there keeps nobody from the scene before.
            self.avatars[0] = AvatarSlotGpu::default();
        }
        for (idx, cfg) in configs.iter().enumerate() {
            self.sync_single_avatar(
                idx,
                device,
                queue,
                catalog,
                cfg.equipped,
                cfg.primary_dyes,
                cfg.secondary_dyes,
            );
        }
    }

    pub(super) fn sync_single_avatar(
        &mut self,
        slot_idx: usize,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        equipped: &HashMap<OutfitSlot, usize>,
        primary_dyes: &HashMap<OutfitSlot, [f32; 3]>,
        secondary_dyes: &HashMap<OutfitSlot, [f32; 3]>,
    ) {
        let mut sig = Vec::with_capacity(OutfitSlot::ALL.len());
        for &slot in &OutfitSlot::ALL {
            if let Some(&id) = equipped.get(&slot) {
                sig.push((
                    slot,
                    id,
                    primary_dyes.get(&slot).copied(),
                    secondary_dyes.get(&slot).copied(),
                ));
            }
        }
        if sig == self.avatars[slot_idx].last_outfit_sig {
            return;
        }
        self.avatars[slot_idx].last_outfit_sig = sig;
        let mut out_parts: Vec<GpuPart> = Vec::new();
        let mut out_fx: Vec<OutfitFxKind> = Vec::new();
        let mut emblems = Emblems::default();

        if !self.particle_atlas_loaded {
            self.particle_atlas_loaded = true;
            if let Some(atlas_tex) = self.get_or_load_tex(device, queue, catalog, "ParticleAtlas", false) {
                self.particle_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("particle_bg"),
                    layout: &self.particle_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&atlas_tex.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
            }
        }

        let body_item = equipped
            .get(&OutfitSlot::Body)
            .and_then(|&id| catalog.items.get(id));

        let cape_mount = equipped
            .get(&OutfitSlot::Wing)
            .and_then(|&id| catalog.items.get(id))
            .filter(|it| !OutfitSlot::Wing.is_none_item(it))
            .and_then(|it| self.get_or_load_mesh(catalog, &it.raw.mesh))
            .map(|m| measure_cape_mount(Some(&m)))
            .unwrap_or_else(|| measure_cape_mount(None));
        let body_mesh = body_item.and_then(|it| self.get_or_load_mesh(catalog, &it.raw.mesh));
        let worn: Vec<(OutfitSlot, &OutfitItem)> = OutfitSlot::ALL
            .iter()
            .filter_map(|&slot| {
                let item = catalog.items.get(*equipped.get(&slot)?)?;
                Some((slot, item))
            })
            .collect();
        let combine = OutfitCombine::from_items(&worn);
        self.avatars[slot_idx].combine = combine;

        // What is drawn: each worn item, then the second piece the game draws with it, if any.
        let mut drawn: Vec<(OutfitSlot, &OutfitItem, bool)> = Vec::new();
        for &slot in &OutfitSlot::ALL {
            let Some(&id) = equipped.get(&slot) else {
                continue;
            };
            let Some(item) = catalog.items.get(id) else {
                continue;
            };
            if slot.is_none_item(item) || (slot == OutfitSlot::Prop && !item.raw.shows_on_back()) {
                continue;
            }
            drawn.push((slot, item, false));
            if let Some(overlay) = catalog.overlay_of(item) {
                drawn.push((slot, overlay, true));
            }
        }
        // Those pieces keep their own colours, so the dyes of the item do not reach them.
        let undyed = HashMap::new();
        for (slot, item, is_overlay) in drawn {
            let (primary_dyes, secondary_dyes) = if is_overlay { (&undyed, &undyed) } else { (primary_dyes, secondary_dyes) };
            let Some(mesh) = self.get_or_load_mesh(catalog, &item.raw.mesh) else {
                continue;
            };
            if mesh.positions.is_empty() || mesh.indices.is_empty() {
                continue;
            }

            let diffuse = self
                .get_or_load_tex(device, queue, catalog, &item.raw.diffuse_tex, false)
                .unwrap_or_else(|| self.white_tex.clone());
            let attrib = self
                .get_or_load_tex(device, queue, catalog, &item.raw.attrib_tex, true)
                .unwrap_or_else(|| self.black_tex.clone());
            // A placeable prop has a second colour texture, read at the mesh's fourth UV set. It
            // rides in the mask's slot and the mask's UV set: props have no dye mask.
            let paint = item
                .raw
                .paint()
                .and_then(|name| self.get_or_load_tex(device, queue, catalog, name, false));
            let mask = match &paint {
                Some(p) => p.clone(),
                None => self
                    .get_or_load_tex(device, queue, catalog, &item.raw.mask_tex, true)
                    .unwrap_or_else(|| self.black_tex.clone()),
            };
            let mesh = if paint.is_some() { Arc::new(paint_on_second_uvs(&mesh)) } else { mesh };

            let has_mask = item.raw.mask_tex != "None" && !item.raw.mask_tex.is_empty();
            let has_attrib = item.raw.attrib_tex != "None" && !item.raw.attrib_tex.is_empty();
            let alpha_mode = classify_shader_alpha(&item.raw.shader);

            // Only multiply base_hsv onto untinted white/mono ramps or explicit color overrides;
            // pre-colored CharRamp textures store neutral V=50..80 that shouldn't darken the diffuse.
            let should_apply_base = item.raw.takes_base_tint();
            let tint_rgb = if should_apply_base {
                if let Some(hsv) = item.raw.base_hsv {
                    srgb_to_linear3(hsv_deg_pct_to_rgb(hsv[0], hsv[1], hsv[2]))
                } else {
                    [1.0, 1.0, 1.0]
                }
            } else {
                [1.0, 1.0, 1.0]
            };

            let (p_rgb, p_apply) = if let Some(&dye) = primary_dyes.get(&slot) {
                (srgb_to_linear3(dye), 1.0)
            } else if should_apply_base {
                if let Some(hsv) = item.raw.primary_dye_hsv {
                    (
                        srgb_to_linear3(hsv_deg_pct_to_rgb(hsv[0], hsv[1], hsv[2])),
                        1.0,
                    )
                } else {
                    ([1.0, 1.0, 1.0], 0.0)
                }
            } else {
                ([1.0, 1.0, 1.0], 0.0)
            };

            let (s_rgb, s_apply) = if let Some(&dye) = secondary_dyes.get(&slot) {
                (srgb_to_linear3(dye), 1.0)
            } else if should_apply_base {
                if let Some(hsv) = item.raw.secondary_dye_hsv {
                    (
                        srgb_to_linear3(hsv_deg_pct_to_rgb(hsv[0], hsv[1], hsv[2])),
                        1.0,
                    )
                } else {
                    ([1.0, 1.0, 1.0], 0.0)
                }
            } else {
                ([1.0, 1.0, 1.0], 0.0)
            };

            let has_vertex_weights = mesh_has_vertex_weights(&mesh);
            // Back props use OutfitDefs `propOffset` on the cape bone. Even when the mesh
            // ships a skeleton, it is not a worn character rig — hang it, don't skin it.
            let is_back_prop = slot == OutfitSlot::Prop && item.raw.shows_on_back();
            let is_rigged = !is_back_prop && is_character_rig(&mesh) && has_vertex_weights;
            let seat_in_bone_frame = is_back_prop && item.raw.stays_closed_on_back() && folded_prop_skin(slot, item, &mesh).is_some();
            let model_matrix = if seat_in_bone_frame {
                folded_prop_world_matrix(cape_mount.bone_bind, &combine)
            } else if is_back_prop {
                prop_world_matrix(cape_mount.bone_bind, &combine)
            } else {
                Mat4::IDENTITY
            };
            let held = is_back_prop.then(|| held_prop_geometry(item, &mesh)).flatten();
            let face_fit = face_fit_from_items(slot, &combine);
            let (bind_positions, bind_normals) = compute_bind_adjusted_geometry(
                slot,
                item,
                &combine,
                &mesh,
                body_mesh.as_deref(),
                face_fit,
                is_rigged,
            );
            let clip_driver = item
                .raw
                .clipping_params
                .as_ref()
                .filter(|cp| has_nonzero_clip_driver(&cp.driver_params))
                .map(|cp| cp.driver_params.clone());
            let clip_receiver = item
                .raw
                .clipping_params
                .as_ref()
                .filter(|cp| !cp.receiver_params.clip_accept_types.is_empty())
                .map(|cp| cp.receiver_params.clone());

            let is_glitter_shader = item.raw.shader.contains("Glitter")
                || item.raw.shader.contains("Butterfly")
                || item.raw.shader.contains("Starfield")
                || item.raw.shader.contains("NineColor");
            let g_int = item
                .raw
                .glitter_intensity
                .unwrap_or(if is_glitter_shader { 0.85 } else { 0.0 });
            let g_scale = item.raw.glitter_scale.unwrap_or(1.0);
            let g_size = item.raw.glitter_size.unwrap_or(0.5);
            let scroll_speed = item.raw.scroll_speed();
            let fx_params = [g_int, g_scale, g_size, scroll_speed];

            let has_custom_attrib =
                has_attrib && item.raw.attrib_tex != "Red" && item.raw.attrib_tex != "Black";
            // Sky adds `lit * albedo * attrib.b * u_emissionScale`. Masks and face
            // accessories lean on that channel for glowing eyes and trim.
            let glow = if item.raw.shader.contains("ElderMask")
                || is_glitter_shader
                || scroll_speed.abs() > 1e-4
            {
                6.5
            } else if matches!(slot, OutfitSlot::Mask | OutfitSlot::Face | OutfitSlot::Horn)
                && has_attrib
            {
                5.5
            } else if item.raw.shader.contains("Cham") || has_custom_attrib {
                4.5
            } else if matches!(slot, OutfitSlot::Mask | OutfitSlot::Face) {
                2.8
            } else {
                1.0
            };
            // How far things that rest on the hair sit over it, which the model export uses to tuck
            // them in. The view does not use it: see the pose.
            let depth_bias = match slot {
                OutfitSlot::Hat => 0.85,
                OutfitSlot::Horn => 0.70,
                OutfitSlot::Face => 0.40,
                OutfitSlot::Mask => 0.18,
                _ => 0.0,
            };
            // The emblems of a cape with levels are meshes of their own, named for its star.
            let stars: Vec<StarShape> = if slot == OutfitSlot::Wing {
                let star = item.raw.cape_star();
                ["Inner", "Outer", "Extra"]
                    .into_iter()
                    .filter_map(|part| self.get_or_load_mesh(catalog, &format!("Avatar{star}Diamond{part}")))
                    .map(|m| StarShape::of(&m))
                    .collect()
            } else {
                Vec::new()
            };
            let fx = extract_outfit_fx(slot, item, &mesh, is_rigged, &stars);
            if slot == OutfitSlot::Wing {
                let to_bind = if is_rigged { wing_fit(&combine) } else { Mat4::IDENTITY };
                let cloth = Cloth { positions: &bind_positions, bones: &mesh.bone_indices, weights: &mesh.bone_weights, indices: &mesh.indices };
                emblems = Emblems::attach(&fx, to_bind, &cloth);
            }
            out_fx.extend(fx);
            // 1: the mask dyes it; 2: the second texture colours it; 3: the same, over a grain
            // that leaves it dark.
            let layer = match (&paint, item.raw.diffuse_tex.as_str()) {
                (None, _) => 0.0,
                (Some(_), "White") => 2.0,
                (Some(_), _) => 3.0,
            };
            let flags = [
                if paint.is_some() { layer } else if has_mask { 1.0 } else { 0.0 },
                if has_attrib { 1.0 } else { 0.0 },
                0.0,
                glow,
            ];
            let tint_color = [
                tint_rgb[0],
                tint_rgb[1],
                tint_rgb[2],
                (alpha_mode as u32) as f32,
            ];
            let primary_dye = [p_rgb[0], p_rgb[1], p_rgb[2], p_apply];
            let secondary_dye = [s_rgb[0], s_rgb[1], s_rgb[2], s_apply];

            let verts = build_gpu_vertices(&mesh, &bind_positions, &bind_normals);
            let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("part_vb"),
                size: (verts.len() * std::mem::size_of::<VertexGpu>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&verts));

            let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("part_ib"),
                size: (mesh.indices.len() * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&index_buffer, 0, bytemuck::cast_slice(&mesh.indices));

            let mat_uniforms = MaterialUniforms {
                model: model_matrix.to_cols_array_2d(),
                tint_color,
                primary_dye,
                secondary_dye,
                flags,
                clip_origin_a: [0.0; 4],
                clip_normal_a: [0.0; 4],
                clip_origin_b: [0.0; 4],
                clip_normal_b: [0.0; 4],
                clip_origin_c: [0.0; 4],
                clip_normal_c: [0.0; 4],
                clip_params: [0.0; 4],
                fx_params,
            };
            let material_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("part_mat_buf"),
                size: std::mem::size_of::<MaterialUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&material_buffer, 0, bytemuck::bytes_of(&mat_uniforms));

            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("part_bg"),
                layout: &self.material_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: material_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&diffuse.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&attrib.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&mask.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });

            let cutout_material = if alpha_mode == ShaderAlphaMode::Blended {
                let mut cutout_uniforms = mat_uniforms;
                cutout_uniforms.tint_color[3] = 3.0;
                let cutout_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("part_cutout_mat_buf"),
                    size: std::mem::size_of::<MaterialUniforms>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&cutout_buf, 0, bytemuck::bytes_of(&cutout_uniforms));
                let cutout_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("part_cutout_bg"),
                    layout: &self.material_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: cutout_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&diffuse.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&attrib.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&mask.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                Some((cutout_buf, cutout_bg))
            } else {
                None
            };

            let posed_positions = if alpha_mode == ShaderAlphaMode::Blended {
                bind_positions.clone()
            } else {
                Vec::new()
            };
            let sorted_indices = if alpha_mode == ShaderAlphaMode::Blended {
                mesh.indices.clone()
            } else {
                Vec::new()
            };

            let posed_normals = bind_normals.clone();
            let diffuse_tex_name = item.raw.diffuse_tex.clone();
            out_parts.push(GpuPart {
                slot,
                item_name: item.raw.name.clone(),
                mesh,
                has_vertex_weights,
                bind_positions,
                bind_normals,
                posed_positions,
                posed_normals,
                sorted_indices,
                clip_driver,
                clip_receiver,
                vertex_buffer,
                index_buffer,
                index_count: 0, // set below
                material_buffer,
                bind_group,
                cutout_material,
                model_matrix,
                world_model: model_matrix,
                is_back_prop,
                seat_in_bone_frame,
                held,
                showing_held: false,
                posed_world: Vec::new(),
                last_skin: Vec::new(),
                sorted_eye: None,
                strokes: None,
                depth_bias,
                diffuse_tex_name,
                tint_color,
                primary_dye,
                secondary_dye,
                flags,
                fx_params,
                alpha_mode,
            });
            if let Some(last) = out_parts.last_mut() {
                last.index_count = last.mesh.indices.len() as u32;
            }
        }
        self.avatars[slot_idx].emblems = emblems;
        self.avatars[slot_idx].parts = out_parts;
        self.avatars[slot_idx].outfit_fx = out_fx;
    }
}

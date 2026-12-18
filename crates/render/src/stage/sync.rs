//! Turning outfits, props and levels into GPU parts.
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
            let mask = self
                .get_or_load_tex(device, queue, catalog, &item.raw.mask_tex, true)
                .unwrap_or_else(|| self.black_tex.clone());

            let has_mask = item.raw.mask_tex != "None" && !item.raw.mask_tex.is_empty();
            let has_attrib = item.raw.attrib_tex != "None" && !item.raw.attrib_tex.is_empty();
            let alpha_mode = classify_shader_alpha(&item.raw.shader);

            // Only multiply base_hsv onto untinted white/mono ramps or explicit color overrides;
            // pre-colored CharRamp textures store neutral V=50..80 that shouldn't darken the diffuse.
            let should_apply_base = item.raw.color_override
                || item.raw.diffuse_tex == "White"
                || item.raw.diffuse_tex == "CharRampMono";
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
            let seat_in_bone_frame = is_back_prop && folded_prop_skin(slot, item, &mesh).is_some();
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
            let flags = [
                if has_mask { 1.0 } else { 0.0 },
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

    /// Puts a level read on a worker on the stage: its renderer and the CPU side of its pieces.
    /// Follow with [`Self::sync_map`].
    pub fn adopt_level(&mut self, level: PreparedLevel) {
        self.level = level.layer;
        self.map_parts.retain(|p| p.geom_key.level_piece.is_none());
        self.map_parts.extend(level.parts);
        for (path, mesh) in level.meshes {
            self.insert_mesh_file(&path, mesh);
        }
        for (name, mesh) in level.generated {
            self.insert_generated_mesh(&name, mesh);
        }
        self.last_map_sig = Default::default();
    }

    /// Puts the built-in set `preset` and the user's placements on the stage.
    pub fn sync_map(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        preset: &MapStagePreset,
        custom_meshes: &[MapMeshPlacement],
    ) {
        let sig_list: Vec<MapMeshPlacement> = preset
            .meshes
            .iter()
            .chain(custom_meshes.iter())
            .cloned()
            .collect();
        let sig = (preset.id.clone(), sig_list);
        if sig == self.last_map_sig && !self.level.needs_sync() {
            return;
        }
        self.last_map_sig = sig;
        self.level.sync_pieces(queue, custom_meshes);
        // The level renderer draws a loaded level's pieces; the studio keeps them on the CPU.
        let level_drawn = self.level.is_loaded();

        // Reuse parts whose geometry/material is unchanged; a transform-only change just
        // rewrites the model matrix in the part's uniform buffer.
        let mut old: Vec<Option<GpuMapPart>> =
            std::mem::take(&mut self.map_parts).into_iter().map(Some).collect();
        // Old parts by mesh, for placements that are not where they were in the list.
        let mut by_mesh: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, p) in old.iter().enumerate().rev() {
            if let Some(p) = p {
                by_mesh.entry(p.geom_key.mesh_name.clone()).or_default().push(i);
            }
        }
        let preset_len = preset.meshes.len();
        let mut new_parts = Vec::with_capacity(preset_len + custom_meshes.len());
        for (placed_idx, placement) in preset.meshes.iter().chain(custom_meshes.iter()).enumerate() {
            if !placement.visible {
                continue;
            }
            let custom_layer_idx = if placed_idx >= preset_len {
                Some(placed_idx - preset_len)
            } else {
                None
            };
            let key = map_geometry_key(placement);
            let pos = new_parts.len();
            let reuse_idx = if old
                .get(pos)
                .and_then(|o| o.as_ref())
                .is_some_and(|p| p.geom_key == key)
            {
                Some(pos)
            } else {
                by_mesh.get(&key.mesh_name).and_then(|at| {
                    at.iter().rev().copied().find(|&i| old[i].as_ref().is_some_and(|p| p.geom_key == key))
                })
            };
            // A reused part's buffer holds its last model; a new part's holds the placement's.
            let reused = reuse_idx.and_then(|i| old[i].take());
            let gpu = !(level_drawn && placement.level_piece.is_some());
            let reused = reused.filter(|p| p.gpu.is_some() == gpu);
            let Some(mut part) = reused.or_else(|| {
                self.build_map_part(device, queue, catalog, placement, custom_layer_idx, gpu)
            }) else {
                continue;
            };
            part.custom_layer_idx = custom_layer_idx;
            let placed = map_placement_model(&part.mesh, placement);
            // Built-in set pieces step back from the kid's stage; pieces the user placed stay
            // exactly where they were put.
            let model = if custom_layer_idx.is_none() {
                match part.stage_clearance {
                    Some((from, to)) if from == placed => to,
                    _ => {
                        let to = clear_of_stage(&part.mesh, placed);
                        part.stage_clearance = Some((placed, to));
                        to
                    }
                }
            } else {
                part.stage_clearance = None;
                placed
            };
            if model != part.world_model {
                part.world_model = model;
                part.world_bbox = world_bbox_of(&part.mesh, model);
                if !part.blended {
                    part.floor_grid = FloorGrid::build(&part.mesh, model);
                    part.walls = solid_walls(&part.mesh, model, part.alpha_mode, part.world_bbox);
                }
                if let Some(g) = &part.gpu {
                    queue.write_buffer(&g.material_buffer, 0, bytemuck::cast_slice(&model.to_cols_array()));
                }
            }
            new_parts.push(part);
        }
        self.map_parts = new_parts;
    }

    /// Show one placement that follows the cursor while it is dragged in from the palette.
    /// Only its transform is rewritten while the same item keeps moving.
    pub fn set_drag_ghost(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        ghost: Option<&MapMeshPlacement>,
    ) {
        let Some(ghost) = ghost else {
            self.ghost_part = None;
            return;
        };
        let mut sig = ghost.clone();
        sig.offset = [0.0; 3];
        let cached = matches!(&self.ghost_part, Some((have, _, _)) if *have == sig);
        if !cached {
            self.ghost_part = self
                .build_map_part(device, queue, catalog, &sig, None, true)
                .map(|part| {
                    let base = part.world_model;
                    (sig, part, base)
                });
        }
        if let Some((_, part, base)) = &mut self.ghost_part {
            let model = Mat4::from_translation(Vec3::from(ghost.offset)) * *base;
            part.world_model = model;
            if let Some(g) = &part.gpu {
                queue.write_buffer(&g.material_buffer, 0, bytemuck::cast_slice(&model.to_cols_array()));
            }
        }
    }

    pub(super) fn build_map_part(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        placement: &MapMeshPlacement,
        custom_layer_idx: Option<usize>,
        gpu: bool,
    ) -> Option<GpuMapPart> {
            let outfit_item_opt = placement
                .mesh_name
                .strip_prefix("outfit:")
                .and_then(|iname| catalog.items.iter().find(|it| it.name == iname))
                .cloned();
            let mesh = if let Some(custom_p) = &placement.custom_path {
                self.get_or_load_mesh_path(custom_p)
            } else if let Some(ref it) = outfit_item_opt {
                self.get_or_load_mesh(catalog, &it.raw.mesh)
            } else {
                self.get_or_load_mesh(catalog, &placement.mesh_name)
            };
            let Some(mesh) = mesh else {
                return None;
            };
            if mesh.positions.is_empty() || mesh.indices.is_empty() {
                return None;
            }

            let mut part = cpu_part(placement, mesh.clone(), outfit_item_opt.as_ref(), custom_layer_idx);
            let (model, lin_tint, map_alpha_mode) = (part.world_model, part.tint_linear, part.alpha_mode);
            let gpu = gpu.then(|| {
                let (diffuse, mask_tex, attrib_tex, flags) = if let Some(ref it) = outfit_item_opt {
                    let diff = if !it.raw.diffuse_tex.is_empty() {
                        self.get_or_load_tex(device, queue, catalog, &it.raw.diffuse_tex, false)
                    } else {
                        None
                    }
                    .unwrap_or_else(|| self.white_tex.clone());
                    let mask = if !it.raw.mask_tex.is_empty() {
                        self.get_or_load_tex(device, queue, catalog, &it.raw.mask_tex, true)
                    } else {
                        None
                    };
                    let attr = if !it.raw.attrib_tex.is_empty() {
                        self.get_or_load_tex(device, queue, catalog, &it.raw.attrib_tex, true)
                    } else {
                        None
                    };
                    let f = [
                        if mask.is_some() { 1.0 } else { 0.0 },
                        if attr.is_some() { 1.0 } else { 0.0 },
                        0.0,
                        0.35,
                    ];
                    (
                        diff,
                        mask.unwrap_or_else(|| self.black_tex.clone()),
                        attr.unwrap_or_else(|| self.black_tex.clone()),
                        f,
                    )
                } else {
                    let diff = self
                        .get_or_load_tex(device, queue, catalog, &placement.diffuse_tex, false)
                        .or_else(|| self.get_or_load_tex(device, queue, catalog, "StoneBase", false))
                        .unwrap_or_else(|| self.white_tex.clone());
                    let paint = placement.paint_tex.as_ref().filter(|_| mesh.uv3.len() == mesh.positions.len());
                    let paint = paint.and_then(|t| self.get_or_load_tex(device, queue, catalog, t, false));
                    // Stone and wood under a second texture reflect about a tenth of the light. Levels
                    // are lit for that; the studio's light is several times weaker.
                    let painted = match paint {
                        Some(_) if placement.diffuse_tex == "White" => 1.0,
                        Some(_) => 4.0,
                        None => 0.0,
                    };
                    (
                        diff,
                        paint.unwrap_or_else(|| self.black_tex.clone()),
                        self.black_tex.clone(),
                        [0.0, painted, 2.0, 0.0],
                    )
                };

                let mut verts = build_gpu_vertices(&mesh, &mesh.positions, &mesh.normals);
                if outfit_item_opt.is_none() && flags[1] > 0.5 {
                    for (v, uv) in verts.iter_mut().zip(&mesh.uv3) {
                        v.uv2 = uv.to_array();
                    }
                }
                let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("map_vb"),
                    size: (verts.len() * std::mem::size_of::<VertexGpu>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&verts));

                let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("map_ib"),
                    size: (mesh.indices.len() * std::mem::size_of::<u32>()) as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&index_buffer, 0, bytemuck::cast_slice(&mesh.indices));

                let mat_uniforms = MaterialUniforms {
                    model: model.to_cols_array_2d(),
                    tint_color: [lin_tint[0], lin_tint[1], lin_tint[2], map_alpha_mode],
                    primary_dye: [0.0; 4],
                    secondary_dye: [0.0; 4],
                    flags,
                    clip_origin_a: [0.0; 4],
                    clip_normal_a: [0.0; 4],
                    clip_origin_b: [0.0; 4],
                    clip_normal_b: [0.0; 4],
                    clip_origin_c: [0.0; 4],
                    clip_normal_c: [0.0; 4],
                    clip_params: [0.0; 4],
                    fx_params: [0.0; 4],
                };
                let material_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("map_mat_buf"),
                    size: std::mem::size_of::<MaterialUniforms>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&material_buffer, 0, bytemuck::bytes_of(&mat_uniforms));

                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("map_bg"),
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
                            resource: wgpu::BindingResource::TextureView(&mask_tex.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&attrib_tex.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });

                MapPartGpu {
                    vertex_buffer,
                    index_buffer,
                    index_count: mesh.indices.len() as u32,
                    material_buffer,
                    bind_group,
                }
            });
            part.gpu = gpu;
            Some(part)
    }

    /// Makes a mesh that has no file (level terrain) available to map placements whose
    /// `mesh_name` is `name` and that have no `custom_path`.
    pub fn insert_generated_mesh(&mut self, name: &str, mesh: Arc<GameMesh>) {
        self.mesh_cache.insert(name.to_string(), Some(mesh));
    }

    /// Puts a mesh read elsewhere (a worker thread) where `custom_path` placements find it.
    pub fn insert_mesh_file(&mut self, path: &std::path::Path, mesh: Arc<GameMesh>) {
        self.mesh_cache.insert(format!("path:{}", path.display()), Some(mesh));
    }

    /// Forgets a level's generated meshes and the files only it used.
    pub fn forget_meshes(&mut self, gone: impl Fn(&str) -> bool) {
        self.mesh_cache.retain(|k, _| !gone(k));
    }

    /// Looks for the placements' meshes again at the next `sync_map`: one that was missing has
    /// arrived.
    pub fn map_changed(&mut self) {
        self.last_map_sig = Default::default();
    }

    /// Makes an sRGB texture that has no game file (an imported model's) available under
    /// `name` to placements and to export.
    pub fn insert_generated_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        rgba: Arc<(u32, u32, Vec<u8>)>,
    ) {
        let img = DecodedImage {
            width: rgba.0,
            height: rgba.1,
            srgb: true,
            is_single_channel: false,
            rgba: rgba.2.clone(),
        };
        let entry = Arc::new(upload_rgba_texture(device, queue, &img, name));
        self.tex_cache.insert(name.to_string(), Some(entry));
        self.generated_rgba.insert(name.to_string(), rgba);
    }

    /// Draws `picture` wherever the game's texture `name` is used; `None` goes back to the
    /// game's. Pixels are in the order and colour space the texture decodes to.
    pub fn repaint(&mut self, name: &str, picture: Option<Arc<(u32, u32, Vec<u8>)>>) {
        match picture {
            Some(p) => self.repaints.insert(name.to_owned(), p),
            None => self.repaints.remove(name),
        };
        self.tex_cache.remove(name);
        self.tex_cache.remove(&format!("lin:{name}"));
        // Parts hold on to their textures: build those again.
        for a in &mut self.avatars {
            a.last_outfit_sig.clear();
        }
        self.map_parts.retain(|p| p.gpu.is_none() || p.diffuse_tex_name != name);
        self.last_map_sig = Default::default();
    }

    /// Whether `insert_generated_mesh` / `insert_generated_texture` already hold `name`.
    pub fn has_generated(&self, name: &str) -> bool {
        self.generated_rgba.contains_key(name) || matches!(self.mesh_cache.get(name), Some(Some(_)))
    }

    pub(super) fn get_or_load_mesh(&mut self, catalog: &AssetCatalog, name: &str) -> Option<Arc<GameMesh>> {
        if let Some(m) = self.mesh_cache.get(name) {
            return m.clone();
        }
        let loaded = match catalog.load_mesh(name) {
            Some(read) => match read {
                Ok(m) => Some(Arc::new(m)),
                Err(e) => {
                    eprintln!("Failed to load mesh {name}: {e:#}");
                    None
                }
            },
            None => None,
        };
        self.mesh_cache.insert(name.to_string(), loaded.clone());
        loaded
    }

    /// Load a `.mesh` from an explicit file path through the shared mesh cache.
    pub(super) fn get_or_load_mesh_path(&mut self, path: &std::path::Path) -> Option<Arc<GameMesh>> {
        let key = format!("path:{}", path.display());
        if let Some(m) = self.mesh_cache.get(&key) {
            return m.clone();
        }
        let loaded = match load_mesh_file(path) {
            Ok(m) => Some(Arc::new(m)),
            Err(e) => {
                eprintln!("Failed to load mesh file {}: {e:#}", path.display());
                None
            }
        };
        self.mesh_cache.insert(key, loaded.clone());
        loaded
    }

    pub(super) fn get_or_load_tex(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        name: &str,
        force_linear: bool,
    ) -> Option<Arc<GpuTextureEntry>> {
        if name.is_empty() || name == "None" {
            return None;
        }
        let cache_key = if force_linear {
            format!("lin:{name}")
        } else {
            name.to_string()
        };
        if let Some(t) = self.tex_cache.get(&cache_key) {
            return t.clone();
        }
        let loaded = match catalog.resolve_image_path(name) {
            Some(path) => match load_ktx_file(path) {
                Ok(mut img) => {
                    if let Some(p) = self.repaints.get(name) {
                        (img.width, img.height) = (p.0, p.1);
                        img.rgba.clone_from(&p.2);
                    }
                    if force_linear {
                        img.srgb = false;
                    }
                    Some(Arc::new(upload_rgba_texture(device, queue, &img, name)))
                }
                Err(e) => {
                    eprintln!("Failed to load texture {name}: {e:#}");
                    None
                }
            },
            None => None,
        };
        self.tex_cache.insert(cache_key, loaded.clone());
        loaded
    }
}



/// A placement ready for picking, floors and export; what the studio draws it with is separate.
pub(super) fn cpu_part(
    placement: &MapMeshPlacement,
    mesh: Arc<GameMesh>,
    outfit: Option<&OutfitItem>,
    custom_layer_idx: Option<usize>,
) -> GpuMapPart {
    let model = map_placement_model(&mesh, placement);
    let world_bbox = world_bbox_of(&mesh, model);
    let alpha_mode = placement_alpha_mode(placement);
    let blended = alpha_mode > 3.5;
    GpuMapPart {
        geom_key: map_geometry_key(placement),
        name: placement.mesh_name.strip_prefix("outfit:").unwrap_or(&placement.mesh_name).to_string(),
        custom_layer_idx,
        world_bbox,
        floor_grid: if blended { None } else { FloorGrid::build(&mesh, model) },
        walls: solid_walls(&mesh, model, alpha_mode, world_bbox),
        mesh,
        world_model: model,
        stage_clearance: None,
        diffuse_tex_name: outfit.map_or(&placement.diffuse_tex, |it| &it.raw.diffuse_tex).clone(),
        tint_linear: srgb_to_linear3(placement.tint),
        gpu: None,
        blended,
        alpha_mode,
    }
}

/// The walls of a part a kid cannot pass: none for leaves and clouds, which are drawn as
/// cut-out or blended cards, and none for what is lower than a step.
fn solid_walls(mesh: &GameMesh, model: Mat4, alpha_mode: f32, bbox: (Vec3, Vec3)) -> Option<FloorGrid> {
    (alpha_mode < 0.5 && bbox.1.y - bbox.0.y > 5.0).then(|| FloorGrid::walls(mesh, model)).flatten()
}

/// The shader's alpha mode: 0 opaque, 1 cutout, 4 blended. Guessed from the names when the
/// placement does not say.
fn placement_alpha_mode(placement: &MapMeshPlacement) -> f32 {
    if let Some(surface) = placement.surface {
        return match surface {
            MapSurface::Opaque => 0.0,
            MapSurface::Cutout => 1.0,
            MapSurface::Blended => 4.0,
        };
    }
    let mesh = placement.mesh_name.to_ascii_lowercase();
    let tex = placement.diffuse_tex.to_ascii_lowercase();
    if mesh.contains("skydome") || mesh.contains("skybox") {
        0.0
    } else if ["foliage", "leaf", "bush", "grass", "flower"].iter().any(|w| mesh.contains(w))
        || ["leaves", "grass", "wisteria", "petal"].iter().any(|w| tex.contains(w))
    {
        1.0
    } else if mesh.contains("cloud") || tex.contains("cloud") {
        4.0
    } else {
        0.0
    }
}

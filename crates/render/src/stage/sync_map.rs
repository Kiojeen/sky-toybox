//! Putting a level and the studio's placements on the stage as map parts.
use super::*;

impl AvatarRenderState {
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
            // What a closet prop is drawn with when it is only dyed and lit; one with a second colour
            // texture is a placeable and is drawn like the studio's own placements.
            let worn_look = outfit_item_opt.as_ref().filter(|it| it.raw.paint().is_none());
            let gpu = gpu.then(|| {
                // The slots are the shader's: its `tex_attrib` is bound second and `tex_mask` third.
                let (diffuse, attrib_slot, mask_slot, flags) = if let Some(it) = worn_look {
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
                        attr.unwrap_or_else(|| self.black_tex.clone()),
                        mask.unwrap_or_else(|| self.black_tex.clone()),
                        f,
                    )
                } else {
                    let (diffuse_name, paint_name) = match &outfit_item_opt {
                        Some(it) => (it.raw.diffuse_tex.as_str(), it.raw.paint()),
                        None => (placement.diffuse_tex.as_str(), placement.paint_tex.as_deref()),
                    };
                    let diff = self
                        .get_or_load_tex(device, queue, catalog, diffuse_name, false)
                        .or_else(|| self.get_or_load_tex(device, queue, catalog, "StoneBase", false))
                        .unwrap_or_else(|| self.white_tex.clone());
                    let paint = paint_name.and_then(|t| self.get_or_load_tex(device, queue, catalog, t, false));
                    // Stone and wood under a second texture reflect about a tenth of the light. Levels
                    // are lit for that; the studio's light is several times weaker.
                    let painted = match paint {
                        Some(_) if diffuse_name == "White" => 1.0,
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
                if worn_look.is_none() && flags[1] > 0.5 {
                    // The game reads zeros where a mesh has no fourth set.
                    for (v, uv) in verts.iter_mut().zip(mesh.uv3.iter().copied().chain(std::iter::repeat(Vec2::ZERO))) {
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
                            resource: wgpu::BindingResource::TextureView(&attrib_slot.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&mask_slot.view),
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
        runs: Default::default(),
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

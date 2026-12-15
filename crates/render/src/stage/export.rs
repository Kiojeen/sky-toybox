//! The scene on screen as plain meshes and armatures for the writers.
use super::*;
use exchange::{
    ExportAlpha, ExportClip, ExportClipPlane, ExportDye, ExportLook, ExportSurface, load_brush_marks, stroke_width,
};

impl AvatarRenderState {
    /// Collect all posed avatars, equipped props, and placed scene objects in world space for 3D export.
    /// Always decodes diffuse textures; see [`Self::build_export_scene_opts`].
    #[allow(clippy::too_many_arguments, dead_code)]
    pub fn build_export_scene(
        &self,
        catalog: &AssetCatalog,
        include_scene_objects: bool,
        include_bones: bool,
        camera: &OrbitCamera,
        render_style: RenderStyle,
        lighting: LightingPreset,
        map_atmo: &MapAtmosphere,
    ) -> ExportSceneData {
        self.build_export_scene_opts(
            catalog,
            include_scene_objects,
            include_bones,
            camera,
            render_style,
            lighting,
            map_atmo,
            true,
        )
    }

    /// Like [`Self::build_export_scene`]; with `include_textures == false` no texture is decoded
    /// (`diffuse_rgba` stays `None`). Otherwise each distinct texture is decoded once and shared.
    #[allow(clippy::too_many_arguments)]
    pub fn build_export_scene_opts(
        &self,
        catalog: &AssetCatalog,
        include_scene_objects: bool,
        include_bones: bool,
        camera: &OrbitCamera,
        render_style: RenderStyle,
        lighting: LightingPreset,
        map_atmo: &MapAtmosphere,
        include_textures: bool,
    ) -> ExportSceneData {
        let level_atmo = self.level_atmosphere(lighting, camera);
        let setup = lighting.setup(level_atmo.as_ref().unwrap_or(map_atmo));
        let rig = self.light_rig;
        let key_dir = if rig.custom_direction {
            rig.direction()
        } else {
            Vec3::from(setup.key_dir).normalize_or_zero()
        };
        let key_color = rig.key_color.unwrap_or(setup.key_color).map(|c| c * rig.key.clamp(0.0, 4.0));
        let rim_strength = setup.rim * rig.rim.clamp(0.0, 4.0);
        let (cam_right, _, to_cam) = camera.basis();
        let away = Vec3::new(-to_cam.x, 0.0, -to_cam.z).normalize_or(Vec3::Z);
        let side = if key_dir.dot(cam_right) > 0.0 { -1.0 } else { 1.0 };
        let rim_dir = (away + Vec3::Y * 0.55 + cam_right * side * 0.55).normalize();
        let mut out = ExportSceneData {
            camera_eye: camera.eye().to_array(),
            camera_target: camera.target.to_array(),
            fov_deg: camera.fov_deg,
            sun_dir: key_dir.to_array(),
            sun_color: key_color,
            rim_dir: rim_dir.to_array(),
            rim_color: rig.rim_color.unwrap_or(setup.rim_color).map(|c| c * rim_strength),
            sky_top: setup.sky_top,
            sky_horizon: setup.sky_horizon,
            ground_color: setup.ground,
            render_style_id: render_style.id(),
            render_style_name: render_style.label().to_string(),
            look: ExportLook {
                sun: srgb_to_linear3(rig.key_color.unwrap_or(setup.key_color)).map(|c| c * rig.key.clamp(0.0, 4.0)),
                sky_top: srgb_to_linear3(setup.sky_top),
                sky_horizon: srgb_to_linear3(setup.sky_horizon),
                ground: srgb_to_linear3(setup.ground),
                rim: srgb_to_linear3(rig.rim_color.unwrap_or(setup.rim_color)).map(|c| c * rim_strength),
                exposure: (rig.exposure * setup.exposure).clamp(0.1, 4.0),
                fill: rig.fill.clamp(0.0, 4.0),
                background: self.background,
                level: self.level.is_loaded() && include_scene_objects,
                pedestal: None,
                brush: include_textures
                    .then(|| self.brush_images.get("BrushstrokeMask").zip(self.brush_images.get("BrushstrokeSh")))
                    .flatten()
                    .and_then(|(m, n)| load_brush_marks(m, n))
                    .map(Arc::new),
                realm: None,
            },
            ..Default::default()
        };
        let mut tex_memo: HashMap<String, Option<Arc<(u32, u32, Vec<u8>)>>> = HashMap::new();
        let mut decode_tex = |tex_name: &str| -> Option<Arc<(u32, u32, Vec<u8>)>> {
            if !include_textures || tex_name.is_empty() {
                return None;
            }
            tex_memo
                .entry(tex_name.to_string())
                .or_insert_with(|| {
                    if let Some(rgba) = self.repaints.get(tex_name).or_else(|| self.generated_rgba.get(tex_name)) {
                        return Some(rgba.clone());
                    }
                    let p = catalog.resolve_image_path(tex_name)?;
                    let img = load_ktx_file(p).ok()?;
                    Some(Arc::new((img.width, img.height, img.rgba)))
                })
                .clone()
        };
        // Exporters assume counter-clockwise front faces; a mirroring transform flips that.
        let oriented_indices = |indices: &[u32], model: Mat4| -> Vec<u32> {
            let mut out = indices.to_vec();
            if model.determinant() < 0.0 {
                for tri in out.as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }
            out
        };

        for (av_idx, av) in self.avatars.iter().enumerate() {
            let rig = include_bones
                .then(|| export_rig_for_avatar(av))
                .flatten();
            let skel_idx = rig.as_ref().map(|r| {
                out.skeletons.push(ExportSkeleton {
                    name: if self.avatars.len() > 1 {
                        format!("SkyKid{}_Armature", av_idx + 1)
                    } else {
                        "SkyKid_Armature".to_string()
                    },
                    bones: r.bones.clone(),
                });
                out.skeletons.len() - 1
            });
            for (pi, part) in av.parts.iter().enumerate() {
                let src_pos = if !part.posed_positions.is_empty() {
                    &part.posed_positions
                } else {
                    &part.bind_positions
                };
                let src_norm = if !part.posed_normals.is_empty() {
                    &part.posed_normals
                } else {
                    &part.bind_normals
                };
                let normal_mat = part.world_model.inverse().transpose();
                let positions: Vec<[f32; 3]> = src_pos
                    .iter()
                    .map(|&p| part.world_model.transform_point3(p).to_array())
                    .collect();
                let normals: Vec<[f32; 3]> = src_norm
                    .iter()
                    .map(|&n| normal_mat.transform_vector3(n).normalize_or_zero().to_array())
                    .collect();
                let uvs: Vec<[f32; 2]> = part
                    .mesh
                    .uv0
                    .iter()
                    .map(|uv| [uv.x, uv.y])
                    .collect();
                let (joints, weights) = match &rig {
                    Some(r) => r.part_weights(pi, part, positions.len()),
                    None => (Vec::new(), Vec::new()),
                };
                let diffuse_rgba = decode_tex(&part.diffuse_tex_name);
                let col = [part.tint_color[0], part.tint_color[1], part.tint_color[2], 1.0];
                // Dyes go through the item's mask (second UV set), as in the shader.
                let dyed = part.flags[0] > 0.5 && (part.primary_dye[3] > 0.5 || part.secondary_dye[3] > 0.5);
                let dye = dyed
                    .then(|| catalog.items.iter().find(|it| it.raw.name == part.item_name))
                    .flatten()
                    .and_then(|it| decode_tex(&it.raw.mask_tex))
                    .map(|mask| ExportDye {
                        // Meshes without a second UV set read the mask with uv0 (see build_gpu_vertices).
                        uv1: if part.mesh.uv1.len() == uvs.len() && part.mesh.uv1.iter().any(|u| u.length_squared() > 1e-6) {
                            part.mesh.uv1.iter().map(|uv| [uv.x, uv.y]).collect()
                        } else {
                            uvs.clone()
                        },
                        mask,
                        primary: part.primary_dye,
                        secondary: part.secondary_dye,
                    });
                let surface = ExportSurface {
                    ao: part.mesh.ao.clone(),
                    // Same fallback as `build_gpu_vertices`.
                    uv2: if part.mesh.uv2.len() == uvs.len() && part.mesh.uv2.iter().any(|u| u.length_squared() > 1e-6) {
                        part.mesh.uv2.iter().map(|uv| [uv.x, uv.y]).collect()
                    } else {
                        uvs.clone()
                    },
                    attrib: (part.flags[1] > 0.5)
                        .then(|| catalog.items.iter().find(|it| it.raw.name == part.item_name))
                        .flatten()
                        .and_then(|it| decode_tex(&it.raw.attrib_tex).map(|t| (it.raw.attrib_tex.clone(), t))),
                    glow: part.flags[3],
                    glitter: [part.fx_params[0], part.fx_params[1], part.fx_params[2]],
                    worn: true,
                    lift: part.depth_bias,
                    owner: Some(av_idx),
                    hair: part.slot == OutfitSlot::Hair,
                    clip: export_clip_planes(av, part),
                    stroke: stroke_width(part.slot),
                    keep_glow: matches!(part.slot, OutfitSlot::Mask | OutfitSlot::Face),
                    ..Default::default()
                };
                let prefix = if self.avatars.len() > 1 {
                    format!("Avatar{}_{}", av_idx + 1, part.item_name)
                } else {
                    part.item_name.clone()
                };
                out.meshes.push(ExportMesh {
                    name: prefix,
                    positions,
                    normals,
                    uvs,
                    indices: oriented_indices(&part.mesh.indices, part.world_model),
                    base_color_rgba: col,
                    diffuse_tex_name: part.diffuse_tex_name.clone(),
                    diffuse_rgba,
                    skeleton: if joints.is_empty() { None } else { skel_idx },
                    joints,
                    weights,
                    alpha: ExportAlpha::from_shader_mode(part.alpha_mode as u32 as f32),
                    dye,
                    surface,
                });
            }
        }

        if include_scene_objects {
            for (mi, mp) in self.map_parts.iter().enumerate() {
                let normal_mat = mp.world_model.inverse().transpose();
                let positions: Vec<[f32; 3]> = mp
                    .mesh
                    .positions
                    .iter()
                    .map(|&p| mp.world_model.transform_point3(p).to_array())
                    .collect();
                let normals: Vec<[f32; 3]> = mp
                    .mesh
                    .normals
                    .iter()
                    .map(|&n| normal_mat.transform_vector3(n).normalize_or_zero().to_array())
                    .collect();
                // Things that are white but for their second texture are exported with that one.
                let paint = mp.geom_key.paint_tex.as_ref().filter(|_| mp.diffuse_tex_name == "White" && mp.mesh.uv3.len() == mp.mesh.positions.len());
                let diffuse = paint.unwrap_or(&mp.diffuse_tex_name);
                let uvs: Vec<[f32; 2]> = if paint.is_some() { &mp.mesh.uv3 } else { &mp.mesh.uv0 }
                    .iter()
                    .map(|uv| [uv.x, uv.y])
                    .collect();
                out.meshes.push(ExportMesh {
                    name: format!("Scene_{}_{}", mi + 1, mp.name),
                    positions,
                    normals,
                    uvs,
                    indices: oriented_indices(&mp.mesh.indices, mp.world_model),
                    base_color_rgba: [mp.tint_linear[0], mp.tint_linear[1], mp.tint_linear[2], 1.0],
                    diffuse_tex_name: diffuse.clone(),
                    diffuse_rgba: decode_tex(diffuse),
                    skeleton: None,
                    joints: Vec::new(),
                    weights: Vec::new(),
                    alpha: ExportAlpha::from_shader_mode(mp.alpha_mode),
                    dye: None,
                    surface: ExportSurface { ao: mp.mesh.ao.clone(), piece: mp.geom_key.level_piece, ..Default::default() },
                });
            }
        }
        out
    }

}
/// One kid's merged skeleton for export: every rigged part's bones by name (the body's
/// first), posed, in scene units.
pub(super) struct ExportRig {
    bones: Vec<ExportBone>,
    by_name: HashMap<String, usize>,
    root: usize,
    head: Option<usize>,
    chest: Option<usize>,
    cape: Option<usize>,
    hand: Option<usize>,
}

/// The planes (scene space) that cut `part` where another worn piece sits, e.g. hair under a
/// hat. Mirrors the clip uniforms of `render_scene`.
fn export_clip_planes(av: &AvatarSlotGpu, part: &GpuPart) -> Option<ExportClip> {
    let accept = part.clip_receiver.as_ref().filter(|r| r.clip_accept_types.contains(&9))?;
    let driver = av.parts.iter().find(|p| p.clip_driver.is_some())?;
    if accept.clip_exclude.contains(&driver.item_name) {
        return None;
    }
    let rig = av.ref_mesh.as_ref()?;
    let posed = av.parts.iter().find(|p| Arc::ptr_eq(&p.mesh, rig) && p.posed_world.len() == rig.bones.len())?;
    let u = compute_clip_uniforms(
        driver.clip_driver.as_ref()?,
        &rig.bones,
        &posed.posed_world,
        head_piece_fit(driver.slot, &av.combine),
    );
    let size = av.avatar_world.x_axis.truncate().length();
    let planes = [(u.origin_a, u.normal_a), (u.origin_b, u.normal_b), (u.origin_c, u.normal_c)]
        .into_iter()
        .filter(|(_, n)| n.iter().map(|c| c.abs()).sum::<f32>() > 1e-4)
        .map(|(o, n)| ExportClipPlane {
            origin: av.avatar_world.transform_point3(Vec3::from_slice(&o[..3])),
            normal: av.avatar_world.transform_vector3(Vec3::from_slice(&n[..3])).normalize_or_zero(),
            radius: o[3].max(0.0).sqrt() * size,
        })
        .collect();
    Some(ExportClip { planes, inv_falloff: u.params[0], ao: u.params[1].clamp(0.05, 1.0) })
}

pub(super) fn part_is_rigged(part: &GpuPart) -> bool {
    !part.is_back_prop && is_character_rig(&part.mesh) && part.has_vertex_weights
}

pub(super) fn export_rig_for_avatar(av: &AvatarSlotGpu) -> Option<ExportRig> {
    let mut order: Vec<&GpuPart> = av
        .parts
        .iter()
        .filter(|p| part_is_rigged(p) && p.posed_world.len() == p.mesh.bones.len())
        .collect();
    if order.is_empty() {
        return None;
    }
    // The body carries the full skeleton; other pieces only add the bones it lacks.
    order.sort_by_key(|p| if p.slot == OutfitSlot::Body { 0 } else { 1 });
    let mut names: Vec<String> = Vec::new();
    let mut worlds: Vec<Mat4> = Vec::new();
    let mut parent_names: Vec<Option<String>> = Vec::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for part in &order {
        for (bi, bone) in part.mesh.bones.iter().enumerate() {
            if by_name.contains_key(&bone.name) {
                continue;
            }
            by_name.insert(bone.name.clone(), names.len());
            names.push(bone.name.clone());
            worlds.push(part.world_model * part.posed_world[bi]);
            parent_names.push(bone.parent.map(|p| part.mesh.bones[p].name.clone()));
        }
    }
    // Order parents before children (depth-first from the roots).
    let parents: Vec<Option<usize>> = parent_names
        .iter()
        .map(|p| p.as_ref().and_then(|n| by_name.get(n).copied()))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); names.len()];
    let mut roots = Vec::new();
    for (i, p) in parents.iter().enumerate() {
        match p {
            Some(p) if *p != i => children[*p].push(i),
            _ => roots.push(i),
        }
    }
    let mut ordered = Vec::with_capacity(names.len());
    let mut stack: Vec<usize> = roots.iter().rev().copied().collect();
    while let Some(i) = stack.pop() {
        ordered.push(i);
        stack.extend(children[i].iter().rev().copied());
    }
    let mut new_index = vec![usize::MAX; names.len()];
    for (ni, &oi) in ordered.iter().enumerate() {
        new_index[oi] = ni;
    }
    let bones: Vec<ExportBone> = ordered
        .iter()
        .map(|&oi| ExportBone {
            name: names[oi].clone(),
            parent: parents[oi].map(|p| new_index[p] as i32).unwrap_or(-1),
            world_matrix: worlds[oi],
        })
        .collect();
    let by_name: HashMap<String, usize> =
        bones.iter().enumerate().map(|(i, b)| (b.name.clone(), i)).collect();
    let find = |names: &[&str]| names.iter().find_map(|n| by_name.get(*n).copied());
    let head = order
        .first()
        .and_then(|p| find_head_driver_idx(&p.mesh.bones).map(|i| p.mesh.bones[i].name.clone()))
        .and_then(|n| by_name.get(&n).copied());
    let chest = find(&["M_chest", "M_spine3"]);
    let cape = find(&["M_WingBRoot", "M_capBRoot"]).or(chest);
    let hand = find(&HELD_PROP_BONES);
    Some(ExportRig {
        root: 0,
        head,
        chest,
        cape,
        hand,
        bones,
        by_name,
    })
}

impl ExportRig {
    /// Joints and weights for one part's exported vertices. Rigged parts keep their own
    /// weights (bones mapped by name); worn pieces that follow one bone (hats, masks, neck
    /// pieces, back and held props) are bound wholly to it.
    pub(super) fn part_weights(&self, _part_idx: usize, part: &GpuPart, verts: usize) -> (Vec<[u16; 4]>, Vec<[f32; 4]>) {
        let root = self.root as u16;
        if part_is_rigged(part)
            && part.mesh.bone_indices.len() == verts
            && part.mesh.bone_weights.len() == verts
        {
            let map: Vec<u16> = part
                .mesh
                .bones
                .iter()
                .map(|b| self.by_name.get(&b.name).map(|&i| i as u16).unwrap_or(root))
                .collect();
            let mut joints = Vec::with_capacity(verts);
            let mut weights = Vec::with_capacity(verts);
            for (bi, bw) in part.mesh.bone_indices.iter().zip(&part.mesh.bone_weights) {
                let mut j = [root; 4];
                let mut w = [0.0f32; 4];
                for k in 0..4 {
                    if bw[k] <= 0.0 {
                        continue;
                    }
                    // 255 means "no bone": the vertex stays with the kid, i.e. the root.
                    j[k] = map.get(bi[k] as usize).copied().unwrap_or(root);
                    w[k] = bw[k];
                }
                let sum: f32 = w.iter().sum();
                if sum > 1e-6 {
                    for x in &mut w {
                        *x /= sum;
                    }
                } else {
                    j = [root; 4];
                    w = [1.0, 0.0, 0.0, 0.0];
                }
                joints.push(j);
                weights.push(w);
            }
            return (joints, weights);
        }
        let bone = match part.slot {
            OutfitSlot::Hair | OutfitSlot::Hat | OutfitSlot::Mask | OutfitSlot::Face | OutfitSlot::Horn => self.head,
            OutfitSlot::Neck => self.chest,
            OutfitSlot::Prop if part.showing_held => self.hand,
            OutfitSlot::Prop if part.is_back_prop => self.cape,
            _ => None,
        }
        .unwrap_or(self.root) as u16;
        (vec![[bone, bone, bone, bone]; verts], vec![[1.0, 0.0, 0.0, 0.0]; verts])
    }
}


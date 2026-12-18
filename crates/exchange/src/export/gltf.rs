//! glTF 2.0 in one binary file (.glb).

use super::dye::DYED_SUFFIX;
use super::material::{glow_color, scene_lights, style_surface};
use super::textures::{encode_rgb_png, encode_rgba_png};
use crate::scene::{ExportAlpha, ExportAnimation, ExportSceneData, ExportSkeleton};
use crate::space::{EXPORT_SCALE, skeleton_transforms};
use data::srgb::linear_to_srgb;
use anyhow::Result;
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub(super) fn write_glb(scene: &ExportSceneData, glb_path: &Path, embed_textures: bool) -> Result<()> {
    write_glb_opts(scene, glb_path, embed_textures, true)
}

/// `with_lights`: include the key/fill/rim lights (the Blender bundle makes its own).
pub(super) fn write_glb_opts(scene: &ExportSceneData, glb_path: &Path, embed_textures: bool, with_lights: bool) -> Result<()> {
    let mut bin: Vec<u8> = Vec::new();
    let pad4 = |buf: &mut Vec<u8>, byte: u8| {
        while !buf.len().is_multiple_of(4) {
            buf.push(byte);
        }
    };
    let push_slice = |buf: &mut Vec<u8>, bytes: &[u8]| -> (usize, usize) {
        pad4(buf, 0);
        let off = buf.len();
        buf.extend_from_slice(bytes);
        (off, bytes.len())
    };

    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut images: Vec<serde_json::Value> = Vec::new();
    let mut textures: Vec<serde_json::Value> = Vec::new();
    let mut materials: Vec<serde_json::Value> = Vec::new();
    let mut set_materials: HashMap<String, usize> = HashMap::new();
    let mut gltf_meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let mut skins: Vec<serde_json::Value> = Vec::new();
    let mut skin_of_skeleton: Vec<Option<usize>> = Vec::new();
    let mut animations: Vec<serde_json::Value> = Vec::new();
    let mut root_children: Vec<usize> = Vec::new();
    let mut uses_emissive_strength = false;

    let mut tex_idx_by_name: HashMap<String, usize> = HashMap::new();
    if embed_textures {
        for mesh in &scene.meshes {
            if mesh.diffuse_tex_name.is_empty() || tex_idx_by_name.contains_key(&mesh.diffuse_tex_name) {
                continue;
            }
            if let Some((w, h, rgba)) = mesh.diffuse_rgba.as_deref() {
                let png_bytes = encode_rgba_png(*w, *h, rgba)?;
                let (off, len) = push_slice(&mut bin, &png_bytes);
                let bv_idx = buffer_views.len();
                buffer_views.push(serde_json::json!({
                    "buffer": 0,
                    "byteOffset": off,
                    "byteLength": len
                }));
                let img_idx = images.len();
                images.push(serde_json::json!({
                    "bufferView": bv_idx,
                    "mimeType": "image/png",
                    "name": mesh.diffuse_tex_name
                }));
                let tex_idx = textures.len();
                let sampler = if mesh.diffuse_tex_name.ends_with(DYED_SUFFIX) { 1 } else { 0 };
                textures.push(serde_json::json!({ "sampler": sampler, "source": img_idx }));
                tex_idx_by_name.insert(mesh.diffuse_tex_name.clone(), tex_idx);
            }
        }
    }
    // Attribute maps as glTF reads them: roughness in green, metal in blue, and Sky's glow mask
    // in red, which glTF leaves free (the Blender script uses it). Where something glows there
    // is an emission picture too.
    let mut add_image = |name: String, w: u32, h: u32, rgba: &[u8]| -> Result<usize> {
        let (off, len) = push_slice(&mut bin, &encode_rgb_png(w, h, rgba)?);
        images.push(serde_json::json!({ "bufferView": buffer_views.len(), "mimeType": "image/png", "name": name }));
        buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": off, "byteLength": len }));
        textures.push(serde_json::json!({ "sampler": 0, "source": images.len() - 1 }));
        Ok(textures.len() - 1)
    };
    let mut attrib_idx: HashMap<String, (usize, Option<usize>)> = HashMap::new();
    if embed_textures {
        for mesh in &scene.meshes {
            let Some((name, img)) = &mesh.surface.attrib else {
                continue;
            };
            if attrib_idx.contains_key(name) || mesh.surface.uv2.len() != mesh.positions.len() {
                continue;
            }
            let (w, h, rgba) = img.as_ref();
            let packed: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[0].clamp(20, 245), p[1].min(224), 255]).collect();
            let glows = rgba.as_chunks::<4>().0.iter().any(|p| p[2] > 12);
            let map = add_image(format!("{name}_Surface"), *w, *h, &packed)?;
            let glow = if glows {
                let grey: Vec<u8> = rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| {
                        let v = (linear_to_srgb((p[2] as f32 / 255.0).powf(1.25)) * 255.0).round() as u8;
                        [v, v, v, 255]
                    })
                    .collect();
                Some(add_image(format!("{name}_Glow"), *w, *h, &grey)?)
            } else {
                None
            };
            attrib_idx.insert(name.clone(), (map, glow));
        }
    }

    // Armatures: one joint hierarchy and skin per kid. Skinned meshes are stored posed, so the
    // rest pose is the pose on screen and moving a bone deforms them.
    for (si, skel) in scene.skeletons.iter().enumerate() {
        if skel.bones.is_empty() {
            skin_of_skeleton.push(None);
            continue;
        }
        skin_of_skeleton.push(Some(skins.len()));
        let xf = skeleton_transforms(skel);
        let base = nodes.len();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); skel.bones.len()];
        let mut roots = Vec::new();
        for (i, b) in skel.bones.iter().enumerate() {
            if b.parent >= 0 && (b.parent as usize) < i {
                children[b.parent as usize].push(base + i);
            } else {
                roots.push(base + i);
            }
        }
        for (i, b) in skel.bones.iter().enumerate() {
            let (t, r, sc, _) = xf[i];
            let mut n = serde_json::json!({
                "name": b.name,
                "translation": t.to_array(),
                "rotation": [r.x, r.y, r.z, r.w],
                "scale": sc.to_array(),
            });
            if !children[i].is_empty() {
                n["children"] = serde_json::json!(children[i]);
            }
            nodes.push(n);
        }
        if let Some(a) = scene.animation.as_ref().filter(|a| a.skeleton == si && !a.frames.is_empty()) {
            let floats = |values: &[f32], kind: &str, n: usize, span: Option<[f32; 2]>| {
                let (off, len) = push_slice(&mut bin, bytemuck::cast_slice(values));
                let mut acc = serde_json::json!({ "bufferView": buffer_views.len(), "componentType": 5126, "count": n, "type": kind });
                if let Some([lo, hi]) = span {
                    acc["min"] = serde_json::json!([lo]);
                    acc["max"] = serde_json::json!([hi]);
                }
                accessors.push(acc);
                buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": off, "byteLength": len }));
                accessors.len() - 1
            };
            animations.push(movement(skel, a, &xf, base, floats));
        }
        let ibm: Vec<f32> = xf
            .iter()
            .flat_map(|x| x.3.inverse().to_cols_array())
            .collect();
        let (off, len) = push_slice(&mut bin, bytemuck::cast_slice(&ibm));
        let bv = buffer_views.len();
        buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": off, "byteLength": len }));
        let acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": bv,
            "componentType": 5126,
            "count": skel.bones.len(),
            "type": "MAT4"
        }));
        // An armature node that holds the joints.
        let arm_idx = nodes.len();
        nodes.push(serde_json::json!({ "name": skel.name, "children": roots }));
        root_children.push(arm_idx);
        skins.push(serde_json::json!({
            "name": skel.name,
            "joints": (base..base + skel.bones.len()).collect::<Vec<_>>(),
            "inverseBindMatrices": acc,
            "skeleton": arm_idx
        }));
    }

    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        let scaled_pos: &[[f32; 3]] = &mesh.positions;
        let mut min_p = [f32::INFINITY; 3];
        let mut max_p = [f32::NEG_INFINITY; 3];
        for p in scaled_pos {
            for k in 0..3 {
                min_p[k] = min_p[k].min(p[k]);
                max_p[k] = max_p[k].max(p[k]);
            }
        }

        let (p_off, p_len) = push_slice(&mut bin, bytemuck::cast_slice(scaled_pos));
        let p_bv = buffer_views.len();
        buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": p_off, "byteLength": p_len, "target": 34962 }));
        let p_acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": p_bv,
            "componentType": 5126,
            "count": mesh.positions.len(),
            "type": "VEC3",
            "min": min_p,
            "max": max_p
        }));

        let mut attrs = serde_json::Map::new();
        attrs.insert("POSITION".into(), serde_json::json!(p_acc));

        if mesh.normals.len() == mesh.positions.len() {
            let (n_off, n_len) = push_slice(&mut bin, bytemuck::cast_slice(&mesh.normals));
            let n_bv = buffer_views.len();
            buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": n_off, "byteLength": n_len, "target": 34962 }));
            let n_acc = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": n_bv,
                "componentType": 5126,
                "count": mesh.normals.len(),
                "type": "VEC3"
            }));
            attrs.insert("NORMAL".into(), serde_json::json!(n_acc));
        }

        if mesh.uvs.len() == mesh.positions.len() {
            let (u_off, u_len) = push_slice(&mut bin, bytemuck::cast_slice(&mesh.uvs));
            let u_bv = buffer_views.len();
            buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": u_off, "byteLength": u_len, "target": 34962 }));
            let u_acc = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": u_bv,
                "componentType": 5126,
                "count": mesh.uvs.len(),
                "type": "VEC2"
            }));
            attrs.insert("TEXCOORD_0".into(), serde_json::json!(u_acc));
        }
        // The attribute map's own UVs, and the occlusion as a named attribute.
        let attrib = mesh
            .surface
            .attrib
            .as_ref()
            .and_then(|(name, _)| attrib_idx.get(name))
            .filter(|_| attrs.contains_key("TEXCOORD_0") && mesh.surface.uv2.len() == mesh.positions.len());
        let mut extra: Vec<(&str, &str, &[u8], bool)> = vec![
            ("TEXCOORD_1", "VEC2", bytemuck::cast_slice(&mesh.surface.uv2), attrib.is_some()),
            ("_KID_AO", "SCALAR", bytemuck::cast_slice(&mesh.surface.ao), mesh.surface.ao.len() == mesh.positions.len()),
        ];
        // The realm's light is for the .blend's nodes only.
        let level = mesh.surface.level.as_ref().filter(|_| !with_lights);
        if let Some(l) = level.filter(|l| l.light.len() == mesh.positions.len()) {
            for (name, values) in
                [("_KID_LIGHT", &l.light), ("_KID_BOUNCE", &l.bounce), ("_KID_PAINT", &l.paint), ("_KID_MATTER", &l.matter), ("_KID_SUN", &l.sun)]
            {
                extra.push((name, "VEC3", bytemuck::cast_slice(values), true));
            }
        }
        for (name, kind, bytes, _) in extra.into_iter().filter(|e| e.3) {
            let (off, len) = push_slice(&mut bin, bytes);
            accessors.push(serde_json::json!({
                "bufferView": buffer_views.len(), "componentType": 5126, "count": mesh.positions.len(), "type": kind
            }));
            buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": off, "byteLength": len, "target": 34962 }));
            attrs.insert(name.into(), serde_json::json!(accessors.len() - 1));
        }

        let skin_idx = mesh
            .skeleton
            .and_then(|s| skin_of_skeleton.get(s).copied().flatten())
            .filter(|_| {
                mesh.joints.len() == mesh.positions.len() && mesh.weights.len() == mesh.positions.len()
            });
        if skin_idx.is_some() {
            let (j_off, j_len) = push_slice(&mut bin, bytemuck::cast_slice(&mesh.joints));
            let j_bv = buffer_views.len();
            buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": j_off, "byteLength": j_len, "target": 34962 }));
            let j_acc = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": j_bv,
                "componentType": 5123,
                "count": mesh.joints.len(),
                "type": "VEC4"
            }));
            attrs.insert("JOINTS_0".into(), serde_json::json!(j_acc));
            let (w_off, w_len) = push_slice(&mut bin, bytemuck::cast_slice(&mesh.weights));
            let w_bv = buffer_views.len();
            buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": w_off, "byteLength": w_len, "target": 34962 }));
            let w_acc = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": w_bv,
                "componentType": 5126,
                "count": mesh.weights.len(),
                "type": "VEC4"
            }));
            attrs.insert("WEIGHTS_0".into(), serde_json::json!(w_acc));
        }

        let (i_off, i_len) = push_slice(&mut bin, bytemuck::cast_slice(&mesh.indices));
        let i_bv = buffer_views.len();
        buffer_views.push(serde_json::json!({ "buffer": 0, "byteOffset": i_off, "byteLength": i_len, "target": 34963 }));
        let i_acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": i_bv,
            "componentType": 5125,
            "count": mesh.indices.len(),
            "type": "SCALAR"
        }));

        let (rough, metal) = style_surface(scene.render_style_id);
        let tint = mesh.base_color_rgba;
        let mut pbr = serde_json::Map::new();
        if let Some(&t_idx) = tex_idx_by_name.get(&mesh.diffuse_tex_name) {
            pbr.insert("baseColorTexture".into(), serde_json::json!({ "index": t_idx }));
        }
        pbr.insert("baseColorFactor".into(), serde_json::json!(tint));
        if let Some((map, _)) = attrib {
            // Sky's metal only tints highlights; a full metal would turn black without a sky to mirror.
            pbr.insert("metallicRoughnessTexture".into(), serde_json::json!({ "index": map, "texCoord": 1 }));
            pbr.insert("metallicFactor".into(), serde_json::json!(0.4));
            pbr.insert("roughnessFactor".into(), serde_json::json!(1.0));
        } else {
            pbr.insert("metallicFactor".into(), serde_json::json!(metal));
            pbr.insert("roughnessFactor".into(), serde_json::json!(rough));
        }
        let mut material = serde_json::json!({
            "name": format!("Mat_{idx}_{}", mesh.name),
            "pbrMetallicRoughness": pbr,
            "doubleSided": true,
            "extras": {
                "renderStyle": scene.render_style_name,
                "renderStyleId": scene.render_style_id,
                "skyGlow": if attrib.is_some() { mesh.surface.glow } else { 0.0 },
                "skyGlitter": mesh.surface.glitter,
                "skyWorn": mesh.surface.worn,
                "skyStroke": mesh.surface.stroke * EXPORT_SCALE,
                "skyKeepGlow": mesh.surface.keep_glow,
                "skySurface": attrib.is_some(),
                "skyAlpha": match mesh.alpha {
                    ExportAlpha::Opaque => "OPAQUE",
                    ExportAlpha::Mask(_) => "MASK",
                    ExportAlpha::Blend => "BLEND",
                }
            }
        });
        if let Some(l) = level {
            material["extras"]["skyLevel"] = serde_json::json!(l.kind);
            material["extras"]["skyGround"] = serde_json::json!(l.textures.join(","));
            material["extras"]["skyGroundScale"] = serde_json::json!(l.uv_scale);
        }
        if let Some((color, strength)) = attrib.filter(|a| a.1.is_some()).and_then(|_| glow_color(mesh)) {
            material["emissiveTexture"] = serde_json::json!({ "index": attrib.and_then(|a| a.1), "texCoord": 1 });
            material["emissiveFactor"] = serde_json::json!(color);
            material["extensions"] = serde_json::json!({ "KHR_materials_emissive_strength": { "emissiveStrength": strength } });
            uses_emissive_strength = true;
        }
        match mesh.alpha {
            ExportAlpha::Opaque => {}
            ExportAlpha::Mask(cutoff) => {
                material["alphaMode"] = serde_json::json!("MASK");
                material["alphaCutoff"] = serde_json::json!(cutoff);
            }
            ExportAlpha::Blend => material["alphaMode"] = serde_json::json!("BLEND"),
        }
        // A realm has hundreds of pieces and few materials: pieces that look alike share one, as
        // Blender builds its shaders anew for every material. Each worn part keeps its own.
        let mat_idx = if mesh.name.starts_with("Scene_") {
            let what = if mesh.diffuse_tex_name.is_empty() { level.map_or("Plain", |l| l.kind) } else { &mesh.diffuse_tex_name };
            material["name"] = serde_json::json!(format!("Scene_{what}"));
            let key = format!("{material}{}{}", attrs.contains_key("_KID_AO"), attrs.contains_key("TEXCOORD_0"));
            *set_materials.entry(key).or_insert(materials.len())
        } else {
            materials.len()
        };
        if mat_idx == materials.len() {
            materials.push(material);
        }

        let mesh_idx = gltf_meshes.len();
        gltf_meshes.push(serde_json::json!({
            "name": mesh.name,
            "primitives": [{
                "attributes": attrs,
                "indices": i_acc,
                "material": mat_idx
            }]
        }));

        let node_idx = nodes.len();
        let mut node = serde_json::json!({
            "name": mesh.name,
            "mesh": mesh_idx
        });
        if let Some(s) = skin_idx {
            node["skin"] = serde_json::json!(s);
        }
        nodes.push(node);
        root_children.push(node_idx);
    }

    // Perspective camera matching the app's OrbitCamera (glTF cameras look down -Z).
    let cam_eye = Vec3::from(scene.camera_eye);
    let cam_tgt = Vec3::from(scene.camera_target);
    let look_inv = Mat4::look_at_rh(cam_eye, cam_tgt, Vec3::Y).inverse();
    let cam_rot = Quat::from_mat4(&look_inv).normalize();
    let cam_node_idx = nodes.len();
    nodes.push(serde_json::json!({
        "name": "ToyboxCamera",
        "camera": 0,
        "translation": cam_eye.to_array(),
        "rotation": [cam_rot.x, cam_rot.y, cam_rot.z, cam_rot.w]
    }));
    root_children.push(cam_node_idx);

    let mut lights_json: Vec<serde_json::Value> = Vec::new();
    if with_lights {
        for (name, dir, color, intensity) in scene_lights(scene) {
            let node = nodes.len();
            nodes.push(serde_json::json!({
                "name": name,
                "rotation": light_rotation(dir),
                "extensions": { "KHR_lights_punctual": { "light": lights_json.len() } }
            }));
            root_children.push(node);
            lights_json.push(serde_json::json!({
                "name": name,
                "type": "directional",
                "color": color,
                "intensity": intensity * GLTF_LUX_PER_SUN_STRENGTH
            }));
        }
    }

    pad4(&mut bin, 0);
    let mut root = serde_json::json!({
        "asset": { "version": "2.0", "generator": "Sky Toybox" },
        "scene": 0,
        "scenes": [{ "name": "SkyKidScene", "nodes": root_children }],
        "nodes": nodes,
        "meshes": gltf_meshes,
        "materials": materials,
        "cameras": [{
            "name": "ToyboxCamera",
            "type": "perspective",
            "perspective": {
                "yfov": scene.fov_deg.clamp(15.0, 120.0).to_radians(),
                "znear": 0.05,
                "zfar": 500.0
            }
        }],
        "bufferViews": buffer_views,
        "accessors": accessors,
        "buffers": [{ "byteLength": bin.len() }],
    });
    let used: Vec<&str> = [
        (!lights_json.is_empty(), "KHR_lights_punctual"),
        (uses_emissive_strength, "KHR_materials_emissive_strength"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    if !used.is_empty() {
        root["extensionsUsed"] = serde_json::json!(used);
    }
    if !lights_json.is_empty() {
        root["extensions"] = serde_json::json!({ "KHR_lights_punctual": { "lights": lights_json } });
    }
    if !animations.is_empty() {
        root["animations"] = serde_json::json!(animations);
    }
    if !skins.is_empty() {
        root["skins"] = serde_json::json!(skins);
    }
    root["scenes"][0]["extras"] = serde_json::json!({
        "renderStyle": scene.render_style_name,
        "renderStyleId": scene.render_style_id,
        "skyTop": scene.sky_top,
        "skyHorizon": scene.sky_horizon,
        "ground": scene.ground_color
    });
    if !textures.is_empty() {
        root["samplers"] = serde_json::json!([{
            "magFilter": 9729,
            "minFilter": 9987,
            "wrapS": 10497,
            "wrapT": 10497
        }, {
            // Dye cells: no mip maps, they would mix neighbouring cells.
            "magFilter": 9729,
            "minFilter": 9729,
            "wrapS": 33071,
            "wrapT": 33071
        }]);
        root["textures"] = serde_json::json!(textures);
        root["images"] = serde_json::json!(images);
    }

    let mut json_bytes = serde_json::to_vec(&root)?;
    pad4(&mut json_bytes, b' ');
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();

    let mut out = BufWriter::new(File::create(glb_path)?);
    out.write_all(&0x4654_6C67u32.to_le_bytes())?; // "glTF"
    out.write_all(&2u32.to_le_bytes())?;
    out.write_all(&(total_len as u32).to_le_bytes())?;
    out.write_all(&(json_bytes.len() as u32).to_le_bytes())?;
    out.write_all(&0x4E4F_534Au32.to_le_bytes())?; // "JSON"
    out.write_all(&json_bytes)?;
    out.write_all(&(bin.len() as u32).to_le_bytes())?;
    out.write_all(&0x004E_4942u32.to_le_bytes())?; // "BIN\0"
    out.write_all(&bin)?;
    out.flush()?;
    Ok(())
}

/// The animation of one skeleton whose joints are the nodes from `base` on. `floats` stores
/// numbers and returns their accessor. Joints that stay as they rest get no channel.
fn movement(
    skel: &ExportSkeleton,
    a: &ExportAnimation,
    rest: &[(Vec3, Quat, Vec3, Mat4)],
    base: usize,
    mut floats: impl FnMut(&[f32], &str, usize, Option<[f32; 2]>) -> usize,
) -> serde_json::Value {
    let n = a.frames.len();
    let times: Vec<f32> = (0..n).map(|f| f as f32 / a.rate).collect();
    let time = floats(&times, "SCALAR", n, Some([0.0, times[n - 1]]));
    let mut posed = skel.clone();
    let mut moves: Vec<(Vec<Vec3>, Vec<Quat>)> = vec![(Vec::with_capacity(n), Vec::with_capacity(n)); skel.bones.len()];
    for frame in &a.frames {
        for (b, w) in posed.bones.iter_mut().zip(frame) {
            b.world_matrix = *w;
        }
        for (m, (t, r, ..)) in moves.iter_mut().zip(skeleton_transforms(&posed)) {
            // The short way round from the frame before.
            let r = if m.1.last().is_some_and(|q| q.dot(r) < 0.0) { -r } else { r };
            m.0.push(t);
            m.1.push(r);
        }
    }
    let (mut channels, mut samplers) = (Vec::new(), Vec::new());
    for (i, ((t, r), (t0, r0, ..))) in moves.iter().zip(rest).enumerate() {
        let mut add = |path: &str, acc: usize| {
            channels.push(serde_json::json!({ "sampler": samplers.len(), "target": { "node": base + i, "path": path } }));
            samplers.push(serde_json::json!({ "input": time, "output": acc, "interpolation": "LINEAR" }));
        };
        if t.iter().any(|t| t.distance(*t0) > 1e-5) {
            let v: Vec<f32> = t.iter().flat_map(|t| t.to_array()).collect();
            add("translation", floats(&v, "VEC3", n, None));
        }
        if r.iter().any(|r| r.dot(*r0).abs() < 1.0 - 1e-7) {
            let v: Vec<f32> = r.iter().flat_map(|r| r.to_array()).collect();
            add("rotation", floats(&v, "VEC4", n, None));
        }
    }
    serde_json::json!({ "name": a.name, "channels": channels, "samplers": samplers })
}

/// glTF directional lights shine along the node's -Z, so +Z points toward the source.
pub(super) fn light_rotation(toward_source: Vec3) -> [f32; 4] {
    let to = toward_source.normalize_or_zero();
    if to.length_squared() < 1e-8 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let q = Quat::from_rotation_arc(Vec3::Z, to);
    [q.x, q.y, q.z, q.w]
}

/// Blender's sun strength as glTF lux (what Blender's glTF exporter and importer use).
pub(super) const GLTF_LUX_PER_SUN_STRENGTH: f32 = 683.0;

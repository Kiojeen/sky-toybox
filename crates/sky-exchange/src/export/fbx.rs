//! Binary FBX 7.4.

use super::fbx_node::{FbxNode, fbx_model, mat_f64};
use super::material::scene_lights;
use super::textures::tex_key;
use crate::scene::ExportSceneData;
use crate::space::skeleton_transforms;
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub(super) fn write_fbx_binary(
    scene: &ExportSceneData,
    fbx_path: &Path,
    tex_map: &HashMap<String, String>,
) -> Result<()> {
    let header = FbxNode::new("FBXHeaderExtension")
        .child(FbxNode::new("FBXHeaderVersion").p_i32(1003))
        .child(FbxNode::new("FBXVersion").p_i32(7400))
        .child(FbxNode::new("EncryptionType").p_i32(0))
        .child(
            FbxNode::new("CreationTimeStamp")
                .child(FbxNode::new("Version").p_i32(1000))
                .child(FbxNode::new("Year").p_i32(2026))
                .child(FbxNode::new("Month").p_i32(11))
                .child(FbxNode::new("Day").p_i32(11))
                .child(FbxNode::new("Hour").p_i32(12))
                .child(FbxNode::new("Minute").p_i32(0))
                .child(FbxNode::new("Second").p_i32(0))
                .child(FbxNode::new("Millisecond").p_i32(0)),
        )
        .child(FbxNode::new("Creator").p_str("Sky Toybox"))
        .child(
            FbxNode::new("SceneInfo")
                .p_str("GlobalInfo::SceneInfo")
                .p_str("UserData")
                .child(FbxNode::new("Type").p_str("UserData"))
                .child(FbxNode::new("Version").p_i32(100))
                .child(
                    FbxNode::new("MetaData")
                        .child(FbxNode::new("Version").p_i32(100))
                        .child(FbxNode::new("Title").p_str("Sky Toybox Scene"))
                        .child(FbxNode::new("Subject").p_str("Sky Avatar Export"))
                        .child(FbxNode::new("Author").p_str("Sky Toybox"))
                        .child(FbxNode::new("Keywords").p_str(""))
                        .child(FbxNode::new("Revision").p_str("1.0"))
                        .child(FbxNode::new("Comment").p_str("")),
                ),
        );

    let file_id = FbxNode::new("FileId").p_raw(vec![
        0x28, 0xb3, 0x2a, 0xeb, 0xb6, 0x24, 0xcc, 0xc2, 0xbf, 0xc8, 0xb0, 0x2a, 0xa9, 0x2b, 0xfc,
        0xf1,
    ]);
    let creation_time = FbxNode::new("CreationTime").p_str("2026-11-11 12:00:00:000");
    let creator_node = FbxNode::new("Creator").p_str("Sky Toybox");

    let global_settings = FbxNode::new("GlobalSettings")
        .child(FbxNode::new("Version").p_i32(1000))
        .child(
            FbxNode::new("Properties70")
                .child(FbxNode::new("P").p_str("UpAxis").p_str("int").p_str("Integer").p_str("").p_i32(1))
                .child(FbxNode::new("P").p_str("UpAxisSign").p_str("int").p_str("Integer").p_str("").p_i32(1))
                .child(FbxNode::new("P").p_str("FrontAxis").p_str("int").p_str("Integer").p_str("").p_i32(2))
                .child(FbxNode::new("P").p_str("FrontAxisSign").p_str("int").p_str("Integer").p_str("").p_i32(1))
                .child(FbxNode::new("P").p_str("CoordAxis").p_str("int").p_str("Integer").p_str("").p_i32(0))
                .child(FbxNode::new("P").p_str("CoordAxisSign").p_str("int").p_str("Integer").p_str("").p_i32(1))
                .child(FbxNode::new("P").p_str("OriginalUpAxis").p_str("int").p_str("Integer").p_str("").p_i32(1))
                .child(FbxNode::new("P").p_str("OriginalUpAxisSign").p_str("int").p_str("Integer").p_str("").p_i32(1))
                .child(FbxNode::new("P").p_str("UnitScaleFactor").p_str("double").p_str("Number").p_str("").p_f64(100.0))
                .child(FbxNode::new("P").p_str("OriginalUnitScaleFactor").p_str("double").p_str("Number").p_str("").p_f64(100.0)),
        );

    let documents = FbxNode::new("Documents")
        .child(FbxNode::new("Count").p_i32(1))
        .child(
            FbxNode::new("Document")
                .p_i64(999_001)
                .p_str("Scene")
                .p_str("Scene")
                .child(
                    FbxNode::new("Properties70")
                        .child(FbxNode::new("P").p_str("SourceObject").p_str("object").p_str("").p_str(""))
                        .child(FbxNode::new("P").p_str("ActiveAnimStackName").p_str("KString").p_str("").p_str("").p_str("")),
                )
                .child(FbxNode::new("RootNode").p_i64(0)),
        );
    let references = FbxNode::new("References");

    let mut objects = FbxNode::new("Objects");
    let mut connections = FbxNode::new("Connections");
    let mut next_id = 1_000_000i64;
    let mut alloc_id = || {
        next_id += 1;
        next_id
    };

    let mut cnt_geometry = 0i32;
    let mut cnt_model = 0i32;
    let mut cnt_material = 0i32;
    let mut cnt_texture = 0i32;
    let mut cnt_video = 0i32;
    let mut cnt_node_attr = 0i32;

    let mut tex_fbx_ids: HashMap<String, i64> = HashMap::new();
    let mut tex_entries: Vec<(&String, &String)> = tex_map.iter().collect();
    tex_entries.sort();
    for (tex_key, rel_path) in tex_entries {
        let tex_name = Path::new(rel_path.as_str())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(tex_key.as_str());
        let vid = alloc_id();
        let tid = alloc_id();
        cnt_video += 1;
        cnt_texture += 1;
        objects = objects
            .child(
                FbxNode::new("Video")
                    .p_i64(vid)
                    .p_str(&format!("{tex_name}\x00\x01Video"))
                    .p_str("Clip")
                    .child(FbxNode::new("Type").p_str("Clip"))
                    .child(FbxNode::new("UseMipMap").p_i32(0))
                    .child(FbxNode::new("Filename").p_str(rel_path))
                    .child(FbxNode::new("RelativeFilename").p_str(rel_path)),
            )
            .child(
                FbxNode::new("Texture")
                    .p_i64(tid)
                    .p_str(&format!("{tex_name}\x00\x01Texture"))
                    .p_str("")
                    .child(FbxNode::new("Type").p_str("TextureVideoClip"))
                    .child(FbxNode::new("Version").p_i32(202))
                    .child(FbxNode::new("TextureName").p_str(&format!("{tex_name}\x00\x01Texture")))
                    .child(FbxNode::new("Media").p_str(&format!("{tex_name}\x00\x01Video")))
                    .child(FbxNode::new("FileName").p_str(rel_path))
                    .child(FbxNode::new("RelativeFilename").p_str(rel_path))
                    .child(FbxNode::new("ModelUVTranslation").p_f64(0.0).p_f64(0.0))
                    .child(FbxNode::new("ModelUVScaling").p_f64(1.0).p_f64(1.0))
                    .child(FbxNode::new("Texture_Alpha_Source").p_str("None")),
            );
        connections = connections.child(FbxNode::new("C").p_str("OO").p_i64(vid).p_i64(tid));
        tex_fbx_ids.insert(tex_key.clone(), tid);
    }

    // Armatures: a Null per kid holding its LimbNode hierarchy.
    let mut cnt_deformer = 0i32;
    let mut skel_bone_ids: Vec<Vec<i64>> = Vec::new();
    let mut skel_globals: Vec<Vec<Mat4>> = Vec::new();
    let mut pose_nodes: Vec<(i64, Mat4)> = Vec::new();
    for skel in &scene.skeletons {
        let xf = skeleton_transforms(skel);
        let arm_attr = alloc_id();
        let arm_model = alloc_id();
        cnt_node_attr += 1;
        cnt_model += 1;
        objects = objects
            .child(
                FbxNode::new("NodeAttribute")
                    .p_i64(arm_attr)
                    .p_str(&format!("{}\x00\x01NodeAttribute", skel.name))
                    .p_str("Null")
                    .child(FbxNode::new("TypeFlags").p_str("Null")),
            )
            .child(fbx_model(arm_model, &skel.name, "Null", Vec3::ZERO, Quat::IDENTITY, Vec3::ONE));
        connections = connections
            .child(FbxNode::new("C").p_str("OO").p_i64(arm_attr).p_i64(arm_model))
            .child(FbxNode::new("C").p_str("OO").p_i64(arm_model).p_i64(0));
        pose_nodes.push((arm_model, Mat4::IDENTITY));
        let mut ids = Vec::with_capacity(skel.bones.len());
        for (b, (t, r, sc, global)) in skel.bones.iter().zip(&xf) {
            let attr = alloc_id();
            let model = alloc_id();
            cnt_node_attr += 1;
            cnt_model += 1;
            ids.push(model);
            objects = objects
                .child(
                    FbxNode::new("NodeAttribute")
                        .p_i64(attr)
                        .p_str(&format!("{}\x00\x01NodeAttribute", b.name))
                        .p_str("LimbNode")
                        .child(FbxNode::new("TypeFlags").p_str("Skeleton")),
                )
                .child(fbx_model(model, &b.name, "LimbNode", *t, *r, *sc));
            connections = connections.child(FbxNode::new("C").p_str("OO").p_i64(attr).p_i64(model));
            pose_nodes.push((model, *global));
        }
        for (bi, b) in skel.bones.iter().enumerate() {
            let parent = if b.parent >= 0 && (b.parent as usize) < bi {
                ids[b.parent as usize]
            } else {
                arm_model
            };
            connections = connections.child(FbxNode::new("C").p_str("OO").p_i64(ids[bi]).p_i64(parent));
        }
        skel_bone_ids.push(ids);
        skel_globals.push(xf.iter().map(|x| x.3).collect());
    }

    for mesh in &scene.meshes {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        let geom_id = alloc_id();
        let model_id = alloc_id();
        let mat_id = alloc_id();
        cnt_geometry += 1;
        cnt_model += 1;
        cnt_material += 1;

        let mut verts = Vec::with_capacity(mesh.positions.len() * 3);
        for p in &mesh.positions {
            verts.extend(p.map(|v| v as f64));
        }
        let mut poly_idx = Vec::with_capacity(mesh.indices.len());
        for tri in mesh.indices.as_chunks::<3>().0 {
            poly_idx.push(tri[0] as i32);
            poly_idx.push(tri[1] as i32);
            poly_idx.push(!(tri[2] as i32));
        }

        let mut geom = FbxNode::new("Geometry")
            .p_i64(geom_id)
            .p_str(&format!("{}\x00\x01Geometry", mesh.name))
            .p_str("Mesh")
            .child(FbxNode::new("Vertices").p_arr_f64(verts))
            .child(FbxNode::new("PolygonVertexIndex").p_arr_i32(poly_idx))
            .child(FbxNode::new("GeometryVersion").p_i32(124));

        if mesh.normals.len() == mesh.positions.len() {
            let mut n_arr = Vec::with_capacity(mesh.normals.len() * 3);
            for n in &mesh.normals {
                n_arr.push(n[0] as f64);
                n_arr.push(n[1] as f64);
                n_arr.push(n[2] as f64);
            }
            geom = geom.child(
                FbxNode::new("LayerElementNormal")
                    .p_i32(0)
                    .child(FbxNode::new("Version").p_i32(101))
                    .child(FbxNode::new("Name").p_str(""))
                    .child(FbxNode::new("MappingInformationType").p_str("ByVertice"))
                    .child(FbxNode::new("ReferenceInformationType").p_str("Direct"))
                    .child(FbxNode::new("Normals").p_arr_f64(n_arr)),
            );
        }
        if mesh.uvs.len() == mesh.positions.len() {
            let mut uv_arr = Vec::with_capacity(mesh.uvs.len() * 2);
            for uv in &mesh.uvs {
                uv_arr.push(uv[0] as f64);
                uv_arr.push((1.0 - uv[1]) as f64);
            }
            geom = geom.child(
                FbxNode::new("LayerElementUV")
                    .p_i32(0)
                    .child(FbxNode::new("Version").p_i32(101))
                    .child(FbxNode::new("Name").p_str("UVMap"))
                    .child(FbxNode::new("MappingInformationType").p_str("ByVertice"))
                    .child(FbxNode::new("ReferenceInformationType").p_str("Direct"))
                    .child(FbxNode::new("UV").p_arr_f64(uv_arr)),
            );
        }
        geom = geom.child(
            FbxNode::new("LayerElementMaterial")
                .p_i32(0)
                .child(FbxNode::new("Version").p_i32(101))
                .child(FbxNode::new("Name").p_str(""))
                .child(FbxNode::new("MappingInformationType").p_str("AllSame"))
                .child(FbxNode::new("ReferenceInformationType").p_str("IndexToDirect"))
                .child(FbxNode::new("Materials").p_arr_i32(vec![0])),
        );

        let mut layer = FbxNode::new("Layer").p_i32(0).child(FbxNode::new("Version").p_i32(100));
        if mesh.normals.len() == mesh.positions.len() {
            layer = layer.child(
                FbxNode::new("LayerElement")
                    .child(FbxNode::new("Type").p_str("LayerElementNormal"))
                    .child(FbxNode::new("TypedIndex").p_i32(0)),
            );
        }
        if mesh.uvs.len() == mesh.positions.len() {
            layer = layer.child(
                FbxNode::new("LayerElement")
                    .child(FbxNode::new("Type").p_str("LayerElementUV"))
                    .child(FbxNode::new("TypedIndex").p_i32(0)),
            );
        }
        layer = layer.child(
            FbxNode::new("LayerElement")
                .child(FbxNode::new("Type").p_str("LayerElementMaterial"))
                .child(FbxNode::new("TypedIndex").p_i32(0)),
        );
        geom = geom.child(layer);

        let model = FbxNode::new("Model")
            .p_i64(model_id)
            .p_str(&format!("{}\x00\x01Model", mesh.name))
            .p_str("Mesh")
            .child(FbxNode::new("Version").p_i32(232))
            .child(
                FbxNode::new("Properties70")
                    .child(
                        FbxNode::new("P")
                            .p_str("Lcl Translation")
                            .p_str("Lcl Translation")
                            .p_str("")
                            .p_str("A")
                            .p_f64(0.0)
                            .p_f64(0.0)
                            .p_f64(0.0),
                    )
                    .child(
                        FbxNode::new("P")
                            .p_str("Lcl Rotation")
                            .p_str("Lcl Rotation")
                            .p_str("")
                            .p_str("A")
                            .p_f64(0.0)
                            .p_f64(0.0)
                            .p_f64(0.0),
                    )
                    .child(
                        FbxNode::new("P")
                            .p_str("Lcl Scaling")
                            .p_str("Lcl Scaling")
                            .p_str("")
                            .p_str("A")
                            .p_f64(1.0)
                            .p_f64(1.0)
                            .p_f64(1.0),
                    )
                    .child(
                        FbxNode::new("P")
                            .p_str("DefaultAttributeIndex")
                            .p_str("int")
                            .p_str("Integer")
                            .p_str("")
                            .p_i32(0),
                    ),
            )
            .child(FbxNode::new("Shading").p_i32(1))
            .child(FbxNode::new("Culling").p_str("CullingOff"));

        let mat = FbxNode::new("Material")
            .p_i64(mat_id)
            .p_str(&format!("Mat_{}\x00\x01Material", mesh.name))
            .p_str("")
            .child(FbxNode::new("Version").p_i32(102))
            .child(FbxNode::new("ShadingModel").p_str("phong"))
            .child(
                FbxNode::new("Properties70").child(
                    FbxNode::new("P")
                        .p_str("DiffuseColor")
                        .p_str("Color")
                        .p_str("")
                        .p_str("A")
                        .p_f64(mesh.base_color_rgba[0] as f64)
                        .p_f64(mesh.base_color_rgba[1] as f64)
                        .p_f64(mesh.base_color_rgba[2] as f64),
                ),
            );

        objects = objects.child(geom).child(model).child(mat);
        connections = connections
            .child(FbxNode::new("C").p_str("OO").p_i64(model_id).p_i64(0))
            .child(FbxNode::new("C").p_str("OO").p_i64(geom_id).p_i64(model_id))
            .child(FbxNode::new("C").p_str("OO").p_i64(mat_id).p_i64(model_id));
        if let Some(&tid) = tex_fbx_ids.get(&tex_key(mesh)) {
            connections = connections.child(
                FbxNode::new("C")
                    .p_str("OP")
                    .p_i64(tid)
                    .p_i64(mat_id)
                    .p_str("DiffuseColor"),
            );
        }

        // Skin deformer: one cluster per bone that has weight on this mesh.
        if let Some(si) = mesh.skeleton
            && let (Some(bone_ids), Some(globals)) = (skel_bone_ids.get(si), skel_globals.get(si))
            && mesh.joints.len() == mesh.positions.len()
            && mesh.weights.len() == mesh.positions.len()
        {
            let mut per_bone: Vec<(Vec<i32>, Vec<f64>)> = vec![(Vec::new(), Vec::new()); bone_ids.len()];
            for (vi, (j, w)) in mesh.joints.iter().zip(&mesh.weights).enumerate() {
                for k in 0..4 {
                    let b = j[k] as usize;
                    if w[k] > 1e-5 && b < per_bone.len() {
                        per_bone[b].0.push(vi as i32);
                        per_bone[b].1.push(w[k] as f64);
                    }
                }
            }
            let skin_id = alloc_id();
            cnt_deformer += 1;
            objects = objects.child(
                FbxNode::new("Deformer")
                    .p_i64(skin_id)
                    .p_str(&format!("{}\x00\x01Deformer", mesh.name))
                    .p_str("Skin")
                    .child(FbxNode::new("Version").p_i32(101))
                    .child(FbxNode::new("Link_DeformAcuracy").p_f64(50.0)),
            );
            connections = connections.child(FbxNode::new("C").p_str("OO").p_i64(skin_id).p_i64(geom_id));
            for (bi, (idx, wts)) in per_bone.into_iter().enumerate() {
                if idx.is_empty() {
                    continue;
                }
                let cluster_id = alloc_id();
                cnt_deformer += 1;
                let link = globals[bi];
                objects = objects.child(
                    FbxNode::new("Deformer")
                        .p_i64(cluster_id)
                        .p_str(&format!("{}_{bi}\x00\x01SubDeformer", mesh.name))
                        .p_str("Cluster")
                        .child(FbxNode::new("Version").p_i32(100))
                        .child(FbxNode::new("UserData").p_str("").p_str(""))
                        .child(FbxNode::new("Indexes").p_arr_i32(idx))
                        .child(FbxNode::new("Weights").p_arr_f64(wts))
                        .child(FbxNode::new("Transform").p_arr_f64(mat_f64(link.inverse())))
                        .child(FbxNode::new("TransformLink").p_arr_f64(mat_f64(link))),
                );
                connections = connections
                    .child(FbxNode::new("C").p_str("OO").p_i64(cluster_id).p_i64(skin_id))
                    .child(FbxNode::new("C").p_str("OO").p_i64(bone_ids[bi]).p_i64(cluster_id));
            }
            pose_nodes.push((model_id, Mat4::IDENTITY));
        }
    }

    // Camera. FBX cameras look down their local +X with +Y up.
    {
        let cam_attr_id = alloc_id();
        let cam_mod_id = alloc_id();
        cnt_node_attr += 1;
        cnt_model += 1;
        let ce = Vec3::from(scene.camera_eye);
        let ct = Vec3::from(scene.camera_target);
        let fwd = (ct - ce).normalize_or(Vec3::Z);
        let right = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(fwd);
        let cam_rot = Quat::from_mat3(&glam::Mat3::from_cols(fwd, up, fwd.cross(up))).normalize();
        let fov_v = scene.fov_deg.clamp(15.0, 120.0) as f64;
        // Film is 16:9 at 36 mm wide; the focal length gives the vertical field of view.
        let film_h_in = 36.0 * 9.0 / 16.0 / 25.4;
        let focal_mm = (film_h_in * 25.4 / 2.0) / (fov_v.to_radians() / 2.0).tan();
        let p_num = |name: &str, v: f64| FbxNode::new("P").p_str(name).p_str("double").p_str("Number").p_str("").p_f64(v);
        objects = objects
            .child(
                FbxNode::new("NodeAttribute")
                    .p_i64(cam_attr_id)
                    .p_str("SkyStudioCamera\x00\x01NodeAttribute")
                    .p_str("Camera")
                    .child(
                        FbxNode::new("Properties70")
                            .child(FbxNode::new("P").p_str("Position").p_str("Vector").p_str("").p_str("A")
                                .p_f64(ce.x as f64).p_f64(ce.y as f64).p_f64(ce.z as f64))
                            .child(FbxNode::new("P").p_str("InterestPosition").p_str("Vector").p_str("").p_str("A")
                                .p_f64(ct.x as f64).p_f64(ct.y as f64).p_f64(ct.z as f64))
                            .child(p_num("FilmWidth", film_h_in * 16.0 / 9.0))
                            .child(p_num("FilmHeight", film_h_in))
                            .child(p_num("FilmAspectRatio", 16.0 / 9.0))
                            // 2 = fit to the film height, so the vertical field of view holds.
                            .child(FbxNode::new("P").p_str("ApertureMode").p_str("enum").p_str("").p_str("").p_i32(2))
                            .child(FbxNode::new("P").p_str("GateFit").p_str("enum").p_str("").p_str("").p_i32(2))
                            .child(FbxNode::new("P").p_str("FieldOfView").p_str("FieldOfView").p_str("").p_str("A").p_f64(fov_v))
                            .child(FbxNode::new("P").p_str("FocalLength").p_str("Number").p_str("").p_str("A").p_f64(focal_mm))
                            .child(p_num("NearPlane", 0.05))
                            .child(p_num("FarPlane", 500.0)),
                    ),
            )
            .child(fbx_model(cam_mod_id, "SkyStudioCamera", "Camera", ce, cam_rot, Vec3::ONE));
        connections = connections
            .child(FbxNode::new("C").p_str("OO").p_i64(cam_mod_id).p_i64(0))
            .child(FbxNode::new("C").p_str("OO").p_i64(cam_attr_id).p_i64(cam_mod_id));
    }

    // Directional lights. FBX lights shine down their local -Y.
    for (name, dir, color, strength) in scene_lights(scene) {
        let light_attr_id = alloc_id();
        let light_mod_id = alloc_id();
        cnt_node_attr += 1;
        cnt_model += 1;
        let rot = Quat::from_rotation_arc(Vec3::Y, dir.normalize_or(Vec3::Y));
        let pos = dir.normalize_or(Vec3::Y) * 5.0;
        objects = objects
            .child(
                FbxNode::new("NodeAttribute")
                    .p_i64(light_attr_id)
                    .p_str(&format!("{name}\x00\x01NodeAttribute"))
                    .p_str("Light")
                    .child(
                        FbxNode::new("Properties70")
                            .child(FbxNode::new("P").p_str("Color").p_str("Color").p_str("").p_str("A")
                                .p_f64(color[0] as f64).p_f64(color[1] as f64).p_f64(color[2] as f64))
                            .child(FbxNode::new("P").p_str("Intensity").p_str("Number").p_str("").p_str("A")
                                .p_f64(strength as f64 * 100.0))
                            .child(FbxNode::new("P").p_str("LightType").p_str("enum").p_str("").p_str("").p_i32(1)),
                    ),
            )
            .child(fbx_model(light_mod_id, name, "Light", pos, rot, Vec3::ONE));
        connections = connections
            .child(FbxNode::new("C").p_str("OO").p_i64(light_mod_id).p_i64(0))
            .child(FbxNode::new("C").p_str("OO").p_i64(light_attr_id).p_i64(light_mod_id));
    }

    // Bind pose for the skinned meshes and their bones.
    let mut cnt_pose = 0i32;
    if !scene.skeletons.is_empty() && !pose_nodes.is_empty() {
        cnt_pose = 1;
        let pose_id = alloc_id();
        let mut pose = FbxNode::new("Pose")
            .p_i64(pose_id)
            .p_str("BindPose\x00\x01Pose")
            .p_str("BindPose")
            .child(FbxNode::new("Type").p_str("BindPose"))
            .child(FbxNode::new("Version").p_i32(100))
            .child(FbxNode::new("NbPoseNodes").p_i32(pose_nodes.len() as i32));
        for (id, m) in &pose_nodes {
            pose = pose.child(
                FbxNode::new("PoseNode")
                    .child(FbxNode::new("Node").p_i64(*id))
                    .child(FbxNode::new("Matrix").p_arr_f64(mat_f64(*m))),
            );
        }
        objects = objects.child(pose);
    }

    let total_objs = 1
        + cnt_model
        + cnt_geometry
        + cnt_material
        + cnt_texture
        + cnt_video
        + cnt_node_attr
        + cnt_deformer
        + cnt_pose;
    let mut definitions = FbxNode::new("Definitions")
        .child(FbxNode::new("Version").p_i32(100))
        .child(FbxNode::new("Count").p_i32(total_objs))
        .child(FbxNode::new("ObjectType").p_str("GlobalSettings").child(FbxNode::new("Count").p_i32(1)));
    for (ot_name, count) in [
        ("Model", cnt_model),
        ("Geometry", cnt_geometry),
        ("Material", cnt_material),
        ("Texture", cnt_texture),
        ("Video", cnt_video),
        ("NodeAttribute", cnt_node_attr),
        ("Deformer", cnt_deformer),
        ("Pose", cnt_pose),
    ] {
        if count > 0 {
            definitions = definitions.child(
                FbxNode::new("ObjectType")
                    .p_str(ot_name)
                    .child(FbxNode::new("Count").p_i32(count)),
            );
        }
    }
    let takes = FbxNode::new("Takes").child(FbxNode::new("Current").p_str(""));

    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    buf.extend_from_slice(b"Kaydara FBX Binary  \x00\x1a\x00");
    buf.extend_from_slice(&7400u32.to_le_bytes());
    header.write_to(&mut buf);
    file_id.write_to(&mut buf);
    creation_time.write_to(&mut buf);
    creator_node.write_to(&mut buf);
    global_settings.write_to(&mut buf);
    documents.write_to(&mut buf);
    references.write_to(&mut buf);
    definitions.write_to(&mut buf);
    objects.write_to(&mut buf);
    connections.write_to(&mut buf);
    takes.write_to(&mut buf);
    buf.extend_from_slice(&[0u8; 13]);
    while !buf.len().is_multiple_of(16) {
        buf.push(0);
    }
    buf.extend_from_slice(&[
        0xfa, 0xbc, 0xab, 0x09, 0xd0, 0xc8, 0xd4, 0x66, 0xb1, 0x76, 0xfb, 0x83, 0x1c, 0xf7, 0x26,
        0x7e,
    ]);
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&7400u32.to_le_bytes());
    buf.extend_from_slice(&[0u8; 120]);
    buf.extend_from_slice(&[
        0xf8, 0x5a, 0x8c, 0x6a, 0xde, 0xf5, 0xd9, 0x7e, 0xec, 0xe9, 0x0c, 0xe3, 0x75, 0x8f, 0x29,
        0x0b,
    ]);
    fs::write(fbx_path, buf).with_context(|| format!("write {}", fbx_path.display()))?;
    Ok(())
}

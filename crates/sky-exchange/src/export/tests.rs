//! Small scenes written in every format and read back, in Blender too when it is installed.

use super::blender::{base64, blender_error_summary, py_str, write_blender_script};
use super::cover::{cut_by_clip_planes, tuck_under_accessories};
use super::dye::dye_cells;
use super::material::scene_lights;
use super::prepare::{split_sheer, tidy_import_name};
use super::*;
use crate::scene::*;
use crate::space::*;
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

/// A folder of this test's own below the workspace's `target`.
fn scratch(name: &str) -> PathBuf {
    let root = std::path::absolute(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    root.join("target/tests").join(format!("export {name}"))
}

#[test]
fn export_all_3d_formats_produce_valid_outputs() {
    let tmp = scratch("tmp");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let raw = ExportSceneData {
        meshes: vec![ExportMesh {
            name: "TestTriangle".into(),
            positions: vec![[0.0, 0.0, 0.0], [8.0, 0.0, 0.0], [0.0, 8.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            indices: vec![0, 1, 2],
            base_color_rgba: [0.8, 0.4, 0.2, 1.0],
            diffuse_tex_name: String::new(),
            diffuse_rgba: None,
            skeleton: None,
            joints: Vec::new(),
            weights: Vec::new(),
            ..Default::default()
        }],
        render_style_id: 24,
        render_style_name: "Ink Outline".into(),
        ..Default::default()
    };
    let scene = prepare_export_scene(&raw);

    let glb_p = tmp.join("test.glb");
    gltf::write_glb(&scene, &glb_p, false).unwrap();
    let glb = fs::read(&glb_p).unwrap();
    assert_eq!(&glb[0..4], b"glTF");
    assert!(glb.windows(9).any(|w| w == b"\"cameras\""));

    let fbx_p = tmp.join("test.fbx");
    fbx::write_fbx_binary(&scene, &fbx_p, &HashMap::new()).unwrap();
    let fbx = fs::read(&fbx_p).unwrap();
    assert_eq!(&fbx[0..20], b"Kaydara FBX Binary  ");
    for section in [
        b"Documents".as_slice(),
        b"Definitions",
        b"Objects",
        b"Connections",
        b"Takes",
    ] {
        assert!(
            fbx.windows(section.len()).any(|w| w == section),
            "missing FBX section {:?}",
            std::str::from_utf8(section)
        );
    }

    let py_p = tmp.join("test_blender.py");
    let blend_p = tmp.join("test.blend");
    write_blender_script(&glb_p, &py_p, &scene).unwrap();
    if let Some(blender) = find_blender_executable() {
        let check_py = tmp.join("verify_imports.py");
        let script = format!(
            r#"import bpy
bpy.ops.wm.read_factory_settings(use_empty=True)
res = bpy.ops.import_scene.fbx(filepath={fbx:?})
assert 'FINISHED' in res, res
assert any(o.type == 'MESH' for o in bpy.data.objects)
assert any(o.type == 'CAMERA' for o in bpy.data.objects)

bpy.ops.wm.read_factory_settings(use_empty=True)
res2 = bpy.ops.import_scene.gltf(filepath={glb:?})
assert 'FINISHED' in res2, res2
assert any(o.type == 'MESH' for o in bpy.data.objects)
assert any(o.type == 'CAMERA' for o in bpy.data.objects)
"#,
            fbx = fbx_p.display().to_string(),
            glb = glb_p.display().to_string(),
        );
        fs::write(&check_py, script).unwrap();
        let st1 = std::process::Command::new(&blender)
            .args(["--background", "--python-exit-code", "1", "--python"])
            .arg(&check_py)
            .status()
            .expect("run blender import verify");
        assert!(st1.success(), "Blender FBX/GLB import verification failed");
        let st2 = std::process::Command::new(&blender)
            .args(["--background", "--python-exit-code", "1", "--python"])
            .arg(&py_p)
            .status()
            .expect("run blender bundle script");
        assert!(st2.success(), "Blender bundle script execution failed");
        assert!(blend_p.exists(), ".blend file should be created");
    }

    let obj_p = tmp.join("test.obj");
    let mtl_p = tmp.join("test.mtl");
    obj::write_obj_mtl(&scene, &obj_p, &mtl_p, &HashMap::new()).unwrap();
    assert!(fs::read_to_string(&obj_p).unwrap().contains("f 1/1/1 2/2/2 3/3/3"));

    let obj_text = fs::read_to_string(&obj_p).unwrap();
    assert!(
        obj_text.contains("v -1.000000 0.000000 -0.000000") || obj_text.contains("v -1.000000 0.000000 0.000000"),
        "OBJ positions must use EXPORT_SCALE like FBX/GLB (and face +Z)"
    );

    let dae_p = tmp.join("test.dae");
    collada::write_collada_dae(&scene, &dae_p, &HashMap::new()).unwrap();
    let dae = fs::read_to_string(&dae_p).unwrap();
    assert!(dae.contains("<COLLADA"));
    assert!(dae.contains("-1.000000 0.000000"), "DAE positions must be scaled");
    assert!(dae.contains("semantic=\"NORMAL\""));
    assert!(dae.contains("semantic=\"TEXCOORD\""));
    assert!(dae.contains("<instance_material symbol=\"mat_0\" target=\"#mat_0\">"));

    // Textured mesh with an awkward name: images are wired through sampler2D and ids stay NCNames.
    let mut textured = scene.clone();
    textured.meshes[0].name = "1 weird <name> & co".into();
    textured.meshes[0].diffuse_tex_name = "Tex With Spaces".into();
    textured.meshes[0].diffuse_rgba = Some(std::sync::Arc::new((2, 2, vec![255u8; 16])));
    let tex_map = write_texture_pngs(&textured, &tmp, true).unwrap();
    assert_eq!(tex_map.len(), 1);
    let dae_tex_p = tmp.join("test_tex.dae");
    collada::write_collada_dae(&textured, &dae_tex_p, &tex_map).unwrap();
    let dae_tex = fs::read_to_string(&dae_tex_p).unwrap();
    assert!(dae_tex.contains("<image id=\"img0_Tex_With_Spaces\""));
    assert!(dae_tex.contains("<init_from>img0_Tex_With_Spaces</init_from>"));
    assert!(dae_tex.contains("<sampler2D><source>surf_0</source></sampler2D>"));
    assert!(dae_tex.contains("<texture texture=\"samp_0\" texcoord=\"UVMap\"/>"));
    assert!(dae_tex.contains("name=\"1 weird &lt;name&gt; &amp; co\""));
    if let Ok(out) = std::process::Command::new("xmllint")
        .arg("--noout")
        .arg(&dae_tex_p)
        .output()
    {
        assert!(
            out.status.success(),
            "DAE is not well-formed XML: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn obj_material_library_has_no_spaces() {
    let tmp = scratch("obj_tmp");
    let _ = fs::remove_dir_all(&tmp);
    let scene = rigged_test_scene();
    let out = export_scene_to(&scene, ExportFormat::ObjMtl, &tmp.join("My Kid.obj"), false).unwrap().path;
    assert_eq!(out, tmp.join("My Kid.obj"));
    let text = fs::read_to_string(&out).unwrap();
    let mtllib = text.lines().find(|l| l.starts_with("mtllib ")).unwrap();
    assert_eq!(mtllib, "mtllib My_Kid.mtl");
    assert!(tmp.join("My_Kid.mtl").exists());
    for l in text.lines().filter(|l| l.starts_with("usemtl ")) {
        assert_eq!(l.split_whitespace().count(), 2, "{l}");
    }
    let _ = fs::remove_dir_all(&tmp);
}

/// Two boxes on a two-bone chain: the lower box follows "Root", the upper "Arm".
fn rigged_test_scene() -> ExportSceneData {
    let cube = |y0: f32| -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut p = Vec::new();
        for &y in &[y0, y0 + 4.0] {
            for &(x, z) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                p.push([x, y, z]);
            }
        }
        let idx = vec![
            0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 1, 5, 6, 1, 6, 2, 2, 6, 7, 2, 7, 3,
            3, 7, 4, 3, 4, 0,
        ];
        (p, idx)
    };
    let (mut positions, mut indices) = cube(0.0);
    let (p2, i2) = cube(4.0);
    indices.extend(i2.iter().map(|i| i + 8));
    positions.extend(p2);
    let joints: Vec<[u16; 4]> = (0..16).map(|i| if i < 8 { [0, 0, 0, 0] } else { [1, 0, 0, 0] }).collect();
    let weights = vec![[1.0, 0.0, 0.0, 0.0]; 16];
    // A rotated, scaled kid, so the rest pose is not just identity matrices.
    let kid = Mat4::from_translation(Vec3::new(3.0, 0.0, 2.0))
        * Mat4::from_rotation_y(0.6)
        * Mat4::from_scale(Vec3::splat(1.2));
    let positions: Vec<[f32; 3]> = positions
        .iter()
        .map(|p| kid.transform_point3(Vec3::from(*p)).to_array())
        .collect();
    ExportSceneData {
        meshes: vec![ExportMesh {
            name: "Kid Body".into(),
            normals: vec![[0.0, 1.0, 0.0]; positions.len()],
            uvs: vec![[0.0, 0.0]; positions.len()],
            positions,
            indices,
            base_color_rgba: [0.8, 0.7, 0.6, 1.0],
            diffuse_tex_name: String::new(),
            diffuse_rgba: None,
            skeleton: Some(0),
            joints,
            weights,
            ..Default::default()
        }],
        skeletons: vec![ExportSkeleton {
            name: "SkyKid_Armature".into(),
            bones: vec![
                ExportBone {
                    name: "Root".into(),
                    parent: -1,
                    world_matrix: kid,
                },
                ExportBone {
                    name: "Arm".into(),
                    parent: 0,
                    world_matrix: kid * Mat4::from_translation(Vec3::new(0.0, 4.0, 0.0)),
                },
            ],
        }],
        rim_color: [0.6, 0.7, 1.0],
        ..Default::default()
    }
}

/// Imports the rigged GLB and FBX in Blender, checks the rest shape is unchanged and that
/// rotating the upper bone moves only the upper box. Also checks camera and light aim.
#[test]
fn rigged_exports_deform_in_blender() {
    let Some(blender) = find_blender_executable() else {
        eprintln!("no Blender, skipping");
        return;
    };
    let tmp = scratch("rig");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let scene = prepare_export_scene(&rigged_test_scene());
    let glb = tmp.join("rig.glb");
    let fbx = tmp.join("rig.fbx");
    gltf::write_glb(&scene, &glb, false).unwrap();
    fbx::write_fbx_binary(&scene, &fbx, &HashMap::new()).unwrap();
    let eye = y_up_to_blender(scene.camera_eye);
    let tgt = y_up_to_blender(scene.camera_target);
    let key = y_up_to_blender(scene.sun_dir);
    let script = format!(
        r#"import bpy, math
from mathutils import Vector, Euler
def check(path, importer):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    importer(filepath=path)
    arm = next(o for o in bpy.data.objects if o.type == 'ARMATURE')
    # (the glTF importer also adds an icosphere for bone display)
    mesh = next(o for o in bpy.data.objects if o.type == 'MESH' and o.name.startswith('Kid Body'))
    assert any(m.type == 'ARMATURE' and m.object == arm for m in mesh.modifiers), path
    dg = bpy.context.evaluated_depsgraph_get()
    def world_verts():
        ev = mesh.evaluated_get(bpy.context.evaluated_depsgraph_get())
        return [ev.matrix_world @ v.co for v in ev.data.vertices]
    rest = world_verts()
    zs = sorted(v.z for v in rest)
    assert 0.9 < (zs[-1] - zs[0]) < 1.3, ('height', zs[0], zs[-1])
    pb = arm.pose.bones['Arm']
    pb.rotation_mode = 'XYZ'
    pb.rotation_euler = Euler((0.0, 0.0, 0.0))
    pb.rotation_euler[0] = math.radians(60)
    bpy.context.view_layer.update()
    posed = world_verts()
    moved = [(a - b).length for a, b in zip(rest, posed)]
    low = [m for v, m in zip(rest, moved) if v.z < zs[0] + 0.3]
    high = [m for v, m in zip(rest, moved) if v.z > zs[-1] - 0.05]
    assert max(low) < 1e-3, ('lower box moved', max(low))
    assert min(high) > 0.1, ('upper box did not follow the bone', min(high))
    cam = next(o for o in bpy.data.objects if o.type == 'CAMERA')
    fwd = cam.matrix_world.to_quaternion() @ Vector((0, 0, -1))
    want = (Vector({tgt:?}) - Vector({eye:?})).normalized()
    assert fwd.dot(want) > 0.99, ('camera aim', fwd, want)
    up = cam.matrix_world.to_quaternion() @ Vector((0, 1, 0))
    assert up.z > 0.5, ('camera up', up)
    key = next(o for o in bpy.data.objects if o.type == 'LIGHT' and o.name.startswith('KeyLight'))
    shine = key.matrix_world.to_quaternion() @ Vector((0, 0, -1))
    assert shine.dot(-Vector({key_dir:?}).normalized()) > 0.99, ('key light aim', shine)
    print('OK', path, max(low), min(high))
check({glb:?}, bpy.ops.import_scene.gltf)
check({fbx:?}, bpy.ops.import_scene.fbx)
"#,
        glb = glb.display().to_string(),
        fbx = fbx.display().to_string(),
        eye = (eye[0], eye[1], eye[2]),
        tgt = (tgt[0], tgt[1], tgt[2]),
        key_dir = (key[0], key[1], key[2]),
    );
    let py = tmp.join("check_rig.py");
    fs::write(&py, script).unwrap();
    let out = std::process::Command::new(&blender)
        .args(["--background", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(&py)
        .output()
        .expect("run blender");
    let log = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "Blender rig check failed:\n{log}");
    assert_eq!(log.matches("OK ").count(), 2, "{log}");
    let _ = fs::remove_dir_all(&tmp);
}

fn glb_json(path: &Path) -> serde_json::Value {
    let b = fs::read(path).unwrap();
    let n = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&b[20..20 + n]).unwrap()
}

fn png_color_type(path: &Path) -> png::ColorType {
    let dec = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()));
    dec.read_info().unwrap().info().color_type
}

/// One textured quad, `w` app units wide at height `y`, at depth `z`.
fn quad(name: &str, z: f32, tex: Option<Arc<(u32, u32, Vec<u8>)>>) -> ExportMesh {
    ExportMesh {
        name: name.into(),
        positions: vec![[-1.0, 0.0, z], [1.0, 0.0, z], [1.0, 16.0, z], [-1.0, 16.0, z]],
        normals: vec![[0.0, 0.0, -1.0]; 4],
        uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        indices: vec![0, 2, 1, 0, 3, 2],
        base_color_rgba: [1.0; 4],
        diffuse_tex_name: if tex.is_some() { "Tex".into() } else { String::new() },
        diffuse_rgba: tex,
        ..Default::default()
    }
}

/// The kid faces -Z in the app; every file must have it facing glTF/FBX front (+Z), which
/// Blender shows as -Y (the Front view), at 1 app unit = 1/8 m.
#[test]
fn exports_face_blender_front_at_metre_scale() {
    let mut raw = ExportSceneData::default();
    // A thin "nose" 8 units in front of the kid.
    raw.meshes.push(quad("Nose", -8.0, None));
    let scene = prepare_export_scene(&raw);
    let p = scene.meshes[0].positions[2];
    assert!((p[2] - 1.0).abs() < 1e-5 && (p[1] - 2.0).abs() < 1e-5, "{p:?}");
    assert!(scene.camera_eye[2] > 0.0, "the camera stays in front: {:?}", scene.camera_eye);

    let Some(blender) = find_blender_executable() else {
        eprintln!("SKIPPED (Blender part) exports_face_blender_front_at_metre_scale: Blender not found");
        return;
    };
    let tmp = scratch("front");
    let _ = fs::remove_dir_all(&tmp);
    for fmt in [ExportFormat::Glb, ExportFormat::FbxBinary, ExportFormat::ObjMtl] {
        export_scene_to(&raw, fmt, &tmp.join(format!("front.{}", fmt.extension())), false).unwrap();
    }
    let py = tmp.join("check.py");
    fs::write(
        &py,
        format!(
            r#"import bpy, os
d = {dir:?}
for f, op in (("front.glb", bpy.ops.import_scene.gltf), ("front.fbx", bpy.ops.import_scene.fbx), ("front.obj", bpy.ops.wm.obj_import)):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    assert 'FINISHED' in op(filepath=os.path.join(d, f))
    vs = [o.matrix_world @ v.co for o in bpy.data.objects if o.type == 'MESH' for v in o.data.vertices]
    ys = [v.y for v in vs]; zs = [v.z for v in vs]
    assert abs(min(ys) + 1.0) < 1e-3 and abs(max(ys) + 1.0) < 1e-3, (f, min(ys), max(ys))
    assert abs(max(zs) - 2.0) < 1e-3 and abs(min(zs)) < 1e-3, (f, min(zs), max(zs))
    cams = [o for o in bpy.data.objects if o.type == 'CAMERA']
    assert not cams or cams[0].matrix_world.translation.y < 0, (f, cams[0].matrix_world.translation)
    print("FRONT OK", f)
"#,
            dir = tmp.display().to_string()
        ),
    )
    .unwrap();
    let out = std::process::Command::new(blender)
        .args(["--background", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(&py)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && log.matches("FRONT OK").count() == 3, "{}", blender_error_summary(&log));
    let _ = fs::remove_dir_all(&tmp);
}

/// Dyes show only where the item's mask says, as in the app (not over the whole item).
#[test]
fn dyes_are_baked_through_the_mask() {
    let white = Arc::new((4, 4, vec![255u8; 64]));
    let mut mesh = quad("Cape", 0.0, Some(white));
    // Mask: left texel dyed (red channel), right texel not.
    let mask = Arc::new((2, 1, vec![255, 0, 0, 255, 0, 0, 0, 255]));
    // Triangle 0 reads the dyed texel, triangle 1 the clean one.
    let mut uv1 = vec![[0.25, 0.5]; 4];
    uv1[1] = [0.75, 0.5];
    mesh.positions.extend(mesh.positions.clone());
    mesh.normals.extend(mesh.normals.clone());
    mesh.uvs.extend(mesh.uvs.clone());
    uv1.extend([[0.75, 0.5]; 4]);
    mesh.indices = vec![0, 2, 3, 4, 6, 5];
    mesh.dye = Some(ExportDye { uv1, mask, primary: [0.0, 0.0, 1.0, 1.0], secondary: [0.0; 4] });
    let raw = ExportSceneData { meshes: vec![mesh], ..Default::default() };
    let scene = prepare_export_scene(&raw);
    let m = &scene.meshes[0];
    assert!(m.dye.is_none());
    assert_eq!(m.diffuse_tex_name, "Cape_Dyed");
    let tex = m.diffuse_rgba.as_deref().unwrap();
    let centre = |t: &[u32]| {
        let uv = t.iter().fold([0.0f32; 2], |a, &i| [a[0] + m.uvs[i as usize][0] / 3.0, a[1] + m.uvs[i as usize][1] / 3.0]);
        sample_rgba(tex, uv, true)
    };
    let dyed = centre(&m.indices[0..3]);
    let clean = centre(&m.indices[3..6]);
    assert!(dyed[2] > 0.95 && dyed[0] < 0.05, "masked triangle is dyed blue: {dyed:?}");
    assert!(clean.iter().all(|&c| c > 0.95), "unmasked triangle keeps its texture: {clean:?}");
    // Bones still drive every vertex.
    assert_eq!(m.positions.len(), m.uvs.len());
}

fn area(m: &ExportMesh) -> f32 {
    let p = |i: u32| Vec3::from(m.positions[i as usize]);
    m.indices.as_chunks::<3>().0.iter().map(|t| (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])).length() * 0.5).sum()
}

/// Sky's clips squash helper bones to nothing. Blender's bones cannot hold that, so what is
/// exported has none of it, and stays a proper rotation where an axis is gone altogether.
#[test]
fn exported_bones_have_no_scale() {
    let turn = Quat::from_rotation_z(0.7);
    for scale in [Vec3::ONE, Vec3::splat(0.001), Vec3::new(2.0, 0.001, 1.5), Vec3::ZERO] {
        let m = to_export_space(Mat4::from_scale_rotation_translation(scale, turn, Vec3::new(8.0, 16.0, 0.0)));
        let axes = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.truncate());
        assert!(axes.iter().all(|a| (a.length() - 1.0).abs() < 1e-5), "{scale}: {axes:?}");
        assert!((axes[0].cross(axes[1]).dot(axes[2]) - 1.0).abs() < 1e-5, "{scale}: not a rotation");
        let want = Vec3::from(export_point([8.0, 16.0, 0.0]));
        assert!((m.w_axis.truncate() - want).length() < 1e-5, "{scale}: {}", m.w_axis);
        if scale != Vec3::ZERO {
            assert!((axes[0] - Vec3::from(export_dir((turn * Vec3::X).to_array()))).length() < 1e-5);
        }
    }
}

/// Hair under a hat is cut where the app's shader stops drawing it.
#[test]
fn clip_planes_cut_the_mesh() {
    let mut m = quad("Hair", 0.0, None);
    let plane = |radius| ExportClipPlane { origin: Vec3::new(0.0, 4.0, 0.0), normal: Vec3::NEG_Y, radius };
    m.surface.clip = Some(ExportClip { planes: vec![plane(100.0)], inv_falloff: 0.5, ao: 0.2 });
    m.surface.ao = vec![1.0; 4];
    let whole = area(&m);
    let mut far = m.clone();
    cut_by_clip_planes(&mut m);
    // 4 of the 16 high quad are left, and no vertex in use is above the plane.
    assert!((area(&m) - whole / 4.0).abs() < 1e-2, "{} of {whole}", area(&m));
    assert!(m.indices.iter().all(|&i| m.positions[i as usize][1] < 4.001));
    assert_eq!((m.normals.len(), m.uvs.len(), m.surface.ao.len()), (m.positions.len(), m.positions.len(), m.positions.len()));
    let at = |y: f32| m.positions.iter().position(|p| (p[1] - y).abs() < 1e-2).unwrap();
    assert!(m.surface.ao[at(4.0)] < m.surface.ao[at(0.0)], "shadow beside the cut");
    // A plane whose reach ends before the mesh takes nothing away.
    far.surface.clip.as_mut().unwrap().planes = vec![ExportClipPlane { origin: Vec3::new(50.0, 4.0, 0.0), ..plane(2.0) }];
    cut_by_clip_planes(&mut far);
    assert!((area(&far) - whole).abs() < 1e-3);
}

/// Hair the app draws behind glasses (pulled toward the eye) ends up under them, and never
/// in the head.
#[test]
fn hair_is_tucked_under_accessories() {
    let part = |name: &str, z: f32, half: f32, lift: f32| {
        let mut m = quad(name, z, None);
        m.positions = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[x, y]| [x * half, y * half, z]).to_vec();
        m.surface = ExportSurface { worn: true, owner: Some(0), lift, ..Default::default() };
        m
    };
    // Facing -Z: the head at 0, glasses at -0.5 and hair over them at -0.6.
    let mut meshes = vec![part("Head", 0.0, 4.0, 0.0), part("Glasses", -0.5, 0.8, 0.6), part("Hair", -0.6, 3.0, 0.1)];
    meshes[2].surface.hair = true;
    let sleeve = part("Body", -0.6, 3.0, 0.0);
    let other = ExportMesh { surface: ExportSurface { owner: Some(1), ..meshes[2].surface.clone() }, ..meshes[2].clone() };
    meshes.extend([other.clone(), sleeve.clone()]);
    let whole = area(&meshes[2]);
    tuck_under_accessories(&mut meshes);
    let hair = &meshes[2];
    let depth = |x: f32| {
        hair.positions.iter().filter(|p| (p[0] - x).abs() < 0.1 && (p[1] - x).abs() < 0.1).map(|p| p[2]).fold(f32::MIN, f32::max)
    };
    assert!(depth(0.0) > -0.5 && depth(0.0) < 0.0, "between the glasses and the head: {}", depth(0.0));
    assert!((depth(3.0) + 0.6).abs() < 1e-4, "the rest stays: {}", depth(3.0));
    assert!(area(hair) >= whole - 1e-3);
    assert_eq!(meshes[3].positions, other.positions, "another kid's hair is not touched");
    assert_eq!(meshes[4].positions, sleeve.positions, "only hair moves");
    assert_eq!(meshes[0].positions.len(), 4);
}

/// A feathered cape leaves as a solid part and a sheer part, without its invisible bits.
#[test]
fn see_through_parts_are_split_by_their_alpha() {
    // Three stripes: solid, half and clear.
    let px: Vec<u8> = (0..4 * 12).flat_map(|i| [200, 200, 200, [255u8, 120, 0][(i % 12) / 4]]).collect();
    let tex = Arc::new((12, 4, px));
    let mut cape = quad("Cape", 0.0, Some(tex));
    cape.alpha = ExportAlpha::Blend;
    cape.surface.worn = true;
    let stripe = |k: f32| (k * 4.0 + 2.0) / 12.0;
    let one = cape.clone();
    for k in 1..3 {
        let base = cape.positions.len() as u32;
        cape.positions.extend(&one.positions);
        cape.normals.extend(&one.normals);
        cape.uvs.extend([[stripe(k as f32), 0.5]; 4]);
        cape.indices.extend(one.indices.iter().map(|i| i + base));
    }
    cape.uvs[..4].fill([stripe(0.0), 0.5]);
    let parts = split_sheer(cape.clone());
    let got: Vec<_> = parts.iter().map(|m| (m.name.as_str(), m.alpha, m.indices.len() / 3, m.positions.len())).collect();
    assert_eq!(got, [("Cape", ExportAlpha::Opaque, 2, 4), ("Cape_Sheer", ExportAlpha::Blend, 2, 4)]);
    // Glass panes of the set are sheer throughout: left alone.
    cape.surface.worn = false;
    assert_eq!(split_sheer(cape).len(), 1);
}

/// Dyed triangles get cells of their own size that stay inside the texture and apart.
#[test]
fn dye_cells_do_not_overlap() {
    let sizes = [8, 64, 16, 16, 33, 8, 64, 8, 20, 64];
    let (cells, height) = dye_cells(&sizes, 128, 10);
    for (i, (x, y, s)) in cells.iter().enumerate() {
        assert_eq!(*s, sizes[i]);
        assert!(x + s <= 128 && *y >= 10 && y + s <= 10 + height, "{:?}", cells[i]);
        for (x2, y2, s2) in &cells[..i] {
            assert!(x + s <= *x2 || x2 + s2 <= *x || y + s <= *y2 || y2 + s2 <= *y, "{:?} over {:?}", cells[i], (x2, y2, s2));
        }
    }
}

/// The Blender script gets every style and survives names with quotes in them.
#[test]
fn blender_script_lists_every_style() {
    use sky_data::look::RenderStyle;
    assert_eq!(["", "M", "Ma", "Man"].map(|t| base64(t.as_bytes())), ["", "TQ==", "TWE=", "TWFu"]);
    let tmp = scratch("script");
    fs::create_dir_all(&tmp).unwrap();
    let scene = ExportSceneData { render_style_id: RenderStyle::Noir.id(), ..Default::default() };
    let py = tmp.join("Kid's \"best\"_blender.py");
    write_blender_script(&tmp.join("Kid's \"best\"_for_blender.glb"), &py, &scene).unwrap();
    let text = fs::read_to_string(&py).unwrap();
    for (table, what) in [("SURFACES = {", "materials"), ("PICTURES = {", "picture")] {
        let part = &text[text.find(table).unwrap()..];
        let part = &part[..part.find("\n}").unwrap()];
        for s in RenderStyle::ALL {
            assert!(part.contains(&format!("'{}':", s.name())), "{} has no {what} in Blender", s.name());
            assert!(text.contains(&format!("\"{}\"", s.label())), "{} is not listed", s.label());
        }
    }
    if let Some(blender) = find_blender_executable() {
        // Only read, not run: the header is a Python string that has to hold any name.
        let check = format!("import ast, json; t = open({}).read(); ast.parse(t); exec(t.split('\\n', 2)[0] + '\\n' + t.split('\\n', 2)[1]); assert SKY['style'] == 15 and 'best' in SKY['glb_name']", py_str(&py.display().to_string()));
        let run = std::process::Command::new(blender).args(["--background", "--factory-startup", "--python-exit-code", "1", "--python-expr", &check]).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    }
    let _ = fs::remove_dir_all(&tmp);
}

/// Opaque parts get RGB textures (Blender's FBX importer wires any RGBA texture to Alpha);
/// cut-out and blended parts keep alpha and say so in glTF.
#[test]
fn alpha_modes_and_texture_channels() {
    let tex = Arc::new((2, 2, vec![200u8, 100, 50, 255, 200, 100, 50, 0, 200, 100, 50, 255, 200, 100, 50, 255]));
    let mut cut = quad("Hair", 1.0, Some(tex.clone()));
    cut.alpha = ExportAlpha::from_shader_mode(1.0);
    let mut glass = quad("Cloud", 2.0, Some(tex.clone()));
    glass.alpha = ExportAlpha::from_shader_mode(4.0);
    let raw = ExportSceneData { meshes: vec![quad("Body", 0.0, Some(tex)), cut, glass], ..Default::default() };
    let tmp = scratch("alpha");
    let _ = fs::remove_dir_all(&tmp);
    export_scene_to(&raw, ExportFormat::ObjMtl, &tmp.join("a.obj"), true).unwrap();
    assert_eq!(png_color_type(&tmp.join("textures/Tex.png")), png::ColorType::Rgb);
    assert_eq!(png_color_type(&tmp.join("textures/Tex_alpha.png")), png::ColorType::Rgba);
    let mtl = fs::read_to_string(tmp.join("a.mtl")).unwrap();
    assert_eq!(mtl.matches("map_d ").count(), 2, "{mtl}");

    export_scene_to(&raw, ExportFormat::Glb, &tmp.join("a.glb"), true).unwrap();
    let j = glb_json(&tmp.join("a.glb"));
    let modes: Vec<&str> = j["materials"].as_array().unwrap().iter().map(|m| m["alphaMode"].as_str().unwrap_or("OPAQUE")).collect();
    assert_eq!(modes, ["OPAQUE", "MASK", "BLEND"]);
    assert!((j["materials"][1]["alphaCutoff"].as_f64().unwrap() - 0.42).abs() < 1e-3);
    let _ = fs::remove_dir_all(&tmp);
}

/// Blender reads glTF sun strength in lux (÷683): the lights must arrive at Blender's
/// usual sun strengths, and the camera with the app's field of view.
#[test]
fn gltf_lights_and_camera_match_the_app() {
    let raw = ExportSceneData { meshes: vec![quad("Body", 0.0, None)], fov_deg: 52.0, ..Default::default() };
    let tmp = scratch("lights");
    let _ = fs::remove_dir_all(&tmp);
    export_scene_to(&raw, ExportFormat::Glb, &tmp.join("l.glb"), false).unwrap();
    let j = glb_json(&tmp.join("l.glb"));
    let lights = j["extensions"]["KHR_lights_punctual"]["lights"].as_array().unwrap();
    let strengths: Vec<f64> = lights.iter().map(|l| l["intensity"].as_f64().unwrap() / 683.0).collect();
    let want: Vec<f64> = scene_lights(&prepare_export_scene(&raw)).iter().map(|l| l.3 as f64).collect();
    assert_eq!(strengths.len(), want.len());
    for (s, w) in strengths.iter().zip(&want) {
        assert!((s - w).abs() < 1e-3 && *s > 0.3 && *s < 10.0, "{strengths:?} vs {want:?}");
    }
    let yfov = j["cameras"][0]["perspective"]["yfov"].as_f64().unwrap();
    assert!((yfov - 52f64.to_radians()).abs() < 1e-4);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn imported_model_names_lose_their_paths() {
    assert_eq!(tidy_import_name("Scene_3_import:/home/me/My Stuff/chair.glb"), "Scene_3_chair");
    assert_eq!(tidy_import_name("import:/home/me/chair.obj#tex"), "chair_tex");
    assert_eq!(tidy_import_name("CharRampAvatar"), "CharRampAvatar");
}

/// The Blender bundle never replaces the user's own GLB export, says what to do when
/// Blender is missing, reports Blender's error when the script fails, gives up on a
/// hung Blender, and leaves only the .blend when it works.
#[test]
#[cfg(unix)]
fn blender_bundle_failures_are_reported() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = scratch("bundle");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let raw = ExportSceneData { meshes: vec![quad("Body", 0.0, None)], ..Default::default() };
    let target = tmp.join("My Kid.blend");
    fs::write(tmp.join("My Kid.glb"), b"the user's own export").unwrap();
    let listing = || {
        let mut v: Vec<String> = fs::read_dir(&tmp).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let secs = std::time::Duration::from_secs;
    let go = Progress::default();

    // No Blender: the script and model are left with directions.
    let r = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || None, secs(60), &go).unwrap();
    assert_eq!(r.path, tmp.join("My Kid_blender.py"));
    assert!(r.note.as_deref().unwrap().contains("Blender was not found"), "{:?}", r.note);
    assert_eq!(listing(), ["My Kid.glb", "My Kid_blender.py", "My Kid_for_blender.glb"]);
    assert_eq!(fs::read(tmp.join("My Kid.glb")).unwrap(), b"the user's own export");

    // A Blender that fails: its Python error comes back, nothing half-written is left.
    let fake = |name: &str, body: &str| {
        let p = tmp.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    };
    let failing = fake(
        "fake blender",
        "echo 'Traceback (most recent call last):' >&2\necho '  File \"x.py\", line 3, in <module>' >&2\necho \"KeyError: 'Principled BSDF'\" >&2\nexit 1",
    );
    let err = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(failing.clone()), secs(60), &go).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("KeyError: 'Principled BSDF'") && msg.contains("kept"), "{msg}");
    assert!(!tmp.join("My Kid.blend").exists() && !tmp.join(".My Kid.blend.partial").exists());

    // A Blender that hangs is stopped.
    let hung = fake("hung blender", "exec sleep 30");
    let t0 = std::time::Instant::now();
    let err = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(hung.clone()), secs(1), &go).unwrap_err();
    assert!(format!("{err:#}").contains("ran longer than 1 seconds"), "{err:#}");
    assert!(t0.elapsed() < secs(10));
    // So is one whose export the user stops, and then nothing is left behind.
    let before = listing().len();
    let stopped = Progress::default();
    let (t0, hung_up) = (std::time::Instant::now(), &stopped);
    let err = std::thread::scope(|s| {
        s.spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            hung_up.request_cancel();
        });
        export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(hung.clone()), secs(60), &stopped).unwrap_err()
    });
    assert_eq!(err.to_string(), "cancelled");
    assert!(t0.elapsed() < secs(10));
    assert_eq!(listing().len(), before - 2, "the script and its model are gone: {:?}", listing());
    fs::remove_file(&failing).unwrap();
    fs::remove_file(&hung).unwrap();

    // What the script has to tell the user is passed on.
    let old = fake("old blender", "for a; do last=$a; done\ntouch \"$last\"\necho 'SKY_NOTE No styles here.'");
    let r = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(old.clone()), secs(60), &go).unwrap();
    assert_eq!((r.path.as_path(), r.note.as_deref()), (target.as_path(), Some("No styles here.")));
    fs::remove_file(&old).unwrap();

    let Some(blender) = find_blender_executable() else {
        eprintln!("SKIPPED (Blender part) blender_bundle_failures_are_reported: Blender not found");
        return;
    };
    // Twice, so a .blend is replaced without a .blend1 backup.
    for _ in 0..2 {
        let r = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(blender.clone()), secs(600), &go).unwrap();
        assert_eq!(r.path, target);
        assert!(r.note.is_none());
        assert_eq!(listing(), ["My Kid.blend", "My Kid.glb"]);
    }
    assert_eq!(fs::read(tmp.join("My Kid.glb")).unwrap(), b"the user's own export");
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn a_white_texture_gives_way_to_the_colour() {
    let part = |px: Vec<u8>| ExportMesh { diffuse_tex_name: "T".into(), diffuse_rgba: Some(Arc::new((1, 1, px))), ..Default::default() };
    let scene = ExportSceneData { meshes: vec![part(vec![255; 4]), part(vec![255, 254, 255, 255])], ..Default::default() };
    let ready = prepare_export_scene(&scene);
    assert!(ready.meshes[0].diffuse_rgba.is_none() && ready.meshes[0].diffuse_tex_name.is_empty());
    assert!(ready.meshes[1].diffuse_rgba.is_some());
}

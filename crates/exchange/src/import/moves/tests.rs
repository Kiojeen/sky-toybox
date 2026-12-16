use super::*;
use crate::export::{ExportFormat, export_scene_to, write_bvh};
use crate::scene::{ExportAnimation, ExportBone, ExportMesh, ExportSceneData, ExportSkeleton};
use data::game::mesh::Bone;
use glam::Mat4;
use std::path::PathBuf;

/// A kid of sticks in the T-pose: joint, what it hangs from, where it is. Faces -Z.
const KID: [(&str, &str, [f32; 3]); 22] = [
    ("M_root", "", [0.0, 0.0, 0.0]),
    ("M_hip", "M_root", [0.0, 7.0, 0.0]),
    ("M_spine", "M_hip", [0.0, 8.5, 0.0]),
    ("M_chest", "M_spine", [0.0, 10.0, 0.0]),
    ("M_neckRoot", "M_chest", [0.0, 12.0, 0.0]),
    ("M_head", "M_neckRoot", [0.0, 13.0, 0.0]),
    ("L_shoulder", "M_chest", [-0.3, 11.0, 0.0]),
    ("L_armRoot", "L_shoulder", [-1.4, 11.0, 0.0]),
    ("L_elbow", "L_armRoot", [-3.5, 11.0, 0.0]),
    ("L_hand", "L_elbow", [-5.5, 11.0, 0.0]),
    ("R_shoulder", "M_chest", [0.3, 11.0, 0.0]),
    ("R_armRoot", "R_shoulder", [1.4, 11.0, 0.0]),
    ("R_elbow", "R_armRoot", [3.5, 11.0, 0.0]),
    ("R_hand", "R_elbow", [5.5, 11.0, 0.0]),
    ("L_legRoot", "M_hip", [-1.0, 7.0, 0.0]),
    ("L_knee", "L_legRoot", [-1.0, 4.0, 0.0]),
    ("L_foot", "L_knee", [-1.0, 0.8, 0.0]),
    ("L_toe", "L_foot", [-1.0, 0.0, -1.0]),
    ("R_legRoot", "M_hip", [1.0, 7.0, 0.0]),
    ("R_knee", "R_legRoot", [1.0, 4.0, 0.0]),
    ("R_foot", "R_knee", [1.0, 0.8, 0.0]),
    ("R_toe", "R_foot", [1.0, 0.0, -1.0]),
];

fn rest() -> Rest {
    let at = |n: &str| KID.iter().position(|k| k.0 == n);
    let bones = KID
        .iter()
        .enumerate()
        .map(|(i, (name, up, p))| {
            // Bones have axes of their own, as the game's do.
            let own = Quat::from_rotation_x(i as f32 * 0.7) * Quat::from_rotation_z(i as f32 * 1.3);
            Bone { name: (*name).into(), parent: at(up), inv_bind: Mat4::from_rotation_translation(own, Vec3::from(*p)).inverse() }
        })
        .collect();
    Rest::new(bones).unwrap()
}

/// How far each joint is turned about the kid's axes at a frame of a made-up dance.
fn dance(bone: &str, f: usize) -> Quat {
    let s = (f as f32 / 30.0 * 3.0).sin();
    match bone {
        "M_hip" => Quat::from_rotation_y(0.5 * s),
        "M_chest" => Quat::from_rotation_x(0.3 * s),
        "L_armRoot" => Quat::from_rotation_z(0.9 * s),
        "L_elbow" => Quat::from_rotation_y(-0.8 + 0.4 * s),
        "R_legRoot" => Quat::from_rotation_x(0.7 * s),
        "R_knee" => Quat::from_rotation_x(-0.5 - 0.4 * s),
        _ => Quat::IDENTITY,
    }
}

fn hop(f: usize) -> Vec3 {
    Vec3::new(0.5, 0.8, -0.3) * (f as f32 / 30.0 * 3.0).sin().abs()
}

/// The kid's bones in the world, dancing.
fn frames(rest: &Rest, n: usize) -> Vec<Vec<Mat4>> {
    (0..n)
        .map(|f| {
            let mut away: Vec<Quat> = Vec::new();
            let mut out: Vec<Mat4> = Vec::new();
            for (i, b) in rest.bones.iter().enumerate() {
                let here = rest.world()[i].w_axis.truncate();
                let (up, mut at) = match b.parent {
                    Some(p) => (away[p], out[p].w_axis.truncate() + away[p] * (here - rest.world()[p].w_axis.truncate())),
                    None => (Quat::IDENTITY, here),
                };
                if b.name == "M_hip" {
                    at += hop(f);
                }
                away.push(up * dance(&b.name, f));
                out.push(Mat4::from_rotation_translation(away[i] * rest.facing(&b.name).unwrap(), at));
            }
            out
        })
        .collect()
}

fn same(track: &Track, rest: &Rest, want: &[Vec<Mat4>]) {
    assert_eq!(track.frames as usize, want.len());
    for (f, w) in want.iter().enumerate() {
        for b in ["M_hip", "M_chest", "M_head", "L_armRoot", "L_elbow", "L_hand", "R_armRoot", "R_legRoot", "R_knee", "R_foot"] {
            let i = rest.index(b).unwrap();
            let is = track.turn(b, f as f32).unwrap_or_else(|| panic!("{b} is there")) * rest.facing(b).unwrap();
            let off = is.angle_between(Quat::from_mat4(&w[i])).to_degrees();
            assert!(off < 0.6, "{b} at {f} is {off} degrees off");
        }
        let hip = track.hips(f as f32) * rest.hip_height();
        let want = hop(f) - hop(0) * Vec3::new(1.0, 0.0, 1.0);
        assert!(hip.distance(want) < 0.05, "hips at {f}: {hip} for {want}");
    }
}

fn file(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tests/moves");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn motion_capture_text_comes_back_as_it_was() {
    let rest = rest();
    let want = frames(&rest, 40);
    let to = file("Dance.bvh");
    write_bvh(&rest, &want, data::kid::motion::RATE, &to).unwrap();
    let got = load_moves(&to, &rest).unwrap();
    assert_eq!((got.len(), got[0].name.as_str(), got[0].cut), (1, "Dance", false));
    same(&got[0].track, &rest, &want);
}

fn skinned(rest: &Rest, want: Vec<Vec<Mat4>>) -> ExportSceneData {
    let bones = rest.bones.iter().zip(rest.world()).map(|(b, w)| ExportBone { name: b.name.clone(), parent: b.parent.map_or(-1, |p| p as i32), world_matrix: *w }).collect();
    let mesh = ExportMesh {
        name: "Body".into(),
        positions: vec![[0.0, 7.0, 0.0], [1.0, 7.0, 0.0], [0.0, 8.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uvs: vec![[0.0; 2]; 3],
        indices: vec![0, 1, 2],
        base_color_rgba: [1.0; 4],
        skeleton: Some(0),
        joints: vec![[1, 0, 0, 0]; 3],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
        ..Default::default()
    };
    ExportSceneData {
        meshes: vec![mesh],
        skeletons: vec![ExportSkeleton { name: "Kid".into(), bones }],
        animation: Some(ExportAnimation { name: "Dance".into(), skeleton: 0, rate: data::kid::motion::RATE, frames: want }),
        ..Default::default()
    }
}

#[test]
fn a_gltf_animation_comes_back_as_it_was() {
    let rest = rest();
    let want = frames(&rest, 40);
    let to = file("Dance.glb");
    export_scene_to(&skinned(&rest, want.clone()), ExportFormat::Glb, &to, false).unwrap();
    let got = load_moves(&to, &rest).unwrap();
    assert_eq!(got.len(), 1);
    same(&got[0].track, &rest, &want);
    // The same file still opens as a model.
    assert!(crate::import::load_model(&to).is_ok());
}

/// A skeleton as other programs have it: their names, arms hanging down at rest, another size,
/// and facing another way.
#[test]
fn another_skeleton_points_its_limbs_the_same_way() {
    let rest = rest();
    let text = "HIERARCHY
ROOT mixamorig:Hips
{
 OFFSET 0 90 0
 CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
 JOINT mixamorig:Spine
 { OFFSET 0 10 0 CHANNELS 3 Zrotation Xrotation Yrotation
  JOINT mixamorig:Spine2
  { OFFSET 0 20 0 CHANNELS 3 Zrotation Xrotation Yrotation
   JOINT mixamorig:Head { OFFSET 0 30 0 CHANNELS 3 Zrotation Xrotation Yrotation End Site { OFFSET 0 10 0 } }
   JOINT mixamorig:LeftArm { OFFSET 15 20 0 CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT mixamorig:LeftForeArm { OFFSET 0 -25 0 CHANNELS 3 Zrotation Xrotation Yrotation
     JOINT mixamorig:LeftHand { OFFSET 0 -25 0 CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT mixamorig:LeftHandIndex1 { OFFSET 0 -5 0 CHANNELS 3 Zrotation Xrotation Yrotation End Site { OFFSET 0 -2 0 } } } } }
   JOINT mixamorig:RightArm { OFFSET -15 20 0 CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT mixamorig:RightForeArm { OFFSET 0 -25 0 CHANNELS 3 Zrotation Xrotation Yrotation
     JOINT mixamorig:RightHand { OFFSET 0 -25 0 CHANNELS 3 Zrotation Xrotation Yrotation End Site { OFFSET 0 -5 0 } } } }
  }
 }
 JOINT mixamorig:LeftUpLeg { OFFSET 10 0 0 CHANNELS 3 Zrotation Xrotation Yrotation
  JOINT mixamorig:LeftLeg { OFFSET 0 -45 0 CHANNELS 3 Zrotation Xrotation Yrotation
   JOINT mixamorig:LeftFoot { OFFSET 0 -45 0 CHANNELS 3 Zrotation Xrotation Yrotation End Site { OFFSET 0 0 10 } } } }
 JOINT mixamorig:RightUpLeg { OFFSET -10 0 0 CHANNELS 3 Zrotation Xrotation Yrotation
  JOINT mixamorig:RightLeg { OFFSET 0 -45 0 CHANNELS 3 Zrotation Xrotation Yrotation
   JOINT mixamorig:RightFoot { OFFSET 0 -45 0 CHANNELS 3 Zrotation Xrotation Yrotation End Site { OFFSET 0 0 10 } } } }
}
MOTION
Frames: 2
Frame Time: 0.0333333
0 90 0  0 0 0  0 0 0 0 0 0 0 0 0  90 0 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0   0 0 0 0 0 0 0 0 0  0 0 0 0 0 0 0 0 0
0 90 0  0 0 0  0 0 0 0 0 0 0 0 0  90 0 0  0 90 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0   0 0 0 0 0 0 0 0 0  0 -45 0 0 0 0 0 0 0
";
    let to = file("Other.bvh");
    std::fs::write(&to, text).unwrap();
    let t = load_moves(&to, &rest).unwrap().remove(0).track;
    let points = |bone: &str, end: &str, f: f32| t.turn(bone, f).unwrap() * (rest.place(end).unwrap() - rest.place(bone).unwrap()).normalize();
    // Raised to the side: the kid's left is -X. The other arm hangs.
    assert!(points("L_armRoot", "L_elbow", 0.0).distance(Vec3::NEG_X) < 0.01, "{}", points("L_armRoot", "L_elbow", 0.0));
    assert!(points("R_armRoot", "R_elbow", 0.0).distance(Vec3::NEG_Y) < 0.01);
    // The forearm, turned about the upright axis, points back.
    assert!(points("L_elbow", "L_hand", 1.0).distance(Vec3::Z) < 0.01, "{}", points("L_elbow", "L_hand", 1.0));
    // A leg lifted forwards, which is -Z here.
    let leg = points("R_legRoot", "R_knee", 1.0);
    assert!(leg.distance(Vec3::new(0.0, -0.707, -0.707)) < 0.02, "{leg}");
    assert!(t.hips(0.0).length() < 0.02, "it stands on the ground: {}", t.hips(0.0));
    assert!(!t.bones().any(|b| b == "M_neckRoot"));
}

#[test]
fn names_of_common_skeletons_are_understood() {
    let rest = rest();
    let sets: [&[&str]; 5] = [
        &["pelvis", "spine_01", "spine_03", "neck_01", "head", "clavicle_l", "upperarm_l", "lowerarm_l", "hand_l", "thigh_r", "calf_r", "foot_r", "ball_r"],
        &["hips", "spine", "chest", "neck", "head", "shoulder.L", "upper_arm.L", "forearm.L", "hand.L", "thigh.R", "shin.R", "foot.R", "toe.R"],
        &["Bip001 Pelvis", "Bip001 Spine", "Bip001 Spine1", "Bip001 Neck", "Bip001 Head", "Bip001 L Clavicle", "Bip001 L UpperArm", "Bip001 L Forearm", "Bip001 L Hand", "Bip001 R Thigh", "Bip001 R Calf", "Bip001 R Foot", "Bip001 R Toe0"],
        &["J_Bip_C_Hips", "J_Bip_C_Spine", "J_Bip_C_Chest", "J_Bip_C_Neck", "J_Bip_C_Head", "J_Bip_L_Shoulder", "J_Bip_L_UpperArm", "J_Bip_L_LowerArm", "J_Bip_L_Hand", "J_Bip_R_UpperLeg", "J_Bip_R_LowerLeg", "J_Bip_R_Foot", "J_Bip_R_ToeBase"],
        &["Hips", "Spine", "Spine1", "Neck", "Head", "LeftShoulder", "LeftArm", "LeftForeArm", "LeftHand", "RightUpLeg", "RightLeg", "RightFoot", "RightToeBase"],
    ];
    let want = ["M_hip", "M_spine", "M_chest", "M_neckRoot", "M_neckTop", "L_shoulder", "L_armRoot", "L_elbow", "L_hand", "R_legRoot", "R_knee", "R_foot", "R_toe"];
    for names in sets {
        let joints: Vec<Joint> = names.iter().map(|n| Joint { name: (*n).into(), parent: None, place: Vec3::ZERO, turn: Quat::IDENTITY }).collect();
        let pairs = retarget::pair(&joints, &rest);
        for (i, w) in want.iter().enumerate() {
            assert_eq!(pairs.iter().find(|(b, _)| b == w).map(|(_, j)| *j), Some(i), "{w} is {}", names[i]);
        }
    }
    let odd: Vec<Joint> = ["Hips", "LeftHip", "LeftKnee", "LeftShoulder", "LeftElbow"].iter().map(|n| Joint { name: (*n).into(), parent: None, place: Vec3::ZERO, turn: Quat::IDENTITY }).collect();
    let pairs = retarget::pair(&odd, &rest);
    assert!(pairs.contains(&("L_legRoot".into(), 1)) && pairs.contains(&("L_armRoot".into(), 3)));
}

#[test]
fn damaged_files_are_refused() {
    let rest = rest();
    for (i, text) in [
        "",
        "HIERARCHY",
        "HIERARCHY ROOT a { OFFSET 0 0 x }",
        "HIERARCHY } MOTION",
        "HIERARCHY ROOT a { OFFSET 0 0 0 CHANNELS 99999999999 }",
        "HIERARCHY ROOT a { OFFSET 0 0 0 CHANNELS 3 Zrotation Xrotation Yrotation } MOTION Frames: 99999999999 Frame Time: 0.03",
        "HIERARCHY ROOT a { OFFSET 0 0 0 CHANNELS 3 Zrotation Xrotation Yrotation } MOTION Frames: 2 Frame Time: 0.03 1 2 3 4 5 6",
    ]
    .iter()
    .enumerate()
    {
        let to = file(&format!("bad{i}.bvh"));
        std::fs::write(&to, text).unwrap();
        assert!(load_moves(&to, &rest).is_err(), "{text}");
    }
    let to = file("still.glb");
    let mut scene = skinned(&rest, frames(&rest, 2));
    scene.animation = None;
    export_scene_to(&scene, ExportFormat::Glb, &to, false).unwrap();
    assert!(load_moves(&to, &rest).unwrap_err().to_string().contains("no animation"));
}

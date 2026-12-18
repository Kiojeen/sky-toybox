use crate::game::mesh::{Bone, GameMesh};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvatarPose {
    RelaxedIdle,
    CapeShowcase,
    TPose,
}

impl AvatarPose {
    pub const ALL: [AvatarPose; 3] = [
        AvatarPose::RelaxedIdle,
        AvatarPose::CapeShowcase,
        AvatarPose::TPose,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AvatarPose::RelaxedIdle => "Relaxed Stand",
            AvatarPose::CapeShowcase => "Cape Showcase",
            AvatarPose::TPose => "T-Pose",
        }
    }
}

/// Compute both `(skin_matrices, posed_world_matrices)` for a mesh's skeleton.
pub fn compute_pose_matrices(
    bones: &[Bone],
    pose: AvatarPose,
    time_sec: f32,
) -> (Vec<Mat4>, Vec<Mat4>) {
    if bones.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if pose == AvatarPose::TPose {
        let bind_world = bones.iter().map(|b| b.inv_bind.inverse()).collect();
        return (vec![Mat4::IDENTITY; bones.len()], bind_world);
    }

    let n = bones.len();
    let mut bind_world = vec![Mat4::IDENTITY; n];
    for (i, b) in bones.iter().enumerate() {
        bind_world[i] = b.inv_bind.inverse();
    }

    // Subtle breathing motion in RelaxedIdle
    let breath = (time_sec * 1.6).sin() * 0.018;

    let mut posed_world = vec![Mat4::IDENTITY; n];
    for i in 0..n {
        let local_bind = match bones[i].parent {
            Some(p) if p < n => bones[p].inv_bind * bind_world[i],
            _ => bind_world[i],
        };
        let parent_posed = match bones[i].parent {
            Some(p) if p < n => posed_world[p],
            _ => Mat4::IDENTITY,
        };
        let world_bind_rot = world_delta_rotation(&bones[i].name, pose, breath);
        if world_bind_rot == Quat::IDENTITY {
            posed_world[i] = parent_posed * local_bind;
        } else {
            // Convert a character-space delta rotation around the joint's pivot into local space.
            let joint_world = parent_posed * local_bind;
            let parent_rot_inv = Quat::from_mat4(&joint_world).inverse();
            let local_rot = parent_rot_inv * world_bind_rot * Quat::from_mat4(&joint_world);
            posed_world[i] = joint_world * Mat4::from_quat(local_rot);
        }
    }
    let mut skin = Vec::with_capacity(n);
    for i in 0..n {
        skin.push(posed_world[i] * bones[i].inv_bind);
    }
    (skin, posed_world)
}

fn world_delta_rotation(bone_name: &str, pose: AvatarPose, breath: f32) -> Quat {
    let (arm_drop_deg, arm_fwd_deg, elbow_bend_deg, cape_flare_deg): (f32, f32, f32, f32) =
        match pose {
            AvatarPose::RelaxedIdle => (60.0 + breath * 40.0, 6.0, 14.0, 0.0),
            AvatarPose::CapeShowcase => (42.0 + breath * 30.0, -8.0, 10.0, 14.0),
            AvatarPose::TPose => return Quat::IDENTITY,
        };

    match bone_name {
        "L_shoulder" => Quat::from_rotation_z(6.0_f32.to_radians()),
        "R_shoulder" => Quat::from_rotation_z(-6.0_f32.to_radians()),
        "L_armRoot" => {
            Quat::from_rotation_y(-arm_fwd_deg.to_radians())
                * Quat::from_rotation_z(arm_drop_deg.to_radians())
        }
        "R_armRoot" => {
            Quat::from_rotation_y(arm_fwd_deg.to_radians())
                * Quat::from_rotation_z(-arm_drop_deg.to_radians())
        }
        "L_elbow" => {
            Quat::from_rotation_y(-elbow_bend_deg.to_radians())
                * Quat::from_rotation_z(6.0_f32.to_radians())
        }
        "R_elbow" => {
            Quat::from_rotation_y(elbow_bend_deg.to_radians())
                * Quat::from_rotation_z(-6.0_f32.to_radians())
        }
        "M_chest" => Quat::from_rotation_x(breath * 0.5),
        "L_capBRoot" if cape_flare_deg != 0.0 => {
            Quat::from_rotation_x(cape_flare_deg.to_radians())
                * Quat::from_rotation_z(8.0_f32.to_radians())
        }
        "R_capBRoot" if cape_flare_deg != 0.0 => {
            Quat::from_rotation_x(cape_flare_deg.to_radians())
                * Quat::from_rotation_z(-8.0_f32.to_radians())
        }
        "M_capBRoot" if cape_flare_deg != 0.0 => Quat::from_rotation_x(cape_flare_deg.to_radians()),
        _ => Quat::IDENTITY,
    }
}

/// Apply CPU skinning to positions and normals (fast for ~2k-5k verts per garment).
pub fn skin_mesh_vertices(
    mesh: &GameMesh,
    skin: &[Mat4],
) -> (Vec<Vec3>, Vec<Vec3>) {
    skin_custom_vertices(mesh, &mesh.positions, &mesh.normals, skin)
}

/// Apply CPU skinning to pre-adjusted bind-space positions and normals.
pub fn skin_custom_vertices(
    mesh: &GameMesh,
    positions: &[Vec3],
    normals: &[Vec3],
    skin: &[Mat4],
) -> (Vec<Vec3>, Vec<Vec3>) {
    if skin.is_empty() || mesh.bones.is_empty() {
        return (positions.to_vec(), normals.to_vec());
    }
    let mut out_pos = Vec::with_capacity(positions.len());
    let mut out_norm = Vec::with_capacity(normals.len());

    for i in 0..positions.len() {
        let p = positions[i];
        let n = normals[i];
        let bi = mesh.bone_indices[i];
        let bw = mesh.bone_weights[i];

        let mut sp = Vec3::ZERO;
        let mut sn = Vec3::ZERO;
        let mut total_w = 0.0f32;
        for k in 0..4 {
            let w = bw[k];
            let raw_idx = bi[k];
            if w <= 0.0 {
                continue;
            }
            if raw_idx == u8::MAX {
                sp += p * w;
                sn += n * w;
                total_w += w;
            } else {
                let idx = raw_idx as usize;
                if idx < skin.len() {
                    let m = skin[idx];
                    sp += m.transform_point3(p) * w;
                    sn += m.transform_vector3(n) * w;
                    total_w += w;
                }
            }
        }
        if total_w > 1e-4 {
            out_pos.push(sp / total_w);
            out_norm.push(if sn.length_squared() > 1e-6 {
                sn.normalize()
            } else {
                n
            });
        } else {
            out_pos.push(p);
            out_norm.push(n);
        }
    }

    (out_pos, out_norm)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CustomPoseBase {
    #[default]
    CurrentAnim,
    RelaxedStand,
    TPose,
}

impl CustomPoseBase {
    pub fn label(self) -> &'static str {
        match self {
            Self::CurrentAnim => "On Current Emote",
            Self::RelaxedStand => "From Relaxed Stand",
            Self::TPose => "From T-Pose",
        }
    }
}

/// Interactive per-bone pose customization layered cleanly on top of any animation or bind pose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomPoseState {
    pub enabled: bool,
    pub base_mode: CustomPoseBase,
    pub show_gizmo: bool,
    pub selected_bone: String,
    pub hip_offset: [f32; 3],
    pub bone_euler_deg: HashMap<String, [f32; 3]>,
    /// The equipped umbrella is held open in the right hand (arms in its hold stance) instead of
    /// riding folded on the back. Ignored for props that can't be held open.
    #[serde(default)]
    pub prop_in_hand: bool,
}

impl Default for CustomPoseState {
    fn default() -> Self {
        Self {
            enabled: false,
            base_mode: CustomPoseBase::CurrentAnim,
            show_gizmo: true,
            selected_bone: "M_head".to_string(),
            hip_offset: [0.0, 0.0, 0.0],
            bone_euler_deg: HashMap::new(),
            prop_in_hand: false,
        }
    }
}

impl CustomPoseState {
    pub fn selected_euler_mut(&mut self) -> &mut [f32; 3] {
        self.bone_euler_deg
            .entry(self.selected_bone.clone())
            .or_insert([0.0, 0.0, 0.0])
    }

    pub fn has_any_edit(&self) -> bool {
        Vec3::from(self.hip_offset).length_squared() > 1e-6
            || self
                .bone_euler_deg
                .values()
                .any(|e| e[0].abs() > 0.01 || e[1].abs() > 0.01 || e[2].abs() > 0.01)
    }

    pub fn clear_all(&mut self) {
        self.hip_offset = [0.0, 0.0, 0.0];
        self.bone_euler_deg.clear();
    }
}

/// Curated SkyKid control bones grouped by body region (`(bone_name, label, mirror_pair)`).
pub const EDITABLE_BONES: &[(&str, &str, Option<&str>)] = &[
    ("M_hip", "Hips", None),
    ("M_spine", "Spine", None),
    ("M_chest", "Chest", None),
    ("M_neckRoot", "Neck", None),
    ("M_head", "Head", None),
    ("L_shoulder", "L Clavicle", Some("R_shoulder")),
    ("L_armRoot", "L Upper Arm", Some("R_armRoot")),
    ("L_elbow", "L Forearm", Some("R_elbow")),
    ("L_hand", "L Hand", Some("R_hand")),
    ("R_shoulder", "R Clavicle", Some("L_shoulder")),
    ("R_armRoot", "R Upper Arm", Some("L_armRoot")),
    ("R_elbow", "R Forearm", Some("L_elbow")),
    ("R_hand", "R Hand", Some("L_hand")),
    ("L_legRoot", "L Thigh", Some("R_legRoot")),
    ("L_knee", "L Knee", Some("R_knee")),
    ("L_foot", "L Foot", Some("R_foot")),
    ("L_toe", "L Toe", Some("R_toe")),
    ("R_legRoot", "R Thigh", Some("L_legRoot")),
    ("R_knee", "R Knee", Some("L_knee")),
    ("R_foot", "R Foot", Some("L_foot")),
    ("R_toe", "R Toe", Some("L_toe")),
    ("M_capBRoot", "Cape Back", None),
    ("L_capBRoot", "Cape Left", Some("R_capBRoot")),
    ("R_capBRoot", "Cape Right", Some("L_capBRoot")),
    ("L_WingBRoot", "Wing Left", Some("R_WingBRoot")),
    ("R_WingBRoot", "Wing Right", Some("L_WingBRoot")),
];

pub fn bone_hierarchy_edges() -> &'static [(&'static str, &'static str)] {
    &[
        ("M_hip", "M_spine"),
        ("M_spine", "M_chest"),
        ("M_chest", "M_neckRoot"),
        ("M_neckRoot", "M_neckTop"),
        ("M_neckTop", "M_head"),
        ("M_chest", "L_shoulder"),
        ("L_shoulder", "L_armRoot"),
        ("L_armRoot", "L_elbow"),
        ("L_elbow", "L_hand"),
        ("M_chest", "R_shoulder"),
        ("R_shoulder", "R_armRoot"),
        ("R_armRoot", "R_elbow"),
        ("R_elbow", "R_hand"),
        ("M_hip", "L_legRoot"),
        ("L_legRoot", "L_knee"),
        ("L_knee", "L_foot"),
        ("L_foot", "L_toe"),
        ("M_hip", "R_legRoot"),
        ("R_legRoot", "R_knee"),
        ("R_knee", "R_foot"),
        ("R_foot", "R_toe"),
    ]
}

/// The joint whose turn moves `bone`. Everything on the head hangs from `M_neckTop`, which is what
/// the game's clips nod; `M_head` itself only carries the eyes and slides back to shut them. So
/// the joint people know as the head turns the former. `has_top`: the skeleton has that bone.
pub fn joint_of(bone: &str, has_top: bool) -> Option<&str> {
    match bone {
        "M_neckTop" => Some("M_head"),
        "M_head" if has_top => None,
        b => Some(b),
    }
}

/// Apply character-space Euler deltas `[pitch_deg, yaw_deg, roll_deg]` and root hip offset
/// hierarchically onto an already evaluated `posed_world` skeleton, returning recomputed `skin`.
pub fn apply_custom_bone_overrides(
    bones: &[Bone],
    posed_world: &mut [Mat4],
    custom: &CustomPoseState,
) -> Vec<Mat4> {
    let n = bones.len().min(posed_world.len());
    if n == 0 {
        return Vec::new();
    }
    let orig = posed_world.to_vec();
    let hip_delta = Vec3::from(custom.hip_offset);
    let has_top = bones.iter().any(|b| b.name == "M_neckTop");

    for i in 0..n {
        let local_pose = match bones[i].parent {
            Some(p) if p < n => orig[p].inverse() * orig[i],
            _ => orig[i],
        };
        let parent_cur = match bones[i].parent {
            Some(p) if p < n => posed_world[p],
            _ => Mat4::IDENTITY,
        };
        let mut joint_world = parent_cur * local_pose;

        if (bones[i].name == "M_pelvis" || bones[i].name == "M_hip") && hip_delta.length_squared() > 1e-8 {
            joint_world.w_axis += hip_delta.extend(0.0);
        }

        if let Some(&[pitch, yaw, roll]) = joint_of(&bones[i].name, has_top).and_then(|b| custom.bone_euler_deg.get(b))
            && (pitch.abs() > 1e-3 || yaw.abs() > 1e-3 || roll.abs() > 1e-3) {
                let char_delta = Quat::from_euler(
                    EulerRot::YXZ,
                    yaw.to_radians(),
                    pitch.to_radians(),
                    roll.to_radians(),
                );
                let joint_rot = Quat::from_mat4(&joint_world);
                let local_rot = joint_rot.inverse() * char_delta * joint_rot;
                joint_world *= Mat4::from_quat(local_rot);
            }
        posed_world[i] = joint_world;
    }

    (0..n)
        .map(|i| posed_world[i] * bones[i].inv_bind)
        .collect()
}

/// Per-bone stretch weights from Sky.exe (`0x1423cd810`, read by `0x1418fa880`).
/// Each row is `(bone, grow xyz, shrink xyz)`. Bone X runs along the bone.
const BUILD_BONE_TABLE: [(&str, [f32; 3], [f32; 3]); 59] = [
    ("M_hip", [0.25, 1.0, 0.1], [0.5, 0.5, 0.05]),
    ("L_legRoot", [0.4, 0.5, 0.5], [0.6, 0.1, 0.1]),
    ("L_knee", [0.5, 0.5, 0.5], [0.6, 0.1, 0.1]),
    ("L_foot", [0.5, 0.0, 0.0], [0.5, 0.1, 0.1]),
    ("L_toe", [0.5, 0.5, 0.5], [0.5, 0.1, 0.1]),
    ("M_spine", [1.0, 1.0, 0.0], [1.0, 0.1, 0.1]),
    ("M_chest", [0.0, 0.5, 0.2], [0.4, 0.5, 0.3]),
    ("M_neckRoot", [0.35, 0.5, 0.5], [0.35, 0.25, 0.25]),
    ("M_neckTop", [0.15, 0.0, 0.0], [0.25, 0.0, 0.0]),
    ("M_head", [0.2, 0.0, 0.0], [0.25, 0.0, 0.0]),
    ("M_headAUX", [0.2, 0.0, 0.0], [0.25, 0.0, 0.0]),
    ("M_hairCenter", [0.2, 0.2, 0.2], [0.0, 0.0, 0.0]),
    ("M_hairCenterAUX", [0.2, 0.2, 0.2], [0.0, 0.0, 0.0]),
    ("L_shoulder", [0.2, 0.0, 0.0], [0.7, 0.0, 0.0]),
    ("L_armRoot", [0.4, 0.6, 0.6], [0.55, 0.1, 0.1]),
    ("L_elbow", [0.4, 0.6, 0.6], [0.55, 0.1, 0.1]),
    ("L_hand", [0.5, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("R_shoulder", [0.2, 0.0, 0.0], [0.7, 0.0, 0.0]),
    ("R_armRoot", [0.4, 0.6, 0.6], [0.55, 0.1, 0.1]),
    ("R_elbow", [0.4, 0.6, 0.6], [0.55, 0.1, 0.1]),
    ("R_hand", [0.5, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("L_capBRoot", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("L_capBTip", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("L_capFRoot", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("L_capFTip", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("R_capBRoot", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("R_capBTip", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("R_capFRoot", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("R_capFTip", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("M_capFRoot", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("M_capFTip", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("M_capBRoot", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("M_capBTip", [1.0, 0.0, 0.0], [0.5, 0.0, 0.0]),
    ("R_legRoot", [0.4, 0.5, 0.5], [0.6, 0.1, 0.1]),
    ("R_knee", [0.5, 0.5, 0.5], [0.6, 0.1, 0.1]),
    ("R_foot", [0.5, 0.0, 0.0], [0.5, 0.1, 0.1]),
    ("R_toe", [0.5, 0.5, 0.5], [0.5, 0.1, 0.1]),
    ("M_chestWing", [0.0, 0.0, 0.0], [0.1, 0.1, 0.1]),
    ("M_WingBRootAUX", [0.4, 0.0, 0.8], [0.5, 1.2, 1.0]),
    ("L_WingBRootAUX", [0.2, 0.0, 0.2], [-0.2, 0.0, 0.2]),
    ("L_WingSRootAUX", [0.2, 0.0, 0.2], [0.75, 0.0, 0.3]),
    ("L_WingFRootAUX", [0.2, 0.0, 0.2], [0.75, 0.0, 0.0]),
    ("R_WingBRootAUX", [0.2, 0.0, 0.2], [-0.2, 0.0, 0.2]),
    ("R_WingSRootAUX", [0.2, 0.0, 0.2], [0.75, 0.0, 0.3]),
    ("R_WingFRootAUX", [0.2, 0.0, 0.2], [0.75, 0.0, 0.0]),
    ("M_WingBRoot", [0.25, 0.25, 0.25], [0.25, 0.25, 0.25]),
    ("L_WingBRoot", [0.8, 0.5, 0.5], [0.25, 0.1, 0.1]),
    ("L_WingSRoot", [0.8, 0.5, 0.5], [0.25, 0.1, 0.1]),
    ("L_WingFRoot", [0.8, 0.8, 0.5], [0.25, 0.1, 0.1]),
    ("R_WingBRoot", [0.8, 0.5, 0.5], [0.25, 0.1, 0.1]),
    ("R_WingSRoot", [0.8, 0.5, 0.5], [0.25, 0.1, 0.1]),
    ("R_WingFRoot", [0.8, 0.8, 0.5], [0.25, 0.1, 0.1]),
    ("M_WingBTip", [0.5, 0.8, 0.8], [0.2, 0.02, 0.02]),
    ("L_WingBTip", [0.5, 0.8, 0.8], [0.2, 0.02, 0.02]),
    ("L_WingSTip", [0.5, 0.8, 0.8], [0.2, 0.02, 0.02]),
    ("L_WingFTip", [0.5, 0.8, 0.8], [0.4, 0.2, 0.2]),
    ("R_WingBTip", [0.5, 0.8, 0.8], [0.2, 0.02, 0.02]),
    ("R_WingSTip", [0.5, 0.8, 0.8], [0.2, 0.02, 0.02]),
    ("R_WingFTip", [0.5, 0.8, 0.8], [0.4, 0.2, 0.2]),
];

/// Sky scales both avatar sizing values by this before use (`0x141e58e08`).
pub const SIZE_STEP: f32 = 0.18;
/// Player range of the two sizing values in Sky.
pub const SIZE_RANGE: f32 = 2.0;
/// `ChibiFormBuff` (`0x1411a4120`) forces both sizing values to this.
pub const CHIBI_SIZE: f32 = -2.0;

/// A cape's level. Each of the first five levels lights one more diamond down the back; each level
/// after that puts a frame round the next diamond in turn, from the first, and a second round of
/// them puts a third piece on each. So level 3 is three plain diamonds, level 6 is five with the
/// first framed, level 7 has two framed, and level 10 has all five framed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "CapeLevelFile")]
pub struct CapeLevel {
    pub level: u8,
}

/// What a project file holds: the level, or the diamonds and frames of before.
#[derive(serde::Deserialize)]
#[serde(default)]
struct CapeLevelFile {
    level: Option<u8>,
    diamonds: u8,
    frames: u8,
}

impl Default for CapeLevelFile {
    fn default() -> Self {
        Self { level: None, diamonds: CapeLevel::DIAMONDS, frames: 2 }
    }
}

impl From<CapeLevelFile> for CapeLevel {
    fn from(f: CapeLevelFile) -> Self {
        let level = f.level.unwrap_or(if f.frames == 0 { f.diamonds } else { Self::DIAMONDS * (f.frames.min(2) + 1) });
        Self { level: level.min(Self::MAX) }
    }
}

impl CapeLevel {
    pub const DIAMONDS: u8 = 5;
    /// Every diamond has its own piece, an outer frame and an extra one.
    pub const MAX: u8 = Self::DIAMONDS * 3;

    /// How many diamonds are lit.
    pub fn diamonds(self) -> usize {
        usize::from(self.level.min(Self::DIAMONDS))
    }

    /// How many pieces the diamond at `index` (from the top) has: the diamond, then its frames.
    pub fn pieces(self, index: usize) -> usize {
        let past = usize::from(self.level.saturating_sub(Self::DIAMONDS));
        1 + (past + usize::from(Self::DIAMONDS) - 1).saturating_sub(index) / usize::from(Self::DIAMONDS)
    }

    /// What the level looks like, in a few words.
    pub fn describe(self) -> String {
        let framed = usize::from(self.level.saturating_sub(Self::DIAMONDS));
        match (self.level, framed) {
            (0, _) => "No diamonds".into(),
            (1, _) => "One diamond".into(),
            (l, 0) => format!("{l} diamonds"),
            (_, f) if f < 5 => format!("Five diamonds, {f} with a frame"),
            (_, f) => format!("Five diamonds, {} with a second frame", f - 5),
        }
    }
}

impl Default for CapeLevel {
    fn default() -> Self {
        Self { level: Self::MAX }
    }
}

/// Sky's two avatar sizing values. `height` scales the whole kid, `build` reshapes the bones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AvatarSize {
    pub height: f32,
    pub build: f32,
}

impl Default for AvatarSize {
    fn default() -> Self {
        Self { height: 0.0, build: 0.0 }
    }
}

impl AvatarSize {
    pub fn chibi() -> Self {
        Self { height: CHIBI_SIZE, build: CHIBI_SIZE }
    }

    /// Whole-avatar scale: `1 + 0.18 * height` (`0x1418fa830`).
    pub fn uniform_scale(self) -> f32 {
        (1.0 + SIZE_STEP * self.height).max(0.1)
    }
}

/// Reshape a posed skeleton the way Sky does for the `scale` sizing value (`0x1418fa880`):
/// every listed bone is stretched in its own axes by `1 + weight * 0.18 * build`, children keep
/// their own size, and the hip height follows `sqrt(1 + 0.18 * build)` so the feet stay grounded.
pub fn apply_body_build(bones: &[Bone], posed_world: &mut [Mat4], build: f32) -> Vec<Mat4> {
    let n = bones.len().min(posed_world.len());
    let s = build * SIZE_STEP;
    if n == 0 || s.abs() < 1e-5 {
        return (0..n).map(|i| posed_world[i] * bones[i].inv_bind).collect();
    }
    let stretch: Vec<Vec3> = bones[..n]
        .iter()
        .map(|b| {
            BUILD_BONE_TABLE
                .iter()
                .find(|(name, _, _)| *name == b.name)
                .map(|(_, grow, shrink)| {
                    let w = if s > 0.0 { *grow } else { *shrink };
                    Vec3::ONE + Vec3::from(w) * s
                })
                .unwrap_or(Vec3::ONE)
        })
        .collect();
    let hip_lift = (1.0 + s).max(0.05).sqrt();
    let orig = posed_world[..n].to_vec();
    for i in 0..n {
        let world = match bones[i].parent {
            Some(p) if p < n => {
                let mut local = orig[p].inverse() * orig[i];
                let t = local.w_axis.truncate() * stretch[p];
                local.w_axis = t.extend(1.0);
                posed_world[p] * local
            }
            _ => orig[i],
        };
        posed_world[i] = world;
        if bones[i].name == "M_hip" {
            posed_world[i].w_axis.y *= hip_lift;
        }
    }
    (0..n)
        .map(|i| posed_world[i] * Mat4::from_scale(stretch[i]) * bones[i].inv_bind)
        .collect()
}

/// True when this mesh has cape/hair/cloth bones the breeze can move.
pub fn mesh_has_breeze_bones(bones: &[Bone]) -> bool {
    bones.iter().any(|b| crate::kid::wind::breeze_bone_weight(&b.name).is_some())
}

/// Layer the wind on a posed skeleton: capes, hair and loose cloth move with Sky's own wind clips
/// (see [`crate::kid::wind`]). The wind set for this frame with [`crate::kid::wind::set_frame`]
/// takes precedence; without one, `strength` and `speed` pick a steady wind.
/// Body bones stay put so stance/emote playback remains stable.
pub fn apply_breeze(
    bones: &[Bone],
    posed_world: &mut [Mat4],
    time_sec: f32,
    strength: f32,
    speed: f32,
) -> Vec<Mat4> {
    crate::kid::wind::apply_ambient(bones, posed_world, time_sec, strength, speed)
}

#[cfg(test)]
mod tests {
    use super::CustomPoseState;

    #[test]
    fn held_prop_flag_round_trips_and_defaults_off() {
        let pose = CustomPoseState { prop_in_hand: true, ..Default::default() };
        let back: CustomPoseState = serde_json::from_str(&serde_json::to_string(&pose).unwrap()).unwrap();
        assert!(back.prop_in_hand);
        // Scenes saved before the flag existed keep the umbrella on the back.
        let mut old = serde_json::to_value(CustomPoseState::default()).unwrap();
        old.as_object_mut().unwrap().remove("prop_in_hand");
        let old: CustomPoseState = serde_json::from_value(old).unwrap();
        assert!(!old.prop_in_hand);
    }
}

#[cfg(test)]
mod cape_level_tests {
    use super::CapeLevel;

    /// Diamonds, then a frame round each in turn from the top, then a third piece on each.
    #[test]
    fn a_cape_levels_up_one_diamond_and_then_one_frame_at_a_time() {
        let at = |level| {
            let c = CapeLevel { level };
            (c.diamonds(), (0..5).map(|i| c.pieces(i)).collect::<Vec<_>>())
        };
        assert_eq!(at(0).0, 0);
        assert_eq!(at(1), (1, vec![1, 1, 1, 1, 1]));
        assert_eq!(at(3), (3, vec![1, 1, 1, 1, 1]));
        assert_eq!(at(5), (5, vec![1, 1, 1, 1, 1]));
        assert_eq!(at(6), (5, vec![2, 1, 1, 1, 1]));
        assert_eq!(at(7), (5, vec![2, 2, 1, 1, 1]));
        assert_eq!(at(10), (5, vec![2, 2, 2, 2, 2]));
        assert_eq!(at(11), (5, vec![3, 2, 2, 2, 2]));
        assert_eq!(at(15), (5, vec![3, 3, 3, 3, 3]));
    }

    #[test]
    fn older_files_with_diamonds_and_frames_still_load() {
        let old = |s: &str| serde_json::from_str::<CapeLevel>(s).unwrap().level;
        assert_eq!(old(r#"{"diamonds":3,"frames":0}"#), 3);
        assert_eq!(old(r#"{"diamonds":5,"frames":2}"#), 15);
        assert_eq!(old(r#"{"level":8}"#), 8);
        assert_eq!(old("{}"), 15);
        assert_eq!(old(r#"{"level":99}"#), 15);
    }
}

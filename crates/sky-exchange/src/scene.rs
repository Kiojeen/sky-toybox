//! The neutral scene every writer takes: posed meshes, armatures, camera and light.

use glam::Mat4;
use std::sync::Arc;

use sky_data::look::RenderStyle;

#[derive(Clone, Debug)]
pub struct ExportBone {
    pub name: String,
    /// Index of the parent in the same skeleton, or -1.
    pub parent: i32,
    /// Posed world transform in scene units. It doubles as the bind (rest) pose: exported
    /// meshes are the posed shapes, so the armature's rest pose is the pose on screen.
    pub world_matrix: Mat4,
}

/// One kid's armature for export.
#[derive(Clone, Debug)]
pub struct ExportSkeleton {
    pub name: String,
    /// Parents always come before their children.
    pub bones: Vec<ExportBone>,
}

#[derive(Clone, Debug, Default)]
pub struct ExportMesh {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub base_color_rgba: [f32; 4],
    pub diffuse_tex_name: String,
    /// Decoded diffuse texture `(width, height, rgba8)`, shared between meshes using the same texture.
    pub diffuse_rgba: Option<Arc<(u32, u32, Vec<u8>)>>,
    /// Index into [`ExportSceneData::skeletons`] when the mesh is skinned.
    pub skeleton: Option<usize>,
    /// Per vertex: up to four bone indices into that skeleton and their weights (summing to 1).
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// How the app draws the texture's alpha.
    pub alpha: crate::ExportAlpha,
    /// Dyes the app mixes in through the item's mask; the exporter bakes them into the texture.
    pub dye: Option<crate::ExportDye>,
}

#[derive(Clone, Debug)]
pub struct ExportSceneData {
    pub meshes: Vec<ExportMesh>,
    pub skeletons: Vec<ExportSkeleton>,
    pub camera_eye: [f32; 3],
    pub camera_target: [f32; 3],
    /// Vertical field of view.
    pub fov_deg: f32,
    /// Direction toward the key light.
    pub sun_dir: [f32; 3],
    /// Key light colour (sRGB, strength folded in).
    pub sun_color: [f32; 3],
    /// Direction toward the rim light and its colour (strength folded in; zero when off).
    pub rim_dir: [f32; 3],
    pub rim_color: [f32; 3],
    pub sky_top: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub ground_color: [f32; 3],
    pub render_style_id: u32,
    pub render_style_name: String,
}

impl Default for ExportSceneData {
    fn default() -> Self {
        Self {
            meshes: Vec::new(),
            skeletons: Vec::new(),
            camera_eye: [0.0, 9.0, -24.0],
            camera_target: [0.0, 7.0, 0.0],
            fov_deg: 38.0,
            sun_dir: [-0.45, 0.72, -0.52],
            sun_color: [1.0, 0.94, 0.86],
            rim_dir: [0.0, 0.5, 1.0],
            rim_color: [0.0; 3],
            sky_top: [0.22, 0.42, 0.72],
            sky_horizon: [0.58, 0.72, 0.88],
            ground_color: [0.18, 0.22, 0.30],
            render_style_id: 0,
            render_style_name: RenderStyle::SkyOriginal.label().to_string(),
        }
    }
}


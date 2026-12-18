//! The neutral scene every writer takes: posed meshes, armatures, camera and light.

use glam::{Mat4, Vec3};
use data::kid::catalog::OutfitSlot;
use data::look::{BackgroundMode, RenderStyle};
use data::scene::LevelPiece;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

use crate::realm::{ExportRealm, LevelSurface};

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
    pub alpha: ExportAlpha,
    /// Dyes the app mixes in through the item's mask; the exporter bakes them into the texture.
    pub dye: Option<ExportDye>,
    pub surface: ExportSurface,
}

/// Movement of one of the scene's skeletons.
#[derive(Clone, Debug)]
pub struct ExportAnimation {
    pub name: String,
    /// Index into [`ExportSceneData::skeletons`].
    pub skeleton: usize,
    /// Frames a second.
    pub rate: f32,
    /// Per frame, each bone's world transform in scene units.
    pub frames: Vec<Vec<Mat4>>,
}

/// Which render styles a .blend holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendStyles {
    /// Every style, with a switch in the file: the way to compare them in Blender.
    #[default]
    All,
    /// Only the scene's own style, wired in directly: a smaller file that opens faster.
    Chosen,
}

#[derive(Clone, Debug)]
pub struct ExportSceneData {
    /// Only glTF files carry it.
    pub animation: Option<ExportAnimation>,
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
    /// Only the .blend reads it.
    pub blend_styles: BlendStyles,
    pub look: ExportLook,
}

impl Default for ExportSceneData {
    fn default() -> Self {
        Self {
            animation: None,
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
            render_style_name: RenderStyle::Original.label().to_string(),
            blend_styles: BlendStyles::All,
            look: ExportLook::default(),
        }
    }
}

/// How a mesh's texture alpha is used, as the app draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ExportAlpha {
    #[default]
    Opaque,
    /// Alpha test: texels below the cutoff are holes (hair tips, leaves, decals).
    Mask(f32),
    /// See-through by the texture's alpha (glass, clouds, translucent canopies).
    Blend,
}

impl ExportAlpha {
    /// The shader's alpha mode number: 0 opaque, 1 alpha test, 2 or 4 blended (3 is the
    /// opaque pass of a blended part).
    pub fn from_shader_mode(mode: f32) -> Self {
        match mode.round() as i32 {
            1 => Self::Mask(0.42),
            2 | 4 => Self::Blend,
            _ => Self::Opaque,
        }
    }
}

/// Dyes the app mixes over an outfit item through its mask texture (sampled with `uv1`):
/// `mix(mix(diffuse * tint, primary, mask.r), secondary, mask.g)`.
#[derive(Clone, Debug)]
pub struct ExportDye {
    pub uv1: Vec<[f32; 2]>,
    /// Mask `(width, height, rgba8)`, raw (linear) values.
    pub mask: Arc<(u32, u32, Vec<u8>)>,
    /// Linear rgb and an "apply" weight in `w`.
    pub primary: [f32; 4],
    pub secondary: [f32; 4],
}

/// What the app's shader reads besides the colour texture. Empty lists mean "not there".
#[derive(Clone, Debug)]
pub struct ExportSurface {
    /// Ambient occlusion per vertex, 1 = open.
    pub ao: Vec<f32>,
    /// Texture coordinates of `attrib`.
    pub uv2: Vec<[f32; 2]>,
    /// Name and pixels of the attribute map: r roughness, g metal, b glow.
    pub attrib: Option<(String, Arc<(u32, u32, Vec<u8>)>)>,
    /// Multiplies the glow channel.
    pub glow: f32,
    /// Glitter strength, scale and size.
    pub glitter: [f32; 3],
    /// Part of a kid (shaded without the set's distance fog).
    pub worn: bool,
    /// How far the app pulls the part toward the eye in the depth test (scene units).
    pub lift: f32,
    /// Which kid wears it, and whether it is that kid's hair.
    pub owner: Option<usize>,
    pub hair: bool,
    pub clip: Option<ExportClip>,
    /// Width of Van Gogh's strokes on the part (scene units), and whether glowing spots (eyes)
    /// stay clear of them.
    pub stroke: f32,
    pub keep_glow: bool,
    /// Which part of a realm it is, and what the realm's shaders read (see [`light_level`]).
    pub piece: Option<LevelPiece>,
    pub level: Option<LevelSurface>,
}

impl Default for ExportSurface {
    fn default() -> Self {
        Self {
            ao: Vec::new(),
            uv2: Vec::new(),
            attrib: None,
            glow: 0.0,
            glitter: [0.0, 1.0, 0.5],
            worn: false,
            lift: 0.0,
            owner: None,
            hair: false,
            clip: None,
            stroke: 0.0,
            keep_glow: false,
            piece: None,
            level: None,
        }
    }
}

/// Small things get finer paint to stay readable (as in `render::strokes`).
pub fn stroke_width(slot: OutfitSlot) -> f32 {
    use OutfitSlot::*;
    match slot {
        Wing => 0.36,
        Body | Prop => 0.26,
        Hair => 0.24,
        Hat | Neck | Feet => 0.17,
        Horn => 0.12,
        Mask | Face => 0.085,
    }
}

/// Planes that hide part of a mesh under another worn piece (scene space).
#[derive(Clone, Debug)]
pub struct ExportClip {
    pub planes: Vec<ExportClipPlane>,
    /// One over the width of the soft shadow beside the cut, and how dark it gets.
    pub inv_falloff: f32,
    pub ao: f32,
}

/// Hides what is behind the plane and within `radius` of its axis.
#[derive(Clone, Copy, Debug)]
pub struct ExportClipPlane {
    pub origin: Vec3,
    pub normal: Vec3,
    pub radius: f32,
}

impl ExportClipPlane {
    fn height_and_reach(&self, p: Vec3) -> (f32, f32) {
        let d = p - self.origin;
        (self.normal.dot(d), d.cross(self.normal).length())
    }

    /// Above zero where the mesh is kept.
    pub(crate) fn outside(&self, p: Vec3) -> f32 {
        let (height, reach) = self.height_and_reach(p);
        height.max(reach - self.radius)
    }
}

impl ExportClip {
    /// The shadow factor the shader multiplies the occlusion with at `p`.
    pub(crate) fn shadow(&self, p: Vec3) -> f32 {
        if self.inv_falloff < 1e-4 {
            return 1.0;
        }
        let open: f32 = self
            .planes
            .iter()
            .map(|pl| {
                let (height, reach) = pl.height_and_reach(p);
                let plane_fade = (height * self.inv_falloff).clamp(0.0, 1.0);
                let rad_fade = 1.0 - ((reach * reach - pl.radius * pl.radius) * self.inv_falloff).clamp(0.0, 1.0);
                1.0 + (plane_fade - 1.0) * rad_fade
            })
            .product();
        self.ao + (1.0 - self.ao) * open
    }
}

/// The lights as the app's shaders take them (linear, strength folded in) and the backdrop.
#[derive(Clone, Debug)]
pub struct ExportLook {
    pub sun: [f32; 3],
    pub sky_top: [f32; 3],
    pub sky_horizon: [f32; 3],
    pub ground: [f32; 3],
    pub rim: [f32; 3],
    pub exposure: f32,
    pub fill: f32,
    pub background: BackgroundMode,
    /// A realm is part of the export.
    pub level: bool,
    /// Place, turn (degrees) and scale of the studio's round stand, when it is shown.
    pub pedestal: Option<([f32; 3], f32, f32)>,
    /// The game's brush marks side by side (width, height, how many, RGBA), for Van Gogh.
    pub brush: Option<Arc<(u32, u32, usize, Vec<u8>)>>,
    /// The realm's own light and air.
    pub realm: Option<Arc<ExportRealm>>,
}

impl Default for ExportLook {
    fn default() -> Self {
        Self {
            sun: [1.0, 0.87, 0.72],
            sky_top: [0.04, 0.15, 0.49],
            sky_horizon: [0.3, 0.49, 0.75],
            ground: [0.02, 0.04, 0.07],
            rim: [0.0; 3],
            exposure: 1.0,
            fill: 1.0,
            background: Default::default(),
            level: false,
            pedestal: None,
            brush: None,
            realm: None,
        }
    }
}

/// The four brush marks of the Dear Van Gogh season: bristle slope in red and green, the mark's
/// outline in blue.
pub fn load_brush_marks(mask: &Path, normal: &Path) -> Option<(u32, u32, usize, Vec<u8>)> {
    use data::game::texture::Texture;
    let (mask, normal) = (Texture::load(mask).ok()?, Texture::load(normal).ok()?);
    let count = mask.surface_count().min(normal.surface_count());
    let layers: Vec<_> = (0..count).map(|l| Some((mask.decode(0, l).ok()?, normal.decode(0, l).ok()?))).collect::<Option<_>>()?;
    let (w, h) = layers.first().map(|(m, _)| (m.width as usize, m.height as usize))?;
    if layers.iter().any(|(m, n)| [m.width, n.width] != [w as u32; 2] || [m.height, n.height] != [h as u32; 2]) {
        return None;
    }
    let mut out = vec![255u8; w * count * h * 4];
    for (l, (m, n)) in layers.iter().enumerate() {
        let (m, n) = (m.to_rgba8(), n.to_rgba8());
        for y in 0..h {
            for x in 0..w {
                let (from, to) = ((y * w + x) * 4, (y * w * count + l * w + x) * 4);
                out[to..to + 3].copy_from_slice(&[n[from], n[from + 1], m[from]]);
            }
        }
    }
    Some(((w * count) as u32, h as u32, count, out))
}

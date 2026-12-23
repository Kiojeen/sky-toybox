//! Vertex, uniform and part records shared with the shaders.
use super::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct VertexGpu {
    pub(super) pos: [f32; 3],
    pub(super) normal: [f32; 3],
    pub(super) uv0: [f32; 2],
    pub(super) uv1: [f32; 2],
    pub(super) uv2: [f32; 2],
    pub(super) ao: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct FrameUniforms {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) eye_pos: [f32; 4],
    pub(super) sun_dir: [f32; 4],
    pub(super) sun_color: [f32; 4],
    pub(super) sky_top: [f32; 4],
    pub(super) sky_horizon: [f32; 4],
    pub(super) ground_color: [f32; 4],
    pub(super) style_params: [f32; 4],
    pub(super) point_light_pos: [f32; 4],
    pub(super) point_light_color: [f32; 4],
    /// xyz toward the rim light, w = pixel scale (render height / 1000).
    pub(super) rim_dir: [f32; 4],
    /// rgb rim light (linear, strength folded in), w = background mode id.
    pub(super) rim_color: [f32; 4],
    /// rgb backdrop top / solid colour (display values), w = 1 while capturing.
    pub(super) bg_top: [f32; 4],
    pub(super) bg_bottom: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct MaterialUniforms {
    pub(super) model: [[f32; 4]; 4],
    pub(super) tint_color: [f32; 4],
    pub(super) primary_dye: [f32; 4],
    pub(super) secondary_dye: [f32; 4],
    pub(super) flags: [f32; 4],
    pub(super) clip_origin_a: [f32; 4],
    pub(super) clip_normal_a: [f32; 4],
    pub(super) clip_origin_b: [f32; 4],
    pub(super) clip_normal_b: [f32; 4],
    pub(super) clip_origin_c: [f32; 4],
    pub(super) clip_normal_c: [f32; 4],
    pub(super) clip_params: [f32; 4],
    pub(super) fx_params: [f32; 4],
}

#[derive(Clone, Copy)]
pub(super) struct GpuClipUniforms {
    pub(super) origin_a: [f32; 4],
    pub(super) normal_a: [f32; 4],
    pub(super) origin_b: [f32; 4],
    pub(super) normal_b: [f32; 4],
    pub(super) origin_c: [f32; 4],
    pub(super) normal_c: [f32; 4],
    pub(super) params: [f32; 4],
}

impl Default for GpuClipUniforms {
    fn default() -> Self {
        Self {
            origin_a: [0.0; 4],
            normal_a: [0.0; 4],
            origin_b: [0.0; 4],
            normal_b: [0.0; 4],
            origin_c: [0.0; 4],
            normal_c: [0.0; 4],
            params: [0.0; 4],
        }
    }
}

pub(super) struct GpuTextureEntry {
    pub(super) _texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
}

pub(super) struct GpuPart {
    pub(super) slot: OutfitSlot,
    pub(super) item_name: String,
    pub(super) mesh: Arc<GameMesh>,
    pub(super) has_vertex_weights: bool,
    pub(super) bind_positions: Vec<Vec3>,
    pub(super) bind_normals: Vec<Vec3>,
    pub(super) posed_positions: Vec<Vec3>,
    pub(super) posed_normals: Vec<Vec3>,
    pub(super) sorted_indices: Vec<u32>,
    pub(super) clip_driver: Option<ClipDriverParams>,
    pub(super) clip_receiver: Option<ClipReceiverParams>,
    pub(super) vertex_buffer: wgpu::Buffer,
    pub(super) index_buffer: wgpu::Buffer,
    pub(super) index_count: u32,
    pub(super) material_buffer: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
    pub(super) cutout_material: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    pub(super) model_matrix: Mat4,
    pub(super) world_model: Mat4,
    /// Unrigged prop worn on the back; placed every frame from the posed cape root bone.
    pub(super) is_back_prop: bool,
    /// Folded by its own skeleton (umbrellas): seated in the cape bone's frame without the
    /// static-mesh axis swap. See `folded_prop_world_matrix`.
    pub(super) seat_in_bone_frame: bool,
    /// Open-canopy geometry for a prop the kid can hold open in hand (umbrellas).
    pub(super) held: Option<HeldPropGeometry>,
    /// The vertex buffer currently holds `held` rather than the folded geometry.
    pub(super) showing_held: bool,
    /// Bone world matrices (part space) of the last frame, for rigged parts. Export uses
    /// them for the armature.
    pub(super) posed_world: Vec<Mat4>,
    /// Skin matrices behind the uploaded vertices; an unchanged pose skips re-skinning.
    pub(super) last_skin: Vec<Mat4>,
    /// Eye (part space) of the last back-to-front sort of a blended part; `None` forces a sort.
    pub(super) sorted_eye: Option<Vec3>,
    /// Brush strokes laid over the part, made the first time a stroke-painted style draws it.
    pub(super) strokes: Option<StrokeField>,
    /// How far the part sits over the hair; the model export uses it, the view does not.
    pub(super) depth_bias: f32,
    pub(super) diffuse_tex_name: String,
    pub(super) tint_color: [f32; 4],
    pub(super) primary_dye: [f32; 4],
    pub(super) secondary_dye: [f32; 4],
    pub(super) flags: [f32; 4],
    pub(super) fx_params: [f32; 4],
    pub(super) alpha_mode: ShaderAlphaMode,
}

/// The in-hand form of a prop that is folded on the back, e.g. an umbrella's open canopy.
pub(super) struct HeldPropGeometry {
    pub(super) positions: Vec<Vec3>,
    pub(super) normals: Vec<Vec3>,
    /// Stance from the prop's `idleAnim` (`umbrellaHoldPose`) the kid's arms take while holding it.
    pub(super) hold_anim: Option<String>,
}

pub(super) struct GpuMapPart {
    /// `map_geometry_key` of the placement this part was built from.
    pub(super) geom_key: MapMeshPlacement,
    pub(super) name: String,
    pub(super) custom_layer_idx: Option<usize>,
    pub(super) world_bbox: (Vec3, Vec3),
    pub(super) mesh: Arc<GameMesh>,
    pub(super) world_model: Mat4,
    /// For built-in set pieces: the placement's own model and the model after
    /// `clear_of_stage`, so the vertex scan only reruns when the placement moves.
    pub(super) stage_clearance: Option<(Mat4, Mat4)>,
    pub(super) diffuse_tex_name: String,
    pub(super) tint_linear: [f32; 3],
    /// How the studio draws it; `None` for a piece the level renderer draws.
    pub(super) gpu: Option<MapPartGpu>,
    pub(super) blended: bool,
    /// The shader's alpha mode (0 opaque, 1 cutout, 4 blended), for export.
    pub(super) alpha_mode: f32,
    /// Walkable triangles of a big part (level terrain) by XZ cell, for floor queries.
    pub(super) floor_grid: Option<FloorGrid>,
    /// The steep triangles of a solid part, for walls.
    pub(super) walls: Option<FloorGrid>,
    /// For rays, made at the first one that comes near.
    pub(super) runs: std::sync::OnceLock<super::rays::Runs>,
}

pub(super) struct MapPartGpu {
    pub(super) vertex_buffer: wgpu::Buffer,
    pub(super) index_buffer: wgpu::Buffer,
    pub(super) index_count: u32,
    pub(super) material_buffer: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
}

pub struct AvatarSyncInput<'a> {
    pub equipped: &'a HashMap<OutfitSlot, usize>,
    pub primary_dyes: &'a HashMap<OutfitSlot, [f32; 3]>,
    pub secondary_dyes: &'a HashMap<OutfitSlot, [f32; 3]>,
}

/// One kid in a frame.
pub struct AvatarRenderInput<'a> {
    pub visible: bool,
    /// Used without a clip.
    pub rest: AvatarPose,
    pub clip: Option<ClipSample<'a>>,
    /// The clip this one takes over from, and how much of it is left (1 to 0).
    pub fade: Option<(ClipSample<'a>, f32)>,
    /// Clips mixed over `clip` after `fade`, each by its weight (0 to 1): a walk between a stroll
    /// and a run, a flight between its poses.
    pub layers: Vec<(ClipSample<'a>, f32)>,
    pub avatar_xf: AvatarSceneTransform,
    pub custom_pose: &'a CustomPoseState,
    /// Sky's height and build sizing values.
    pub size: AvatarSize,
    /// The wind on this kid; `None` is still air.
    pub wind: Option<WindFrame>,
    /// How much of the emblems on a cape with levels is lit.
    pub cape: CapeLevel,
}

/// What one frame shows, besides the outfits and set given to the `sync_` calls.
pub struct SceneFrame<'a> {
    pub camera: &'a OrbitCamera,
    pub lighting: LightingPreset,
    pub style: RenderStyle,
    pub atmosphere: &'a MapAtmosphere,
    /// In the order of `sync_avatars`.
    pub kids: &'a [AvatarRenderInput<'a>],
    /// Index of the kid whose joints are reported and who stands on the pedestal.
    pub active: usize,
    pub pedestal: bool,
    /// Seconds, for wind, particles and water.
    pub time: f32,
    /// No backdrop, see-through where nothing is drawn.
    pub transparent: bool,
    pub finish: Finish,
}

pub(super) struct AvatarSlotGpu {
    pub(super) visible: bool,
    pub(super) parts: Vec<GpuPart>,
    pub(super) combine: OutfitCombine,
    pub(super) outfit_fx: Vec<OutfitFxKind>,
    /// The cape's emblems, pinned to its cloth.
    pub(super) emblems: Emblems,
    pub(super) last_outfit_sig: Vec<(OutfitSlot, usize, Option<[f32; 3]>, Option<[f32; 3]>)>,
    pub(super) particle_sim: ParticleSim,
    /// Skeleton that drives the kid (the body's), with its posed world matrices (part space).
    pub(super) ref_mesh: Option<Arc<GameMesh>>,
    /// Model matrix of the kid (`avatar_world`) for the last frame.
    pub(super) avatar_world: Mat4,
}

impl Default for AvatarSlotGpu {
    fn default() -> Self {
        Self {
            visible: true,
            parts: Vec::new(),
            combine: OutfitCombine::default(),
            outfit_fx: Vec::new(),
            emblems: Emblems::default(),
            last_outfit_sig: Vec::new(),
            particle_sim: ParticleSim::new(),
            ref_mesh: None,
            avatar_world: Mat4::IDENTITY,
        }
    }
}


/// Display colour to the linear light the shaders work in.
pub(super) fn srgb_to_linear3(c: [f32; 3]) -> [f32; 3] {
    [c[0].max(0.0).powf(2.2), c[1].max(0.0).powf(2.2), c[2].max(0.0).powf(2.2)]
}

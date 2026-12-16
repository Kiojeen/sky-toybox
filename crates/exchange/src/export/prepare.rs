//! What every writer gets: the scene with the app's drawing tricks made into plain geometry and
//! textures, in export space.

use super::cover::{cut_by_clip_planes, tuck_under_accessories};
use super::dye::bake_dye;
use super::vertices::Vertices;
use crate::scene::{ExportAlpha, ExportMesh, ExportSceneData};
use crate::space::{export_dir, export_point, sample_rgba, to_export_space};
use std::collections::HashMap;
use std::path::Path;

/// The scene the writers get: dyes baked into textures, everything in export space.
pub fn prepare_export_scene(scene: &ExportSceneData) -> ExportSceneData {
    let mut out = scene.clone();
    for mesh in &mut out.meshes {
        mesh.name = tidy_import_name(&mesh.name);
        mesh.diffuse_tex_name = tidy_import_name(&mesh.diffuse_tex_name);
        cut_by_clip_planes(mesh);
    }
    tuck_under_accessories(&mut out.meshes);
    for mesh in &mut out.meshes {
        bake_dye(mesh);
        // A white texture adds nothing, and programs that let a texture replace the colour
        // (Blender's FBX import) would lose the colour to it.
        if mesh.diffuse_rgba.as_deref().is_some_and(|t| t.2.iter().all(|c| *c == 255)) {
            mesh.diffuse_rgba = None;
            mesh.diffuse_tex_name.clear();
        }
    }
    out.meshes = out.meshes.into_iter().flat_map(split_sheer).collect();
    for mesh in &mut out.meshes {
        for p in &mut mesh.positions {
            *p = export_point(*p);
        }
        for n in &mut mesh.normals {
            *n = export_dir(*n);
        }
    }
    for skel in &mut out.skeletons {
        for b in &mut skel.bones {
            b.world_matrix = to_export_space(b.world_matrix);
        }
    }
    for b in out.animation.iter_mut().flat_map(|a| &mut a.frames).flatten() {
        *b = to_export_space(*b);
    }
    out.camera_eye = export_point(scene.camera_eye);
    out.camera_target = export_point(scene.camera_target);
    out.sun_dir = export_dir(scene.sun_dir);
    out.rim_dir = export_dir(scene.rim_dir);
    out
}

/// Models imported into the app are keyed by their full path (`import:/home/me/chair.glb`,
/// texture `…#tex`); in an export they are just "chair" and "chair_tex".
pub(super) fn tidy_import_name(name: &str) -> String {
    let Some((head, path)) = name.split_once("import:") else {
        return name.to_string();
    };
    let (path, tex) = match path.strip_suffix("#tex") {
        Some(p) => (p, true),
        None => (path, false),
    };
    let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    format!("{head}{stem}{}", if tex { "_tex" } else { "" })
}

/// Texture alpha from which the app draws a see-through part solid, and below which not at all.
pub(super) const SOLID_ALPHA: f32 = 0.88;

pub(super) const CLEAR_ALPHA: f32 = 0.01;

/// Splits a worn see-through part into its solid triangles and its sheer ones, as the app draws
/// them in two passes. A feathered cape left as one see-through mesh gets its triangles sorted
/// by their centres in Blender, game engines and viewers, and the far ones show over the near.
pub(super) fn split_sheer(mut mesh: ExportMesh) -> Vec<ExportMesh> {
    let Some(tex) = mesh.diffuse_rgba.clone().filter(|_| mesh.alpha == ExportAlpha::Blend && mesh.surface.worn) else {
        return vec![mesh];
    };
    if mesh.uvs.len() != mesh.positions.len() {
        return vec![mesh];
    }
    let (mut solid, mut sheer) = (Vec::new(), Vec::new());
    for t in mesh.indices.as_chunks::<3>().0 {
        let uv = t.map(|i| mesh.uvs[i as usize]);
        let (mut lo, mut hi) = (1.0f32, 0.0f32);
        for (i, j) in (0..=4).flat_map(|i| (0..=4 - i).map(move |j| (i, j))) {
            let w = [i as f32 / 4.0, j as f32 / 4.0, (4 - i - j) as f32 / 4.0];
            let at = std::array::from_fn(|k| (0..3).map(|c| uv[c][k] * w[c]).sum());
            let a = sample_rgba(&tex, at, false)[3];
            lo = lo.min(a);
            hi = hi.max(a);
        }
        if lo >= SOLID_ALPHA {
            solid.extend_from_slice(t);
        } else if hi >= CLEAR_ALPHA {
            sheer.extend_from_slice(t);
        }
    }
    if solid.is_empty() || sheer.is_empty() {
        if sheer.is_empty() && !solid.is_empty() {
            mesh.alpha = ExportAlpha::Opaque;
        }
        return vec![mesh];
    }
    let part = |indices: Vec<u32>| {
        let mut m = mesh.clone();
        let src = Vertices::take(&mut m);
        let mut new = Vertices::default();
        let mut remap: HashMap<u32, u32> = HashMap::new();
        m.indices = indices
            .iter()
            .map(|&i| *remap.entry(i).or_insert_with(|| new.push(&src, i as usize, src.uvs[i as usize])))
            .collect();
        new.put_back(&mut m);
        m
    };
    let (mut solid, mut sheer) = (part(solid), part(sheer));
    solid.alpha = ExportAlpha::Opaque;
    sheer.name.push_str("_Sheer");
    vec![solid, sheer]
}

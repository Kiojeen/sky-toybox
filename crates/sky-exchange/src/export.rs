use crate::scene::{ExportMesh, ExportSceneData, ExportSkeleton};
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Scale Sky engine units (~15 units tall Sky Kid) into standard meters (~1.88 m) for Blender/FBX/GLB.
pub const EXPORT_SCALE: f32 = 0.125;

/// A scene point in export space: meters, Y up, and turned half a turn about Y so the kids
/// (who face -Z in the app) face +Z, the front of a glTF asset. Blender's importers turn +Z
/// into -Y, so the kid faces the Front view.
pub fn export_point(p: [f32; 3]) -> [f32; 3] {
    [-p[0] * EXPORT_SCALE, p[1] * EXPORT_SCALE, -p[2] * EXPORT_SCALE]
}

/// A scene direction in export space (see [`export_point`]).
pub fn export_dir(d: [f32; 3]) -> [f32; 3] {
    [-d[0], d[1], -d[2]]
}

/// A scene-space matrix in export space: the frame keeps its axes and scale, its place and
/// orientation in the world follow [`export_point`].
fn to_export_space(m: Mat4) -> Mat4 {
    let mut r = m;
    r.w_axis = (m.w_axis.truncate() * EXPORT_SCALE).extend(1.0);
    Mat4::from_rotation_y(std::f32::consts::PI) * r
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// An sRGB colour (possibly brighter than 1, strength folded in) as a linear colour with
/// its peak at most 1 and the leftover strength.
fn linear_color_and_strength(c: [f32; 3]) -> ([f32; 3], f32) {
    let peak = c[0].max(c[1]).max(c[2]);
    if peak <= 1e-6 {
        return ([0.0; 3], 0.0);
    }
    let scale = peak.max(1.0);
    (c.map(|v| srgb_to_linear((v / scale).max(0.0))), scale)
}

/// The scene the writers get: dyes baked into textures, everything in export space.
pub fn prepare_export_scene(scene: &ExportSceneData) -> ExportSceneData {
    let mut out = scene.clone();
    for mesh in &mut out.meshes {
        mesh.name = tidy_import_name(&mesh.name);
        mesh.diffuse_tex_name = tidy_import_name(&mesh.diffuse_tex_name);
        bake_dye(mesh);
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
    out.camera_eye = export_point(scene.camera_eye);
    out.camera_target = export_point(scene.camera_target);
    out.sun_dir = export_dir(scene.sun_dir);
    out.rim_dir = export_dir(scene.rim_dir);
    out
}

/// Models imported into the app are keyed by their full path (`import:/home/me/chair.glb`,
/// texture `…#tex`); in an export they are just "chair" and "chair_tex".
fn tidy_import_name(name: &str) -> String {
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

/// Bilinear, wrapping sample of an rgba8 image; `srgb` returns linear colour from sRGB texels.
fn sample_rgba(img: &(u32, u32, Vec<u8>), uv: [f32; 2], srgb: bool) -> [f32; 4] {
    let (w, h) = (img.0.max(1) as i64, img.1.max(1) as i64);
    if img.2.len() < (w * h * 4) as usize {
        return [1.0; 4];
    }
    let x = uv[0] * w as f32 - 0.5;
    let y = uv[1] * h as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |xi: i64, yi: i64| -> [f32; 4] {
        let xi = xi.rem_euclid(w);
        let yi = yi.rem_euclid(h);
        let o = ((yi * w + xi) * 4) as usize;
        let px = &img.2[o..o + 4];
        let f = |v: u8| v as f32 / 255.0;
        if srgb {
            [srgb_to_linear(f(px[0])), srgb_to_linear(f(px[1])), srgb_to_linear(f(px[2])), f(px[3])]
        } else {
            [f(px[0]), f(px[1]), f(px[2]), f(px[3])]
        }
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (texel(x0, y0), texel(x0 + 1, y0), texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
    std::array::from_fn(|k| {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bottom = c[k] + (d[k] - c[k]) * fx;
        top + (bottom - top) * fy
    })
}

/// What the shader draws at a point: diffuse times tint, then the dyes through the mask.
fn dyed_color(diffuse: &(u32, u32, Vec<u8>), tint: [f32; 4], dye: &ExportDye, uv0: [f32; 2], uv1: [f32; 2]) -> [f32; 4] {
    let d = sample_rgba(diffuse, uv0, true);
    let m = sample_rgba(&dye.mask, uv1, false);
    let mut rgb = [d[0] * tint[0], d[1] * tint[1], d[2] * tint[2]];
    let wp = (m[0] * dye.primary[3]).clamp(0.0, 1.0);
    let ws = (m[1] * dye.secondary[3]).clamp(0.0, 1.0);
    for k in 0..3 {
        rgb[k] += (dye.primary[k] - rgb[k]) * wp;
        rgb[k] += (dye.secondary[k] - rgb[k]) * ws;
    }
    [rgb[0], rgb[1], rgb[2], d[3]]
}

/// How much any dye shows at `uv1`.
fn dye_weight(dye: &ExportDye, uv1: [f32; 2]) -> f32 {
    let m = sample_rgba(&dye.mask, uv1, false);
    (m[0] * dye.primary[3]).max(m[1] * dye.secondary[3])
}

/// Pixels per side of a dyed triangle's cell in the baked texture.
const DYE_CELL: u32 = 8;

/// Bakes an item's dyes into a texture of its own, since the mask uses a second UV set that
/// no export format mixes the app's way. The undyed triangles keep their UVs into a copy of
/// the diffuse texture at the top of the new one; each dyed triangle gets its own cell below
/// it, filled with exactly what the shader draws across that triangle.
fn bake_dye(mesh: &mut ExportMesh) {
    let Some(dye) = mesh.dye.take() else {
        return;
    };
    let n = mesh.positions.len();
    if dye.uv1.len() != n || mesh.uvs.len() != n {
        return;
    }
    let tint = mesh.base_color_rgba;
    let Some(diffuse) = mesh.diffuse_rgba.clone() else {
        // No texture: the average dye over the vertices tints the flat colour.
        let mut sum = [0.0f32; 3];
        for (uv0, uv1) in mesh.uvs.iter().zip(&dye.uv1) {
            let c = dyed_color(&(1, 1, vec![255; 4]), tint, &dye, *uv0, *uv1);
            (0..3).for_each(|k| sum[k] += c[k]);
        }
        let inv = 1.0 / n.max(1) as f32;
        mesh.base_color_rgba = [sum[0] * inv, sum[1] * inv, sum[2] * inv, tint[3]];
        return;
    };
    let tris = mesh.indices.as_chunks::<3>().0.to_vec();
    let lerp2 = |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let dyed: Vec<bool> = tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| dye.uv1[i as usize]);
            let mid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
            [a, b, c, mid, lerp2(a, b, 0.5), lerp2(b, c, 0.5), lerp2(c, a, 0.5)]
                .iter()
                .any(|&uv| dye_weight(&dye, uv) > 0.004)
        })
        .collect();
    let dyed_count = dyed.iter().filter(|d| **d).count();
    if dyed_count == 0 {
        return;
    }

    // Layout: the diffuse copy (1 px border) on top, the cells in rows below.
    let (dw, dh) = (diffuse.0.max(1), diffuse.1.max(1));
    let width = (dw + 2).max(256).next_power_of_two().min(2048);
    let per_row = (width / DYE_CELL).max(1);
    let rows = (dyed_count as u32).div_ceil(per_row);
    let height = dh + 2 + rows * DYE_CELL;
    let (wf, hf) = (width as f32, height as f32);
    let mut px = vec![0u8; (width * height * 4) as usize];
    let mut put = |x: u32, y: u32, c: [f32; 4]| {
        let o = ((y * width + x) * 4) as usize;
        px[o] = (linear_to_srgb(c[0]) * 255.0).round() as u8;
        px[o + 1] = (linear_to_srgb(c[1]) * 255.0).round() as u8;
        px[o + 2] = (linear_to_srgb(c[2]) * 255.0).round() as u8;
        px[o + 3] = (c[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    };
    // The diffuse copy with its edge repeated around it, tinted like the shader does.
    for y in 0..dh + 2 {
        for x in 0..dw + 2 {
            let sx = x.saturating_sub(1).min(dw - 1);
            let sy = y.saturating_sub(1).min(dh - 1);
            let uv = [(sx as f32 + 0.5) / dw as f32, (sy as f32 + 0.5) / dh as f32];
            let d = sample_rgba(&diffuse, uv, true);
            put(x, y, [d[0] * tint[0], d[1] * tint[1], d[2] * tint[2], d[3]]);
        }
    }
    let to_copy = |uv: [f32; 2]| {
        // A ramp lookup stays inside the copy; a tiling UV wraps into it.
        let wrap = |t: f32| if (0.0..=1.0).contains(&t) { t } else { t.rem_euclid(1.0) };
        let u = wrap(uv[0]).clamp(0.5 / dw as f32, 1.0 - 0.5 / dw as f32);
        let v = wrap(uv[1]).clamp(0.5 / dh as f32, 1.0 - 0.5 / dh as f32);
        [(1.0 + u * dw as f32) / wf, (1.0 + v * dh as f32) / hf]
    };

    let mut positions = Vec::with_capacity(n + dyed_count * 3);
    let mut normals = Vec::with_capacity(n + dyed_count * 3);
    let mut uvs = Vec::with_capacity(n + dyed_count * 3);
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let skinned = mesh.joints.len() == n && mesh.weights.len() == n;
    let has_normals = mesh.normals.len() == n;
    // Undyed corners share vertices as before; `remap` gives each old vertex its new index.
    let mut remap = vec![u32::MAX; n];
    let mut push_vertex = |old: usize, uv: [f32; 2], positions: &mut Vec<[f32; 3]>| -> u32 {
        positions.push(mesh.positions[old]);
        if has_normals {
            normals.push(mesh.normals[old]);
        }
        uvs.push(uv);
        if skinned {
            joints.push(mesh.joints[old]);
            weights.push(mesh.weights[old]);
        }
        (positions.len() - 1) as u32
    };
    let mut indices = Vec::with_capacity(mesh.indices.len());
    let mut cell = 0u32;
    for (t, is_dyed) in tris.iter().zip(&dyed) {
        if !is_dyed {
            for &i in t {
                let i = i as usize;
                if remap[i] == u32::MAX {
                    remap[i] = push_vertex(i, to_copy(mesh.uvs[i]), &mut positions);
                }
                indices.push(remap[i]);
            }
            continue;
        }
        // Cell corners (pixels): the triangle covers the lower-left half, inset half a pixel.
        let cx = (cell % per_row) * DYE_CELL;
        let cy = dh + 2 + (cell / per_row) * DYE_CELL;
        cell += 1;
        let c = DYE_CELL as f32;
        let corners = [[0.5, 0.5], [c - 1.5, 0.5], [0.5, c - 1.5]];
        let [i0, i1, i2] = t.map(|i| i as usize);
        let src_uv0 = [mesh.uvs[i0], mesh.uvs[i1], mesh.uvs[i2]];
        let src_uv1 = [dye.uv1[i0], dye.uv1[i1], dye.uv1[i2]];
        for (k, &i) in [i0, i1, i2].iter().enumerate() {
            let uv = [(cx as f32 + corners[k][0] + 0.5) / wf, (cy as f32 + corners[k][1] + 0.5) / hf];
            indices.push(push_vertex(i, uv, &mut positions));
        }
        // Every pixel of the cell: barycentrics of its centre (clamped, so the border pixels
        // repeat the triangle's edge colour for filtering).
        let (a, b, cc) = (corners[0], corners[1], corners[2]);
        let det = (b[0] - a[0]) * (cc[1] - a[1]) - (cc[0] - a[0]) * (b[1] - a[1]);
        for py in 0..DYE_CELL {
            for pxl in 0..DYE_CELL {
                let p = [pxl as f32, py as f32];
                let mut l1 = ((p[0] - a[0]) * (cc[1] - a[1]) - (cc[0] - a[0]) * (p[1] - a[1])) / det;
                let mut l2 = ((b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1])) / det;
                l1 = l1.clamp(0.0, 1.0);
                l2 = l2.clamp(0.0, 1.0);
                if l1 + l2 > 1.0 {
                    let s = l1 + l2;
                    l1 /= s;
                    l2 /= s;
                }
                let l0 = 1.0 - l1 - l2;
                let mix = |v: [[f32; 2]; 3]| {
                    [
                        v[0][0] * l0 + v[1][0] * l1 + v[2][0] * l2,
                        v[0][1] * l0 + v[1][1] * l1 + v[2][1] * l2,
                    ]
                };
                put(cx + pxl, cy + py, dyed_color(&diffuse, tint, &dye, mix(src_uv0), mix(src_uv1)));
            }
        }
    }
    mesh.positions = positions;
    mesh.normals = normals;
    mesh.uvs = uvs;
    mesh.indices = indices;
    if skinned {
        mesh.joints = joints;
        mesh.weights = weights;
    }
    mesh.base_color_rgba = [1.0, 1.0, 1.0, tint[3]];
    mesh.diffuse_tex_name = format!("{}_Dyed", mesh.name);
    mesh.diffuse_rgba = Some(std::sync::Arc::new((width, height, px)));
}

/// Roughness, metallic, and an emissive tint so the file carries the active render style
/// instead of a flat white PBR material. Style ids match `RenderStyle`.
fn style_surface(style_id: u32) -> (f32, f32, [f32; 3]) {
    match style_id {
        // Cel / Toon, Anime, Soft Studio: satin.
        1 | 10 | 23 => (0.5, 0.04, [0.0, 0.0, 0.0]),
        // Soft Pastel, Dreamy Glow: soft with a faint glow.
        2 | 25 => (0.85, 0.0, [0.08, 0.06, 0.09]),
        3 => (0.42, 0.08, [0.0, 0.0, 0.0]),
        4 => (0.34, 0.42, [0.28, 0.16, 0.04]),
        5 => (0.5, 0.0, [0.16, 0.28, 0.46]),
        6 => (0.65, 0.0, [0.0, 0.0, 0.0]),
        7 => (0.46, 0.06, [0.02, 0.08, 0.14]),
        8 => (0.62, 0.0, [0.06, 0.03, 0.0]),
        16 => (0.5, 0.0, [0.06, 0.02, 0.08]),
        19 | 22 => (0.75, 0.0, [0.0, 0.0, 0.0]),
        15 => (0.6, 0.0, [0.0, 0.0, 0.0]),
        24 => (0.9, 0.0, [0.03, 0.03, 0.02]),
        // Flat, drawn and painted looks: fully matte.
        9 | 11 | 12 | 13 | 14 | 17 | 18 | 20 => (1.0, 0.0, [0.0, 0.0, 0.0]),
        _ => (0.72, 0.02, [0.0, 0.0, 0.0]),
    }
}

/// glTF directional lights shine along the node's -Z, so +Z points toward the source.
fn light_rotation(toward_source: Vec3) -> [f32; 4] {
    let to = toward_source.normalize_or_zero();
    if to.length_squared() < 1e-8 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let q = Quat::from_rotation_arc(Vec3::Z, to);
    [q.x, q.y, q.z, q.w]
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
    pub mask: std::sync::Arc<(u32, u32, Vec<u8>)>,
    /// Linear rgb and an "apply" weight in `w`.
    pub primary: [f32; 4],
    pub secondary: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    FbxBinary,
    Glb,
    BlenderBundle,
    ObjMtl,
    ColladaDae,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 5] = [
        ExportFormat::FbxBinary,
        ExportFormat::Glb,
        ExportFormat::BlenderBundle,
        ExportFormat::ObjMtl,
        ExportFormat::ColladaDae,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FbxBinary => "FBX 7.4 Binary (.fbx)",
            Self::Glb => "glTF 2.0 Binary (.glb)",
            Self::BlenderBundle => "Blender (.blend / .py + .glb)",
            Self::ObjMtl => "Wavefront (.obj + .mtl)",
            Self::ColladaDae => "COLLADA (.dae)",
        }
    }

    /// The save dialog's filter line for this format.
    pub fn filter_label(self) -> &'static str {
        match self {
            Self::FbxBinary => "FBX 7.4 Binary (*.fbx)",
            Self::Glb => "glTF 2.0 Binary (*.glb)",
            Self::BlenderBundle => "Blender (*.blend)",
            Self::ObjMtl => "Wavefront OBJ (*.obj)",
            Self::ColladaDae => "COLLADA (*.dae)",
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        Self::ALL.into_iter().find(|f| f.extension() == ext)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::FbxBinary => "fbx",
            Self::Glb => "glb",
            Self::BlenderBundle => "blend",
            Self::ObjMtl => "obj",
            Self::ColladaDae => "dae",
        }
    }
}

/// What came back from the system save dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum SavePick {
    Chosen(PathBuf, ExportFormat),
    Cancelled,
    /// No dialog program could be started on this system.
    Unavailable,
}

/// GTK save dialog. Prints the chosen path and the chosen type filter; exits 1 on cancel and
/// 3 when GTK cannot be used.
const GTK_SAVE_DIALOG: &str = r#"
import os, sys
try:
    import gi
    gi.require_version("Gtk", "4.0")
    from gi.repository import Gtk, Gio, GLib
    if not Gtk.init_check():
        sys.exit(3)
except Exception:
    sys.exit(3)
start, default_ext = sys.argv[1], sys.argv[2]
dialog = Gtk.FileChooserNative.new("Export As", None, Gtk.FileChooserAction.SAVE, "Export", "Cancel")
for spec in sys.argv[3:]:
    label, ext = spec.rsplit("|", 1)
    flt = Gtk.FileFilter()
    flt.set_name(label)
    flt.add_pattern("*." + ext)
    dialog.add_filter(flt)
    if ext == default_ext:
        dialog.set_filter(flt)
dialog.set_current_folder(Gio.File.new_for_path(os.path.dirname(start)))
dialog.set_current_name(os.path.basename(start))
loop = GLib.MainLoop()
code = [1]
def done(dlg, response):
    if response == Gtk.ResponseType.ACCEPT:
        chosen = dlg.get_file()
        flt = dlg.get_filter()
        if chosen is not None and chosen.get_path():
            print(chosen.get_path())
            print(flt.get_name() if flt is not None else "")
            code[0] = 0
    elif response == Gtk.ResponseType.DELETE_EVENT and "no-portals" not in os.environ.get("GDK_DEBUG", ""):
        # The desktop portal failed to show its window; the caller retries with GTK's own dialog.
        code[0] = 4
    loop.quit()
dialog.connect("response", done)
dialog.show()
loop.run()
sys.exit(code[0])
"#;

/// Settle the file name and type from what the dialog returned. A typed extension that names
/// another format wins, then the type picked in the dialog, then the format offered at first.
pub fn resolve_save_pick(
    path: PathBuf,
    picked_type: Option<ExportFormat>,
    offered: ExportFormat,
) -> (PathBuf, ExportFormat) {
    let typed = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(ExportFormat::from_extension);
    let format = match (typed, picked_type) {
        (Some(t), _) if t != offered => t,
        (_, Some(picked)) => picked,
        (Some(t), None) => t,
        (None, None) => offered,
    };
    let settled = if typed.is_some() {
        path.with_extension(format.extension())
    } else {
        // Keep a name like "kid.v2" whole and add the extension after it.
        let mut name = path.clone().into_os_string();
        name.push(".");
        name.push(format.extension());
        PathBuf::from(name)
    };
    // The dialog only asked about overwriting the name it returned. When the extension
    // changed afterwards and that file exists, pick a free name instead of replacing it.
    let settled = if settled != path && settled.exists() {
        non_colliding_path(&settled)
    } else {
        settled
    };
    (settled, format)
}

/// `dir/name (2).ext`, `dir/name (3).ext`, … : the first that does not exist.
pub fn non_colliding_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("export");
    let ext = path.extension().and_then(|e| e.to_str());
    let dir = path.parent().unwrap_or(Path::new(""));
    (2..10_000)
        .map(|n| {
            let name = match ext {
                Some(ext) => format!("{stem} ({n}).{ext}"),
                None => format!("{stem} ({n})"),
            };
            dir.join(name)
        })
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// A file or material name with only letters, digits, `_` and `-`.
fn safe_file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if s.is_empty() { "export".to_string() } else { s }
}

/// Open the system save dialog and block until it closes. Call this off the UI thread.
pub fn pick_export_path(start: &Path, offered: ExportFormat) -> SavePick {
    use std::process::Command;
    let start_str = start.to_string_lossy().to_string();
    let mut ordered: Vec<ExportFormat> = vec![offered];
    ordered.extend(ExportFormat::ALL.into_iter().filter(|f| *f != offered));

    // GTK reports which type filter was picked, so try it first: through the desktop portal,
    // then with GTK's own dialog when the portal cannot show its window (exit code 4).
    for own_dialog in [false, true] {
        let mut cmd = Command::new("python3");
        cmd.arg("-c")
            .arg(GTK_SAVE_DIALOG)
            .arg(&start_str)
            .arg(offered.extension())
            .args(
                ordered
                    .iter()
                    .map(|f| format!("{}|{}", f.filter_label(), f.extension())),
            );
        if own_dialog {
            cmd.env("GDK_DEBUG", "no-portals");
        }
        let Ok(out) = cmd.output() else { break };
        match out.status.code() {
            Some(0) => {
                let text = String::from_utf8_lossy(&out.stdout);
                let mut lines = text.lines();
                if let Some(path) = lines.next().filter(|l| !l.trim().is_empty()) {
                    let picked = lines
                        .next()
                        .and_then(|name| ExportFormat::ALL.into_iter().find(|f| f.filter_label() == name));
                    let (path, format) = resolve_save_pick(PathBuf::from(path), picked, offered);
                    return SavePick::Chosen(path, format);
                }
                return SavePick::Cancelled;
            }
            Some(1) => return SavePick::Cancelled,
            Some(4) if !own_dialog => continue,
            _ => break,
        }
    }

    // zenity and kdialog return only the path, so the typed extension names the type.
    let zenity = Command::new("zenity")
        .args(["--file-selection", "--save", "--title=Export As"])
        .arg(format!("--filename={start_str}"))
        .args(
            ordered
                .iter()
                .map(|f| format!("--file-filter={} | *.{}", f.filter_label(), f.extension())),
        )
        .output();
    let kdialog = || {
        let filters = ordered
            .iter()
            .map(|f| format!("{} (*.{})", f.label(), f.extension()))
            .collect::<Vec<_>>()
            .join("\n");
        Command::new("kdialog")
            .args(["--title", "Export As", "--getsavefilename"])
            .arg(&start_str)
            .arg(filters)
            .output()
    };
    let out = match zenity.or_else(|_| kdialog()) {
        Ok(out) => out,
        Err(_) => return SavePick::Unavailable,
    };
    let text = String::from_utf8_lossy(&out.stdout);
    match text.lines().next().map(str::trim).filter(|l| !l.is_empty()) {
        Some(path) if out.status.success() => {
            let (path, format) = resolve_save_pick(PathBuf::from(path), None, offered);
            SavePick::Chosen(path, format)
        }
        _ => SavePick::Cancelled,
    }
}

fn encode_rgba_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w.max(1), h.max(1));
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(rgba)?;
    }
    Ok(buf)
}

fn encode_rgb_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, w.max(1), h.max(1));
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&rgb)?;
    }
    Ok(buf)
}

/// A mesh's texture in the map from [`write_texture_pngs`]. Meshes the app draws opaque get
/// an RGB file: FBX and OBJ importers make any RGBA diffuse see-through, and Sky textures
/// keep other data in alpha.
fn tex_key(mesh: &ExportMesh) -> String {
    match mesh.alpha {
        ExportAlpha::Opaque => mesh.diffuse_tex_name.clone(),
        _ => format!("{}#alpha", mesh.diffuse_tex_name),
    }
}

/// Writes each mesh's texture once as `textures/<name>.png` and returns texture key → path
/// relative to `base_dir`.
fn write_texture_pngs(
    scene: &ExportSceneData,
    base_dir: &Path,
    export_textures: bool,
) -> Result<HashMap<String, String>> {
    let mut map = HashMap::new();
    if !export_textures {
        return Ok(map);
    }
    let tex_dir = base_dir.join("textures");
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for mesh in &scene.meshes {
        let key = tex_key(mesh);
        if mesh.diffuse_tex_name.is_empty() || map.contains_key(&key) {
            continue;
        }
        if let Some((w, h, rgba)) = mesh.diffuse_rgba.as_deref() {
            fs::create_dir_all(&tex_dir)?;
            let with_alpha = mesh.alpha != ExportAlpha::Opaque;
            let base = format!("{}{}", safe_file_stem(&mesh.diffuse_tex_name), if with_alpha { "_alpha" } else { "" });
            let mut file = format!("{base}.png");
            let mut n = 2;
            while !used.insert(file.to_ascii_lowercase()) {
                file = format!("{base}_{n}.png");
                n += 1;
            }
            let rel = format!("textures/{file}");
            let png_bytes = if with_alpha {
                encode_rgba_png(*w, *h, rgba)?
            } else {
                encode_rgb_png(*w, *h, rgba)?
            };
            fs::write(base_dir.join(&rel), png_bytes)?;
            map.insert(key, rel);
        }
    }
    Ok(map)
}

/// What an export wrote.
#[derive(Debug)]
pub struct Exported {
    /// The file to show the user (the .blend, or what was saved instead of it).
    pub path: PathBuf,
    /// Something the user needs to know about the result, e.g. why there is no .blend.
    pub note: Option<String>,
}

/// Longest a Blender bundle build may run before it is stopped.
const BLENDER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Export to the folder and file name of `target`. The format decides the extension, and
/// side files (textures, .mtl) land next to it.
pub fn export_scene_to(
    scene: &ExportSceneData,
    format: ExportFormat,
    target: &Path,
    export_textures: bool,
) -> Result<Exported> {
    export_scene_with(scene, format, target, export_textures, find_blender_executable, BLENDER_TIMEOUT)
}

/// [`export_scene_to`] with the Blender lookup and time limit given (tests use fakes).
fn export_scene_with(
    scene: &ExportSceneData,
    format: ExportFormat,
    target: &Path,
    export_textures: bool,
    find_blender: impl FnOnce() -> Option<PathBuf>,
    blender_timeout: std::time::Duration,
) -> Result<Exported> {
    if scene.meshes.is_empty() {
        anyhow::bail!("Scene has no meshes to export");
    }
    let scene = &prepare_export_scene(scene);
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("sky_scene")
        .to_string();
    let out_dir = match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&out_dir)?;
    let done = |path: PathBuf| Ok(Exported { path, note: None });

    match format {
        ExportFormat::ObjMtl => {
            let obj_path = out_dir.join(format!("{stem}.obj"));
            // `mtllib` and `usemtl` end at whitespace, so the .mtl gets a name without spaces.
            let mtl_path = out_dir.join(format!("{}.mtl", safe_file_stem(&stem)));
            let tex_map = write_texture_pngs(scene, &out_dir, export_textures)?;
            write_obj_mtl(scene, &obj_path, &mtl_path, &tex_map)?;
            done(obj_path)
        }
        ExportFormat::Glb => {
            let glb_path = out_dir.join(format!("{stem}.glb"));
            write_glb(scene, &glb_path, export_textures)?;
            done(glb_path)
        }
        ExportFormat::FbxBinary => {
            let fbx_path = out_dir.join(format!("{stem}.fbx"));
            let tex_map = write_texture_pngs(scene, &out_dir, export_textures)?;
            write_fbx_binary(scene, &fbx_path, &tex_map)?;
            done(fbx_path)
        }
        ExportFormat::ColladaDae => {
            let dae_path = out_dir.join(format!("{stem}.dae"));
            let tex_map = write_texture_pngs(scene, &out_dir, export_textures)?;
            write_collada_dae(scene, &dae_path, &tex_map)?;
            done(dae_path)
        }
        ExportFormat::BlenderBundle => {
            let blend_path = out_dir.join(format!("{stem}.blend"));
            // The model Blender imports has a name of its own, so a .glb exported under the
            // same name is never replaced. The script adds the lights itself (no doubles).
            let glb_path = out_dir.join(format!("{stem}_for_blender.glb"));
            let py_path = out_dir.join(format!("{stem}_blender.py"));
            write_glb_opts(scene, &glb_path, export_textures, false)?;
            write_blender_script(&glb_path, &py_path, scene)?;
            let file_name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(blender) = find_blender() else {
                return Ok(Exported {
                    path: py_path.clone(),
                    note: Some(format!(
                        "Blender was not found, so no .blend was made. Saved {} and {} instead: \
                         open the script in Blender's Scripting tab and press Run Script, or install \
                         Blender (or set BLENDER to its path) and export again.",
                        file_name(&py_path),
                        file_name(&glb_path)
                    )),
                });
            };
            // Blender writes a side file that replaces the .blend only when it succeeds.
            let partial = out_dir.join(format!(".{stem}.blend.partial"));
            let _ = fs::remove_file(&partial);
            let run = run_blender_script(&blender, &py_path, &partial, blender_timeout);
            match run {
                Ok(()) if partial.is_file() => {
                    fs::rename(&partial, &blend_path)
                        .or_else(|_| fs::copy(&partial, &blend_path).map(|_| ()))
                        .with_context(|| format!("write {}", blend_path.display()))?;
                    let _ = fs::remove_file(&partial);
                    // Everything (textures included) is inside the .blend now.
                    let _ = fs::remove_file(&glb_path);
                    let _ = fs::remove_file(&py_path);
                    done(blend_path)
                }
                Ok(()) => {
                    anyhow::bail!(
                        "Blender finished without saving {}. {} and {} were kept to run by hand.",
                        file_name(&blend_path),
                        file_name(&py_path),
                        file_name(&glb_path)
                    )
                }
                Err(e) => {
                    let _ = fs::remove_file(&partial);
                    Err(e.context(format!(
                        "Blender could not build {} ({} and {} were kept to run by hand)",
                        file_name(&blend_path),
                        file_name(&py_path),
                        file_name(&glb_path)
                    )))
                }
            }
        }
    }
}

/// Runs `script` in background Blender, writing the .blend to `blend_out`. Blender's output
/// is collected; on failure the error says what went wrong (the end of the Python traceback).
fn run_blender_script(blender: &Path, script: &Path, blend_out: &Path, timeout: std::time::Duration) -> Result<()> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new(blender)
        .args(["--background", "--factory-startup", "--python-exit-code", "1", "--python"])
        .arg(script)
        .arg("--")
        .arg(blend_out)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("start {}", blender.display()))?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut p) = pipe {
                let mut bytes = Vec::new();
                let _ = p.read_to_end(&mut bytes);
                text = String::from_utf8_lossy(&bytes).into_owned();
            }
            text
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let Some(status) = status else {
        // Not waiting for the output: a process Blender started could still hold the pipes.
        let secs = timeout.as_secs();
        let took = if secs >= 120 { format!("{} minutes", secs / 60) } else { format!("{secs} seconds") };
        anyhow::bail!("Blender ran longer than {took} and was stopped")
    };
    let log = out.join().unwrap_or_default() + &err.join().unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        anyhow::bail!("Blender stopped with {status}: {}", blender_error_summary(&log))
    }
}

/// The lines of a Blender log that say what failed: the Python error, or the last lines.
fn blender_error_summary(log: &str) -> String {
    let lines: Vec<&str> = log.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    if let Some(tb) = lines.iter().rposition(|l| l.starts_with("Traceback")) {
        let tail: Vec<&str> = lines[tb..].iter().rev().take(3).rev().copied().collect();
        return tail.join(" | ");
    }
    let tail: Vec<&str> = lines
        .iter()
        .filter(|l| l.contains("rror") || l.contains("failed"))
        .copied()
        .collect();
    let pick = if tail.is_empty() { &lines[lines.len().saturating_sub(3)..] } else { &tail[tail.len().saturating_sub(3)..] };
    if pick.is_empty() { "no output".to_string() } else { pick.join(" | ") }
}

/// The Blender program to run: `$BLENDER`, then `blender` on the PATH, then the usual
/// install places.
pub(crate) fn find_blender_executable() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("BLENDER").filter(|p| !p.is_empty()) {
        cands.push(PathBuf::from(p));
    }
    cands.extend(
        [
            "blender",
            "/usr/bin/blender",
            "/usr/local/bin/blender",
            "/snap/bin/blender",
            "/var/lib/flatpak/exports/bin/org.blender.Blender",
            "/Applications/Blender.app/Contents/MacOS/Blender",
        ]
        .map(PathBuf::from),
    );
    if let Some(home) = std::env::var_os("HOME") {
        cands.push(PathBuf::from(home).join(".local/share/flatpak/exports/bin/org.blender.Blender"));
    }
    // Windows: the newest "Blender Foundation\Blender x.y\blender.exe".
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let root = PathBuf::from(pf).join("Blender Foundation");
        if let Ok(rd) = fs::read_dir(&root) {
            let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("blender.exe")).collect();
            dirs.sort();
            cands.extend(dirs.into_iter().rev());
        }
    }
    cands.into_iter().find(|cand| {
        std::process::Command::new(cand)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
            .is_ok_and(|out| out.status.success())
    })
}

/// Y-up export space to Blender's Z-up (what Blender's glTF importer does).
fn y_up_to_blender(p: [f32; 3]) -> [f32; 3] {
    [p[0], -p[2], p[1]]
}

/// `s` as a Python string literal.
fn py_str(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The script that turns the bundle's .glb into a .blend: camera, lights, sky and the
/// render style's shader nodes. It finds the .glb next to itself, so the pair can be moved;
/// the .blend goes to the path after `--`, or next to the script.
fn write_blender_script(glb_path: &Path, py_path: &Path, scene: &ExportSceneData) -> Result<()> {
    let glb_abs = fs::canonicalize(glb_path).unwrap_or_else(|_| glb_path.to_path_buf());
    let glb_name = glb_path.file_name().and_then(|n| n.to_str()).unwrap_or("scene.glb");
    let blend_name = format!(
        "{}.blend",
        glb_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("scene")
            .trim_end_matches("_for_blender")
    );
    let cam_eye = y_up_to_blender(scene.camera_eye);
    let cam_tgt = y_up_to_blender(scene.camera_target);
    let fov_rad = scene.fov_deg.clamp(15.0, 120.0).to_radians();
    let mut lights_py = String::new();
    for (name, dir, color, strength) in scene_lights(scene) {
        let d = y_up_to_blender(dir.to_array());
        lights_py.push_str(&format!(
            "add_sun({name:?}, ({:.5}, {:.5}, {:.5}), ({:.4}, {:.4}, {:.4}), {:.3})\n",
            d[0], d[1], d[2], color[0], color[1], color[2], strength
        ));
    }
    let lin = |c: [f32; 3]| c.map(|v| srgb_to_linear(v.clamp(0.0, 1.0)));
    let (top, hor, grd) = (lin(scene.sky_top), lin(scene.sky_horizon), lin(scene.ground_color));

    let script = format!(
        r#"# Builds a .blend from the Sky Kid Studio export next to this script.
# Run it from Blender's Scripting tab (Run Script) or: blender --background --python <this file>
import math
import os
import sys
import bpy
from mathutils import Vector

HERE = os.path.dirname(os.path.abspath(__file__)) if '__file__' in globals() else ''
GLB = os.path.join(HERE, {glb_name})
if not os.path.isfile(GLB):
    GLB = {glb_abs}
args = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
OUT = args[0] if args else os.path.join(HERE or os.path.dirname(GLB), {blend_name})

bpy.ops.wm.read_factory_settings(use_empty=True)
result = bpy.ops.import_scene.gltf(filepath=GLB)
if 'FINISHED' not in result:
    raise RuntimeError('glTF import failed: %s' % (result,))

scene = bpy.context.scene
for eng in ('BLENDER_EEVEE', 'BLENDER_EEVEE_NEXT'):
    try:
        scene.render.engine = eng
        break
    except Exception:
        pass
scene.unit_settings.system = 'METRIC'
scene.unit_settings.scale_length = 1.0
# The app shows colours as they are, without a filmic curve.
try:
    scene.view_settings.view_transform = 'Standard'
    scene.view_settings.look = 'None'
except Exception:
    pass

# The script builds its own camera rig and lights; drop any that came with the import.
for obj in list(scene.objects):
    if obj.type in ('CAMERA', 'LIGHT'):
        bpy.data.objects.remove(obj, do_unlink=True)

tgt_empty = bpy.data.objects.new('SkyCameraTarget', None)
tgt_empty.location = ({tgt_x:.5}, {tgt_y:.5}, {tgt_z:.5})
scene.collection.objects.link(tgt_empty)

cam_data = bpy.data.cameras.new('SkyStudioCamera')
# The app's field of view is vertical: fit the sensor to the height so it matches.
cam_data.sensor_fit = 'VERTICAL'
cam_data.lens_unit = 'FOV'
cam_data.angle_y = {fov_rad:.6}
cam_data.clip_start = 0.05
cam_data.clip_end = 500.0
cam_obj = bpy.data.objects.new('SkyStudioCamera', cam_data)
cam_obj.location = ({eye_x:.5}, {eye_y:.5}, {eye_z:.5})
scene.collection.objects.link(cam_obj)
track = cam_obj.constraints.new(type='TRACK_TO')
track.target = tgt_empty
track.track_axis = 'TRACK_NEGATIVE_Z'
track.up_axis = 'UP_Y'
scene.camera = cam_obj

def add_sun(name, toward, color, energy):
    data = bpy.data.lights.new(name, type='SUN')
    data.color = color
    data.energy = energy
    data.angle = math.radians(8.0)
    obj = bpy.data.objects.new(name, data)
    # A sun shines down its local -Z: point +Z at the light.
    obj.rotation_euler = Vector(toward).normalized().to_track_quat('Z', 'Y').to_euler()
    scene.collection.objects.link(obj)

{lights_py}
# World: the preset's sky gradient (linear colours)
world = bpy.data.worlds.new('SkyStudioWorld')
scene.world = world
if world.node_tree is None:
    world.use_nodes = True
wnodes = world.node_tree.nodes
wlinks = world.node_tree.links
wnodes.clear()
wout = wnodes.new('ShaderNodeOutputWorld')
wbg = wnodes.new('ShaderNodeBackground')
wbg.inputs['Strength'].default_value = 1.0
wcoord = wnodes.new('ShaderNodeTexCoord')
wsep = wnodes.new('ShaderNodeSeparateXYZ')
wmap = wnodes.new('ShaderNodeMapRange')
wmap.inputs['From Min'].default_value = -0.35
wmap.inputs['From Max'].default_value = 0.75
wramp = wnodes.new('ShaderNodeValToRGB')
wramp.color_ramp.elements[0].position = 0.0
wramp.color_ramp.elements[0].color = ({grd_r:.4}, {grd_g:.4}, {grd_b:.4}, 1.0)
mid = wramp.color_ramp.elements.new(0.42)
mid.color = ({hor_r:.4}, {hor_g:.4}, {hor_b:.4}, 1.0)
wramp.color_ramp.elements[-1].position = 1.0
wramp.color_ramp.elements[-1].color = ({top_r:.4}, {top_g:.4}, {top_b:.4}, 1.0)
wlinks.new(wcoord.outputs['Generated'], wsep.inputs['Vector'])
wlinks.new(wsep.outputs['Z'], wmap.inputs['Value'])
wlinks.new(wmap.outputs['Result'], wramp.inputs['Fac'])
wlinks.new(wramp.outputs['Color'], wbg.inputs['Color'])
wlinks.new(wbg.outputs['Background'], wout.inputs['Surface'])
"#,
        glb_name = py_str(glb_name),
        glb_abs = py_str(&glb_abs.display().to_string()),
        blend_name = py_str(&blend_name),
        eye_x = cam_eye[0],
        eye_y = cam_eye[1],
        eye_z = cam_eye[2],
        tgt_x = cam_tgt[0],
        tgt_y = cam_tgt[1],
        tgt_z = cam_tgt[2],
        fov_rad = fov_rad,
        lights_py = lights_py,
        top_r = top[0],
        top_g = top[1],
        top_b = top[2],
        hor_r = hor[0],
        hor_g = hor[1],
        hor_b = hor[2],
        grd_r = grd[0],
        grd_g = grd[1],
        grd_b = grd[2],
    );
    let style = format!(
        r#"
# Render style {style_name} (id {style_id}) as shader nodes
STYLE_ID = {style_id}
"#,
        style_id = scene.render_style_id,
        style_name = scene.render_style_name.replace('\n', " "),
    );
    let tail = r#"
for scr in bpy.data.screens:
    for area in scr.areas:
        if area.type == 'VIEW_3D':
            for sp in area.spaces:
                if sp.type == 'VIEW_3D':
                    sp.shading.type = 'RENDERED'
                    if hasattr(sp, 'region_3d') and sp.region_3d:
                        sp.region_3d.view_perspective = 'CAMERA'

bpy.ops.wm.save_as_mainfile(filepath=OUT, check_existing=False)
print('Saved', OUT)
"#;
    fs::write(py_path, script + &style + BLENDER_STYLE_NODES + tail)?;
    Ok(())
}

/// The render style as shader nodes, after `STYLE_ID` is set.
const BLENDER_STYLE_NODES: &str = r#"# Styles drawn with outlines in the app get Freestyle lines.
if STYLE_ID in (2, 3, 5, 6):
    scene.render.use_freestyle = True
    try:
        scene.view_layers[0].freestyle_settings.linesets[0].linestyle.thickness = 2.0 if STYLE_ID == 3 else 1.2
    except Exception:
        pass

def ramp_lit(nodes, links, albedo, stops, constant):
    diff = nodes.new('ShaderNodeBsdfDiffuse')
    s2rgb = nodes.new('ShaderNodeShaderToRGB')
    links.new(diff.outputs['BSDF'], s2rgb.inputs['Shader'])
    ramp = nodes.new('ShaderNodeValToRGB')
    if constant:
        ramp.color_ramp.interpolation = 'CONSTANT'
    ramp.color_ramp.elements[0].position = stops[0][0]
    ramp.color_ramp.elements[0].color = stops[0][1]
    ramp.color_ramp.elements[-1].position = stops[-1][0]
    ramp.color_ramp.elements[-1].color = stops[-1][1]
    for pos, col in stops[1:-1]:
        ramp.color_ramp.elements.new(pos).color = col
    links.new(s2rgb.outputs['Color'], ramp.inputs['Fac'])
    mul = nodes.new('ShaderNodeMix')
    mul.data_type = 'RGBA'
    mul.blend_type = 'MULTIPLY'
    mul.inputs['Factor'].default_value = 1.0
    links.new(albedo, mul.inputs[6])
    links.new(ramp.outputs['Color'], mul.inputs[7])
    return mul.outputs[2]

def apply_sky_style_nodes(mat):
    if not mat or mat.node_tree is None:
        return
    mat.use_backface_culling = False
    nt = mat.node_tree
    nodes = nt.nodes
    links = nt.links
    out_node = next((n for n in nodes if n.type == 'OUTPUT_MATERIAL'), None)
    princ = next((n for n in nodes if n.type == 'BSDF_PRINCIPLED'), None)
    if not out_node or not princ:
        return
    if STYLE_ID == 9:
        for l in list(princ.inputs['Base Color'].links):
            links.remove(l)
        princ.inputs['Base Color'].default_value = (0.70, 0.62, 0.56, 1.0)
        princ.inputs['Roughness'].default_value = 0.62
        princ.inputs['Metallic'].default_value = 0.0
        return
    if STYLE_ID in (0, 1):
        if STYLE_ID == 1:
            princ.inputs['Roughness'].default_value = 0.5
        return
    albedo = None
    if princ.inputs['Base Color'].is_linked:
        albedo = princ.inputs['Base Color'].links[0].from_socket
    else:
        rgb = nodes.new('ShaderNodeRGB')
        rgb.outputs['Color'].default_value = tuple(princ.inputs['Base Color'].default_value)
        albedo = rgb.outputs['Color']
    if STYLE_ID in (5, 7):
        bw = nodes.new('ShaderNodeRGBToBW')
        links.new(albedo, bw.inputs['Color'])
        albedo = bw.outputs['Val']
    if STYLE_ID in (2, 3, 6):
        col = ramp_lit(nodes, links, albedo, [(0.3, (0.45, 0.47, 0.65, 1.0)), (0.32, (1.08, 1.05, 1.0, 1.0))], True)
    elif STYLE_ID == 7:
        col = ramp_lit(nodes, links, albedo, [(0.25, (0.04, 0.04, 0.04, 1.0)), (0.4, (1.0, 1.0, 1.0, 1.0))], False)
    elif STYLE_ID == 5:
        col = ramp_lit(nodes, links, albedo, [(0.1, (0.55, 0.55, 0.56, 1.0)), (0.6, (1.1, 1.1, 1.08, 1.0))], False)
    elif STYLE_ID == 8:
        col = ramp_lit(nodes, links, albedo, [(0.0, (0.62, 0.6, 0.75, 1.0)), (0.8, (1.15, 1.08, 1.05, 1.0))], False)
    else:
        col = ramp_lit(nodes, links, albedo, [(0.05, (0.6, 0.66, 0.82, 1.0)), (0.75, (1.08, 1.0, 0.9, 1.0))], False)
    emit = nodes.new('ShaderNodeEmission')
    emit.inputs['Strength'].default_value = 1.0
    links.new(col, emit.inputs['Color'])
    surface = emit.outputs['Emission']
    # Keep the holes and see-through parts the texture's alpha gives.
    if princ.inputs['Alpha'].is_linked:
        clear = nodes.new('ShaderNodeBsdfTransparent')
        mix = nodes.new('ShaderNodeMixShader')
        links.new(princ.inputs['Alpha'].links[0].from_socket, mix.inputs['Fac'])
        links.new(clear.outputs['BSDF'], mix.inputs[1])
        links.new(surface, mix.inputs[2])
        surface = mix.outputs['Shader']
    links.new(surface, out_node.inputs['Surface'])

for m in bpy.data.materials:
    apply_sky_style_nodes(m)

"#;

fn write_obj_mtl(
    scene: &ExportSceneData,
    obj_path: &Path,
    mtl_path: &Path,
    tex_map: &HashMap<String, String>,
) -> Result<()> {
    let mtl_filename = mtl_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("materials.mtl");
    let mut obj = BufWriter::new(File::create(obj_path)?);
    let mut mtl = BufWriter::new(File::create(mtl_path)?);
    writeln!(obj, "# Exported from Sky Kid Studio")?;
    writeln!(obj, "mtllib {mtl_filename}")?;

    let mut v_off = 1usize;
    let mut vt_off = 1usize;
    let mut vn_off = 1usize;

    for (idx, mesh) in scene.meshes.iter().enumerate() {
        let mat_name = format!("mat_{idx}_{}", safe_file_stem(&mesh.name));
        writeln!(mtl, "newmtl {mat_name}")?;
        writeln!(
            mtl,
            "Kd {:.5} {:.5} {:.5}",
            mesh.base_color_rgba[0], mesh.base_color_rgba[1], mesh.base_color_rgba[2]
        )?;
        writeln!(mtl, "Ka 0.15 0.15 0.15")?;
        writeln!(mtl, "Ks 0.10 0.10 0.10")?;
        writeln!(mtl, "Ns 32.0")?;
        if let Some(rel) = tex_map.get(&tex_key(mesh)) {
            writeln!(mtl, "map_Kd {rel}")?;
            if mesh.alpha != ExportAlpha::Opaque {
                writeln!(mtl, "map_d {rel}")?;
            }
        }
        writeln!(mtl)?;

        writeln!(obj, "o {}_{idx}", safe_file_stem(&mesh.name))?;
        writeln!(obj, "usemtl {mat_name}")?;
        for p in &mesh.positions {
            writeln!(obj, "v {:.6} {:.6} {:.6}", p[0], p[1], p[2])?;
        }
        for uv in &mesh.uvs {
            writeln!(obj, "vt {:.6} {:.6}", uv[0], 1.0 - uv[1])?;
        }
        for n in &mesh.normals {
            writeln!(obj, "vn {:.6} {:.6} {:.6}", n[0], n[1], n[2])?;
        }
        let has_uv = mesh.uvs.len() == mesh.positions.len();
        let has_n = mesh.normals.len() == mesh.positions.len();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;
            let fmt_v = |i: usize| -> String {
                match (has_uv, has_n) {
                    (true, true) => format!("{}/{}/{}", v_off + i, vt_off + i, vn_off + i),
                    (true, false) => format!("{}/{}", v_off + i, vt_off + i),
                    (false, true) => format!("{}//{}", v_off + i, vn_off + i),
                    (false, false) => format!("{}", v_off + i),
                }
            };
            writeln!(obj, "f {} {} {}", fmt_v(a), fmt_v(b), fmt_v(c))?;
        }
        v_off += mesh.positions.len();
        vt_off += mesh.uvs.len();
        vn_off += mesh.normals.len();
    }
    obj.flush()?;
    mtl.flush()?;
    Ok(())
}

// =========================================================================
// glTF 2.0 Binary (.glb)
// =========================================================================

/// Bone transforms for a skeleton (already in export space): `(local, global)` per bone, where each
/// local is a clean translation/rotation/scale and the globals are rebuilt from those, so a
/// bind pose computed from the globals matches the hierarchy exactly.
fn skeleton_transforms(skel: &ExportSkeleton) -> Vec<(Vec3, Quat, Vec3, Mat4)> {
    let world: Vec<Mat4> = skel.bones.iter().map(|b| b.world_matrix).collect();
    let mut out: Vec<(Vec3, Quat, Vec3, Mat4)> = Vec::with_capacity(world.len());
    for (i, b) in skel.bones.iter().enumerate() {
        let parent = (b.parent >= 0 && (b.parent as usize) < i).then_some(b.parent as usize);
        let local = match parent {
            Some(p) => world[p].inverse() * world[i],
            None => world[i],
        };
        let (scale, rot, trans) = local.to_scale_rotation_translation();
        let scale = Vec3::new(
            if scale.x.is_finite() && scale.x.abs() > 1e-6 { scale.x } else { 1.0 },
            if scale.y.is_finite() && scale.y.abs() > 1e-6 { scale.y } else { 1.0 },
            if scale.z.is_finite() && scale.z.abs() > 1e-6 { scale.z } else { 1.0 },
        );
        let rot = rot.normalize();
        let clean = Mat4::from_scale_rotation_translation(scale, rot, trans);
        let global = match parent {
            Some(p) => out[p].3 * clean,
            None => clean,
        };
        out.push((trans, rot, scale, global));
    }
    out
}

fn write_glb(scene: &ExportSceneData, glb_path: &Path, embed_textures: bool) -> Result<()> {
    write_glb_opts(scene, glb_path, embed_textures, true)
}

/// `with_lights`: include the key/fill/rim lights (the Blender bundle makes its own).
fn write_glb_opts(scene: &ExportSceneData, glb_path: &Path, embed_textures: bool, with_lights: bool) -> Result<()> {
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
    let mut gltf_meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let mut skins: Vec<serde_json::Value> = Vec::new();
    let mut skin_of_skeleton: Vec<Option<usize>> = Vec::new();
    let mut root_children: Vec<usize> = Vec::new();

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
                textures.push(serde_json::json!({ "sampler": 0, "source": img_idx }));
                tex_idx_by_name.insert(mesh.diffuse_tex_name.clone(), tex_idx);
            }
        }
    }

    // Armatures: one joint hierarchy and skin per kid. Skinned meshes are stored posed, so the
    // rest pose is the pose on screen and moving a bone deforms them.
    for skel in &scene.skeletons {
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

        let mat_idx = materials.len();
        let (rough, metal, emit) = style_surface(scene.render_style_id);
        let tint = mesh.base_color_rgba;
        let mut pbr = serde_json::Map::new();
        if let Some(&t_idx) = tex_idx_by_name.get(&mesh.diffuse_tex_name) {
            pbr.insert("baseColorTexture".into(), serde_json::json!({ "index": t_idx }));
        }
        pbr.insert("baseColorFactor".into(), serde_json::json!(tint));
        pbr.insert("metallicFactor".into(), serde_json::json!(metal));
        pbr.insert("roughnessFactor".into(), serde_json::json!(rough));
        let mut material = serde_json::json!({
            "name": format!("Mat_{idx}_{}", mesh.name),
            "pbrMetallicRoughness": pbr,
            "emissiveFactor": [tint[0] * emit[0], tint[1] * emit[1], tint[2] * emit[2]],
            "doubleSided": true,
            "extras": {
                "renderStyle": scene.render_style_name,
                "renderStyleId": scene.render_style_id
            }
        });
        match mesh.alpha {
            ExportAlpha::Opaque => {}
            ExportAlpha::Mask(cutoff) => {
                material["alphaMode"] = serde_json::json!("MASK");
                material["alphaCutoff"] = serde_json::json!(cutoff);
            }
            ExportAlpha::Blend => material["alphaMode"] = serde_json::json!("BLEND"),
        }
        materials.push(material);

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
        "name": "SkyStudioCamera",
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
        "asset": { "version": "2.0", "generator": "Sky Kid Studio" },
        "scene": 0,
        "scenes": [{ "name": "SkyKidScene", "nodes": root_children }],
        "nodes": nodes,
        "meshes": gltf_meshes,
        "materials": materials,
        "cameras": [{
            "name": "SkyStudioCamera",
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
    if !lights_json.is_empty() {
        root["extensionsUsed"] = serde_json::json!(["KHR_lights_punctual"]);
        root["extensions"] = serde_json::json!({ "KHR_lights_punctual": { "lights": lights_json } });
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

/// Key, fill and rim as `(name, direction toward the light, linear colour, strength)`.
/// Strength is Blender's sun strength (W/m²); glTF stores it ×683 as lux, FBX ×100.
fn scene_lights(scene: &ExportSceneData) -> Vec<(&'static str, Vec3, [f32; 3], f32)> {
    let key = Vec3::from(scene.sun_dir).normalize_or(Vec3::Y);
    let fill = (Vec3::Y * 0.7 - key).normalize_or(Vec3::Y);
    let (key_col, key_k) = linear_color_and_strength(scene.sun_color);
    let (fill_col, _) = linear_color_and_strength(scene.sky_horizon);
    let mut lights = vec![("KeyLight", key, key_col, 3.2 * key_k), ("FillLight", fill, fill_col, 0.8)];
    let rim = scene.rim_color;
    let rim_peak = rim[0].max(rim[1]).max(rim[2]);
    if rim_peak > 1e-3 {
        let (rim_col, _) = linear_color_and_strength(rim.map(|c| c / rim_peak));
        lights.push(("RimLight", Vec3::from(scene.rim_dir).normalize_or(Vec3::Z), rim_col, 2.4 * rim_peak));
    }
    lights
}

/// Blender's sun strength as glTF lux (what Blender's glTF exporter and importer use).
const GLTF_LUX_PER_SUN_STRENGTH: f32 = 683.0;

// =========================================================================
// Binary FBX 7.4 ("Kaydara FBX binary  \x00\x1a\x00")
// =========================================================================

#[derive(Clone)]
enum FbxProp {
    I32(i32),
    I64(i64),
    F64(f64),
    Str(String),
    Raw(Vec<u8>),
    ArrI32(Vec<i32>),
    ArrF64(Vec<f64>),
}

struct FbxNode {
    name: String,
    props: Vec<FbxProp>,
    children: Vec<FbxNode>,
}

impl FbxNode {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            props: Vec::new(),
            children: Vec::new(),
        }
    }
    fn p_str(mut self, s: &str) -> Self {
        self.props.push(FbxProp::Str(s.to_string()));
        self
    }
    fn p_raw(mut self, r: Vec<u8>) -> Self {
        self.props.push(FbxProp::Raw(r));
        self
    }
    fn p_i32(mut self, v: i32) -> Self {
        self.props.push(FbxProp::I32(v));
        self
    }
    fn p_i64(mut self, v: i64) -> Self {
        self.props.push(FbxProp::I64(v));
        self
    }
    fn p_f64(mut self, v: f64) -> Self {
        self.props.push(FbxProp::F64(v));
        self
    }
    fn p_arr_i32(mut self, a: Vec<i32>) -> Self {
        self.props.push(FbxProp::ArrI32(a));
        self
    }
    fn p_arr_f64(mut self, a: Vec<f64>) -> Self {
        self.props.push(FbxProp::ArrF64(a));
        self
    }
    fn child(mut self, c: FbxNode) -> Self {
        self.children.push(c);
        self
    }

    fn write_to(&self, buf: &mut Vec<u8>) {
        let header_pos = buf.len();
        buf.extend_from_slice(&[0u8; 13]); // end_offset(4), num_props(4), prop_list_len(4), name_len(1)
        let name_bytes = self.name.as_bytes();
        buf[header_pos + 12] = name_bytes.len() as u8;
        buf.extend_from_slice(name_bytes);

        let props_start = buf.len();
        for p in &self.props {
            match p {
                FbxProp::I32(v) => {
                    buf.push(b'I');
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FbxProp::I64(v) => {
                    buf.push(b'L');
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FbxProp::F64(v) => {
                    buf.push(b'D');
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                FbxProp::Str(s) => {
                    buf.push(b'S');
                    let sb = s.as_bytes();
                    buf.extend_from_slice(&(sb.len() as u32).to_le_bytes());
                    buf.extend_from_slice(sb);
                }
                FbxProp::Raw(r) => {
                    buf.push(b'R');
                    buf.extend_from_slice(&(r.len() as u32).to_le_bytes());
                    buf.extend_from_slice(r);
                }
                FbxProp::ArrI32(arr) => {
                    buf.push(b'i');
                    buf.extend_from_slice(&(arr.len() as u32).to_le_bytes());
                    buf.extend_from_slice(&0u32.to_le_bytes()); // uncompressed
                    buf.extend_from_slice(&((arr.len() * 4) as u32).to_le_bytes());
                    for &v in arr {
                        buf.extend_from_slice(&v.to_le_bytes());
                    }
                }
                FbxProp::ArrF64(arr) => {
                    buf.push(b'd');
                    buf.extend_from_slice(&(arr.len() as u32).to_le_bytes());
                    buf.extend_from_slice(&0u32.to_le_bytes()); // uncompressed
                    buf.extend_from_slice(&((arr.len() * 8) as u32).to_le_bytes());
                    for &v in arr {
                        buf.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        let prop_list_len = (buf.len() - props_start) as u32;
        for ch in &self.children {
            ch.write_to(buf);
        }
        if !self.children.is_empty() {
            buf.extend_from_slice(&[0u8; 13]);
        }
        let end_offset = buf.len() as u32;
        buf[header_pos..header_pos + 4].copy_from_slice(&end_offset.to_le_bytes());
        buf[header_pos + 4..header_pos + 8].copy_from_slice(&(self.props.len() as u32).to_le_bytes());
        buf[header_pos + 8..header_pos + 12].copy_from_slice(&prop_list_len.to_le_bytes());
    }
}

/// Column-major 4x4 for FBX matrix properties.
fn mat_f64(m: Mat4) -> Vec<f64> {
    m.to_cols_array().iter().map(|&v| v as f64).collect()
}

/// A Model node with local translation, rotation (FBX's default XYZ order: X applied first)
/// and scale.
fn fbx_model(id: i64, name: &str, kind: &str, t: Vec3, r: Quat, s: Vec3) -> FbxNode {
    let (rz, ry, rx) = r.to_euler(glam::EulerRot::ZYX);
    let vec_p = |prop: &str, v: [f64; 3]| {
        FbxNode::new("P")
            .p_str(prop)
            .p_str(prop)
            .p_str("")
            .p_str("A")
            .p_f64(v[0])
            .p_f64(v[1])
            .p_f64(v[2])
    };
    FbxNode::new("Model")
        .p_i64(id)
        .p_str(&format!("{name}\x00\x01Model"))
        .p_str(kind)
        .child(FbxNode::new("Version").p_i32(232))
        .child(
            FbxNode::new("Properties70")
                .child(vec_p("Lcl Translation", [t.x as f64, t.y as f64, t.z as f64]))
                .child(vec_p(
                    "Lcl Rotation",
                    [rx.to_degrees() as f64, ry.to_degrees() as f64, rz.to_degrees() as f64],
                ))
                .child(vec_p("Lcl Scaling", [s.x as f64, s.y as f64, s.z as f64])),
        )
        .child(FbxNode::new("Shading").p_i32(1))
        .child(FbxNode::new("Culling").p_str("CullingOff"))
}

fn write_fbx_binary(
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
        .child(FbxNode::new("Creator").p_str("Sky Kid Studio"))
        .child(
            FbxNode::new("SceneInfo")
                .p_str("GlobalInfo::SceneInfo")
                .p_str("UserData")
                .child(FbxNode::new("Type").p_str("UserData"))
                .child(FbxNode::new("Version").p_i32(100))
                .child(
                    FbxNode::new("MetaData")
                        .child(FbxNode::new("Version").p_i32(100))
                        .child(FbxNode::new("Title").p_str("Sky Kid Studio Scene"))
                        .child(FbxNode::new("Subject").p_str("Sky Avatar Export"))
                        .child(FbxNode::new("Author").p_str("Sky Kid Studio"))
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
    let creator_node = FbxNode::new("Creator").p_str("Sky Kid Studio");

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

// =========================================================================
// COLLADA 1.4.1 (.dae)
// =========================================================================

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Turn arbitrary text into a valid XML NCName for COLLADA `id`/`sid` attributes.
fn xml_id(prefix: &str, s: &str) -> String {
    let mut out = String::with_capacity(prefix.len() + s.len());
    out.push_str(prefix);
    for c in s.chars() {
        out.push(if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
            c
        } else {
            '_'
        });
    }
    if !out.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        out.insert(0, '_');
    }
    out
}

fn write_collada_dae(
    scene: &ExportSceneData,
    dae_path: &Path,
    tex_map: &HashMap<String, String>,
) -> Result<()> {
    let mut f = BufWriter::new(File::create(dae_path)?);
    writeln!(f, r#"<?xml version="1.0" encoding="utf-8"?>"#)?;
    writeln!(f, r#"<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">"#)?;
    writeln!(
        f,
        "  <asset><contributor><authoring_tool>Sky Kid Studio</authoring_tool></contributor>\
         <created>1970-01-01T00:00:00</created><modified>1970-01-01T00:00:00</modified>\
         <unit name=\"meter\" meter=\"1\"/><up_axis>Y_UP</up_axis></asset>"
    )?;

    // Stable, collision-free image ids per texture name.
    let mut tex_names: Vec<&String> = tex_map.keys().collect();
    tex_names.sort();
    let image_id: HashMap<&str, String> = tex_names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), xml_id(&format!("img{i}_"), name)))
        .collect();

    writeln!(f, "  <library_images>")?;
    for name in &tex_names {
        writeln!(
            f,
            "    <image id=\"{id}\" name=\"{id}\"><init_from>{}</init_from></image>",
            xml_escape(&tex_map[*name]),
            id = image_id[name.as_str()]
        )?;
    }
    writeln!(f, "  </library_images>")?;

    let exported = |mesh: &ExportMesh| !mesh.positions.is_empty() && !mesh.indices.is_empty();

    writeln!(f, "  <library_effects>")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        writeln!(f, "    <effect id=\"fx_{idx}\"><profile_COMMON>")?;
        let img = image_id.get(tex_key(mesh).as_str());
        if let Some(img) = img {
            writeln!(
                f,
                "      <newparam sid=\"surf_{idx}\"><surface type=\"2D\"><init_from>{img}</init_from></surface></newparam>"
            )?;
            writeln!(
                f,
                "      <newparam sid=\"samp_{idx}\"><sampler2D><source>surf_{idx}</source></sampler2D></newparam>"
            )?;
        }
        writeln!(f, "      <technique sid=\"common\"><lambert><diffuse>")?;
        if img.is_some() {
            writeln!(f, "        <texture texture=\"samp_{idx}\" texcoord=\"UVMap\"/>")?;
        } else {
            writeln!(
                f,
                "        <color sid=\"diffuse\">{:.4} {:.4} {:.4} 1.0</color>",
                mesh.base_color_rgba[0], mesh.base_color_rgba[1], mesh.base_color_rgba[2]
            )?;
        }
        writeln!(f, "      </diffuse></lambert></technique>")?;
        writeln!(f, "    </profile_COMMON></effect>")?;
    }
    writeln!(f, "  </library_effects>")?;

    writeln!(f, "  <library_materials>")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        let mname = xml_escape(&mesh.name);
        writeln!(
            f,
            "    <material id=\"mat_{idx}\" name=\"{mname}\"><instance_effect url=\"#fx_{idx}\"/></material>"
        )?;
    }
    writeln!(f, "  </library_materials>")?;

    writeln!(f, "  <library_geometries>")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        let n = mesh.positions.len();
        let has_n = mesh.normals.len() == n;
        let has_uv = mesh.uvs.len() == n;
        let gname = xml_escape(&mesh.name);
        writeln!(f, "    <geometry id=\"geom_{idx}\" name=\"{gname}\"><mesh>")?;
        write!(f, "      <source id=\"pos_{idx}\"><float_array id=\"pos_arr_{idx}\" count=\"{}\">", n * 3)?;
        for p in &mesh.positions {
            write!(f, "{:.6} {:.6} {:.6} ", p[0], p[1], p[2])?;
        }
        writeln!(f, "</float_array><technique_common><accessor source=\"#pos_arr_{idx}\" count=\"{n}\" stride=\"3\"><param name=\"X\" type=\"float\"/><param name=\"Y\" type=\"float\"/><param name=\"Z\" type=\"float\"/></accessor></technique_common></source>")?;
        if has_n {
            write!(f, "      <source id=\"nrm_{idx}\"><float_array id=\"nrm_arr_{idx}\" count=\"{}\">", n * 3)?;
            for v in &mesh.normals {
                write!(f, "{:.5} {:.5} {:.5} ", v[0], v[1], v[2])?;
            }
            writeln!(f, "</float_array><technique_common><accessor source=\"#nrm_arr_{idx}\" count=\"{n}\" stride=\"3\"><param name=\"X\" type=\"float\"/><param name=\"Y\" type=\"float\"/><param name=\"Z\" type=\"float\"/></accessor></technique_common></source>")?;
        }
        if has_uv {
            write!(f, "      <source id=\"uv_{idx}\"><float_array id=\"uv_arr_{idx}\" count=\"{}\">", n * 2)?;
            for uv in &mesh.uvs {
                // COLLADA, like OBJ, puts the texture origin at the bottom-left.
                write!(f, "{:.6} {:.6} ", uv[0], 1.0 - uv[1])?;
            }
            writeln!(f, "</float_array><technique_common><accessor source=\"#uv_arr_{idx}\" count=\"{n}\" stride=\"2\"><param name=\"S\" type=\"float\"/><param name=\"T\" type=\"float\"/></accessor></technique_common></source>")?;
        }
        writeln!(f, "      <vertices id=\"verts_{idx}\"><input semantic=\"POSITION\" source=\"#pos_{idx}\"/></vertices>")?;
        write!(f, "      <triangles count=\"{}\" material=\"mat_{idx}\"><input semantic=\"VERTEX\" source=\"#verts_{idx}\" offset=\"0\"/>", mesh.indices.len() / 3)?;
        if has_n {
            write!(f, "<input semantic=\"NORMAL\" source=\"#nrm_{idx}\" offset=\"0\"/>")?;
        }
        if has_uv {
            write!(f, "<input semantic=\"TEXCOORD\" source=\"#uv_{idx}\" offset=\"0\" set=\"0\"/>")?;
        }
        write!(f, "<p>")?;
        for &ix in &mesh.indices[..mesh.indices.len() / 3 * 3] {
            write!(f, "{ix} ")?;
        }
        writeln!(f, "</p></triangles></mesh></geometry>")?;
    }
    writeln!(f, "  </library_geometries>")?;

    writeln!(f, "  <library_visual_scenes><visual_scene id=\"Scene\" name=\"Scene\">")?;
    for (idx, mesh) in scene.meshes.iter().enumerate() {
        if !exported(mesh) {
            continue;
        }
        let nname = xml_escape(&mesh.name);
        writeln!(
            f,
            "    <node id=\"node_{idx}\" name=\"{nname}\" type=\"NODE\"><instance_geometry url=\"#geom_{idx}\"><bind_material><technique_common>\
             <instance_material symbol=\"mat_{idx}\" target=\"#mat_{idx}\"><bind_vertex_input semantic=\"UVMap\" input_semantic=\"TEXCOORD\" input_set=\"0\"/></instance_material>\
             </technique_common></bind_material></instance_geometry></node>"
        )?;
    }
    writeln!(f, "  </visual_scene></library_visual_scenes>")?;
    writeln!(f, "  <scene><instance_visual_scene url=\"#Scene\"/></scene>")?;
    writeln!(f, "</COLLADA>")?;
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn save_pick_settles_name_and_type() {
        let fbx = ExportFormat::FbxBinary;
        let glb = ExportFormat::Glb;
        // Untouched name, type picked in the dialog: the type wins and renames the file.
        assert_eq!(
            resolve_save_pick(PathBuf::from("/out/kid.fbx"), Some(glb), fbx),
            (PathBuf::from("/out/kid.glb"), glb)
        );
        // A typed extension for another format wins over the filter left at its default.
        assert_eq!(
            resolve_save_pick(PathBuf::from("/out/kid.dae"), Some(fbx), fbx),
            (PathBuf::from("/out/kid.dae"), ExportFormat::ColladaDae)
        );
        // No extension, no filter report: the offered format is appended.
        assert_eq!(
            resolve_save_pick(PathBuf::from("/out/kid.v2"), None, fbx),
            (PathBuf::from("/out/kid.v2.fbx"), fbx)
        );
        assert_eq!(
            resolve_save_pick(PathBuf::from("/out/kid.obj"), None, fbx),
            (PathBuf::from("/out/kid.obj"), ExportFormat::ObjMtl)
        );
    }
    use crate::scene::ExportMesh;

    #[test]
    fn export_all_3d_formats_produce_valid_outputs() {
        let tmp = PathBuf::from("target/test_export_tmp");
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
        write_glb(&scene, &glb_p, false).unwrap();
        let glb = fs::read(&glb_p).unwrap();
        assert_eq!(&glb[0..4], b"glTF");
        assert!(glb.windows(9).any(|w| w == b"\"cameras\""));

        let fbx_p = tmp.join("test.fbx");
        write_fbx_binary(&scene, &fbx_p, &HashMap::new()).unwrap();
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
        write_obj_mtl(&scene, &obj_p, &mtl_p, &HashMap::new()).unwrap();
        assert!(fs::read_to_string(&obj_p).unwrap().contains("f 1/1/1 2/2/2 3/3/3"));

        let obj_text = fs::read_to_string(&obj_p).unwrap();
        assert!(
            obj_text.contains("v -1.000000 0.000000 -0.000000") || obj_text.contains("v -1.000000 0.000000 0.000000"),
            "OBJ positions must use EXPORT_SCALE like FBX/GLB (and face +Z)"
        );

        let dae_p = tmp.join("test.dae");
        write_collada_dae(&scene, &dae_p, &HashMap::new()).unwrap();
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
        write_collada_dae(&textured, &dae_tex_p, &tex_map).unwrap();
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
    fn save_pick_never_replaces_a_file_the_dialog_did_not_name() {
        let tmp = PathBuf::from("target/test_export_pick_tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("My Kid.fbx"), b"old").unwrap();
        // The dialog returned "My Kid" (no extension); "My Kid.fbx" exists and was never
        // offered for overwrite, so a free name is chosen.
        let (path, _) = resolve_save_pick(tmp.join("My Kid"), None, ExportFormat::FbxBinary);
        assert_eq!(path, tmp.join("My Kid (2).fbx"));
        // A name the dialog confirmed itself is kept.
        let (path, _) = resolve_save_pick(tmp.join("My Kid.fbx"), None, ExportFormat::FbxBinary);
        assert_eq!(path, tmp.join("My Kid.fbx"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn obj_material_library_has_no_spaces() {
        let tmp = PathBuf::from("target/test_export_obj_tmp");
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
                    crate::scene::ExportBone {
                        name: "Root".into(),
                        parent: -1,
                        world_matrix: kid,
                    },
                    crate::scene::ExportBone {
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
        let tmp = std::env::current_dir().unwrap().join("target/test_export_rig_tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let scene = prepare_export_scene(&rigged_test_scene());
        let glb = tmp.join("rig.glb");
        let fbx = tmp.join("rig.fbx");
        write_glb(&scene, &glb, false).unwrap();
        write_fbx_binary(&scene, &fbx, &HashMap::new()).unwrap();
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
        let tmp = std::env::current_dir().unwrap().join("target/test_export_front tmp");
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
        let tmp = std::env::current_dir().unwrap().join("target/test_export_alpha_tmp");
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
        let tmp = std::env::current_dir().unwrap().join("target/test_export_lights_tmp");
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
        let tmp = std::env::current_dir().unwrap().join("target/test_bundle tmp");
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

        // No Blender: the script and model are left with directions.
        let r = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || None, secs(60)).unwrap();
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
        let err = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(failing.clone()), secs(60)).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("KeyError: 'Principled BSDF'") && msg.contains("kept"), "{msg}");
        assert!(!tmp.join("My Kid.blend").exists() && !tmp.join(".My Kid.blend.partial").exists());

        // A Blender that hangs is stopped.
        let hung = fake("hung blender", "exec sleep 30");
        let t0 = std::time::Instant::now();
        let err = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(hung.clone()), secs(1)).unwrap_err();
        assert!(format!("{err:#}").contains("ran longer than 1 seconds"), "{err:#}");
        assert!(t0.elapsed() < secs(10));
        fs::remove_file(&failing).unwrap();
        fs::remove_file(&hung).unwrap();

        let Some(blender) = find_blender_executable() else {
            eprintln!("SKIPPED (Blender part) blender_bundle_failures_are_reported: Blender not found");
            return;
        };
        // Twice, so a .blend is replaced without a .blend1 backup.
        for _ in 0..2 {
            let r = export_scene_with(&raw, ExportFormat::BlenderBundle, &target, false, || Some(blender.clone()), secs(600)).unwrap();
            assert_eq!(r.path, target);
            assert!(r.note.is_none());
            assert_eq!(listing(), ["My Kid.blend", "My Kid.glb"]);
        }
        assert_eq!(fs::read(tmp.join("My Kid.glb")).unwrap(), b"the user's own export");
        let _ = fs::remove_dir_all(&tmp);
    }
}

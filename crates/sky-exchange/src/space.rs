//! Places, directions and colours of the app turned into those of the files, and back.

use crate::scene::ExportSkeleton;
use glam::{Mat4, Quat, Vec3};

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
pub(crate) fn to_export_space(m: Mat4) -> Mat4 {
    let mut r = unscaled(m);
    r.w_axis = (m.w_axis.truncate() * EXPORT_SCALE).extend(1.0);
    Mat4::from_rotation_y(std::f32::consts::PI) * r
}

/// `m` with the scale and shear taken out of its axes. Sky's clips squash helper bones to
/// 1/1000 and stretch others. The exported meshes are already posed, so the rest pose does not
/// need that scale, and tools whose bones cannot hold one (Blender) would divide by it and throw
/// the vertices weighted to those bones hundreds of metres away.
pub(crate) fn unscaled(m: Mat4) -> Mat4 {
    let x = m.x_axis.truncate().normalize_or(Vec3::X);
    let y = m.y_axis.truncate();
    let y = (y - x * x.dot(y)).normalize_or(x.any_orthonormal_vector());
    let z = x.cross(y);
    Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), m.w_axis)
}

/// Y-up export space to Blender's Z-up (what Blender's glTF importer does).
pub(crate) fn y_up_to_blender(p: [f32; 3]) -> [f32; 3] {
    [p[0], -p[2], p[1]]
}

/// Bone transforms for a skeleton (already in export space): `(local, global)` per bone, where each
/// local is a clean translation/rotation/scale and the globals are rebuilt from those, so a
/// bind pose computed from the globals matches the hierarchy exactly.
pub(crate) fn skeleton_transforms(skel: &ExportSkeleton) -> Vec<(Vec3, Quat, Vec3, Mat4)> {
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

/// One channel, 0 to 1.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// One channel, 0 to 1.
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// An sRGB colour (possibly brighter than 1, strength folded in) as a linear colour with
/// its peak at most 1 and the leftover strength.
pub(crate) fn linear_color_and_strength(c: [f32; 3]) -> ([f32; 3], f32) {
    let peak = c[0].max(c[1]).max(c[2]);
    if peak <= 1e-6 {
        return ([0.0; 3], 0.0);
    }
    let scale = peak.max(1.0);
    (c.map(|v| srgb_to_linear((v / scale).max(0.0))), scale)
}

/// Bilinear, wrapping sample of an rgba8 image; `srgb` returns linear colour from sRGB texels.
pub(crate) fn sample_rgba(img: &(u32, u32, Vec<u8>), uv: [f32; 2], srgb: bool) -> [f32; 4] {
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

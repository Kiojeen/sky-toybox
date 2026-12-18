//! Dyes baked into textures.

use super::vertices::Vertices;
use crate::scene::{ExportDye, ExportMesh};
use crate::space::sample_rgba;
use data::srgb::linear_to_srgb;
use std::sync::Arc;

/// What the shader draws at a point: diffuse times tint, then the dyes through the mask.
pub(super) fn dyed_color(diffuse: &(u32, u32, Vec<u8>), tint: [f32; 4], dye: &ExportDye, uv0: [f32; 2], uv1: [f32; 2]) -> [f32; 4] {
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
pub(super) fn dye_weight(dye: &ExportDye, uv1: [f32; 2]) -> f32 {
    let m = sample_rgba(&dye.mask, uv1, false);
    (m[0] * dye.primary[3]).max(m[1] * dye.secondary[3])
}

/// Pixels per side of a dyed triangle's cell in the baked texture: as many as the mask has
/// across the triangle, within these limits.
pub(super) const DYE_CELL: std::ops::RangeInclusive<u32> = 8..=64;

/// Where each dyed triangle's cell goes: `(x, y, size)` in pixels, and the rows' total height.
/// Cells of one size share rows, biggest first.
pub(super) fn dye_cells(sizes: &[u32], width: u32, top: u32) -> (Vec<(u32, u32, u32)>, u32) {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i]));
    let mut cells = vec![(0, 0, 0); sizes.len()];
    let (mut x, mut y, mut row) = (0, top, 0);
    for i in order {
        let size = sizes[i];
        if row != size || x + size > width {
            y += row;
            x = 0;
            row = size;
        }
        cells[i] = (x, y, size);
        x += size;
    }
    (cells, y + row - top)
}

/// Ends the name of a texture made by [`bake_dye`]. Its cells sit side by side, so it must not
/// be averaged down (mip maps) like a picture.
pub(super) const DYED_SUFFIX: &str = "_Dyed";

/// Bakes an item's dyes into a texture of its own, since the mask uses a second UV set that
/// no export format mixes the app's way. The undyed triangles keep their UVs into a copy of
/// the diffuse texture at the top of the new one; each dyed triangle gets its own cell below
/// it, filled with exactly what the shader draws across that triangle.
pub(super) fn bake_dye(mesh: &mut ExportMesh) {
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
    if !dyed.contains(&true) {
        return;
    }

    // Layout: the diffuse copy (1 px border) on top, the cells in rows below.
    let (dw, dh) = (diffuse.0.max(1), diffuse.1.max(1));
    let wanted: Vec<u32> = tris
        .iter()
        .zip(&dyed)
        .filter(|(_, d)| **d)
        .map(|(t, _)| {
            let uv = t.map(|i| dye.uv1[i as usize]);
            let span = |k: usize, px: u32| {
                let (lo, hi) = uv.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
                (hi - lo) * px as f32
            };
            let need = span(0, dye.mask.0).max(span(1, dye.mask.1)).clamp(0.0, 4096.0) as u32 + 2;
            need.next_power_of_two().clamp(*DYE_CELL.start(), *DYE_CELL.end())
        })
        .collect();
    let area: u64 = wanted.iter().map(|&c| (c as u64).pow(2)).sum();
    let width = (dw + 2).max((area as f64).sqrt() as u32).max(256).next_power_of_two().min(2048);
    let mut cap = *DYE_CELL.end();
    let (cells, cells_h) = loop {
        let sizes: Vec<u32> = wanted.iter().map(|&c| c.min(cap)).collect();
        let (cells, h) = dye_cells(&sizes, width, dh + 2);
        if h <= 4096 || cap <= *DYE_CELL.start() {
            break (cells, h);
        }
        cap /= 2;
    };
    let height = dh + 2 + cells_h;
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

    let mut new = Vertices::default();
    let src = Vertices::take(mesh);
    // Undyed corners share vertices as before; `remap` gives each old vertex its new index.
    let mut remap = vec![u32::MAX; n];
    let mut indices = Vec::with_capacity(mesh.indices.len());
    let mut next_cell = cells.iter();
    for (t, is_dyed) in tris.iter().zip(&dyed) {
        if !is_dyed {
            for &i in t {
                let i = i as usize;
                if remap[i] == u32::MAX {
                    remap[i] = new.push(&src, i, to_copy(src.uvs[i]));
                }
                indices.push(remap[i]);
            }
            continue;
        }
        // Cell corners (pixels): the triangle covers the lower-left half, inset half a pixel.
        let &(cx, cy, size) = next_cell.next().expect("a cell per dyed triangle");
        let c = size as f32;
        let corners = [[0.5, 0.5], [c - 1.5, 0.5], [0.5, c - 1.5]];
        let corner = t.map(|i| i as usize);
        let src_uv0 = corner.map(|i| src.uvs[i]);
        let src_uv1 = corner.map(|i| dye.uv1[i]);
        for (k, &i) in corner.iter().enumerate() {
            let uv = [(cx as f32 + corners[k][0] + 0.5) / wf, (cy as f32 + corners[k][1] + 0.5) / hf];
            indices.push(new.push(&src, i, uv));
        }
        // Every pixel of the cell: barycentrics of its centre (clamped, so the border pixels
        // repeat the triangle's edge colour for filtering).
        let (a, b, cc) = (corners[0], corners[1], corners[2]);
        let det = (b[0] - a[0]) * (cc[1] - a[1]) - (cc[0] - a[0]) * (b[1] - a[1]);
        for py in 0..size {
            for pxl in 0..size {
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
    new.put_back(mesh);
    mesh.indices = indices;
    mesh.base_color_rgba = [1.0, 1.0, 1.0, tint[3]];
    mesh.diffuse_tex_name = format!("{}{DYED_SUFFIX}", mesh.name);
    mesh.diffuse_rgba = Some(Arc::new((width, height, px)));
}

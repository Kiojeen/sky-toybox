//! One mesh and one texture out of all the parts of a model.

use super::{AlphaUse, ImportedModel, Material, Part};
use crate::space::EXPORT_SCALE;
use data::srgb::{linear_to_srgb, srgb_to_linear};
use anyhow::{Result, bail};
use glam::{Vec2, Vec3};
use data::game::mesh::GameMesh;
use data::scene::MapSurface;
use std::collections::HashMap;
use std::sync::Arc;

/// A material's texture with its colour factor multiplied in (or a small swatch of the colour).
pub(super) fn material_pixels(m: &Material) -> (u32, u32, Vec<u8>) {
    let f = m.color;
    let tinted = |px: &[u8]| -> [u8; 4] {
        let c = |k: usize| (linear_to_srgb(srgb_to_linear(px[k] as f32 / 255.0) * f[k]) * 255.0).round() as u8;
        [c(0), c(1), c(2), (px[3] as f32 * f[3].clamp(0.0, 1.0)).round() as u8]
    };
    match &m.texture {
        Some(t) if t.2.len() >= (t.0 * t.1 * 4) as usize && t.0 > 0 && t.1 > 0 => {
            if f.iter().all(|&v| (v - 1.0).abs() < 1e-4) {
                (t.0, t.1, t.2.clone())
            } else {
                (t.0, t.1, t.2.chunks_exact(4).flat_map(tinted).collect())
            }
        }
        _ => (4, 4, [255u8; 4].iter().cycle().take(64).copied().collect::<Vec<u8>>().chunks_exact(4).flat_map(tinted).collect()),
    }
}

/// How the whole model is drawn: blended if a material really fades, cut out if one only
/// has holes (Blender writes BLEND for any texture alpha, and blending a whole model sorts
/// badly), else opaque.
pub(super) fn model_surface<'a>(mats: impl Iterator<Item = &'a Material>) -> MapSurface {
    let mut surface = MapSurface::Opaque;
    for m in mats {
        let alphas = m.texture.as_ref().map(|t| t.2.chunks_exact(4).map(|p| p[3]));
        let (holes, fades) = match alphas {
            Some(a) => a.fold((false, false), |(h, f), v| (h || v < 128, f || (13..=242).contains(&v))),
            None => (false, false),
        };
        let fades = fades || m.color[3] < 0.95;
        let this = match m.alpha {
            AlphaUse::Opaque => MapSurface::Opaque,
            AlphaUse::Blend if fades => MapSurface::Blended,
            AlphaUse::Blend | AlphaUse::Mask if holes || fades => MapSurface::Cutout,
            AlphaUse::Blend | AlphaUse::Mask => MapSurface::Opaque,
        };
        surface = match (surface, this) {
            (MapSurface::Blended, _) | (_, MapSurface::Blended) => MapSurface::Blended,
            (MapSurface::Cutout, _) | (_, MapSurface::Cutout) => MapSurface::Cutout,
            _ => MapSurface::Opaque,
        };
    }
    surface
}

/// Largest side of one material's picture inside a multi-material texture.
pub(super) const ATLAS_TILE_MAX: u32 = 1024;
pub(super) const ATLAS_PAD: u32 = 2;

pub(super) fn merge_parts(name: &str, parts: Vec<Part>, mut warnings: Vec<String>) -> Result<ImportedModel> {
    let parts: Vec<Part> = parts.into_iter().filter(|p| !p.indices.is_empty()).collect();
    if parts.is_empty() {
        bail!("no triangles to import");
    }
    // One picture per distinct material (by its texture and colour).
    let mut mats: Vec<Material> = Vec::new();
    let mut part_mat: Vec<usize> = Vec::new();
    for p in &parts {
        let same = |m: &Material| {
            m.color == p.material.color
                && match (&m.texture, &p.material.texture) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
        };
        match mats.iter().position(same) {
            Some(i) => part_mat.push(i),
            None => {
                mats.push(p.material.clone());
                part_mat.push(mats.len() - 1);
            }
        }
    }
    let surface = model_surface(parts.iter().map(|p| &p.material));
    // A single material keeps its texture and UVs (tiling works); several share an atlas.
    let pictures: Vec<(u32, u32, Vec<u8>)> = mats.iter().map(material_pixels).collect();
    let (texture, rects): ((u32, u32, Vec<u8>), Vec<Option<[f32; 4]>>) = if pictures.len() == 1 {
        (pictures.into_iter().next().unwrap(), vec![None])
    } else {
        let (atlas, rects) = pack_atlas(&pictures);
        (atlas, rects.into_iter().map(Some).collect())
    };

    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv0 = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut clamped_tiling = false;
    let mut computed_normals = false;
    for (p, &mi) in parts.iter().zip(&part_mat) {
        let base = positions.len() as u32;
        let n = p.positions.len();
        // File space → app: half a turn about Y, meters → app units.
        positions.extend(p.positions.iter().map(|v| Vec3::new(-v.x, v.y, -v.z) / EXPORT_SCALE));
        if p.normals.len() == n {
            normals.extend(p.normals.iter().map(|v| Vec3::new(-v.x, v.y, -v.z).normalize_or(Vec3::Y)));
        } else {
            normals.extend(smooth_normals(&p.positions, &p.indices).into_iter().map(|v| Vec3::new(-v.x, v.y, -v.z)));
            computed_normals = true;
        }
        let uvs: Vec<Vec2> = if p.uvs.len() == n { p.uvs.clone() } else { vec![Vec2::splat(0.5); n] };
        match rects[mi] {
            None => {
                uv0.extend(uvs);
                indices.extend(p.indices.iter().map(|i| base + i));
            }
            Some(r) => {
                // Each triangle's UVs are moved into the material's rectangle. A triangle
                // whose UVs stay inside one repeat of the texture keeps its look; corners
                // shared by triangles in different repeats get their own copy.
                let mut placed: HashMap<(u32, i32, i32), u32> = HashMap::new();
                let mut extra_pos = Vec::new();
                for t in p.indices.as_chunks::<3>().0 {
                    let c = (uvs[t[0] as usize] + uvs[t[1] as usize] + uvs[t[2] as usize]) / 3.0;
                    let cell = c.floor();
                    for &i in t {
                        let local = uvs[i as usize] - cell;
                        if local.x < -0.01 || local.x > 1.01 || local.y < -0.01 || local.y > 1.01 {
                            clamped_tiling = true;
                        }
                        let local = local.clamp(Vec2::ZERO, Vec2::ONE);
                        let key = (i, cell.x as i32, cell.y as i32);
                        let id = *placed.entry(key).or_insert_with(|| {
                            extra_pos.push((i, Vec2::new(r[0] + local.x * r[2], r[1] + local.y * r[3])));
                            (extra_pos.len() - 1) as u32
                        });
                        indices.push(base + id);
                    }
                }
                // Rebuild this part's vertex block from the placed corners.
                positions.truncate(base as usize);
                normals.truncate(base as usize);
                for (i, uv) in extra_pos {
                    positions.push(Vec3::new(-p.positions[i as usize].x, p.positions[i as usize].y, -p.positions[i as usize].z) / EXPORT_SCALE);
                    let nrm = if p.normals.len() == n {
                        p.normals[i as usize]
                    } else {
                        smooth_normal_at(&p.positions, &p.indices, i)
                    };
                    normals.push(Vec3::new(-nrm.x, nrm.y, -nrm.z).normalize_or(Vec3::Y));
                    uv0.push(uv);
                }
            }
        }
    }
    if clamped_tiling {
        warnings.push("textures that repeat across a face were clamped (several materials share one texture here)".into());
    }
    if computed_normals {
        warnings.push("the file had no normals; smooth normals were made".into());
    }
    let (mut bmin, mut bmax) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for p in &positions {
        bmin = bmin.min(*p);
        bmax = bmax.max(*p);
    }
    if !bmin.is_finite() || !bmax.is_finite() {
        bail!("the model has no usable vertices");
    }
    let n = positions.len();
    warnings.sort();
    warnings.dedup();
    Ok(ImportedModel {
        mesh: GameMesh {
            name: name.to_string(),
            bbox_min: bmin,
            bbox_max: bmax,
            positions,
            normals,
            ao: vec![1.0; n],
            uv0,
            uv1: Vec::new(),
            uv2: Vec::new(),
            uv3: Vec::new(),
            bone_indices: Vec::new(),
            bone_weights: Vec::new(),
            indices,
            bones: Vec::new(),
            markers: Vec::new(),
            skeleton_tail: Vec::new(),
        },
        texture: Arc::new(texture),
        surface,
        warnings,
    })
}

pub(super) fn smooth_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        let face = (b - a).cross(c - a);
        for &i in t {
            acc[i as usize] += face;
        }
    }
    acc.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect()
}

pub(super) fn smooth_normal_at(positions: &[Vec3], indices: &[u32], v: u32) -> Vec3 {
    let mut acc = Vec3::ZERO;
    for t in indices.as_chunks::<3>().0.iter().filter(|t| t.contains(&v)) {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        acc += (b - a).cross(c - a);
    }
    acc.normalize_or(Vec3::Y)
}

/// Packs pictures into rows of one texture (each scaled down to [`ATLAS_TILE_MAX`] and
/// framed by its own edge pixels). Returns the texture and each picture's UV rectangle
/// `[u, v, width, height]`.
pub(super) fn pack_atlas(pictures: &[(u32, u32, Vec<u8>)]) -> ((u32, u32, Vec<u8>), Vec<[f32; 4]>) {
    let sized: Vec<(u32, u32, Vec<u8>)> = pictures
        .iter()
        .map(|(w, h, px)| {
            let scale = (ATLAS_TILE_MAX as f32 / (*w).max(*h) as f32).min(1.0);
            if scale >= 1.0 {
                return (*w, *h, px.clone());
            }
            let (nw, nh) = (((*w as f32) * scale).max(1.0) as u32, ((*h as f32) * scale).max(1.0) as u32);
            let mut out = Vec::with_capacity((nw * nh * 4) as usize);
            for y in 0..nh {
                for x in 0..nw {
                    let sx = (x * w / nw).min(w - 1);
                    let sy = (y * h / nh).min(h - 1);
                    let o = ((sy * w + sx) * 4) as usize;
                    out.extend_from_slice(&px[o..o + 4]);
                }
            }
            (nw, nh, out)
        })
        .collect();
    let widest = sized.iter().map(|p| p.0 + 2 * ATLAS_PAD).max().unwrap_or(1);
    let area: u32 = sized.iter().map(|p| (p.0 + 2 * ATLAS_PAD) * (p.1 + 2 * ATLAS_PAD)).sum();
    let width = widest.max((area as f32).sqrt().ceil() as u32).next_power_of_two();
    // Shelf packing, tallest first.
    let mut order: Vec<usize> = (0..sized.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sized[i].1));
    let mut spots = vec![(0u32, 0u32); sized.len()];
    let (mut x, mut y, mut row_h) = (0u32, 0u32, 0u32);
    for &i in &order {
        let (w, h) = (sized[i].0 + 2 * ATLAS_PAD, sized[i].1 + 2 * ATLAS_PAD);
        if x + w > width {
            x = 0;
            y += row_h;
            row_h = 0;
        }
        spots[i] = (x, y);
        x += w;
        row_h = row_h.max(h);
    }
    let height = y + row_h;
    let mut px = vec![0u8; (width * height * 4) as usize];
    let mut rects = Vec::with_capacity(sized.len());
    for (i, (w, h, src)) in sized.iter().enumerate() {
        let (ox, oy) = spots[i];
        for ty in 0..h + 2 * ATLAS_PAD {
            for tx in 0..w + 2 * ATLAS_PAD {
                let sx = tx.saturating_sub(ATLAS_PAD).min(w - 1);
                let sy = ty.saturating_sub(ATLAS_PAD).min(h - 1);
                let s = ((sy * w + sx) * 4) as usize;
                let d = (((oy + ty) * width + ox + tx) * 4) as usize;
                px[d..d + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
        // Inset half a pixel so filtering stays inside the picture.
        rects.push([
            (ox + ATLAS_PAD) as f32 / width as f32 + 0.5 / width as f32,
            (oy + ATLAS_PAD) as f32 / height as f32 + 0.5 / height as f32,
            (*w as f32 - 1.0) / width as f32,
            (*h as f32 - 1.0) / height as f32,
        ]);
    }
    ((width, height, px), rects)
}

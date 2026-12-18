//! A small software renderer for looking at meshes the way a slicer or a viewer shows them:
//! orthographic, one headlight, flat or smooth shading, written as PNG. It needs no GPU, so a
//! printed figure and the mesh it came from can be put side by side in any test.
#![allow(dead_code)]

use glam::{Vec2, Vec3};

pub struct Camera {
    /// Turn around the vertical axis in degrees; 0 is in front of a figure that faces -Y.
    pub yaw: f32,
    pub pitch: f32,
    pub target: Vec3,
    /// Height of the picture in millimetres.
    pub span: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shading {
    /// One normal per triangle: what an STL shows.
    Flat,
    /// Normals averaged over the triangles around a vertex.
    Smooth,
}

pub struct Model<'a> {
    pub positions: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
    /// One per triangle, or empty for plain grey.
    pub colors: &'a [[u8; 3]],
}

pub struct Image {
    pub size: u32,
    pub rgb: Vec<u8>,
}

/// Renders `model` at `size`² pixels, 2×2 samples each.
pub fn render(model: &Model, cam: &Camera, size: u32, shading: Shading) -> Image {
    let n = size * 2;
    let (depth, pixels) = raster(model, cam, n, shading);
    let bg = 0.93f32;
    let mut rgb = Vec::with_capacity((size * size * 3) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let at = ((y * 2 + dy) * n + x * 2 + dx) as usize;
                let c = if depth[at] == f32::NEG_INFINITY { [bg.powf(2.2); 3] } else { pixels[at] };
                for k in 0..3 {
                    acc[k] += c[k] / 4.0;
                }
            }
            rgb.extend(acc.map(|c| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8));
        }
    }
    Image { size, rgb }
}


/// Depth towards the viewer in millimetres (negative infinity where nothing is) and linear colour
/// of each of `n`² samples.
fn raster(model: &Model, cam: &Camera, n: u32, shading: Shading) -> (Vec<f32>, Vec<[f32; 3]>) {
    let (sy, cy) = cam.yaw.to_radians().sin_cos();
    let (sp, cp) = cam.pitch.to_radians().sin_cos();
    // Towards the viewer, then right and up, in print space.
    let back = Vec3::new(sy * cp, -cy * cp, sp);
    let right = Vec3::Z.cross(back).normalize_or(Vec3::X);
    let up = back.cross(right);
    let to_view = |p: Vec3| {
        let d = p - cam.target;
        Vec3::new(d.dot(right), d.dot(up), d.dot(back))
    };
    let scale = n as f32 / cam.span;
    let view: Vec<Vec3> = model.positions.iter().map(|p| to_view(*p)).collect();
    let normals: Vec<Vec3> = model
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| model.positions[i as usize]);
            (b - a).cross(c - a)
        })
        .collect();
    let mut smooth = vec![Vec3::ZERO; model.positions.len()];
    if shading == Shading::Smooth {
        for (t, tri) in model.triangles.iter().enumerate() {
            for i in tri {
                smooth[*i as usize] += normals[t];
            }
        }
    }
    let mut depth = vec![f32::NEG_INFINITY; (n * n) as usize];
    let mut pixels = vec![[0.0f32; 3]; (n * n) as usize];
    let light = Vec3::new(-0.35, 0.3, 0.9).normalize();
    for (t, tri) in model.triangles.iter().enumerate() {
        let p = tri.map(|i| view[i as usize]);
        let s = p.map(|v| Vec2::new(n as f32 / 2.0 + v.x * scale, n as f32 / 2.0 - v.y * scale));
        let area = (s[1] - s[0]).perp_dot(s[2] - s[0]);
        if area.abs() < 1e-9 {
            continue;
        }
        let lo = s[0].min(s[1]).min(s[2]).floor().max(Vec2::ZERO);
        let hi = s[0].max(s[1]).max(s[2]).ceil().min(Vec2::splat(n as f32 - 1.0));
        let face = (to_view_dir(normals[t], right, up, back)).normalize_or_zero();
        // Only what faces the viewer; a closed solid hides the rest anyway.
        let base = if model.colors.is_empty() { [0.8; 3] } else { model.colors[t].map(|c| (c as f32 / 255.0).powf(2.2)) };
        let vn: Vec<Vec3> = tri.iter().map(|&i| to_view_dir(smooth[i as usize], right, up, back).normalize_or_zero()).collect();
        for y in lo.y as u32..=hi.y as u32 {
            for x in lo.x as u32..=hi.x as u32 {
                let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w0 = (s[1] - q).perp_dot(s[2] - q) / area;
                let w1 = (s[2] - q).perp_dot(s[0] - q) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * p[0].z + w1 * p[1].z + w2 * p[2].z;
                let at = (y * n + x) as usize;
                if z <= depth[at] {
                    continue;
                }
                let nrm = if shading == Shading::Smooth { (vn[0] * w0 + vn[1] * w1 + vn[2] * w2).normalize_or_zero() } else { face };
                // Light from the viewer's upper left, a little from the front.
                let l = light.dot(nrm).max(0.0) * 0.8 + nrm.z.max(0.0) * 0.25 + 0.12;
                depth[at] = z;
                pixels[at] = base.map(|c| c * l);
            }
        }
    }
    (depth, pixels)
}

/// How far the surface lies from the viewer's plane at each of `size`² pixels, in millimetres;
/// NaN where there is nothing. For comparing two meshes of one thing without shading getting in
/// the way.
pub fn depth(model: &Model, cam: &Camera, size: u32) -> Vec<f32> {
    let (depth, _) = raster(model, cam, size, Shading::Flat);
    depth.into_iter().map(|d| if d == f32::NEG_INFINITY { f32::NAN } else { d }).collect()
}

fn to_view_dir(d: Vec3, right: Vec3, up: Vec3, back: Vec3) -> Vec3 {
    Vec3::new(d.dot(right), d.dot(up), d.dot(back))
}

impl Image {
    /// Puts pictures of one size in a row.
    pub fn row(images: &[Image]) -> Image {
        let size = images.first().map_or(0, |i| i.size);
        let w = size as usize * images.len();
        let mut rgb = vec![0u8; w * size as usize * 3];
        for (k, img) in images.iter().enumerate() {
            for y in 0..size as usize {
                let from = &img.rgb[y * size as usize * 3..(y + 1) * size as usize * 3];
                let at = (y * w + k * size as usize) * 3;
                rgb[at..at + from.len()].copy_from_slice(from);
            }
        }
        Image { size: w as u32, rgb }
    }

    /// `row` makes pictures wider than tall; the width is `size`.
    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let w = self.size as usize;
        let h = self.rgb.len() / 3 / w;
        let mut raw = Vec::with_capacity(self.rgb.len() + h);
        for row in self.rgb.chunks(w * 3) {
            raw.push(0);
            raw.extend_from_slice(row);
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let mut body = kind.to_vec();
            body.extend_from_slice(data);
            out.extend(&body);
            out.extend(crc32fast::hash(&body).to_be_bytes());
        };
        let mut head = Vec::new();
        head.extend((w as u32).to_be_bytes());
        head.extend((h as u32).to_be_bytes());
        head.extend([8, 2, 0, 0, 0]);
        chunk(b"IHDR", &head);
        chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
        chunk(b"IEND", &[]);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, out)?;
        Ok(())
    }
}

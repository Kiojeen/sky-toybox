//! The "Dear Van Gogh" style: real strokes of paint instead of a screen filter.
//!
//! Sky's season levels are covered in stroke ribbons, each one colour, cut to the outline of a
//! scanned brush mark and lit by its ridges. This does the same for anything on stage, with the
//! player's own copy of those brush textures (or drawn stand-ins when they are missing):
//!
//! * [`StrokeField`] scatters strokes over a worn part once, anchored to its triangles, so they
//!   ride along as the part is skinned.
//! * [`StrokePainter`] owns the pipelines. `paint_scene` covers whatever is in the frame before
//!   the kids (sets, levels, the sky); `paint_kid` draws a part's strokes over the part.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use glam::{Mat4, Vec2, Vec3};
use std::collections::HashMap;
use std::path::Path;

use sky_data::kid::catalog::OutfitSlot;

const COMMON: &str = include_str!("strokes.wgsl");
const KID: &str = include_str!("strokes_kid.wgsl");
const SCENE: &str = include_str!("strokes_scene.wgsl");
/// Corners of one stroke's triangle strip (see `SEGMENTS` in the shader).
const STRIP: u32 = 14;
/// Strokes around the whole sky.
const SKY_STROKES: u32 = 22_000;
/// Most strokes on one worn part.
const MAX_PART_STROKES: usize = 7000;

/// One stroke as the vertex shader reads it (part space).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct KidStroke {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    n: [f32; 4],
    uv: [f32; 4],
    /// uv2 at the start and at the end.
    uv2: [f32; 4],
    /// uv0 and uv1 at the end.
    uv_end: [f32; 4],
    /// uv0 and uv1 a little to one side, to notice patterns.
    uv_side: [f32; 4],
}

/// A point on a mesh: a triangle's corners and the weights of the last two.
#[derive(Clone, Copy, Debug)]
struct SurfacePoint {
    tri: [u32; 3],
    w: Vec2,
}

impl SurfacePoint {
    fn mix<T>(&self, v: &[T]) -> Option<T>
    where
        T: Copy + std::ops::Mul<f32, Output = T> + std::ops::Add<Output = T>,
    {
        let [a, b, c] = self.tri.map(|i| v.get(i as usize).copied());
        Some(a? * (1.0 - self.w.x - self.w.y) + b? * self.w.x + c? * self.w.y)
    }
}

#[derive(Clone, Copy, Debug)]
struct StrokeAnchor {
    start: SurfacePoint,
    end: SurfacePoint,
    width: f32,
    rnd: f32,
    ao: f32,
    uv: [f32; 4],
    uv2: [f32; 4],
    uv_end: [f32; 4],
    uv_side: [f32; 4],
    /// Part of a thin shell with another face right behind it (a lined cape): only painted when
    /// it faces the eye. Single sheets are painted on whichever side is seen.
    lined: bool,
    /// A small stroke that is only painted on patterns.
    fine: bool,
}

/// The strokes of one worn part, anchored to its triangles.
pub struct StrokeField {
    anchors: Vec<StrokeAnchor>,
    keep_glow: bool,
    /// Extra pull toward the eye, so paint on an inner layer never shows through an outer one.
    layer: f32,
    buffer: wgpu::Buffer,
    count: u32,
}

/// What a part's strokes are laid over.
pub struct PartSurface<'a> {
    pub slot: OutfitSlot,
    pub indices: &'a [u32],
    pub positions: &'a [Vec3],
    pub normals: &'a [Vec3],
    pub uv0: &'a [Vec2],
    pub uv1: &'a [Vec2],
    pub uv2: &'a [Vec2],
    pub ao: &'a [f32],
}

/// Stroke width on a part, in studio units (a kid is about 12 tall). Small things need finer
/// paint to stay readable.
fn stroke_width(slot: OutfitSlot) -> f32 {
    match slot {
        OutfitSlot::Wing => 0.36,
        OutfitSlot::Body => 0.26,
        OutfitSlot::Hair => 0.24,
        OutfitSlot::Prop => 0.26,
        OutfitSlot::Hat | OutfitSlot::Neck | OutfitSlot::Feet => 0.17,
        OutfitSlot::Horn => 0.12,
        OutfitSlot::Mask | OutfitSlot::Face => 0.085,
    }
}

/// How far a part's strokes are drawn toward the eye, beyond what their own size needs.
fn stroke_layer(slot: OutfitSlot) -> f32 {
    match slot {
        OutfitSlot::Body | OutfitSlot::Feet => 0.0,
        OutfitSlot::Neck => 0.04,
        OutfitSlot::Wing => 0.09,
        _ => 0.03,
    }
}

/// Repeatable random number in 0..1 for `(i, k)`.
fn rand(i: usize, k: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

/// A smooth wandering angle over space, for strokes that curl instead of running parallel.
fn wander(p: Vec3) -> f32 {
    (p.x * 0.83 + (p.y * 0.61).sin() * 1.7).sin() + (p.y * 0.47 - p.z * 0.9 + (p.x * 0.5).cos()).sin()
}

/// Even, repeatable points over the mesh, each with its position and normal.
fn scatter(s: &PartSurface, count: usize, salt: u32) -> Vec<(SurfacePoint, Vec3, Vec3)> {
    let mut sum = 0.0f32;
    let mut areas = Vec::with_capacity(s.indices.len() / 3);
    let tris: Vec<[u32; 3]> = s
        .indices
        .chunks_exact(3)
        .map(|t| [t[0], t[1], t[2]])
        .filter(|t| t.iter().all(|&i| (i as usize) < s.positions.len() && (i as usize) < s.normals.len()))
        .collect();
    for t in &tris {
        let [a, b, c] = t.map(|i| s.positions[i as usize]);
        sum += (b - a).cross(c - a).length() * 0.5;
        areas.push(sum);
    }
    if !(sum > 1e-8) || !sum.is_finite() {
        return Vec::new();
    }
    (0..count)
        .filter_map(|i| {
            // Evenly spaced along the summed area, so no region is missed.
            let at = (i as f32 + rand(i, salt)) / count as f32 * sum;
            let k = areas.partition_point(|&a| a < at).min(tris.len() - 1);
            let (mut u, mut v) = (rand(i, salt + 1), rand(i, salt + 2));
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let sp = SurfacePoint { tri: tris[k], w: Vec2::new(u, v) };
            let n = sp.mix(s.normals)?.normalize_or_zero();
            (n != Vec3::ZERO).then_some((sp, sp.mix(s.positions)?, n))
        })
        .collect()
}

/// Which vertices have the other side of the same shell within `reach` of them.
fn lined_vertices(s: &PartSurface, reach: f32) -> Vec<bool> {
    let key = |p: Vec3| (p / reach).floor().as_ivec3().to_array();
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, p) in s.positions.iter().enumerate() {
        grid.entry(key(*p)).or_default().push(i as u32);
    }
    s.positions
        .iter()
        .zip(s.normals)
        .map(|(p, n)| {
            let k = key(*p);
            (-1..=1).any(|x| {
                (-1..=1).any(|y| {
                    (-1..=1).any(|z| {
                        grid.get(&[k[0] + x, k[1] + y, k[2] + z]).into_iter().flatten().any(|&i| {
                            let i = i as usize;
                            s.positions[i].distance_squared(*p) < reach * reach
                                && s.normals.get(i).is_some_and(|m| m.normalize_or_zero().dot(n.normalize_or_zero()) < -0.4)
                        })
                    })
                })
            })
        })
        .collect()
}

fn surface_area(s: &PartSurface) -> f32 {
    s.indices
        .chunks_exact(3)
        .filter_map(|t| {
            let p = |i: u32| s.positions.get(i as usize).copied();
            let (a, b, c) = (p(t[0])?, p(t[1])?, p(t[2])?);
            Some((b - a).cross(c - a).length() * 0.5)
        })
        .sum()
}

/// Lays strokes over a part: each starts at a scattered point and runs along the surface to the
/// scattered point nearest to where it was heading, so both ends stay on the cloth when it bends.
fn lay_strokes(s: &PartSurface) -> Vec<StrokeAnchor> {
    let mut width = stroke_width(s.slot);
    let area = surface_area(s);
    let length = |w: f32| w * 3.6;
    let mut count = (area / (width * length(width)) * 3.4).ceil() as usize;
    if count > MAX_PART_STROKES {
        // A huge cape gets broader strokes rather than gaps.
        width *= (count as f32 / MAX_PART_STROKES as f32).sqrt();
        count = MAX_PART_STROKES;
    }
    let count = count.max(24);
    let mut starts = scatter(s, count, 11);
    // Past `count` come small strokes the shader only keeps on patterns.
    starts.extend(scatter(s, count * 3 / 2, 29));
    let ends = scatter(s, count * 4, 71);
    let cell = length(width) * 0.6;
    let key = |p: Vec3| (p / cell).floor().as_ivec3().to_array();
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, (_, p, _)) in ends.iter().enumerate() {
        grid.entry(key(*p)).or_default().push(i as u32);
    }
    let at = |v: &[Vec2], sp: &SurfacePoint| sp.mix(v).unwrap_or(Vec2::ZERO);
    let has = |v: &[Vec2]| v.iter().any(|u| u.length_squared() > 1e-6);
    let (has1, has2) = (has(s.uv1), has(s.uv2));
    let lined = lined_vertices(s, width * 1.2);

    starts
        .iter()
        .enumerate()
        .filter_map(|(i, (start, p, n))| {
            let fine = i >= count;
            let w = width * (0.75 + 0.5 * rand(i, 5)) * if fine { 0.55 } else { 1.0 };
            let len = length(w) * (0.75 + 0.5 * rand(i, 6));
            // Down the body and the cloth, wandering to either side.
            let down = (Vec3::NEG_Y - *n * n.dot(Vec3::NEG_Y)).normalize_or(n.any_orthonormal_vector());
            let turn = wander(*p * 0.55) * 0.55 + (rand(i, 7) - 0.5) * 0.5;
            let dir = down * turn.cos() + n.cross(down) * turn.sin();
            let goal = *p + dir * len;
            let k = key(goal);
            let mut best: Option<(f32, u32)> = None;
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        for &e in grid.get(&[k[0] + x, k[1] + y, k[2] + z]).into_iter().flatten() {
                            let (_, q, m) = &ends[e as usize];
                            let face = m.dot(*n);
                            if face < 0.25 || (*q - *p).dot(dir) < len * 0.35 {
                                continue;
                            }
                            let miss = q.distance(goal) + (1.0 - face) * len * 0.5;
                            if best.is_none_or(|(b, _)| miss < b) {
                                best = Some((miss, e));
                            }
                        }
                    }
                }
            }
            let end = best.filter(|(miss, _)| *miss < len * 0.75).map(|(_, e)| ends[e as usize].0)?;
            // There must be surface all the way, or a stroke would span from leg to leg.
            let to = ends[best?.1 as usize].1;
            let on_surface = [0.25, 0.5, 0.75].into_iter().all(|t| {
                let mid = p.lerp(to, t);
                let k = key(mid);
                (-1..=1).any(|x| {
                    (-1..=1).any(|y| {
                        (-1..=1).any(|z| {
                            let cell = grid.get(&[k[0] + x, k[1] + y, k[2] + z]);
                            cell.into_iter().flatten().any(|&e| {
                                let (_, q, m) = &ends[e as usize];
                                m.dot(*n) > 0.1 && q.distance_squared(mid) < (width * 1.1).powi(2)
                            })
                        })
                    })
                })
            });
            if !on_surface {
                return None;
            }
            // Patterns are often separate triangles on flat patches of the texture, so a nearby
            // point of the cloth shows them where a nearby texel would not.
            let beside = *p + n.cross(dir) * width * if i % 2 == 0 { 0.9 } else { -0.9 };
            let k = key(beside);
            let side = (-1..=1)
                .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [k[0] + x, k[1] + y, k[2] + z])))
                .filter_map(|k| grid.get(&k))
                .flatten()
                .map(|&e| &ends[e as usize])
                .filter(|(_, _, m)| m.dot(*n) > 0.1)
                .min_by(|a, b| a.1.distance_squared(beside).total_cmp(&b.1.distance_squared(beside)))
                .map_or(*start, |e| e.0);
            let uvs = |sp: &SurfacePoint| {
                let uv0 = at(s.uv0, sp);
                let uv1 = if has1 { at(s.uv1, sp) } else { uv0 };
                ([uv0.x, uv0.y, uv1.x, uv1.y], if has2 { at(s.uv2, sp) } else { uv0 })
            };
            let ((uv, a), (uv_end, b)) = (uvs(start), uvs(&end));
            let lined = lined[start.tri[0] as usize];
            Some(StrokeAnchor {
                start: *start,
                end,
                width: w,
                rnd: rand(i, 8),
                ao: start.mix(s.ao).unwrap_or(1.0),
                uv,
                uv2: [a.x, a.y, b.x, b.y],
                uv_end,
                uv_side: uvs(&side).0,
                lined,
                fine,
            })
        })
        .collect()
}

impl StrokeAnchor {
    /// This stroke on the part as it is posed now.
    fn posed(&self, positions: &[Vec3], normals: &[Vec3], keep_glow: bool, layer: f32) -> Option<KidStroke> {
        let (p0, p1) = (self.start.mix(positions)?, self.end.mix(positions)?);
        let (n0, n1) = (self.start.mix(normals)?.normalize_or_zero(), self.end.mix(normals)?.normalize_or_zero());
        let n = (n0 + n1).normalize_or(n0);
        let run = p1 - p0;
        let len = run.length();
        if !(len > 1e-4) || n == Vec3::ZERO {
            return None;
        }
        // Leave and arrive along the surface, with a slight arc to one side.
        let along = |n: Vec3| (run - n * run.dot(n)).normalize_or_zero() * len;
        let arc = n.cross(run) * (self.rnd - 0.5) * 0.5;
        let v = |p: Vec3, w: f32| [p.x, p.y, p.z, w];
        Some(KidStroke {
            a: v(p0, self.width),
            b: v(along(n0) + arc, self.rnd),
            c: v(p1, f32::from(keep_glow as u8 | (self.lined as u8) << 1 | (self.fine as u8) << 2)),
            d: v(along(n1) - arc, self.ao),
            n: v(n, layer),
            uv: self.uv,
            uv2: self.uv2,
            uv_end: self.uv_end,
            uv_side: self.uv_side,
        })
    }
}

impl StrokeField {
    pub fn new(device: &wgpu::Device, s: &PartSurface) -> Self {
        let anchors = lay_strokes(s);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kid_strokes"),
            size: (anchors.len().max(1) * std::mem::size_of::<KidStroke>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { anchors, keep_glow: matches!(s.slot, OutfitSlot::Mask | OutfitSlot::Face), layer: stroke_layer(s.slot), buffer, count: 0 }
    }

    /// Moves the strokes onto the part's current shape.
    pub fn pose(&mut self, queue: &wgpu::Queue, positions: &[Vec3], normals: &[Vec3]) {
        let strokes: Vec<KidStroke> =
            self.anchors.iter().filter_map(|a| a.posed(positions, normals, self.keep_glow, self.layer)).collect();
        self.count = strokes.len() as u32;
        if !strokes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&strokes));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Brush marks

/// Brush marks as RGBA8 layers with mips: bristle normal in RG, the mark's outline in B.
struct BrushMarks {
    size: [u32; 2],
    /// `[layer][mip]`.
    layers: Vec<Vec<Vec<u8>>>,
}

impl BrushMarks {
    /// The game's own four marks, from the player's install.
    fn load(mask: &Path, normal: &Path) -> Option<Self> {
        use sky_data::game::texture::Texture;
        let (mask, normal) = (Texture::load(mask).ok()?, Texture::load(normal).ok()?);
        let n = mask.surface_count().min(normal.surface_count());
        let first = mask.decode(0, 0).ok()?;
        let size = [first.width, first.height];
        let layers = (0..n)
            .map(|l| {
                let (m, r) = (mask.decode(0, l).ok()?, normal.decode(0, l).ok()?);
                if [m.width, m.height] != size || [r.width, r.height] != size {
                    return None;
                }
                let px = m
                    .to_rgba8()
                    .chunks_exact(4)
                    .zip(r.to_rgba8().chunks_exact(4))
                    .flat_map(|(m, r)| [r[0], r[1], m[0], 255])
                    .collect();
                Some(with_mips(px, size))
            })
            .collect::<Option<Vec<_>>>()?;
        (!layers.is_empty()).then_some(Self { size, layers })
    }

    /// Stand-in marks for an install without the season's textures.
    fn drawn() -> Self {
        let size = [128u32, 256u32];
        let height = |x: f32, y: f32, l: usize| -> (f32, f32) {
            let l = l as f32;
            let edge = |t: f32, k: f32| ((t * 9.0 + k + l).sin() + (t * 23.0 + k * 2.0).sin() * 0.5) * 0.02;
            let dx = (x - 0.5).abs() - (0.43 + edge(y, 1.0));
            let dy = (y - 0.5).abs() - (0.46 + edge(x * 2.0, 4.0));
            let corner = (dx + 0.18).max(0.0).hypot((dy + 0.1).max(0.0) * 1.8) - 0.18;
            let out = dx.max(dy).max(corner);
            let bristle = ((x + (y * 5.0 + l).sin() * 0.012) * 92.0 + l * 2.0).sin() * 0.5
                + ((x * 41.0 + l) + (y * 3.0).cos()).sin() * 0.5;
            let rim = (1.0 - (out + 0.03).abs() / 0.03).max(0.0);
            (bristle * 0.35 + rim * 1.4, (0.5 - out * 60.0).clamp(0.0, 1.0))
        };
        let layers = (0..4)
            .map(|l| {
                let mut px = Vec::with_capacity((size[0] * size[1] * 4) as usize);
                for y in 0..size[1] {
                    for x in 0..size[0] {
                        let (u, v) = (x as f32 / size[0] as f32, y as f32 / size[1] as f32);
                        let (h, m) = height(u, v, l);
                        let (hx, hy) = (height(u + 1.0 / 128.0, v, l).0, height(u, v + 1.0 / 256.0, l).0);
                        let enc = |d: f32| ((0.5 - d * 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                        px.extend([enc(hx - h), enc(hy - h), (m * 255.0) as u8, 255]);
                    }
                }
                with_mips(px, size)
            })
            .collect();
        Self { size, layers }
    }
}

/// `level0` and its smaller copies down to 1x1.
fn with_mips(level0: Vec<u8>, size: [u32; 2]) -> Vec<Vec<u8>> {
    let mut out = vec![level0];
    let [mut w, mut h] = size.map(|v| v as usize);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let src = &out[out.len() - 1];
        let mut dst = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let at = |x: usize, y: usize| src[(y.min(h - 1) * w + x.min(w - 1)) * 4 + c] as u32;
                    let (x2, y2) = (x * 2, y * 2);
                    dst.push(((at(x2, y2) + at(x2 + 1, y2) + at(x2, y2 + 1) + at(x2 + 1, y2 + 1) + 2) / 4) as u8);
                }
            }
        }
        out.push(dst);
        (w, h) = (nw, nh);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Drawing

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniforms {
    inv_view_proj: [[f32; 4]; 4],
    size: [f32; 4],
    grid: [f32; 4],
}

/// The frame `paint_scene` covers.
pub struct SetFrame<'a> {
    pub color: &'a wgpu::TextureView,
    /// The resolved picture so far; must allow `COPY_SRC`.
    pub scene: &'a wgpu::Texture,
    pub depth: &'a wgpu::TextureView,
    pub size: [u32; 2],
    pub view_proj: Mat4,
    /// Pixels per 1/1000 of the whole image's height.
    pub px_scale: f32,
    pub paint_sky: bool,
}

pub struct StrokePainter {
    samples: u32,
    kid: wgpu::RenderPipeline,
    surface: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    brush_bg: wgpu::BindGroup,
    scene_bgl: wgpu::BindGroupLayout,
    scene_buf: wgpu::Buffer,
    scene_samp: wgpu::Sampler,
    /// Copy of the picture strokes take their colours from.
    copy: Option<wgpu::Texture>,
}

impl StrokePainter {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame_bgl: &wgpu::BindGroupLayout,
        material_bgl: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        samples: u32,
        images: &HashMap<String, std::path::PathBuf>,
    ) -> Self {
        let marks = images
            .get("BrushstrokeMask")
            .zip(images.get("BrushstrokeSh"))
            .and_then(|(m, n)| BrushMarks::load(m, n))
            .unwrap_or_else(BrushMarks::drawn);
        let extent = wgpu::Extent3d {
            width: marks.size[0],
            height: marks.size[1],
            depth_or_array_layers: marks.layers.len() as u32,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("brush_marks"),
            size: extent,
            mip_level_count: marks.layers[0].len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (l, mips) in marks.layers.iter().enumerate() {
            for (m, px) in mips.iter().enumerate() {
                let (w, h) = ((extent.width >> m).max(1), (extent.height >> m).max(1));
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: m as u32,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: l as u32 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    px,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
        }
        let linear = |label: &str, aniso: u16| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: aniso,
                ..Default::default()
            })
        };
        let brush_samp = linear("brush_sampler", 4);
        let tex_entry = |binding, visibility, sample_type, view_dimension, multisampled| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture { sample_type, view_dimension, multisampled },
            count: None,
        };
        let samp_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let (vs, fs) = (wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT);
        let brush_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("brush_bgl"),
            entries: &[tex_entry(0, fs, float, wgpu::TextureViewDimension::D2Array, false), samp_entry(1, fs)],
        });
        let brush_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brush_bg"),
            layout: &brush_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&tex.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    })),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&brush_samp) },
            ],
        });
        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stroke_scene_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: vs,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex_entry(1, vs, float, wgpu::TextureViewDimension::D2, false),
                tex_entry(2, vs, wgpu::TextureSampleType::Depth, wgpu::TextureViewDimension::D2, samples > 1),
                samp_entry(3, vs),
            ],
        });

        let shader = |label: &str, body: &str| {
            let depth = if samples > 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
            let src = format!("const SAMPLES: u32 = {samples}u;\n{COMMON}\n{body}").replace("DEPTH_TEXTURE", depth);
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let pipeline = |label: &str, module: &wgpu::ShaderModule, entry: [&str; 2], group1: &wgpu::BindGroupLayout, instanced: bool| {
            let attrs = wgpu::vertex_attr_array![
                0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
                7 => Float32x4, 8 => Float32x4
            ];
            let instance = Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<KidStroke>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attrs,
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(frame_bgl), Some(group1), Some(&brush_bgl)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(entry[0]),
                    buffers: if instanced { std::slice::from_ref(&instance) } else { &[] },
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(entry[1]),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    // Scene strokes read the depth buffer as they draw, so they cannot write it.
                    depth_write_enabled: Some(instanced),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
                multiview_mask: None,
                cache: None,
            })
        };
        let kid_shader = shader("kid_strokes", KID);
        let scene_shader = shader("scene_strokes", SCENE);
        Self {
            samples,
            kid: pipeline("kid_strokes", &kid_shader, ["vs_kid", "fs_kid"], material_bgl, true),
            surface: pipeline("surface_strokes", &scene_shader, ["vs_surface", "fs_scene"], &scene_bgl, false),
            sky: pipeline("sky_strokes", &scene_shader, ["vs_sky", "fs_scene"], &scene_bgl, false),
            brush_bg,
            scene_bgl,
            scene_buf: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stroke_scene_uniforms"),
                size: std::mem::size_of::<SceneUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            scene_samp: linear("stroke_scene_sampler", 1),
            copy: None,
        }
    }

    /// Sample count the pipelines were built for.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// Covers everything drawn so far with strokes of its own colours.
    pub fn paint_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame_bg: &wgpu::BindGroup,
        f: &SetFrame,
    ) {
        let extent = wgpu::Extent3d { width: f.size[0], height: f.size[1], depth_or_array_layers: 1 };
        let copy = self.copy.take().filter(|t| t.size() == extent).unwrap_or_else(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("stroke_scene_copy"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: f.scene.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        encoder.copy_texture_to_texture(f.scene.as_image_copy(), copy.as_image_copy(), extent);

        let ps = f.px_scale.max(0.25);
        let cell = 14.0 * ps;
        let (cols, rows) = ((f.size[0] as f32 / cell).ceil().max(1.0), (f.size[1] as f32 / cell).ceil().max(1.0));
        let uniforms = SceneUniforms {
            inv_view_proj: f.view_proj.inverse().to_cols_array_2d(),
            size: [f.size[0] as f32, f.size[1] as f32, ps, if f.paint_sky { 1.0 } else { 0.0 }],
            grid: [cols, rows, cell, SKY_STROKES as f32],
        };
        queue.write_buffer(&self.scene_buf, 0, bytemuck::bytes_of(&uniforms));
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stroke_scene_bg"),
            layout: &self.scene_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.scene_buf.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&copy.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(f.depth) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.scene_samp) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene_strokes"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: f.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            // Read-only: the same depth is bound for the vertex shader.
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: f.depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, &bg, &[]);
        pass.set_bind_group(2, &self.brush_bg, &[]);
        if f.paint_sky {
            pass.set_pipeline(&self.sky);
            pass.draw(0..STRIP, 0..SKY_STROKES);
        }
        pass.set_pipeline(&self.surface);
        pass.draw(0..STRIP, 0..(cols * rows) as u32 * 3);
        drop(pass);
        self.copy = Some(copy);
    }

    /// Draws a part's strokes; `material` is the part's own bind group. Leaves the stroke
    /// pipeline set.
    pub fn paint_kid(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        frame_bg: &wgpu::BindGroup,
        material: &wgpu::BindGroup,
        field: &StrokeField,
    ) {
        if field.count == 0 {
            return;
        }
        pass.set_pipeline(&self.kid);
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, material, &[]);
        pass.set_bind_group(2, &self.brush_bg, &[]);
        pass.set_vertex_buffer(0, field.buffer.slice(..));
        pass.draw(0..STRIP, 0..field.count);
    }
}

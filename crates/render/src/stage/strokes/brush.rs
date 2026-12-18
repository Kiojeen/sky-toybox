//! The brush marks: the game's own four, or ones drawn when they are missing.

use std::path::Path;

/// Brush marks as RGBA8 layers with mips: bristle normal in RG, the mark's outline in B.
pub(super) struct BrushMarks {
    pub(super) size: [u32; 2],
    /// `[layer][mip]`.
    pub(super) layers: Vec<Vec<Vec<u8>>>,
}

impl BrushMarks {
    /// The game's own four marks, from the player's install.
    pub(super) fn load(mask: &Path, normal: &Path) -> Option<Self> {
        use data::game::texture::Texture;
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
    pub(super) fn drawn() -> Self {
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

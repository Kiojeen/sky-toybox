//! The game's own icons, cut from its packed atlases as they are needed.
//!
//! An atlas holds sixty-odd icons on one 2048 px sheet. Decoding whole sheets costs 16 MB each,
//! so only the blocks under an icon are decoded. Single-channel icons become a white shape with
//! the game's darker creases; whoever draws one tints it.

use egui::{Color32, Rect, TextureHandle, TextureOptions, pos2};
use sky_data::game::ktx::{self, KtxImage};
use sky_data::kid::catalog::AssetCatalog;
use std::collections::HashMap;
use std::sync::Arc;

/// An icon ready to draw.
#[derive(Clone)]
pub struct GameIcon {
    pub texture: TextureHandle,
    /// One colour: draw it with a tint. Painted icons are drawn as they are.
    pub tintable: bool,
}

impl GameIcon {
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, tint: Color32) {
        // Keep the picture's shape inside `rect`.
        let size = self.texture.size_vec2();
        let k = (rect.width() / size.x).min(rect.height() / size.y);
        let r = Rect::from_center_size(rect.center(), size * k);
        let tint = if self.tintable { tint } else { Color32::WHITE.gamma_multiply_u8(tint.a()) };
        painter.image(self.texture.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    }
}

#[derive(Default)]
pub struct Icons {
    catalog: Option<Arc<AssetCatalog>>,
    sheets: HashMap<String, Option<Arc<KtxImage>>>,
    /// By name and size class.
    icons: HashMap<(String, bool), Option<GameIcon>>,
}

/// Up to this many points an icon is drawn from a copy scaled down with a box filter; the
/// full-size cut would shimmer.
const SMALL: f32 = 26.0;

impl Icons {
    pub fn set_catalog(&mut self, c: &Arc<AssetCatalog>) {
        self.catalog = Some(c.clone());
    }

    /// The icon `name` for drawing at about `points`; `None` when the game has no such icon.
    pub fn get(&mut self, ctx: &egui::Context, name: &str, points: f32) -> Option<GameIcon> {
        if name.is_empty() {
            return None;
        }
        let small = points <= SMALL;
        let key = (name.to_owned(), small);
        if let Some(i) = self.icons.get(&key) {
            return i.clone();
        }
        self.catalog.as_ref()?;
        let icon = self.cut(ctx, name, small);
        self.icons.insert(key, icon.clone());
        icon
    }

    /// Whether the atlases or the image files have `name`.
    pub fn has(&self, name: &str) -> bool {
        self.catalog.as_ref().is_some_and(|c| c.icon_regions.contains_key(name) || c.resolve_image_path(name).is_some())
    }

    /// The tint the atlas file itself gives an icon.
    pub fn authored_tint(&self, name: &str) -> Option<[f32; 3]> {
        self.catalog.as_ref()?.icon_regions.get(name)?.color
    }

    fn sheet(&mut self, name: &str) -> Option<Arc<KtxImage>> {
        if let Some(s) = self.sheets.get(name) {
            return s.clone();
        }
        let img = self.catalog.as_ref()?.resolve_image_path(name).and_then(|p| ktx::load(p).ok()).map(|mut i| {
            // The smaller levels are never used.
            i.levels.truncate(1);
            Arc::new(i)
        });
        self.sheets.insert(name.to_owned(), img.clone());
        img
    }

    /// The icon `name` as straight-alpha pixels, for pictures made away from the window. A one-colour
    /// icon is given in `tint`.
    pub fn pixels(&mut self, name: &str, tint: [f32; 3]) -> Option<([usize; 2], Vec<u8>)> {
        let (size, mut rgba, tintable) = self.texels(name)?;
        if tintable {
            for p in rgba.as_chunks_mut::<4>().0 {
                for c in 0..3 {
                    p[c] = (f32::from(p[c]) * tint[c].clamp(0.0, 1.0)).round() as u8;
                }
            }
        }
        Some((size, rgba))
    }

    /// The icon cut from its sheet: size, pixels and whether it has one colour.
    fn texels(&mut self, name: &str) -> Option<([usize; 2], Vec<u8>, bool)> {
        let region = self.catalog.as_ref()?.icon_regions.get(name).map(|r| (r.atlas_name.clone(), r.uv));
        let (sheet, uv) = region.unwrap_or((name.to_owned(), [0.0, 0.0, 1.0, 1.0]));
        let img = self.sheet(&sheet)?;
        let px = |t: f32, size: u32| ((t * size as f32).round() as i64).clamp(0, size as i64) as u32;
        let (x, y) = (px(uv[0], img.width), px(uv[1], img.height));
        let w = px(uv[2], img.width).saturating_sub(x).max(1);
        let h = px(uv[3], img.height).saturating_sub(y).max(1);
        let mut rgba = ktx::decode_region(&img, x, y, w, h).ok()?;
        let tintable = img.is_single_channel();
        if tintable {
            for p in rgba.as_chunks_mut::<4>().0 {
                // As the game's UI shader does: thin dark lines inside a shape stay solid but
                // turn darker, only its edge is see-through.
                let m = p[0] as f32 / 255.0;
                let shade = ((0.28 + 0.72 * m.powf(2.4)) * 255.0).round() as u8;
                *p = [shade, shade, shade, (m.powf(0.55).clamp(0.0, 1.0) * 255.0).round() as u8];
            }
        }
        Some(([w as usize, h as usize], rgba, tintable))
    }

    fn cut(&mut self, ctx: &egui::Context, name: &str, small: bool) -> Option<GameIcon> {
        let (mut size, mut rgba, tintable) = self.texels(name)?;
        if small {
            // Aim for about twice the largest small size, for high-density screens.
            while size[0].min(size[1]) >= 2 * (SMALL as usize * 2) {
                (rgba, size) = halve(&rgba, size);
            }
        }
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
        let texture = ctx.load_texture(format!("game-icon {name}"), image, TextureOptions::LINEAR);
        Some(GameIcon { texture, tintable })
    }
}

/// Half size, averaging 2x2 texels with their alpha so edges do not darken.
fn halve(src: &[u8], [w, h]: [usize; 2]) -> (Vec<u8>, [usize; 2]) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = ((y * 2 + dy).min(h - 1) * w + (x * 2 + dx).min(w - 1)) * 4;
                let a = src[i + 3] as u32;
                for c in 0..3 {
                    sum[c] += src[i + c] as u32 * a;
                }
                sum[3] += a;
            }
            for c in 0..3 {
                out.push(sum[c].checked_div(sum[3]).unwrap_or(0) as u8);
            }
            out.push((sum[3] / 4) as u8);
        }
    }
    (out, [nw, nh])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_keeps_colour_at_soft_edges() {
        let src = [200, 100, 50, 255, 0, 0, 0, 0, 200, 100, 50, 255, 0, 0, 0, 0];
        let (px, size) = halve(&src, [2, 2]);
        assert_eq!((px, size), (vec![200, 100, 50, 127], [1, 1]));
    }

    #[test]
    fn icons_come_from_the_atlases() {
        let Some(root) = sky_data::testing::sky_root("icons_come_from_the_atlases") else { return };
        let c = Arc::new(AssetCatalog::load(&root).unwrap());
        let mut icons = Icons::default();
        let ctx = egui::Context::default();
        assert!(icons.get(&ctx, "UiOutfitCape", 16.0).is_none(), "nothing before the catalogue is in");
        icons.set_catalog(&c);
        let cape = icons.get(&ctx, "UiOutfitCape", 16.0).expect("the cape icon");
        assert!(cape.tintable && cape.texture.size()[0] < 110);
        let big = icons.get(&ctx, "UiOutfitCape", 64.0).unwrap();
        assert!(big.texture.size()[0] >= cape.texture.size()[0]);
        assert!(icons.get(&ctx, "NoSuchIcon", 16.0).is_none());
    }
}

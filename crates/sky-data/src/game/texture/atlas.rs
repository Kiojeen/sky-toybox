//! UI atlas sprites: `resource "ImageRegion" "Name" { image = "UIPackedAtlas1", uv = { u0, v0, u1, v1 } }`
//! lines from `UIPackedAtlas.lua`, `UIMapAtlas.lua`, `UiColorAtlas.lua` and the
//! particle regions in `Persistent.lua`. Each region names its atlas image by
//! logical name (see [`super::defs`]) and its rectangle in UV space.

use std::path::Path;

use super::defs::{brace_body, eval_number, parse_props, quoted_strings, strip_comment};

#[derive(Clone, Debug, PartialEq)]
pub struct AtlasRegion {
    /// Sprite name, e.g. `UiMiscHeart`.
    pub name: String,
    /// Logical image name of the atlas, e.g. `UIPackedAtlas1`.
    pub image: String,
    /// `[u0, v0, u1, v1]`, top-left origin.
    pub uv: [f32; 4],
    /// Authored tint (`color = { r, g, b }`), 0..1.
    pub color: Option<[f32; 3]>,
    /// The lua file stem it came from, e.g. `UIPackedAtlas`.
    pub group: String,
}

/// A pixel rectangle inside an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl AtlasRegion {
    /// The region in pixels of a `width` x `height` atlas, clamped to it and at least 1x1.
    pub fn pixel_rect(&self, width: u32, height: u32) -> PixelRect {
        let px = |t: f32, size: u32| ((t * size as f32).round() as i64).clamp(0, size as i64) as u32;
        let (x0, x1) = (px(self.uv[0].min(self.uv[2]), width), px(self.uv[0].max(self.uv[2]), width));
        let (y0, y1) = (px(self.uv[1].min(self.uv[3]), height), px(self.uv[1].max(self.uv[3]), height));
        let x = x0.min(width.saturating_sub(1));
        let y = y0.min(height.saturating_sub(1));
        PixelRect { x, y, w: x1.saturating_sub(x).max(1), h: y1.saturating_sub(y).max(1) }
    }

    /// Cuts this sprite out of the atlas's RGBA8 pixels.
    pub fn crop(&self, rgba: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
        let r = self.pixel_rect(width, height);
        (r.w, r.h, super::channels::crop(rgba, width, height, r.x, r.y, r.w, r.h))
    }
}

/// Parses every `ImageRegion` line of one lua file.
pub fn parse_regions(text: &str, group: &str) -> Vec<AtlasRegion> {
    let mut out = Vec::new();
    for line in text.lines() {
        let code = strip_comment(line.trim());
        let Some(rest) = code.strip_prefix("resource") else { continue };
        let q = quoted_strings(rest);
        if q.first().map(String::as_str) != Some("ImageRegion") {
            continue;
        }
        let (Some(name), Some(body)) = (q.get(1), brace_body(rest)) else { continue };
        let props = parse_props(body);
        let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
        let (Some(image), Some(uv)) = (get("image"), get("uv")) else { continue };
        let nums: Vec<f32> = uv.split(',').filter_map(eval_number).collect();
        let Ok(uv) = <[f32; 4]>::try_from(nums.as_slice()) else { continue };
        let color = get("color").and_then(parse_color);
        out.push(AtlasRegion { name: name.clone(), image: image.to_string(), uv, color, group: group.to_string() });
    }
    out
}

/// `r, g, b` or `r = .., g = .., b = ..`; components above 1 are 0..255.
fn parse_color(s: &str) -> Option<[f32; 3]> {
    let v: Vec<f32> = s
        .split(',')
        .filter_map(|p| eval_number(p.split_once('=').map(|(_, v)| v).unwrap_or(p)))
        .take(3)
        .collect();
    let mut c: [f32; 3] = v.try_into().ok()?;
    if c.iter().any(|&x| x > 1.0) {
        c = c.map(|x| x / 255.0);
    }
    Some(c)
}

/// Every `ImageRegion` from the `.lua` files in a `Data/Resources` folder, in file
/// order (`UIPackedAtlas`, `UIMapAtlas`, `UiColorAtlas`, then the rest by name).
pub fn load_regions(resources: &Path) -> Vec<AtlasRegion> {
    let Ok(entries) = std::fs::read_dir(resources) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lua")))
        .collect();
    let rank = |p: &Path| {
        let n = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let r = ["UIPackedAtlas", "UIMapAtlas", "UiColorAtlas"].iter().position(|k| *k == n).unwrap_or(3);
        (r, n)
    };
    files.sort_by_key(|p| rank(p));
    let mut out = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        if !text.contains("ImageRegion") {
            continue;
        }
        let group = f.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        out.extend(parse_regions(&text, &group));
    }
    out
}

/// Lays sprites out in a grid sheet: `cols` columns, `pad` pixels between cells,
/// each cell as large as the largest sprite; the background is `bg`.
pub fn contact_sheet(sprites: &[(u32, u32, &[u8])], cols: u32, pad: u32, bg: [u8; 4]) -> (u32, u32, Vec<u8>) {
    let cols = cols.max(1).min(sprites.len().max(1) as u32);
    let cw = sprites.iter().map(|s| s.0).max().unwrap_or(1).clamp(1, 4096);
    let ch = sprites.iter().map(|s| s.1).max().unwrap_or(1).clamp(1, 4096);
    let rows = (sprites.len() as u32).div_ceil(cols).max(1);
    let w = (cols * cw + (cols + 1) * pad).min(16384);
    let h = (rows * ch + (rows + 1) * pad).min(16384);
    let mut out = bg.repeat(w as usize * h as usize);
    for (i, &(sw, sh, px)) in sprites.iter().enumerate() {
        let (c, r) = (i as u32 % cols, i as u32 / cols);
        let ox = pad + c * (cw + pad) + (cw - sw.min(cw)) / 2;
        let oy = pad + r * (ch + pad) + (ch - sh.min(ch)) / 2;
        for y in 0..sh.min(ch) {
            for x in 0..sw.min(cw) {
                let (dx, dy) = (ox + x, oy + y);
                if dx >= w || dy >= h {
                    continue;
                }
                let s = (y as usize * sw as usize + x as usize) * 4;
                let d = (dy as usize * w as usize + dx as usize) * 4;
                if let (Some(src), Some(dst)) = (px.get(s..s + 4), out.get_mut(d..d + 4)) {
                    // Straight-alpha "over" onto the background.
                    let a = src[3] as u32;
                    for k in 0..3 {
                        dst[k] = ((src[k] as u32 * a + dst[k] as u32 * (255 - a) + 127) / 255) as u8;
                    }
                    dst[3] = (a + dst[3] as u32 * (255 - a) / 255).min(255) as u8;
                }
            }
        }
    }
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_regions() {
        let text = r#"
-- Autogenerated by uiatlas.  Do not edit manually.
resourceref "Image" "UIPackedAtlas1"
resource "ImageRegion" "UiMiscEmpty" { image = "UIPackedAtlas1", uv = { 0, 0, 1/2048, 1/2048 } }
resource "ImageRegion" "UiMiscHeart" { image = "UIPackedAtlas1", uv = { 0.1875, 0.375, 0.3125, 0.5 }, color = { 255, 128, 0 } }
resource "ImageRegion"		"rubbleR"		{ image = "ParticleAtlas", uv = { 0,   0, 1/8, 1/8 } } -- note
resource "ImageRegion" "Bad" { image = "X", uv = { 0, 0, 1 } }
resource "ImageRegion" "NoImage" { uv = { 0, 0, 1, 1 } }
"#;
        let r = parse_regions(text, "UIPackedAtlas");
        assert_eq!(r.len(), 3);
        assert_eq!(r[1].name, "UiMiscHeart");
        assert_eq!(r[1].color, Some([1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(r[2].image, "ParticleAtlas");
        assert_eq!(r[2].uv[2], 0.125);
        assert_eq!(r[1].pixel_rect(2048, 2048), PixelRect { x: 384, y: 768, w: 256, h: 256 });
        assert_eq!(r[0].pixel_rect(2048, 2048), PixelRect { x: 0, y: 0, w: 1, h: 1 });
        // Degenerate or out-of-range UVs still give a 1x1 rect inside the image.
        let odd = AtlasRegion { uv: [2.0, 2.0, 3.0, -1.0], ..r[0].clone() };
        let pr = odd.pixel_rect(8, 8);
        assert!(pr.x < 8 && pr.y < 8 && pr.w >= 1 && pr.h >= 1);
    }

    #[test]
    fn crops_and_sheets() {
        let img: Vec<u8> = (0..16u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let reg = AtlasRegion { name: "a".into(), image: "x".into(), uv: [0.5, 0.5, 1.0, 1.0], color: None, group: "g".into() };
        let (w, h, px) = reg.crop(&img, 4, 4);
        assert_eq!((w, h), (2, 2));
        assert_eq!(px[0], 10);
        let (sw, sh, sheet) = contact_sheet(&[(w, h, &px), (1, 1, &[1, 2, 3, 255])], 2, 1, [0, 0, 0, 0]);
        assert_eq!((sw, sh), (7, 4));
        assert_eq!(sheet.len(), 7 * 4 * 4);
        let (ew, eh, _) = contact_sheet(&[], 4, 2, [0; 4]);
        assert!(ew >= 1 && eh >= 1);
    }
}

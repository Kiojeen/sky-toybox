//! Loading a whole atlas sheet and cutting finished sprite images out of it.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::PixelRect;
use super::lua::RegionDef;
use super::pixels::{AlphaKind, bleed_transparent, content_rect, place_on, tint, to_straight};
use crate::game::texture::defs::ImageDef;
use crate::game::texture::{Texture, channels};

/// An atlas image as straight-alpha RGBA8, rows top to bottom.
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    /// Logical image name, e.g. `UIPackedAtlas1`.
    pub name: String,
    pub path: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
    /// How the file stored its alpha.
    pub kind: AlphaKind,
}

impl Sheet {
    pub fn new(name: &str, width: u32, height: u32, px: Vec<u8>) -> Result<Self> {
        if width == 0 || height == 0 || px.len() != width as usize * height as usize * 4 {
            bail!("a {width}x{height} image needs {} bytes of pixels, found {}", width as usize * height as usize * 4, px.len());
        }
        Ok(Self { name: name.to_string(), path: None, width, height, px, kind: AlphaKind::Straight })
    }

    /// Reads a `.ktx` or `.png`. `def` is the image's entry in `ImageDefs.lua`, if
    /// any; `kind` overrides how its alpha is read.
    pub fn load(path: &Path, def: Option<&ImageDef>, kind: Option<AlphaKind>) -> Result<Self> {
        let bytes = crate::files::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        let mut name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (width, height, mut px, found) = if bytes.starts_with(b"\x89PNG") {
            let (w, h, px) = crate::image::decode_png_rgba(&bytes).with_context(|| path.display().to_string())?;
            (w, h, px, AlphaKind::Straight)
        } else {
            let tex = Texture::parse(bytes).with_context(|| format!("{} is not a PNG or KTX image", path.display()))?;
            let found = AlphaKind::detect(&tex.header, def);
            let img = tex.decode(0, 0)?;
            (img.width, img.height, img.to_rgba8(), found)
        };
        if let Some(d) = def {
            name = d.name.clone();
        }
        let kind = kind.unwrap_or(found);
        to_straight(&mut px, kind);
        let mut sheet = Sheet::new(&name, width, height, px)?;
        (sheet.path, sheet.kind) = (Some(path.to_path_buf()), kind);
        Ok(sheet)
    }

    /// The pixels of `r`, which is clamped to the sheet.
    pub fn crop(&self, r: PixelRect) -> Vec<u8> {
        channels::crop(&self.px, self.width, self.height, r.x, r.y, r.w, r.h)
    }

    /// The smallest rectangle around the visible pixels inside `r`.
    pub fn trim_rect(&self, r: PixelRect) -> Option<PixelRect> {
        let c = content_rect(&self.crop(r), r.w, r.h, 0)?;
        Some(PixelRect { x: r.x + c.x, y: r.y + c.y, ..c })
    }
}

/// How sprites are cut out and named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpriteExport {
    /// Multiply by the region's `color`.
    pub tint: bool,
    /// Cut transparent borders off.
    pub trim: bool,
    /// Transparent pixels added on each side, after scaling.
    pub padding: u32,
    pub scale: f32,
    /// Keep hard pixel edges when scaling.
    pub nearest: bool,
    /// Centre the sprite on the next power-of-two canvas.
    pub power_of_two: bool,
    /// File name without `.png`; see [`sprite_file_name`].
    pub pattern: String,
}

impl Default for SpriteExport {
    fn default() -> Self {
        Self {
            tint: true,
            trim: false,
            padding: 0,
            scale: 1.0,
            nearest: false,
            power_of_two: false,
            pattern: "{name}".into(),
        }
    }
}

/// Largest side of an exported sprite.
pub const MAX_SPRITE: u32 = 16384;

/// Cuts one sprite out of a sheet. Returns width, height and straight RGBA8 whose
/// invisible pixels carry the colour of the nearest visible ones.
pub fn render_sprite(sheet: &Sheet, region: &RegionDef, opts: &SpriteExport) -> (u32, u32, Vec<u8>) {
    let mut r = region.pixel_rect(sheet.width, sheet.height);
    if opts.trim {
        r = sheet.trim_rect(r).unwrap_or(PixelRect { w: 1, h: 1, ..r });
    }
    let (mut w, mut h, mut px) = (r.w, r.h, sheet.crop(r));
    if let (true, Some(c)) = (opts.tint, region.color) {
        tint(&mut px, c);
    }
    let scale = if opts.scale.is_finite() && opts.scale > 0.0 { opts.scale as f64 } else { 1.0 };
    if scale != 1.0 {
        let side = |v: u32| ((v as f64 * scale).round() as u32).clamp(1, MAX_SPRITE);
        let (nw, nh) = (side(w), side(h));
        px = resize(&px, w, h, nw, nh, opts.nearest);
        (w, h) = (nw, nh);
    }
    let pad = opts.padding.min(1024);
    let mut canvas = (w + 2 * pad, h + 2 * pad);
    if opts.power_of_two {
        canvas = (canvas.0.next_power_of_two(), canvas.1.next_power_of_two());
    }
    if canvas != (w, h) {
        px = place_on(&px, w, h, canvas, (canvas.0 - w) / 2, (canvas.1 - h) / 2, false);
        (w, h) = canvas;
    }
    bleed_transparent(&mut px, w, h);
    (w, h, px)
}

/// Resizes straight-alpha RGBA8, weighting colour by alpha so transparent pixels
/// never darken an edge. Shrinking averages every source pixel it covers.
pub fn resize(rgba: &[u8], w: u32, h: u32, nw: u32, nh: u32, nearest: bool) -> Vec<u8> {
    let (w, h, nw, nh) = (w as usize, h as usize, nw.max(1) as usize, nh.max(1) as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return vec![0; nw * nh * 4];
    }
    if nearest {
        let mut out = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            for x in 0..nw {
                let i = ((2 * y + 1) * h / (2 * nh) * w + (2 * x + 1) * w / (2 * nw)) * 4;
                out.extend_from_slice(&rgba[i..i + 4]);
            }
        }
        return out;
    }
    // Weights of a tent filter, widened when shrinking.
    let weights = |from: usize, to: usize| -> Vec<(usize, Vec<f32>)> {
        let step = from as f32 / to as f32;
        let radius = step.max(1.0);
        (0..to)
            .map(|i| {
                let centre = (i as f32 + 0.5) * step - 0.5;
                let a = (centre - radius).ceil().max(0.0) as usize;
                let b = ((centre + radius).floor() as usize).min(from - 1);
                let mut v: Vec<f32> = (a..=b).map(|s| (1.0 - (s as f32 - centre).abs() / radius).max(0.0)).collect();
                let sum: f32 = v.iter().sum();
                v.iter_mut().for_each(|x| *x /= sum.max(1e-6));
                (a, v)
            })
            .collect()
    };
    let (wx, wy) = (weights(w, nw), weights(h, nh));
    let mut rows = vec![[0f32; 4]; nw * h];
    for y in 0..h {
        for (x, (from, k)) in wx.iter().enumerate() {
            let mut s = [0f32; 4];
            for (j, k) in k.iter().enumerate() {
                let p = &rgba[(y * w + from + j) * 4..][..4];
                let a = p[3] as f32 * k;
                for c in 0..3 {
                    s[c] += p[c] as f32 * a;
                }
                s[3] += a;
            }
            rows[y * nw + x] = s;
        }
    }
    let mut out = Vec::with_capacity(nw * nh * 4);
    for (from, k) in &wy {
        for x in 0..nw {
            let mut s = [0f32; 4];
            for (j, k) in k.iter().enumerate() {
                let p = rows[(from + j) * nw + x];
                for c in 0..4 {
                    s[c] += p[c] * k;
                }
            }
            let a = s[3];
            let c = |v: f32| if a > 1e-4 { (v / a).round().clamp(0.0, 255.0) as u8 } else { 0 };
            out.extend([c(s[0]), c(s[1]), c(s[2]), a.round().clamp(0.0, 255.0) as u8]);
        }
    }
    out
}

/// Placeholders [`sprite_file_name`] knows.
pub const NAME_FIELDS: [(&str, &str); 7] = [
    ("{name}", "Sprite name"),
    ("{image}", "Atlas image name"),
    ("{index}", "Number in the list, from 1"),
    ("{x}", "Left edge in pixels"),
    ("{y}", "Top edge in pixels"),
    ("{w}", "Width in pixels"),
    ("{h}", "Height in pixels"),
];

/// Fills in `pattern` and makes the result safe as a file name (no extension).
/// A `/` in the pattern makes a folder; one in a sprite's name does not.
pub fn sprite_file_name(pattern: &str, region: &RegionDef, index: usize, rect: PixelRect) -> String {
    let safe = |s: &str| -> String {
        let s: String = s.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
        s.trim().trim_end_matches('.').to_string()
    };
    let values = [
        safe(&region.name),
        safe(&region.image),
        format!("{:04}", index + 1),
        rect.x.to_string(),
        rect.y.to_string(),
        rect.w.to_string(),
        rect.h.to_string(),
    ];
    let mut out = String::new();
    let mut rest = pattern;
    while !rest.is_empty() {
        if let Some((i, (key, _))) = NAME_FIELDS.iter().enumerate().find(|(_, (k, _))| rest.starts_with(k)) {
            out.push_str(&values[i]);
            rest = &rest[key.len()..];
        } else if let Some(c) = rest.chars().next() {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    let parts: Vec<String> = out.split(['/', '\\']).map(safe).filter(|p| !p.is_empty() && p != "." && p != "..").collect();
    if parts.is_empty() { "sprite".into() } else { parts.join("/") }
}

/// File names for many sprites: [`sprite_file_name`], numbered where two would
/// write the same file (also on disks that ignore case).
pub fn sprite_file_names(pattern: &str, regions: &[(&RegionDef, PixelRect)]) -> Vec<String> {
    let mut taken: HashSet<String> = HashSet::new();
    regions
        .iter()
        .enumerate()
        .map(|(i, (r, rect))| {
            let name = super::lua::unique_name(&sprite_file_name(pattern, r, i, *rect), |n| taken.contains(&n.to_lowercase()));
            taken.insert(name.to_lowercase());
            name
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8x8: a 2x2 white dot at (3, 2), black and transparent elsewhere.
    fn dot() -> Sheet {
        let mut px = vec![0u8; 8 * 8 * 4];
        for (x, y) in [(3, 2), (4, 2), (3, 3), (4, 3)] {
            px[(y * 8 + x) * 4..][..4].copy_from_slice(&[255; 4]);
        }
        Sheet::new("Dot", 8, 8, px).unwrap()
    }

    fn region(x: u32, y: u32, w: u32, h: u32) -> RegionDef {
        RegionDef::from_pixels("Dot", "Sheet", PixelRect { x, y, w, h }, 8, 8)
    }

    #[test]
    fn sprites_trim_pad_scale_and_tint_without_fringes() {
        let s = dot();
        let raw = SpriteExport { tint: false, ..Default::default() };
        let (w, h, px) = render_sprite(&s, &region(2, 1, 4, 4), &raw);
        assert_eq!((w, h), (4, 4));
        assert_eq!([px[(4 + 1) * 4 + 3], px[3]], [255, 0]);
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[..3] == [255; 3]), "transparent pixels carry the sprite's colour");

        let (w, h, px) = render_sprite(&s, &region(0, 0, 8, 8), &SpriteExport { trim: true, ..raw.clone() });
        assert_eq!((w, h, px), (2, 2, vec![255; 16]));
        let o = SpriteExport { trim: true, padding: 1, power_of_two: true, ..raw.clone() };
        assert_eq!(render_sprite(&s, &region(0, 0, 8, 8), &o).0, 4);
        let o = SpriteExport { trim: true, padding: 2, power_of_two: true, ..raw.clone() };
        let (w, h, px) = render_sprite(&s, &region(0, 0, 8, 8), &o);
        assert_eq!((w, h), (8, 8));
        assert_eq!(content_rect(&px, 8, 8, 0), Some(PixelRect { x: 3, y: 3, w: 2, h: 2 }));

        for scale in [0.37, 0.5, 1.5, 3.0] {
            let (w, _, px) = render_sprite(&s, &region(0, 0, 8, 8), &SpriteExport { scale, ..raw.clone() });
            assert_eq!(w, (8.0 * scale).round() as u32);
            assert!(px.as_chunks::<4>().0.iter().all(|p| p[..3] == [255; 3]), "no dark fringe at {scale}");
            assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        }
        let mut r = region(3, 2, 2, 2);
        r.color = Some([1.0, 0.5, 0.0]);
        assert_eq!(render_sprite(&s, &r, &SpriteExport::default()).2[..4], [255, 128, 0, 255]);
        assert_eq!(render_sprite(&s, &r, &raw).2[..4], [255; 4]);
        // Nothing visible: still an image.
        assert_eq!(render_sprite(&s, &region(0, 5, 3, 3), &SpriteExport { trim: true, ..raw }).0, 1);
    }

    #[test]
    fn resizing() {
        let px: Vec<u8> = [[10u8, 20, 30, 255], [50, 60, 70, 255]].concat();
        assert_eq!(resize(&px, 2, 1, 2, 1, false), px);
        assert_eq!(resize(&px, 2, 1, 1, 1, false), [30, 40, 50, 255]);
        assert_eq!(resize(&px, 2, 1, 4, 1, true), [[10u8, 20, 30, 255]; 2].concat().into_iter().chain([[50u8, 60, 70, 255]; 2].concat()).collect::<Vec<_>>());
    }

    #[test]
    fn file_names() {
        let mut r = region(1, 2, 3, 4);
        r.name = "Ui/Heart: big".into();
        let rect = r.pixel_rect(8, 8);
        assert_eq!(sprite_file_name("{name}", &r, 0, rect), "Ui_Heart_ big");
        assert_eq!(sprite_file_name("{image}/{index}_{name}_{x}_{y}_{w}x{h}", &r, 6, rect), "Sheet/0007_Ui_Heart_ big_1_2_3x4");
        assert_eq!(sprite_file_name("../../{nope}", &r, 0, rect), "{nope}");
        assert_eq!(sprite_file_name("", &r, 0, rect), "sprite");
        r.name = "{index}".into();
        assert_eq!(sprite_file_name("{name}", &r, 0, rect), "{index}", "names are not expanded twice");
        let (a, mut b) = (region(0, 0, 1, 1), region(0, 0, 1, 1));
        b.name = "DOT".into();
        assert_eq!(sprite_file_names("{name}", &[(&a, rect), (&b, rect), (&a, rect)]), ["Dot", "DOT_2", "Dot_3"]);
    }

    #[test]
    fn loads_png() {
        let dir = std::env::temp_dir().join(format!("toybox-sheet-{}", std::process::id()));
        let path = dir.join("Mine.png");
        let s = dot();
        crate::game::texture::export::write_rgba8(&path, 8, 8, &s.px, true).unwrap();
        let back = Sheet::load(&path, None, None).unwrap();
        assert_eq!((back.name.as_str(), back.width, &back.px, back.kind), ("Mine", 8, &s.px, AlphaKind::Straight));
        std::fs::write(&path, b"nonsense").unwrap();
        assert!(format!("{:#}", Sheet::load(&path, None, None).unwrap_err()).contains("not a PNG or KTX"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `UiMiscHeart` is a white heart in its own 256x256 cell of a one-channel
    /// sheet: upright, centred, and cut exactly at the cell. Needs an install.
    #[test]
    fn heart_is_upright_and_exact() {
        use crate::game::texture::catalog::TextureCatalog;
        let Some(root) = crate::testing::game_root("atlas_sheet") else { return };
        let Ok(cat) = TextureCatalog::open(&root) else { return };
        let Some((region, Some(at))) = cat.sprite("UiMiscHeart") else { return };
        let region = RegionDef { uv: region.uv.map(f64::from), ..RegionDef::from_pixels(&region.name, &region.image, PixelRect { x: 0, y: 0, w: 1, h: 1 }, 1, 1) };
        let entry = &cat.entries[at];
        let sheet = Sheet::load(&entry.path, cat.defs.for_file(&entry.stem).first().copied(), None).unwrap();
        assert_eq!(sheet.kind, AlphaKind::Mask);
        let rect = region.pixel_rect(sheet.width, sheet.height);
        assert_eq!(rect, PixelRect { x: 384, y: 768, w: 256, h: 256 });
        let (w, h, px) = render_sprite(&sheet, &region, &SpriteExport::default());
        assert!(px.as_chunks::<4>().0.iter().all(|p| p[..3] == [255; 3]), "white with no fringe");
        let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize] as u32;
        let c = content_rect(&px, w, h, 16).unwrap();
        // Mirrored left to right about the centre of the cell, to the pixel.
        assert!((c.x as i32 - (w - c.x - c.w) as i32).abs() <= 1, "{c:?}");
        // Two lobes near the top, one point at the bottom.
        let runs = |y: u32| (1..w).filter(|&x| alpha(x, y) > 127 && alpha(x - 1, y) <= 127).count();
        assert_eq!(runs(c.y + c.h / 12), 2, "two lobes on top");
        assert_eq!(runs(c.y + c.h - 1 - c.h / 12), 1, "one point below");
        // The cell's border is clear, so a crop off by a pixel would not cut it.
        assert!(c.x > 0 && c.y > 0 && c.x + c.w < w && c.y + c.h < h, "{c:?}");
        // Same pixels as the file's own decoder gives at that place.
        let raw = Texture::load(&entry.path).unwrap().decode(0, 0).unwrap().to_rgba8();
        for (x, y) in [(0, 0), (128, 128), (c.x, c.y + 60), (255, 255)] {
            assert_eq!(alpha(x, y), raw[(((768 + y) * 2048 + 384 + x) * 4) as usize] as u32);
        }
    }

    /// White sprites of the premultiplied sheets stay white at their soft edges.
    #[test]
    fn premultiplied_sheets_have_no_dark_fringes() {
        use crate::game::texture::catalog::TextureCatalog;
        let Some(root) = crate::testing::game_root("atlas_sheet") else { return };
        let Ok(cat) = TextureCatalog::open(&root) else { return };
        let mut checked = 0;
        for name in ["UIPremulAtlas1", "UIPremulAtlas2", "UIPremulAtlas4", "UIAtlas3", "UiColorAtlas1"] {
            let Some(at) = cat.index_of(name) else { continue };
            let entry = &cat.entries[at];
            let def = cat.defs.for_file(&entry.stem).first().copied();
            let sheet = Sheet::load(&entry.path, def, None).unwrap();
            assert_ne!(sheet.kind, AlphaKind::Straight, "{name}");
            for r in cat.sprites_of(at) {
                let rect = r.pixel_rect(sheet.width, sheet.height);
                let px = sheet.crop(rect);
                let px = px.as_chunks::<4>().0;
                let solid: Vec<_> = px.iter().filter(|p| p[3] >= 250).collect();
                let soft: Vec<_> = px.iter().filter(|p| (48..208).contains(&p[3])).collect();
                let white = solid.iter().filter(|p| p[..3].iter().all(|&c| c >= 250)).count();
                if solid.len() < 200 || soft.len() < 50 || white * 1000 < solid.len() * 999 {
                    continue;
                }
                let mean = soft.iter().map(|p| p[1] as f32).sum::<f32>() / soft.len() as f32;
                // Left premultiplied they would average about 180; BC7 noise costs the rest.
                assert!(mean > 225.0, "{} on {name}: soft white edges average {mean}", r.name);
                checked += 1;
            }
        }
        assert!(checked > 0, "no white sprite found to check");
    }
}

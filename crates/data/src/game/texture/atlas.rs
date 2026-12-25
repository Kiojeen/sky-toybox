//! UI atlas sprites: `resource "ImageRegion" "Name" { image = "UIPackedAtlas1", uv = { u0, v0, u1, v1 } }`
//! lines from `UIPackedAtlas.lua`, `UIMapAtlas.lua`, `UiColorAtlas.lua` and the
//! particle regions in `Persistent.lua`. Each region names its atlas image by
//! logical name (see [`super::defs`]) and its rectangle in UV space.
//!
//! * [`lua`]: the full reader (line numbers, problems, expressions) and writer.
//! * [`pixels`]: straight alpha, tint, trim, sprite detection, unused space.
//! * [`pack`]: building new sheets and filling free space.
//! * [`sheet`]: loading a sheet and cutting finished sprite images from it.

pub mod doc;
pub mod lua;
pub mod pack;
pub mod pixels;
pub mod project;
pub mod sheet;

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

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
        rect_from_uv(self.uv.map(f64::from), width, height)
    }

    /// Cuts this sprite out of the atlas's RGBA8 pixels.
    pub fn crop(&self, rgba: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
        let r = self.pixel_rect(width, height);
        (r.w, r.h, super::channels::crop(rgba, width, height, r.x, r.y, r.w, r.h))
    }
}

/// Whole pixels of a UV rectangle, clamped to the image and at least 1x1.
pub fn rect_from_uv(uv: [f64; 4], width: u32, height: u32) -> PixelRect {
    let px = |t: f64, size: u32| ((t * size as f64).round() as i64).clamp(0, size as i64) as u32;
    let (x0, x1) = (px(uv[0].min(uv[2]), width), px(uv[0].max(uv[2]), width));
    let (y0, y1) = (px(uv[1].min(uv[3]), height), px(uv[1].max(uv[3]), height));
    let x = x0.min(width.saturating_sub(1));
    let y = y0.min(height.saturating_sub(1));
    PixelRect { x, y, w: x1.saturating_sub(x).max(1), h: y1.saturating_sub(y).max(1) }
}

/// Parses every `ImageRegion` of one lua file, skipping what cannot be read.
/// [`lua::parse_lua`] also reports line numbers and problems.
pub fn parse_regions(text: &str, group: &str) -> Vec<AtlasRegion> {
    lua::parse_lua(text).regions.iter().map(|r| r.to_atlas_region(group)).collect()
}

/// Fails when `path` is inside a Sky install, so a tool never changes the game's
/// files. Symlinks and folders that do not exist yet are followed.
pub fn ensure_outside_install(path: &Path) -> Result<()> {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    // Resolve the part that exists, then put the rest back.
    let mut existing = full.as_path();
    let mut rest = PathBuf::new();
    let resolved = loop {
        if let Ok(p) = existing.canonicalize() {
            break p.join(&rest);
        }
        match (existing.parent(), existing.file_name()) {
            (Some(p), Some(n)) => {
                rest = if rest.as_os_str().is_empty() { PathBuf::from(n) } else { Path::new(n).join(&rest) };
                existing = p;
            }
            _ => break full.clone(),
        }
    };
    for p in [&full, &resolved] {
        if let Some(game) = p.ancestors().skip(1).chain([p.as_path()]).find(|a| crate::game::install::looks_like_sky_assets(a)) {
            bail!("{} is inside the game's folder ({}). Choose a folder of your own.", path.display(), game.display());
        }
    }
    Ok(())
}

/// One of the game's Lua files that cuts atlases into sprites.
#[derive(Clone, Debug)]
pub struct LuaFile {
    pub path: PathBuf,
    pub atlas: lua::LuaAtlas,
}

impl LuaFile {
    /// File name without extension, e.g. `UIPackedAtlas`.
    pub fn stem(&self) -> String {
        self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()
    }
}

/// Every `.lua` file of a `Data/Resources` folder that defines regions, in the
/// order `UIPackedAtlas`, `UIMapAtlas`, `UiColorAtlas`, then the rest by name.
pub fn load_lua_files(resources: &Path) -> Vec<LuaFile> {
    let Ok(entries) = crate::files::read_dir(resources) else {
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
    files
        .into_iter()
        .filter_map(|path| {
            let text = crate::files::read_to_string(&path).ok().filter(|t| t.contains("ImageRegion"))?;
            Some(LuaFile { atlas: lua::parse_lua(&text), path })
        })
        .filter(|f| !f.atlas.regions.is_empty())
        .collect()
}

/// Every `ImageRegion` from the `.lua` files in a `Data/Resources` folder, in the
/// order of [`load_lua_files`].
pub fn load_regions(resources: &Path) -> Vec<AtlasRegion> {
    load_lua_files(resources)
        .iter()
        .flat_map(|f| {
            let group = f.stem();
            f.atlas.regions.iter().map(move |r| r.to_atlas_region(&group))
        })
        .collect()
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

    #[test]
    fn refuses_the_game_folder() {
        let dir = std::env::temp_dir().join(format!("toybox-atlas-guard-{}", std::process::id()));
        let game = dir.join("Sky/data/assets");
        for p in ["initial/Data/Resources", "images", "meshes", "dawn", "dusk"] {
            std::fs::create_dir_all(game.join(p)).unwrap();
        }
        std::fs::create_dir_all(dir.join("mine")).unwrap();
        for bad in ["Sky/data/assets/initial/Data/Resources/UIPackedAtlas.lua", "Sky/data/assets/new/folder/a.png", "mine/../Sky/a.lua", "Sky"] {
            assert!(ensure_outside_install(&dir.join(bad)).is_err(), "{bad}");
        }
        assert!(ensure_outside_install(&dir.join("mine/a.lua")).is_ok());
        assert!(ensure_outside_install(&dir.join("mine/not/there/yet.lua")).is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&game, dir.join("mine/link")).unwrap();
            assert!(ensure_outside_install(&dir.join("mine/link/a.png")).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The game's own files: every entry is read, written back in the same layout
    /// and cut to the same pixels. Skipped without an install.
    #[test]
    fn game_atlas_files_round_trip() {
        let Some(root) = crate::testing::game_root("atlas") else { return };
        let dir = crate::game::install::assets_dir(&root).join("initial/Data/Resources");
        for (file, at_least) in [("UIPackedAtlas", 2000), ("UIMapAtlas", 50), ("UiColorAtlas", 4), ("Persistent", 300)] {
            let Ok(text) = crate::files::read_to_string(dir.join(format!("{file}.lua"))) else { continue };
            let a = lua::parse_lua(&text);
            assert!(a.issues.is_empty(), "{file}: {:?}", a.issues);
            // Nothing that looks like an entry is dropped.
            let entries = text.lines().filter(|l| l.trim_start().starts_with("resource \"ImageRegion\"")).count();
            assert_eq!(a.regions.len(), entries, "{file}");
            assert!(entries >= at_least, "{file}: {entries}");
            let lines: Vec<&str> = text.lines().collect();
            for r in &a.regions {
                assert!(lines[r.line.unwrap() - 1].contains(&format!("\"{}\"", r.name)));
            }
            let out = lua::write_lua(&a.regions, "Autogenerated by uiatlas.  Do not edit manually.");
            let back = lua::parse_lua(&out);
            let sorted = |mut v: Vec<String>| {
                v.sort();
                v
            };
            assert_eq!(sorted(back.images), sorted(a.images));
            assert_eq!(back.regions.len(), a.regions.len());
            for size in [512, 1024, 2048, 4096] {
                for r in &a.regions {
                    let b = back.regions.iter().find(|b| b.name == r.name).unwrap();
                    assert_eq!(b.pixel_rect(size, size), r.pixel_rect(size, size), "{}", r.name);
                }
            }
            // The tool-made files come out byte for byte, except entries written as fractions.
            if file != "Persistent" {
                let plain = |t: &str| t.split("\r\n").filter(|l| !l.contains('/')).map(str::to_string).collect::<Vec<_>>();
                assert_eq!(plain(&out).join("\n").replace("0.000488281", ""), {
                    let mut want = plain(&text).join("\n");
                    if text.contains("1/2048") {
                        let heart = out.split("\r\n").find(|l| l.contains("UiMiscEmpty")).unwrap().replace("0.000488281", "");
                        want = want.replacen("resource \"ImageRegion\"", &format!("{heart}\nresource \"ImageRegion\""), 1);
                    }
                    want
                }, "{file}");
            }
        }
    }
}

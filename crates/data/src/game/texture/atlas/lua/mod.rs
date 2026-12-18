//! Reading and writing the Lua that cuts an atlas into sprites.
//!
//! ```lua
//! resourceref "Image" "UIPackedAtlas1"
//!
//! resource "ImageRegion" "UiMiscHeart" { image = "UIPackedAtlas1", uv = { 0.1875, 0.375, 0.3125, 0.5 }, color = { 1, 0.5, 0 } }
//! ```
//!
//! [`parse_lua`] reads the game's files and hand-written ones: tables may span
//! lines, numbers may be expressions (`(0+422)/512`, `1/8`, `.25`) or use
//! constants set earlier in the file (`local S = 2048`), and comments are
//! skipped. A bad entry becomes a [`LuaIssue`] with its line number and the rest
//! of the file is still read. [`write_lua`] writes the layout the game's own
//! atlas tool uses, which [`parse_lua`] reads back to the same pixels.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::{AtlasRegion, PixelRect};

/// One sprite of an atlas, as a Lua file defines it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionDef {
    /// Sprite name, e.g. `UiMiscHeart`.
    pub name: String,
    /// Logical name of the atlas image, e.g. `UIPackedAtlas1`.
    pub image: String,
    /// `[u0, v0, u1, v1]`, top-left origin.
    pub uv: [f64; 4],
    /// Tint (`color = { r, g, b }`), 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// Any other `key = value` of the entry, kept as written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<(String, String)>,
    /// Line of the entry in the file it was read from (1-based).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

impl RegionDef {
    /// A region covering `rect` (pixels) of a `width` x `height` image.
    pub fn from_pixels(name: &str, image: &str, rect: PixelRect, width: u32, height: u32) -> Self {
        let mut r = RegionDef { name: name.into(), image: image.into(), uv: [0.0; 4], color: None, extra: Vec::new(), line: None };
        r.set_px([rect.x as f64, rect.y as f64, (rect.x + rect.w) as f64, (rect.y + rect.h) as f64], width, height);
        r
    }

    /// `[x0, y0, x1, y1]` in (possibly fractional) pixels, ordered.
    pub fn px(&self, width: u32, height: u32) -> [f64; 4] {
        let (w, h) = (width as f64, height as f64);
        let [a, b, c, d] = self.uv;
        [a.min(c) * w, b.min(d) * h, a.max(c) * w, b.max(d) * h]
    }

    /// Sets the UVs from `[x0, y0, x1, y1]` in pixels.
    pub fn set_px(&mut self, px: [f64; 4], width: u32, height: u32) {
        let (w, h) = (width.max(1) as f64, height.max(1) as f64);
        self.uv = [px[0] / w, px[1] / h, px[2] / w, px[3] / h];
    }

    /// The whole pixels of the region, clamped to the image and at least 1x1.
    pub fn pixel_rect(&self, width: u32, height: u32) -> PixelRect {
        super::rect_from_uv(self.uv, width, height)
    }

    pub fn to_atlas_region(&self, group: &str) -> AtlasRegion {
        AtlasRegion {
            name: self.name.clone(),
            image: self.image.clone(),
            uv: self.uv.map(|v| v as f32),
            color: self.color,
            group: group.to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The entry could not be read and was left out.
    Error,
    /// The entry was read, but something about it looks wrong.
    Warning,
}

/// A problem on one line of a Lua file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LuaIssue {
    /// 1-based.
    pub line: usize,
    pub severity: Severity,
    pub message: String,
}

impl std::fmt::Display for LuaIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// What a Lua file says about atlases.
#[derive(Clone, Debug, Default)]
pub struct LuaAtlas {
    pub regions: Vec<RegionDef>,
    /// Atlas images in order: `resourceref "Image"` lines that regions use, then
    /// any other image a region names.
    pub images: Vec<String>,
    /// Sorted by line.
    pub issues: Vec<LuaIssue>,
}

impl LuaAtlas {
    pub fn errors(&self) -> impl Iterator<Item = &LuaIssue> {
        self.issues.iter().filter(|i| i.severity == Severity::Error)
    }

    pub fn regions_of<'a>(&'a self, image: &'a str) -> impl Iterator<Item = &'a RegionDef> {
        self.regions.iter().filter(move |r| r.image.eq_ignore_ascii_case(image))
    }
}

mod lex;
mod parse;
mod write;

pub use parse::parse_lua;
pub use write::{format_number, name_problem, region_line, unique_name, write_json, write_lua};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_lines_expressions_and_constants() {
        let a = parse_lua(
            r#"
-- comment with resource "ImageRegion" "No" { image = "X", uv = { 0, 0, 1, 1 } }
resourceref "Image" "Unused"
resourceref "Image" "UIPackedAtlas1"
resource "ImageRegion" "A" { image = "UIPackedAtlas1", uv = { 0, 0, 1/2048, 1/2048 } }
resource "ImageRegion" "B" { image = "UIPremulAtlas4", uv = { 0/512, 78/512, (0+422)/512, (78+78)/512 } }
--resource "ImageRegion" "" { image = "T", uv = { 2/3, 2/3, 3/3, 3/3 } }
resource "ImageRegion" "C"	{ image = "P", uv = { .75, .25, 1, .5 }, color = { 255, 128, 0 }, scale = { 1, 2 }, flag = true } -- note
local S = 1/1024
resource "ImageRegion" 'D' {
    image = 'P',
    uv = { 16*S, 32*S, 48*S, 64*S; },
    color = { b = 1, g = 0.5, r = 0.25 },
}
if PLATFORM == "ps4" then
    resource "ImageRegion" "E" { image = "P", uv = { -0 + 0, 2e-1, 1, 1 } }
end
--[[ resource "ImageRegion" "F" { image = "P",
 uv = { 0, 0, 1, 1 } } ]]
"#,
        );
        assert!(a.issues.is_empty(), "{:?}", a.issues);
        let names: Vec<&str> = a.regions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C", "D", "E"]);
        assert_eq!(a.images, ["UIPackedAtlas1", "UIPremulAtlas4", "P"]);
        assert_eq!(a.regions[1].pixel_rect(512, 256), PixelRect { x: 0, y: 39, w: 422, h: 39 });
        assert_eq!(a.regions[2].color, Some([1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(a.regions[2].extra, [("scale".to_string(), "{ 1, 2 }".to_string()), ("flag".into(), "true".into())]);
        assert_eq!(a.regions[3].pixel_rect(1024, 1024), PixelRect { x: 16, y: 32, w: 32, h: 32 });
        assert_eq!(a.regions[3].color, Some([0.25, 0.5, 1.0]));
        assert_eq!((a.regions[0].line, a.regions[3].line), (Some(5), Some(10)));
    }

    #[test]
    fn bad_entries_name_their_line_and_keep_the_rest() {
        let text = "resource \"ImageRegion\" \"Ok1\" { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Three\" { image = \"A\", uv = { 0, 0, 1 } }\n\
                    resource \"ImageRegion\" \"Open\" { image = \"A\", uv = { 0, 0, 1, 1 }\n\
                    resource \"ImageRegion\" \"Ok2\" { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Quote { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Comma\" { image = \"A\" uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Word\" { image = \"A\", uv = { 0, x, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Zero\" { image = \"A\", uv = { 0, 1/0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"NoUv\" { image = \"A\" }\n\
                    resource \"ImageRegion\" { image = \"A\", uv = { 0, 0, 1, 1 } }\n\
                    resource \"ImageRegion\" \"Ok3\" { image = \"A\", uv = { 0, 0, 1, 1 }, color = { 1, 1 } }\n\
                    resource \"ImageRegion\" \"Ok3\" { image = \"A\", uv = { 0, 0, 2, 1 } }";
        let a = parse_lua(text);
        let names: Vec<&str> = a.regions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Ok1", "Ok2", "Ok3", "Ok3"], "{:#?}", a.issues);
        let error_lines: Vec<usize> = a.errors().map(|i| i.line).collect();
        for l in [2, 3, 5, 6, 7, 8, 9, 10] {
            assert!(error_lines.contains(&l), "line {l} should be reported: {:#?}", a.issues);
        }
        assert!(a.issues.iter().any(|i| i.line == 11 && i.severity == Severity::Warning));
        assert!(a.issues.iter().any(|i| i.line == 12 && i.message.contains("already defined on line 11")));
        assert!(a.issues.iter().any(|i| i.line == 12 && i.message.contains("outside")));
        assert_eq!(a.issues.iter().find(|i| i.line == 2).unwrap().to_string(), "line 2: Three: uv needs 4 numbers, found 3");
    }

    #[test]
    fn garbage_never_panics() {
        let good = r#"resource "ImageRegion" "é" { image = "A", uv = { (0+1)/2, -.5, 0x10/32, 1 }, color = { 1, 0, 0 } } --[==[ x ]==]"#;
        for i in 0..=good.len() {
            if good.is_char_boundary(i) {
                parse_lua(&good[..i]);
                parse_lua(&good[i..]);
                parse_lua(&format!("{}{}{}", &good[..i], "{(\"-", &good[i..]));
            }
        }
        parse_lua(&"{".repeat(5000));
        parse_lua(&format!("x = {}", "(".repeat(500)));
        parse_lua(&format!("resource \"ImageRegion\" \"a\" {}", "{".repeat(3000)));
        parse_lua("--[[ never ends");
        assert_eq!(parse_lua("").regions.len(), 0);
    }

    #[test]
    fn writes_what_it_reads() {
        // Every pixel edge of common sheet sizes survives six digits.
        for size in [512u32, 1000, 2048, 4096, 16384] {
            let regions: Vec<RegionDef> = (0..64)
                .map(|i| {
                    let (x, y) = (i * size / 80, i * 3 % size.min(200));
                    let rect = PixelRect { x, y, w: 1 + i, h: 1 + i * 2 };
                    let mut r = RegionDef::from_pixels(&format!("S{i}"), if i < 40 { "A" } else { "B" }, rect, size, size);
                    r.color = (i % 3 == 0).then(|| [i as f32 / 255.0, 0.5, 1.0].map(|v: f32| (v * 255.0).round() / 255.0));
                    r
                })
                .collect();
            let text = write_lua(&regions, "Test\nTwo lines");
            let back = parse_lua(&text);
            assert!(back.issues.is_empty(), "{:?}", back.issues);
            assert_eq!(back.images, ["A", "B"]);
            assert_eq!(back.regions.len(), regions.len());
            for (a, b) in regions.iter().zip(&back.regions) {
                assert_eq!((&a.name, &a.image), (&b.name, &b.image));
                assert_eq!(a.pixel_rect(size, size), b.pixel_rect(size, size));
                let u8s = |c: Option<[f32; 3]>| c.map(|c| c.map(|v| (v * 255.0).round() as u8));
                assert_eq!(u8s(a.color), u8s(b.color));
            }
        }
        let odd = RegionDef {
            name: "Quote \" and \\".into(),
            image: "A".into(),
            uv: [0.1, 0.2, 0.30000001, 1.0],
            color: Some([1.0, 0.0, 0.2]),
            extra: vec![("flag".into(), "true".into())],
            line: None,
        };
        let back = parse_lua(&region_line(&odd));
        assert_eq!(back.regions[0].name, odd.name);
        assert_eq!(back.regions[0].extra, odd.extra);
        assert_eq!(region_line(&back.regions[0]), region_line(&odd));
    }

    #[test]
    fn numbers_like_the_game() {
        for (v, s) in [(0.0, "0"), (1.0, "1"), (0.0625, "0.0625"), (1411.0 / 2048.0, "0.688965"), (1.0 / 2048.0, "0.000488281"), (-0.25, "-0.25")] {
            assert_eq!(format_number(v), s);
        }
        assert_eq!(format_number(f64::NAN), "0");
    }

    #[test]
    fn names_and_json() {
        assert_eq!(unique_name("A", |_| false), "A");
        assert_eq!(unique_name("A", |n| n == "A" || n == "A_2"), "A_3");
        assert_eq!(unique_name("A_2", |n| n == "A_2"), "A_3");
        assert!(name_problem("UiMiscHeart").is_none());
        for bad in ["", " ", " a", "a\"b", "a\nb"] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        let r = [RegionDef::from_pixels("A", "Sheet", PixelRect { x: 1, y: 2, w: 3, h: 4 }, 8, 8)];
        let v: serde_json::Value = serde_json::from_str(&write_json(&[("Sheet", Some((8, 8)), &r)])).unwrap();
        assert_eq!(v[0]["regions"][0]["pixels"], serde_json::json!([1, 2, 3, 4]));
        assert_eq!(v[0]["size"], serde_json::json!([8, 8]));
    }
}

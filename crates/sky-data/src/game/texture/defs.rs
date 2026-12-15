//! `ImageDefs.lua`: the game's list of images by logical name, with the source
//! file each comes from and its import settings, e.g.
//!
//! ```lua
//! resourcedef "Image" "CliffSh" { source = "CliffSh.png", gammaCorrection = false, isNormal = true }
//! ```
//!
//! A `.ktx` file is named after its source file (`CliffSh.ktx`), so one file can
//! back several logical names. The comment headings between groups (`-- UI`,
//! `-- MATERIALS NORMALS`) are kept as each definition's section.

use std::collections::HashMap;
use std::path::Path;

/// One `resourcedef "Image"` (or `resource "Image"`) line.
#[derive(Clone, Debug)]
pub struct ImageDef {
    /// Logical name, e.g. `UIPackedAtlas1`.
    pub name: String,
    /// The `source` file as written, e.g. `UIPackedAtlas1.png`.
    pub source: String,
    /// `source` without folders and extension: the `.ktx` file stem.
    pub file_stem: String,
    /// The nearest comment heading above the line.
    pub section: String,
    /// Inside an `if PLATFORM ...` block.
    pub conditional: bool,
    /// Every `key = value` setting, values unquoted.
    pub props: Vec<(String, String)>,
}

impl ImageDef {
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn flag(&self, key: &str) -> Option<bool> {
        match self.prop(key)? {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    pub fn is_normal(&self) -> bool {
        self.flag("isNormal") == Some(true)
    }

    /// `gammaCorrection`: the engine treats the image as sRGB unless this is false.
    pub fn gamma_correction(&self) -> bool {
        self.flag("gammaCorrection") != Some(false)
    }

    pub fn is_premultiplied(&self) -> bool {
        self.flag("isPremul") == Some(true) || self.flag("isPremulRGB") == Some(true)
    }

    pub fn is_icon(&self) -> bool {
        self.flag("isIcon") == Some(true)
    }

    pub fn mips_disabled(&self) -> bool {
        self.flag("disableMips") == Some(true)
    }

    pub fn compression(&self) -> Option<u32> {
        self.prop("compression")?.parse().ok()
    }
}

/// All image definitions with lookups by logical name and by file stem.
#[derive(Clone, Debug, Default)]
pub struct ImageDefs {
    pub defs: Vec<ImageDef>,
    by_name: HashMap<String, usize>,
    by_stem: HashMap<String, Vec<usize>>,
}

impl ImageDefs {
    /// Reads `ImageDefs.lua`; a missing or unreadable file gives an empty set.
    pub fn load(path: &Path) -> ImageDefs {
        std::fs::read_to_string(path).map(|t| ImageDefs::parse(&t)).unwrap_or_default()
    }

    pub fn parse(text: &str) -> ImageDefs {
        let mut defs = Vec::new();
        let mut section = String::new();
        let mut depth = 0i32;
        for line in text.lines() {
            let t = line.trim();
            if let Some(c) = t.strip_prefix("--") {
                let c = c.trim().trim_matches('-').trim();
                if !c.is_empty() && c.len() < 80 && !c.contains("resourcedef") {
                    section = c.to_string();
                }
                continue;
            }
            let code = strip_comment(t);
            if code.starts_with("if ") {
                depth += 1;
            } else if code == "end" {
                depth = (depth - 1).max(0);
            }
            let Some(rest) = code.strip_prefix("resourcedef").or_else(|| code.strip_prefix("resource")) else {
                continue;
            };
            let quoted = quoted_strings(rest);
            if quoted.first().map(String::as_str) != Some("Image") {
                continue;
            }
            let Some(name) = quoted.get(1) else { continue };
            let Some(body) = brace_body(rest) else { continue };
            let props = parse_props(body);
            let Some(source) = props.iter().find(|(k, _)| k == "source").map(|(_, v)| v.clone()) else {
                continue;
            };
            defs.push(ImageDef {
                name: name.clone(),
                file_stem: file_stem(&source),
                source,
                section: section.clone(),
                conditional: depth > 0,
                props,
            });
        }
        ImageDefs::from_defs(defs)
    }

    pub fn from_defs(defs: Vec<ImageDef>) -> ImageDefs {
        let mut by_name = HashMap::new();
        let mut by_stem: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, d) in defs.iter().enumerate() {
            by_name.entry(d.name.clone()).or_insert(i);
            by_stem.entry(d.file_stem.to_ascii_lowercase()).or_default().push(i);
        }
        ImageDefs { defs, by_name, by_stem }
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// The first definition with this logical name.
    pub fn get(&self, name: &str) -> Option<&ImageDef> {
        self.by_name.get(name).map(|&i| &self.defs[i])
    }

    /// Every definition backed by the file with this stem (case-insensitive).
    pub fn for_file(&self, stem: &str) -> Vec<&ImageDef> {
        self.by_stem
            .get(&stem.to_ascii_lowercase())
            .map(|v| v.iter().map(|&i| &self.defs[i]).collect())
            .unwrap_or_default()
    }

    /// The file stem a logical name loads, or the name itself when it is not defined.
    pub fn resolve<'a>(&'a self, name: &'a str) -> &'a str {
        self.get(name).map(|d| d.file_stem.as_str()).unwrap_or(name)
    }
}

/// `Data/Images/Foo/Bar.png` -> `Bar`.
pub fn file_stem(source: &str) -> String {
    let base = source.rsplit(['/', '\\']).next().unwrap_or(source);
    match base.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => base.to_string(),
    }
}

/// Drops a trailing `-- comment` that is not inside a string.
pub(crate) fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let b = line.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => in_str = !in_str,
            b'-' if !in_str && b.get(i + 1) == Some(&b'-') => return line[..i].trim_end(),
            _ => {}
        }
    }
    line
}

/// Every `"..."` string in order.
pub(crate) fn quoted_strings(s: &str) -> Vec<String> {
    s.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

/// The text between the first `{` and its matching `}`.
pub(crate) fn brace_body(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let mut depth = 0;
    let mut in_str = false;
    for (i, ch) in s[start..].char_indices() {
        match ch {
            '"' => in_str = !in_str,
            '{' if !in_str => depth += 1,
            '}' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[start + 1..start + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Top-level `key = value` pairs of a table body; nested tables are kept as text
/// (without braces), strings are unquoted.
pub(crate) fn parse_props(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut in_str = false;
    let mut start = 0;
    let mut push = |part: &str| {
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            let v = v.strip_prefix('{').and_then(|v| v.strip_suffix('}')).unwrap_or(v).trim();
            let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
            if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                out.push((k.to_string(), v.to_string()));
            }
        }
    };
    for (i, ch) in body.char_indices() {
        match ch {
            '"' => in_str = !in_str,
            '{' if !in_str => depth += 1,
            '}' if !in_str => depth -= 1,
            ',' if !in_str && depth == 0 => {
                push(&body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(&body[start..]);
    out
}

/// A number written as `0.25`, `1/2048` or `3 / 8`.
pub(crate) fn eval_number(expr: &str) -> Option<f32> {
    let e = expr.trim();
    if let Some((a, b)) = e.split_once('/') {
        let (a, b): (f32, f32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        return (b != 0.0).then(|| a / b).filter(|v| v.is_finite());
    }
    e.parse::<f32>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
-------------------------------------------------------------------------------
-- FONTS
-------------------------------------------------------------------------------
resourcedef "Image" "Arial32"		{ source = "Arial32.png", gammaCorrection = false, compression = 4, disableMips = true }
-- Normal
resourcedef "Image" "CliffSh" { source = "Data/Images/CliffSh.png", isNormal = true, gammaCorrection = false } -- trailing
resource "Image" "Alias" { source = "CliffSh.tga", address = "zero" }
if PLATFORM == "ps4" then
	resourcedef "Image" "UILogo"			{ source = "UILogoHiRes.png", isPremul = true }
end
resourcedef "Mesh" "NotAnImage" { source = "x.fbx" }
resourcedef "Image" "Broken" { gammaCorrection = false }
resourcedef "Image" "Unclosed" { source = "u.png"
"#;

    #[test]
    fn parses_defs_sections_and_flags() {
        let d = ImageDefs::parse(SAMPLE);
        assert_eq!(d.len(), 4);
        let a = d.get("Arial32").unwrap();
        assert_eq!(a.section, "FONTS");
        assert!(!a.gamma_correction() && a.mips_disabled());
        assert_eq!(a.compression(), Some(4));
        let c = d.get("CliffSh").unwrap();
        assert_eq!(c.file_stem, "CliffSh");
        assert_eq!(c.section, "Normal");
        assert!(c.is_normal());
        assert_eq!(d.for_file("cliffsh").len(), 2);
        assert_eq!(d.resolve("Alias"), "CliffSh");
        assert_eq!(d.resolve("Unknown"), "Unknown");
        let logo = d.get("UILogo").unwrap();
        assert!(logo.conditional && logo.is_premultiplied());
        assert!(!c.conditional);
    }

    #[test]
    fn lua_helpers() {
        assert_eq!(strip_comment(r#"a = "x--y" -- note"#), r#"a = "x--y""#);
        assert_eq!(brace_body("x { a = { 1, 2 }, b = 3 } tail"), Some(" a = { 1, 2 }, b = 3 "));
        assert_eq!(brace_body("x { a"), None);
        let p = parse_props(r#" image = "Atlas1", uv = { 0, 1/2, 0.5, 1 }, color = {1,1,1} "#);
        assert_eq!(p[0], ("image".into(), "Atlas1".into()));
        assert_eq!(p[1], ("uv".into(), "0, 1/2, 0.5, 1".into()));
        assert_eq!(eval_number("1/2048"), Some(1.0 / 2048.0));
        assert_eq!(eval_number("1/0"), None);
        assert_eq!(eval_number("nope"), None);
        assert_eq!(file_stem("a/b/C.d.png"), "C.d");
        assert_eq!(file_stem("plain"), "plain");
    }
}

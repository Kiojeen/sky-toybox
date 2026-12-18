//! Writing sprites back as Lua or JSON, and the names they may have.

use super::*;

/// Six significant digits without trailing zeros, like the game's own files.
pub fn format_number(v: f64) -> String {
    if !v.is_finite() || v == 0.0 {
        return "0".into();
    }
    let digits = (5 - v.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let s = format!("{v:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One region as the game writes it (no line break).
pub fn region_line(r: &RegionDef) -> String {
    let uv = r.uv.map(format_number);
    let mut s = format!(
        "resource \"ImageRegion\" {} {{ image = {}, uv = {{ {} }}",
        quote(&r.name),
        quote(&r.image),
        uv.join(", ")
    );
    if let Some(c) = r.color {
        // Four decimals keep 8-bit colours exact.
        let c = c.map(|v| format_number((v as f64 * 1e4).round() / 1e4));
        s.push_str(&format!(", color = {{ {} }}", c.join(", ")));
    }
    for (k, v) in &r.extra {
        s.push_str(&format!(", {k} = {v}"));
    }
    s.push_str(" }");
    s
}

/// A whole atlas file: `comment` lines, then each image's `resourceref` and its
/// regions, images in order of first use. Lines end in CRLF like the game's.
pub fn write_lua(regions: &[RegionDef], comment: &str) -> String {
    let mut images: Vec<&str> = Vec::new();
    for r in regions {
        if !images.contains(&r.image.as_str()) {
            images.push(&r.image);
        }
    }
    let mut out = String::new();
    for l in comment.lines() {
        out.push_str(&format!("-- {l}\r\n"));
    }
    if !comment.is_empty() {
        out.push_str("\r\n");
    }
    for image in images {
        out.push_str(&format!("resourceref \"Image\" {}\r\n\r\n", quote(image)));
        for r in regions.iter().filter(|r| r.image == image) {
            out.push_str(&region_line(r));
            out.push_str("\r\n");
        }
    }
    out
}

#[derive(Serialize)]
struct JsonRegion<'a> {
    name: &'a str,
    uv: [f64; 4],
    /// `[x, y, width, height]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pixels: Option<[u32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
}

#[derive(Serialize)]
struct JsonAtlas<'a> {
    image: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<[u32; 2]>,
    regions: Vec<JsonRegion<'a>>,
}

/// The same data as JSON: `[{ image, size, regions: [{ name, uv, pixels, color }] }]`.
/// Each entry is an image name, its size when known, and its regions.
pub fn write_json(sheets: &[(&str, Option<(u32, u32)>, &[RegionDef])]) -> String {
    let list: Vec<JsonAtlas> = sheets
        .iter()
        .map(|(image, size, regions)| JsonAtlas {
            image,
            size: size.map(|(w, h)| [w, h]),
            regions: regions
                .iter()
                .map(|r| JsonRegion {
                    name: &r.name,
                    uv: r.uv,
                    pixels: size.map(|(w, h)| {
                        let p = r.pixel_rect(w, h);
                        [p.x, p.y, p.w, p.h]
                    }),
                    color: r.color,
                    line: r.line,
                })
                .collect(),
        })
        .collect();
    serde_json::to_string_pretty(&list).unwrap_or_default()
}

/// Why `name` cannot be a sprite name, or `None` when it can.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("A sprite needs a name.")
    } else if name.trim() != name {
        Some("A name cannot start or end with a space.")
    } else if name.chars().any(|c| c.is_control() || matches!(c, '"' | '\\')) {
        Some("A name cannot hold quotes or backslashes.")
    } else {
        None
    }
}

/// `base`, or `base_2`, `base_3`... until `taken` says it is free.
pub fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    // `Heart_2` continues at `Heart_3`.
    let (stem, from) = match base.rsplit_once('_') {
        Some((s, n)) if !s.is_empty() && n.len() < 6 => n.parse::<u32>().map(|n| (s, n + 1)).unwrap_or((base, 2)),
        _ => (base, 2),
    };
    (from..).map(|n| format!("{stem}_{n}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
}
